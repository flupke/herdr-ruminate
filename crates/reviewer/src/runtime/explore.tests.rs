use super::*;
use review_explore::{AnswerInput, Command as ExploreCommand, Exploration, TopicStatus};

#[path = "explore/conclusion.tests.rs"]
mod conclusion;
#[path = "explore/prompt_hooks.tests.rs"]
mod prompt_hooks;

impl ReviewFlowFixture {
    pub(super) fn explore(&self, command: ExploreCommand) {
        self.runtime.perform([Action::Explore(command)]);
    }
}

pub(super) struct ExploreFlow {
    pub(super) fixture: ReviewFlowFixture,
    pub(super) exploration: Exploration,
    prompt_offset: usize,
    endpoint: review_api::Endpoint,
    pub(super) access: String,
    pub(super) state: SavedState,
    pub(super) holds_turns: bool,
}

struct McpAnswered;

impl ExploreFlow {
    fn start(kind: RepoType) -> Self {
        Self::start_on(ReviewFlowFixture::start(kind, |_, _| {}))
    }

    pub(super) fn start_on(fixture: ReviewFlowFixture) -> Self {
        let state = SavedState::watch(fixture.runtime.state.path());
        let repository =
            review_repository::repository::Repository::discover(fixture.runtime.files.root())
                .unwrap()
                .with_state_root(fixture.runtime.state.path());
        let snapshot = review_test_support::complete_repository_snapshot(&repository);
        let comparison = std::sync::Arc::new(
            review_explore::Comparison::prepare(&repository, &snapshot).unwrap(),
        );
        let endpoint = fixture.endpoint;
        Self {
            endpoint,
            access: String::new(),
            fixture,
            exploration: Exploration::new(comparison),
            prompt_offset: 0,
            state,
            holds_turns: false,
        }
    }

    pub(super) fn start_from_page(&mut self) -> review_explore::TurnRequest {
        let (reply, replied) = review_explore_page::CommandReply::channel();
        let review_explore_page::RoundStage::NoRound { start } = self.fixture.page.stage() else {
            panic!("the page offers no start: {:?}", self.fixture.page.stage());
        };
        self.fixture
            .runtime
            .effects
            .explore_inbox()
            .deliver(review_explore_session::Input::Page {
                command: review_explore_page::PageCommand::Start {
                    choices: review_explore::RoundChoices::default(),
                    start,
                },
                reply,
            });
        assert_eq!(replied.blocking_recv(), Ok(Ok(())));
        loop {
            let event = self.fixture.runtime.next_event();
            if let Some(posted) = event.downcast_ref::<ui_events::ExplorePosted>()
                && posted.request.is_kickoff()
            {
                let round = posted.result.as_ref().expect("the kickoff is saved");
                self.exploration = round.exploration.clone();
                return round.exploration.retry_request().unwrap().clone();
            }
        }
    }

    pub(super) fn post_turn(
        &mut self,
        request: &review_explore::TurnRequest,
    ) -> review_explore::TurnRequest {
        if request.is_kickoff() {
            return self.start_from_page();
        }
        self.fixture
            .explore(ExploreCommand::Turn(Box::new(request.clone())));
        loop {
            let event = self.fixture.runtime.next_event();
            if let Some(posted) = event.downcast_ref::<ui_events::ExplorePosted>()
                && posted.request.request == request.request
            {
                let round = posted.result.as_ref().expect("the turn is saved");
                self.exploration = round.exploration.clone();
                return round.exploration.retry_request().unwrap().clone();
            }
        }
    }

    pub(super) fn turn(&mut self, answer: Option<AnswerInput>, version: u32) {
        let question = self.exploration.questions.last().cloned();
        let request = self.exploration.request(answer, question.as_ref()).unwrap();
        let from = self.fixture.herdr.received().len();
        let request = self.post_turn(&request);
        self.wait_for_prompt(&request);
        let statuses = self.holds_turns.then(|| {
            self.fixture.herdr.wait_for_agent_event(
                from,
                "the agent's turn",
                &fake_agent::Event::TurnStarted,
            );
            let statuses = self
                .fixture
                .herdr
                .server
                .agent_statuses(&self.fixture.herdr.pane_id);
            statuses.wait_for(herdr_client::protocol::AgentStatus::Working);
            statuses
        });
        let response = agent_update(&request, version);
        for field in ["instance", "request"] {
            let mut mismatched = response.clone();
            mismatched[field] = "another-turn".into();
            let rejected = self.submit(&mismatched);
            assert!(rejected.is_err(), "{rejected:?}");
        }
        if version == 1 {
            let mut invalid = response.clone();
            invalid["next"]["alternatives"] = serde_json::json!([]);
            let rejected = self.submit(&invalid).unwrap_err();
            assert!(rejected.contains("two to five"), "{rejected}");
            assert!(self.exploration.questions.is_empty());
        }
        let accepted = self.submit(&response);
        assert!(accepted.is_ok(), "{accepted:?}");
        let retry = self.submit(&response).unwrap();
        assert_eq!(retry["applied"], false, "{retry}");
        if let Some(statuses) = statuses {
            self.fixture
                .herdr
                .events()
                .send(&agent_role(), &fake_agent::Command::EndTurn);
            statuses.wait_for(herdr_client::protocol::AgentStatus::Idle);
        }
    }

    pub(super) fn submit(
        &mut self,
        update: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        self.call("submit_question", serde_json::json!({"update": update}))
    }

    fn call(
        &mut self,
        tool: &'static str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        self.call_with_ack(tool, arguments, true)
    }

    fn call_with_ack(
        &mut self,
        tool: &'static str,
        arguments: serde_json::Value,
        acknowledge: bool,
    ) -> Result<serde_json::Value, String> {
        let access = self.access.clone();
        let endpoint = self.endpoint;
        let mut payload = if tool == "submit_conclusion" {
            serde_json::json!({"tool": "submit_conclusion", "conclusion": arguments})
        } else {
            let mut map = match arguments {
                serde_json::Value::Object(map) => map,
                _ => serde_json::Map::new(),
            };
            map.insert("tool".into(), tool.into());
            serde_json::Value::Object(map)
        };
        payload["access"] = access.into();
        let (sent, result) = mpsc::channel();
        let answered = self.fixture.runtime.background.clone();
        let client = thread::spawn(move || {
            let response = match serde_json::from_value::<review_api::WireRequest>(payload) {
                Ok(request) => review_api::call(endpoint, &request),
                Err(error) => Err(error.to_string()),
            };
            sent.send(response).unwrap();
            answered
                .send(component_core::EventEnvelope::new(McpAnswered))
                .unwrap();
        });
        loop {
            let event = self.fixture.runtime.next_event();
            if event.downcast_ref::<McpAnswered>().is_some() {
                break;
            }
            if let Some(event) = event.downcast_ref::<ui_events::ExploreCommitted>()
                && acknowledge
            {
                self.exploration = event.round.exploration.clone();
                let _ = event.response.send(Ok(event.applied));
            }
        }
        client.join().unwrap();
        result.recv().unwrap()
    }

    pub(super) fn wait_for_prompt(&mut self, request: &review_explore::TurnRequest) {
        let offset = self.prompt_offset;
        let has_access = |prompts: &[String]| {
            prompts.get(offset..).is_some_and(|new| {
                new.iter()
                    .any(|prompt| prompt.contains("Explore review access: "))
            })
        };
        let prompts = self
            .fixture
            .herdr
            .wait_for_prompts("the Explore prompt", has_access);
        let prompt = prompts_text(&prompts[offset..]);
        let access = prompt
            .lines()
            .find_map(|line| line.strip_prefix("Explore review access: "))
            .unwrap();
        assert!(prompt.contains(&format!("Explore request: {}\n", request.request)));
        assert!(prompt.contains(&format!("Explore round: {}\n", request.instance)));
        assert!(prompt.contains(&format!("Checkpoint: {}\n", request.checkpoint.checkpoint)));
        assert!(prompt.contains(&format!(
            "Review unit: {}\n",
            request.checkpoint.review_unit.as_str()
        )));
        self.access = access.to_owned();
        if let Some(answer) = &request.answer {
            assert!(prompt.contains(&format!("Answer ID: {}\n", answer.id)));
        }
        assert!(prompt.contains(self.fixture.runtime.repository.root().to_str().unwrap()));
        self.prompt_offset = prompts.len();
    }

    pub(super) fn saved(&self) -> review_explore::ExploreRound {
        self.fixture
            .runtime
            .store
            .load_explore(&self.fixture.review_unit, &self.exploration.instance)
            .unwrap()
            .unwrap()
    }

    fn native_status(&self, status: herdr_client::protocol::AgentStatus) {
        self.fixture.herdr.release_agent();
        if status == herdr_client::protocol::AgentStatus::Working {
            self.fixture.herdr.show_working();
        } else {
            self.fixture.herdr.show_idle();
        }
    }

    fn finish(self) {
        drop(self.fixture);
    }

    fn wait_for_failure(&mut self, request: &review_explore::TurnRequest) {
        loop {
            let event = self.fixture.runtime.next_event();
            if let Some(finished) = event.downcast_ref::<ui_events::ExploreFinished>()
                && finished.request == request.request
            {
                assert!(finished.result.is_err(), "{:?}", finished.result);
                return;
            }
        }
    }

    fn wait_for_dispatch(
        &self,
        request: &review_explore::TurnRequest,
        state: &review_explore::DispatchState,
    ) {
        let saved = || self.saved().turns[&request.request].state.clone();
        self.state.wait_until(
            "the turn's dispatch",
            || (saved() == *state).then_some(()),
            || format!("the turn stayed {:?}", saved()),
        );
    }

    fn skip_prompts(&mut self) {
        self.fixture.herdr.mark();
        self.prompt_offset = self.fixture.herdr.prompts().len();
    }

    fn settled_prompts(&self) -> Vec<String> {
        self.fixture.settle();
        self.fixture.herdr.prompts()
    }
}

pub(super) fn agent_update(
    request: &review_explore::TurnRequest,
    version: u32,
) -> serde_json::Value {
    let interpretation = request.answer.as_ref().map(|answer| {
        match answer.option.as_ref().filter(|_| answer.text.is_empty()) {
            Some(option) if option.outcome != TopicStatus::NeedsFollowUp => serde_json::json!({
                "answer":answer.id,"status":option.outcome,"recap":"Recorded the choice.","follow_ups":[]
            }),
            _ => serde_json::json!({
                "answer":answer.id,"status":"needs_follow_up","recap":"Recorded: keep resolved; add regression test — follow-up.","follow_ups":["Add regression test"]
            }),
        }
    });
    serde_json::json!({
        "instance":request.instance,"request":request.request,"checkpoint":request.checkpoint,
        "interpretation":interpretation, "reply":{"text":"I checked the policy.","evidence":[]},
        "topics":[{"id":format!("topic{version}"),"title":"Policy consequence","entries":[{"path":"reviewed.rs","side":"new","lines":null}],"status":"open"}],
        "next":{"id":format!("q{version}"),"version":1,"topic":format!("topic{version}"),"text":"Keep resolved conversations resolved?",
            "rationale":null,"visual":null,"alternatives":[{"id":"keep","text":"Keep resolved","outcome":"accepted"},{"id":"change","text":"Reopen","outcome":"needs_follow_up"}],"evidence":[{"path":"reviewed.rs","side":"new","lines":{"first_line":1,"last_line":1},"notes":"Implements the policy that determines whether completed conversations should reopen"}]},
        "design":request.is_kickoff().then(|| serde_json::json!({
            "thesis":"A policy.","overview":{"thesis":"A policy.", "body":"A policy."},"data_flow":{"thesis":"None.", "body":"None."},"algorithm":{"thesis":"None.", "body":"None."},"alternatives":{"thesis":"None.", "body":"None."}
        })),
        "conclusion":null,"limitations":[],"findings":[]
    })
}

#[test]
fn explore_turn_prompts_a_working_agent_once() {
    let mut flow = ExploreFlow::start(RepoType::Git);
    flow.turn(None, 1);
    flow.skip_prompts();
    flow.fixture.herdr.swallow_prompts(true);
    flow.native_status(herdr_client::protocol::AgentStatus::Working);
    let question = flow.exploration.questions.last().cloned();
    let request = flow
        .exploration
        .request(
            Some(AnswerInput {
                option: Some("keep".into()),
                ..Default::default()
            }),
            question.as_ref(),
        )
        .unwrap();
    let request = flow.post_turn(&request);
    flow.wait_for_prompt(&request);
    flow.wait_for_dispatch(&request, &review_explore::DispatchState::Delivered);
    let explore_prompts = flow
        .settled_prompts()
        .iter()
        .filter(|prompt| prompt.contains(&format!("Explore request: {}\n", request.request)))
        .count();
    assert_eq!(explore_prompts, 1);
    flow.finish();
}

#[test]
fn a_kickoff_the_agent_does_not_start_on_waits_for_a_retry_of_the_same_request() {
    let mut flow =
        ExploreFlow::start_on(ReviewFlowFixture::start(RepoType::Git, |setup, herdr| {
            setup.agents = std::sync::Arc::new(
                herdr
                    .client()
                    .with_prompt_start_timeout(Duration::from_millis(200)),
            );
        }));
    flow.fixture.herdr.swallow_prompts(true);
    let request = flow.start_from_page();

    flow.wait_for_failure(&request);
    flow.wait_for_dispatch(&request, &review_explore::DispatchState::NotStarted);

    flow.skip_prompts();
    flow.fixture.herdr.swallow_prompts(false);
    flow.fixture
        .explore(ExploreCommand::Retry(Box::new(request.clone())));
    flow.wait_for_prompt(&request);
    flow.wait_for_dispatch(&request, &review_explore::DispatchState::Delivered);
    flow.finish();
}

#[test]
fn a_kickoff_whose_agent_starts_late_recovers_and_accepts_its_submission() {
    let mut flow =
        ExploreFlow::start_on(ReviewFlowFixture::start(RepoType::Git, |setup, herdr| {
            setup.agents = std::sync::Arc::new(
                herdr
                    .client()
                    .with_prompt_start_timeout(Duration::from_millis(200)),
            );
        }));
    flow.fixture.herdr.swallow_prompts(true);
    let request = flow.start_from_page();
    flow.wait_for_prompt(&request);

    flow.wait_for_failure(&request);
    flow.wait_for_dispatch(&request, &review_explore::DispatchState::NotStarted);

    flow.native_status(herdr_client::protocol::AgentStatus::Working);
    flow.wait_for_dispatch(&request, &review_explore::DispatchState::Delivered);
    let explore_prompts = flow
        .settled_prompts()
        .iter()
        .filter(|prompt| prompt.contains(&format!("Explore request: {}\n", request.request)))
        .count();
    assert_eq!(explore_prompts, 1);

    let accepted = flow.submit(&agent_update(&request, 1));
    assert!(accepted.is_ok(), "{accepted:?}");
    flow.finish();
}

#[test_case::test_case(RepoType::Git; "git")]
#[test_case::test_case(RepoType::Jj; "jj")]
fn selected_agent_receives_working_copy_turns_without_freshness_checks(kind: RepoType) {
    let mut flow = ExploreFlow::start(kind);
    flow.turn(None, 1);
    flow.turn(
        Some(AnswerInput {
            option: Some("keep".into()),
            text: "Keep resolved only if a regression test is added.\nPreserve \"{{TURN}}\" exactly — thanks.".into(),
            ..AnswerInput::default()
        }),
        2,
    );
    assert_eq!(flow.exploration.answers.len(), 1);
    assert_eq!(
        flow.exploration.topics["topic1"].status,
        TopicStatus::NeedsFollowUp
    );
    flow.fixture
        .runtime
        .files
        .write("unchanged-caller.rs", b"external edit\n");
    flow.fixture.runtime.effects.refresh().unwrap();
    flow.turn(
        Some(AnswerInput {
            text: "Continue with the working copy".into(),
            ..AnswerInput::default()
        }),
        3,
    );
    flow.finish();
}

#[test]
fn late_session_detection_preserves_the_interview_and_a_new_send_selects_the_replacement() {
    let mut flow = ExploreFlow::start(RepoType::Git);
    flow.turn(None, 1);
    flow.fixture.herdr.report_session("late-native-session");
    flow.turn(
        Some(AnswerInput {
            text: "Keep the policy from the first question.".into(),
            ..AnswerInput::default()
        }),
        2,
    );
    assert_eq!(flow.exploration.answers.len(), 1);
    flow.fixture.herdr.stop_agent();
    flow.fixture.herdr.start_agent(None, AgentLifecycle::Native);
    flow.fixture.herdr.show_idle();
    flow.fixture
        .herdr
        .report_session("different-native-session");
    let previous =
        serde_json::to_value(&flow.exploration.conversation.last().unwrap().update).unwrap();
    let rejected = flow.submit(&previous).unwrap_err();
    assert!(
        rejected.contains("different agent conversation"),
        "{rejected}"
    );
    let question = flow.exploration.questions.last().cloned().unwrap();
    let request = flow
        .exploration
        .request(
            Some(AnswerInput {
                text: "Do not deliver this answer to another conversation.".into(),
                ..AnswerInput::default()
            }),
            Some(&question),
        )
        .unwrap();
    flow.fixture
        .explore(ExploreCommand::Turn(Box::new(request.clone())));
    flow.wait_for_prompt(&request);
    assert!(
        flow.saved().last_agent_session.unwrap().matches(
            &flow
                .fixture
                .herdr
                .client()
                .get_agent(&flow.fixture.herdr.pane_id)
                .unwrap()
                .unwrap()
        )
    );
    flow.finish();
}

#[test]
fn cancelled_explore_access_rejects_submissions_without_changing_history() {
    let mut flow = ExploreFlow::start(RepoType::Git);
    flow.turn(None, 1);
    let previous = serde_json::to_value(&flow.exploration.conversation[0].update).unwrap();
    flow.fixture.explore(ExploreCommand::Cancel);
    let rejected = flow.submit(&previous).unwrap_err();
    assert!(rejected.contains("Obsolete Explore access"), "{rejected}");
    assert_eq!(flow.exploration.conversation.len(), 1);
    flow.finish();
}

#[test]
fn the_agent_revises_the_open_question_from_the_round_conversation() {
    let mut flow = ExploreFlow::start(RepoType::Git);
    flow.turn(None, 1);
    let mut question = serde_json::to_value(flow.exploration.questions.last().unwrap()).unwrap();
    question["version"] = 2.into();
    question["text"] = "Keep resolved conversations resolved, now that readers rebuild?".into();
    let revision = serde_json::json!({
        "revision": {
            "instance": flow.exploration.instance, "checkpoint": flow.exploration.comparison.checkpoint,
            "message": "message-1", "reason": "You said readers rebuild the cache.",
            "question": question,
        }
    });

    let accepted = flow.call("revise_question", revision.clone()).unwrap();
    assert_eq!(accepted["applied"], true, "{accepted}");
    assert_eq!(accepted["shown_as"], "Q1", "{accepted}");
    let revised = flow.exploration.conversation.last().unwrap();
    assert_eq!(revised.revision.as_ref().unwrap().message, "message-1");
    assert_eq!(flow.exploration.questions.last().unwrap().version, 2);
    let retry = flow.call("revise_question", revision).unwrap();
    assert_eq!(retry["applied"], false, "{retry}");
    let before_answer = flow.access.clone();
    flow.turn(
        Some(AnswerInput {
            option: Some("keep".into()),
            text: "Only with a regression test.".into(),
            ..Default::default()
        }),
        2,
    );
    assert_eq!(
        flow.exploration.answers[0]
            .question
            .as_ref()
            .unwrap()
            .version,
        2
    );
    let mut late = serde_json::to_value(flow.exploration.questions.last().unwrap()).unwrap();
    late["version"] = 2.into();
    let current = std::mem::replace(&mut flow.access, before_answer);
    let refused = flow
        .call(
            "revise_question",
            serde_json::json!({"revision": {
                "instance": flow.exploration.instance, "checkpoint": flow.exploration.comparison.checkpoint,
                "message": "message-2", "reason": "Too late.", "question": late,
            }}),
        )
        .unwrap_err();
    flow.access = current;
    assert!(refused.contains("next Explore turn"), "{refused}");
}
