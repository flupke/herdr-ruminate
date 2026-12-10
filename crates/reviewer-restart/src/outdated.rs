use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use rustix::io::Errno;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use signal_hook::consts::SIGUSR1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Outdated {
    Restartable(u32),
    Unrestartable(u32),
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct Restarts {
    pub asked: Vec<u32>,
    pub unrestartable: Vec<u32>,
}

#[derive(Debug)]
struct Processes {
    root: PathBuf,
    uid: u32,
}

#[derive(Debug)]
struct Installed {
    path: PathBuf,
    file: (u64, u64),
}

#[derive(Debug, Eq, PartialEq)]
struct Status {
    uid: u32,
    catches_restart: bool,
}

pub fn restart_outdated(installed: &Path) -> io::Result<Restarts> {
    let processes = Processes::of_this_user();
    let installed = Installed::at(installed)?;
    let mut restarts = Restarts::default();
    for reviewer in processes.outdated(&installed)? {
        match reviewer {
            Outdated::Restartable(pid) => {
                if processes.ask_to_restart(pid, &installed)? {
                    restarts.asked.push(pid);
                }
            }
            Outdated::Unrestartable(pid) => restarts.unrestartable.push(pid),
        }
    }
    Ok(restarts)
}

impl Installed {
    fn at(path: &Path) -> io::Result<Self> {
        let path = fs::canonicalize(path)?;
        let metadata = fs::metadata(&path)?;
        Ok(Self {
            path,
            file: (metadata.dev(), metadata.ino()),
        })
    }
}

impl Processes {
    fn of_this_user() -> Self {
        Self {
            root: PathBuf::from("/proc"),
            uid: rustix::process::getuid().as_raw(),
        }
    }

    fn outdated(&self, installed: &Installed) -> io::Result<Vec<Outdated>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok())
            else {
                continue;
            };
            if let Some(reviewer) = self.reviewer(pid, installed) {
                found.push(reviewer);
            }
        }
        found.sort_by_key(|reviewer| match *reviewer {
            Outdated::Restartable(pid) | Outdated::Unrestartable(pid) => pid,
        });
        Ok(found)
    }

    // The process handle, opened before the check, keeps the signal from reaching another
    // process that took the ID of a reviewer that ended since the scan.
    fn ask_to_restart(&self, pid: u32, installed: &Installed) -> io::Result<bool> {
        let Some(process) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
            return Ok(false);
        };
        let handle = match pidfd_open(process, PidfdFlags::empty()) {
            Ok(handle) => handle,
            Err(Errno::SRCH) => return Ok(false),
            Err(error) => return Err(error.into()),
        };
        if self.reviewer(pid, installed) != Some(Outdated::Restartable(pid)) {
            return Ok(false);
        }
        match pidfd_send_signal(&handle, Signal::USR1) {
            Ok(()) => Ok(true),
            Err(Errno::SRCH) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    fn reviewer(&self, pid: u32, installed: &Installed) -> Option<Outdated> {
        let process = self.root.join(pid.to_string());
        let program = program(&fs::read(process.join("cmdline")).ok()?);
        if fs::canonicalize(process.join("cwd").join(program)).ok()? != installed.path {
            return None;
        }
        let status = Status::parse(&fs::read_to_string(process.join("status")).ok()?)?;
        if status.uid != self.uid {
            return None;
        }
        let running = fs::metadata(process.join("exe")).ok()?;
        if (running.dev(), running.ino()) == installed.file {
            return None;
        }
        Some(if status.catches_restart {
            Outdated::Restartable(pid)
        } else {
            Outdated::Unrestartable(pid)
        })
    }
}

fn program(cmdline: &[u8]) -> PathBuf {
    let first = cmdline.split(|byte| *byte == 0).next().unwrap_or_default();
    PathBuf::from(OsString::from_vec(first.to_vec()))
}

impl Status {
    fn parse(status: &str) -> Option<Self> {
        let field = |name: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
                .map(str::trim)
        };
        let uid = field("Uid")?.split_whitespace().next()?.parse().ok()?;
        let caught = u64::from_str_radix(field("SigCgt")?, 16).ok()?;
        Some(Self {
            uid,
            catches_restart: caught & (1 << (SIGUSR1 - 1)) != 0,
        })
    }
}

#[cfg(test)]
#[path = "outdated.tests.rs"]
mod tests;
