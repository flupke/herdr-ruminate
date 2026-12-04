use review_explore::DispatchState;

use super::super::run_ahead::FakeAgent;
use super::*;

fn hooked_flow() -> ExploreFlow {
    let repository_files = repository_fixture(RepoType::Git);
    repository_files.write("reviewed.rs", b"pub fn reviewed() {}\n");
    let herdr = IsolatedHerdrServer::start_forkable(
        repository_files.root(),
        "session",
        FakeAgent::Forkable,
    );
    ExploreFlow::start_on(ReviewFlowFixture::start_on(
        repository_files,
        herdr,
        |setup, herdr| {
            setup.agents = std::sync::Arc::new(
                herdr
                    .client()
                    .with_prompt_start_timeout(Duration::from_millis(200)),
            );
        },
    ))
}

#[test]
fn a_prompt_the_agents_hook_reports_is_delivered_though_herdr_never_sees_the_agent_start() {
    let mut flow = hooked_flow();
    flow.turn(None, 1);
    flow.skip_prompts();
    flow.fixture.herdr.swallow_prompts(true);
    let question = flow.exploration.questions.last().cloned();
    let request = flow
        .exploration
        .request(
            Some(AnswerInput {
                text: "Keep it.".into(),
                ..Default::default()
            }),
            question.as_ref(),
        )
        .unwrap();

    let request = flow.post_turn(&request);

    flow.wait_for_prompt(&request);
    flow.wait_for_dispatch(&request, &DispatchState::Delivered);
    flow.finish();
}

#[test]
fn text_left_in_the_input_box_that_joins_a_prompt_is_blocked_and_retry_sends_the_prompt_alone() {
    let mut flow = hooked_flow();
    flow.turn(None, 1);
    flow.skip_prompts();
    let before = flow.settled_prompts().len();
    let herdr = &flow.fixture.herdr;
    herdr.run_cli(&["pane", "send-text", &herdr.pane_id.0, "half a thought "]);
    let question = flow.exploration.questions.last().cloned();
    let request = flow
        .exploration
        .request(
            Some(AnswerInput {
                text: "Keep it.".into(),
                ..Default::default()
            }),
            question.as_ref(),
        )
        .unwrap();

    let request = flow.post_turn(&request);

    let blocked = flow
        .fixture
        .herdr
        .events()
        .wait_for("the blocked prompt", |reported| {
            matches!(reported.event, fake_agent::Event::PromptBlocked { .. })
        });
    let fake_agent::Event::PromptBlocked { text } = blocked.event else {
        unreachable!()
    };
    assert!(text.starts_with("half a thought Explore round "), "{text}");
    flow.wait_for_failure(&request);
    let error = flow.state.wait_until(
        "the turn not sent",
        || match &flow.saved().turns[&request.request].state {
            DispatchState::NotSent(error) => Some(error.clone()),
            _ => None,
        },
        || format!("the turn stayed {:?}", flow.saved().turns[&request.request]),
    );
    assert!(error.ends_with(": half a thought"), "{error}");
    let herdr = &flow.fixture.herdr;
    herdr.run_cli(&["pane", "send-keys", &herdr.pane_id.0, "ctrl+u"]);
    assert!(
        flow.settled_prompts()[before..].is_empty(),
        "the agent took no turn on the joined prompt"
    );
    flow.fixture
        .explore(ExploreCommand::Retry(Box::new(request.clone())));

    flow.wait_for_prompt(&request);
    flow.wait_for_dispatch(&request, &DispatchState::Delivered);
    let settled = flow.settled_prompts();
    let prompts = &settled[before..];
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    assert!(!prompts[0].contains("half a thought"), "{prompts:?}");
    flow.finish();
}
