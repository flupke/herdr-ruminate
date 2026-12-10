use std::env;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use signal_hook::consts::SIGUSR1;

#[cfg(target_os = "linux")]
mod outdated;

#[cfg(target_os = "linux")]
pub use outdated::{Restarts, restart_outdated};

const RESTARTED: &str = "HERDR_REVIEWER_RESTARTED";

pub fn listen(requested: &Arc<AtomicBool>) -> io::Result<()> {
    signal_hook::flag::register(SIGUSR1, Arc::clone(requested))?;
    Ok(())
}

pub fn exec_again() -> io::Error {
    let mut arguments = env::args_os();
    let Some(program) = arguments.next() else {
        return io::Error::other("the reviewer has no program name to start again");
    };
    Command::new(program)
        .args(arguments)
        .env(RESTARTED, "1")
        .exec()
}

pub fn restarted() -> bool {
    env::var_os(RESTARTED).is_some()
}
