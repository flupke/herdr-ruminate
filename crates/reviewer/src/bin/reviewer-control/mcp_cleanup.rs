use std::fs::{self, Permissions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use fs2::FileExt as _;
use serde_json::Value;
use toml_edit::{DocumentMut, Item};

use super::help;

const LEGACY_SERVER: &str = "herdr_reviewer";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Client {
    Codex,
    Claude,
    Antigravity,
}

impl Client {
    const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Antigravity];

    fn path(self) -> Result<PathBuf, String> {
        match self {
            Self::Codex => Ok(env_or_home("CODEX_HOME", ".codex")?.join("config.toml")),
            Self::Claude => Ok(env_or_home("CLAUDE_CONFIG_DIR", "")?.join(".claude.json")),
            Self::Antigravity => std::env::var_os("HOME")
                .map(|home| PathBuf::from(home).join(".gemini/config/mcp_config.json"))
                .ok_or_else(|| "HOME must be set".to_owned()),
        }
    }
}

impl FromStr for Client {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "codex" => Ok(Self::Codex),
            "claude" => Ok(Self::Claude),
            "antigravity" => Ok(Self::Antigravity),
            _ => Err("Expected codex, claude or antigravity".into()),
        }
    }
}

pub(super) fn run(args: &[String]) -> eyre::Result<()> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{}", help::MCP_CLEANUP);
        return Ok(());
    }
    let clients = match args {
        [] => Client::ALL.to_vec(),
        [client] => vec![client.parse::<Client>().map_err(eyre::Report::msg)?],
        _ => {
            return Err(eyre::eyre!(
                "usage: reviewer-control mcp-cleanup [codex|claude|antigravity]"
            ));
        }
    };
    let mut failed = false;
    for client in clients {
        let path = client.path().map_err(eyre::Report::msg)?;
        match remove_from(client, &path) {
            Ok(true) => eprintln!(
                "{}: removed legacy {LEGACY_SERVER} MCP registration",
                path.display()
            ),
            Ok(false) => {}
            Err(error) => {
                failed = true;
                eprintln!("MCP cleanup for {}: {error}", path.display());
            }
        }
    }
    if failed {
        eyre::bail!("Some legacy MCP registrations could not be removed; see the errors above");
    }
    Ok(())
}

fn env_or_home(variable: &str, default: &str) -> Result<PathBuf, String> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(default)))
        .ok_or_else(|| format!("{variable} or HOME must be set"))
}

fn remove_from(client: Client, path: &Path) -> Result<bool, String> {
    let Some(parent) = path.parent() else {
        return Ok(false);
    };
    if !parent.exists() {
        return Ok(false);
    }
    let lock = fs::File::open(parent).map_err(|error| error.to_string())?;
    lock.lock_exclusive().map_err(|error| error.to_string())?;
    let Some((original, permissions)) = read_if_exists(path)? else {
        return Ok(false);
    };
    let updated = match client {
        Client::Codex => remove_from_codex(&original)?,
        Client::Claude | Client::Antigravity => remove_from_json(&original)?,
    };
    let Some(updated) = updated else {
        return Ok(false);
    };
    write_atomically(path, &original, &updated, permissions)?;
    Ok(true)
}

fn read_if_exists(path: &Path) -> Result<Option<(String, Permissions)>, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => metadata,
        Ok(_) => return Err("Configuration is not a regular file; left unchanged".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let original = fs::read_to_string(path).map_err(|error| error.to_string())?;
    Ok(Some((original, metadata.permissions())))
}

fn remove_from_codex(original: &str) -> Result<Option<String>, String> {
    let mut document = original
        .parse::<DocumentMut>()
        .map_err(|_| "Invalid TOML; configuration was left unchanged")?;
    let Some(servers) = document
        .get_mut("mcp_servers")
        .and_then(Item::as_table_like_mut)
    else {
        return Ok(None);
    };
    if servers.remove(LEGACY_SERVER).is_none() {
        return Ok(None);
    }
    if servers.is_empty() {
        document.remove("mcp_servers");
    }
    Ok(Some(document.to_string()))
}

fn remove_from_json(original: &str) -> Result<Option<String>, String> {
    if original.trim().is_empty() {
        return Ok(None);
    }
    let mut document: Value = serde_json::from_str(original)
        .map_err(|_| "Invalid JSON; configuration was left unchanged")?;
    let Some(servers) = document
        .as_object_mut()
        .and_then(|root| root.get_mut("mcpServers"))
        .and_then(Value::as_object_mut)
    else {
        return Ok(None);
    };
    if servers.remove(LEGACY_SERVER).is_none() {
        return Ok(None);
    }
    Ok(Some(format!(
        "{}\n",
        serde_json::to_string_pretty(&document).expect("a JSON value serializes")
    )))
}

fn write_atomically(
    path: &Path,
    original: &str,
    updated: &str,
    permissions: Permissions,
) -> Result<(), String> {
    let parent = path.parent().expect("configuration has a parent");
    let mut temporary =
        tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    temporary
        .write_all(updated.as_bytes())
        .map_err(|error| error.to_string())?;
    temporary
        .as_file()
        .set_permissions(permissions)
        .map_err(|error| error.to_string())?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|error| error.to_string())?;
    let current = fs::read_to_string(path).map_err(|error| error.to_string())?;
    if current != original {
        return Err("Configuration changed during cleanup; retry after saving it".into());
    }
    temporary.persist(path).map_err(|error| error.to_string())?;
    Ok(())
}
