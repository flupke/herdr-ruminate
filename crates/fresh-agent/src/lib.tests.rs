use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

use herdr_client::memory::InMemoryAgents;
use herdr_client::protocol::{AgentSession, TabId, WorkspaceId};
use review_store::ReviewStore;
use review_thread_service::Worker;

use super::*;

const BESIDE: &str = "w:p1";
const NEW: &str = "w:p2";

struct Desk {
    agents: InMemoryAgents,
    threads: Worker,
    target: AgentTarget,
    stop: EventCanceller,
    waits: Waits,
    folder: tempfile::TempDir,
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
                poll: Duration::from_millis(1),
                first_turn: Duration::from_secs(60),
                new_conversation: Duration::from_secs(60),
                ..Waits::default()
            },
            folder,
        }
    }

    fn herdr_bowtie(&self, script: &str) -> HerdrBowtie {
        let program = self.folder.path().join("herdr-bowtie");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        HerdrBowtie::at(program)
    }

    fn asked(&self) -> PathBuf {
        self.folder.path().join("asked")
    }

    fn set(&self, id: &str, program: &str, session: &str, status: AgentStatus) {
        self.agents
            .upsert_agent(agent(id, program, session, status));
    }

    fn start(
        &mut self,
        herdr_bowtie: HerdrBowtie,
        told: impl FnMut(&Self, &Step),
    ) -> (Result<Fresh, String>, Vec<Step>) {
        self.swap(herdr_bowtie, told, FreshAgents::start)
    }

    fn finish(
        &mut self,
        herdr_bowtie: HerdrBowtie,
        told: impl FnMut(&Self, &Step),
    ) -> (Result<Finished, String>, Vec<Step>) {
        self.swap(herdr_bowtie, told, |fresh, target, stop, tell| {
            fresh.finish(&pane(BESIDE), target, stop, tell)
        })
    }

    fn swap<T>(
        &mut self,
        herdr_bowtie: HerdrBowtie,
        mut told: impl FnMut(&Self, &Step),
        swap: impl FnOnce(
            &FreshAgents,
            &mut AgentTarget,
            &EventCanceller,
            &mut dyn FnMut(Step),
        ) -> Result<T, String>,
    ) -> (Result<T, String>, Vec<Step>) {
        let fresh = FreshAgents {
            agents: Arc::new(self.agents.clone()),
            hooks: None,
            prompts: self.threads.prompt_sender(),
            herdr_bowtie,
            waits: self.waits,
        };
        let mut target = self.target.clone();
        let mut steps = Vec::new();
        let result = swap(&fresh, &mut target, &self.stop, &mut |step| {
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
fn a_worker_is_replaced_once_idle_and_the_new_agent_has_ended_its_first_turn() {
    let mut desk = Desk::beside("claude", AgentStatus::Working);
    let herdr_bowtie = desk.herdr_bowtie(&format!(
        "echo \"$*\" > '{}'\necho '{{\"terminal\":\"{NEW}\"}}'",
        desk.asked().display()
    ));

    let (result, steps) = desk.start(herdr_bowtie, |desk, step| match step {
        Step::AgentWorks => {
            assert!(
                !desk.asked().exists(),
                "the agent is replaced while it works"
            );
            desk.set(BESIDE, "claude", "before", AgentStatus::Idle);
        }
        Step::NewAgentStarts => {
            desk.agents.remove_agent(&pane(BESIDE));
            desk.set(NEW, "claude", "new", AgentStatus::Working);
        }
        Step::NewAgentWorks => desk.set(NEW, "claude", "new", AgentStatus::Idle),
        _ => {}
    });

    assert_eq!(result, Ok(Fresh::Replaced));
    assert_eq!(
        steps,
        [
            Step::AgentWorks,
            Step::Replacing,
            Step::NewAgentStarts,
            Step::NewAgentWorks
        ]
    );
    assert_eq!(
        fs::read_to_string(desk.asked()).unwrap().trim(),
        format!("human-reviews start --replace {BESIDE}")
    );
    let beside = desk.target.resolve(&desk.agents).unwrap().unwrap();
    assert_eq!(beside.pane_id, pane(NEW));
    assert!(
        desk.typed().is_empty(),
        "nothing is typed into either agent"
    );
}

#[test]
fn a_first_turn_that_ended_before_it_was_seen_is_not_waited_for() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    desk.waits.first_turn = Duration::MAX;
    let herdr_bowtie = desk.herdr_bowtie(&format!("echo '{{\"terminal\":\"{BESIDE}\"}}'"));
    let fresh = |desk: &Desk, step: &Step| {
        if *step == Step::NewAgentStarts {
            desk.set(BESIDE, "claude", "new", AgentStatus::Done);
        }
    };

    let (result, _) = desk.start(herdr_bowtie, fresh);

    assert_eq!(result, Ok(Fresh::Replaced));
}

#[test]
fn a_turn_the_earlier_agent_ended_is_not_taken_for_the_new_one_s_first() {
    let mut desk = Desk::beside("claude", AgentStatus::Done);
    desk.waits.first_turn = Duration::ZERO;
    let herdr_bowtie = desk.herdr_bowtie(&format!("echo '{{\"terminal\":\"{BESIDE}\"}}'"));

    let (result, _) = desk.start(herdr_bowtie, |_, _| {});

    let error = result.unwrap_err();
    assert!(error.contains("no agent shows"), "{error}");
}

#[test]
fn a_question_the_new_agent_asks_does_not_count_as_its_first_turn() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    desk.waits.first_turn = Duration::ZERO;
    let herdr_bowtie = desk.herdr_bowtie(&format!("echo '{{\"terminal\":\"{BESIDE}\"}}'"));

    let (result, steps) = desk.start(herdr_bowtie, |desk, step| match step {
        Step::NewAgentStarts => desk.set(BESIDE, "claude", "new", AgentStatus::Blocked),
        Step::NewAgentAsks => desk.set(BESIDE, "claude", "before", AgentStatus::Idle),
        _ => {}
    });

    assert!(steps.contains(&Step::NewAgentAsks));
    let error = result.unwrap_err();
    assert!(error.contains("no agent shows"), "{error}");
}

#[test]
fn a_refusal_stops_the_start_with_its_reason_and_leaves_the_conversation() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    let herdr_bowtie = desk.herdr_bowtie("echo 'the task has background work' >&2; exit 1");

    let (result, _) = desk.start(herdr_bowtie, |_, _| {});

    assert_eq!(result, Err("the task has background work".into()));
    assert!(desk.typed().is_empty());
}

#[test]
fn an_agent_herdr_bowtie_did_not_start_gets_a_new_conversation() {
    for script in [Some("exit 4"), None] {
        let mut desk = Desk::beside("claude", AgentStatus::Idle);
        let herdr_bowtie =
            script.map_or_else(HerdrBowtie::absent, |script| desk.herdr_bowtie(script));

        let (result, _) = desk.start(herdr_bowtie, |desk, step| {
            if *step == Step::NewConversation {
                desk.set(BESIDE, "claude", "after", AgentStatus::Idle);
            }
        });

        assert_eq!(result, Ok(Fresh::NewConversation), "{script:?}");
        assert_eq!(desk.typed(), ["/clear"], "{script:?}");
    }
}

#[test]
fn a_program_whose_new_conversation_is_unknown_keeps_its_own() {
    for program in ["codex", "agy"] {
        let mut desk = Desk::beside(program, AgentStatus::Idle);

        let (result, _) = desk.start(HerdrBowtie::absent(), |_, _| {});

        assert!(matches!(result, Ok(Fresh::Kept { .. })), "{result:?}");
        assert!(desk.typed().is_empty(), "{program}");
    }
}

#[test]
fn a_new_conversation_that_is_not_seen_is_told() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    desk.waits.new_conversation = Duration::ZERO;

    let (result, _) = desk.start(HerdrBowtie::absent(), |_, _| {});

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

    let (result, _) = desk.start(HerdrBowtie::absent(), |_, _| {});

    assert!(matches!(result, Ok(Fresh::Kept { .. })), "{result:?}");
    assert_eq!(desk.typed(), ["/clear"]);
}

#[test]
fn a_turn_that_starts_in_place_of_a_new_conversation_stops_the_start() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);

    let (result, _) = desk.start(HerdrBowtie::absent(), |desk, step| {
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

    let (result, steps) = desk.start(HerdrBowtie::absent(), |desk, _| desk.stop.cancel());

    assert_eq!(result, Err(STOPPED.into()));
    assert_eq!(steps, [Step::AgentAsks]);
    assert!(desk.typed().is_empty());
}

#[test]
fn a_stopped_start_ends_herdr_bowtie_s_command() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    let herdr_bowtie = desk.herdr_bowtie("exec sleep 600");

    let (result, _) = desk.start(herdr_bowtie, |desk, step| {
        if *step == Step::Replacing {
            desk.stop.cancel();
        }
    });

    assert_eq!(result, Err(STOPPED.into()));
}

#[test]
fn a_start_without_an_agent_beside_the_pane_replaces_none() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    desk.agents.remove_agent(&pane(BESIDE));
    let herdr_bowtie = desk.herdr_bowtie(&format!("touch '{}'", desk.asked().display()));

    let (result, _) = desk.start(herdr_bowtie, |_, _| {});

    assert_eq!(result, Ok(Fresh::NoAgent));
    assert!(!desk.asked().exists());
}

#[test]
fn a_worker_is_swapped_back_once_idle_and_the_new_worker_has_ended_its_first_turn() {
    let mut desk = Desk::beside("claude", AgentStatus::Working);
    let herdr_bowtie = desk.herdr_bowtie(&format!(
        "echo \"$*\" > '{}'\necho '{{\"terminal\":\"{NEW}\"}}'",
        desk.asked().display()
    ));

    let (result, steps) = desk.finish(herdr_bowtie, |desk, step| match step {
        Step::AgentWorks => {
            assert!(
                !desk.asked().exists(),
                "the agent is swapped while it works"
            );
            desk.set(BESIDE, "claude", "before", AgentStatus::Idle);
        }
        Step::NewAgentStarts => {
            desk.agents.remove_agent(&pane(BESIDE));
            desk.set(NEW, "claude", "new", AgentStatus::Working);
        }
        Step::NewAgentWorks => desk.set(NEW, "claude", "new", AgentStatus::Idle),
        _ => {}
    });

    assert_eq!(result, Ok(Finished::Replaced(pane(NEW))));
    assert_eq!(
        steps,
        [
            Step::AgentWorks,
            Step::Replacing,
            Step::NewAgentStarts,
            Step::NewAgentWorks
        ]
    );
    assert_eq!(
        fs::read_to_string(desk.asked()).unwrap().trim(),
        format!("human-reviews finish --replace {BESIDE}")
    );
    let beside = desk.target.resolve(&desk.agents).unwrap().unwrap();
    assert_eq!(beside.pane_id, pane(NEW));
    assert!(desk.typed().is_empty());
}

#[test]
fn an_agent_herdr_bowtie_did_not_start_is_kept_after_the_review_without_a_new_conversation() {
    for script in [Some("exit 4"), None] {
        let mut desk = Desk::beside("claude", AgentStatus::Idle);
        let herdr_bowtie =
            script.map_or_else(HerdrBowtie::absent, |script| desk.herdr_bowtie(script));

        let (result, steps) = desk.finish(herdr_bowtie, |_, _| {});

        assert_eq!(result, Ok(Finished::Kept), "{script:?}");
        assert!(desk.typed().is_empty(), "{script:?}");
        assert!(!steps.contains(&Step::NewAgentStarts), "{script:?}");
    }
}

#[test]
fn without_herdr_bowtie_the_agent_after_the_review_is_not_waited_for() {
    let mut desk = Desk::beside("claude", AgentStatus::Working);

    let (result, steps) = desk.finish(HerdrBowtie::absent(), |desk, _| desk.stop.cancel());

    assert_eq!(result, Ok(Finished::Kept));
    assert!(steps.is_empty(), "{steps:?}");
}

#[test]
fn a_refused_swap_after_the_review_stops_with_its_reason() {
    let mut desk = Desk::beside("claude", AgentStatus::Idle);
    let herdr_bowtie = desk.herdr_bowtie("echo 'the task is not in review' >&2; exit 2");

    let (result, _) = desk.finish(herdr_bowtie, |_, _| {});

    assert_eq!(result, Err("the task is not in review".into()));
    assert!(desk.typed().is_empty());
}
