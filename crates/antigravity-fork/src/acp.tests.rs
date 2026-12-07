use review_run_ahead::{ForkEnd, RunAheadLog, TokenUsage};
use serde_json::json;

use super::{parse_usage, permission_decision, prompt_end};

#[test]
fn permission_decision_allows_guarded_read_commands_and_rejects_writes() {
    let log = RunAheadLog::at(None);
    let options = json!([
        {"optionId": "allow_once", "kind": "allow_once"},
        {"optionId": "reject_once", "kind": "reject_once"},
    ]);

    let allowed = permission_decision(
        &json!({
            "sessionId": "fork-1",
            "toolCall": {
                "name": "run_command",
                "args": {"CommandLine": "reviewer-control submit-question --review tok <<'EOF'\n{}\nEOF"},
            },
            "options": options,
        }),
        &log,
    );
    assert_eq!(
        allowed,
        json!({"outcome": {"outcome": "selected", "optionId": "allow_once"}})
    );

    let denied = permission_decision(
        &json!({
            "sessionId": "fork-1",
            "toolCall": {
                "name": "write_file",
                "args": {"Path": "/tmp/a", "Content": "x"},
            },
            "options": options,
        }),
        &log,
    );
    assert_eq!(
        denied,
        json!({"outcome": {"outcome": "selected", "optionId": "reject_once"}})
    );

    let cancelled = permission_decision(
        &json!({
            "sessionId": "fork-1",
            "toolCall": {"name": "edit_file", "args": {}},
            "options": [{"optionId": "allow_once", "kind": "allow_once"}],
        }),
        &log,
    );
    assert_eq!(cancelled, json!({"outcome": {"outcome": "cancelled"}}));
}

#[test]
fn prompt_end_parses_usage_without_double_subtracting_cached_reads() {
    let end = prompt_end(Ok(json!({
        "stopReason": "end_turn",
        "usage": {
            "inputTokens": 13113,
            "outputTokens": 1186,
            "cachedReadTokens": 7552,
            "cachedWriteTokens": 42,
            "thoughtTokens": 1006,
            "totalTokens": 21851,
        }
    })));
    assert_eq!(
        end,
        ForkEnd {
            exit: "its turn completed".into(),
            usage: TokenUsage {
                input: 13113,
                cache_creation: 42,
                cache_read: 7552,
                output: 1186,
            },
            finished: true,
        }
    );

    assert_eq!(parse_usage(&json!({})), TokenUsage::default());
    assert!(!prompt_end(Ok(json!({"stopReason": "cancelled"}))).finished);
    assert!(!prompt_end(Err("boom".into())).finished);
}
