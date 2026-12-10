use std::sync::Mutex;
use std::time::Duration;

use agent_hooks::{AgentHooks, Heard, HookDirectory, HookRoot, HookedAgent, OtherPrompts};
use herdr_client::protocol::PaneId;
use serde_json::{Value, json};

use super::{HookTarget, SessionLabel, hook};

const WAIT: Duration = Duration::from_secs(2);

#[derive(Default)]
struct RecordedLabels(Mutex<Vec<(String, String)>>);

impl SessionLabel for RecordedLabels {
    fn report(&self, pane: &PaneId, session: &str) -> herdr_client::Result<()> {
        self.0
            .lock()
            .unwrap()
            .push((pane.0.clone(), session.to_owned()));
        Ok(())
    }
}

fn setup() -> (tempfile::TempDir, HookRoot, HookDirectory, AgentHooks) {
    let runtime = tempfile::tempdir().unwrap();
    let directory = HookDirectory::for_server(runtime.path(), std::path::Path::new("/tmp/hc.sock"));
    let root = directory.root();
    let hooks = AgentHooks::listen(&directory).unwrap();
    (runtime, root, directory, hooks)
}

#[test]
fn session_start_records_the_pane_session_and_reports_label_when_leading_terminal() {
    let (_runtime, root, directory, _hooks) = setup();
    let labels = RecordedLabels::default();
    let pane = PaneId("pane-1".into());
    let target = HookTarget {
        pane: &pane,
        directory: &directory,
        session_label: Some(&labels),
        leads_terminal: true,
    };
    let payload = json!({
        "hookEventName": "SessionStart",
        "conversationId": "conv-1",
    });

    assert_eq!(
        hook(
            Some(&root),
            Some(&target),
            std::process::id(),
            payload.to_string().as_bytes(),
        ),
        None
    );

    let recorded = directory.hooked_sessions(&pane);
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].session, "conv-1");
    assert_eq!(recorded[0].process.pid, std::process::id());
    assert_eq!(
        *labels.0.lock().unwrap(),
        vec![("pane-1".to_owned(), "conv-1".to_owned())]
    );
}

#[test]
fn pre_invocation_zero_blocks_joined_resume_and_later_invocations_pass_through() {
    let (_runtime, root, directory, hooks) = setup();
    let pane = PaneId("pane-1".into());
    let target = HookTarget {
        pane: &pane,
        directory: &directory,
        session_label: None,
        leads_terminal: false,
    };
    let agent = HookedAgent::Pane {
        pane: pane.clone(),
        session: Some("conv-1".into()),
    };
    let expectation = hooks.expect_resume(&agent, "fork-1", "clear the input box");

    let continuation = json!({
        "hookEventName": "PreInvocation",
        "conversationId": "conv-1",
        "invocationNum": 1,
        "lastUserInput": "leftover /resume fork-1",
    });
    assert_eq!(
        hook(
            Some(&root),
            Some(&target),
            std::process::id(),
            continuation.to_string().as_bytes(),
        ),
        None
    );

    let joined = json!({
        "hookEventName": "PreInvocation",
        "conversationId": "conv-1",
        "invocationNum": 0,
        "lastUserInput": "leftover /resume fork-1",
    });
    let answer = hook(
        Some(&root),
        Some(&target),
        std::process::id(),
        joined.to_string().as_bytes(),
    )
    .expect("blocked response");
    let parsed: Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(parsed["terminationBehavior"], "terminate");
    assert_eq!(
        parsed["injectSteps"][0]["systemMessage"]["systemMessage"],
        ""
    );
    assert_eq!(
        parsed["injectSteps"][0]["systemMessage"]["metadata"]["user_markdown"],
        "clear the input box"
    );
    assert_eq!(
        expectation.wait(WAIT),
        Some(Heard::Blocked {
            prompt: "leftover /resume fork-1".into(),
        })
    );
}

#[test]
fn pre_invocation_zero_confirms_an_expected_prompt() {
    let (_runtime, root, directory, hooks) = setup();
    let pane = PaneId("pane-1".into());
    let target = HookTarget {
        pane: &pane,
        directory: &directory,
        session_label: None,
        leads_terminal: false,
    };
    let agent = HookedAgent::Pane {
        pane: pane.clone(),
        session: Some("conv-1".into()),
    };
    let expectation = hooks.expect_prompt(&agent, "Answer Q1", "blocked", OtherPrompts::Pass);

    let payload = json!({
        "hookEventName": "PreInvocation",
        "conversationId": "conv-1",
        "invocationNum": 0,
        "lastUserInput": "Answer Q1",
    });
    assert_eq!(
        hook(
            Some(&root),
            Some(&target),
            std::process::id(),
            payload.to_string().as_bytes(),
        ),
        None
    );
    assert_eq!(expectation.wait(WAIT), Some(Heard::Submitted));
}

fn decision_of(answer: Option<String>) -> Value {
    let answer = answer.expect("PreToolUse always answers with a decision");
    serde_json::from_str::<Value>(&answer).unwrap()["decision"].clone()
}

#[test]
fn pre_tool_use_allows_explicitly_outside_herdr_without_a_conversation_or_when_unreadable() {
    let (_runtime, root, _directory, _hooks) = setup();
    root.mark_antigravity_fork("fork-1").unwrap();
    let bare =
        json!({"hookEventName": "PreToolUse", "toolCall": {"name": "write_file"}}).to_string();
    let mistyped = json!({"hookEventName": "PreToolUse", "conversationId": 7}).to_string();
    let run_command = json!({
        "hookEventName": "PreToolUse",
        "conversationId": "live-1",
        "toolCall": {"name": "run_command", "args": {"CommandLine": "rm -rf /tmp/x"}},
    })
    .to_string();

    for (root, payload) in [
        (None, &bare),
        (Some(&root), &bare),
        (None, &run_command),
        (Some(&root), &mistyped),
    ] {
        assert_eq!(
            decision_of(hook(root, None, std::process::id(), payload.as_bytes())),
            "allow",
            "{payload}"
        );
    }
}

#[test]
fn pre_tool_use_guards_only_marked_antigravity_forks() {
    let (_runtime, root, _directory, _hooks) = setup();
    let write_call = |session: &str| {
        json!({
            "hookEventName": "PreToolUse",
            "conversationId": session,
            "toolCall": {
                "name": "write_file",
                "args": {"Path": "/tmp/a", "Content": "hi"},
            }
        })
        .to_string()
    };

    assert_eq!(
        decision_of(hook(
            Some(&root),
            None,
            std::process::id(),
            write_call("live-1").as_bytes()
        )),
        "allow"
    );

    root.mark_antigravity_fork("fork-1").unwrap();
    let denied = hook(
        Some(&root),
        None,
        std::process::id(),
        write_call("fork-1").as_bytes(),
    )
    .expect("deny decision");
    let denied: Value = serde_json::from_str(&denied).unwrap();
    assert_eq!(denied["decision"], "deny");
    assert!(denied["reason"].as_str().unwrap().contains("write_file"));

    let read_call = json!({
        "hookEventName": "PreToolUse",
        "conversationId": "fork-1",
        "toolCall": {
            "name": "read_file",
            "args": {"Path": "/tmp/a"},
        }
    })
    .to_string();
    assert_eq!(
        decision_of(hook(
            Some(&root),
            None,
            std::process::id(),
            read_call.as_bytes()
        )),
        "allow"
    );

    root.unmark_antigravity_fork("fork-1").unwrap();
    assert_eq!(
        decision_of(hook(
            Some(&root),
            None,
            std::process::id(),
            write_call("fork-1").as_bytes()
        )),
        "allow"
    );
}

#[test]
fn subagent_hooks_do_not_overwrite_pane_session_or_trigger_parent_expectations() {
    let (_runtime, root, directory, hooks) = setup();
    let labels = RecordedLabels::default();
    let pane = PaneId("pane-1".into());
    let target = HookTarget {
        pane: &pane,
        directory: &directory,
        session_label: Some(&labels),
        leads_terminal: true,
    };
    let agent = HookedAgent::Pane {
        pane: pane.clone(),
        session: Some("parent-1".into()),
    };
    let expectation = hooks.expect_resume(&agent, "fork-1", "clear the input box");

    for payload in [
        json!({
            "hookEventName": "SessionStart",
            "conversationId": "sub-1",
            "parentConversationId": "parent-1",
        }),
        json!({
            "hookEventName": "PreInvocation",
            "conversationId": "sub-1",
            "parentConversationId": "parent-1",
            "invocationNum": 0,
            "lastUserInput": "subagent prompt",
        }),
        json!({
            "hookEventName": "Stop",
            "conversationId": "sub-1",
            "parentConversationId": "parent-1",
        }),
    ] {
        assert_eq!(
            hook(
                Some(&root),
                Some(&target),
                std::process::id(),
                payload.to_string().as_bytes(),
            ),
            None
        );
    }

    assert!(directory.hooked_sessions(&pane).is_empty());
    assert!(labels.0.lock().unwrap().is_empty());
    assert_eq!(expectation.wait(Duration::ZERO), None);

    root.mark_antigravity_fork("fork-parent").unwrap();
    let subagent_write = json!({
        "hookEventName": "PreToolUse",
        "conversationId": "sub-of-fork",
        "parentConversationId": "fork-parent",
        "toolCall": {"name": "write_file", "args": {"Path": "/tmp/a", "Content": "hi"}},
    });
    let denied = hook(
        Some(&root),
        Some(&target),
        std::process::id(),
        subagent_write.to_string().as_bytes(),
    )
    .expect("subagent of a marked fork is still guarded");
    let denied: Value = serde_json::from_str(&denied).unwrap();
    assert_eq!(denied["decision"], "deny");
}
