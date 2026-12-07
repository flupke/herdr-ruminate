mod browser;
mod network;

pub use browser::{Browser, PageOpener};
pub use network::{NetworkAccess, NetworkListener, PageNetwork};

use std::fmt::Write as _;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use herdr_client::protocol::{TabId, WorkspaceId};
use review_explore_page::PageRound;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, Debug)]
pub struct PageDirectory(PathBuf);

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct PageAddress {
    address: SocketAddr,
    url: String,
}

// herdr-app runs a review pane in each tab of a space, which is a Herdr workspace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PanePlace {
    pub workspace: WorkspaceId,
    pub tab: TabId,
}

impl PageAddress {
    fn answers(&self) -> bool {
        let Some(target) = self
            .url
            .split_once("://")
            .and_then(|(_, rest)| rest.find('/').map(|slash| &rest[slash..]))
        else {
            return false;
        };
        page_answers(self.address, target)
    }
}

fn page_answers(address: SocketAddr, target: &str) -> bool {
    let health = || -> io::Result<bool> {
        let mut stream = TcpStream::connect_timeout(&address, ANSWER_TIMEOUT)?;
        stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
        stream.set_write_timeout(Some(ANSWER_TIMEOUT))?;
        write!(
            stream,
            "GET {target} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
        )?;
        let mut status = [0; 12];
        stream.read_exact(&mut status)?;
        Ok(status.ends_with(b" 303"))
    };
    health().unwrap_or(false)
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
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)?;
        let partial = record.with_extension(format!("{}.partial", std::process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&partial)?;
        file.write_all(&serde_json::to_vec(&page)?)?;
        file.sync_all()?;
        fs::rename(&partial, &record)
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
}

impl Drop for PageHost {
    fn drop(&mut self) {
        self.network.unshare();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod test_page;
#[cfg(test)]
mod tests;
