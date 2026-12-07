use std::path::{Path, PathBuf};

use agent_fork::{ForkCommand, ProcessStamp};
use review_run_ahead::HostFields;

const BRAIN: &str = "antigravity_brain";
const HOME: &str = "antigravity_home";
const PROGRAM: &str = "antigravity_program";
const COMMAND: &str = "antigravity_command";
const PROCESS: &str = "antigravity_process";

pub(crate) fn point(brain: &Path, home: &Path, command: &ForkCommand) -> HostFields {
    let mut fields = HostFields::default();
    fields.set(BRAIN, brain);
    fields.set(HOME, home);
    fields.set(COMMAND, command);
    fields
}

pub(crate) fn fork(brain: &Path, home: &Path, program: &Path, stamp: ProcessStamp) -> HostFields {
    let mut fields = HostFields::default();
    fields.set(BRAIN, brain);
    fields.set(HOME, home);
    fields.set(PROGRAM, program);
    fields.set(PROCESS, stamp);
    fields
}

pub(crate) fn brain(fields: &HostFields) -> Option<PathBuf> {
    fields.get(BRAIN)
}

pub(crate) fn home(fields: &HostFields) -> Option<PathBuf> {
    fields.get(HOME)
}

pub(crate) fn program(fields: &HostFields) -> Option<PathBuf> {
    fields.get(PROGRAM)
}

pub(crate) fn command(fields: &HostFields) -> Option<ForkCommand> {
    fields.get(COMMAND)
}

pub(crate) fn process(fields: &HostFields) -> Option<ProcessStamp> {
    fields.get(PROCESS)
}

pub fn owns(fields: &HostFields) -> bool {
    fields.has(BRAIN)
}

#[cfg(test)]
#[path = "fields.tests.rs"]
mod tests;
