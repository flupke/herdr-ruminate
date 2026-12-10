use std::fmt;
use std::io;
use std::process::{Command, Output};
use std::time::Duration;

use serde::Deserialize;

const CERTIFICATE_WAIT: Duration = Duration::from_secs(120);

const MIN_VALIDITY: &str = "48h";

pub fn programs() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &[
            "tailscale",
            "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        ]
    } else {
        &["tailscale"]
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HttpsUnavailable {
    NoCli,
    NotEnabled,
    Denied,
    Failed(String),
}

impl fmt::Display for HttpsUnavailable {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoCli => output.write_str("the tailscale command is not installed"),
            Self::NotEnabled => output.write_str(
                "HTTPS certificates are off for this tailnet: turn on MagicDNS and HTTPS \
                 on the DNS page of the Tailscale admin console, then Retry",
            ),
            Self::Denied => output.write_str(
                "Tailscale gives HTTPS certificates only to root and its operator: run \
                 `sudo tailscale set --operator=$USER` once, then Retry",
            ),
            Self::Failed(reason) => write!(output, "Tailscale gave no HTTPS certificate: {reason}"),
        }
    }
}

pub fn domain() -> Result<String, HttpsUnavailable> {
    for program in programs() {
        match Command::new(program).args(["status", "--json"]).output() {
            Ok(output) => return domain_of(&output),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(HttpsUnavailable::Failed(error.to_string())),
        }
    }
    Err(HttpsUnavailable::NoCli)
}

pub async fn certificate(domain: &str) -> Result<Vec<u8>, HttpsUnavailable> {
    for program in programs() {
        let fetch = tokio::process::Command::new(program)
            .args([
                "cert",
                "--min-validity",
                MIN_VALIDITY,
                "--cert-file",
                "-",
                "--key-file",
                "-",
                domain,
            ])
            .kill_on_drop(true)
            .output();
        match tokio::time::timeout(CERTIFICATE_WAIT, fetch).await {
            Err(_) => {
                return Err(HttpsUnavailable::Failed(
                    "it took more than two minutes".into(),
                ));
            }
            Ok(Err(error)) if error.kind() == io::ErrorKind::NotFound => {}
            Ok(Err(error)) => return Err(HttpsUnavailable::Failed(error.to_string())),
            Ok(Ok(output)) => return certificate_of(output),
        }
    }
    Err(HttpsUnavailable::NoCli)
}

fn domain_of(output: &Output) -> Result<String, HttpsUnavailable> {
    #[derive(Deserialize)]
    struct Status {
        #[serde(rename = "CertDomains", default)]
        cert_domains: Option<Vec<String>>,
        #[serde(rename = "Self")]
        this_machine: Option<Peer>,
    }
    #[derive(Deserialize)]
    struct Peer {
        #[serde(rename = "DNSName")]
        dns_name: String,
    }
    if !output.status.success() {
        return Err(failure(output));
    }
    let status: Status = serde_json::from_slice(&output.stdout).map_err(|error| {
        HttpsUnavailable::Failed(format!("its status could not be read: {error}"))
    })?;
    let domains = status.cert_domains.unwrap_or_default();
    let name = status
        .this_machine
        .map(|machine| machine.dns_name.trim_end_matches('.').to_owned());
    domains
        .iter()
        .find(|domain| Some(domain.as_str()) == name.as_deref())
        .or_else(|| domains.first())
        .cloned()
        .ok_or(HttpsUnavailable::NotEnabled)
}

fn certificate_of(output: Output) -> Result<Vec<u8>, HttpsUnavailable> {
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    if error.to_ascii_lowercase().contains("access denied") {
        Err(HttpsUnavailable::Denied)
    } else {
        Err(failure(&output))
    }
}

fn failure(output: &Output) -> HttpsUnavailable {
    let error = String::from_utf8_lossy(&output.stderr);
    let reason = error
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map_or_else(|| output.status.to_string(), str::to_owned);
    HttpsUnavailable::Failed(reason)
}

#[cfg(test)]
mod tests;
