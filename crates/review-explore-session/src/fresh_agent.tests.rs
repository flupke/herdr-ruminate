use std::fs;
use std::os::unix::fs::PermissionsExt;

use review_explore::{Command, RoundChoices};
use review_explore_page::{CommandRefusal, PageCommand, RoundStage};

use super::*;

impl Harness {
    fn install_herdr_bowtie(&mut self, script: &str) {
        let program = self.state.path().join("herdr-bowtie");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        self.herdr_bowtie = HerdrBowtie::at(program);
        self.reopen();
    }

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

const REFUSAL: &str = "the task has background work";

#[test]
fn a_refused_replacement_stops_the_start_in_the_pane_and_shows_why() {
    let mut harness = Harness::start();
    harness.install_herdr_bowtie(&format!("echo '{REFUSAL}' >&2; exit 1"));

    harness.session.handle(Input::Command(Command::Start));
    harness.await_fresh_agent();

    let captured = harness.next::<ui_events::ExploreCaptured>();
    assert_eq!(captured.result.err().as_deref(), Some(REFUSAL));
    let RoundStage::StartFailed { failure, .. } = harness.page.stage() else {
        panic!("{:?}", harness.page.stage());
    };
    assert_eq!(failure, REFUSAL);
    assert!(harness.agents.prompts().is_empty());
}

#[test]
fn a_refused_replacement_stops_a_start_from_the_page_and_shows_why() {
    let mut harness = Harness::start();
    harness.install_herdr_bowtie(&format!("echo '{REFUSAL}' >&2; exit 1"));

    assert_eq!(harness.start_on_page(), Ok(()));

    assert!(harness.next::<ui_events::ExplorePageStart>().0.is_ok());
    assert_eq!(
        harness.next::<ui_events::ExplorePageStart>().0,
        Err(REFUSAL.into())
    );
    assert!(matches!(
        harness.page.stage(),
        RoundStage::StartFailed { .. }
    ));
    assert!(harness.agents.prompts().is_empty());
}

#[test]
fn a_start_that_can_start_no_round_replaces_no_agent() {
    let mut harness = Harness::start();
    let asked = harness.state.path().join("asked");
    harness.install_herdr_bowtie(&format!("touch '{}'; exit 4", asked.display()));
    harness.review_everything();

    harness.session.handle(Input::Command(Command::Start));
    harness.await_fresh_agent();

    assert!(harness.next::<ui_events::ExploreCaptured>().result.is_err());
    assert!(!asked.exists(), "the agent beside the pane stays");
}

#[test]
fn the_kickoff_goes_to_the_agent_that_took_the_place_of_the_earlier_one() {
    let mut harness = Harness::start();
    harness.install_herdr_bowtie("echo '{\"terminal\":\"new-pane\"}'");
    let mut new = agent();
    new.pane_id = PaneId("new-pane".into());
    new.agent_session.as_mut().unwrap().value = "new-session".into();
    harness.agents.upsert_agent(new);

    harness.session.handle(Input::Command(Command::Start));
    harness.await_fresh_agent();
    let captured = harness.next::<ui_events::ExploreCaptured>();
    harness.exploration = Some(Exploration::new(captured.result.unwrap()));
    let kickoff = harness.request(None);
    harness
        .session
        .handle(Input::Command(Command::Turn(Box::new(kickoff))));

    harness.threads.prompt_sender().flush();
    let prompts = harness.agents.prompts();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].pane_id, PaneId("new-pane".into()));
}

#[test]
fn the_start_shows_what_it_waits_for_and_a_stop_in_the_pane_ends_it() {
    let mut harness = Harness::start();
    harness.set_status(AgentStatus::Working);
    harness.session.handle(Input::Command(Command::Start));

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
    assert!(
        harness.next::<ui_events::ExploreCaptured>().result.is_err(),
        "the pane stops waiting for the capture"
    );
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
