use super::*;
use std::fs;
use std::sync::mpsc::{self, Receiver};

use effects::fixture::EffectsFixture;
use herdr_client::protocol::{AgentPort, HerdrEvent};
use ratatui::backend::TestBackend;
use review_repository::diff::DiffRow;
use review_repository::repository::RepoType;
use review_source::ReviewCheckpoint;
use review_state::ReviewStatus;
use review_test_support::{PrivateHerdrServer, repository_fixture};
use review_types::ReviewUnit;
use review_ui::{DocumentAction, DocumentLoad};
use ui_events::{DiffContentLoaded, FileSummary, RepositoryChanged, RepositoryRefreshFinished};

use review_test_support::GUARD;

#[path = "runtime/mcp.tests.rs"]
mod mcp;

#[path = "runtime/explore.tests.rs"]
mod explore_flow;
#[path = "runtime/run_ahead.tests.rs"]
mod run_ahead;

use fake_agent::{Events, Reported, Role, variables};
use herdr_client::protocol::AgentStatus;

const AGENT_NAME: &str = "agent";
const SECOND_AGENT_NAME: &str = "second";

fn agent_role() -> Role {
    Role::agent(AGENT_NAME)
}

fn second_agent_role() -> Role {
    Role::agent(SECOND_AGENT_NAME)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum AgentLifecycle {
    Reported,
    Native,
}

struct IsolatedHerdrServer {
    server: PrivateHerdrServer,
    workspace_id: WorkspaceId,
    tab_id: TabId,
    pane_id: PaneId,
    agent_binary: PathBuf,
    agent: String,
    environment: Vec<String>,
    title_read: std::sync::atomic::AtomicBool,
    events: Events,
    real_agent: bool,
    agent_arguments: Vec<String>,
}

impl IsolatedHerdrServer {
    fn start(repository_root: &std::path::Path) -> Self {
        Self::start_with_session(repository_root, "codex", Some("session"))
    }

    fn start_native(repository_root: &Path) -> Self {
        Self::start_fake_agent(
            repository_root,
            "codex",
            None,
            AgentLifecycle::Native,
            run_ahead::FakeAgent::Plain,
        )
    }

    fn start_with_session(repository_root: &Path, agent: &str, session: Option<&str>) -> Self {
        Self::start_fake_agent(
            repository_root,
            agent,
            session,
            AgentLifecycle::Reported,
            run_ahead::FakeAgent::Plain,
        )
    }

    fn start_real(
        repository_root: &Path,
        agent: &str,
        run: impl FnOnce(&PrivateHerdrServer, &PaneId),
    ) -> Self {
        let mut server = Self::create(repository_root, agent, |_| Vec::new());
        server.real_agent = true;
        run(&server.server, &server.pane_id);
        server
    }

    fn start_forkable(repository_root: &Path, session: &str, kind: run_ahead::FakeAgent) -> Self {
        let server = Self::start_fake_agent(
            repository_root,
            "claude",
            Some(session),
            AgentLifecycle::Reported,
            kind,
        );
        server.release_agent();
        server
    }

    fn start_fake_agent(
        repository_root: &Path,
        agent: &str,
        session: Option<&str>,
        lifecycle: AgentLifecycle,
        kind: run_ahead::FakeAgent,
    ) -> Self {
        let mut server = Self::create(repository_root, agent, |root| kind.environment(root));
        server.agent_arguments = kind.arguments(server.server.root());
        reviewer_fake_agent::install(&fake_agent_program(), &server.agent_binary).unwrap();
        server.start_agent(session, lifecycle);
        server
    }

    fn create(
        repository_root: &Path,
        agent: &str,
        more: impl FnOnce(&Path) -> Vec<String>,
    ) -> Self {
        let server = PrivateHerdrServer::start(repository_root);
        let events = Events::listen(&server.root().join("fake-agent.sock")).unwrap();
        let mut environment = vec![
            format!("{}={}", variables::DIRECTORY, server.root().display()),
            format!("{}={}", variables::HERDR, server.binary().display()),
            format!("{}={agent}", variables::PLAYS),
            format!("{}={AGENT_NAME}", variables::NAME),
            format!("{}=auto", variables::TURNS),
            events.environment(),
        ];
        environment.extend(more(server.root()));
        let repository = repository_root.to_string_lossy();
        let mut arguments = vec![
            "workspace",
            "create",
            "--cwd",
            &repository,
            "--label",
            "review-source-e2e",
            "--no-focus",
        ];
        for variable in &environment {
            arguments.extend(["--env", variable]);
        }
        let workspace = server.run_cli_json(&arguments);
        let workspace_id = WorkspaceId(
            workspace["result"]["workspace"]["workspace_id"]
                .as_str()
                .expect("workspace create must return a workspace ID")
                .to_owned(),
        );
        let pane_id = PaneId(
            workspace["result"]["root_pane"]["pane_id"]
                .as_str()
                .expect("workspace create must return a root pane ID")
                .to_owned(),
        );
        let tab_id = TabId(
            workspace["result"]["root_pane"]["tab_id"]
                .as_str()
                .expect("workspace create must return the root pane's tab ID")
                .to_owned(),
        );
        Self {
            agent_binary: server.root().join(agent),
            server,
            workspace_id,
            tab_id,
            pane_id,
            agent: agent.into(),
            environment,
            title_read: std::sync::atomic::AtomicBool::new(false),
            events,
            real_agent: false,
            agent_arguments: Vec::new(),
        }
    }

    fn start_agent(&self, session: Option<&str>, lifecycle: AgentLifecycle) {
        let detected = self.server.events();
        let from = self.received().len();
        let agent = self.agent_binary.to_string_lossy();
        let session_variable = format!("{}={}", variables::SESSION, session.unwrap_or_default());
        let lifecycle_variable = format!(
            "{}={}",
            variables::REPORT_STATE,
            match lifecycle {
                AgentLifecycle::Reported => "1",
                AgentLifecycle::Native => "0",
            }
        );
        let mut command = vec![
            "pane",
            "run",
            &self.pane_id.0,
            "env",
            &session_variable,
            &lifecycle_variable,
            &agent,
        ];
        command.extend(self.agent_arguments.iter().map(String::as_str));
        self.run_cli(&command);
        self.title_read.store(
            lifecycle == AgentLifecycle::Native,
            std::sync::atomic::Ordering::Relaxed,
        );
        if lifecycle == AgentLifecycle::Native {
            detected.wait_for("the agent's detection", |event| {
                matches!(event, HerdrEvent::AgentDetected { pane_id, agent: Some(_), released: false, .. }
                    if *pane_id == self.pane_id)
            });
        }
        if lifecycle == AgentLifecycle::Reported {
            self.wait_for_agent_event(
                from,
                "the agent's state",
                &fake_agent::Event::StateReported {
                    state: "idle".into(),
                },
            );
        }
        if let Some(session) = session {
            self.wait_for_agent_event(
                from,
                "the agent's session",
                &fake_agent::Event::SessionReported {
                    session: session.into(),
                    start: "startup".into(),
                },
            );
        }
    }

    fn wait_for_agent_event(&self, from: usize, what: &str, event: &fake_agent::Event) {
        self.events.wait_until(what, |received| {
            received[from..]
                .iter()
                .any(|reported| reported.from == agent_role() && reported.event == *event)
        });
    }

    fn stop_agent(&self) {
        let gone = self.server.events();
        let from = self.received().len();
        // Herdr's release-agent resets native detection and can leave a stale agent record after the
        // process is gone.
        self.run_cli(&["pane", "send-keys", &self.pane_id.0, "ctrl+d"]);
        self.wait_for_agent_event(from, "the agent's exit", &fake_agent::Event::Disconnected);
        gone.wait_for("the agent's end", |event| {
            matches!(event, HerdrEvent::AgentDetected { pane_id, released: true, .. }
                if *pane_id == self.pane_id)
        });
        assert_eq!(self.client().get_agent(&self.pane_id).unwrap(), None);
    }

    fn client(&self) -> herdr_client::client::HerdrClient {
        self.server.client()
    }

    fn hook_directory(&self) -> agent_hooks::HookDirectory {
        let variable =
            |name: &str| PathBuf::from(&self.server.environment()[std::ffi::OsStr::new(name)]);
        agent_hooks::HookDirectory::for_server(
            &variable("XDG_RUNTIME_DIR"),
            &variable("HERDR_SOCKET_PATH"),
        )
    }

    fn directory(&self) -> fake_agent::Directory {
        fake_agent::Directory::new(self.server.root().to_owned())
    }

    fn events(&self) -> &Events {
        &self.events
    }

    fn received(&self) -> Vec<Reported> {
        self.events.try_received().unwrap()
    }

    fn mark(&self) -> Vec<Reported> {
        self.events.mark(|prompt| {
            self.client().submit_prompt(&self.pane_id, prompt).unwrap();
        })
    }

    fn prompts(&self) -> Vec<String> {
        prompts_of(&agent_role(), &self.received())
    }

    fn wait_for_prompts(&self, what: &str, holds: impl Fn(&[String]) -> bool) -> Vec<String> {
        prompts_of(
            &agent_role(),
            &self
                .events
                .wait_until(what, |received| holds(&prompts_of(&agent_role(), received))),
        )
    }

    fn resumed(&self) -> Vec<String> {
        resumed_sessions(&self.received())
    }

    fn run_cli(&self, arguments: &[&str]) -> std::process::Output {
        self.server.run_cli(arguments)
    }

    fn show_title(&self, title: &str, status: AgentStatus) {
        let statuses = self.server.agent_statuses(&self.pane_id);
        self.events.send(
            &agent_role(),
            &fake_agent::Command::ShowTitle {
                title: title.into(),
            },
        );
        statuses.wait_for(status);
    }

    fn show_idle(&self) {
        self.show_title("✳ Ready", AgentStatus::Idle);
    }

    fn show_working(&self) {
        self.show_title("⠋ Working", AgentStatus::Working);
    }

    fn hold_turns(&self, hold: bool) {
        self.events
            .obey(&agent_role(), &fake_agent::Command::HoldTurns { hold });
    }

    fn swallow_prompts(&self, swallow: bool) {
        let switch = self.directory().swallow();
        if swallow {
            fs::write(switch, "").unwrap();
        } else {
            let _ = fs::remove_file(switch);
        }
    }

    fn release_agent(&self) {
        self.run_cli(&[
            "pane",
            "release-agent",
            &self.pane_id.0,
            "--source",
            fake_agent::STATE_SOURCE,
            "--agent",
            &self.agent,
        ]);
        if !self
            .title_read
            .swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            // Herdr says that it released an agent only when it did not detect it by name yet.
            self.events
                .obey(&agent_role(), &fake_agent::Command::Release);
        }
    }

    fn report_session(&self, session: &str) {
        self.run_cli(&[
            "pane",
            "report-agent-session",
            &self.pane_id.0,
            "--source",
            &format!("herdr:{}", self.agent),
            "--agent",
            &self.agent,
            "--agent-session-id",
            session,
        ]);
        let agent = self.client().get_agent(&self.pane_id).unwrap().unwrap();
        assert_eq!(
            agent
                .agent_session
                .map(|reported| reported.value)
                .as_deref(),
            Some(session)
        );
    }
}

fn prompts_of(role: &Role, received: &[Reported]) -> Vec<String> {
    received
        .iter()
        .filter(|reported| reported.from == *role)
        .filter_map(|reported| match &reported.event {
            fake_agent::Event::PromptReceived { text } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn fake_agent_program() -> PathBuf {
    let control = effects::fixture::test_fork_tools().control;
    reviewer_fake_agent::program(control.parent().unwrap())
        .unwrap_or_else(|error| panic!("{error}"))
}

fn prompts_text(prompts: &[String]) -> String {
    prompts.iter().fold(String::new(), |mut text, prompt| {
        text.push_str(prompt);
        text.push('\n');
        text
    })
}

fn resumed_sessions(received: &[Reported]) -> Vec<String> {
    received
        .iter()
        .filter(|reported| reported.from == agent_role())
        .filter_map(|reported| match &reported.event {
            fake_agent::Event::ResumeReceived { session } => Some(session.clone()),
            _ => None,
        })
        .collect()
}

struct SavedState {
    _watcher: notify::RecommendedWatcher,
    changes: Receiver<()>,
}

impl SavedState {
    fn watch(directory: &Path) -> Self {
        let (sender, changes) = mpsc::channel();
        let mut watcher =
            notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                if event.is_ok_and(|event| !event.kind.is_access()) {
                    let _ = sender.send(());
                }
            })
            .unwrap();
        notify::Watcher::watch(&mut watcher, directory, notify::RecursiveMode::Recursive).unwrap();
        Self {
            _watcher: watcher,
            changes,
        }
    }

    fn wait_until<T>(
        &self,
        what: &str,
        check: impl FnMut() -> Option<T>,
        state: impl Fn() -> String,
    ) -> T {
        self.wait_within(GUARD, what, check, state)
    }

    fn wait_within<T>(
        &self,
        guard: Duration,
        what: &str,
        mut check: impl FnMut() -> Option<T>,
        state: impl Fn() -> String,
    ) -> T {
        loop {
            if let Some(found) = check() {
                return found;
            }
            if let Err(error) = self.changes.recv_timeout(guard) {
                panic!("{what} did not happen ({error}): {}", state());
            }
            while self.changes.try_recv().is_ok() {}
        }
    }
}

#[test]
fn simultaneous_herdr_event_subscribers_stay_connected() {
    let repository = tempfile::tempdir().unwrap();
    let herdr = IsolatedHerdrServer::start(repository.path());
    let split = herdr.server.run_cli_json(&[
        "pane",
        "split",
        &herdr.pane_id.0,
        "--direction",
        "right",
        "--no-focus",
    ]);
    let other = PaneId(
        split["result"]["pane"]["pane_id"]
            .as_str()
            .unwrap()
            .to_owned(),
    );
    let first = herdr.server.events();
    let second = herdr.server.events();

    herdr.run_cli(&[
        "pane",
        "focus",
        "--direction",
        "right",
        "--pane",
        &herdr.pane_id.0,
    ]);

    for subscriber in [&first, &second] {
        subscriber.wait_for("the focus of the other pane", |event| {
            *event == HerdrEvent::PaneFocused(other.clone())
        });
    }
}

#[test]
fn herdr_event_subscription_stops_without_a_new_server_event() {
    let repository = tempfile::tempdir().unwrap();
    let herdr = IsolatedHerdrServer::start(repository.path());
    let canceller = herdr_client::client::EventCanceller::default();
    let stream = herdr.client().subscribe_events(&canceller).unwrap();
    let forwarding = thread::spawn(move || stream.forward(|_| true));

    canceller.cancel();

    forwarding.join().unwrap().unwrap();
}

fn native_agent(repository: &Path) -> (IsolatedHerdrServer, review_test_support::AgentStatusWatch) {
    let herdr = IsolatedHerdrServer::start_native(repository);
    let statuses = herdr.server.agent_statuses(&herdr.pane_id);
    herdr.events().send(
        &agent_role(),
        &fake_agent::Command::ShowTitle {
            title: "✳ Ready".into(),
        },
    );
    statuses.wait_for(AgentStatus::Idle);
    (herdr, statuses)
}

fn fake_agent_events(reported: Vec<Reported>) -> Vec<fake_agent::Event> {
    reported
        .into_iter()
        .map(|reported| reported.event)
        .collect()
}

#[test]
fn a_reporting_fake_agent_ends_its_turn_once_herdr_saw_it_start() {
    let repository = tempfile::tempdir().unwrap();
    let (herdr, statuses) = native_agent(repository.path());

    herdr
        .client()
        .prompt_agent(&herdr.pane_id, "first")
        .unwrap();

    let turn = herdr
        .events()
        .events_until("the end of the turn", |reported| {
            reported.event == fake_agent::Event::TurnEnded { blocked: None }
        });
    assert!(fake_agent_events(turn).ends_with(&[
        fake_agent::Event::PromptReceived {
            text: "first".into()
        },
        fake_agent::Event::TurnStarted,
        fake_agent::Event::TurnEnded { blocked: None },
    ]));
    statuses.wait_for(AgentStatus::Idle);
}

#[test]
fn a_held_turn_lasts_until_the_test_ends_it() {
    let repository = tempfile::tempdir().unwrap();
    let (herdr, statuses) = native_agent(repository.path());
    herdr.hold_turns(true);

    herdr
        .client()
        .prompt_agent(&herdr.pane_id, "first")
        .unwrap();
    statuses.wait_for(AgentStatus::Working);

    let before_marker = fake_agent_events(herdr.mark());
    assert!(before_marker.contains(&fake_agent::Event::TurnStarted));
    assert!(
        !before_marker.contains(&fake_agent::Event::TurnEnded { blocked: None }),
        "a held turn lasts: {before_marker:?}"
    );
    herdr
        .events()
        .send(&agent_role(), &fake_agent::Command::EndTurn);
    herdr.events().wait_for("the end of the turn", |reported| {
        reported.event == fake_agent::Event::TurnEnded { blocked: None }
    });
    statuses.wait_for(AgentStatus::Idle);
}

struct ReviewFlowFixture {
    runtime: EffectsFixture,
    herdr: IsolatedHerdrServer,
    review_unit: ReviewUnit,
    endpoint: review_api::Endpoint,
    page: review_explore_page::RoundFeed,
    _port: review_test_support::TestPort,
}

impl ReviewFlowFixture {
    fn start(
        repository_type: RepoType,
        adjust: impl FnOnce(&mut effects::Setup, &IsolatedHerdrServer),
    ) -> Self {
        let repository_files = repository_fixture(repository_type);
        repository_files.write("reviewed.rs", b"pub fn reviewed() {}\n");
        let herdr = IsolatedHerdrServer::start_native(repository_files.root());
        Self::start_on(repository_files, herdr, adjust)
    }

    fn start_on(
        repository_files: Box<dyn review_test_support::ReviewRepositoryFixture>,
        herdr: IsolatedHerdrServer,
        adjust: impl FnOnce(&mut effects::Setup, &IsolatedHerdrServer),
    ) -> Self {
        Self::start_on_port(
            repository_files,
            herdr,
            review_test_support::TestPort::new(),
            adjust,
        )
    }

    fn start_on_port(
        repository_files: Box<dyn review_test_support::ReviewRepositoryFixture>,
        herdr: IsolatedHerdrServer,
        port: review_test_support::TestPort,
        adjust: impl FnOnce(&mut effects::Setup, &IsolatedHerdrServer),
    ) -> Self {
        let endpoint =
            review_api::Endpoint::for_repository(repository_files.root(), Some(port.number()))
                .unwrap();
        if !herdr.real_agent {
            herdr.show_idle();
        }
        herdr.run_cli(&[
            "pane",
            "split",
            &herdr.pane_id.0,
            "--direction",
            "right",
            "--no-focus",
        ]);
        herdr.run_cli(&[
            "pane",
            "focus",
            "--direction",
            "right",
            "--pane",
            &herdr.pane_id.0,
        ]);
        let mut page = None;
        let mut runtime = EffectsFixture::start(repository_files, |setup| {
            setup.agents = Arc::new(herdr.client());
            setup.target = AgentTarget::new(herdr.tab_id.clone(), Some(herdr.pane_id.clone()));
            setup.endpoint = Ok(endpoint);
            setup.hook_directory = Some(herdr.hook_directory());
            adjust(setup, &herdr);
            page = Some(setup.page.subscribe());
        });
        let review_unit = runtime.refreshed_checkpoint().review_unit;
        Self {
            runtime,
            herdr,
            review_unit,
            endpoint,
            page: page.unwrap(),
            _port: port,
        }
    }

    fn settle(&self) -> Vec<Reported> {
        self.runtime.effects.flush();
        self.herdr.mark()
    }
}

#[test_case::test_case(RepoType::Git; "git")]
#[test_case::test_case(RepoType::Jj; "jj")]
fn disk_content_changes_replace_the_visible_diff(repository_type: RepoType) {
    let repository_files = repository_fixture(repository_type);
    repository_files.write("src/lib.rs", b"pub fn before_refresh() {}\n");
    let mut fixture = EffectsFixture::start(repository_files, |_| {});
    let mut application = ReviewApplication::default();

    let initial_actions = publish_refresh(&mut fixture, &mut application);
    load_requested_diffs(&mut fixture, &mut application, initial_actions);
    assert!(rendered_review_application(&application).contains("before_refresh"));

    fixture
        .files
        .write("src/lib.rs", b"pub fn after_refresh() {}\n");
    let refresh_actions = publish_refresh(&mut fixture, &mut application);
    assert!(matches!(
        refresh_actions.as_slice(),
        [Action::Document(DocumentAction::Load(
            DocumentLoad::Diff { .. }
        ))]
    ));
    load_requested_diffs(&mut fixture, &mut application, refresh_actions);

    let rendered = rendered_review_application(&application);
    assert!(rendered.contains("after_refresh"), "{rendered}");
    assert!(!rendered.contains("before_refresh"), "{rendered}");
}

fn publish_refresh(
    fixture: &mut EffectsFixture,
    application: &mut ReviewApplication,
) -> Vec<Action> {
    fixture
        .refresh()
        .iter()
        .flat_map(|event| application.publish_envelope(event))
        .filter(|action| matches!(action, Action::Document(DocumentAction::Load(_))))
        .collect()
}

fn load_requested_diffs(
    fixture: &mut EffectsFixture,
    application: &mut ReviewApplication,
    actions: Vec<Action>,
) {
    let mut pending = actions.len();
    fixture.perform(actions);
    while pending > 0 {
        let event = fixture.next_event();
        if event.downcast_ref::<DiffContentLoaded>().is_some() {
            pending -= 1;
        }
        application.publish_envelope(&event);
    }
}

fn rendered_review_application(application: &ReviewApplication) -> String {
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    terminal
        .draw(|frame| frame.render_widget(application.frame(), frame.area()))
        .unwrap();
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect()
}

#[test]
fn references_are_restricted_to_the_rust_project() {
    let location = |path| review_lsp::SourceLocation {
        path: PathBuf::from(path),
        line: 0,
        byte_column: 0,
        end_line: 0,
        end_byte_column: 1,
    };
    let locations = vec![
        location("/repo/crates/src/lib.rs"),
        location("/repo/src/lib.rs"),
        location("/dependency/src/lib.rs"),
    ];

    assert_eq!(
        review_lsp::Operation::References
            .filter_locations(std::path::Path::new("/repo/crates"), locations)
            .into_iter()
            .map(|location| location.path)
            .collect::<Vec<_>>(),
        vec![PathBuf::from("/repo/crates/src/lib.rs")]
    );
}

#[test]
fn modified_mouse_inputs_reuse_existing_actions() {
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 4,
            row: 5,
            modifiers: KeyModifiers::SHIFT,
        }),
        Some(UserInput::MouseScroll {
            column: 4,
            row: 5,
            delta: 6,
        })
    );
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 4,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }),
        Some(UserInput::MouseScroll {
            column: 4,
            row: 5,
            delta: 3,
        })
    );
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: 5,
            modifiers: KeyModifiers::SHIFT,
        }),
        Some(UserInput::MouseClick { column: 4, row: 5 })
    );
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Middle),
            column: 4,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }),
        None
    );
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: 5,
            modifiers: KeyModifiers::CONTROL,
        }),
        Some(UserInput::MouseControlClick { column: 4, row: 5 })
    );
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: 5,
            modifiers: KeyModifiers::ALT,
        }),
        Some(UserInput::MouseAltClick { column: 4, row: 5 })
    );
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 40,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }),
        Some(UserInput::MouseDrag { column: 40, row: 5 })
    );
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 40,
            row: 5,
            modifiers: KeyModifiers::ALT,
        }),
        Some(UserInput::MouseDrag { column: 40, row: 5 })
    );
    assert_eq!(
        normalize_mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: 40,
            row: 5,
            modifiers: KeyModifiers::NONE,
        }),
        Some(UserInput::MouseRelease)
    );
}

#[test]
fn consecutive_plain_clicks_at_one_position_become_a_double_click() {
    let click = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 4,
        row: 5,
        modifiers: KeyModifiers::NONE,
    };
    let start = Instant::now();
    let mut clicks = MouseClicks::default();

    assert!(matches!(
        clicks.normalize_at(click, start),
        Some(UserInput::MouseClick { .. })
    ));
    let adjacent = MouseEvent { column: 5, ..click };
    assert_eq!(
        clicks.normalize_at(adjacent, start + Duration::from_millis(400)),
        Some(UserInput::MouseDoubleClick { column: 5, row: 5 })
    );
    assert!(matches!(
        clicks.normalize_at(click, start + Duration::from_millis(450)),
        Some(UserInput::MouseClick { .. })
    ));
    let modified = MouseEvent {
        modifiers: KeyModifiers::CONTROL,
        ..click
    };
    clicks.normalize_at(modified, start + Duration::from_millis(460));
    assert!(matches!(
        clicks.normalize_at(click, start + Duration::from_millis(470)),
        Some(UserInput::MouseClick { .. })
    ));
}

#[test]
fn event_loop_routes_external_events_from_the_central_channel() {
    let mut fixture = EffectsFixture::new(RepoType::Git);
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    let mut app = ReviewApplication::default();
    let focused_pane = PaneId("focused-agent".to_owned());
    for event in [
        EventEnvelope::new(HerdrEvent::PaneFocused(focused_pane)),
        EventEnvelope::new(RepositoryRefreshDue),
        EventEnvelope::new(ApplicationTick(Instant::now())),
        EventEnvelope::new(StopRequested),
    ] {
        fixture.background.send(event).unwrap();
    }

    RuntimeEventLoop {
        effects: &mut fixture.effects,
        terminal_events: None,
        terminal: &mut terminal,
        app: &mut app,
        events: &mut fixture.inbox,
        timings: &timing::Recorder::default(),
        last_frame: Instant::now(),
        batch_budget: Duration::MAX,
        repaint: false,
    }
    .run()
    .unwrap();

    let refresh = fixture.events_until::<RepositoryRefreshFinished>();
    assert!(
        refresh
            .iter()
            .any(|event| event.downcast_ref::<RepositoryChanged>().is_some())
    );
}

#[test]
fn a_resize_back_to_the_same_size_repaints_the_rows_the_terminal_dropped() {
    let mut fixture = EffectsFixture::new(RepoType::Git);
    let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
    let mut app = ReviewApplication::default();
    let mut event_loop = RuntimeEventLoop {
        effects: &mut fixture.effects,
        terminal_events: None,
        terminal: &mut terminal,
        app: &mut app,
        events: &mut fixture.inbox,
        timings: &timing::Recorder::default(),
        last_frame: Instant::now(),
        batch_budget: Duration::MAX,
        repaint: false,
    };
    event_loop.redraw().unwrap();
    let painted = event_loop.terminal.backend().buffer().clone();
    event_loop.terminal.backend_mut().resize(80, 10);
    event_loop.terminal.backend_mut().resize(80, 20);
    assert_ne!(event_loop.terminal.backend().buffer(), &painted);

    let resize = UserInput::Resize {
        width: 80,
        height: 20,
    };
    let flow = event_loop
        .handle_event(&EventEnvelope::new(resize))
        .unwrap();
    assert_eq!(flow, ControlFlow::Continue(true));
    event_loop.redraw().unwrap();

    assert_eq!(event_loop.terminal.backend().buffer(), &painted);
}

#[test]
fn runtime_event_producers_join_active_lsp_adapter() {
    let repository = tempfile::tempdir().unwrap();
    let lsp = review_lsp::Worker::start(repository.path().to_owned());
    let (event_sender, events) = unbounded();
    let mut producers = RuntimeEventProducers::new();
    producers.push(Runtime::start_lsp_events(
        lsp.event_receiver(),
        event_sender.clone(),
        producers.stopped(),
    ));
    drop(event_sender);

    producers.stop();

    assert!(matches!(
        events.try_recv(),
        Err(crossbeam_channel::TryRecvError::Disconnected)
    ));
}

#[test]
fn terminal_event_producer_stops_while_waiting_for_input() {
    let (event_sender, events) = unbounded();
    let (reader_started_sender, reader_started_receiver) = mpsc::channel();
    let producer = TerminalEventProducer::start_with_reader(
        event_sender,
        Duration::from_millis(1),
        false,
        move |wait| {
            let _ = reader_started_sender.send(());
            thread::sleep(wait);
            Ok(None)
        },
    );
    reader_started_receiver
        .recv_timeout(GUARD)
        .expect("the terminal reader must start");

    producer.stop();

    assert!(matches!(
        events.try_recv(),
        Err(crossbeam_channel::TryRecvError::Disconnected)
    ));
}

#[test]
fn terminal_hunk_shortcut_moves_application_data_while_files_are_focused() {
    let review_checkpoint = ReviewCheckpoint::new("change", "checkpoint");
    let mut application = ReviewApplication::default();
    application.update(UserInput::Resize {
        width: 80,
        height: 12,
    });
    application.publish(RepositoryChanged {
        metadata: ui_events::RepositoryMetadata::default(),
        review_checkpoint: review_checkpoint.clone(),
        files: vec![FileSummary::new("src/lib.rs", ReviewStatus::Unreviewed)],
    });
    application.publish(DiffContentLoaded {
        review_checkpoint,
        path: "src/lib.rs".to_owned(),
        rows: hunk_navigation_rows(),
        old_content: None,
        new_content: None,
        hunks: review_hunks::FileHunks::default(),
        group: None,
    });
    let terminal_events = std::sync::Mutex::new(
        [
            Event::Key(Key::Char(']').to_terminal()),
            Event::Key(Key::Char('h').to_terminal()),
            Event::Key(Key::Char('[').to_terminal()),
            Event::Key(Key::Char('h').to_terminal()),
            Event::Key(Key::Char(']').to_terminal()),
            Event::Key(Key::Char('h').to_terminal()),
        ]
        .into_iter(),
    );
    let (event_sender, events) = unbounded();
    let producer = TerminalEventProducer::start_with_reader(
        event_sender,
        Duration::from_millis(1),
        false,
        move |wait| {
            let next = terminal_events.lock().unwrap().next();
            if next.is_none() {
                thread::sleep(wait);
            }
            Ok(next)
        },
    );

    for (expected_text, other_text) in [
        ("second change", "first change"),
        ("first change", "second change"),
        ("second change", "first change"),
    ] {
        for _ in 0..2 {
            let event = events.recv_timeout(GUARD).unwrap();
            let input = event.downcast_ref::<UserInput>().unwrap().clone();
            application.update(input);
        }
        let mut terminal = ratatui::Terminal::new(TestBackend::new(80, 12)).unwrap();
        terminal
            .draw(|frame| frame.render_widget(application.frame(), frame.area()))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let expected_cell = rendered_text_cell(buffer, expected_text);
        let other_cell = rendered_text_cell(buffer, other_text);
        assert_ne!(expected_cell.bg, other_cell.bg);
    }
    producer.stop();
}

fn rendered_text_cell<'a>(
    buffer: &'a ratatui::buffer::Buffer,
    text: &str,
) -> &'a ratatui::buffer::Cell {
    for row in buffer.area.y..buffer.area.bottom() {
        let rendered = (buffer.area.x..buffer.area.right())
            .map(|column| buffer[(column, row)].symbol())
            .collect::<String>();
        if let Some(column) = rendered.find(text) {
            return &buffer[(u16::try_from(column).unwrap(), row)];
        }
    }
    panic!("rendered text not found: {text}");
}

fn hunk_navigation_rows() -> Vec<DiffRow> {
    vec![
        DiffRow::Hunk {
            old_start: 1,
            old_count: 0,
            new_start: 1,
            new_count: 1,
        },
        DiffRow::Add {
            new_line: 1,
            text: "+first change".to_owned(),
        },
        DiffRow::Hunk {
            old_start: 20,
            old_count: 0,
            new_start: 21,
            new_count: 1,
        },
        DiffRow::Add {
            new_line: 21,
            text: "+second change".to_owned(),
        },
    ]
}
