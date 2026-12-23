mod actions;
mod agent_environment;
mod auto_review;
mod document;
mod editor;
mod effects;
mod events;
mod highlighting;
mod host;
mod jev;
mod page_settings;
mod page_sharing;
mod page_threads;
mod restart;
mod review_marks;
mod revision_progress;
mod route;
mod terminal;
mod timing;
mod worker;

#[cfg(all(test, unix))]
#[path = "runtime/responsiveness.tests.rs"]
mod responsiveness;

use std::env;
use std::io::{self, stdout};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use component_core::EventEnvelope;
use crossbeam_channel::{Receiver as EventReceiver, Sender as EventSender, unbounded};
use crossterm::event::{
    self, DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture, Event,
    KeyModifiers, KeyboardEnhancementFlags, MouseButton, MouseEvent, MouseEventKind,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use herdr_client::client::EventCanceller;
use herdr_client::protocol::{AgentHost, AgentTarget, PaneId, TabId, WorkspaceId};
use linear_issues::LinearSettings;
use ratatui::Terminal;
use ratatui::backend::Backend;
use review_explore_page::{
    CommandSender, PageConversation, PageRound, PageSettings, PastRounds, RoundFeed,
    RoundPublisher, ThreadsFeed,
};
use review_explore_page_host::{Browser, PageDirectory, PageHost, PanePlace};
use review_explore_page_settings::ExplorePageSettings;
use review_explore_session as explore_session;
use review_repository::repository::Repository;
use review_significance::JevClassifier;
use review_store::ReviewStore;
use review_ui::{Action, Key, ReviewApplication, TerminalAction, Theme, UserInput};
use reviewer_config::ReviewerConfig;
use signal_hook::consts::signal::{SIGHUP, SIGINT, SIGTERM};
use signal_hook::flag;
use terminal::{PaneBackend, TerminalBackend};
use ui_events::{AnimationTick, RepositoryRefreshStarted, ToastExpirationTick};

use crate::watcher::RepositoryWatcher;
use effects::{Effects, Outputs, RunAheadSetup, Setup};
use route::{
    ApplicationTick, InputAcknowledged, RepositoryRefreshDue, Route, StopRequested, TerminalFailed,
    TerminalFocused,
};

const TIMER_INTERVAL: Duration = Duration::from_millis(50);
const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(400);
const HOST_EVENT_RECONNECT_DELAY: Duration = Duration::from_secs(1);
const EVENT_BATCH_LIMIT: usize = 64;
const EVENT_BATCH_BUDGET: Duration = Duration::from_millis(8);

#[derive(Debug)]
pub struct Runtime {
    repository: Repository,
    state_dir: PathBuf,
    workspace_id: WorkspaceId,
    tab_id: TabId,
    initial_agent: Option<PaneId>,
    host: Arc<dyn AgentHost>,
    theme: Theme,
    jev: JevClassifier,
    linear: Option<LinearSettings>,
    startup_warning: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Ending {
    Stopped,
    Restart,
}

struct TerminalGuard {
    terminal: Terminal<TerminalBackend<io::Stdout>>,
}

struct OpenedUi {
    timings: timing::Recorder,
    stop: restart::StopFlags,
    settings: ReviewStore,
    terminal: TerminalGuard,
    app: ReviewApplication,
    explore_page: ExplorePageSettings,
}

struct TerminalEventProducer {
    events: EventSender<EventEnvelope>,
    acknowledges: bool,
    stop_requested: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

struct RuntimeEventProducers {
    stop: Option<EventSender<()>>,
    stopped: EventReceiver<()>,
    host_events: EventCanceller,
    threads: Vec<JoinHandle<()>>,
}

struct RuntimeEventLoop<'a, B: Backend> {
    effects: &'a mut Effects,
    terminal_events: Option<&'a mut TerminalEventProducer>,
    terminal: &'a mut Terminal<B>,
    app: &'a mut ReviewApplication,
    events: &'a mut events::Inbox,
    timings: &'a timing::Recorder,
    last_frame: Instant,
    batch_budget: Duration,
    repaint: bool,
}

#[derive(Default)]
struct MouseClicks {
    previous: Option<(u16, u16, Instant)>,
}

impl Runtime {
    pub fn from_env() -> eyre::Result<Self> {
        let arguments = <host::Arguments as clap::Parser>::parse();
        let startup_warning = agent_environment::adopt(arguments.focused_terminal.as_ref());
        with_startup_warning(startup_warning.as_deref(), || {
            let host = host::Host::from_env(arguments)?;
            let config = ReviewerConfig::from_env()?;
            let repository = Repository::discover(env::current_dir()?)?;
            let state_dir = reviewer_dirs::create_state_root()?;
            let repository = repository.with_state_root(&state_dir);
            Ok(Self {
                repository,
                state_dir,
                workspace_id: host.workspace_id,
                tab_id: host.tab_id,
                initial_agent: host.initial_agent,
                host: host.agents,
                theme: Theme::from_config(&config)?,
                jev: jev::classifier(&config)?,
                linear: LinearSettings::from_config(&config)?,
                startup_warning: startup_warning.clone(),
            })
        })
    }

    pub fn run(self) -> eyre::Result<Ending> {
        let OpenedUi {
            timings,
            stop,
            settings,
            mut terminal,
            mut app,
            explore_page,
        } = with_startup_warning(self.startup_warning.as_deref(), || self.open_ui())?;
        Self::migrate_workspace_states(&self.repository, &settings, &mut app);

        let (event_sender, events) = unbounded();
        let (input_sender, inputs) = unbounded();
        let page_round = RoundPublisher::default();
        let page_stages = page_round.subscribe();
        let page_threads = Arc::new(page_threads::PageThreads::default());
        let mut watcher = RepositoryWatcher::new(self.repository.watch_plan());
        let mut effects = Effects::start(
            Setup {
                repository: self.repository.clone(),
                store: settings.clone(),
                target: AgentTarget::new(self.tab_id.clone(), self.initial_agent.clone()),
                agents: Arc::clone(&self.host),
                endpoint: review_api::Endpoint::from_env(self.repository.root()),
                theme: self.theme,
                jev: self.jev.clone(),
                linear: self.linear.clone(),
                turns: vision_turns_from_env(),
                bus: Some(review_words_bus::WordsBus::default_path()),
                source_watches: Some(watcher.source_requests()),
                page: page_round,
                page_threads: Arc::clone(&page_threads),
                hook_directory: agent_hooks::HookDirectory::from_env(),
                run_ahead: RunAheadSetup {
                    tools: claude_fork::ForkTools::beside_current_exe()?,
                    log: Some(self.state_dir.join("run-ahead.log")),
                    waits: review_run_ahead::ForkWaits::default(),
                    talk_quiet: explore_session::TALK_QUIET,
                },
                fresh_agent_waits: fresh_agent::Waits::default(),
            },
            &Outputs {
                background: event_sender.clone(),
                interactive: input_sender.clone(),
            },
        );
        let saved =
            explore_session::SavedRoundsReader::new(settings.clone(), self.repository.clone());
        let (past_rounds, past) = saved.serve();
        let round = Self::page_round(
            page_stages,
            page_threads.subscribe(),
            past_rounds,
            page_settings::watched(&settings, &watcher),
            &effects,
        );
        let page = self.serve_explore_page(round, &explore_page, &mut effects, &event_sender);
        let mut event_producers = RuntimeEventProducers::new();
        event_producers.forward_host_events(Arc::clone(&self.host), event_sender.clone());
        let mut terminal_events = TerminalEventProducer::start(input_sender, in_vision_session());
        Self::watch_explore_storage(&watcher, &settings, &effects, past, event_sender.clone());
        self.watch_commit_range(&watcher, &settings, event_sender.clone());
        watcher.send_file_changes_to(effects.lsp_file_changes());
        event_producers.push(Self::start_periodic_events(
            event_sender.clone(),
            restart::StopWatch::new(stop.clone(), effects.explore_turn_in_flight()),
            event_producers.stopped(),
            watcher,
        ));
        event_producers.push(Self::start_lsp_events(
            effects.lsp_events(),
            event_sender,
            event_producers.stopped(),
        ));
        let _ = app.publish(RepositoryRefreshStarted);
        effects.refresh()?;
        let result = RuntimeEventLoop {
            effects: &mut effects,
            terminal_events: Some(&mut terminal_events),
            terminal: &mut terminal.terminal,
            app: &mut app,
            events: &mut events::Inbox::new(events, inputs),
            timings: &timings,
            last_frame: Instant::now(),
            batch_budget: EVENT_BATCH_BUDGET,
            repaint: false,
        }
        .run();
        effects.begin_shutdown();
        terminal_events.stop();
        event_producers.stop();
        drop(terminal);
        if stop.ending() == Ending::Restart
            && let Some(page) = &page
        {
            let _ = page.hand_over();
        }
        drop(page);
        drop(effects);
        result?;
        Ok(stop.ending())
    }

    fn watch_commit_range(
        &self,
        watcher: &RepositoryWatcher,
        settings: &ReviewStore,
        events: EventSender<EventEnvelope>,
    ) {
        let path = settings.commit_range_path(self.repository.root());
        watcher.watch_state_file(path, move |event| {
            if event.is_ok() {
                let _ = events.send(EventEnvelope::new(RepositoryRefreshDue));
            }
        });
    }

    fn open_ui(&self) -> eyre::Result<OpenedUi> {
        let timings = timing::Recorder::from_env()?;
        let stop = restart::StopFlags::new();
        Self::register_stop_signals(&stop.stopped)?;
        reviewer_restart::listen(&stop.restart_requested)?;

        let settings = ReviewStore::open(&self.state_dir, self.repository.shared_store()?)?;
        let file_pane_width = settings.file_pane_width()?;
        let root = self.repository.root().to_owned();
        let mut terminal = TerminalGuard::new()?;
        let mut app = ReviewApplication::new(self.theme, file_pane_width, root);
        app.set_editor_keymap(settings.editor_keymap()?);
        let explore_page = settings.explore_page_settings()?;
        let _ = app.publish(ui_events::ExplorePageSettingsLoaded(explore_page.clone()));
        self.draw_first_frame(&mut terminal, &mut app)?;
        Ok(OpenedUi {
            timings,
            stop,
            settings,
            terminal,
            app,
            explore_page,
        })
    }

    fn draw_first_frame(
        &self,
        terminal: &mut TerminalGuard,
        app: &mut ReviewApplication,
    ) -> eyre::Result<()> {
        if let Some(warning) = &self.startup_warning {
            let _ = app.publish(ui_events::ToastRequested {
                text: warning.clone(),
                kind: toasts::ToastKind::Error,
            });
        }
        if reviewer_restart::restarted() {
            let _ = app.publish(ui_events::ToastRequested {
                text: "Restarted onto the newly installed reviewer".into(),
                kind: toasts::ToastKind::Info,
            });
        }
        let area = terminal.terminal.size()?;
        let _ = app.update(UserInput::Resize {
            width: area.width,
            height: area.height,
        });
        terminal
            .terminal
            .draw(|frame| frame.render_widget(app.frame(), frame.area()))?;
        Ok(())
    }

    fn migrate_workspace_states(
        repository: &Repository,
        store: &ReviewStore,
        app: &mut ReviewApplication,
    ) {
        let text = match review_state_migration::migrate(repository, store) {
            Ok(migration) if migration.unreadable.is_empty() => return,
            Ok(migration) => format!(
                "{} review records of other workspaces could not be read; they stay in {}",
                migration.unreadable.len(),
                store.state_root().join("merged-workspaces").display()
            ),
            Err(error) => error.to_string(),
        };
        let _ = app.publish(ui_events::ToastRequested {
            text,
            kind: toasts::ToastKind::Error,
        });
    }

    fn page_round(
        stages: RoundFeed,
        threads: ThreadsFeed,
        past: PastRounds,
        settings: PageSettings,
        effects: &Effects,
    ) -> PageRound {
        let explore = effects.explore_inbox();
        let commands = CommandSender::new(move |command, reply| {
            explore.deliver(explore_session::Input::Page { command, reply });
        });
        let conversation = PageConversation::new(threads, effects.page_thread_sender());
        PageRound::new(stages, commands)
            .with_conversation(conversation)
            .with_past_rounds(past)
            .with_settings(settings)
    }

    fn serve_explore_page(
        &self,
        round: PageRound,
        settings: &ExplorePageSettings,
        effects: &mut Effects,
        events: &EventSender<EventEnvelope>,
    ) -> Option<PageHost> {
        let directory = PageDirectory::new(&self.state_dir);
        let host = match PageHost::start(round, directory, self.page_place()) {
            Ok(host) => host,
            Err(error) => {
                let _ = events.send(EventEnvelope::new(ui_events::ToastRequested {
                    text: format!("Cannot serve the Explore page: {error}"),
                    kind: toasts::ToastKind::Error,
                }));
                return None;
            }
        };
        if reviewer_restart::restarted() {
            host.take_over();
        }
        let sharing = page_sharing::PageSharing::new(host.network(), events.clone());
        sharing.apply(&settings.network);
        effects.share_page(sharing);
        effects.open_page_with(host.opener(Browser::from_env()));
        Some(host)
    }

    fn page_place(&self) -> PanePlace {
        PanePlace {
            workspace: self.workspace_id.clone(),
            tab: self.tab_id.clone(),
        }
    }

    fn watch_explore_storage(
        watcher: &RepositoryWatcher,
        settings: &ReviewStore,
        effects: &Effects,
        past: explore_session::PastRoundsRefresh,
        events: EventSender<EventEnvelope>,
    ) {
        if let Err(error) = settings.prepare_explore_storage() {
            let _ = events.send(EventEnvelope::new(ui_events::ExploreStorageFailed(
                error.to_string(),
            )));
            return;
        }
        let explore = effects.explore_inbox();
        watcher.watch_explore(settings.explore_directory(), move |event| match event {
            Ok(()) => {
                explore.deliver(explore_session::Input::StorageChanged);
                past.refresh();
            }
            Err(error) => {
                let _ = events.send(EventEnvelope::new(ui_events::ExploreStorageFailed(
                    format!("Watch Explore state: {error}"),
                )));
            }
        });
    }

    fn send_stop(
        watch: &mut restart::StopWatch,
        events: &EventSender<EventEnvelope>,
    ) -> ControlFlow<()> {
        match watch.step() {
            restart::StopStep::Nothing => ControlFlow::Continue(()),
            restart::StopStep::WaitToRestart => {
                let _ = events.send(EventEnvelope::new(ui_events::ToastRequested {
                    text:
                        "A new reviewer is installed: this one restarts once the Explore turn ends"
                            .into(),
                    kind: toasts::ToastKind::Info,
                }));
                ControlFlow::Continue(())
            }
            restart::StopStep::Stop => {
                let _ = events.send(EventEnvelope::new(StopRequested));
                ControlFlow::Break(())
            }
        }
    }

    fn register_stop_signals(stopped: &Arc<AtomicBool>) -> eyre::Result<()> {
        for signal in [SIGINT, SIGTERM, SIGHUP] {
            flag::register(signal, Arc::clone(stopped))?;
        }
        Ok(())
    }

    fn start_host_events(
        host: Arc<dyn AgentHost>,
        events: EventSender<EventEnvelope>,
        canceller: EventCanceller,
        stopped: EventReceiver<()>,
    ) -> JoinHandle<()> {
        thread::spawn(move || {
            loop {
                let forwarded = host.forward_events(&canceller, &mut |event| {
                    events.send(EventEnvelope::new(event)).is_ok()
                });
                match forwarded {
                    Ok(()) | Err(herdr_client::Error::Cancelled) => return,
                    Err(_) => {
                        if let Err(crossbeam_channel::RecvTimeoutError::Disconnected) =
                            stopped.recv_timeout(HOST_EVENT_RECONNECT_DELAY)
                        {
                            return;
                        }
                    }
                }
            }
        })
    }

    fn start_lsp_events(
        lsp_events: EventReceiver<review_lsp::Event>,
        events: EventSender<EventEnvelope>,
        stopped: EventReceiver<()>,
    ) -> JoinHandle<()> {
        thread::spawn(move || {
            loop {
                crossbeam_channel::select! {
                    recv(lsp_events) -> event => match event {
                        Ok(event) => {
                            if events.send(EventEnvelope::new(event)).is_err() {
                                return;
                            }
                        }
                        Err(_) => return,
                    },
                    recv(stopped) -> _ => return,
                }
            }
        })
    }

    fn start_periodic_events(
        events: EventSender<EventEnvelope>,
        mut stop: restart::StopWatch,
        producers_stopped: EventReceiver<()>,
        mut watcher: RepositoryWatcher,
    ) -> JoinHandle<()> {
        thread::spawn(move || {
            loop {
                let now = Instant::now();
                if Self::send_stop(&mut stop, &events).is_break() {
                    return;
                }
                if watcher.take_failure() {
                    let _ = events.send(EventEnvelope::new(ui_events::ToastRequested {
                        text: "Filesystem watcher stopped; live updates are paused. Reopen the reviewer to retry.".into(),
                        kind: toasts::ToastKind::Error,
                    }));
                }
                if watcher.refresh_due(now) {
                    watcher.send_file_changes();
                    if events
                        .send(EventEnvelope::new(RepositoryRefreshDue))
                        .is_err()
                    {
                        return;
                    }
                }
                if events
                    .send(EventEnvelope::new(ApplicationTick(now)))
                    .is_err()
                {
                    return;
                }
                if let Err(crossbeam_channel::RecvTimeoutError::Disconnected) =
                    producers_stopped.recv_timeout(TIMER_INTERVAL)
                {
                    return;
                }
            }
        })
    }
}

impl<B: PaneBackend> RuntimeEventLoop<'_, B>
where
    B::Error: Send + Sync + 'static,
{
    fn run(&mut self) -> eyre::Result<()> {
        while !self.cycle()? {}
        Ok(())
    }

    fn cycle(&mut self) -> eyre::Result<bool> {
        let event = self
            .events
            .recv()
            .map_err(|_| eyre::eyre!("all review event producers stopped unexpectedly"))?;
        if self.is_idle(&Route::of(&event)) {
            return Ok(false);
        }
        let started = Instant::now();
        let mut redraw = false;
        let mut next = Some(event);
        let mut remaining = EVENT_BATCH_LIMIT;
        while let Some(event) = next {
            match self.handle_event(&event)? {
                ControlFlow::Break(()) => return Ok(true),
                ControlFlow::Continue(needs_frame) => redraw |= needs_frame,
            }
            remaining -= 1;
            next = if remaining > 0 && started.elapsed() < self.batch_budget {
                self.events.try_recv()
            } else {
                None
            };
        }
        if redraw {
            self.redraw()?;
        }
        Ok(false)
    }

    fn is_idle(&self, route: &Route<'_>) -> bool {
        matches!(route, Route::Tick(now) if !self.app.needs_tick(self.last_frame, *now))
    }

    fn handle_event(&mut self, event: &EventEnvelope) -> eyre::Result<ControlFlow<(), bool>> {
        let route = Route::of(event);
        if self.is_idle(&route) {
            return Ok(ControlFlow::Continue(false));
        }
        let started = Instant::now();
        if route.resets_cursor() {
            self.terminal.backend_mut().invalidate_cursor_visibility();
        }
        if route.repaints() {
            self.repaint = true;
        }
        let needs_frame = route.needs_frame();
        let flow = self.dispatch(route, event);
        self.timings.event(event, started);
        Ok(match flow? {
            ControlFlow::Break(()) => ControlFlow::Break(()),
            ControlFlow::Continue(()) => ControlFlow::Continue(needs_frame),
        })
    }

    fn dispatch_event(&mut self, event: &EventEnvelope) -> eyre::Result<bool> {
        Ok(self.dispatch(Route::of(event), event)?.is_break())
    }

    fn dispatch(
        &mut self,
        route: Route<'_>,
        event: &EventEnvelope,
    ) -> eyre::Result<ControlFlow<()>> {
        let actions = match route {
            Route::Fail(message) => return Err(eyre::eyre!(message)),
            Route::Stop => return Ok(ControlFlow::Break(())),
            Route::AgentFocused(pane_id) => {
                self.effects.agent_focused(pane_id);
                return Ok(ControlFlow::Continue(()));
            }
            Route::Herdr(event) => {
                self.effects.observe(event);
                return Ok(ControlFlow::Continue(()));
            }
            Route::Acknowledged(id) => {
                self.terminal.backend_mut().acknowledge_input(id);
                return Ok(ControlFlow::Continue(()));
            }
            Route::RefreshDue => {
                let mut actions = self.app.publish(RepositoryRefreshDue);
                if self.effects.refresh()? {
                    actions.extend(self.app.publish(RepositoryRefreshStarted));
                }
                actions
            }
            route => self.application_actions(&route, event),
        };
        self.perform(actions)
    }

    fn application_actions(&mut self, route: &Route<'_>, event: &EventEnvelope) -> Vec<Action> {
        match *route {
            Route::Input(input) => self.app.update(input.clone()),
            Route::Lsp(event) => self.app.publish(event.clone()),
            Route::Tick(now) => {
                let mut actions = self.app.publish(AnimationTick);
                actions.extend(self.app.publish(ToastExpirationTick { now }));
                actions
            }
            _ => self.app.publish_envelope(event),
        }
    }

    fn perform(&mut self, actions: Vec<Action>) -> eyre::Result<ControlFlow<()>> {
        let Self {
            effects,
            terminal,
            terminal_events,
            app,
            ..
        } = self;
        effects.perform_all(actions, &mut |action| match action {
            TerminalAction::OpenInEditor { path, line } => {
                open_in_editor(terminal, terminal_events.as_deref_mut(), app, &path, line)?;
                Ok(ControlFlow::Continue(()))
            }
            TerminalAction::CopyToClipboard(text) => {
                terminal.backend_mut().copy_to_clipboard(&text)?;
                Ok(ControlFlow::Continue(()))
            }
            TerminalAction::Quit => Ok(ControlFlow::Break(())),
        })
    }

    fn redraw(&mut self) -> eyre::Result<()> {
        let started = Instant::now();
        if std::mem::take(&mut self.repaint) {
            self.terminal.clear()?;
        }
        let area = self.terminal.size()?;
        let _ = self.app.update(UserInput::Resize {
            width: area.width,
            height: area.height,
        });
        self.terminal
            .draw(|frame| frame.render_widget(self.app.frame(), frame.area()))?;
        self.last_frame = started;
        self.timings.frame(started);
        self.dispatch_event(&EventEnvelope::new(ui_events::FrameRendered))?;
        Ok(())
    }
}

fn with_startup_warning<T>(
    warning: Option<&str>,
    action: impl FnOnce() -> eyre::Result<T>,
) -> eyre::Result<T> {
    action().map_err(|error| match warning {
        Some(warning) => error.wrap_err(warning.to_owned()),
        None => error,
    })
}

fn in_vision_session() -> bool {
    env::var_os("HERDR_REVIEWER_VISION").is_some()
}

fn vision_turns_from_env() -> Option<vision_turns::TurnLog> {
    env::var_os("HERDR_REVIEWER_VISION")?;
    let directory = env::var_os("HERDR_REVIEWER_VISION_TURNS")?;
    vision_turns::TurnLog::open(directory.into()).ok()
}

fn open_in_editor<B: PaneBackend>(
    terminal: &mut Terminal<B>,
    terminal_events: Option<&mut TerminalEventProducer>,
    app: &mut ReviewApplication,
    path: &Path,
    line: Option<u32>,
) -> eyre::Result<()>
where
    B::Error: Send + Sync + 'static,
{
    let Some(terminal_events) = terminal_events else {
        return Ok(());
    };
    terminal_events.suspend();
    let result = editor::open(path, line)?;
    terminal_events.resume();
    terminal.clear()?;
    if let Err(error) = result {
        let _ = app.publish(ui_events::ToastRequested {
            text: format!("Could not open {}: {error}", path.display()),
            kind: toasts::ToastKind::Error,
        });
    }
    Ok(())
}

impl TerminalGuard {
    fn new() -> eyre::Result<Self> {
        enable_raw_mode()?;
        let mut backend = TerminalBackend::new(stdout());
        if in_vision_session() {
            backend = backend.with_frame_markers();
        }
        let mut terminal = match Terminal::new(backend) {
            Ok(terminal) => terminal,
            Err(error) => {
                let _ = disable_raw_mode();
                return Err(error.into());
            }
        };
        // crossterm hears SIGWINCH only once its event source exists, which the first poll creates;
        // herdr-app shrinks and regrows a new pane while it starts.
        if let Err(error) = enter_terminal_modes(terminal.backend_mut())
            .and_then(|()| crossterm::event::poll(Duration::ZERO).map(|_| ()))
        {
            let _ = disable_raw_mode();
            let _ = leave_terminal_modes(terminal.backend_mut());
            return Err(error.into());
        }
        Ok(Self { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = leave_terminal_modes(self.terminal.backend_mut());
        let _ = self.terminal.show_cursor();
        let _ = self.terminal.backend_mut().end_frame_markers();
    }
}

fn enter_terminal_modes(writer: &mut impl io::Write) -> io::Result<()> {
    execute!(
        writer,
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableFocusChange,
        crossterm::event::EnableBracketedPaste,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )
}

fn leave_terminal_modes(writer: &mut impl io::Write) -> io::Result<()> {
    execute!(
        writer,
        DisableMouseCapture,
        DisableFocusChange,
        crossterm::event::DisableBracketedPaste,
        PopKeyboardEnhancementFlags,
        LeaveAlternateScreen
    )
}

fn normalize_mouse(mouse: MouseEvent) -> Option<UserInput> {
    let (column, row) = (mouse.column, mouse.row);
    let step = if mouse.modifiers.contains(KeyModifiers::SHIFT) {
        6
    } else {
        3
    };
    match mouse.kind {
        MouseEventKind::ScrollUp => Some(UserInput::MouseScroll {
            column,
            row,
            delta: -step,
        }),
        MouseEventKind::ScrollDown => Some(UserInput::MouseScroll {
            column,
            row,
            delta: step,
        }),
        MouseEventKind::Down(MouseButton::Left)
            if mouse.modifiers.contains(KeyModifiers::CONTROL) =>
        {
            Some(UserInput::MouseControlClick { column, row })
        }
        MouseEventKind::Down(MouseButton::Left) if mouse.modifiers.contains(KeyModifiers::ALT) => {
            Some(UserInput::MouseAltClick { column, row })
        }
        MouseEventKind::Down(MouseButton::Left) => Some(UserInput::MouseClick { column, row }),
        MouseEventKind::Down(MouseButton::Right) => {
            Some(UserInput::MouseRightClick { column, row })
        }
        MouseEventKind::Drag(MouseButton::Left) => Some(UserInput::MouseDrag { column, row }),
        MouseEventKind::Up(MouseButton::Left) => Some(UserInput::MouseRelease),
        _ => None,
    }
}

impl TerminalEventProducer {
    fn start(events: EventSender<EventEnvelope>, acknowledges: bool) -> Self {
        Self::start_with_reader(events, TIMER_INTERVAL, acknowledges, |timeout| {
            event::poll(timeout)?.then(event::read).transpose()
        })
    }

    fn start_with_reader(
        events: EventSender<EventEnvelope>,
        wait: Duration,
        acknowledges: bool,
        mut read_event: impl FnMut(Duration) -> io::Result<Option<Event>> + Send + 'static,
    ) -> Self {
        let stop_requested = Arc::new(AtomicBool::new(false));
        let reader_stop_requested = Arc::clone(&stop_requested);
        let sender = events.clone();
        let thread = thread::spawn(move || {
            let mut mouse_clicks = MouseClicks::default();
            while !reader_stop_requested.load(Ordering::Relaxed) {
                let event = match read_event(wait) {
                    Ok(Some(event)) => event,
                    Ok(None) => continue,
                    Err(error) => {
                        let _ = events.send(EventEnvelope::new(TerminalFailed(error.to_string())));
                        return;
                    }
                };
                let message = Self::normalize_event(event, acknowledges, &mut mouse_clicks);
                if message.is_some_and(|message| events.send(message).is_err()) {
                    return;
                }
            }
        });
        Self {
            events: sender,
            acknowledges,
            stop_requested,
            thread: Some(thread),
        }
    }

    fn suspend(&mut self) {
        self.stop_and_join();
    }

    fn resume(&mut self) {
        *self = Self::start(self.events.clone(), self.acknowledges);
    }

    fn normalize_event(
        event: Event,
        acknowledges: bool,
        mouse_clicks: &mut MouseClicks,
    ) -> Option<EventEnvelope> {
        match event {
            Event::Paste(text) => Some(match vision_signal::parse_acknowledgement_request(&text) {
                Some(id) if acknowledges => EventEnvelope::new(InputAcknowledged(id)),
                _ => EventEnvelope::new(UserInput::Paste(text)),
            }),
            Event::Key(key) => Key::from_terminal(key)
                .map(UserInput::Key)
                .map(EventEnvelope::new),
            Event::Mouse(mouse) => mouse_clicks.normalize(mouse).map(EventEnvelope::new),
            Event::Resize(width, height) => {
                Some(EventEnvelope::new(UserInput::Resize { width, height }))
            }
            Event::FocusGained => Some(EventEnvelope::new(TerminalFocused)),
            Event::FocusLost => None,
        }
    }

    fn stop(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        self.stop_requested.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl RuntimeEventProducers {
    fn new() -> Self {
        let (stop, stopped) = crossbeam_channel::bounded(0);
        Self {
            stop: Some(stop),
            stopped,
            host_events: EventCanceller::default(),
            threads: Vec::new(),
        }
    }

    fn push(&mut self, thread: JoinHandle<()>) {
        self.threads.push(thread);
    }

    fn forward_host_events(
        &mut self,
        host: Arc<dyn AgentHost>,
        events: EventSender<EventEnvelope>,
    ) {
        self.threads.push(Runtime::start_host_events(
            host,
            events,
            self.host_events.clone(),
            self.stopped(),
        ));
    }

    fn stopped(&self) -> EventReceiver<()> {
        self.stopped.clone()
    }

    fn stop(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        drop(self.stop.take());
        self.host_events.cancel();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Drop for RuntimeEventProducers {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

impl Drop for TerminalEventProducer {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

impl MouseClicks {
    fn normalize(&mut self, mouse: MouseEvent) -> Option<UserInput> {
        self.normalize_at(mouse, Instant::now())
    }

    fn normalize_at(&mut self, mouse: MouseEvent, now: Instant) -> Option<UserInput> {
        if mouse.kind == MouseEventKind::Down(MouseButton::Left) && mouse.modifiers.is_empty() {
            let double = self.previous.take().is_some_and(|(column, row, previous)| {
                column.abs_diff(mouse.column) <= 1
                    && row == mouse.row
                    && now.saturating_duration_since(previous) <= DOUBLE_CLICK_INTERVAL
            });
            if double {
                return Some(UserInput::MouseDoubleClick {
                    column: mouse.column,
                    row: mouse.row,
                });
            }
            self.previous = Some((mouse.column, mouse.row, now));
        } else if matches!(mouse.kind, MouseEventKind::Down(_)) {
            self.previous = None;
        }
        normalize_mouse(mouse)
    }
}

#[cfg(test)]
#[path = "runtime.tests.rs"]
mod tests;
