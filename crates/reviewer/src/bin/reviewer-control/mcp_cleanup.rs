use std::fs::{self, Permissions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use fs2::FileExt as _;
use serde_json::Value;
use toml_edit::{DocumentMut, Item};

use super::help;

const LEGACY_SERVER: &str = "herdr_reviewer";

// herdr-bowtie's agy judge takes a user rule only when it names a subcommand.
const GRANTED_COMMANDS: [&str; 8] = [
    "get-new-messages",
    "list-threads",
    "get-thread",
    "reply",
    "submit-question",
    "submit-conclusion",
    "revise-question",
    "agents",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Client {
    Codex,
    Claude,
    Antigravity,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Cleanup {
    CodexMcpServer,
    JsonMcpServer,
    AntigravityGrants(Grants),
}

/// What becomes of Antigravity's grants of the reviewer's tools: an install grants
/// reviewer-control's commands in place of the old MCP tools, an uninstall grants none.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Grants {
    Install,
    Uninstall,
}

impl Cleanup {
    fn report(self) -> String {
        match self {
            Self::CodexMcpServer | Self::JsonMcpServer => {
                format!("removed legacy {LEGACY_SERVER} MCP registration")
            }
            Self::AntigravityGrants(Grants::Install) => format!(
                "replaced the legacy {LEGACY_SERVER} MCP tool grants with grants of \
                 reviewer-control's commands"
            ),
            Self::AntigravityGrants(Grants::Uninstall) => {
                "removed the grants of the reviewer's tools".to_owned()
            }
        }
    }
}

impl Client {
    const ALL: [Self; 3] = [Self::Codex, Self::Claude, Self::Antigravity];

    fn cleanups(self, grants: Grants) -> Result<Vec<(PathBuf, Cleanup)>, String> {
        Ok(match self {
            Self::Codex => vec![(
                env_or_home("CODEX_HOME", ".codex")?.join("config.toml"),
                Cleanup::CodexMcpServer,
            )],
            Self::Claude => vec![(
                env_or_home("CLAUDE_CONFIG_DIR", "")?.join(".claude.json"),
                Cleanup::JsonMcpServer,
            )],
            Self::Antigravity => {
                let home = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .ok_or_else(|| "HOME must be set".to_owned())?;
                vec![
                    (
                        home.join(".gemini/config/mcp_config.json"),
                        Cleanup::JsonMcpServer,
                    ),
                    (
                        home.join(".gemini/antigravity-cli/settings.json"),
                        Cleanup::AntigravityGrants(grants),
                    ),
                ]
            }
        })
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
    let (grants, clients) = parse(args)?;
    let mut failed = false;
    for client in clients {
        for (path, cleanup) in client.cleanups(grants).map_err(eyre::Report::msg)? {
            failed |= !clean_and_report(cleanup, &path);
        }
    }
    if failed {
        eyre::bail!("Some legacy MCP registrations could not be removed; see the errors above");
    }
    Ok(())
}

fn parse(args: &[String]) -> eyre::Result<(Grants, Vec<Client>)> {
    let (grants, args) = match args {
        [first, rest @ ..] if first == "--uninstall" => (Grants::Uninstall, rest),
        _ => (Grants::Install, args),
    };
    let clients = match args {
        [] => Client::ALL.to_vec(),
        [client] => vec![client.parse::<Client>().map_err(eyre::Report::msg)?],
        _ => {
            return Err(eyre::eyre!(
                "usage: reviewer-control mcp-cleanup [--uninstall] [codex|claude|antigravity]"
            ));
        }
    };
    Ok((grants, clients))
}

fn clean_and_report(cleanup: Cleanup, path: &Path) -> bool {
    match clean(cleanup, path) {
        Ok(true) => eprintln!("{}: {}", path.display(), cleanup.report()),
        Ok(false) => {}
        Err(error) => {
            eprintln!("MCP cleanup for {}: {error}", path.display());
            return false;
        }
    }
    true
}

fn env_or_home(variable: &str, default: &str) -> Result<PathBuf, String> {
    std::env::var_os(variable)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(default)))
        .ok_or_else(|| format!("{variable} or HOME must be set"))
}

fn clean(cleanup: Cleanup, path: &Path) -> Result<bool, String> {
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
    let updated = match cleanup {
        Cleanup::CodexMcpServer => remove_from_codex(&original)?,
        Cleanup::JsonMcpServer => remove_from_json(&original)?,
        Cleanup::AntigravityGrants(grants) => replace_antigravity_grants(&original, grants)?,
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
    edit_json(original, |document| {
        document
            .as_object_mut()
            .and_then(|root| root.get_mut("mcpServers"))
            .and_then(Value::as_object_mut)
            .is_some_and(|servers| servers.remove(LEGACY_SERVER).is_some())
    })
}

fn replace_antigravity_grants(original: &str, grants: Grants) -> Result<Option<String>, String> {
    edit_json(original, |document| {
        let Some(allow) = document
            .pointer_mut("/permissions/allow")
            .and_then(Value::as_array_mut)
        else {
            return false;
        };
        let before = allow.len();
        allow.retain(|rule| {
            !rule.as_str().is_some_and(|rule| {
                is_legacy_grant(rule) || grants == Grants::Uninstall && is_cli_grant(rule)
            })
        });
        if allow.len() == before {
            return false;
        }
        if grants == Grants::Uninstall {
            return true;
        }
        for command in GRANTED_COMMANDS {
            let grant = cli_grant(command);
            if !allow.iter().any(|rule| rule.as_str() == Some(&grant)) {
                allow.push(Value::String(grant));
            }
        }
        true
    })
}

fn cli_grant(command: &str) -> String {
    format!("command(reviewer-control {command})")
}

fn is_cli_grant(rule: &str) -> bool {
    GRANTED_COMMANDS
        .iter()
        .any(|command| rule == cli_grant(command))
}

fn is_legacy_grant(rule: &str) -> bool {
    rule.strip_prefix("mcp(")
        .and_then(|rest| rest.strip_prefix(LEGACY_SERVER))
        .is_some_and(|rest| rest == ")" || rest.starts_with('/'))
}

fn edit_json(
    original: &str,
    edit: impl FnOnce(&mut Value) -> bool,
) -> Result<Option<String>, String> {
    if original.trim().is_empty() {
        return Ok(None);
    }
    let mut document: Value = serde_json::from_str(original)
        .map_err(|_| "Invalid JSON; configuration was left unchanged")?;
    if !edit(&mut document) {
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
