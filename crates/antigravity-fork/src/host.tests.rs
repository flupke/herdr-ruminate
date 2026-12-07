use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use agent_fork::{ForkCommand, Wrapper};
use agent_hooks::{AgentHooks, HookDirectory};
use herdr_client::memory::InMemoryAgents;
use herdr_client::protocol::Agent;
use review_run_ahead::{ForkHost, ForkPoint, ForkStart, ForkWaits, RunAheadLog};

use super::AntigravityForks;
use crate::fields;

fn antigravity_agent(session: Option<&str>) -> Agent {
    serde_json::from_value(serde_json::json!({
        "pane_id": "pane-1",
        "tab_id": "tab-1",
        "workspace_id": "ws-1",
        "agent": "antigravity",
        "agent_status": "idle",
        "agent_session": session.map(|value| serde_json::json!({
            "source": "herdr-reviewer.session",
            "agent": "antigravity",
            "kind": "session_id",
            "value": value,
        })),
    }))
    .unwrap()
}

fn passthrough_wrapper(dir: &std::path::Path) -> Wrapper {
    let path = dir.join("wrapper.sh");
    fs::write(&path, "#!/bin/sh\nshift\nexec \"$@\"\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    Wrapper {
        program: path,
        arguments: Vec::new(),
    }
}

fn fake_agy_script(dir: &std::path::Path, record_path: &std::path::Path) -> PathBuf {
    let path = dir.join("fake-agy.py");
    let script = format!(
        r#"#!/usr/bin/env python3
import sys, json

record = {record_path:?}
if len(sys.argv) >= 2 and sys.argv[1] == "conversations":
    with open(record, "a") as out:
        out.write(json.dumps({{"cleaned": sys.argv[1:]}}) + "\n")
    sys.exit(0)

for line in sys.stdin:
    msg = json.loads(line)
    mid = msg.get("id")
    method = msg.get("method")
    if method == "initialize":
        resp = {{"jsonrpc": "2.0", "id": mid, "result": {{"protocolVersion": 1, "agentCapabilities": {{"sessionCapabilities": {{"fork": {{}}}}}}}}}}
    elif method == "session/fork":
        resp = {{"jsonrpc": "2.0", "id": mid, "result": {{"sessionId": "fork-123"}}}}
    elif method == "session/set_model":
        with open(record, "a") as out:
            out.write(json.dumps({{"set_model": msg["params"]}}) + "\n")
        resp = {{"jsonrpc": "2.0", "id": mid, "result": {{}}}}
    elif method == "session/prompt":
        req_write = {{"jsonrpc": "2.0", "id": 100, "method": "session/request_permission", "params": {{
            "sessionId": "fork-123",
            "toolCall": {{"name": "write_file", "args": {{"Path": "/tmp/nope"}}}},
            "options": [{{"optionId": "allow_once", "kind": "allow_once"}}, {{"optionId": "reject_once", "kind": "reject_once"}}]
        }}}}
        sys.stdout.write(json.dumps(req_write) + "\n")
        sys.stdout.flush()
        ans_write = json.loads(sys.stdin.readline())
        with open(record, "a") as out:
            out.write(json.dumps({{"perm_write": ans_write["result"]}}) + "\n")
        resp = {{"jsonrpc": "2.0", "id": mid, "result": {{
            "stopReason": "end_turn",
            "usage": {{"inputTokens": 100, "outputTokens": 25, "cachedReadTokens": 40, "cachedWriteTokens": 5}}
        }}}}
    elif method == "session/close":
        resp = {{"jsonrpc": "2.0", "id": mid, "result": {{}}}}
    else:
        continue
    sys.stdout.write(json.dumps(resp) + "\n")
    sys.stdout.flush()
"#,
        record_path = record_path.to_string_lossy()
    );
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn create_start_and_discard_drive_acp_guard_permissions_mark_fork_and_clean_up() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tempfile::tempdir().unwrap();
    let hook_dir = HookDirectory::for_server(runtime.path(), std::path::Path::new("/tmp/hc.sock"));
    let hooks = Arc::new(AgentHooks::listen(&hook_dir).unwrap());
    let agents = Arc::new(InMemoryAgents::default());
    let forks = AntigravityForks::new(
        agents,
        passthrough_wrapper(dir.path()),
        RunAheadLog::at(None),
        ForkWaits::default(),
        Some(Arc::clone(&hooks)),
    );

    let record_path = dir.path().join("record.jsonl");
    let fake_agy = fake_agy_script(dir.path(), &record_path);
    let brain = dir.path().join("brain");
    fs::create_dir_all(&brain).unwrap();
    let command = ForkCommand {
        program: fake_agy,
        arguments: vec![OsString::from("acp"), OsString::from("--stdio")],
        directory: dir.path().to_owned(),
        environment: std::env::vars_os().collect(),
    };
    let point = ForkPoint {
        session: "parent-1".into(),
        entry: Some("1".into()),
        model: Some("gemini-4-carbon-low".into()),
        host: fields::point(&brain, dir.path(), &command),
    };

    let created = forks.create(&point).expect("fork created via ACP");
    assert_eq!(created.session, "fork-123");
    assert!(hooks.root().is_antigravity_fork("fork-123"));

    let (ended_tx, ended_rx) = mpsc::channel();
    forks
        .start(
            ForkStart {
                point: &point,
                fork: created.trace(),
            },
            "Answer Q1".into(),
            Box::new(move |end| {
                let _ = ended_tx.send(end);
            }),
        )
        .expect("fork turn started");

    let end = ended_rx
        .recv_timeout(Duration::from_secs(10))
        .expect("fork turn completed");
    assert!(end.finished);
    assert_eq!(end.usage.input, 100);
    assert_eq!(end.usage.output, 25);
    assert_eq!(end.usage.cache_read, 40);
    assert_eq!(end.usage.cache_creation, 5);

    let (done_tx, done_rx) = mpsc::channel();
    forks.discard(
        created.trace(),
        Box::new(move || {
            let _ = done_tx.send(());
        }),
    );
    done_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(!hooks.root().is_antigravity_fork("fork-123"));

    let recorded = fs::read_to_string(&record_path).unwrap();
    assert!(
        recorded.contains("\"modelId\": \"gemini-4-carbon-low\""),
        "model was propagated to ACP fork: {recorded}"
    );
    assert!(
        recorded.contains("\"optionId\": \"reject_once\""),
        "write_file permission was rejected by ACP guard: {recorded}"
    );
    assert!(
        recorded.contains("\"cleaned\": [\"conversations\", \"clean\", \"--yes\", \"fork-123\"]"),
        "discard ran agy conversations clean: {recorded}"
    );
}

#[test]
fn reports_unforkable_without_hooks_or_session() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tempfile::tempdir().unwrap();
    let hook_dir = HookDirectory::for_server(runtime.path(), std::path::Path::new("/tmp/hc.sock"));
    let hooks = Arc::new(AgentHooks::listen(&hook_dir).unwrap());
    let agents = Arc::new(InMemoryAgents::default());
    let without_hooks = AntigravityForks::new(
        Arc::clone(&agents) as Arc<dyn herdr_client::protocol::AgentHost>,
        passthrough_wrapper(dir.path()),
        RunAheadLog::at(None),
        ForkWaits::default(),
        None,
    );
    assert!(
        without_hooks
            .unforkable(&antigravity_agent(Some("conv-1")))
            .is_some_and(|why| why.contains("hooks"))
    );

    let with_hooks = AntigravityForks::new(
        agents,
        passthrough_wrapper(dir.path()),
        RunAheadLog::at(None),
        ForkWaits::default(),
        Some(hooks),
    );
    assert!(
        with_hooks
            .unforkable(&antigravity_agent(None))
            .is_some_and(|why| why.contains("no session"))
    );
}
