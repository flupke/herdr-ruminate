use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::Path;

use sha2::{Digest, Sha256};

pub const PORT_ENV: &str = "HERDR_REVIEWER_PORT";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Endpoint {
    port: u16,
}

impl Endpoint {
    pub fn for_repository(root: &Path, port: Option<u16>) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let hash = Sha256::digest(root.as_os_str().as_encoded_bytes());
        let port = port.unwrap_or(49152 + (u16::from_be_bytes([hash[0], hash[1]]) % 16384));
        if port == 0 {
            return Err("The configured reviewer port must be nonzero".into());
        }
        Ok(Self { port })
    }

    pub fn from_env(root: &Path) -> Result<Self, String> {
        let port = std::env::var(PORT_ENV)
            .ok()
            .map(|value| {
                value
                    .parse()
                    .map_err(|_| format!("{PORT_ENV} must be a port number"))
            })
            .transpose()?;
        Self::for_repository(root, port)
    }

    pub fn address(self) -> SocketAddr {
        SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port))
    }

    pub(crate) fn url(self) -> String {
        format!("http://{}/call", self.address())
    }
}
