use std::path::Path;

use herdr_client::protocol::PaneProcess;

// herdr-bowtie starts Claude Code and Antigravity with a settings file of its `agents` folder, and
// Codex with a folder of its `prompts` one. Both folders are under the XDG directories of the
// machine the agent runs on, which may not be this one.
const OWN_ARGUMENTS: [(&str, &str); 2] = [("--settings", "agents"), ("--add-dir", "prompts")];
const HERDR_BOWTIE: &str = "herdr-bowtie";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StartedBy {
    HerdrBowtie,
    SomeoneElse,
    Unknown,
}

impl StartedBy {
    pub(crate) fn of(processes: &[PaneProcess]) -> Self {
        let mut commands = processes
            .iter()
            .filter_map(|process| process.argv.as_deref())
            .filter(|argv| !argv.is_empty())
            .peekable();
        if commands.peek().is_none() {
            Self::Unknown
        } else if commands.any(is_herdr_bowties) {
            Self::HerdrBowtie
        } else {
            Self::SomeoneElse
        }
    }
}

fn is_herdr_bowties(argv: &[String]) -> bool {
    argv.windows(2).any(|pair| {
        OWN_ARGUMENTS
            .iter()
            .any(|(option, folder)| pair[0] == *option && is_in(Path::new(&pair[1]), folder))
    })
}

fn is_in(path: &Path, folder: &str) -> bool {
    path.iter()
        .zip(path.iter().skip(1))
        .any(|(parent, child)| parent == HERDR_BOWTIE && child == folder)
}

#[cfg(test)]
#[path = "herdr_bowtie.tests.rs"]
mod tests;
