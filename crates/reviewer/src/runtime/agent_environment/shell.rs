use std::collections::hash_map::RandomState;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

use crossbeam_channel::bounded;
use rustix::process::{Pid, Signal, kill_process_group, setsid};

pub(super) const DUMP_ENV: &str = "HERDR_REVIEWER_DUMP_ENV";
pub(super) const PROBE_SHELL: &str = "HERDR_REVIEWER_PROBE_SHELL";
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_PROBE_BYTES: usize = 2 * 1024 * 1024;
const START_PREFIX: &[u8] = b"HERDR_REVIEWER_ENV_START:";
const END_PREFIX: &[u8] = b"HERDR_REVIEWER_ENV_END:";

#[derive(Debug)]
pub(super) struct ProbeError {
    shell: OsString,
    reason: ProbeFailure,
}

#[derive(Debug)]
enum ProbeFailure {
    Spawn(io::Error),
    TimedOut(Duration),
    OutputTooLarge,
    Read(io::Error),
    Ended(Option<ExitStatus>),
}

#[derive(Debug)]
enum ReadError {
    OutputTooLarge,
    Io(io::Error),
    Incomplete,
}

enum CollectError {
    TimedOut,
    Read(ReadError),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Could not load shell environment from {}: ",
            Path::new(&self.shell).display()
        )?;
        match &self.reason {
            ProbeFailure::Spawn(error) | ProbeFailure::Read(error) => write!(formatter, "{error}"),
            ProbeFailure::TimedOut(timeout) => {
                write!(formatter, "timed out after {}s", timeout.as_secs())
            }
            ProbeFailure::OutputTooLarge => write!(formatter, "output exceeded 2 MiB"),
            ProbeFailure::Ended(Some(status)) => match (status.code(), status.signal()) {
                (Some(0) | None, None) => {
                    write!(formatter, "exited without returning its environment")
                }
                (Some(code), _) => write!(formatter, "exited with status {code}"),
                (None, Some(signal)) => write!(formatter, "terminated by signal {signal}"),
            },
            ProbeFailure::Ended(None) => {
                write!(formatter, "exited without returning its environment")
            }
        }
    }
}

pub(super) fn maybe_handle_probe() {
    if let Some(shell) = env::var_os(PROBE_SHELL).filter(|value| !value.is_empty()) {
        // Detach the pane's controlling PTY before an interactive shell can open `/dev/tty` or
        // steal the foreground process group, and put the shell in its own process group.
        let _ = setsid();
        let Ok(program) = env::current_exe() else {
            std::process::exit(127);
        };
        let _ = shell_command(&shell, &program)
            .env_remove(PROBE_SHELL)
            .exec();
        std::process::exit(127);
    }
    let Some(nonce) = env::var_os(DUMP_ENV).filter(|value| !value.is_empty()) else {
        return;
    };
    let mut stdout = io::stdout().lock();
    let _ = write_dump(&mut stdout, nonce.as_bytes(), env::vars_os());
    let _ = stdout.flush();
    std::process::exit(0);
}

pub(super) fn read(program: &Path) -> Result<Vec<(OsString, OsString)>, ProbeError> {
    let shell = env::var_os("SHELL")
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| OsString::from("/bin/sh"));
    let mut command = Command::new(program);
    command.env(PROBE_SHELL, &shell);
    read_command(&shell, &mut command, PROBE_TIMEOUT)
}

fn read_command(
    shell: &OsStr,
    command: &mut Command,
    timeout: Duration,
) -> Result<Vec<(OsString, OsString)>, ProbeError> {
    let fail = |reason| ProbeError {
        shell: shell.to_os_string(),
        reason,
    };
    let nonce = random_nonce();
    let mut child = command
        .env(DUMP_ENV, &nonce)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| fail(ProbeFailure::Spawn(error)))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| fail(ProbeFailure::Ended(None)))?;
    let collected = collect_payload(stdout, &nonce, timeout);
    let status = finish_child(&mut child, collected.is_err());
    match collected {
        Ok(payload) => Ok(process_environment::parse(&payload)),
        Err(CollectError::TimedOut) => Err(fail(ProbeFailure::TimedOut(timeout))),
        Err(CollectError::Read(ReadError::OutputTooLarge)) => {
            Err(fail(ProbeFailure::OutputTooLarge))
        }
        Err(CollectError::Read(ReadError::Io(error))) => Err(fail(ProbeFailure::Read(error))),
        Err(CollectError::Read(ReadError::Incomplete)) => Err(fail(ProbeFailure::Ended(status))),
    }
}

fn collect_payload(
    mut stdout: impl Read + Send + 'static,
    nonce: &str,
    timeout: Duration,
) -> Result<Vec<u8>, CollectError> {
    let (sender, receiver) = bounded(1);
    let nonce = nonce.to_owned();
    thread::spawn(move || {
        let payload = read_until_markers(&mut stdout, &nonce, MAX_PROBE_BYTES);
        let _ = sender.send(payload);
    });
    match receiver.recv_timeout(timeout) {
        Ok(result) => result.map_err(CollectError::Read),
        Err(_) => Err(CollectError::TimedOut),
    }
}

fn finish_child(child: &mut Child, kill_group: bool) -> Option<ExitStatus> {
    if kill_group {
        if let Ok(raw) = i32::try_from(child.id())
            && let Some(pid) = Pid::from_raw(raw)
        {
            let _ = kill_process_group(pid, Signal::KILL);
        }
        let _ = child.kill();
    } else if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
    }
    child.wait().ok()
}

fn read_until_markers(
    reader: &mut impl Read,
    nonce: &str,
    limit: usize,
) -> Result<Vec<u8>, ReadError> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 8192];
    loop {
        let remaining = limit.saturating_sub(buffer.len());
        if remaining == 0 {
            return Err(ReadError::OutputTooLarge);
        }
        let count = remaining.min(chunk.len());
        let read = match reader.read(&mut chunk[..count]) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(ReadError::Io(error)),
        };
        if read == 0 {
            return extract(&buffer, nonce)
                .map(<[u8]>::to_vec)
                .ok_or(ReadError::Incomplete);
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(payload) = extract(&buffer, nonce) {
            return Ok(payload.to_vec());
        }
    }
}

fn write_dump(
    output: &mut impl Write,
    nonce: &[u8],
    variables: impl IntoIterator<Item = (OsString, OsString)>,
) -> io::Result<()> {
    output.write_all(&marker(START_PREFIX, nonce))?;
    for (name, value) in variables {
        if name != DUMP_ENV && name != PROBE_SHELL {
            output.write_all(name.as_bytes())?;
            output.write_all(b"=")?;
            output.write_all(value.as_bytes())?;
            output.write_all(b"\0")?;
        }
    }
    output.write_all(&marker(END_PREFIX, nonce))
}

fn marker(prefix: &[u8], nonce: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(prefix.len() + nonce.len() + 1);
    bytes.extend_from_slice(prefix);
    bytes.extend_from_slice(nonce);
    bytes.push(0);
    bytes
}

fn extract<'a>(output: &'a [u8], nonce: &str) -> Option<&'a [u8]> {
    let start = marker(START_PREFIX, nonce.as_bytes());
    let end = marker(END_PREFIX, nonce.as_bytes());
    let after_start = find_subslice(output, &start)? + start.len();
    let tail = output.get(after_start..)?;
    let before_end = find_subslice(tail, &end)?;
    Some(&tail[..before_end])
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[derive(Clone, Copy)]
enum ShellKind {
    PosixInteractive,
    Fish,
    PosixLogin,
}

impl ShellKind {
    fn from_shell(shell: &OsStr) -> Self {
        // zsh and bash source ~/.zshrc and ~/.bashrc only in interactive shells; -l also loads login profiles.
        match Path::new(shell).file_name().and_then(OsStr::to_str) {
            Some("zsh" | "bash" | "ksh") => Self::PosixInteractive,
            Some("fish") => Self::Fish,
            _ => Self::PosixLogin,
        }
    }

    fn flag(self) -> &'static str {
        match self {
            Self::PosixInteractive | Self::Fish => "-lic",
            Self::PosixLogin => "-lc",
        }
    }

    fn exec_line(self, program: &Path) -> OsString {
        let mut line = b"exec '".to_vec();
        for &byte in program.as_os_str().as_bytes() {
            match (self, byte) {
                (Self::Fish, b'\'') => line.extend_from_slice(br"\'"),
                (Self::Fish, b'\\') => line.extend_from_slice(br"\\"),
                (_, b'\'') => line.extend_from_slice(br"'\''"),
                (_, other) => line.push(other),
            }
        }
        line.push(b'\'');
        OsString::from_vec(line)
    }
}

fn shell_command(shell: &OsStr, program: &Path) -> Command {
    let kind = ShellKind::from_shell(shell);
    let mut command = Command::new(shell);
    command.arg(kind.flag()).arg(kind.exec_line(program));
    command
}

fn random_nonce() -> String {
    let first = hash_word(1);
    let second = hash_word(2);
    format!("{first:016x}{second:016x}")
}

fn hash_word(tag: u64) -> u64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u64(tag);
    hasher.finish()
}

#[cfg(test)]
#[path = "shell.tests.rs"]
mod tests;
