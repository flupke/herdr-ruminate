use std::path::PathBuf;
use std::sync::Arc;

use herdr_client::memory::InMemoryAgents;
use herdr_client::protocol::{Agent, AgentHost};
use review_run_ahead::{ForkHost, ForkWaits, RunAheadLog};

use super::AgentForks;

fn agent(kind: &str) -> Agent {
    serde_json::from_value(serde_json::json!({
        "pane_id": "pane-1",
        "tab_id": "tab-1",
        "workspace_id": "ws-1",
        "agent": kind,
        "agent_status": "idle",
    }))
    .unwrap()
}

fn forks() -> AgentForks {
    let host: Arc<dyn AgentHost> = Arc::new(InMemoryAgents::default());
    let tools = claude_fork::ForkTools {
        control: PathBuf::from("/bin/true"),
    };
    let log = RunAheadLog::at(None);
    let waits = ForkWaits::default();
    let claude = claude_fork::ClaudeForks::new(
        Arc::clone(&host),
        tools.clone(),
        log.clone(),
        waits,
        Err("no hooks".into()),
    );
    let codex = codex_fork::CodexForks::new(Arc::clone(&host), log.clone(), waits, None);
    let antigravity = antigravity_fork::AntigravityForks::new(
        Arc::clone(&host),
        tools.wrapper(),
        log,
        waits,
        None,
    );
    AgentForks::new(host, claude, codex, antigravity)
}

#[test]
fn routes_antigravity_to_its_host_and_lists_all_three_supported_agents_when_unsupported() {
    let host = forks();

    let antigravity_why = host
        .unforkable(&agent("antigravity"))
        .expect("no hooks configured");
    assert!(
        antigravity_why.contains("hears no agent's hooks"),
        "should route to AntigravityForks rather than unsupported message: {antigravity_why}"
    );

    let other_why = host
        .unforkable(&agent("cursor"))
        .expect("unsupported agent");
    assert!(
        other_why.contains("Claude Code, Codex and Antigravity CLI"),
        "unsupported message should name Antigravity CLI: {other_why}"
    );
    assert!(other_why.contains("cursor"), "{other_why}");
}
