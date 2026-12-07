use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use super::{LastEntry, Transcripts};

fn write_transcript(root: &std::path::Path, session: &str, lines: &[serde_json::Value]) -> PathBuf {
    let dir = root.join(session).join(".system_generated/logs");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("transcript.jsonl");
    let mut body = String::new();
    for line in lines {
        body.push_str(&line.to_string());
        body.push('\n');
    }
    fs::write(&path, body).unwrap();
    path
}

#[test]
fn last_entry_tracks_step_index_model_and_excludes_mid_turn_tool_calls() {
    let brain = tempfile::tempdir().unwrap();
    let transcripts = Transcripts::at(brain.path().to_owned());
    assert_eq!(transcripts.last_entry("missing"), None);

    write_transcript(
        brain.path(),
        "conv-1",
        &[
            json!({"step_index": 0, "type": "USER_INPUT", "status": "DONE"}),
            json!({
                "step_index": 1,
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "model": "gemini-4-carbon-low",
                "tool_calls": [{"name": "read_file", "args": {"Path": "/repo/lib.rs"}}],
            }),
        ],
    );
    assert_eq!(
        transcripts.last_entry("conv-1"),
        Some(LastEntry {
            entry: Some("1".into()),
            model: Some("gemini-4-carbon-low".into()),
            ends_turn: false,
        })
    );

    write_transcript(
        brain.path(),
        "conv-1",
        &[
            json!({"step_index": 0, "type": "USER_INPUT", "status": "DONE"}),
            json!({
                "step_index": 1,
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "model": "gemini-4-carbon-low",
                "tool_calls": [{"name": "read_file"}],
            }),
            json!({"step_index": 2, "type": "GENERIC", "status": "DONE"}),
            json!({
                "step_index": 3,
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "model": "gemini-4-neon-high",
                "content": "Done.",
            }),
        ],
    );
    assert_eq!(
        transcripts.last_entry("conv-1"),
        Some(LastEntry {
            entry: Some("3".into()),
            model: Some("gemini-4-neon-high".into()),
            ends_turn: true,
        })
    );
}

#[test]
fn turn_end_waits_for_a_final_planner_response_written_after_the_agent_went_idle() {
    let brain = tempfile::tempdir().unwrap();
    let transcripts = Transcripts::at(brain.path().to_owned());
    let path = write_transcript(
        brain.path(),
        "conv-2",
        &[
            json!({"step_index": 0, "type": "USER_INPUT", "status": "DONE"}),
            json!({
                "step_index": 1,
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "model": "gemini-4-carbon-low",
                "tool_calls": [{"name": "read_file"}],
            }),
        ],
    );

    let (changes, heard) = mpsc::sync_channel(0);
    let waiting = thread::spawn({
        let transcripts = transcripts.clone();
        let deadline = Instant::now() + Duration::from_secs(60);
        move || transcripts.turn_end_on("conv-2", deadline, &heard)
    });
    changes
        .send(())
        .expect("the waiter blocks on a change while the turn has not ended");
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    let line = json!({
        "step_index": 2,
        "type": "PLANNER_RESPONSE",
        "status": "DONE",
        "model": "gemini-4-carbon-low",
        "content": "Final answer.",
    });
    writeln!(file, "{line}").unwrap();
    file.flush().unwrap();
    let _ = changes.send(());

    let last = waiting.join().unwrap().expect("transcript exists");
    assert_eq!(last.entry.as_deref(), Some("2"));
    assert_eq!(last.model.as_deref(), Some("gemini-4-carbon-low"));
    assert!(last.ends_turn);
}

#[test]
fn a_transcript_without_turn_end_by_the_deadline_returns_its_last_entry() {
    let brain = tempfile::tempdir().unwrap();
    let transcripts = Transcripts::at(brain.path().to_owned());
    write_transcript(
        brain.path(),
        "conv-3",
        &[
            json!({"step_index": 0, "type": "USER_INPUT", "status": "DONE"}),
            json!({
                "step_index": 1,
                "type": "PLANNER_RESPONSE",
                "status": "DONE",
                "tool_calls": [{"name": "read_file"}],
            }),
        ],
    );

    let last = transcripts
        .turn_end("conv-3", Duration::ZERO)
        .expect("transcript exists");
    assert_eq!(last.entry.as_deref(), Some("1"));
    assert!(!last.ends_turn);
}
