use review_explore::{Command, DispatchState};
use review_explore_page::{
    CommandRefusal, ImplementationState, Interruption, PageCommand, Recovery, RoundStage,
};
use review_thread_service::PromptError;
use ui_events::ExploreProgress;

use super::*;

impl Harness {
    fn swallow_prompts(&self, swallow: bool) {
        self.agents.swallow_prompts(&PaneId(PANE.into()), swallow);
    }

    fn set_agent_status(&self, status: AgentStatus) {
        let mut current = agent();
        current.agent_status = status;
        self.agents.upsert_agent(current);
    }

    fn prompt_failed(&mut self) -> String {
        let input = self.inbox.recv_timeout(Duration::from_secs(10)).unwrap();
        self.session.handle(input);
        self.next::<ui_events::ExploreFinished>()
            .result
            .expect_err("the prompt failed")
    }
}

fn turn_index_path(prompt: &str) -> std::path::PathBuf {
    let index = prompt
        .split_whitespace()
        .find(|word| word.ends_with(review_explore_runner::INDEX))
        .expect("prompt names index.md");
    std::path::PathBuf::from(index)
}

fn access_of(prompt: &str) -> String {
    prompt
        .lines()
        .find_map(|line| line.strip_prefix("Explore review access: "))
        .unwrap()
        .to_owned()
}

#[test]
fn a_turn_the_agent_does_not_start_on_waits_for_a_retry_of_the_same_request() {
    let mut harness = Harness::start();
    harness.capture();
    let kickoff = harness.request(None);
    harness.swallow_prompts(true);

    harness
        .session
        .handle(Input::Command(Command::Turn(Box::new(kickoff.clone()))));

    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    let failure = harness.prompt_failed();
    assert_eq!(failure, PromptError::NotStarted.to_string());
    assert_eq!(
        harness.saved().turns[&kickoff.request].state,
        DispatchState::NotStarted
    );
    assert_eq!(
        harness.page.stage(),
        RoundStage::Interrupted {
            request: Some(kickoff.request.clone()),
            attempt: Some(harness.saved().turns[&kickoff.request].attempt.clone()),
            interruption: Interruption::NotStarted,
            answer: None,
        }
    );

    let restored = harness.reopen();
    assert_eq!(restored.progress, ExploreProgress::NotStarted);

    harness.adopt(&restored);
    harness.swallow_prompts(false);
    let retry = harness.exploration.as_mut().unwrap().retry().unwrap();
    assert_eq!(retry.request, kickoff.request);
    harness.delivered_prompt();
    harness
        .session
        .handle(Input::Command(Command::Retry(Box::new(retry.clone()))));
    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    let prompt = harness.delivered_prompt();
    assert!(prompt.contains(&format!("Explore request: {}\n", kickoff.request)));
    let access = prompt
        .lines()
        .find_map(|line| line.strip_prefix("Explore review access: "))
        .unwrap()
        .to_owned();
    assert!(applied(harness.submit(&access, question(&retry, 1))));
    assert_eq!(
        harness.saved().turns[&kickoff.request].state,
        DispatchState::Delivered
    );
}

#[test]
fn an_implementation_request_the_agent_does_not_start_on_is_sent_again_as_it_was() {
    let mut harness = Harness::start();
    harness.conclude();
    let request = harness
        .saved()
        .exploration
        .implementation("Add a regression test.".into())
        .unwrap();
    harness.swallow_prompts(true);

    harness
        .session
        .handle(Input::Command(Command::Implement(request.clone())));

    let finished = harness.next::<ui_events::ExploreImplementationFinished>();
    assert_eq!(
        finished.state,
        review_explore::ImplementationState::NotStarted
    );
    harness.session.handle(Input::StorageChanged);
    let saved = harness.saved();
    assert_eq!(
        saved.implementations[&request.delivery].state,
        DispatchState::NotStarted
    );
    let RoundStage::Conclusion {
        implementation: Some(shown),
        ..
    } = harness.page.stage()
    else {
        panic!("the page shows {:?}", harness.page.stage());
    };
    assert_eq!(shown.state, ImplementationState::NotStarted);

    harness.swallow_prompts(false);
    let prompts = harness.agents.prompts().len();
    harness
        .session
        .handle(Input::Command(Command::Implement(request.clone())));
    let finished = harness.next::<ui_events::ExploreImplementationFinished>();
    assert_eq!(finished.state, review_explore::ImplementationState::Sent);
    assert_eq!(finished.request, request);
    let prompts = &harness.agents.prompts()[prompts..];
    assert_eq!(prompts.len(), 1);
    assert_eq!(
        prompts[0].text,
        review_explore_runner::implementation_prompt(
            &request,
            review_explore::ChangeAuthor::Reviewer
        )
    );
    assert_eq!(harness.saved().implementations.len(), 1);
}

#[test]
fn a_turn_whose_agent_starts_late_clears_retry_and_accepts_its_answer() {
    let mut harness = Harness::start();
    harness.capture();
    let kickoff = harness.request(None);
    harness.swallow_prompts(true);

    harness
        .session
        .handle(Input::Command(Command::Turn(Box::new(kickoff.clone()))));
    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    let prompt = harness.delivered_prompt();
    let access = access_of(&prompt);
    let index = turn_index_path(&prompt);
    assert!(index.exists());
    assert_eq!(harness.prompt_failed(), PromptError::NotStarted.to_string());
    assert!(matches!(
        harness.page.stage(),
        RoundStage::Interrupted {
            interruption: Interruption::NotStarted,
            ..
        }
    ));

    harness.set_agent_status(AgentStatus::Working);
    let started = harness.inbox.recv_timeout(Duration::from_secs(5)).unwrap();
    harness.session.handle(started);

    assert!(matches!(
        harness.page.stage(),
        RoundStage::AgentWorking { ref request, .. } if *request == kickoff.request
    ));
    let saved = harness.saved();
    assert_eq!(
        saved.turns[&kickoff.request].state,
        DispatchState::Delivered
    );
    assert_eq!(saved.turns[&kickoff.request].request.response_error, None);
    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    assert_eq!(harness.agents.prompts().len(), 1);
    assert!(index.exists(), "the turn folder stays on disk");
    assert!(applied(harness.submit(&access, question(&kickoff, 1))));
    assert!(matches!(harness.page.stage(), RoundStage::Question { .. }));
}

#[test]
fn a_late_submission_on_a_not_started_turn_is_accepted_without_a_working_event() {
    let mut harness = Harness::start();
    harness.capture();
    let kickoff = harness.request(None);
    harness.swallow_prompts(true);

    harness
        .session
        .handle(Input::Command(Command::Turn(Box::new(kickoff.clone()))));
    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    let access = access_of(&harness.delivered_prompt());
    assert_eq!(harness.prompt_failed(), PromptError::NotStarted.to_string());

    assert!(applied(harness.submit(&access, question(&kickoff, 1))));
    assert_eq!(
        harness.saved().turns[&kickoff.request].state,
        DispatchState::Delivered
    );
    assert!(matches!(harness.page.stage(), RoundStage::Question { .. }));
}

#[test]
fn retrying_a_not_started_turn_while_the_agent_works_keeps_it_live_with_no_second_prompt() {
    let mut harness = Harness::start();
    harness.capture();
    let kickoff = harness.request(None);
    harness.swallow_prompts(true);

    harness
        .session
        .handle(Input::Command(Command::Turn(Box::new(kickoff.clone()))));
    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    let prompt = harness.delivered_prompt();
    let access = access_of(&prompt);
    let index = turn_index_path(&prompt);
    assert_eq!(harness.prompt_failed(), PromptError::NotStarted.to_string());
    let attempt = harness.saved().turns[&kickoff.request].attempt.clone();

    harness.set_agent_status(AgentStatus::Working);
    let reply = harness.on_page(PageCommand::Recover(Recovery::Retry {
        request: kickoff.request.clone(),
        attempt,
    }));
    assert_eq!(reply, Ok(()));
    assert!(matches!(
        harness.page.stage(),
        RoundStage::AgentWorking { ref request, .. } if *request == kickoff.request
    ));
    harness.threads.prompt_sender().flush();
    assert_eq!(harness.agents.prompts().len(), 1);
    assert!(index.exists(), "the turn folder is not deleted");
    assert!(applied(harness.submit(&access, question(&kickoff, 1))));
    assert!(matches!(harness.page.stage(), RoundStage::Question { .. }));
}

#[test]
fn retrying_a_stopped_turn_while_the_agent_works_sends_no_second_prompt_and_keeps_the_folder() {
    let mut harness = Harness::start();
    harness.capture();
    let kickoff = harness.request(None);
    harness.turn(&kickoff);
    let index = turn_index_path(&harness.agents.prompts().last().unwrap().text);
    harness.set_agent_status(AgentStatus::Working);
    harness.session.handle(Input::Command(Command::Cancel));
    let attempt = harness.saved().turns[&kickoff.request].attempt.clone();

    let reply = harness.on_page(PageCommand::Recover(Recovery::Retry {
        request: kickoff.request.clone(),
        attempt,
    }));
    assert!(
        matches!(&reply, Err(CommandRefusal::Failed(message)) if message.contains("working")),
        "{reply:?}"
    );
    harness.threads.prompt_sender().flush();
    assert_eq!(harness.agents.prompts().len(), 1);
    assert!(index.exists(), "the turn folder stays on disk");
}

#[test]
fn stopping_a_not_started_turn_ignores_a_late_start_and_refuses_retry_while_working() {
    let mut harness = Harness::start();
    harness.capture();
    let kickoff = harness.request(None);
    harness.swallow_prompts(true);

    harness
        .session
        .handle(Input::Command(Command::Turn(Box::new(kickoff.clone()))));
    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    let _prompt = harness.delivered_prompt();
    assert_eq!(harness.prompt_failed(), PromptError::NotStarted.to_string());
    let attempt = harness.saved().turns[&kickoff.request].attempt.clone();

    harness.set_agent_status(AgentStatus::Working);
    let queued_start = harness.inbox.recv_timeout(Duration::from_secs(5)).unwrap();
    harness.session.handle(Input::Command(Command::Cancel));
    harness.session.handle(queued_start);

    assert_eq!(
        harness.saved().turns[&kickoff.request].state,
        DispatchState::NotStarted
    );
    assert!(matches!(
        harness.page.stage(),
        RoundStage::Interrupted {
            interruption: Interruption::NotStarted,
            ..
        }
    ));

    let reply = harness.on_page(PageCommand::Recover(Recovery::Retry {
        request: kickoff.request.clone(),
        attempt,
    }));
    assert!(
        matches!(&reply, Err(CommandRefusal::Failed(message)) if message.contains("working")),
        "{reply:?}"
    );
    assert_eq!(
        harness.saved().turns[&kickoff.request].state,
        DispatchState::NotStarted
    );
    harness.threads.prompt_sender().flush();
    assert_eq!(harness.agents.prompts().len(), 1);
}

#[test]
fn a_stale_turn_started_event_does_not_cancel_a_newer_attempts_start_watch() {
    let mut harness = Harness::start();
    harness.capture();
    let kickoff = harness.request(None);
    harness.swallow_prompts(true);

    harness
        .session
        .handle(Input::Command(Command::Turn(Box::new(kickoff.clone()))));
    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    let _first_prompt = harness.delivered_prompt();
    assert_eq!(harness.prompt_failed(), PromptError::NotStarted.to_string());

    harness.set_agent_status(AgentStatus::Working);
    let stale_start = harness.inbox.recv_timeout(Duration::from_secs(5)).unwrap();
    harness.set_agent_status(AgentStatus::Idle);

    let first_attempt = harness.saved().turns[&kickoff.request].attempt.clone();
    assert_eq!(
        harness.on_page(PageCommand::Recover(Recovery::Retry {
            request: kickoff.request.clone(),
            attempt: first_attempt,
        })),
        Ok(())
    );
    assert!(harness.next::<ui_events::ExplorePosted>().result.is_ok());
    let _second_prompt = harness.delivered_prompt();
    assert_eq!(harness.prompt_failed(), PromptError::NotStarted.to_string());

    harness.session.handle(stale_start);
    assert_eq!(
        harness.saved().turns[&kickoff.request].state,
        DispatchState::NotStarted
    );

    harness.set_agent_status(AgentStatus::Working);
    let fresh_start = harness.inbox.recv_timeout(Duration::from_secs(5)).unwrap();
    harness.session.handle(fresh_start);
    assert_eq!(
        harness.saved().turns[&kickoff.request].state,
        DispatchState::Delivered
    );
    assert!(matches!(
        harness.page.stage(),
        RoundStage::AgentWorking { ref request, .. } if *request == kickoff.request
    ));
}
