use review_explore::{Command, RoundChoices};
use review_explore_page::{CommandRefusal, PageCommand, RoundStage};

use super::*;

impl Harness {
    fn set_status(&self, status: AgentStatus) {
        let mut agent = agent();
        agent.agent_status = status;
        self.agents.upsert_agent(agent);
    }

    fn handle_until_step(&mut self, step: &str) {
        loop {
            let input = self.inbox.recv().unwrap();
            self.session.handle(input);
            while let Ok(event) = self.events.try_recv() {
                if event
                    .downcast_ref::<ui_events::ExploreStartStep>()
                    .is_some_and(|shown| shown.0.contains(step))
                {
                    return;
                }
            }
        }
    }
}

#[test]
fn a_round_and_its_implementation_run_in_the_session_herdr_bowtie_started() {
    let mut harness = Harness::start();
    let mut worker = agent();
    worker.agent = Some("claude".into());
    let session = worker.agent_session.as_mut().unwrap();
    session.agent = "claude".into();
    harness.agents.upsert_agent(worker.clone());
    harness.agents.set_command(
        &PaneId(PANE.into()),
        &[
            "claude",
            "--settings",
            "/home/a/.local/share/herdr-bowtie/agents/master/7/claude-settings.json",
        ],
    );

    harness.conclude();
    let conclusion = harness.conclusion_request();
    assert_eq!(
        harness.implement_on_page(&conclusion, None, "Add a test."),
        Ok(())
    );

    harness.threads.prompt_sender().flush();
    let prompts = harness.agents.prompts();
    assert!(
        prompts.last().unwrap().text.contains("Add a test."),
        "{prompts:?}"
    );
    assert!(
        prompts
            .iter()
            .all(|prompt| prompt.pane_id == worker.pane_id && prompt.text != "/clear"),
        "{prompts:?}"
    );
}

#[test]
fn the_start_shows_what_it_waits_for_and_a_stop_in_the_pane_ends_it() {
    let mut harness = Harness::start();
    harness.set_status(AgentStatus::Working);
    let (reply, _replied) = CommandReply::channel();
    harness.session.handle(Input::Page {
        command: PageCommand::Start {
            choices: RoundChoices::default(),
            start: harness.offered_start(),
        },
        reply,
    });

    harness.handle_until_step("finish its turn");
    let RoundStage::Starting {
        step: Some(step), ..
    } = harness.page.stage()
    else {
        panic!("{:?}", harness.page.stage());
    };
    assert!(step.contains("finish its turn"), "{step}");

    harness.session.handle(Input::Command(Command::Cancel));
    assert!(matches!(harness.page.stage(), RoundStage::NoRound { .. }));
    let late = harness.inbox.recv().unwrap();
    harness.session.handle(late);
    assert!(harness.agents.prompts().is_empty());
    assert!(matches!(harness.page.stage(), RoundStage::NoRound { .. }));
}

#[test]
fn a_stopped_start_whose_agent_comes_later_starts_no_round() {
    let mut harness = Harness::start();
    harness.set_status(AgentStatus::Working);
    let (reply, _replied) = CommandReply::channel();
    harness.session.handle(Input::Page {
        command: PageCommand::Start {
            choices: RoundChoices::default(),
            start: harness.offered_start(),
        },
        reply,
    });
    harness.handle_until_step("finish its turn");
    harness.session.handle(Input::Command(Command::Cancel));

    let late = harness.inbox.recv().unwrap();
    harness.session.handle(late);

    assert!(matches!(harness.page.stage(), RoundStage::NoRound { .. }));
    assert!(harness.agents.prompts().is_empty());
}

#[test]
fn a_kept_conversation_is_told_and_stays_on_the_page_with_the_first_turn() {
    let mut harness = Harness::start();

    assert_eq!(harness.start_on_page(), Ok(()));

    let toast = harness.next::<ui_events::ToastRequested>();
    assert!(toast.text.contains("Codex asks"), "{}", toast.text);
    let RoundStage::AgentWorking { note, .. } = harness.page.stage() else {
        panic!("{:?}", harness.page.stage());
    };
    assert_eq!(note.as_deref(), Some(toast.text.as_str()));
}

#[test]
fn a_second_start_while_one_waits_for_the_agent_is_refused() {
    let mut harness = Harness::start();
    harness.set_status(AgentStatus::Working);
    let start = harness.offered_start();
    let start_again = |harness: &mut Harness| {
        let (reply, replied) = CommandReply::channel();
        harness.session.handle(Input::Page {
            command: PageCommand::Start {
                choices: RoundChoices::default(),
                start: start.clone(),
            },
            reply,
        });
        replied.blocking_recv().unwrap()
    };

    assert_eq!(start_again(&mut harness), Ok(()));
    harness.handle_until_step("finish its turn");

    assert_eq!(
        start_again(&mut harness),
        Err(CommandRefusal::AlreadyApplied)
    );
}
