use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecursiveMode, Watcher};

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Map, Value, json};

pub(super) struct ScriptedAgent {
    turns: PathBuf,
    port: u16,
    returned: u64,
}

impl ScriptedAgent {
    pub(super) fn new(turns: PathBuf, port: u16) -> Self {
        Self {
            turns,
            port,
            returned: 0,
        }
    }

    fn turns(&self) -> Result<Vec<Value>> {
        let Ok(entries) = std::fs::read_dir(&self.turns) else {
            return Ok(Vec::new());
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .collect();
        paths.sort();
        paths
            .iter()
            .map(|path| {
                serde_json::from_slice(&std::fs::read(path)?)
                    .with_context(|| format!("unreadable turn {}", path.display()))
            })
            .collect()
    }

    pub(super) fn next_turn(&mut self, after: Option<u64>, guard: Duration) -> Result<Value> {
        self.next_turn_watching(after, guard, || {})
    }

    fn next_turn_watching(
        &mut self,
        after: Option<u64>,
        guard: Duration,
        watching: impl FnOnce(),
    ) -> Result<Value> {
        let after = after.unwrap_or(self.returned);
        std::fs::create_dir_all(&self.turns)?;
        let (written, writes) = mpsc::channel();
        // notify reports reading a watched file as an access event.
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            if event.is_ok_and(|event| {
                matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_))
            }) {
                let _ = written.send(());
            }
        })?;
        watcher.watch(&self.turns, RecursiveMode::NonRecursive)?;
        let deadline = Instant::now() + guard;
        let mut watching = Some(watching);
        loop {
            let turns = self.turns()?;
            if let Some(turn) = turns.iter().find(|turn| number(turn) == after + 1) {
                self.returned = number(turn);
                return Ok(turn.clone());
            }
            if let Some(watching) = watching.take() {
                watching();
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() || writes.recv_timeout(remaining).is_err() {
                bail!(
                    "the reviewer sent no turn after turn {after} in {} ms; the latest is {}",
                    guard.as_millis(),
                    turns.last().map_or(0, number)
                );
            }
        }
    }

    pub(super) fn reply(&self, turn: u64, tool: &str, mut arguments: Value) -> Result<Value> {
        let turns = self.turns()?;
        let latest = turns
            .last()
            .context("the reviewer has not sent a prompt yet")?;
        ensure!(
            number(latest) == turn,
            "turn {turn} is stale; latest is {}",
            number(latest)
        );
        let source = if tool == "revise-question" {
            turns
                .iter()
                .rev()
                .find(|turn| turn["kind"] != "comments" && turn["access"].is_string())
                .context("no Explore turn to revise a question of")?
        } else {
            latest
        };
        if arguments.get("review").is_none() {
            Identity::of(source)?.fill(tool, &mut arguments)?;
        }
        self.call(tool, &arguments)
    }

    pub(super) fn reply_as_fork(
        &self,
        prompt: &str,
        tool: &str,
        mut arguments: Value,
    ) -> Result<Value> {
        if arguments.get("review").is_none() {
            Identity::of_prompt(prompt)?.fill(tool, &mut arguments)?;
        }
        self.call(tool, &arguments)
    }

    fn call(&self, tool: &str, arguments: &Value) -> Result<Value> {
        let wire_tag = tool.replace('-', "_");
        let mut map = arguments.as_object().cloned().unwrap_or_default();
        let access = map
            .remove("review")
            .unwrap_or_else(|| Value::String(String::new()));
        let body = if tool == "submit-conclusion" {
            json!({
                "access": access,
                "tool": wire_tag,
                "conclusion": Value::Object(map),
            })
        } else {
            map.insert("access".into(), access);
            map.insert("tool".into(), Value::String(wire_tag));
            Value::Object(map)
        };
        self.post(&body)
    }

    fn post(&self, body: &Value) -> Result<Value> {
        let body = serde_json::to_vec(body)?;
        let mut stream = TcpStream::connect(("127.0.0.1", self.port))
            .context("the reviewer's API endpoint is not listening")?;
        stream.set_read_timeout(Some(Duration::from_secs(30)))?;
        write!(
            stream,
            "POST /call HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            self.port,
            body.len()
        )?;
        stream.write_all(&body)?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        let (head, payload) = response
            .split_once("\r\n\r\n")
            .context("the API endpoint sent no HTTP body")?;
        let status = head.lines().next().unwrap_or_default();
        if !status.contains(" 200 ") {
            bail!("API call failed: {status}: {payload}");
        }
        let reply: Value = serde_json::from_str(payload.trim())
            .with_context(|| format!("unexpected API reply: {payload}"))?;
        if let Some(ok) = reply.get("ok") {
            Ok(json!({
                "isError": false,
                "content": [{"type": "text", "text": ok.to_string()}],
            }))
        } else if let Some(error) = reply.get("error").and_then(Value::as_str) {
            Ok(json!({
                "isError": true,
                "content": [{"type": "text", "text": error}],
            }))
        } else {
            Ok(reply)
        }
    }
}

fn number(turn: &Value) -> u64 {
    turn["turn"].as_u64().unwrap_or(0)
}

struct Identity {
    access: Value,
    round: Value,
    request: Value,
    checkpoint: Value,
    answer: Value,
}

impl Identity {
    fn of(turn: &Value) -> Result<Self> {
        ensure!(
            turn["delivered"] == true,
            "turn {} was not delivered: {}",
            number(turn),
            turn["error"]
        );
        ensure!(
            turn["access"].is_string(),
            "turn {} is an {} prompt; it takes no reply",
            number(turn),
            turn["kind"].as_str().unwrap_or("unknown")
        );
        Ok(Self {
            access: turn["access"].clone(),
            round: turn["round"].clone(),
            request: turn["request"].clone(),
            checkpoint: turn["checkpoint"].clone(),
            answer: turn["answer"]["id"].clone(),
        })
    }

    fn of_prompt(prompt: &str) -> Result<Self> {
        let line = |label: &str| {
            super::forks::prompt_line(prompt, label)
                .map(Value::String)
                .with_context(|| format!("the fork's prompt names no {label:?}"))
        };
        Ok(Self {
            access: line("Explore review access: ")?,
            round: line("Explore round: ")?,
            request: line("Explore request: ")?,
            checkpoint: json!({
                "review_unit": line("Review unit: ")?,
                "checkpoint": line("Checkpoint: ")?,
                "base": super::forks::prompt_line(prompt, "Base: "),
            }),
            answer: line("Answer ID: ")?,
        })
    }

    fn fill(&self, tool: &str, arguments: &mut Value) -> Result<()> {
        let object = arguments
            .as_object_mut()
            .context("reply arguments must be an object")?;
        object
            .entry("review")
            .or_insert_with(|| self.access.clone());
        let fields = match tool {
            "submit-question" => object
                .entry("update")
                .or_insert_with(|| json!({}))
                .as_object_mut()
                .context("submit-question needs an update object")?,
            "submit-conclusion" => object,
            "revise-question" => {
                let revision = object
                    .entry("revision")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .context("revise-question needs a revision object")?;
                revision
                    .entry("instance")
                    .or_insert_with(|| self.round.clone());
                revision
                    .entry("checkpoint")
                    .or_insert_with(|| self.checkpoint.clone());
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.fill_turn(fields);
        Ok(())
    }

    fn fill_turn(&self, fields: &mut Map<String, Value>) {
        fields
            .entry("instance")
            .or_insert_with(|| self.round.clone());
        fields
            .entry("request")
            .or_insert_with(|| self.request.clone());
        fields
            .entry("checkpoint")
            .or_insert_with(|| self.checkpoint.clone());
        if let Some(interpretation) = fields
            .get_mut("interpretation")
            .and_then(Value::as_object_mut)
        {
            interpretation
                .entry("answer")
                .or_insert_with(|| self.answer.clone());
        }
    }
}

#[cfg(test)]
#[path = "agent.tests.rs"]
mod tests;
