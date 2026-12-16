use std::sync::{Arc, Mutex};

use herdr_client::memory::{InMemoryAgents, SentPrompt};
use herdr_client::protocol::{AgentSession, AgentStatus, PromptWait, TabId, WorkspaceId};
use review_api::{Operation, Response};
use review_source::{AnchorKind, DiffRangeAnchor};
use review_threads::{
    AskedUnder, MessageId, ReviewThread, ThreadId, WakeupFailure, WakeupNotice, WakeupWait,
};
use tempfile::TempDir;
use test_case::test_case;

use super::*;

const UNIT: &str = "review";

struct Service {
    state: State,
    inputs: std::sync::mpsc::Receiver<Input>,
    agents: InMemoryAgents,
    target: AgentTarget,
    errors: Arc<Mutex<Vec<String>>>,
    wakeups: Arc<Mutex<Vec<Option<WakeupNotice>>>>,
    round_messages: Arc<Mutex<Vec<crate::RoundMessage>>>,
    seen_prompts: usize,
    gate: Arc<crate::delivery::PromptGate>,
    _store: TempDir,
}

impl Service {
    fn start() -> Self {
        Self::start_with(None, |agents| Arc::new(agents))
    }

    fn start_on_bus(bus: &std::path::Path) -> Self {
        Self::start_on(Some(bus), None, |agents| Arc::new(agents))
    }

    fn start_with(
        hooks: Option<Arc<agent_hooks::AgentHooks>>,
        port: impl FnOnce(InMemoryAgents) -> Arc<dyn AgentPort>,
    ) -> Self {
        Self::start_on(None, hooks, port)
    }

    fn start_on(
        bus: Option<&std::path::Path>,
        hooks: Option<Arc<agent_hooks::AgentHooks>>,
        port: impl FnOnce(InMemoryAgents) -> Arc<dyn AgentPort>,
    ) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = ReviewStore::open(directory.path().join("state"), directory.path()).unwrap();
        let agents = InMemoryAgents::default();
        agents.upsert_agent(agent("first", "session-1"));
        let target = AgentTarget::new(tab(), Some(pane("first")));
        let errors = Arc::new(Mutex::new(Vec::new()));
        let wakeups = Arc::new(Mutex::new(Vec::new()));
        let round_messages = Arc::new(Mutex::new(Vec::new()));
        let published = errors.clone();
        let outcomes = wakeups.clone();
        let heard = round_messages.clone();
        let publish = move |event| match event {
            Event::RoundMessage(message) => heard.lock().unwrap().push(message),
            Event::Error(error) => published.lock().unwrap().push(error),
            Event::Wakeup { notice, .. } => {
                if let Some(WakeupNotice::Failed(failure)) = &notice {
                    published.lock().unwrap().push(failure.error.clone());
                }
                outcomes.lock().unwrap().push(notice);
            }
            _ => {}
        };
        let (sender, inputs) = std::sync::mpsc::channel();
        let port = port(agents.clone());
        let gate = Arc::<crate::delivery::PromptGate>::default();
        let mut state = State::new(
            store,
            port.clone(),
            target.clone(),
            true,
            Box::new(publish),
            sender,
            crate::delivery::Courier::start(port, gate.clone(), hooks),
        );
        if let Some(bus) = bus {
            let _ = state.input(Input::Bus(BusInput::Open(Ok(bus.to_owned()))));
        }
        state.command(Command::Thread(ThreadCommand::Load(UNIT.into())));
        Self {
            state,
            inputs,
            agents,
            target,
            errors,
            wakeups,
            round_messages,
            seen_prompts: 0,
            gate,
            _store: directory,
        }
    }

    fn thread(&mut self, command: ThreadCommand) {
        self.state.command(Command::Thread(command));
    }

    fn start_thread(&mut self, text: &str) -> ThreadId {
        let post = Post::start(anchor(), "+original".into(), text.into());
        let thread = post.thread_id().clone();
        self.thread(ThreadCommand::Post {
            review_unit: UNIT.into(),
            post,
        });
        thread
    }

    fn grant_sessionless(&mut self, process_group: Option<u32>) -> (ThreadId, String) {
        self.agents.upsert_agent(sessionless_agent());
        if let Some(group) = process_group {
            self.agents.set_process_group(&pane("first"), group);
        }
        let thread = self.start_thread("Rename this");
        let (_, access) = only_wakeup(&self.poll());
        (thread, access)
    }

    fn comment(&mut self, thread: &ThreadId, text: &str) {
        self.thread(ThreadCommand::Post {
            review_unit: UNIT.into(),
            post: Post::reply(thread.clone(), text.into()),
        });
    }

    fn resolve(&mut self, thread: &ThreadId, resolution: Resolution) {
        self.thread(ThreadCommand::SetResolution {
            review_unit: UNIT.into(),
            thread_id: thread.clone(),
            resolution,
        });
    }

    fn retry(&mut self, thread: &ThreadId) {
        self.thread(ThreadCommand::Retry {
            review_unit: UNIT.into(),
            thread_id: thread.clone(),
        });
    }

    fn poll(&mut self) -> Vec<SentPrompt> {
        self.state.poll();
        self.state.courier.flush();
        while let Ok(input) = self.inputs.try_recv() {
            let _ = self.state.input(input);
        }
        let prompts = self.agents.prompts();
        let sent = prompts[self.seen_prompts..].to_vec();
        self.seen_prompts = prompts.len();
        sent
    }

    fn fetch(&mut self, access: &str) -> Result<Vec<ReviewThread>, String> {
        self.fetch_on(access, None)
    }

    fn fetch_on(
        &mut self,
        access: &str,
        session: Option<&str>,
    ) -> Result<Vec<ReviewThread>, String> {
        match self
            .state
            .request(access, &Operation::GetNewMessages, session)?
        {
            Response::NewMessages(threads) => Ok(threads),
            _ => unreachable!("fetching returns the new messages"),
        }
    }

    fn answer(&mut self, access: &str, thread: &ReviewThread) -> Result<(), String> {
        let in_reply_to = thread.last_comment().unwrap().id.clone();
        let post = Post::answer(
            thread.id.clone(),
            MessageId::parse(&uuid::Uuid::new_v4().to_string()).unwrap(),
            "Done".into(),
            in_reply_to,
        );
        self.state
            .request(access, &Operation::Reply(Box::new(post)), None)
            .map(|_| ())
    }

    fn observe_agent(&mut self, pane_id: &str, released: bool) {
        self.state
            .command(Command::Observe(HerdrEvent::AgentDetected {
                pane_id: pane(pane_id),
                workspace_id: workspace(),
                agent: Some("codex".into()),
                released,
                final_status: None,
            }));
    }

    fn stop(mut self) -> Vec<String> {
        if let Some(bus) = self.state.bus.take() {
            bus.close();
        }
        while let Ok(input) = self.inputs.try_recv() {
            let _ = self.state.input(input);
        }
        self.errors()
    }

    fn has_armed_wakeups(&self) -> bool {
        !self.state.notifications.is_empty() || !self.state.wakeups.is_empty()
    }

    fn errors(&self) -> Vec<String> {
        self.errors.lock().unwrap().clone()
    }

    fn wakeup_outcomes(&self) -> Vec<Option<WakeupNotice>> {
        self.wakeups.lock().unwrap().clone()
    }

    fn talk(&mut self, round: &str, text: &str, asked_under: Option<AskedUnder>) -> MessageId {
        let post = Post::to_round(round, text.into(), asked_under, Some("a passage".into()));
        let id = post.message().id.clone();
        self.thread(ThreadCommand::Post {
            review_unit: UNIT.into(),
            post,
        });
        id
    }
}

fn round_messages(service: &Service, round: &str) -> Vec<MessageId> {
    service
        .round_messages
        .lock()
        .unwrap()
        .iter()
        .filter(|heard| heard.review_unit == ReviewUnit::from(UNIT) && heard.round == round)
        .map(|heard| heard.message.clone())
        .collect()
}

fn only_wakeup(prompts: &[SentPrompt]) -> (String, String) {
    let [prompt] = prompts else {
        panic!("expected exactly one wakeup, got {prompts:?}");
    };
    let access = prompt
        .text
        .split_once("--review ")
        .and_then(|(_, rest)| rest.split('`').next())
        .expect("the wakeup carries a review access value");
    (prompt.pane_id.0.clone(), access.to_owned())
}

#[test]
fn each_post_notifies_the_agent_once() {
    let mut service = Service::start();
    let thread = service.start_thread("Rename this");

    let (pane, _) = only_wakeup(&service.poll());
    assert_eq!(pane, "first");
    assert!(service.poll().is_empty());
    assert!(service.poll().is_empty());

    service.comment(&thread, "And document it");
    only_wakeup(&service.poll());
    assert!(service.poll().is_empty());
    assert!(service.errors().is_empty());
}

#[test]
fn retry_rearms_an_attempted_notification() {
    let mut service = Service::start();
    let thread = service.start_thread("Rename this");
    let (_, first) = only_wakeup(&service.poll());
    assert!(service.poll().is_empty());

    service.retry(&thread);
    let (pane, retried) = only_wakeup(&service.poll());
    assert_eq!((pane.as_str(), retried), ("first", first));
    assert!(service.poll().is_empty());
}

#[test]
fn reading_never_acknowledges_but_a_reply_does() {
    let mut service = Service::start();
    let thread = service.start_thread("Rename this");
    let (_, access) = only_wakeup(&service.poll());

    let fetched = service.fetch(&access).unwrap();
    assert_eq!(service.fetch(&access).unwrap(), fetched);
    service.retry(&thread);
    only_wakeup(&service.poll());

    service.answer(&access, &fetched[0]).unwrap();
    assert!(service.fetch(&access).unwrap().is_empty());
    service.retry(&thread);
    assert!(service.poll().is_empty());
    assert_eq!(
        service.errors(),
        ["This thread has no unanswered, unresolved comments"]
    );
}

#[test]
fn the_same_agent_session_reuses_its_access_grant() {
    let mut service = Service::start();
    let thread = service.start_thread("Rename this");
    let (_, first) = only_wakeup(&service.poll());

    let mut working = agent("first", "session-1");
    working.agent_status = AgentStatus::Working;
    service.agents.upsert_agent(working);
    service.comment(&thread, "And document it");
    let (_, second) = only_wakeup(&service.poll());

    assert_eq!(second, first);
    assert_eq!(service.fetch(&first).unwrap().len(), 1);
}

#[test]
fn process_identity_grants_access_to_an_agent_without_a_native_session() {
    let mut service = Service::start();
    let (_, access) = service.grant_sessionless(Some(42));
    assert_eq!(service.fetch(&access).unwrap().len(), 1);

    service.agents.set_process_group(&pane("first"), 43);
    assert!(service.fetch(&access).is_err());
}

#[test]
fn pane_identity_grants_access_to_an_agent_herdr_names_no_process_for() {
    let mut service = Service::start();
    let (_, access) = service.grant_sessionless(None);
    assert_eq!(service.fetch(&access).unwrap().len(), 1);

    let mut other = sessionless_agent();
    other.agent = Some("claude".into());
    service.agents.upsert_agent(other);
    assert!(service.fetch(&access).is_err());
}

#[test]
fn a_process_herdr_stops_naming_gets_a_fresh_pane_identity_grant() {
    let mut service = Service::start();
    let (thread, access) = service.grant_sessionless(Some(42));

    service.agents.set_process_group(&pane("first"), 0);
    service.comment(&thread, "And document it");
    let (_, fresh) = only_wakeup(&service.poll());
    assert_ne!(fresh, access);
    assert!(service.fetch(&access).is_err());
    assert_eq!(service.fetch(&fresh).unwrap().len(), 1);
}

#[test]
fn focusing_another_agent_hands_the_review_over() {
    let mut service = Service::start();
    let thread = service.start_thread("Rename this");
    let (_, previous) = only_wakeup(&service.poll());

    service.agents.upsert_agent(agent("second", "session-2"));
    service.target.observe_focus(&pane("second"));
    service.comment(&thread, "And document it");
    let (pane, next) = only_wakeup(&service.poll());

    assert_eq!(pane, "second");
    assert_ne!(next, previous);
    assert_eq!(service.fetch(&next).unwrap().len(), 1);
    assert_eq!(
        service.fetch(&previous),
        Err("Unknown review access value; use the value in the latest reviewer wakeup".into())
    );
}

#[test]
fn a_replaced_session_in_the_same_pane_needs_fresh_access() {
    let mut service = Service::start();
    let thread = service.start_thread("Rename this");
    let (_, previous) = only_wakeup(&service.poll());

    service.agents.upsert_agent(agent("first", "session-2"));
    assert!(service.fetch(&previous).is_err());
    service.retry(&thread);
    let (pane, next) = only_wakeup(&service.poll());

    assert_eq!(pane, "first");
    assert_ne!(next, previous);
    assert_eq!(service.fetch(&next).unwrap().len(), 1);
}

#[test]
fn resolving_the_thread_cancels_its_pending_wakeup() {
    let mut service = Service::start();
    let thread = service.start_thread("Rename this");
    service.resolve(&thread, Resolution::Resolved);
    assert!(!service.has_armed_wakeups());
    assert!(service.poll().is_empty());

    service.resolve(&thread, Resolution::Open);
    let (_, access) = only_wakeup(&service.poll());

    service.observe_agent("first", true);
    assert!(service.has_armed_wakeups());
    service.resolve(&thread, Resolution::Resolved);
    assert!(!service.has_armed_wakeups());
    assert!(service.poll().is_empty());
    assert!(service.fetch(&access).unwrap().is_empty());
    assert!(service.errors().is_empty());
}

fn tab() -> TabId {
    TabId("tab".into())
}

fn workspace() -> WorkspaceId {
    WorkspaceId("workspace".into())
}

fn pane(id: &str) -> PaneId {
    PaneId(id.into())
}

fn agent(pane_id: &str, session: &str) -> Agent {
    Agent {
        pane_id: pane(pane_id),
        tab_id: tab(),
        workspace_id: workspace(),
        name: None,
        display_agent: None,
        agent: Some("codex".into()),
        agent_status: AgentStatus::Idle,
        agent_session: Some(AgentSession {
            source: "herdr:codex".into(),
            agent: "codex".into(),
            kind: "id".into(),
            value: session.into(),
        }),
        cwd: None,
    }
}

fn sessionless_agent() -> Agent {
    let mut sessionless = agent("first", "unused");
    sessionless.agent_session = None;
    sessionless
}

fn anchor() -> DiffRangeAnchor {
    DiffRangeAnchor {
        source_checkpoint: "initial".into(),
        old_path: None,
        new_path: Some("lib.rs".into()),
        old_lines: None,
        new_lines: Some(0..1),
        target_kind: AnchorKind::Lines,
        source_hunk_count: 1,
        old_content: None,
        new_content: Some(b"original\n".to_vec()),
        diff_hash: "hash".into(),
    }
}

#[test]
fn a_notification_the_agent_does_not_start_on_is_reported_and_sent_again_on_retry() {
    let mut service = Service::start();
    service.agents.swallow_prompts(&pane("first"), true);
    let thread = service.start_thread("Rename this");

    let (_, first) = only_wakeup(&service.poll());

    assert_eq!(service.errors(), [PromptError::NotStarted.to_string()]);
    assert!(service.poll().is_empty());
    service.agents.swallow_prompts(&pane("first"), false);
    service.retry(&thread);
    let (pane, retried) = only_wakeup(&service.poll());
    assert_eq!((pane.as_str(), retried), ("first", first));
    assert_eq!(service.errors().len(), 1);
}

struct SlowAgents {
    agents: InMemoryAgents,
    prompting: std::sync::mpsc::Sender<()>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
}

impl AgentPort for SlowAgents {
    fn session_snapshot(&self) -> herdr_client::Result<herdr_client::protocol::SessionSnapshot> {
        self.agents.session_snapshot()
    }

    fn list_agents(&self) -> herdr_client::Result<Vec<Agent>> {
        self.agents.list_agents()
    }

    fn get_agent(&self, pane_id: &PaneId) -> herdr_client::Result<Option<Agent>> {
        self.agents.get_agent(pane_id)
    }

    fn pane_process_info(
        &self,
        pane_id: &PaneId,
    ) -> herdr_client::Result<herdr_client::protocol::PaneProcessInfo> {
        self.agents.pane_process_info(pane_id)
    }

    fn submit_prompt(&self, pane_id: &PaneId, text: &str) -> herdr_client::Result<()> {
        self.agents.submit_prompt(pane_id, text)
    }

    fn prompt_agent(&self, pane_id: &PaneId, text: &str) -> herdr_client::Result<()> {
        let _ = self.prompting.send(());
        let _ = self.release.lock().unwrap().recv();
        self.agents.prompt_agent(pane_id, text)
    }
}

struct SlowWorker {
    worker: crate::Worker,
    agents: InMemoryAgents,
    prompted: std::sync::mpsc::Receiver<()>,
    release: std::sync::mpsc::Sender<()>,
    events: std::sync::mpsc::Receiver<Event>,
    _store: TempDir,
}

impl SlowWorker {
    fn start() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = ReviewStore::open(directory.path().join("state"), directory.path()).unwrap();
        let agents = InMemoryAgents::default();
        agents.upsert_agent(agent("first", "session-1"));
        let (prompting, prompted) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (published, events) = std::sync::mpsc::channel();
        let worker = crate::Worker::start(
            store,
            SlowAgents {
                agents: agents.clone(),
                prompting,
                release: Mutex::new(released),
            },
            None,
            AgentTarget::new(tab(), Some(pane("first"))),
            Err("No MCP listener in this test".into()),
            |_| Err("No MCP listener in this test".into()),
            move |event| {
                let _ = published.send(event);
            },
        );
        Self {
            worker,
            agents,
            prompted,
            release,
            events,
            _store: directory,
        }
    }
}

fn loaded(events: &std::sync::mpsc::Receiver<Event>) -> ui_events::ReviewThreadsLoaded {
    loop {
        match events.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(Event::Loaded(loaded)) => return loaded,
            Ok(_) => {}
            Err(error) => panic!("the worker did not load the threads: {error}"),
        }
    }
}

#[test]
fn a_prompt_withdrawn_while_it_waits_behind_another_is_not_sent() {
    let SlowWorker {
        worker,
        agents,
        prompted,
        release,
        events,
        ..
    } = SlowWorker::start();
    let pinned = crate::PinnedAgent::new(agent("first", "session-1"));
    let (first, _first_cancellation) = worker
        .prompt_sender()
        .send(pinned.clone(), "First turn".into());
    prompted
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the first prompt is on its way");
    let (second, second_cancellation) = worker.prompt_sender().send(pinned, "Second turn".into());
    worker.send(Command::Thread(ThreadCommand::Load(UNIT.into())));
    loaded(&events);

    drop(second_cancellation);
    release.send(()).unwrap();
    release.send(()).unwrap();

    first.wait().unwrap();
    assert!(matches!(second.wait(), Err(crate::PromptError::Cancelled)));
    let texts: Vec<_> = agents
        .prompts()
        .into_iter()
        .map(|prompt| prompt.text)
        .collect();
    assert_eq!(texts, ["First turn"]);
}

#[test]
fn the_worker_keeps_serving_while_an_agent_takes_its_time_to_start_on_a_prompt() {
    let SlowWorker {
        worker,
        prompted,
        release,
        events,
        ..
    } = SlowWorker::start();
    let (receipt, _cancellation) = worker.prompt_sender().send(
        crate::PinnedAgent::new(agent("first", "session-1")),
        "Reviewer turn".into(),
    );
    prompted
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the prompt is on its way");

    worker.send(Command::Thread(ThreadCommand::Load(UNIT.into())));

    assert!(loaded(&events).result.is_ok());
    release.send(()).unwrap();
    receipt.wait().unwrap();
}

#[test]
fn a_round_message_wakes_the_agent_and_is_fetched_with_the_question_it_was_asked_under() {
    let mut service = Service::start();
    let asked_under = AskedUnder::Question {
        question: "q-lock".into(),
        version: 3,
        number: Some(2.into()),
    };
    service.talk("round-7", "Why a lock here?", Some(asked_under.clone()));

    let (_, access) = only_wakeup(&service.poll());
    let thread = service.fetch(&access).unwrap().remove(0);
    assert_eq!(thread.round(), Some("round-7"));
    assert_eq!(thread.messages[0].asked_under, Some(asked_under));

    service.answer(&access, &thread).unwrap();
    assert!(service.fetch(&access).unwrap().is_empty());
    service.talk("round-7", "One more", None);
    only_wakeup(&service.poll());
}

#[test]
fn a_wakeup_names_the_review_and_its_access_and_leaves_the_comments_to_get_new_messages() {
    let mut service = Service::start();
    service.start_thread("Rename this");
    let prompts = service.poll();
    let (_, access) = only_wakeup(&prompts);
    let prompt = &prompts[0].text;
    assert!(
        prompt.contains("reviewer-control get-new-messages"),
        "{prompt}"
    );
    assert!(
        !prompt.contains("Rename this"),
        "the comment comes from get-new-messages: {prompt}"
    );
    assert_eq!(
        service.fetch(&access).unwrap()[0].messages[0].text,
        "Rename this"
    );
}

#[test]
fn a_wakeup_that_does_not_reach_the_agent_names_the_comments_it_left_waiting() {
    let mut service = Service::start();
    service.agents.swallow_prompts(&pane("first"), true);
    service.talk("round-7", "Why a lock here?", None);
    only_wakeup(&service.poll());
    let book = service.state.books[&UNIT.into()].clone();
    let through = book.round_conversation("round-7").unwrap().messages[0].sequence();
    assert_eq!(
        service.wakeup_outcomes(),
        [
            None,
            Some(WakeupNotice::Failed(WakeupFailure {
                through,
                error: PromptError::NotStarted.to_string(),
            }))
        ],
        "a wakeup on its way clears the failure, then its outcome reports it"
    );

    service.agents.swallow_prompts(&pane("first"), false);
    let thread = book.round_conversation("round-7").unwrap().id.clone();
    service.retry(&thread);
    only_wakeup(&service.poll());
    assert_eq!(service.wakeup_outcomes().last(), Some(&None));
}

#[test]
fn a_wakeup_the_host_holds_names_why_until_it_goes() {
    let mut service = Service::start();
    service
        .agents
        .hold_prompts(&pane("first"), PromptWait::TypedText);
    service.talk("round-7", "Why a lock here?", None);

    only_wakeup(&service.poll());

    let book = &service.state.books[&UNIT.into()];
    let through = book.round_conversation("round-7").unwrap().messages[0].sequence();
    assert_eq!(
        service.wakeup_outcomes(),
        [
            None,
            Some(WakeupNotice::Waiting(WakeupWait {
                through,
                reason: PromptWait::TypedText.to_string(),
            })),
            None,
        ],
        "a wakeup on its way, held for its reason, then on its way again"
    );
}

#[test]
fn a_wakeup_queued_behind_one_that_waits_keeps_saying_why() {
    let mut service = Service::start();
    service.talk("round-7", "Why a lock here?", None);
    let (_, access) = only_wakeup(&service.poll());
    let book = &service.state.books[&UNIT.into()];
    let first = book.round_conversation("round-7").unwrap().messages[0].sequence();
    let _ = service.state.input(Input::Notification {
        token: access,
        through: first,
        news: NotificationNews::Waits(Some(PromptWait::TypedText)),
    });

    service.talk("round-7", "And this one?", None);
    service.poll();

    let book = &service.state.books[&UNIT.into()];
    let second = book.round_conversation("round-7").unwrap().messages[1].sequence();
    let waits = |through| {
        Some(WakeupNotice::Waiting(WakeupWait {
            through,
            reason: PromptWait::TypedText.to_string(),
        }))
    };
    let outcomes = service.wakeup_outcomes();
    assert_eq!(
        outcomes[outcomes.len() - 2..],
        [waits(first), waits(second)],
        "the second wakeup waits behind the first, for the same reason: {outcomes:?}"
    );
}

#[test]
fn a_wakeup_without_an_agent_to_receive_it_names_the_comments_it_left_waiting() {
    let mut service = Service::start();
    service.agents.remove_agent(&pane("first"));
    service.talk("round-7", "Anyone there?", None);
    assert!(service.poll().is_empty());
    let outcomes = service.wakeup_outcomes();
    let [Some(WakeupNotice::Failed(failure))] = outcomes.as_slice() else {
        panic!("one failed wakeup, got {outcomes:?}");
    };
    let book = &service.state.books[&UNIT.into()];
    assert_eq!(
        failure.through,
        book.round_conversation("round-7").unwrap().messages[0].sequence()
    );
}

#[test]
fn each_new_message_in_a_round_s_conversation_is_published_once_with_its_round() {
    let mut service = Service::start();
    let first = service.talk("round-7", "Why a lock here?", None);
    let conversation = service.state.books[&ReviewUnit::from(UNIT)]
        .round_conversation("round-7")
        .unwrap()
        .id
        .clone();
    let reply = Post::reply(conversation, "And the timeout?".into());
    let second = reply.message().id.clone();
    service.thread(ThreadCommand::Post {
        review_unit: UNIT.into(),
        post: reply.clone(),
    });
    service.thread(ThreadCommand::Post {
        review_unit: UNIT.into(),
        post: reply,
    });
    service.start_thread("Rename this");

    assert_eq!(round_messages(&service, "round-7"), [first, second]);
    assert_eq!(service.round_messages.lock().unwrap().len(), 2);
}

#[test]
fn a_vision_turn_log_records_each_comments_wakeup_with_its_access_value() {
    let mut service = Service::start();
    let turns = tempfile::tempdir().unwrap();
    let _ = service.state.input(Input::LogTurns(
        vision_turns::TurnLog::open(turns.path().to_owned()).unwrap(),
    ));
    service.start_thread("Rename this");

    let (_, access) = only_wakeup(&service.poll());

    let turn: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(turns.path().join("turn-000001.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(turn["kind"], "comments");
    assert_eq!(turn["access"], access.as_str());
    assert_eq!(turn["delivered"], true);
    assert!(
        turn["text"]
            .as_str()
            .unwrap()
            .contains(&format!("--review {access}")),
        "{turn}"
    );
}

#[test]
fn a_wakeup_to_a_codex_agent_is_confirmed_on_the_session_its_calls_named() {
    let runtime = tempfile::tempdir().unwrap();
    let directory = agent_hooks::HookDirectory::for_server(
        runtime.path(),
        std::path::Path::new("/run/herdr.sock"),
    );
    let hooks = Arc::new(agent_hooks::AgentHooks::listen(&directory).unwrap());
    let root = directory.root();
    root.record_codex_session("thread-1").unwrap();
    let (typing, typed) = std::sync::mpsc::channel();
    let mut service = Service::start_with(Some(hooks), |agents| {
        Arc::new(TypedAgents {
            agents,
            typed: Mutex::new(typing),
        })
    });
    let thread = service.start_thread("Rename this");
    let (_, access) = only_wakeup(&service.poll());
    // Herdr's session for a Codex pane can be another pane's.
    service.fetch_on(&access, Some("thread-1")).unwrap();
    service.comment(&thread, "And document it");
    let hook = std::thread::spawn(move || {
        let typed: String = typed
            .recv_timeout(Duration::from_secs(30))
            .expect("no wakeup was typed for the hook to confirm");
        root.ask(
            &agent_hooks::Report {
                pane: None,
                event: agent_hooks::AgentEvent::PromptSubmitted {
                    prompt: format!("my words{}", typed.trim_end()),
                    session: Some("thread-1".into()),
                },
            },
            Duration::from_secs(30),
        )
    });

    service.poll();

    assert!(
        hook.join().unwrap().is_some(),
        "the hook blocked the prompt"
    );
    let outcomes = service.wakeup_outcomes();
    let Some(Some(WakeupNotice::Failed(failure))) = outcomes.last() else {
        panic!("the wakeup failed: {outcomes:?}");
    };
    assert!(
        failure.error.ends_with("The text left there: my words"),
        "{failure:?}"
    );
}

#[test]
fn the_user_s_own_prompt_goes_on_while_a_host_that_types_whole_waits_to_type_a_wakeup() {
    let runtime = tempfile::tempdir().unwrap();
    let directory = agent_hooks::HookDirectory::for_server(
        runtime.path(),
        std::path::Path::new("/run/hc.sock"),
    );
    let hooks = Arc::new(agent_hooks::AgentHooks::listen(&directory).unwrap());
    let root = directory.root();
    root.record_codex_session("thread-1").unwrap();
    let (answering, answers) = std::sync::mpsc::channel();
    let mut service = Service::start_with(Some(hooks), |agents| {
        agents.type_prompts_whole();
        Arc::new(WaitingAgents {
            agents,
            root,
            answers: Mutex::new(answering),
        })
    });
    let thread = service.start_thread("Rename this");
    let (_, access) = only_wakeup(&service.poll());
    service.fetch_on(&access, Some("thread-1")).unwrap();

    service.comment(&thread, "And document it");
    service.poll();

    let user_s = answers.try_recv().expect("the user submitted no prompt");
    assert_eq!(user_s, None, "the hook blocked the user's own prompt");
    assert_eq!(
        answers.try_recv().unwrap(),
        None,
        "the hook blocked the wakeup"
    );
    assert!(
        service.wakeup_outcomes().last().unwrap().is_none(),
        "{:?}",
        service.wakeup_outcomes()
    );
}

struct WaitingAgents {
    agents: InMemoryAgents,
    root: agent_hooks::HookRoot,
    answers: Mutex<std::sync::mpsc::Sender<Option<String>>>,
}

impl WaitingAgents {
    fn submit(&self, prompt: &str) {
        let report = agent_hooks::Report {
            pane: None,
            event: agent_hooks::AgentEvent::PromptSubmitted {
                prompt: prompt.to_owned(),
                session: Some("thread-1".into()),
            },
        };
        let answer = self.root.ask(&report, Duration::from_secs(30));
        let _ = self.answers.lock().unwrap().send(answer);
    }
}

impl AgentPort for WaitingAgents {
    fn session_snapshot(&self) -> herdr_client::Result<herdr_client::protocol::SessionSnapshot> {
        self.agents.session_snapshot()
    }

    fn list_agents(&self) -> herdr_client::Result<Vec<Agent>> {
        self.agents.list_agents()
    }

    fn get_agent(&self, pane_id: &PaneId) -> herdr_client::Result<Option<Agent>> {
        self.agents.get_agent(pane_id)
    }

    fn pane_process_info(
        &self,
        pane_id: &PaneId,
    ) -> herdr_client::Result<herdr_client::protocol::PaneProcessInfo> {
        self.agents.pane_process_info(pane_id)
    }

    fn submit_prompt(&self, pane_id: &PaneId, text: &str) -> herdr_client::Result<()> {
        self.submit("my own words");
        self.agents.submit_prompt(pane_id, text)?;
        self.submit(text.trim_end());
        Ok(())
    }

    fn prompt_agent(&self, pane_id: &PaneId, text: &str) -> herdr_client::Result<()> {
        self.agents.prompt_agent(pane_id, text)
    }

    fn types_prompts_whole(&self) -> bool {
        self.agents.types_prompts_whole()
    }
}

struct TypedAgents {
    agents: InMemoryAgents,
    typed: Mutex<std::sync::mpsc::Sender<String>>,
}

impl AgentPort for TypedAgents {
    fn session_snapshot(&self) -> herdr_client::Result<herdr_client::protocol::SessionSnapshot> {
        self.agents.session_snapshot()
    }

    fn list_agents(&self) -> herdr_client::Result<Vec<Agent>> {
        self.agents.list_agents()
    }

    fn get_agent(&self, pane_id: &PaneId) -> herdr_client::Result<Option<Agent>> {
        self.agents.get_agent(pane_id)
    }

    fn pane_process_info(
        &self,
        pane_id: &PaneId,
    ) -> herdr_client::Result<herdr_client::protocol::PaneProcessInfo> {
        self.agents.pane_process_info(pane_id)
    }

    fn submit_prompt(&self, pane_id: &PaneId, text: &str) -> herdr_client::Result<()> {
        self.agents.submit_prompt(pane_id, text)?;
        let _ = self.typed.lock().unwrap().send(text.to_owned());
        Ok(())
    }

    fn prompt_agent(&self, pane_id: &PaneId, text: &str) -> herdr_client::Result<()> {
        self.agents.prompt_agent(pane_id, text)
    }
}

fn save_comment_from(service: &Service, tab: &str, text: &str) -> ThreadId {
    let post = Post::start(anchor(), "+original".into(), text.into()).from_tab(tab.into());
    let thread = post.thread_id().clone();
    service
        .state
        .store
        .update_threads(&UNIT.into(), |book| book.post(post))
        .unwrap();
    thread
}

#[test]
fn loading_wakes_the_agent_only_for_the_comments_this_tab_posted() {
    let mut service = Service::start();
    let other = save_comment_from(&service, "another-tab", "Posted in another tab");

    service.thread(ThreadCommand::Load(UNIT.into()));

    assert!(service.poll().is_empty());
    let own = service.start_thread("Posted in this tab");
    let (_, access) = only_wakeup(&service.poll());
    let fetched = service.fetch(&access).unwrap();
    assert_eq!(
        fetched.iter().map(|thread| &thread.id).collect::<Vec<_>>(),
        [&own]
    );
    service.retry(&other);
    only_wakeup(&service.poll());
    let fetched = service.fetch(&access).unwrap();
    assert_eq!(fetched.len(), 2);

    let mut restarted = Service::start();
    save_comment_from(&restarted, &tab().0, "Posted in this tab");
    restarted.thread(ThreadCommand::Load(UNIT.into()));
    only_wakeup(&restarted.poll());
}

#[test]
fn a_comment_posted_while_the_agent_is_replaced_goes_to_the_new_one() {
    let mut service = Service::start();
    let (sender, _) = std::sync::mpsc::channel();
    let prompts = crate::PromptSender {
        sender,
        gate: service.gate.clone(),
    };
    let hold = prompts
        .hold_for_fresh_agent(&pane("first"))
        .expect("nothing is on its way to the agent");

    service.start_thread("Rename this");
    assert_eq!(service.poll(), [], "the comment waits for the new agent");
    service.agents.remove_agent(&pane("first"));
    service.agents.upsert_agent(agent("second", "session-2"));
    service.target.observe_focus(&pane("second"));
    drop(hold);

    let woken = service.poll();
    assert_eq!(woken.len(), 1);
    assert_eq!(woken[0].pane_id, pane("second"));
}

#[test]
fn a_posted_comment_names_the_tab_of_the_review_pane() {
    let mut service = Service::start();
    let thread = service.start_thread("Rename this");

    let book = service.state.store.load_threads(&UNIT.into()).unwrap();

    assert_eq!(
        book.thread(&thread).unwrap().messages[0].posted_from_tab,
        Some(tab().0)
    );
}

fn queue_prompt_for_a_sessionless_agent(
    service: &mut Service,
) -> (crate::PromptReceipt, crate::PromptCancellation) {
    let mut sessionless = agent("first", "unused");
    sessionless.agent_session = None;
    service.agents.upsert_agent(sessionless);
    let (sender, sent) = std::sync::mpsc::channel();
    let prompts = crate::PromptSender {
        sender,
        gate: Arc::default(),
    };
    let queued = prompts.send(
        crate::PinnedAgent::new(agent("first", "session-1")),
        "Reviewer turn".into(),
    );
    let Ok(request @ Input::Prompt(_)) = sent.recv() else {
        panic!("the sender queues the prompt");
    };
    let _ = service.state.input(request);
    queued
}

#[test_case(false, true; "Herdr, which does not tell a reported session")]
#[test_case(true, false; "herdr-core, which tells it")]
fn a_prompt_waiting_for_its_agents_session_asks_again_only_a_host_that_does_not_tell_it(
    announces: bool,
    asks_again: bool,
) {
    let mut service = Service::start();
    if announces {
        service.agents.announce_sessions();
    }
    let (_receipt, _cancellation) = queue_prompt_for_a_sessionless_agent(&mut service);

    assert_eq!(service.poll(), []);
    assert_eq!(service.state.needs_recheck(), asks_again);
}

#[test]
fn a_cancelled_prompt_that_waits_for_its_agents_session_is_withdrawn_under_a_host_that_announces_sessions()
 {
    let directory = tempfile::tempdir().unwrap();
    let store = ReviewStore::open(directory.path().join("state"), directory.path()).unwrap();
    let agents = InMemoryAgents::default();
    agents.announce_sessions();
    let mut sessionless = agent("first", "unused");
    sessionless.agent_session = None;
    agents.upsert_agent(sessionless);
    let worker = crate::Worker::start(
        store,
        agents.clone(),
        None,
        AgentTarget::new(tab(), Some(pane("first"))),
        Err("No MCP listener in this test".into()),
        |_| Err("No MCP listener in this test".into()),
        |_| {},
    );
    let (receipt, cancellation) = worker.prompt_sender().send(
        crate::PinnedAgent::new(agent("first", "session-1")),
        "Reviewer turn".into(),
    );
    worker.prompt_sender().flush();

    drop(cancellation);

    assert!(matches!(receipt.wait(), Err(crate::PromptError::Cancelled)));
    assert_eq!(agents.prompts(), []);
}

fn words_on_bus(path: &std::path::Path) -> Vec<herdr_bus::Message> {
    let mut stored = herdr_bus::Bus::open(path)
        .unwrap()
        .messages(&herdr_bus::MessageQuery {
            output: Some(review_words_bus::OUTPUT.into()),
            ..herdr_bus::MessageQuery::default()
        })
        .unwrap();
    stored.reverse();
    stored.into_iter().map(|stored| stored.message).collect()
}

#[test]
fn each_new_review_comment_goes_on_the_bus_once_to_the_pane_of_the_agent_it_wakes() {
    let directory = tempfile::tempdir().unwrap();
    let bus = directory.path().join("bus.db");
    let mut service = Service::start_on_bus(&bus);
    let thread = service.start_thread("Rename this");
    only_wakeup(&service.poll());
    let id = service.talk("round-7", "Why a lock here?", None);
    let conversation = service.state.books[&ReviewUnit::from(UNIT)]
        .round_conversation("round-7")
        .unwrap()
        .id
        .clone();
    let reply = Post::reply(conversation, "And the timeout?".into());
    for _ in 0..2 {
        service.thread(ThreadCommand::Post {
            review_unit: UNIT.into(),
            post: reply.clone(),
        });
    }
    only_wakeup(&service.poll());

    assert_eq!(service.stop(), Vec::<String>::new());
    let words = words_on_bus(&bus);
    let summary = words
        .iter()
        .map(|message| {
            (
                message.data["text"].as_str().unwrap(),
                message.data["to"].as_str(),
                message.data["thread"].as_str().unwrap() == thread.as_str(),
                message.data["round"].as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        summary,
        [
            ("Rename this", Some("pane:first"), true, None),
            (
                "Why a lock here?",
                Some("pane:first"),
                false,
                Some("round-7")
            ),
            (
                "And the timeout?",
                Some("pane:first"),
                false,
                Some("round-7")
            ),
        ]
    );
    assert_eq!(words[1].id.to_string(), id.as_str());
}

#[test]
fn a_review_comment_that_wakes_no_agent_goes_on_the_bus_to_no_one() {
    let directory = tempfile::tempdir().unwrap();
    let bus = directory.path().join("bus.db");
    let mut service = Service::start_on_bus(&bus);
    service.agents.remove_agent(&pane("first"));
    service.start_thread("Rename this");
    assert!(service.poll().is_empty());

    assert_eq!(
        service.stop(),
        ["Focus an implementation agent to receive the saved comments"]
    );
    let words = words_on_bus(&bus);
    assert_eq!(words.len(), 1);
    assert_eq!(words[0].data["to"], serde_json::Value::Null);
}

#[test]
fn a_bus_that_cannot_be_written_is_reported_and_the_comment_still_wakes_the_agent() {
    let directory = tempfile::tempdir().unwrap();
    let blocker = directory.path().join("not-a-folder");
    std::fs::write(&blocker, "").unwrap();
    let mut service = Service::start_on_bus(&blocker.join("bus.db"));
    service.start_thread("Rename this");

    let (pane, _) = only_wakeup(&service.poll());
    assert_eq!(pane, "first");
    let thread = &service.state.books[&ReviewUnit::from(UNIT)].threads()[0];
    assert_eq!(thread.messages[0].text, "Rename this");
    let errors = service.stop();
    assert!(!errors.is_empty());
    assert!(
        errors.iter().all(|error| error.contains("herdr-bus")),
        "{errors:?}"
    );
}

#[test]
fn a_machine_without_a_bus_file_is_reported_and_the_comment_still_wakes_the_agent() {
    let mut service = Service::start();
    let _ = service.state.input(Input::Bus(BusInput::Open(Err(
        "no bus file: set HERDR_BUS_DB, XDG_DATA_HOME or HOME".into(),
    ))));
    service.start_thread("Rename this");

    only_wakeup(&service.poll());
    let errors = service.stop();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("herdr-bus"), "{errors:?}");
    assert!(errors[0].contains("set HERDR_BUS_DB"), "{errors:?}");
}
