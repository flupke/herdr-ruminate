use std::time::Duration;

use herdr_client::memory::InMemoryAgents;
use herdr_client::protocol::{AgentSession, TabId, WorkspaceId};
use review_store::ReviewStore;
use review_thread_service::Worker;

use super::*;

const BESIDE: &str = "w:p1";
const WORKER: [&str; 3] = [
    "claude",
    "--settings",
    "/home/a/.local/share/herdr-bowtie/agents/master/7/claude-settings.json",
];

struct Desk {
    agents: InMemoryAgents,
    threads: Worker,
    target: AgentTarget,
    stop: EventCanceller,
    waits: Waits,
    _folder: tempfile::TempDir,
}

fn pane(id: &str) -> PaneId {
    PaneId(id.into())
}

fn agent(id: &str, program: &str, session: &str, status: AgentStatus) -> Agent {
    Agent {
        pane_id: pane(id),
        tab_id: TabId("w:t1".into()),
        workspace_id: WorkspaceId("w".into()),
        name: None,
        display_agent: None,
        agent: Some(program.into()),
        agent_status: status,
        agent_session: Some(AgentSession {
            source: format!("herdr:{program}"),
            agent: program.into(),
            kind: "id".into(),
            value: session.into(),
        }),
        cwd: None,
    }
}

impl Desk {
    fn beside(program: &str, status: AgentStatus) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = ReviewStore::open(folder.path().join("state"), folder.path()).unwrap();
        let agents = InMemoryAgents::default();
        agents.upsert_agent(agent(BESIDE, program, "before", status));
        agents.set_command(&pane(BESIDE), &[program]);
        let target = AgentTarget::new(TabId("w:t1".into()), Some(pane(BESIDE)));
        let threads = Worker::start(
            store,
            agents.clone(),
            None,
            target.clone(),
            Err("No listener in this test".into()),
            |_| Err("No listener in this test".into()),
            |_| {},
        );
        Self {
            agents,
            threads,
            target,
            stop: EventCanceller::default(),
            waits: Waits {
                settle: Duration::ZERO,
                poll: Duration::ZERO,
                new_conversation: Duration::from_secs(60),
            },
            _folder: folder,
        }
    }

    fn set(&self, id: &str, program: &str, session: &str, status: AgentStatus) {
        self.agents
            .upsert_agent(agent(id, program, session, status));
    }

    fn start(&mut self, mut told: impl FnMut(&Self, &Step)) -> (Result<Fresh, String>, Vec<Step>) {
        let fresh = FreshAgents {
            agents: Arc::new(self.agents.clone()),
            hooks: None,
            prompts: self.threads.prompt_sender(),
            waits: self.waits,
        };
        let mut target = self.target.clone();
        let mut steps = Vec::new();
        let result = fresh.start(&mut target, &self.stop, &mut |step| {
            told(self, &step);
            steps.push(step);
        });
        (result, steps)
    }

    fn typed(&self) -> Vec<String> {
        self.agents
            .prompts()
            .into_iter()
            .map(|prompt| prompt.text)
            .collect()
    }
}

#[test]
fn an_agent_of_herdr_bowtie_keeps_its_conversation_once_idle() {
    let mut desk = Desk::beside("claude", AgentStatus::Working);
    desk.agents.set_command(&pane(BESIDE), &WORKER);

    let (result, steps) = desk.start(|desk, _| {
        desk.set(BESIDE, "claude", "before", AgentStatus::Idle);
    });

    assert_eq!(result, Ok(Fresh::SameSession));
    assert_eq!(steps, [Step::AgentWorks]);
    assert!(desk.typed().is_empty());
}

#[test]
fn an_agent_herdr_bowtie_did_not_start_gets_a_new_conversation() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);

    let (result, _) = desk.start(|desk, step| {
        if *step == Step::NewConversation {
            desk.set(BESIDE, "claude", "after", AgentStatus::Idle);
        }
    });

    assert_eq!(result, Ok(Fresh::NewConversation));
    assert_eq!(desk.typed(), ["/clear"]);
}

#[test]
fn an_agent_whose_process_is_not_named_keeps_its_conversation_and_tells_why() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    desk.agents.set_command(&pane(BESIDE), &[]);

    let (result, _) = desk.start(|_, _| {});

    let Ok(Fresh::Kept { reason }) = result else {
        panic!("{result:?}");
    };
    assert!(reason.contains("herdr-bowtie may have"), "{reason}");
    assert!(desk.typed().is_empty());
}

#[test]
fn a_program_whose_new_conversation_is_unknown_keeps_its_own() {
    for program in ["codex", "agy"] {
        let mut desk = Desk::beside(program, AgentStatus::Idle);

        let (result, _) = desk.start(|_, _| {});

        assert!(matches!(result, Ok(Fresh::Kept { .. })), "{result:?}");
        assert!(desk.typed().is_empty(), "{program}");
    }
}

#[test]
fn a_new_conversation_that_is_not_seen_is_told() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    desk.waits.new_conversation = Duration::ZERO;

    let (result, _) = desk.start(|_, _| {});

    let Ok(Fresh::Kept { reason }) = result else {
        panic!("{result:?}");
    };
    assert!(reason.contains("could not see"), "{reason}");
}

#[test]
fn a_new_conversation_nothing_reports_is_told_without_a_long_wait() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    desk.waits.new_conversation = Duration::MAX;
    let mut unreported = agent(BESIDE, "claude", "", AgentStatus::Idle);
    unreported.agent_session = None;
    desk.agents.upsert_agent(unreported);

    let (result, _) = desk.start(|_, _| {});

    assert!(matches!(result, Ok(Fresh::Kept { .. })), "{result:?}");
    assert_eq!(desk.typed(), ["/clear"]);
}

#[test]
fn a_turn_that_starts_in_place_of_a_new_conversation_stops_the_start() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);

    let (result, _) = desk.start(|desk, step| {
        if *step == Step::NewConversation {
            desk.set(BESIDE, "claude", "before", AgentStatus::Working);
        }
    });

    let error = result.unwrap_err();
    assert!(error.contains("/clear joined"), "{error}");
}

#[test]
fn a_stopped_start_leaves_the_agent_it_waits_for() {
    let mut desk = Desk::beside("claude", AgentStatus::Blocked);

    let (result, steps) = desk.start(|desk, _| desk.stop.cancel());

    assert_eq!(result, Err(STOPPED.into()));
    assert_eq!(steps, [Step::AgentAsks]);
    assert!(desk.typed().is_empty());
}
