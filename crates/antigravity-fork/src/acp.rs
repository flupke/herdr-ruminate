use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use agent_fork::{ForkCommand, Launcher, ProcessStamp, terminate_child};
use review_run_ahead::{ForkEnd, RunAheadLog, TokenUsage};
use serde_json::{Value, json};

const REQUEST_LIMIT: Duration = Duration::from_secs(30);
const CLOSE_LIMIT: Duration = Duration::from_secs(2);
// Unix: a process the fork started inherits its output pipes and may hold them open after
// the fork ended.
const OUTPUT_WAIT: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct TurnWait {
    over: Mutex<bool>,
    changed: Condvar,
}

impl TurnWait {
    fn finish(&self) {
        *self.over.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    pub(crate) fn wait(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        let mut over = self.over.lock().unwrap_or_else(PoisonError::into_inner);
        while !*over {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            over = self
                .changed
                .wait_timeout(over, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        true
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ForkedSession {
    pub(crate) session_id: String,
    pub(crate) current_model: Option<String>,
    pub(crate) available_models: Vec<String>,
}

type PendingMap = Mutex<HashMap<u64, mpsc::Sender<Result<Value, String>>>>;

pub(crate) struct AcpSession {
    stamp: ProcessStamp,
    next_id: AtomicU64,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    pending: Arc<PendingMap>,
    child: Mutex<Option<Child>>,
    reader_done: Mutex<Option<mpsc::Receiver<()>>>,
}

impl AcpSession {
    pub(crate) fn spawn(
        launcher: &Launcher,
        command: ForkCommand,
        log: RunAheadLog,
    ) -> Result<Self, String> {
        let mut child = launcher
            .spawn_child(command)
            .map_err(|error| format!("cannot start `agy acp`: {error}"))?;
        let stamp = ProcessStamp::read(child.id());
        let stdin = Arc::new(Mutex::new(child.stdin.take()));
        let stdout = child
            .stdout
            .take()
            .ok_or("`agy acp` started without stdout")?;
        if let Some(stderr) = child.stderr.take() {
            thread::spawn(move || for _ in BufReader::new(stderr).lines() {});
        }
        let pending: Arc<PendingMap> = Arc::default();
        let (done_tx, reader_done) = mpsc::channel();
        {
            let (stdin, pending) = (Arc::clone(&stdin), Arc::clone(&pending));
            thread::spawn(move || {
                read_loop(stdout, &stdin, &pending, &log);
                let _ = done_tx.send(());
            });
        }
        Ok(Self {
            stamp,
            next_id: AtomicU64::new(1),
            stdin,
            pending,
            child: Mutex::new(Some(child)),
            reader_done: Mutex::new(Some(reader_done)),
        })
    }

    pub(crate) fn stamp(&self) -> ProcessStamp {
        self.stamp
    }

    pub(crate) fn initialize(&self) -> Result<(), String> {
        let result = self.request(
            "initialize",
            &json!({
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": {"name": "herdr-progressive-reviewer", "version": env!("CARGO_PKG_VERSION")},
            }),
            Some(REQUEST_LIMIT),
        )?;
        let can_fork = result
            .pointer("/agentCapabilities/sessionCapabilities/fork")
            .or_else(|| result.pointer("/agentCapabilities/session_capabilities/fork"))
            .is_some();
        if !can_fork {
            return Err(
                "Antigravity CLI's ACP server does not advertise session/fork support".into(),
            );
        }
        Ok(())
    }

    pub(crate) fn fork(&self, session: &str, cwd: &Path) -> Result<ForkedSession, String> {
        let result = self.request(
            "session/fork",
            &json!({"sessionId": session, "cwd": cwd}),
            Some(REQUEST_LIMIT),
        )?;
        let session_id = result
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "Antigravity CLI's ACP server named no forked session".to_owned())?;
        let current_model = result
            .pointer("/models/currentModelId")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let available_models = result
            .pointer("/models/availableModels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|model| model.get("modelId").and_then(Value::as_str))
            .map(str::to_owned)
            .collect();
        Ok(ForkedSession {
            session_id,
            current_model,
            available_models,
        })
    }

    pub(crate) fn set_model(&self, session: &str, model: &str) -> Result<(), String> {
        self.request(
            "session/set_model",
            &json!({"sessionId": session, "modelId": model}),
            Some(REQUEST_LIMIT),
        )
        .map(|_| ())
    }

    pub(crate) fn start_prompt(
        self: &Arc<Self>,
        session: &str,
        prompt: String,
        ended: Box<dyn FnOnce(ForkEnd) + Send>,
    ) -> Arc<TurnWait> {
        let wait = Arc::new(TurnWait::default());
        let (acp, session, turn_wait) = (Arc::clone(self), session.to_owned(), Arc::clone(&wait));
        thread::spawn(move || {
            let outcome = acp.request(
                "session/prompt",
                &json!({
                    "sessionId": session,
                    "prompt": [{"type": "text", "text": prompt}],
                }),
                None,
            );
            let end = prompt_end(outcome);
            turn_wait.finish();
            ended(end);
        });
        wait
    }

    pub(crate) fn cancel(&self, session: &str) {
        let _ = write_json(
            &self.stdin,
            &json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": {"sessionId": session},
            }),
        );
    }

    pub(crate) fn close_and_stop(&self, session: Option<&str>) {
        if let Some(session) = session {
            let _ = self.request(
                "session/close",
                &json!({"sessionId": session}),
                Some(CLOSE_LIMIT),
            );
        }
        drop(
            self.stdin
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
        if let Some(mut child) = self
            .child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            terminate_child(&mut child, self.stamp);
        }
        if let Some(reader_done) = self
            .reader_done
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = reader_done.recv_timeout(OUTPUT_WAIT);
        }
        drain_pending(&self.pending);
    }

    fn request(
        &self,
        method: &str,
        params: &Value,
        limit: Option<Duration>,
    ) -> Result<Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, tx);
        if let Err(error) = write_json(
            &self.stdin,
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        ) {
            self.pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
            return Err(error);
        }
        let received = match limit {
            Some(limit) => rx.recv_timeout(limit).map_err(|_| {
                format!(
                    "`agy acp` did not answer `{method}` within {} s",
                    limit.as_secs()
                )
            }),
            None => rx
                .recv()
                .map_err(|_| format!("`agy acp` closed before answering `{method}`")),
        };
        if received.is_err() {
            self.pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&id);
        }
        received?
    }
}

impl Drop for AcpSession {
    fn drop(&mut self) {
        self.close_and_stop(None);
    }
}

fn read_loop(
    stdout: std::process::ChildStdout,
    stdin: &Mutex<Option<ChildStdin>>,
    pending: &PendingMap,
    log: &RunAheadLog,
) {
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        dispatch_message(&message, stdin, pending, log);
    }
    drain_pending(pending);
}

fn drain_pending(pending: &PendingMap) {
    let waiters: Vec<_> = pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .drain()
        .map(|(_, tx)| tx)
        .collect();
    for tx in waiters {
        let _ = tx.send(Err("`agy acp` exited".into()));
    }
}

fn dispatch_message(
    message: &Value,
    stdin: &Mutex<Option<ChildStdin>>,
    pending: &PendingMap,
    log: &RunAheadLog,
) {
    let has_method = message.get("method").and_then(Value::as_str);
    let id = message.get("id");
    match (id, has_method) {
        (Some(id), Some(method)) => handle_server_request(id, method, message, stdin, log),
        (Some(id), None) => deliver_response(id, message, pending),
        _ => {}
    }
}

fn deliver_response(id: &Value, message: &Value, pending: &PendingMap) {
    let Some(id) = id.as_u64() else {
        return;
    };
    let Some(tx) = pending
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id)
    else {
        return;
    };
    let answer = if let Some(error) = message.get("error") {
        let text = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("ACP error");
        Err(text.to_owned())
    } else {
        Ok(message.get("result").cloned().unwrap_or(Value::Null))
    };
    let _ = tx.send(answer);
}

fn handle_server_request(
    id: &Value,
    method: &str,
    message: &Value,
    stdin: &Mutex<Option<ChildStdin>>,
    log: &RunAheadLog,
) {
    let params = message.get("params").unwrap_or(&Value::Null);
    if method == "session/request_permission" {
        let result = permission_decision(params, log);
        let _ = write_json(
            stdin,
            &json!({"jsonrpc": "2.0", "id": id, "result": result}),
        );
        return;
    }
    let _ = write_json(
        stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": -32601, "message": format!("unsupported client method {method}")},
        }),
    );
}

fn permission_decision(params: &Value, log: &RunAheadLog) -> Value {
    let tool_call = params.get("toolCall").unwrap_or(&Value::Null);
    let name = tool_call
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let args = tool_call
        .get("args")
        .or_else(|| tool_call.get("rawInput"))
        .unwrap_or(&Value::Null);
    if let Some(reason) = antigravity_hooks::tool_refusal(name, args) {
        let session = params
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        log.write(&format!("the fork {session} was refused {name}: {reason}"));
        return reject_outcome(params);
    }
    let option_id = pick_option(params, "allow").unwrap_or("allow_once");
    json!({"outcome": {"outcome": "selected", "optionId": option_id}})
}

fn reject_outcome(params: &Value) -> Value {
    if let Some(option_id) = pick_option(params, "reject") {
        json!({"outcome": {"outcome": "selected", "optionId": option_id}})
    } else {
        json!({"outcome": {"outcome": "cancelled"}})
    }
}

fn pick_option<'a>(params: &'a Value, kind_prefix: &str) -> Option<&'a str> {
    params
        .get("options")
        .and_then(Value::as_array)?
        .iter()
        .find(|option| {
            option
                .get("kind")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind.starts_with(kind_prefix))
        })
        .and_then(|option| option.get("optionId").and_then(Value::as_str))
}

fn write_json(stdin: &Mutex<Option<ChildStdin>>, value: &Value) -> Result<(), String> {
    let mut line = serde_json::to_string(value).map_err(|error| error.to_string())?;
    line.push('\n');
    let mut guard = stdin.lock().unwrap_or_else(PoisonError::into_inner);
    let writer = guard.as_mut().ok_or("`agy acp` stdin is closed")?;
    writer
        .write_all(line.as_bytes())
        .and_then(|()| writer.flush())
        .map_err(|error| format!("cannot write to `agy acp`: {error}"))
}

fn prompt_end(outcome: Result<Value, String>) -> ForkEnd {
    match outcome {
        Ok(result) => {
            let stop_reason = result
                .get("stopReason")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let usage = result
                .get("usage")
                .map_or_else(TokenUsage::default, parse_usage);
            let finished = stop_reason == "end_turn";
            let exit = match stop_reason {
                "end_turn" => "its turn completed".to_owned(),
                "cancelled" => "its turn was cancelled".to_owned(),
                other => format!("its turn ended with {other}"),
            };
            ForkEnd {
                exit,
                usage,
                finished,
            }
        }
        Err(error) => ForkEnd {
            exit: format!("its turn failed: {error}"),
            usage: TokenUsage::default(),
            finished: false,
        },
    }
}

// Antigravity ACP reports `inputTokens` excluding `cachedReadTokens` (`totalTokens == inputTokens
// + cachedReadTokens + outputTokens`, with `thoughtTokens` included in `outputTokens`).
fn parse_usage(usage: &Value) -> TokenUsage {
    let count = |name: &str| usage.get(name).and_then(Value::as_u64).unwrap_or(0);
    TokenUsage {
        input: count("inputTokens"),
        cache_creation: count("cachedWriteTokens"),
        cache_read: count("cachedReadTokens"),
        output: count("outputTokens"),
    }
}

#[cfg(test)]
#[path = "acp.tests.rs"]
mod tests;
