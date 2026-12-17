use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct Wrapper {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
}

#[cfg(target_os = "linux")]
pub fn run_wrapper(parent: u32, program: &OsStr, arguments: &[OsString]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    // SIGTERM rather than SIGKILL: Claude Code closes its MCP servers itself on SIGTERM.
    if let Err(error) = nix::sys::prctl::set_pdeathsig(nix::sys::signal::Signal::SIGTERM) {
        return error.into();
    }
    // Linux sends no parent-death signal for a parent that died before prctl armed it.
    if u32::try_from(nix::unistd::getppid().as_raw()).ok() != Some(parent) {
        return std::io::Error::other("the reviewer that started this fork is gone");
    }
    std::process::Command::new(program).args(arguments).exec()
}

#[cfg(not(target_os = "linux"))]
pub fn run_wrapper(_parent: u32, _program: &OsStr, _arguments: &[OsString]) -> std::io::Error {
    std::io::Error::other("forks run only on Linux, which has a parent-death signal")
}
