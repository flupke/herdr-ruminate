use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::pin::Pin;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::task::{Context, Poll};
use std::time::Duration;

use review_explore_page::{
    ExplorePage, Hosts, PageFiles, PageOrigin, PageRound, Rounds, Token, page_listener,
};
pub use review_explore_page_settings::NetworkAccess;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::tls::{Certificate, TlsListener, certified_key};
use crate::{PageDirectory, PageHandOver, PanePlace};

const STOP_TIMEOUT: Duration = Duration::from_secs(1);

const CERTIFICATE_RENEWAL: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Copy, Debug)]
pub struct SharedPage<'a> {
    pub url: &'a str,
    pub plain_http: Option<&'a str>,
}

#[derive(Clone)]
pub struct PageNetwork {
    round: PageRound,
    runtime: Handle,
    directory: PageDirectory,
    place: PanePlace,
    current_url: Arc<Mutex<Option<String>>>,
    share: Arc<Mutex<Option<NetworkShare>>>,
    preferred_port: Arc<Mutex<Option<u16>>>,
    handed_over: Arc<Mutex<Option<HandedOverToken>>>,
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
            preferred_port: Arc::default(),
            handed_over: Arc::default(),
        }
    }

    pub(crate) fn current_url(&self) -> Option<String> {
        lock(&self.current_url).clone()
    }

    pub(crate) fn url_handle(&self) -> Arc<Mutex<Option<String>>> {
        Arc::clone(&self.current_url)
    }

    pub fn is_secure(&self) -> bool {
        self.current_url()
            .is_some_and(|url| url.starts_with("https://"))
    }

    pub fn preferred_port(&self) -> Option<u16> {
        *lock(&self.preferred_port)
    }

    pub fn share(
        &self,
        listener: NetworkListener,
        announce: impl Fn(SharedPage<'_>) + Send + Sync + 'static,
    ) {
        self.unshare();
        let NetworkListener {
            listener,
            address,
            scheme,
        } = listener;
        *lock(&self.preferred_port) = Some(address.port());
        let mut share = self.lock();
        let renewal =
            TokenRenewal::start(&self.round, &self.runtime, lock(&self.handed_over).take());
        let tokens = renewal.tokens.clone();
        let current_url = Arc::clone(&self.current_url);
        let directory = self.directory.clone();
        let place = self.place.clone();
        let announce: Announce = Box::new(move |url, plain_http| {
            let replaced = lock(&current_url).replace(url.to_owned());
            let _ = directory.publish(&place, address, replaced.as_deref(), url);
            announce(SharedPage { url, plain_http });
        });
        let server = match scheme {
            PageScheme::Http { reason } => {
                let app = plain_http(address, &tokens, reason, announce);
                PageTask::spawn(&self.runtime, serve_http(listener, app))
            }
            PageScheme::Https { domain, source } => PageTask::spawn(&self.runtime, async move {
                match source.certified_key(&domain).await {
                    Ok(key) => {
                        let origin = PageOrigin::https(&domain, address.port());
                        let app = router(&tokens, &origin);
                        announce_on(&tokens, origin, None, announce);
                        serve_https(listener, app, Certificate::new(key), &domain, &source).await;
                    }
                    Err(reason) => {
                        let app = plain_http(address, &tokens, Some(reason), announce);
                        serve_http(listener, app).await;
                    }
                }
            }),
        };
        *share = Some(NetworkShare {
            server,
            renewal,
            address,
        });
    }

    pub fn unshare(&self) {
        let mut share = self.lock();
        drop(share.take());
        *lock(&self.current_url) = None;
    }

    pub(crate) fn hand_over(&self) -> Option<PageHandOver> {
        let (port, token) = match self.lock().as_ref() {
            Some(share) => (share.address.port(), share.renewal.tokens.handed_over()?),
            None => (
                self.preferred_port()?,
                lock(&self.handed_over).as_ref()?.clone(),
            ),
        };
        Some(PageHandOver {
            port,
            token: token.token.to_string(),
            round: token.round,
        })
    }

    pub fn keep_token_for_next_share(&self) {
        let kept = self
            .lock()
            .as_ref()
            .and_then(|share| share.renewal.tokens.handed_over());
        if kept.is_some() {
            *lock(&self.handed_over) = kept;
        }
    }

    pub(crate) fn take_over(&self, hand_over: PageHandOver) {
        *lock(&self.preferred_port) = Some(hand_over.port);
        *lock(&self.handed_over) =
            Token::chosen(hand_over.token)
                .ok()
                .map(|token| HandedOverToken {
                    token,
                    round: hand_over.round,
                });
    }

    pub(crate) fn directory(&self) -> &PageDirectory {
        &self.directory
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<NetworkShare>> {
        lock(&self.share)
    }
}

fn router(tokens: &RoundTokens, origin: &PageOrigin) -> axum::Router {
    ExplorePage::new(
        tokens.clone(),
        Hosts::network(origin),
        PageFiles::embedded(),
        |_| {},
    )
    .into_router(axum::Router::new())
}

fn announce_on(
    tokens: &RoundTokens,
    origin: PageOrigin,
    plain_http: Option<String>,
    announce: Announce,
) {
    tokens.announce_to(Some(Announcer {
        origin,
        plain_http,
        announce,
    }));
}

fn plain_http(
    address: SocketAddr,
    tokens: &RoundTokens,
    reason: Option<String>,
    announce: Announce,
) -> axum::Router {
    let origin = PageOrigin::http(address);
    let app = router(tokens, &origin);
    announce_on(tokens, origin, reason, announce);
    app
}

async fn serve_http(listener: TcpListener, app: axum::Router) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    let _ = axum::serve(page_listener(listener), app).await;
}

async fn serve_https(
    listener: TcpListener,
    app: axum::Router,
    certificate: Arc<Certificate>,
    domain: &str,
    source: &CertificateSource,
) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    let Ok((listener, accepting)) = TlsListener::start(listener, Arc::clone(&certificate)) else {
        return;
    };
    let renewing = async {
        loop {
            tokio::time::sleep(CERTIFICATE_RENEWAL).await;
            if let Ok(key) = source.certified_key(domain).await {
                certificate.replace(key);
            }
        }
    };
    let serving = async {
        let _ = axum::serve(listener, app).await;
    };
    tokio::join!(accepting, serving, renewing);
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Announce = Box<dyn Fn(&str, Option<&str>) + Send + Sync>;

#[derive(Clone)]
struct HandedOverToken {
    token: Token,
    round: Option<String>,
}

struct TokenRenewal {
    tokens: RoundTokens,
    task: JoinHandle<()>,
}

impl TokenRenewal {
    fn start(round: &PageRound, runtime: &Handle, handed_over: Option<HandedOverToken>) -> Self {
        let tokens = RoundTokens::new(round.clone(), handed_over);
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
    address: SocketAddr,
}

impl Drop for NetworkShare {
    fn drop(&mut self) {
        self.server.abort();
        self.server.wait_for_end();
        self.renewal.tokens.announce_to(None);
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

enum PageScheme {
    Http {
        reason: Option<String>,
    },
    Https {
        domain: String,
        source: CertificateSource,
    },
}

#[derive(Clone)]
enum CertificateSource {
    Tailscale,
    #[cfg(test)]
    Fixed(Vec<u8>),
}

impl CertificateSource {
    async fn certified_key(&self, domain: &str) -> Result<rustls::sign::CertifiedKey, String> {
        let pem = match self {
            Self::Tailscale => tailscale_https::certificate(domain)
                .await
                .map_err(|error| error.to_string())?,
            #[cfg(test)]
            Self::Fixed(pem) => pem.clone(),
        };
        certified_key(&pem)
            .map_err(|error| format!("Tailscale gave no usable HTTPS certificate: {error}"))
    }
}

pub struct NetworkListener {
    listener: TcpListener,
    address: SocketAddr,
    scheme: PageScheme,
}

impl NetworkListener {
    pub const PORTS_TRIED: u16 = 10;

    pub fn bind(access: &NetworkAccess, preferred: Option<u16>) -> io::Result<Self> {
        let ip = tailscale_address()?;
        let mut listener = Self::bind_at(ip, access.first_port, preferred)?;
        listener.scheme = match tailscale_https::domain() {
            Ok(domain) => PageScheme::Https {
                domain,
                source: CertificateSource::Tailscale,
            },
            Err(reason) => PageScheme::Http {
                reason: Some(reason.to_string()),
            },
        };
        Ok(listener)
    }

    pub fn bind_at(ip: Ipv4Addr, first_port: u16, preferred: Option<u16>) -> io::Result<Self> {
        let range = if first_port == 0 {
            0..=0
        } else {
            first_port..=first_port.saturating_add(Self::PORTS_TRIED - 1)
        };
        let preferred = preferred.filter(|port| first_port == 0 || range.contains(port));
        let mut last = None;
        for port in preferred.into_iter().chain(range) {
            match TcpListener::bind((ip, port)) {
                Ok(listener) => {
                    listener.set_nonblocking(true)?;
                    let address = listener.local_addr()?;
                    return Ok(Self {
                        listener,
                        address,
                        scheme: PageScheme::Http { reason: None },
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AddrInUse => last = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last.unwrap_or_else(|| io::Error::other("no port to try")))
    }

    #[cfg(test)]
    fn with_certificate(mut self, domain: &str, pem: Vec<u8>) -> Self {
        self.scheme = PageScheme::Https {
            domain: domain.to_owned(),
            source: CertificateSource::Fixed(pem),
        };
        self
    }

    pub fn fetches_certificate(&self) -> bool {
        matches!(self.scheme, PageScheme::Https { .. })
    }

    #[cfg(test)]
    pub(crate) fn address(&self) -> SocketAddr {
        self.address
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
    let mut saw_cli = false;
    for program in tailscale_https::programs() {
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
    origin: PageOrigin,
    plain_http: Option<String>,
    announce: Announce,
}

impl Announcer {
    fn announce(&self, token: &Token) {
        (self.announce)(&token.url(&self.origin), self.plain_http.as_deref());
    }
}

struct RoundToken {
    round: Option<String>,
    token: Token,
    handed_over: Option<String>,
}

impl RoundToken {
    fn opens(&self, running: Option<&String>) -> bool {
        self.round.is_none() || self.round.as_ref() == running
    }
}

impl RoundTokens {
    fn new(round: PageRound, handed_over: Option<HandedOverToken>) -> Self {
        let current = Current {
            token: handed_over.map(|handed_over| RoundToken {
                round: None,
                token: handed_over.token,
                handed_over: handed_over.round,
            }),
            ..Current::default()
        };
        Self {
            round,
            current: Arc::new(Mutex::new(current)),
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

    fn handed_over(&self) -> Option<HandedOverToken> {
        let current = self.lock();
        let token = current.token.as_ref()?;
        Some(HandedOverToken {
            token: token.token.clone(),
            round: token.round.clone().or_else(|| token.handed_over.clone()),
        })
    }

    fn close(&self) {
        let mut current = self.lock();
        current.closed = true;
        current.token = None;
        current.announcer = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Current> {
        lock(&self.current)
    }

    fn renew_locked(&self, current: &mut Current) {
        if current.closed {
            return;
        }
        let running = self.round.stages().round();
        let token = &mut current.token;
        match token.as_mut() {
            Some(token) if token.round == running => return,
            Some(token)
                if token.round.is_none()
                    && token
                        .handed_over
                        .as_ref()
                        .is_none_or(|round| running.as_ref() == Some(round)) =>
            {
                token.round = running;
                token.handed_over = None;
            }
            _ => {
                *token = Some(RoundToken {
                    round: running,
                    token: Token::random(),
                    handed_over: None,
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
