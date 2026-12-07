use fork_guard::command_refusal;
use serde_json::Value;

const READERS: &[&str] = &[
    "read_file",
    "view_file",
    "view_file_outline",
    "view_code_item",
    "find_by_name",
    "grep_search",
    "list_dir",
    "search_web",
    "read_url_content",
    "list_resources",
    "read_resource",
];

pub fn tool_refusal(tool: &str, args: &Value) -> Option<String> {
    if READERS.contains(&tool) {
        return None;
    }
    if tool == "run_command" {
        let command = args
            .get("CommandLine")
            .and_then(Value::as_str)
            .unwrap_or_default();
        return command_refusal(command);
    }
    Some(if tool == "call_mcp_tool" || tool.starts_with("mcp__") {
        format!(
            "{tool} is not allowed here: submit with `reviewer-control submit-question` or \
             `reviewer-control submit-conclusion`."
        )
    } else {
        format!("{tool} is not allowed: this session reads code and writes nothing.")
    })
}

#[cfg(test)]
#[path = "guard.tests.rs"]
mod tests;
