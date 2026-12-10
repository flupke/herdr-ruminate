use std::fs;

use review_explore::{DispatchState, ImplementationState};
use review_explore_page::{PageCommand, Recovery};

use super::*;

const NEW_PANE: &str = "worker-pane";
const TASKS: &str = "Add a regression test.";

impl Harness {
    fn with_herdr_bowtie_finishing(&mut self, finish: &str) -> std::path::PathBuf {
        let asked = self.state.path().join("asked");
        self.install_herdr_bowtie(&format!(
            "echo \"$*\" >> '{}'\ncase \"$2\" in finish) {finish} ;; *) exit 4 ;; esac",
            asked.display()
        ));
        asked
    }

    fn implement_concluded(&mut self) -> review_explore::ImplementationRequest {
        self.conclude();
        let conclusion = self.conclusion_request();
        assert_eq!(self.implement_on_page(&conclusion, None, TASKS), Ok(()));
        let saved = self.saved();
        let [delivery] = saved.implementations.values().collect::<Vec<_>>()[..] else {
            panic!("saved requests: {:?}", saved.implementations);
        };
        delivery.request.clone()
    }

    fn handle_worker_news_until(&mut self, done: impl Fn(&Self) -> bool) {
        while !done(self) {
            let input = self.inbox.recv().unwrap();
            self.session.handle(input);
        }
    }

    fn handle_worker_news_until_done(&mut self) {
        let done = self.handle_worker_news_before_done();
        self.session.handle(done);
    }

    fn handle_worker_news_before_done(&mut self) -> Input {
        loop {
            let input = self.inbox.recv().unwrap();
            if matches!(&input, Input::ImplementationWorker(news) if news.is_done()) {
                return input;
            }
            self.session.handle(input);
        }
    }

    fn tasks_sent_to(&self) -> Vec<PaneId> {
        self.threads.prompt_sender().flush();
        self.agents
            .prompts()
            .into_iter()
            .filter(|prompt| prompt.text.contains(TASKS))
            .map(|prompt| prompt.pane_id)
            .collect()
    }
}

#[test]
fn an_implement_puts_herdr_bowtie_s_worker_back_and_sends_it_the_request() {
    let mut harness = Harness::start();
    let asked =
        harness.with_herdr_bowtie_finishing(&format!("echo '{{\"terminal\":\"{NEW_PANE}\"}}'"));
    let mut worker = agent();
    worker.pane_id = PaneId(NEW_PANE.into());
    worker.agent_session.as_mut().unwrap().value = "worker-session".into();

    let mut other = agent();
    other.pane_id = PaneId("other-pane".into());
    harness.agents.upsert_agent(other.clone());

    harness.implement_concluded();
    harness.agents.upsert_agent(worker);
    let done = harness.handle_worker_news_before_done();
    harness.session.target.observe_focus(&other.pane_id);
    harness.session.handle(done);

    assert_eq!(
        harness.implementation_finished().state,
        ImplementationState::Sent
    );
    assert_eq!(
        fs::read_to_string(&asked).unwrap().lines().last(),
        Some(format!("human-reviews finish --replace {PANE}").as_str())
    );
    assert_eq!(harness.tasks_sent_to(), [PaneId(NEW_PANE.into())]);
}

#[test]
fn an_implement_beside_an_agent_herdr_bowtie_did_not_start_sends_it_the_request() {
    let mut harness = Harness::start();
    harness.with_herdr_bowtie_finishing("exit 4");
    let mut other = agent();
    other.pane_id = PaneId("other-pane".into());
    harness.agents.upsert_agent(other.clone());

    harness.implement_concluded();
    harness.session.target.observe_focus(&other.pane_id);
    harness.handle_worker_news_until_done();

    assert_eq!(
        harness.implementation_finished().state,
        ImplementationState::Sent
    );
    assert_eq!(harness.tasks_sent_to(), [PaneId(PANE.into())]);
    assert!(
        harness
            .agents
            .prompts()
            .iter()
            .all(|prompt| prompt.text != "/clear"),
        "the agent keeps its conversation"
    );
}

#[test]
fn a_refused_swap_saves_the_request_as_not_sent_with_herdr_bowtie_s_reason() {
    let mut harness = Harness::start();
    harness.with_herdr_bowtie_finishing("echo 'the task is not in review' >&2; exit 1");

    let request = harness.implement_concluded();
    harness.handle_worker_news_until_done();

    let not_sent = ImplementationState::NotSent("the task is not in review".into());
    assert_eq!(harness.implementation_finished().state, not_sent);
    assert_eq!(
        harness.saved().implementations[&request.delivery].state,
        DispatchState::NotSent("the task is not in review".into())
    );
    assert_eq!(
        harness.shown_implementation().map(|shown| shown.state),
        Some(not_sent)
    );
    assert!(harness.tasks_sent_to().is_empty());
}

#[test]
fn the_page_shows_what_the_swap_waits_for_and_a_cancel_stops_it_before_the_request_goes() {
    let mut harness = Harness::start();
    harness.with_herdr_bowtie_finishing("echo '{\"terminal\":\"worker-pane\"}'");

    let request = {
        harness.conclude();
        harness.set_status(AgentStatus::Working);
        let conclusion = harness.conclusion_request();
        assert_eq!(harness.implement_on_page(&conclusion, None, TASKS), Ok(()));
        harness
            .saved()
            .implementations
            .values()
            .next()
            .unwrap()
            .request
            .clone()
    };
    harness.handle_worker_news_until(|harness| {
        harness
            .shown_implementation()
            .and_then(|shown| shown.step)
            .is_some()
    });

    let shown = harness.shown_implementation().unwrap();
    assert_eq!(shown.state, ImplementationState::Sending);
    assert!(
        shown.step.as_deref().unwrap().contains("finish its turn"),
        "{shown:?}"
    );
    assert_eq!(
        harness.on_page(PageCommand::Recover(Recovery::CancelImplementation {
            delivery: request.delivery.clone(),
        })),
        Ok(())
    );
    assert_eq!(
        harness.implementation_finished().state,
        ImplementationState::Cancelled
    );
    assert_eq!(
        harness.saved().implementations[&request.delivery].state,
        DispatchState::Cancelled
    );
    harness.handle_worker_news_until_done();
    assert!(harness.tasks_sent_to().is_empty());
    assert_eq!(
        harness.saved().implementations[&request.delivery].state,
        DispatchState::Cancelled
    );
}
