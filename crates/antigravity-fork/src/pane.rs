use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use agent_fork::ForkCommand;

const DEFAULT_GEMINI_DIR: &str = ".gemini";
const DEFAULT_APP_DATA_DIR: &str = "antigravity-cli";
const REVIEWER_PORT_ENV: &str = "HERDR_REVIEWER_PORT";

#[derive(Clone, Debug)]
pub(crate) struct PaneAntigravity {
    pub(crate) pid: u32,
    pub(crate) command: ForkCommand,
    pub(crate) home: PathBuf,
    pub(crate) brain: PathBuf,
    pub(crate) log_file: Option<PathBuf>,
    pub(crate) model: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct ParsedArgs {
    add_dirs: Vec<String>,
    gemini_dir: Option<String>,
    app_data_dir: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    remote_agent: bool,
}

impl ParsedArgs {
    fn acp_arguments(&self) -> Vec<OsString> {
        let mut args = vec![OsString::from("acp"), OsString::from("--stdio")];
        for dir in &self.add_dirs {
            args.push(OsString::from("--add-dir"));
            args.push(OsString::from(dir));
        }
        if let Some(dir) = &self.gemini_dir {
            args.push(OsString::from("--gemini-dir"));
            args.push(OsString::from(dir));
        }
        if let Some(dir) = &self.app_data_dir {
            args.push(OsString::from("--app-data-dir"));
            args.push(OsString::from(dir));
        }
        args
    }

    fn combined_model(&self) -> Option<String> {
        match (&self.model, &self.effort) {
            (Some(model), Some(effort)) => Some(format!("{model}-{effort}")),
            (Some(model), None) => Some(model.clone()),
            (None, _) => None,
        }
    }
}

impl PaneAntigravity {
    pub(crate) fn read(pid: u32) -> Result<Self, String> {
        let proc = PathBuf::from(format!("/proc/{pid}"));
        let read = |what: &str| format!("cannot read the agent's {what}");
        let program = fs::read_link(proc.join("exe")).map_err(|_| read("program"))?;
        let directory = fs::read_link(proc.join("cwd")).map_err(|_| read("directory"))?;
        let raw_cmdline = fs::read(proc.join("cmdline")).map_err(|_| read("command line"))?;
        let environment = process_environment::read(pid).map_err(|_| read("environment"))?;
        let cmdline: Vec<String> = raw_cmdline
            .split(|byte| *byte == 0)
            .filter(|argument| !argument.is_empty())
            .map(|argument| String::from_utf8_lossy(argument).into_owned())
            .collect();
        let parsed = parse_arguments(cmdline.get(1..).unwrap_or_default());
        if parsed.remote_agent {
            return Err(
                "the Antigravity CLI runs with --remote-agent, so run-ahead cannot fork it locally"
                    .into(),
            );
        }
        let home = env_path(&environment, "HOME").ok_or_else(|| {
            "the Antigravity CLI process has no HOME in its environment".to_owned()
        })?;
        let gemini_dir = parsed.gemini_dir.as_deref().unwrap_or(DEFAULT_GEMINI_DIR);
        let app_data_dir = parsed
            .app_data_dir
            .as_deref()
            .unwrap_or(DEFAULT_APP_DATA_DIR);
        let brain = home.join(gemini_dir).join(app_data_dir).join("brain");
        let log_file = find_log_file(&proc);
        let acp_env = sanitize_env(&environment);
        Ok(Self {
            pid,
            command: ForkCommand {
                program,
                arguments: parsed.acp_arguments(),
                directory,
                environment: acp_env,
            },
            home,
            brain,
            log_file,
            model: parsed.combined_model(),
        })
    }
}

fn parse_arguments(args: &[String]) -> ParsedArgs {
    let mut parsed = ParsedArgs::default();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--remote-agent" {
            parsed.remote_agent = true;
            continue;
        }
        if let Some(value) = take_flag(arg, &mut iter, "--add-dir") {
            parsed.add_dirs.push(value);
        } else if let Some(value) = take_flag(arg, &mut iter, "--gemini-dir")
            .or_else(|| take_flag(arg, &mut iter, "--gemini_dir"))
        {
            parsed.gemini_dir = Some(value);
        } else if let Some(value) = take_flag(arg, &mut iter, "--app-data-dir")
            .or_else(|| take_flag(arg, &mut iter, "--app_data_dir"))
        {
            parsed.app_data_dir = Some(value);
        } else if let Some(value) = take_flag(arg, &mut iter, "--model") {
            parsed.model = Some(value);
        } else if let Some(value) = take_flag(arg, &mut iter, "--effort") {
            parsed.effort = Some(value);
        }
    }
    parsed
}

fn take_flag<'a>(
    arg: &str,
    iter: &mut impl Iterator<Item = &'a String>,
    name: &str,
) -> Option<String> {
    if arg == name {
        return iter.next().cloned();
    }
    arg.strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('='))
        .map(str::to_owned)
}

// Strip inherited Antigravity session variables and terminal/pane variables so the background
// ACP server never talks to the parent conversation or impersonates the live pane in hooks.
// Preserve HERDR_REVIEWER_PORT so `reviewer-control` inside a fork reaches this reviewer.
fn sanitize_env(env: &[(OsString, OsString)]) -> Vec<(OsString, OsString)> {
    env.iter()
        .filter(|(key, _)| {
            let Some(name) = key.to_str() else {
                return true;
            };
            if name == REVIEWER_PORT_ENV {
                return true;
            }
            !name.starts_with("ANTIGRAVITY_")
                && !name.starts_with("HC_")
                && !name.starts_with("HERDR_")
        })
        .cloned()
        .collect()
}

fn env_path(env: &[(OsString, OsString)], name: &str) -> Option<PathBuf> {
    env.iter()
        .find(|(key, _)| key == name)
        .filter(|(_, value)| !value.is_empty())
        .map(|(_, value)| PathBuf::from(value))
}

// Antigravity CLI redirects its own fd 1 and fd 2 to its `cli-<timestamp>.log` file.
fn find_log_file(proc: &Path) -> Option<PathBuf> {
    for fd in ["2", "1"] {
        let Ok(target) = fs::read_link(proc.join("fd").join(fd)) else {
            continue;
        };
        if target.is_file() {
            return Some(target);
        }
    }
    None
}

#[cfg(test)]
#[path = "pane.tests.rs"]
mod tests;
