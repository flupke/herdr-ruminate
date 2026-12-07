use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use notify::{RecursiveMode, Watcher};
use serde_json::Value;

#[derive(Clone, Debug)]
pub(crate) struct Transcripts {
    brain: PathBuf,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct LastEntry {
    pub(crate) entry: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) ends_turn: bool,
}

impl Transcripts {
    pub(crate) fn at(brain: PathBuf) -> Self {
        Self { brain }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.brain
    }

    fn find(&self, session: &str) -> Option<PathBuf> {
        let path = self
            .brain
            .join(session)
            .join(".system_generated/logs/transcript.jsonl");
        path.is_file().then_some(path)
    }

    pub(crate) fn last_entry(&self, session: &str) -> Option<LastEntry> {
        let file = fs::File::open(self.find(session)?).ok()?;
        let mut last = LastEntry::default();
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            update_last(&mut last, &value);
        }
        Some(last)
    }

    pub(crate) fn turn_end(&self, session: &str, wait: Duration) -> Option<LastEntry> {
        let deadline = Instant::now() + wait;
        let (sender, changes) = mpsc::channel();
        let watcher = self.find(session).and_then(|path| {
            let directory = path.parent()?.to_owned();
            let mut watcher =
                notify::recommended_watcher(move |change: notify::Result<notify::Event>| {
                    if change
                        .as_ref()
                        .is_ok_and(|change| change.paths.contains(&path))
                    {
                        let _ = sender.send(());
                    }
                })
                .ok()?;
            watcher
                .watch(&directory, RecursiveMode::NonRecursive)
                .ok()?;
            Some(watcher)
        });
        match watcher {
            Some(_watching) => self.turn_end_on(session, deadline, &changes),
            None => self.last_entry(session),
        }
    }

    fn turn_end_on(
        &self,
        session: &str,
        deadline: Instant,
        changes: &mpsc::Receiver<()>,
    ) -> Option<LastEntry> {
        loop {
            let last = self.last_entry(session)?;
            let left = deadline.saturating_duration_since(Instant::now());
            if last.ends_turn || left.is_zero() {
                return Some(last);
            }
            if changes.recv_timeout(left).is_err() {
                return self.last_entry(session);
            }
        }
    }
}

fn update_last(last: &mut LastEntry, value: &Value) {
    if let Some(step) = value.get("step_index").and_then(Value::as_u64) {
        last.entry = Some(step.to_string());
    }
    let kind = value.get("type").and_then(Value::as_str);
    let status = value.get("status").and_then(Value::as_str);
    let has_tool_calls = value
        .get("tool_calls")
        .and_then(Value::as_array)
        .is_some_and(|calls| !calls.is_empty());
    last.ends_turn = kind == Some("PLANNER_RESPONSE") && status == Some("DONE") && !has_tool_calls;
    if kind == Some("PLANNER_RESPONSE")
        && let Some(model) = value
            .get("model")
            .and_then(Value::as_str)
            .filter(|model| !model.is_empty())
    {
        last.model = Some(model.to_owned());
    }
}

#[cfg(test)]
#[path = "transcripts.tests.rs"]
mod tests;
