use serde_json::json;
use test_case::test_case;

use super::tool_refusal;

#[test_case("read_file"; "read_file")]
#[test_case("grep_search"; "grep_search")]
#[test_case("find_by_name"; "find_by_name")]
#[test_case("list_dir"; "list_dir")]
#[test_case("search_web"; "search_web")]
fn read_only_tools_are_allowed(tool: &str) {
    assert_eq!(tool_refusal(tool, &json!({})), None);
}

#[test_case("write_file"; "write_file")]
#[test_case("edit_file"; "edit_file")]
#[test_case("invoke_subagent"; "invoke_subagent")]
#[test_case("run_workflow"; "run_workflow")]
#[test_case("schedule"; "schedule")]
#[test_case("swarm"; "swarm")]
fn mutating_and_orchestration_tools_are_denied(tool: &str) {
    let refusal = tool_refusal(tool, &json!({})).expect("denied");
    assert!(refusal.contains(tool));
    assert!(refusal.contains("writes nothing"));
}

#[test_case("call_mcp_tool"; "built-in mcp wrapper")]
#[test_case("mcp__github__create_issue"; "namespaced mcp tool")]
fn mcp_tools_point_to_reviewer_control(tool: &str) {
    let refusal = tool_refusal(tool, &json!({})).expect("denied");
    assert!(refusal.contains("reviewer-control submit-question"));
}

#[test]
fn run_command_allows_read_commands_and_reviewer_submit_and_denies_writes() {
    assert_eq!(
        tool_refusal(
            "run_command",
            &json!({"CommandLine": "jj --ignore-working-copy diff"}),
        ),
        None
    );
    assert_eq!(
        tool_refusal(
            "run_command",
            &json!({"CommandLine": "reviewer-control submit-question --review r <<'EOF'\n{}\nEOF"}),
        ),
        None
    );
    assert!(
        tool_refusal("run_command", &json!({"CommandLine": "rm -rf /tmp/x"})).is_some(),
        "destructive commands are refused"
    );
    assert!(
        tool_refusal("run_command", &json!({})).is_some(),
        "missing CommandLine is refused"
    );
}
