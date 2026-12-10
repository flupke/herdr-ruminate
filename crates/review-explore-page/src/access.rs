use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};

use axum::http::{HeaderMap, HeaderValue, header};

use crate::PageEvent;

#[derive(Clone)]
pub struct Token(String);

impl Token {
    pub fn random() -> Self {
        Self(uuid::Uuid::new_v4().simple().to_string())
    }

    pub fn chosen(token: String) -> Result<Self, String> {
        let valid = !token.is_empty()
            && token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        if valid {
            Ok(Self(token))
        } else {
            Err(format!(
                "invalid token {token:?}: use letters, digits, - and _"
            ))
        }
    }

    pub fn url(&self, origin: &PageOrigin) -> String {
        format!("{origin}/?token={}", self.0)
    }

    pub fn loopback_url(&self, port: u16) -> String {
        self.url(&PageOrigin::http(SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            port,
        ))))
    }

    pub fn matches(&self, candidate: &str) -> bool {
        let expected = self.0.as_bytes();
        let candidate = candidate.as_bytes();
        expected.len() == candidate.len()
            && expected
                .iter()
                .zip(candidate)
                .fold(0, |difference, (a, b)| difference | (a ^ b))
                == 0
    }
}

impl fmt::Display for Token {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(&self.0)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PageOrigin {
    secure: bool,
    authority: String,
}

impl PageOrigin {
    pub fn http(address: SocketAddr) -> Self {
        Self::new(false, address.to_string())
    }

    pub fn https(domain: &str, port: u16) -> Self {
        Self::new(true, format!("{domain}:{port}"))
    }

    fn new(secure: bool, authority: String) -> Self {
        let default_port = if secure { ":443" } else { ":80" };
        let authority = match authority.strip_suffix(default_port) {
            Some(host) => host.to_owned(),
            None => authority,
        };
        Self { secure, authority }
    }
}

fn web_scheme(secure: bool) -> &'static str {
    if secure { "https" } else { "http" }
}

impl fmt::Display for PageOrigin {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(output, "{}://{}", web_scheme(self.secure), self.authority)
    }
}

// DNS rebinding: a foreign site can point its own name at this machine. Browsers name the
// `Origin` of a script's request to another site and of every post; a navigation, and a
// browser's report of a policy violation, may carry none.
pub struct Hosts {
    names: Vec<String>,
    secure: bool,
}

impl Hosts {
    pub fn loopback(port: u16) -> Self {
        Self {
            names: vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")],
            secure: false,
        }
    }

    pub fn network(origin: &PageOrigin) -> Self {
        Self {
            names: vec![origin.authority.clone()],
            secure: origin.secure,
        }
    }

    pub(crate) fn admit(&self, headers: &HeaderMap) -> Result<CookieScope, PageEvent> {
        let host = headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok())
            .filter(|host| self.names.iter().any(|allowed| allowed == host))
            .ok_or(PageEvent::UnknownHost)?;
        match headers.get(header::ORIGIN) {
            Some(origin)
                if origin.as_bytes()
                    != format!("{}://{host}", web_scheme(self.secure)).as_bytes() =>
            {
                Err(PageEvent::ForeignOrigin)
            }
            _ => Ok(CookieScope::of(host, self.secure)),
        }
    }

    pub(crate) fn socket(&self, host: &str) -> String {
        let scheme = if self.secure { "wss" } else { "ws" };
        format!("{scheme}://{host}")
    }

    pub(crate) fn secure(&self) -> bool {
        self.secure
    }
}

// Browsers keep cookies by host name, ignore the port, and send them to every port.
pub(crate) struct CookieScope {
    suffix: String,
}

impl CookieScope {
    fn of(host: &str, secure: bool) -> Self {
        let default_port = if secure { "443" } else { "80" };
        let port = host.rsplit_once(':').map_or(default_port, |(_, port)| port);
        Self {
            suffix: format!("_{port}"),
        }
    }

    pub(crate) fn receive(&self, headers: &mut HeaderMap) {
        let kept: Vec<String> = headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .filter_map(|pair| {
                let (name, value) = pair.trim().split_once('=')?;
                Some(format!("{}={value}", name.strip_suffix(&self.suffix)?))
            })
            .collect();
        headers.remove(header::COOKIE);
        if !kept.is_empty()
            && let Ok(value) = HeaderValue::from_str(&kept.join("; "))
        {
            headers.insert(header::COOKIE, value);
        }
    }

    pub(crate) fn send(&self, headers: &mut HeaderMap) {
        let scoped: Vec<HeaderValue> = headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .filter_map(|value| {
                let (name, rest) = value.split_once('=')?;
                HeaderValue::from_str(&format!("{name}{}={rest}", self.suffix)).ok()
            })
            .collect();
        headers.remove(header::SET_COOKIE);
        for value in scoped {
            headers.append(header::SET_COOKIE, value);
        }
    }
}

pub(crate) struct TokenCookie;

impl TokenCookie {
    const NAME: &str = "explore_token";

    pub(crate) fn read(headers: &HeaderMap) -> Option<&str> {
        cookie(headers, Self::NAME)
    }

    pub(crate) fn set(token: &str, secure: bool) -> Option<HeaderValue> {
        let secure = if secure { "; Secure" } else { "" };
        HeaderValue::from_str(&format!(
            "{}={token}; Path=/; HttpOnly; SameSite=Lax{secure}",
            Self::NAME
        ))
        .ok()
    }
}

pub(crate) fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(name)?.strip_prefix('='))
}

#[cfg(test)]
#[path = "access.tests.rs"]
mod tests;
