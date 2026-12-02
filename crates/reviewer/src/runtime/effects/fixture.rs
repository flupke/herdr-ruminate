use std::time::Duration;

use component_core::{ApplicationEvent, EventEnvelope};
use crossbeam_channel::{Sender as EventSender, unbounded};
use herdr_client::client::HerdrClient;
use herdr_client::protocol::{AgentTarget, TabId};
use review_repository::repository::{RepoType, Repository};
use review_significance::JevClassifier;
use review_source::ReviewCheckpoint;
use review_store::ReviewStore;
use review_test_support::{ReviewRepositoryFixture, repository_fixture};
use review_ui::{Action, Theme};
use ui_events::{RepositoryMetadataChanged, RepositoryRefreshFinished};

use super::{Effects, FreshAgentSetup, Outputs, RunAheadSetup, Setup};
use crate::runtime::events;

pub(in crate::runtime) struct EffectsFixture {
    pub(in crate::runtime) effects: Effects,
    pub(in crate::runtime) inbox: events::Inbox,
    pub(in crate::runtime) background: EventSender<EventEnvelope>,
    pub(in crate::runtime) interactive: EventSender<EventEnvelope>,
    pub(in crate::runtime) repository: Repository,
    pub(in crate::runtime) store: ReviewStore,
    pub(in crate::runtime) files: Box<dyn ReviewRepositoryFixture>,
    pub(in crate::runtime) state: tempfile::TempDir,
}

impl EffectsFixture {
    pub(in crate::runtime) fn new(kind: RepoType) -> Self {
        Self::start(repository_fixture(kind), |_| {})
    }

    pub(in crate::runtime) fn start(
        files: Box<dyn ReviewRepositoryFixture>,
        configure: impl FnOnce(&mut Setup),
    ) -> Self {
        let state = tempfile::tempdir().unwrap();
        let repository = Repository::discover(files.root())
            .unwrap()
            .with_state_root(state.path());
        let store = ReviewStore::open(state.path(), repository.root()).unwrap();
        let mut setup = Setup {
            repository: repository.clone(),
            store: store.clone(),
            target: AgentTarget::new(TabId("test".into()), None),
            agents: std::sync::Arc::new(HerdrClient::new(
                "/nonexistent/reviewer-test.sock".into(),
                "reviewer-test".into(),
                "/nonexistent".into(),
            )),
            endpoint: Err("No MCP listener in this unit test".into()),
            theme: Theme::default(),
            jev: JevClassifier::disabled(),
            linear: None,
            turns: None,
            bus: None,
            source_watches: None,
            page: review_explore_page::RoundPublisher::default(),
            page_threads: std::sync::Arc::default(),
            hook_directory: None,
            run_ahead: RunAheadSetup {
                tools: test_fork_tools(),
                log: Some(state.path().join("run-ahead.log")),
                waits: review_run_ahead::ForkWaits::default(),
                talk_quiet: Duration::ZERO,
            },
            fresh_agent: FreshAgentSetup {
                herdr_bowtie: fresh_agent::HerdrBowtie::absent(),
                waits: fresh_agent::Waits {
                    settle: Duration::ZERO,
                    poll: Duration::from_millis(1),
                    ..fresh_agent::Waits::default()
                },
            },
        };
        configure(&mut setup);
        let offline = setup.endpoint.is_err();
        let (background, background_events) = unbounded();
        let (interactive, interactive_events) = unbounded();
        let effects = Effects::start(
            setup,
            &Outputs {
                background: background.clone(),
                interactive: interactive.clone(),
            },
        );
        let mut fixture = Self {
            effects,
            inbox: events::Inbox::new(background_events, interactive_events),
            background,
            interactive,
            repository,
            store,
            files,
            state,
        };
        if offline {
            fixture.wait_for::<ui_events::ToastRequested>();
        }
        fixture
    }

    pub(in crate::runtime) fn perform(&self, actions: impl IntoIterator<Item = Action>) {
        let flow = self
            .effects
            .perform_all(actions.into_iter().collect(), &mut |action| {
                panic!("unexpected terminal action {action:?}")
            })
            .unwrap();
        assert!(flow.is_continue());
    }

    pub(in crate::runtime) fn refresh(&mut self) -> Vec<EventEnvelope> {
        self.effects.refresh().unwrap();
        self.events_until::<RepositoryRefreshFinished>()
    }

    pub(in crate::runtime) fn refreshed_checkpoint(&mut self) -> ReviewCheckpoint {
        self.refresh()
            .iter()
            .find_map(|event| event.downcast_ref::<RepositoryMetadataChanged>())
            .expect("the refresh publishes the checkpoint")
            .review_checkpoint
            .clone()
    }

    pub(in crate::runtime) fn recv_timeout(&mut self, timeout: Duration) -> Option<EventEnvelope> {
        self.inbox.recv_within(timeout)
    }

    pub(in crate::runtime) fn next_event(&mut self) -> EventEnvelope {
        self.recv_timeout(review_test_support::GUARD)
            .expect("no event arrived")
    }

    pub(in crate::runtime) fn events_until<E: ApplicationEvent>(&mut self) -> Vec<EventEnvelope> {
        let mut events = Vec::new();
        loop {
            let event = self.next_event();
            let found = event.downcast_ref::<E>().is_some();
            events.push(event);
            if found {
                return events;
            }
        }
    }

    pub(in crate::runtime) fn wait_for<E: ApplicationEvent + Clone>(&mut self) -> E {
        let event = self.events_until::<E>().pop().unwrap();
        event.downcast_ref::<E>().unwrap().clone()
    }
}

pub(in crate::runtime) fn test_fork_tools() -> claude_fork::ForkTools {
    let test = std::env::current_exe().unwrap();
    // Cargo puts a test binary in `target/<profile>/deps`, and the programs in `target/<profile>`.
    let profile = test.parent().and_then(std::path::Path::parent).unwrap();
    claude_fork::ForkTools {
        control: profile.join("reviewer-control"),
    }
}
