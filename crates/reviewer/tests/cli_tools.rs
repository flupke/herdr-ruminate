use std::io::Write as _;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

use review_api::{Endpoint, Operation, Response, Server};
use review_test_support::TestPort;
use serde_json::{Value, json};

fn run_control(args: &[&str], stdin: Option<&str>, envs: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_reviewer-control"));
    command
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("CODEX_THREAD_ID")
        .env_remove("ANTIGRAVITY_CONVERSATION_ID")
        .env_remove(review_api::PORT_ENV);
    for (key, value) in envs {
        command.env(key, value);
    }
    let mut child = command.spawn().unwrap();
    if let Some(input) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    child.wait_with_output().unwrap()
}

#[test]
fn the_overview_groups_public_commands_and_hides_internal_callbacks() {
    let help = run_control(&["--help"], None, &[]);
    assert!(help.status.success());
    let help_text = String::from_utf8(help.stdout).unwrap();
    for expected in [
        "list-threads",
        "get-thread",
        "get-new-messages",
        "reply",
        "submit-question",
        "revise-question",
        "submit-conclusion",
        "reviewer-control agents",
        "Review threads",
        "Explore rounds",
        "Pane and page",
        "explore-page-address",
        "open-url",
        "stats",
        "Setup",
        "codex-plugin",
        "antigravity-plugin",
        "herdr-app-mod",
        "restart-reviewers",
    ] {
        assert!(
            help_text.contains(expected),
            "{expected} missing:\n{help_text}"
        );
    }

    for callback in [
        "agent-hook",
        "codex-hook",
        "antigravity-hook",
        "fork-guard",
        "fork-exec",
    ] {
        assert!(!help_text.contains(callback), "{help_text}");
    }
    for plugin in ["codex-plugin", "antigravity-plugin"] {
        let mut lines = help_text.lines();
        let parent = lines
            .find(|line| line.split_whitespace().next() == Some(plugin))
            .unwrap();
        let indent = |line: &str| line.len() - line.trim_start().len();
        let children: Vec<_> = lines
            .take_while(|line| indent(line) > indent(parent))
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        assert!(
            children.contains(&"install") && children.contains(&"uninstall"),
            "{help_text}"
        );
    }
    assert_eq!(run_control(&[], None, &[]).stdout, help_text.as_bytes());
}

#[test]
fn the_agent_manual_shows_invocations_for_threads_and_explore() {
    let agents = run_control(&["agents"], None, &[]);
    assert!(agents.status.success());
    let guide = String::from_utf8(agents.stdout).unwrap();
    assert!(guide.contains("get-new-messages"), "{guide}");
    assert!(
        guide.contains("reviewer-control reply") && guide.contains("--in-reply-to"),
        "{guide}"
    );
    assert!(guide.contains("submit-question"), "{guide}");
    assert!(guide.contains("submit-conclusion"), "{guide}");
}

#[test]
fn command_help_works_at_each_depth_without_running_the_action() {
    for subcommand in [
        "list-threads",
        "get-thread",
        "get-new-messages",
        "reply",
        "submit-question",
        "revise-question",
        "submit-conclusion",
        "mcp-cleanup",
        "open",
        "close",
        "toggle",
        "explore-page",
        "codex-plugin",
        "antigravity-plugin",
        "herdr-app-mod",
        "stats",
    ] {
        let out = run_control(&[subcommand, "--help"], None, &[]);
        assert!(out.status.success(), "{subcommand} --help failed");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains(subcommand), "{subcommand}:\n{text}");
        let via_help = run_control(&["help", subcommand], None, &[]);
        assert!(via_help.status.success(), "help {subcommand} failed");
        assert_eq!(String::from_utf8(via_help.stdout).unwrap(), text);
    }

    let nested = run_control(&["help", "herdr-app-mod", "script"], None, &[]);
    assert!(nested.status.success());
    assert_eq!(
        nested.stdout,
        run_control(&["herdr-app-mod", "script", "--help"], None, &[]).stdout
    );
    assert!(
        String::from_utf8_lossy(&nested.stdout)
            .contains("Usage: reviewer-control herdr-app-mod script")
    );
}

#[test]
fn submissions_accept_schema_without_access_and_reject_conflicting_sources() {
    let conflict = run_control(
        &[
            "submit-question",
            "--review",
            "tok",
            "--file",
            "a",
            "--json",
            "{}",
        ],
        None,
        &[],
    );
    assert!(!conflict.status.success());
    let stderr = String::from_utf8_lossy(&conflict.stderr);
    assert!(
        stderr.contains("--file") && stderr.contains("--json"),
        "{stderr}"
    );

    for (subcommand, field) in [
        ("submit-question", "next"),
        ("revise-question", "message"),
        ("submit-conclusion", "summary"),
    ] {
        let out = run_control(&[subcommand, "--schema"], None, &[]);
        assert!(out.status.success(), "{subcommand} --schema failed");
        let schema: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(
            schema["properties"].get(field).is_some(),
            "{subcommand}: {schema}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_forked_program_receives_its_own_flags_and_separator() {
    let output = run_control(
        &[
            "fork-exec",
            &std::process::id().to_string(),
            "echo",
            "--help",
            "--",
            "-h",
        ],
        None,
        &[],
    );
    assert!(output.status.success());
    assert_eq!(output.stdout, b"--help -- -h\n");
}

fn describe_operation(operation: &Operation) -> (String, Response) {
    match operation {
        Operation::ListThreads => ("list-threads".into(), Response::Threads(Vec::new())),
        Operation::GetThread(id) => (
            format!("get-thread:{}", id.as_str()),
            Response::Threads(Vec::new()),
        ),
        Operation::GetNewMessages => ("get-new-messages".into(), Response::NewMessages(Vec::new())),
        Operation::Reply(post) => (
            format!(
                "reply:{}:{}",
                post.thread_id().as_str(),
                post.message().text
            ),
            Response::Posted(post.message().id.clone()),
        ),
        Operation::SubmitQuestion(_) => (
            "submit-question".into(),
            Response::Explore {
                applied: true,
                shown_as: Some(1.into()),
            },
        ),
        Operation::ReviseQuestion(_) => (
            "revise-question".into(),
            Response::Explore {
                applied: true,
                shown_as: Some(1.into()),
            },
        ),
        Operation::SubmitConclusion(_) => (
            "submit-conclusion".into(),
            Response::Explore {
                applied: true,
                shown_as: None,
            },
        ),
    }
}

fn run_control_json(args: &[&str], stdin: Option<&str>, envs: &[(&str, &str)]) -> Value {
    let out = run_control(args, stdin, envs);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn cli_subcommands_round_trip_through_the_api_server_and_forward_codex_session() {
    let dir = tempfile::tempdir().unwrap();
    let port = TestPort::new();
    let endpoint = Endpoint::for_repository(dir.path(), Some(port.number())).unwrap();
    let recorded = Arc::new(Mutex::new(Vec::<(String, Option<String>, String)>::new()));
    let log = Arc::clone(&recorded);
    let _server = Server::start(endpoint, move |request| {
        let (kind, response) = describe_operation(&request.operation);
        log.lock()
            .unwrap()
            .push((request.access.clone(), request.agent_session.clone(), kind));
        request.respond(Ok(response));
        Ok(())
    })
    .unwrap();

    let port_str = port.number().to_string();
    let env = [("CODEX_THREAD_ID", "codex-thread-9")];

    assert_eq!(
        run_control_json(
            &["list-threads", "--review", "tok", "--port", &port_str],
            None,
            &env,
        ),
        json!({"threads": []})
    );
    for thread in [&["thread-1"][..], &["--thread-id", "thread-2"]] {
        let mut arguments = vec!["get-thread", "--review", "tok", "--port", &port_str];
        arguments.extend_from_slice(thread);
        run_control_json(&arguments, None, &env);
    }
    assert!(
        run_control_json(
            &["get-new-messages", "--review", "tok", "--port", &port_str],
            None,
            &env,
        )["instructions"]
            .is_string()
    );

    let msg_id = uuid::Uuid::new_v4().to_string();
    let comment_id = uuid::Uuid::new_v4().to_string();
    let reply = run_control_json(
        &[
            "reply",
            "--review",
            "tok",
            "--thread-id",
            "thread-1",
            "--in-reply-to",
            &comment_id,
            "--message-id",
            &msg_id,
            "--text",
            "--help",
            "--port",
            &port_str,
        ],
        None,
        &env,
    );
    assert_eq!(reply["message_id"], json!(msg_id));

    let conclusion = conclusion("Done.");
    assert_eq!(
        run_control_json(
            &["submit-conclusion", "--review", "tok", "--port", &port_str],
            Some(&conclusion),
            &env,
        ),
        json!({"accepted": true, "applied": true})
    );

    let session = Some("codex-thread-9".to_owned());
    let expected: Vec<_> = [
        "list-threads",
        "get-thread:thread-1",
        "get-thread:thread-2",
        "get-new-messages",
        "reply:thread-1:--help",
        "submit-conclusion",
    ]
    .into_iter()
    .map(|kind| ("tok".to_owned(), session.clone(), kind.to_owned()))
    .collect();
    assert_eq!(*recorded.lock().unwrap(), expected);
}

#[test]
fn cli_subcommands_forward_antigravity_conversation_id() {
    let dir = tempfile::tempdir().unwrap();
    let port = TestPort::new();
    let endpoint = Endpoint::for_repository(dir.path(), Some(port.number())).unwrap();
    let recorded = Arc::new(Mutex::new(Vec::<(String, Option<String>, String)>::new()));
    let log = Arc::clone(&recorded);
    let _server = Server::start(endpoint, move |request| {
        let (kind, response) = describe_operation(&request.operation);
        log.lock()
            .unwrap()
            .push((request.access.clone(), request.agent_session.clone(), kind));
        request.respond(Ok(response));
        Ok(())
    })
    .unwrap();

    let port_str = port.number().to_string();
    assert_eq!(
        run_control_json(
            &["list-threads", "--review", "tok", "--port", &port_str],
            None,
            &[("ANTIGRAVITY_CONVERSATION_ID", "agy-conv-7")],
        ),
        json!({"threads": []})
    );
    assert_eq!(
        *recorded.lock().unwrap(),
        vec![(
            "tok".to_owned(),
            Some("agy-conv-7".to_owned()),
            "list-threads".to_owned(),
        )]
    );
}

#[test]
fn the_reply_command_line_that_get_new_messages_gives_posts_the_reply() {
    let mut book = review_threads::ReviewThreads::new("change".into());
    let anchor = review_source::DiffRangeAnchor {
        source_checkpoint: "initial".into(),
        old_path: None,
        new_path: Some("lib.rs".into()),
        old_lines: None,
        new_lines: Some(0..1),
        target_kind: review_source::AnchorKind::Lines,
        source_hunk_count: 1,
        old_content: None,
        new_content: Some(b"original\n".to_vec()),
        diff_hash: "hash".into(),
    };
    book.post(review_threads::Post::start(
        anchor,
        "+original".into(),
        "Rename this".into(),
    ))
    .unwrap();
    let pending = book.threads()[0].clone();
    let dir = tempfile::tempdir().unwrap();
    let reviewer = TestPort::new();
    let endpoint = Endpoint::for_repository(dir.path(), Some(reviewer.number())).unwrap();
    let replies = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&replies);
    let _server = Server::start(endpoint, move |request| {
        let response = match &request.operation {
            Operation::GetNewMessages => Response::NewMessages(vec![pending.clone()]),
            Operation::Reply(post) => {
                log.lock().unwrap().push((
                    request.access.clone(),
                    post.thread_id().as_str().to_owned(),
                    post.message().text.clone(),
                ));
                Response::Posted(post.message().id.clone())
            }
            other => panic!("unexpected {other:?}"),
        };
        request.respond(Ok(response));
        Ok(())
    })
    .unwrap();
    let port = reviewer.number().to_string();

    let fetched = run_control_json(
        &["get-new-messages", "--review", "tok", "--port", &port],
        None,
        &[],
    );
    let instructions = fetched["instructions"].as_str().unwrap();
    let thread = &fetched["threads"][0];
    let usage = instructions
        .split("`reviewer-control reply ")
        .nth(1)
        .and_then(|rest| rest.split('`').next())
        .unwrap_or_else(|| panic!("no reply command line in {instructions}"));
    let line = usage
        .replace("<access>", "tok")
        .replace("<thread_id>", thread["thread_id"].as_str().unwrap())
        .replace("<in_reply_to>", thread["in_reply_to"].as_str().unwrap())
        .replace("<fresh UUID>", &uuid::Uuid::new_v4().to_string())
        .replace("'<reply>'", "Renamed");
    let mut args = vec!["reply"];
    args.extend(line.split_whitespace());
    args.extend(["--port", &port]);
    run_control_json(&args, None, &[]);

    assert_eq!(
        *replies.lock().unwrap(),
        [(
            "tok".to_owned(),
            thread["thread_id"].as_str().unwrap().to_owned(),
            "Renamed".to_owned()
        )]
    );
}

#[test]
fn a_submission_whose_diagram_mermaid_cannot_parse_is_refused_before_it_reaches_the_reviewer() {
    let dir = tempfile::tempdir().unwrap();
    let port = TestPort::new();
    let endpoint = Endpoint::for_repository(dir.path(), Some(port.number())).unwrap();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&recorded);
    let _server = Server::start(endpoint, move |request| {
        let (kind, response) = describe_operation(&request.operation);
        log.lock().unwrap().push(kind);
        request.respond(Ok(response));
        Ok(())
    })
    .unwrap();
    let port = port.number().to_string();
    let submit = ["submit-conclusion", "--review", "tok", "--port", &port];

    let broken = conclusion(
        "Fine:\n\n```mermaid\nflowchart LR\n  A --> B\n```\n\nBroken:\n\n\
         ```mermaid\nsequenceDiagram\n  participant Loop\n  A->>Loop: wait\n```\n",
    );
    let refused = run_control(&submit, Some(&broken), &[]);
    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(
        stderr.contains(&format!("Mermaid {}", mermaid_js::VERSION)),
        "{stderr}"
    );
    assert!(
        stderr.contains("Diagram 2 of `summary`, which opens with `sequenceDiagram`"),
        "{stderr}"
    );
    assert!(stderr.contains("got 'loop'"), "{stderr}");
    assert!(!stderr.contains("Diagram 1 of"), "{stderr}");

    let reply = run_control(
        &[
            "reply",
            "--review",
            "tok",
            "--thread-id",
            "thread-1",
            "--in-reply-to",
            &uuid::Uuid::new_v4().to_string(),
            "--message-id",
            &uuid::Uuid::new_v4().to_string(),
            "--text",
            "```mermaid\nflowchart LR\n  A --> B[label (x)]\n```",
            "--port",
            &port,
        ],
        None,
        &[],
    );
    assert!(!reply.status.success());
    let stderr = String::from_utf8_lossy(&reply.stderr);
    assert!(stderr.contains("Diagram 1 of `--text`"), "{stderr}");
    assert!(recorded.lock().unwrap().is_empty());

    let fixed = conclusion(
        "```mermaid\nsequenceDiagram\n  participant Wait as \"Loop\"\n  A->>Wait: wait\n```\n",
    );
    assert_eq!(
        run_control_json(&submit, Some(&fixed), &[]),
        json!({"accepted": true, "applied": true})
    );
    assert_eq!(*recorded.lock().unwrap(), ["submit-conclusion"]);
}

fn conclusion(summary: &str) -> String {
    json!({
        "instance": "round-1",
        "request": "req-1",
        "checkpoint": {"review_unit": "unit-1", "checkpoint": "cp-1"},
        "interpretation": null,
        "summary": summary,
        "to_be_implemented": "",
        "future_work": "",
        "quiz_empty_reason": "Nothing to quiz."
    })
    .to_string()
}
