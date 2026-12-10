use std::ffi::OsStr;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use herdr_client::client::EventCanceller;
use herdr_client::protocol::PaneId;
use serde::Deserialize;

const PROGRAM: &str = "herdr-bowtie";

// `herdr-bowtie human-reviews start|finish --replace`'s status for a terminal without one of its
// agents.
const NOT_A_WORKER: i32 = 4;

const USAGE: &str = "herdr-bowtie: usage:";

const POLL: Duration = Duration::from_millis(50);

// A process the command left behind may keep its output open.
const OUTPUT_LIMIT: Duration = Duration::from_secs(1);

#[derive(Clone, Debug)]
pub struct HerdrBowtie {
    programs: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Swap {
    Start,
    Finish,
}

impl Swap {
    fn subcommand(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Finish => "finish",
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum Replacement {
    Replaced(PaneId),
    NotAWorker,
}

#[derive(Deserialize)]
struct Printed {
    terminal: PaneId,
}

impl HerdrBowtie {
    pub fn installed() -> Self {
        let on_path = std::env::var_os("PATH").unwrap_or_default();
        let data = std::env::var_os("XDG_DATA_HOME")
            .filter(|home| !home.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")));
        Self::among(&on_path, data)
    }

    pub fn at(program: PathBuf) -> Self {
        Self {
            programs: vec![program],
        }
    }

    pub fn absent() -> Self {
        Self {
            programs: Vec::new(),
        }
    }

    fn among(path: &OsStr, data: Option<PathBuf>) -> Self {
        let on_path = std::env::split_paths(path).map(|folder| folder.join(PROGRAM));
        let in_data = data.map(|data| data.join(PROGRAM).join("bin").join(PROGRAM));
        Self {
            programs: on_path.chain(in_data).collect(),
        }
    }

    fn program(&self) -> Option<&PathBuf> {
        self.programs.iter().find(|program| program.is_file())
    }

    pub fn is_installed(&self) -> bool {
        self.program().is_some()
    }

    pub(crate) fn replace(
        &self,
        swap: Swap,
        terminal: &PaneId,
        limit: Duration,
        stop: &EventCanceller,
    ) -> Result<Replacement, String> {
        let Some(program) = self.program() else {
            return Ok(Replacement::NotAWorker);
        };
        let mut child = Command::new(program)
            .args(["human-reviews", swap.subcommand(), "--replace", &terminal.0])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("herdr-bowtie could not run: {error}"))?;
        let printed = read(child.stdout.take());
        let complained = read(child.stderr.take());
        let status = wait(&mut child, limit, stop)?;
        let printed = printed.recv_timeout(OUTPUT_LIMIT).unwrap_or_default();
        match status.code() {
            Some(0) => serde_json::from_str(printed.trim())
                .map(|Printed { terminal }| Replacement::Replaced(terminal))
                .map_err(|error| {
                    format!("herdr-bowtie replaced the agent but named no terminal: {error}")
                }),
            Some(NOT_A_WORKER) => Ok(Replacement::NotAWorker),
            _ => {
                let complained = complained.recv_timeout(OUTPUT_LIMIT).unwrap_or_default();
                let reason = complained.trim();
                if reason.starts_with(USAGE) {
                    return Ok(Replacement::NotAWorker);
                }
                Err(if reason.is_empty() {
                    format!("herdr-bowtie did not replace the agent ({status})")
                } else {
                    reason.to_owned()
                })
            }
        }
    }
}

fn read(output: Option<impl Read + Send + 'static>) -> mpsc::Receiver<String> {
    let (sender, read) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut output) = output {
            let _ = output.read_to_end(&mut bytes);
        }
        let _ = sender.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    read
}

fn wait(
    child: &mut Child,
    limit: Duration,
    stop: &EventCanceller,
) -> Result<std::process::ExitStatus, String> {
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => return Err(format!("herdr-bowtie could not run: {error}")),
        }
        let failure = if stop.is_cancelled() {
            Some(crate::STOPPED.to_owned())
        } else if Instant::now() >= deadline {
            Some(format!(
                "herdr-bowtie did not answer within {} s: look at its task",
                limit.as_secs()
            ))
        } else {
            None
        };
        if let Some(failure) = failure {
            let _ = child.kill();
            let _ = child.wait();
            return Err(failure);
        }
        thread::sleep(POLL);
    }
}

#[cfg(test)]
#[path = "herdr_bowtie.tests.rs"]
mod tests;
