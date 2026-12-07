use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::pin::Pin;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::task::{Context, Poll};
use std::time::Duration;

use review_explore_page::{ExplorePage, Hosts, PageFiles, PageRound, Rounds, Token, page_listener};
pub use review_explore_page_settings::NetworkAccess;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::{PageDirectory, PanePlace};

const STOP_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct PageNetwork {
    round: PageRound,
    runtime: Handle,
    directory: PageDirectory,
    place: PanePlace,
    current_url: Arc<Mutex<Option<String>>>,
    share: Arc<Mutex<Option<NetworkShare>>>,
}

impl PageNetwork {
    pub(crate) fn new(
        round: PageRound,
        runtime: Handle,
        directory: PageDirectory,
        place: PanePlace,
    ) -> Self {
        Self {
            round,
            runtime,
            directory,
            place,
            current_url: Arc::default(),
            share: Arc::default(),
        }
    }

    pub(crate) fn current_url(&self) -> Option<String> {
        self.current_url
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn url_handle(&self) -> Arc<Mutex<Option<String>>> {
        Arc::clone(&self.current_url)
    }

    pub fn share(
        &self,
        listener: NetworkListener,
        announce: impl Fn(&str) + Send + Sync + 'static,
    ) {
        self.unshare();
        let address = listener.address();
        let mut share = self.lock();
        let renewal = TokenRenewal::start(&self.round, &self.runtime);
        let tokens = renewal.tokens.clone();
        let page = ExplorePage::new(
            tokens.clone(),
            Hosts::network(address),
            PageFiles::embedded(),
            |_| {},
        );
        let app = page.into_router(axum::Router::new());
        let listener = listener.into_std();
        let server = PageTask::spawn(&self.runtime, async move {
            let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
                return;
            };
            let _ = axum::serve(page_listener(listener), app).await;
        });
        let current_url = Arc::clone(&self.current_url);
        let directory = self.directory.clone();
        let place = self.place.clone();
        tokens.announce_to(Some(Announcer {
            address,
            announce: Box::new(move |url| {
                let replaced = current_url
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .replace(url.to_owned());
                let _ = directory.publish(&place, address, replaced.as_deref(), url);
                announce(url);
            }),
        }));
        *share = Some(NetworkShare { server, renewal });
    }

    pub fn unshare(&self) {
        let mut share = self.lock();
        drop(share.take());
        *self
            .current_url
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<NetworkShare>> {
        self.share.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct TokenRenewal {
    tokens: RoundTokens,
    task: JoinHandle<()>,
}

impl TokenRenewal {
    fn start(round: &PageRound, runtime: &Handle) -> Self {
        let tokens = RoundTokens::new(round.clone());
        let mut stages = round.stages().clone();
        tokens.renew();
        let renewing = tokens.clone();
        let task = runtime.spawn(async move {
            while stages.changed().await {
                renewing.renew();
            }
        });
        Self { tokens, task }
    }
}

impl Drop for TokenRenewal {
    fn drop(&mut self) {
        self.tokens.close();
        self.task.abort();
    }
}

struct NetworkShare {
    server: PageTask,
    renewal: TokenRenewal,
}

impl Drop for NetworkShare {
    fn drop(&mut self) {
        self.renewal.tokens.announce_to(None);
        self.server.abort();
        self.server.wait_for_end();
    }
}

struct PageTask {
    handle: JoinHandle<()>,
    ended: mpsc::Receiver<()>,
}

impl PageTask {
    fn spawn(runtime: &Handle, future: impl Future<Output = ()> + Send + 'static) -> Self {
        let (sender, ended) = mpsc::channel();
        let handle = runtime.spawn(Signalled {
            future: Box::pin(future),
            _ended: sender,
        });
        Self { handle, ended }
    }

    fn abort(&self) {
        self.handle.abort();
    }

    fn wait_for_end(&self) {
        let _ = self.ended.recv_timeout(STOP_TIMEOUT);
    }
}

struct Signalled {
    future: Pin<Box<dyn Future<Output = ()> + Send>>,
    _ended: mpsc::Sender<()>,
}

impl Future for Signalled {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        self.future.as_mut().poll(context)
    }
}

pub struct NetworkListener {
    listener: TcpListener,
    address: SocketAddr,
}

impl NetworkListener {
    pub const PORTS_TRIED: u16 = 10;

    pub fn bind(access: &NetworkAccess) -> io::Result<Self> {
        let ip = tailscale_address()?;
        Self::bind_at(ip, access.first_port)
    }

    pub fn bind_at(ip: Ipv4Addr, first_port: u16) -> io::Result<Self> {
        let ports = if first_port == 0 {
            0..=0
        } else {
            first_port..=first_port.saturating_add(Self::PORTS_TRIED - 1)
        };
        let mut last = None;
        for port in ports {
            match TcpListener::bind((ip, port)) {
                Ok(listener) => {
                    listener.set_nonblocking(true)?;
                    let address = listener.local_addr()?;
                    return Ok(Self { listener, address });
                }
                Err(error) if error.kind() == io::ErrorKind::AddrInUse => last = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last.unwrap_or_else(|| io::Error::other("no port to try")))
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }

    fn into_std(self) -> TcpListener {
        self.listener
    }
}

fn tailscale_address() -> io::Result<Ipv4Addr> {
    resolve_tailscale_ip(tailscale_cli_ip(), || {
        Ok(nix::ifaddrs::getifaddrs()?
            .filter_map(|interface| {
                let ip = interface.address?.as_sockaddr_in()?.ip();
                Some((interface.interface_name, ip))
            })
            .collect())
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TailscaleCli {
    Connected(Ipv4Addr),
    Disconnected,
    Unavailable,
}

fn tailscale_cli_ip() -> TailscaleCli {
    let programs: &[&str] = if cfg!(target_os = "macos") {
        &[
            "tailscale",
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        ]
    } else {
        &["tailscale"]
    };
    let mut saw_cli = false;
    for program in programs {
        let Ok(output) = Command::new(program).args(["ip", "-4"]).output() else {
            continue;
        };
        saw_cli = true;
        if !output.status.success() {
            continue;
        }
        if let Some(ip) = parse_tailscale_ip(&output.stdout) {
            return TailscaleCli::Connected(ip);
        }
    }
    if saw_cli {
        TailscaleCli::Disconnected
    } else {
        TailscaleCli::Unavailable
    }
}

fn parse_tailscale_ip(stdout: &[u8]) -> Option<Ipv4Addr> {
    String::from_utf8(stdout.to_vec())
        .ok()?
        .lines()
        .find_map(|line| line.trim().parse::<Ipv4Addr>().ok())
}

fn resolve_tailscale_ip(
    cli: TailscaleCli,
    interfaces: impl FnOnce() -> io::Result<Vec<(String, Ipv4Addr)>>,
) -> io::Result<Ipv4Addr> {
    match cli {
        TailscaleCli::Connected(ip) => Ok(ip),
        TailscaleCli::Disconnected => Err(tailscale_not_connected()),
        TailscaleCli::Unavailable => pick_tailscale_interface(&interfaces()?),
    }
}

fn pick_tailscale_interface(interfaces: &[(String, Ipv4Addr)]) -> io::Result<Ipv4Addr> {
    let named = interfaces
        .iter()
        .filter(|(name, _)| name.starts_with("tailscale"));
    if let Some((_, ip)) = named
        .clone()
        .find(|(_, ip)| is_tailscale_ipv4(*ip))
        .or_else(|| named.into_iter().next())
    {
        return Ok(*ip);
    }
    if let Some((_, ip)) = interfaces
        .iter()
        .find(|(name, ip)| name.starts_with("utun") && is_tailscale_ipv4(*ip))
    {
        return Ok(*ip);
    }
    Err(tailscale_not_connected())
}

fn tailscale_not_connected() -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        "Tailscale is not connected on this machine",
    )
}

fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    let [first, second, ..] = ip.octets();
    first == 100 && second & 0b1100_0000 == 64
}

#[derive(Clone)]
struct RoundTokens {
    round: PageRound,
    current: Arc<Mutex<Current>>,
}

#[derive(Default)]
struct Current {
    token: Option<RoundToken>,
    closed: bool,
    announcer: Option<Announcer>,
}

struct Announcer {
    address: SocketAddr,
    announce: Box<dyn Fn(&str) + Send + Sync>,
}

impl Announcer {
    fn announce(&self, token: &Token) {
        (self.announce)(&token.url(self.address));
    }
}

struct RoundToken {
    round: Option<String>,
    token: Token,
}

impl RoundToken {
    fn opens(&self, running: Option<&String>) -> bool {
        self.round.is_none() || self.round.as_ref() == running
    }
}

impl RoundTokens {
    fn new(round: PageRound) -> Self {
        Self {
            round,
            current: Arc::default(),
        }
    }

    fn renew(&self) {
        let mut current = self.lock();
        self.renew_locked(&mut current);
    }

    fn announce_to(&self, announcer: Option<Announcer>) {
        let mut current = self.lock();
        if let (Some(announcer), Some(token)) = (&announcer, &current.token) {
            announcer.announce(&token.token);
        }
        current.announcer = announcer;
    }

    fn close(&self) {
        let mut current = self.lock();
        current.closed = true;
        current.token = None;
        current.announcer = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Current> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn renew_locked(&self, current: &mut Current) {
        if current.closed {
            return;
        }
        let running = self.round.stages().round();
        let token = &mut current.token;
        match token.as_mut() {
            Some(token) if token.round == running => return,
            Some(token) if token.round.is_none() => token.round = running,
            _ => {
                *token = Some(RoundToken {
                    round: running,
                    token: Token::random(),
                });
            }
        }
        if let (Some(token), Some(announcer)) = (token, &current.announcer) {
            announcer.announce(&token.token);
        }
    }
}

impl Rounds for RoundTokens {
    fn find(&self, token: &str) -> Option<PageRound> {
        let running = self.round.stages().round();
        let current = self.lock();
        current
            .token
            .as_ref()
            .filter(|current| current.opens(running.as_ref()) && current.token.matches(token))
            .map(|_| self.round.clone())
    }

    fn after_reset(&self) -> Option<Token> {
        let mut current = self.lock();
        self.renew_locked(&mut current);
        current
            .token
            .as_ref()
            .filter(|current| current.round.is_none())
            .map(|current| current.token.clone())
    }
}

#[cfg(test)]
#[path = "network.tests.rs"]
mod tests;
