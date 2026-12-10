mod browser;
mod network;
mod tls;

pub use browser::{Browser, PageOpener};
pub use network::{NetworkAccess, NetworkListener, PageNetwork, SharedPage};

use std::fmt::Write as _;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use herdr_client::protocol::{TabId, WorkspaceId};
use review_explore_page::PageRound;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

const HAND_OVER_LIFETIME: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub struct PageDirectory(PathBuf);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct PageAddress {
    address: SocketAddr,
    url: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct PageHandOver {
    port: u16,
    token: String,
    round: Option<String>,
}

// herdr-app runs a review pane in each tab of a space, which is a Herdr workspace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PanePlace {
    pub workspace: WorkspaceId,
    pub tab: TabId,
}

impl PageAddress {
    fn answers(&self) -> bool {
        let Ok(url) = reqwest::Url::parse(&self.url) else {
            return false;
        };
        let mut client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .timeout(ANSWER_TIMEOUT);
        if let Some(host) = url.host_str() {
            client = client.resolve(host, self.address);
        }
        client
            .build()
            .and_then(|client| client.get(url).send())
            .is_ok_and(|response| response.status() == reqwest::StatusCode::SEE_OTHER)
    }
}

impl PageDirectory {
    pub fn new(state_dir: &Path) -> Self {
        Self(state_dir.join("explore-page"))
    }

    pub fn address(&self, place: &PanePlace) -> io::Result<Option<String>> {
        let record = match fs::read(self.record(place)) {
            Ok(record) => record,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(serde_json::from_slice::<PageAddress>(&record)
            .ok()
            .filter(PageAddress::answers)
            .map(|address| address.url))
    }

    fn record(&self, place: &PanePlace) -> PathBuf {
        let digest = Sha256::new()
            .chain_update(place.workspace.0.as_bytes())
            .chain_update([0])
            .chain_update(place.tab.0.as_bytes())
            .finalize();
        let name = digest.iter().fold(String::new(), |mut name, byte| {
            let _ = write!(name, "{byte:02x}");
            name
        });
        self.0.join(name)
    }

    fn hand_over_file(&self, pid: u32) -> PathBuf {
        self.0.join(format!("hand-over-{pid}"))
    }

    fn save_hand_over(&self, pid: u32, hand_over: &PageHandOver) -> io::Result<()> {
        self.write_private(&self.hand_over_file(pid), &serde_json::to_vec(hand_over)?)
    }

    fn take_hand_over(&self, pid: u32) -> Option<PageHandOver> {
        let file = self.hand_over_file(pid);
        let fresh = fs::metadata(&file)
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age < HAND_OVER_LIFETIME);
        let hand_over = fs::read(&file).ok();
        let _ = fs::remove_file(&file);
        hand_over
            .filter(|_| fresh)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    }

    pub(crate) fn publish(
        &self,
        place: &PanePlace,
        address: SocketAddr,
        replaced: Option<&str>,
        url: &str,
    ) -> io::Result<()> {
        let record = self.record(place);
        if let Some(replaced) = replaced {
            let recorded = fs::read(&record)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<PageAddress>(&bytes).ok());
            if recorded.is_none_or(|recorded| recorded.url != replaced) {
                return Ok(());
            }
        }
        let page = PageAddress {
            address,
            url: url.to_owned(),
        };
        self.write_private(&record, &serde_json::to_vec(&page)?)
    }

    fn write_private(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)?;
        let partial = path.with_extension(format!("{}.partial", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&partial)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&partial, path)
    }
}

pub struct PageHost {
    network: PageNetwork,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl PageHost {
    pub fn start(round: PageRound, directory: PageDirectory, place: PanePlace) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let handle = runtime.handle().clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = thread::Builder::new()
            .name("explore-page".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = stopped.await;
                });
            })?;
        Ok(Self {
            network: PageNetwork::new(round, handle, directory, place),
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    pub fn url(&self) -> Option<String> {
        self.network.current_url()
    }

    pub fn opener(&self, browser: Browser) -> PageOpener {
        PageOpener::live(self.network.url_handle(), browser)
    }

    pub fn network(&self) -> PageNetwork {
        self.network.clone()
    }

    pub fn hand_over(&self) -> io::Result<()> {
        match self.network.hand_over() {
            Some(hand_over) => self
                .network
                .directory()
                .save_hand_over(std::process::id(), &hand_over),
            None => Ok(()),
        }
    }

    pub fn take_over(&self) {
        if let Some(hand_over) = self.network.directory().take_hand_over(std::process::id()) {
            self.network.take_over(hand_over);
        }
    }
}

impl Drop for PageHost {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.network.unshare();
    }
}

#[cfg(test)]
mod test_page;
#[cfg(test)]
mod tests;
