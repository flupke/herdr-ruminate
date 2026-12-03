mod shell;

// herdr-core starts every terminal with its server's environment, not the user's shell or agent:
// variables from ~/.zshrc, ~/.secrets or the agent pane, such as `TYPESAFE_API_KEY` or `EDITOR`,
// are missing.

use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::process::Command;

use hc_client::HcClient;
use herdr_client::protocol::AgentPort;

use super::host::{Arguments, HostKind, host_kind};

const KEPT: [&str; 14] = [
    "PWD",
    "OLDPWD",
    "_",
    "HOME",
    "XDG_STATE_HOME",
    "XDG_CONFIG_HOME",
    "TMPDIR",
    "TMP",
    "TEMP",
    "TEMPDIR",
    "NIX_BUILD_TOP",
    "SHLVL",
    "TERM",
    "COLORTERM",
];

const ADOPTED: &str = "HERDR_REVIEWER_ADOPTED_AGENT_ENVIRONMENT";
const SHELL_ENV_WARNING: &str = "HERDR_REVIEWER_SHELL_ENV_WARNING";

pub(super) fn adopt() -> Option<String> {
    shell::maybe_handle_probe();
    if host_kind(|name| env::var_os(name)) != Some(HostKind::HerdrCore) {
        return None;
    }
    if env::var_os(ADOPTED).is_some() {
        return env::var(SHELL_ENV_WARNING)
            .ok()
            .filter(|warning| !warning.is_empty());
    }
    let program = match env::current_exe() {
        Ok(program) => program,
        Err(error) => return Some(format!("Could not load shell environment: {error}")),
    };
    let agent = agent_variables();
    let (shell, warning) = if super::in_vision_session() {
        (Vec::new(), None)
    } else {
        match shell::read(&program) {
            Ok(variables) => (variables, None),
            Err(error) => (Vec::new(), Some(error.to_string())),
        }
    };
    let Some(mut environment) = adopted(env::vars_os(), agent, shell) else {
        return warning;
    };
    environment.insert(ADOPTED.into(), "1".into());
    if let Some(message) = &warning {
        environment.insert(SHELL_ENV_WARNING.into(), message.into());
    } else {
        environment.remove(OsStr::new(SHELL_ENV_WARNING));
    }
    let mut arguments = env::args_os();
    let mut command = Command::new(program);
    if let Some(name) = arguments.next() {
        command.arg0(name);
    }
    let error = command.args(arguments).env_clear().envs(environment).exec();
    warning.or_else(|| Some(format!("Could not apply shell environment: {error}")))
}

fn agent_variables() -> Vec<(OsString, OsString)> {
    let Some(agent) = Arguments::parse(env::args().skip(1))
        .ok()
        .and_then(|arguments| arguments.focused_terminal)
    else {
        return Vec::new();
    };
    let Some(pid) = HcClient::from_env()
        .and_then(|client| client.pane_process_info(&agent))
        .ok()
        .and_then(|info| info.foreground_process_group_id)
    else {
        return Vec::new();
    };
    process_environment::read(pid).unwrap_or_default()
}

fn is_kept(name: &OsStr) -> bool {
    name == ADOPTED
        || name == SHELL_ENV_WARNING
        || name == shell::DUMP_ENV
        || name == shell::PROBE_SHELL
        || KEPT.iter().any(|kept| name == *kept)
}

fn first_entries(
    variables: impl IntoIterator<Item = (OsString, OsString)>,
) -> BTreeMap<OsString, OsString> {
    // As `getenv` does, a process reads the first of a variable it has twice.
    let mut first = BTreeMap::new();
    for (name, value) in variables {
        if !is_kept(&name) {
            first.entry(name).or_insert(value);
        }
    }
    first
}

fn adopted(
    own: impl IntoIterator<Item = (OsString, OsString)>,
    agent: impl IntoIterator<Item = (OsString, OsString)>,
    shell: impl IntoIterator<Item = (OsString, OsString)>,
) -> Option<BTreeMap<OsString, OsString>> {
    let mut environment: BTreeMap<_, _> = own.into_iter().collect();
    let mut incoming = first_entries(agent);
    incoming.extend(first_entries(shell));
    let mut changed = false;
    for (name, value) in incoming {
        if environment.get(&name) != Some(&value) {
            environment.insert(name, value);
            changed = true;
        }
    }
    changed.then_some(environment)
}

#[cfg(test)]
#[path = "agent_environment.tests.rs"]
mod tests;
