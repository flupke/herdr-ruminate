use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use agent_fork::{Exit, ForkOutput};
use review_run_ahead::{ForkEnd, TokenUsage};
use serde_json::Value;

use crate::settings::GUARD_MARK;

pub(crate) struct StreamTally {
    // Claude Code's `stream-json` sends a message as one event per content block, each with the
    // message's usage.
    messages: HashMap<String, TokenUsage>,
    submits: HashSet<String>,
    answered: Arc<Signal>,
    finished: bool,
    guarded: bool,
    unguarded: Arc<Unguarded>,
    ended: Box<dyn FnOnce(ForkEnd) + Send>,
}

#[derive(Default)]
pub(crate) struct Unguarded(Mutex<UnguardedState>);

#[derive(Default)]
struct UnguardedState {
    found: bool,
    stop: Option<Box<dyn FnOnce() + Send>>,
}

impl Unguarded {
    pub(crate) fn arm(&self, stop: Box<dyn FnOnce() + Send>) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if state.found {
            drop(state);
            std::thread::spawn(stop);
        } else {
            state.stop = Some(stop);
        }
    }

    fn found(&self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.found = true;
        if let Some(stop) = state.stop.take() {
            drop(state);
            std::thread::spawn(stop);
        }
    }

    fn is_found(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).found
    }
}

#[derive(Debug, Default)]
pub(crate) struct Signal {
    set: Mutex<bool>,
    changed: Condvar,
}

impl Signal {
    fn set(&self) {
        *self.set.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    pub(crate) fn wait(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        let mut set = self.set.lock().unwrap_or_else(PoisonError::into_inner);
        while !*set {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            set = self
                .changed
                .wait_timeout(set, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

impl StreamTally {
    pub(crate) fn new(ended: Box<dyn FnOnce(ForkEnd) + Send>) -> Self {
        Self {
            messages: HashMap::new(),
            submits: HashSet::new(),
            answered: Arc::default(),
            finished: false,
            guarded: false,
            unguarded: Arc::default(),
            ended,
        }
    }

    pub(crate) fn unguarded(&self) -> Arc<Unguarded> {
        Arc::clone(&self.unguarded)
    }

    pub(crate) fn submit_answered(&self) -> Arc<Signal> {
        Arc::clone(&self.answered)
    }

    fn blocks(event: &Value) -> impl Iterator<Item = &Value> {
        event
            .pointer("/message/content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    }

    fn usage(&self) -> TokenUsage {
        let mut total = TokenUsage::default();
        for usage in self.messages.values() {
            total += *usage;
        }
        total
    }
}

impl ForkOutput for StreamTally {
    fn line(&mut self, line: &str) {
        let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
            return;
        };
        match event.get("type").and_then(serde_json::Value::as_str) {
            Some("assistant") => {
                let submits = Self::blocks(&event)
                    .filter(|block| is_submit_tool(block))
                    .filter_map(|block| block.get("id").and_then(Value::as_str));
                self.submits.extend(submits.map(str::to_owned));
                let id = event
                    .pointer("/message/id")
                    .and_then(serde_json::Value::as_str);
                let usage = event.pointer("/message/usage");
                if let (Some(id), Some(usage)) = (id, usage) {
                    let count = |name: &str| {
                        usage
                            .get(name)
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0)
                    };
                    self.messages.insert(
                        id.to_owned(),
                        TokenUsage {
                            input: count("input_tokens"),
                            cache_creation: count("cache_creation_input_tokens"),
                            cache_read: count("cache_read_input_tokens"),
                            output: count("output_tokens"),
                        },
                    );
                }
            }
            Some("user") => {
                let answered = Self::blocks(&event).any(|block| {
                    block.get("type").and_then(Value::as_str) == Some("tool_result")
                        && block
                            .get("tool_use_id")
                            .and_then(Value::as_str)
                            .is_some_and(|id| self.submits.contains(id))
                });
                if answered {
                    self.answered.set();
                }
            }
            Some("result") => self.finished = true,
            Some("system") => match event.get("subtype").and_then(Value::as_str) {
                Some("hook_response") => {
                    self.guarded |= event
                        .get("stderr")
                        .and_then(Value::as_str)
                        .is_some_and(|stderr| stderr.lines().any(|line| line.trim() == GUARD_MARK));
                }
                Some("init") if !self.guarded => self.unguarded.found(),
                _ => {}
            },
            _ => {}
        }
    }

    fn ended(self: Box<Self>, exit: Exit) {
        self.answered.set();
        let exit = if self.unguarded.is_found() {
            format!("{exit}, stopped: it started without its guard's settings")
        } else {
            exit.to_string()
        };
        let end = ForkEnd {
            exit,
            usage: self.usage(),
            finished: self.finished,
        };
        (self.ended)(end);
    }
}

fn is_submit_tool(block: &Value) -> bool {
    if block.get("type").and_then(Value::as_str) != Some("tool_use") {
        return false;
    }
    let Some(name) = block.get("name").and_then(Value::as_str) else {
        return false;
    };
    if name == "Bash" {
        return block
            .pointer("/input/command")
            .and_then(Value::as_str)
            .is_some_and(fork_guard::is_submit_command);
    }
    // The fake agent's `CallTool` carries only a tool name, with no `input`.
    fork_guard::is_submit_command(name)
}

#[cfg(test)]
#[path = "stream.tests.rs"]
mod tests;
