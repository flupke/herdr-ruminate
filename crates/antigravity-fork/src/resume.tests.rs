use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::thread;
use std::time::Duration;

use agent_hooks::{AgentEvent, AgentHooks, HookDirectory, HookedAgent, Report};
use herdr_client::memory::InMemoryAgents;
use herdr_client::protocol::PaneId;
use review_run_ahead::{RunAheadLog, SwitchFailure, resume_block};

use super::{LogOutcome, Resume, classify_lines, scan_log_delta};

fn setup_hooks() -> (tempfile::TempDir, HookDirectory, AgentHooks) {
    let runtime = tempfile::tempdir().unwrap();
    let directory = HookDirectory::for_server(runtime.path(), std::path::Path::new("/tmp/hc.sock"));
    let hooks = AgentHooks::listen(&directory).unwrap();
    (runtime, directory, hooks)
}

#[test]
fn classify_lines_distinguishes_stream_start_missing_and_unrelated_logs() {
    let session = "e1f43496-d5d4-40f9-8656-4cad58b84e61";
    assert_eq!(
        classify_lines(
            "I1207 server.go:1] ListConversations returning 2 summaries\n",
            session
        ),
        LogOutcome::Pending
    );
    assert_eq!(
        classify_lines(
            &format!("I1207 server.go:1288] Starting conversation update stream for {session}\n"),
            session
        ),
        LogOutcome::Switched
    );
    assert_eq!(
        classify_lines(
            &format!(
                "I1207 server.go:3688] GetConversationDetail: conversation {session} not found locally\n"
            ),
            session
        ),
        LogOutcome::NotFound
    );
}

#[test]
fn scan_log_delta_ignores_pre_offset_entries_and_handles_partial_lines() {
    let dir = tempfile::tempdir().unwrap();
    let log_file = dir.path().join("cli.log");
    let session = "target-session";
    fs::write(
        &log_file,
        format!("I1207 server.go:1288] Starting conversation update stream for {session}\n"),
    )
    .unwrap();
    let mut offset = fs::metadata(&log_file).unwrap().len();
    let mut remainder = String::new();

    assert_eq!(
        scan_log_delta(&log_file, &mut offset, &mut remainder, session),
        LogOutcome::Pending
    );

    let mut file = OpenOptions::new().append(true).open(&log_file).unwrap();
    write!(file, "I1207 server.go:1288] Starting conversation ").unwrap();
    file.flush().unwrap();
    assert_eq!(
        scan_log_delta(&log_file, &mut offset, &mut remainder, session),
        LogOutcome::Pending
    );

    writeln!(file, "update stream for {session}").unwrap();
    file.flush().unwrap();
    assert_eq!(
        scan_log_delta(&log_file, &mut offset, &mut remainder, session),
        LogOutcome::Switched
    );
}

#[test]
fn wait_for_resume_does_not_match_stale_pre_offset_log_entries() {
    let (_runtime, _dir, hooks) = setup_hooks();
    let dir = tempfile::tempdir().unwrap();
    let log_file = dir.path().join("cli.log");
    let session = "target-session";
    fs::write(
        &log_file,
        format!("I1207 server.go:1288] Starting conversation update stream for {session}\n"),
    )
    .unwrap();
    let offset = fs::metadata(&log_file).unwrap().len();

    let pane = PaneId("p1".into());
    let agent = HookedAgent::Pane {
        pane: pane.clone(),
        session: Some("origin".into()),
    };
    let command = format!("/resume {session}");
    let expectation = hooks.expect_resume(&agent, session, &resume_block(&command));
    let host = InMemoryAgents::default();
    let log = RunAheadLog::at(None);
    let resume = Resume {
        host: &host,
        pane: &pane,
        hooks: Some(&hooks),
        session,
        limit: Duration::ZERO,
        poll: Duration::ZERO,
        log: &log,
    };

    let failure = resume
        .wait_for_resume(&log_file, offset, &expectation, &command)
        .expect_err("stale entry before offset must not count as switched");
    assert!(failure.typed);
    assert!(failure.error.contains("did not report"));
}

#[test]
fn wait_for_resume_returns_blocked_failure_when_hook_stops_joined_prompt() {
    let (_runtime, directory, hooks) = setup_hooks();
    let dir = tempfile::tempdir().unwrap();
    let log_file = dir.path().join("cli.log");
    fs::write(&log_file, "").unwrap();

    let session = "target-session";
    let pane = PaneId("p1".into());
    let agent = HookedAgent::Pane {
        pane: pane.clone(),
        session: Some("origin".into()),
    };
    let command = format!("/resume {session}");
    let expectation = hooks.expect_resume(&agent, session, &resume_block(&command));

    let joined = format!("half typed {command}");
    let joined_for_thread = joined.clone();
    let pane_for_thread = pane.clone();
    let notifier = thread::spawn(move || {
        directory.ask(
            &Report {
                pane: Some(pane_for_thread),
                event: AgentEvent::PromptSubmitted {
                    prompt: joined_for_thread,
                    session: Some("origin".into()),
                },
            },
            Duration::from_secs(1),
        )
    });

    let host = InMemoryAgents::default();
    let log = RunAheadLog::at(None);
    let resume = Resume {
        host: &host,
        pane: &pane,
        hooks: Some(&hooks),
        session,
        limit: Duration::from_secs(2),
        poll: Duration::from_secs(2),
        log: &log,
    };
    let result = resume.wait_for_resume(&log_file, 0, &expectation, &command);
    assert!(notifier.join().unwrap().is_some());
    assert_eq!(result, Err(SwitchFailure::blocked(&joined, &command)));
}
