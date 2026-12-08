use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

use agent_fork::ProcessStamp;
use agent_hooks::{
    AgentEvent, HookDirectory, HookPane, HookRoot, HookedSession, Report, SessionSource,
};
use hc_client::HcClient;
use herdr_client::protocol::PaneId;
use serde::Deserialize;
use serde_json::{Value, json};

pub const SUBCOMMAND: &str = "antigravity-hook";

const ANTIGRAVITY: &str = "antigravity";

// Antigravity waits for PreInvocation before calling the model.
const ASK_LIMIT: Duration = Duration::from_millis(500);

const MAX_ANCESTOR_HOPS: usize = 6;

pub fn run_hook() {
    let mut payload = Vec::new();
    // Read whole, so that Antigravity CLI never writes to a closed pipe.
    if std::io::stdin().read_to_end(&mut payload).is_err() {
        return;
    }
    let root = HookRoot::from_env();
    let pane = HookPane::from_env();
    let agent = find_agy_ancestor(std::os::unix::process::parent_id());
    let core = pane
        .as_ref()
        .and_then(|pane| pane.core.clone())
        .map(HcClient::new);
    let target = pane.as_ref().map(|pane| HookTarget {
        pane: &pane.pane,
        directory: &pane.directory,
        session_label: core.as_ref().map(|core| core as &dyn SessionLabel),
        leads_terminal: agent_fork::leads_terminal_foreground(agent),
    });
    let output =
        hook(root.as_ref(), target.as_ref(), agent, &payload).unwrap_or_else(|| "{}".to_owned());
    let _ = std::io::stdout().write_all(output.as_bytes());
}

struct HookTarget<'a> {
    pane: &'a PaneId,
    directory: &'a HookDirectory,
    session_label: Option<&'a dyn SessionLabel>,
    leads_terminal: bool,
}

trait SessionLabel {
    fn report(&self, pane: &PaneId, session: &str) -> herdr_client::Result<()>;
}

impl SessionLabel for HcClient {
    fn report(&self, pane: &PaneId, session: &str) -> herdr_client::Result<()> {
        self.report_session(pane, ANTIGRAVITY, session)
    }
}

#[derive(Deserialize)]
#[serde(tag = "hookEventName")]
enum Payload {
    #[serde(rename_all = "camelCase")]
    SessionStart {
        conversation_id: String,
        #[serde(default)]
        parent_conversation_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    PreInvocation {
        conversation_id: String,
        #[serde(default)]
        parent_conversation_id: Option<String>,
        #[serde(default)]
        invocation_num: u64,
        #[serde(default)]
        last_user_input: String,
    },
    #[serde(rename_all = "camelCase")]
    PreToolUse {
        #[serde(default)]
        conversation_id: String,
        #[serde(default)]
        parent_conversation_id: Option<String>,
        #[serde(default)]
        tool_call: ToolCall,
    },
    #[serde(rename_all = "camelCase")]
    Stop {
        conversation_id: String,
        #[serde(default)]
        parent_conversation_id: Option<String>,
    },
    #[serde(other)]
    Other,
}

#[derive(Default, Deserialize)]
struct ToolCall {
    #[serde(default)]
    name: String,
    #[serde(default)]
    args: Value,
}

fn hook(
    root: Option<&HookRoot>,
    target: Option<&HookTarget<'_>>,
    agent: u32,
    payload: &[u8],
) -> Option<String> {
    match serde_json::from_slice::<Payload>(payload) {
        Ok(parsed) => answer(root, target, agent, parsed),
        Err(_) => is_pre_tool_use(payload).then(allow),
    }
}

fn answer(
    root: Option<&HookRoot>,
    target: Option<&HookTarget<'_>>,
    agent: u32,
    payload: Payload,
) -> Option<String> {
    match payload {
        Payload::SessionStart {
            parent_conversation_id,
            ..
        }
        | Payload::PreInvocation {
            parent_conversation_id,
            ..
        }
        | Payload::Stop {
            parent_conversation_id,
            ..
        } if is_subagent(parent_conversation_id.as_deref()) => None,
        Payload::SessionStart {
            conversation_id, ..
        } => {
            let target = target?;
            record_session(target, agent, &conversation_id);
            target.directory.tell(&Report {
                pane: Some(target.pane.clone()),
                event: AgentEvent::SessionStarted {
                    session: conversation_id,
                    source: SessionSource::Other,
                },
            });
            None
        }
        Payload::PreInvocation {
            conversation_id,
            invocation_num,
            last_user_input,
            ..
        } => {
            let target = target?;
            record_session(target, agent, &conversation_id);
            // Antigravity runs PreInvocation before every model call in a turn; invocation 0 is
            // the user's prompt submission.
            if invocation_num != 0 {
                return None;
            }
            let report = Report {
                pane: Some(target.pane.clone()),
                event: AgentEvent::PromptSubmitted {
                    prompt: last_user_input,
                    session: Some(conversation_id),
                },
            };
            let reason = target.directory.ask(&report, ASK_LIMIT)?;
            Some(terminate_with(&reason))
        }
        Payload::PreToolUse {
            conversation_id,
            parent_conversation_id,
            tool_call,
        } => Some(guard_tool(
            root,
            &conversation_id,
            parent_conversation_id.as_deref(),
            &tool_call,
        )),
        Payload::Stop {
            conversation_id, ..
        } => {
            if let Some(target) = target {
                record_session(target, agent, &conversation_id);
            }
            None
        }
        Payload::Other => None,
    }
}

fn is_subagent(parent_conversation_id: Option<&str>) -> bool {
    parent_conversation_id.is_some_and(|parent| !parent.is_empty())
}

fn record_session(target: &HookTarget<'_>, agent: u32, session: &str) {
    if let Some(label) = target.session_label
        && target.leads_terminal
    {
        let _ = label.report(target.pane, session);
    }
    let started = HookedSession {
        session: session.to_owned(),
        process: ProcessStamp::read(agent),
    };
    let _ = target.directory.record(target.pane, &started);
}

// Inject a user-visible system message rather than `errorMessage`, which makes Antigravity CLI
// report `status=error` instead of `done` and leaves the pane un-resumable on Retry.
fn terminate_with(reason: &str) -> String {
    json!({
        "terminationBehavior": "terminate",
        "injectSteps": [{
            "systemMessage": {
                "systemMessage": "",
                "metadata": {
                    "user_markdown": reason,
                }
            }
        }]
    })
    .to_string()
}

// Antigravity CLI denies a tool call when the answer has no `decision`, so every call outside a
// fork gets an explicit allow.
fn guard_tool(
    root: Option<&HookRoot>,
    session: &str,
    parent_session: Option<&str>,
    tool_call: &ToolCall,
) -> String {
    let is_fork =
        |id: &str| !id.is_empty() && root.is_some_and(|root| root.is_antigravity_fork(id));
    let refusal = if is_fork(session) || parent_session.is_some_and(is_fork) {
        crate::guard::tool_refusal(&tool_call.name, &tool_call.args)
    } else {
        None
    };
    match refusal {
        Some(reason) => json!({"decision": "deny", "reason": reason}).to_string(),
        None => allow(),
    }
}

fn allow() -> String {
    json!({"decision": "allow"}).to_string()
}

// A PreToolUse payload that does not parse still needs a decision, or Antigravity CLI denies it.
fn is_pre_tool_use(payload: &[u8]) -> bool {
    serde_json::from_slice::<Value>(payload)
        .is_ok_and(|payload| payload["hookEventName"] == "PreToolUse")
}

// Antigravity CLI runs command hooks through `sh -c`, so the immediate parent may be the shell
// rather than `agy` itself.
fn find_agy_ancestor(start: u32) -> u32 {
    let mut pid = start;
    for _ in 0..MAX_ANCESTOR_HOPS {
        if is_agy_process(pid) {
            return pid;
        }
        match parent_of(pid) {
            Some(parent) if parent > 1 && parent != pid => pid = parent,
            _ => break,
        }
    }
    start
}

fn is_agy_process(pid: u32) -> bool {
    if let Ok(exe) = fs::read_link(format!("/proc/{pid}/exe"))
        && exe.file_name().is_some_and(|name| name == "agy")
    {
        return true;
    }
    fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|comm| {
        Path::new(comm.trim())
            .file_name()
            .is_some_and(|name| name == "agy")
    })
}

// Linux's /proc/<pid>/stat: field 4 is the parent PID; field 2 is the command name in parentheses.
fn parent_of(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, after_name) = stat.rsplit_once(')')?;
    after_name.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
#[path = "hook.tests.rs"]
mod tests;
