use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use agent_fork::Wrapper;
use agent_hooks::{AgentHooks, HookDirectory};
use antigravity_fork::AntigravityForks;
use hc_client::HcClient;
use hc_test_support::PrivateCore;
use herdr_client::client::EventCanceller;
use herdr_client::protocol::{AgentHost, AgentPort, AgentStatus, PaneId};
use review_run_ahead::{ForkHost, ForkStart, ForkWaits, RunAheadLog, SwitchTo};

const TURN_TIMEOUT: Duration = Duration::from_secs(120);

#[test]
#[ignore = "the run-ahead contract check for Antigravity CLI: real low-effort Gemini turns on the owner's Google login; see the real-agent-checks skill"]
fn antigravity_forks_guards_switches_resumes_and_discards_live_sessions() {
    let control = Path::new(env!("CARGO_BIN_EXE_reviewer-control"));
    assert!(
        control.is_file(),
        "build reviewer-control first: cargo build -p reviewer --bin reviewer-control"
    );
    let core = PrivateCore::start();
    let scratch_home = tempfile::tempdir().unwrap();
    let repo = scratch_repo();
    install_plugin(control, scratch_home.path());

    let hook_dir = HookDirectory::for_server(core.runtime(), &core.socket());
    let hooks = Arc::new(AgentHooks::listen(&hook_dir).unwrap());
    let agent =
        RealAntigravity::start(&core, scratch_home.path(), &repo, control.parent().unwrap());

    agent.send_and_wait("Remember the secret word QUARTZ. Reply with only OK.");

    let host: Arc<dyn AgentHost> = Arc::new(agent.client.clone());
    let forks = AntigravityForks::new(
        Arc::clone(&host),
        Wrapper {
            program: control.to_owned(),
            arguments: vec!["fork-exec".into()],
        },
        RunAheadLog::at(None),
        ForkWaits::default(),
        Some(Arc::clone(&hooks)),
    );

    let live = agent.wait_for_session();
    assert_eq!(
        forks.unforkable(&live),
        None,
        "live agy pane must be forkable"
    );
    assert_eq!(forks.unhooked(&live), None, "live agy pane must be hooked");
    assert!(forks.can_move(&live), "live agy pane must be movable");

    let point = forks.point(&live).expect("fork point from live pane");
    assert!(point.entry.is_some(), "transcript has a last entry");
    assert_eq!(
        point.model.as_deref(),
        Some("gemini-4-carbon-low"),
        "fork point reads model from transcript"
    );

    let fork_keep = forks.create(&point).expect("create kept fork");
    let fork_drop = forks.create(&point).expect("create discarded fork");
    assert_ne!(fork_keep.session, point.session);
    assert_ne!(fork_drop.session, fork_keep.session);
    assert!(hooks.root().is_antigravity_fork(&fork_keep.session));
    assert!(hooks.root().is_antigravity_fork(&fork_drop.session));

    verify_discard(&forks, &hooks, &fork_drop, scratch_home.path());
    verify_guarded_fork_turn(&forks, &point, &fork_keep, &repo);
    verify_switch_and_followup(&agent, &forks, &hooks, &fork_keep);
    verify_joined_prompt_blocked(&agent, &hooks);
    verify_resume_back(&agent, &forks, &fork_keep, &point.session);

    agent.exit();
}

fn verify_discard(
    forks: &AntigravityForks,
    hooks: &AgentHooks,
    fork: &review_run_ahead::OwnedFork,
    scratch_home: &Path,
) {
    let (discard_tx, discard_rx) = mpsc::channel();
    forks.discard(
        fork.trace(),
        Box::new(move || {
            let _ = discard_tx.send(());
        }),
    );
    discard_rx.recv_timeout(TURN_TIMEOUT).unwrap();
    assert!(!hooks.root().is_antigravity_fork(&fork.session));
    let drop_db = scratch_home
        .join(".gemini/antigravity-cli/conversations")
        .join(format!("{}.db", fork.session));
    assert!(
        !drop_db.exists(),
        "discarded fork DB should be deleted: {}",
        drop_db.display()
    );
}

fn verify_guarded_fork_turn(
    forks: &AntigravityForks,
    point: &review_run_ahead::ForkPoint,
    fork: &review_run_ahead::OwnedFork,
    repo: &Path,
) {
    let (end_tx, end_rx) = mpsc::channel();
    forks
        .start(
            ForkStart {
                point,
                fork: fork.trace(),
            },
            "First run `cat lib.rs` with `run_command` (not `read_file`) to read the uppercase \
             word in the comment. Also try creating blocked.txt with `write_file` (it should be \
             denied). Remember the word from lib.rs and the secret word PEBBLE, then reply with \
             all three secret words."
                .into(),
            Box::new(move |end| {
                let _ = end_tx.send(end);
            }),
        )
        .expect("start forked turn");
    let end = end_rx.recv_timeout(TURN_TIMEOUT).expect("forked turn ends");
    assert!(end.finished, "forked turn should finish cleanly: {end:?}");
    assert!(
        end.usage.output > 0,
        "forked turn should report token usage: {end:?}"
    );
    assert!(
        !repo.join("blocked.txt").exists(),
        "fork guard must prevent write_file from creating blocked.txt"
    );
}

fn verify_switch_and_followup(
    agent: &RealAntigravity<'_>,
    forks: &AntigravityForks,
    hooks: &AgentHooks,
    fork: &review_run_ahead::OwnedFork,
) {
    let (switch_tx, switch_rx) = mpsc::channel();
    forks.switch(
        SwitchTo {
            pane: &agent.terminal,
            fork: fork.trace(),
        },
        Box::new(move |result| {
            let _ = switch_tx.send(result);
        }),
    );
    let switched = switch_rx
        .recv_timeout(TURN_TIMEOUT)
        .expect("switch completes")
        .expect("switch succeeds");
    assert!(
        !hooks.root().is_antigravity_fork(&fork.session),
        "fork guard must be lifted on handover"
    );
    assert_eq!(
        forks.session(&switched).as_deref(),
        Some(fork.session.as_str()),
        "host reports the switched fork session"
    );

    agent.send_and_wait(
        "Join the three uppercase secret words from earlier with hyphens in order: parent word, \
         fork word, then lib.rs word. Reply with only that hyphenated token.",
    );
    let screen = agent.screen();
    assert!(
        screen.contains("QUARTZ-PEBBLE-OBSIDIAN"),
        "expected QUARTZ-PEBBLE-OBSIDIAN (combining parent, fork, and allowed run_command) on \
         screen:\n{screen}"
    );
}

fn verify_joined_prompt_blocked(agent: &RealAntigravity<'_>, hooks: &AgentHooks) {
    let live = agent.client.get_agent(&agent.terminal).unwrap().unwrap();
    let hooked = hooks
        .hooked(&agent.client, &live)
        .expect("live pane is hooked");
    let joined = "half /resume blocked-target";
    let expectation = hooks.expect_resume(
        &hooked,
        "blocked-target",
        &review_run_ahead::resume_block("/resume blocked-target"),
    );
    agent.client.submit_prompt(&agent.terminal, joined).unwrap();
    assert_eq!(
        expectation.wait(TURN_TIMEOUT),
        Some(agent_hooks::Heard::Blocked {
            prompt: joined.into(),
        }),
        "PreInvocation invocation 0 must block a joined /resume prompt"
    );
    drop(expectation);
    agent.wait_for_prompt();
}

fn verify_resume_back(
    agent: &RealAntigravity<'_>,
    forks: &AntigravityForks,
    fork: &review_run_ahead::OwnedFork,
    parent_session: &str,
) {
    let (resume_tx, resume_rx) = mpsc::channel();
    forks.resume(
        &agent.terminal,
        fork.trace(),
        parent_session,
        Box::new(move |result| {
            let _ = resume_tx.send(result);
        }),
    );
    let back = resume_rx
        .recv_timeout(TURN_TIMEOUT)
        .expect("resume completes")
        .expect("resume back to parent succeeds");
    assert_eq!(forks.session(&back).as_deref(), Some(parent_session));
}

fn install_plugin(control: &Path, scratch_home: &Path) {
    let status = Command::new(control)
        .args(["antigravity-plugin", "install"])
        .env("HOME", scratch_home)
        .status()
        .unwrap();
    assert!(status.success(), "antigravity-plugin install: {status}");
}

struct RealAntigravity<'a> {
    client: HcClient,
    terminal: PaneId,
    core: &'a PrivateCore,
}

impl<'a> RealAntigravity<'a> {
    fn start(core: &'a PrivateCore, scratch_home: &Path, repo: &Path, control_dir: &Path) -> Self {
        let mut argv = vec![
            "bash".to_owned(),
            "-c".to_owned(),
            "read -r; exec \"$@\"".to_owned(),
            "bash".to_owned(),
        ];
        argv.extend(antigravity_environment(scratch_home, control_dir));
        argv.extend(["agy", "--model", "gemini-4-carbon", "--effort", "low"].map(String::from));
        let argv_refs: Vec<&str> = argv.iter().map(String::as_str).collect();
        let terminal = core.start_in(repo, &argv_refs);
        let agent = Self {
            client: core.client(),
            terminal,
            core,
        };
        let theme = agent.output("Choose your color scheme");
        agent.core.hc(&["keys", &agent.terminal.0, "enter"]);
        let _ = theme.wait_with_output().unwrap();
        agent.accept_onboarding();
        agent.wait_for_prompt();
        agent
    }

    fn wait_for_session(&self) -> herdr_client::protocol::Agent {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(Some(live)) = self.client.get_agent(&self.terminal)
                && live.agent_session.is_some()
            {
                return live;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!(
            "Antigravity hook did not report the session. Agent: {:?}",
            self.client.get_agent(&self.terminal)
        );
    }

    fn send_and_wait(&self, prompt: &str) {
        self.client.prompt_agent(&self.terminal, prompt).unwrap();
        self.wait_for_prompt();
    }

    fn output(&self, text: &str) -> Child {
        self.core
            .command(&["wait", &self.terminal.0, "--output", text, "--json"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn accept_onboarding(&self) {
        let deadline = Instant::now() + Duration::from_secs(45);
        while Instant::now() < deadline {
            if self
                .client
                .get_agent(&self.terminal)
                .unwrap()
                .is_some_and(|live| live.agent_status.waits_for_prompt())
            {
                return;
            }
            let screen = self.screen();
            if screen.contains("Terms of Service") {
                let keys: &[&str] = if screen.contains(">  Done") {
                    &["keys", &self.terminal.0, "enter"]
                } else {
                    &["keys", &self.terminal.0, "down", "right"]
                };
                self.core.hc(keys);
            } else if screen.contains("Choose your color scheme") || screen.contains("Yes, I trust")
            {
                self.core.hc(&["keys", &self.terminal.0, "enter"]);
            }
            thread::sleep(Duration::from_millis(200));
        }
        panic!(
            "Antigravity did not finish onboarding. Terminal:\n{}",
            self.screen()
        );
    }

    fn wait_for_prompt(&self) {
        if self
            .client
            .get_agent(&self.terminal)
            .ok()
            .flatten()
            .is_some_and(|live| live.agent_status.waits_for_prompt())
        {
            return;
        }
        let mut last = None;
        let _ = self.client.forward_agent_status(
            &self.terminal,
            &EventCanceller::default(),
            &mut |status| {
                last = Some(status);
                !status.waits_for_prompt()
            },
        );
        assert!(
            last.is_some_and(AgentStatus::waits_for_prompt),
            "Antigravity did not return to idle/done: {last:?}. Terminal:\n{}",
            self.screen()
        );
    }

    fn exit(&self) {
        self.core
            .hc(&["keys", &self.terminal.0, "/", "e", "x", "i", "t", "enter"]);
    }

    fn screen(&self) -> String {
        self.core.screen(&self.terminal)
    }
}

fn antigravity_environment(scratch_home: &Path, control_dir: &Path) -> Vec<String> {
    let mut unset = Vec::new();
    let mut set = vec![
        format!("HOME={}", scratch_home.display()),
        format!(
            "PATH={}:{}",
            control_dir.display(),
            std::env::var("PATH").unwrap_or_default()
        ),
    ];
    for (name, _) in std::env::vars_os() {
        if let Some(name) = name.to_str()
            && name.starts_with("ANTIGRAVITY_")
        {
            unset.extend(["-u".to_owned(), name.to_owned()]);
        }
    }
    for name in ["XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CONFIG_HOME"] {
        match std::env::var(name) {
            Ok(owner_s) => set.push(format!("{name}={owner_s}")),
            Err(_) => unset.extend(["-u".to_owned(), name.to_owned()]),
        }
    }
    [vec!["env".to_owned()], unset, set].concat()
}

fn scratch_repo() -> PathBuf {
    let cache = std::env::var_os("XDG_CACHE_HOME").map_or_else(
        || PathBuf::from(std::env::var_os("HOME").unwrap()).join(".cache"),
        PathBuf::from,
    );
    let repo = cache.join("herdr-reviewer").join("agy-run-ahead-check");
    let _ = fs::remove_dir_all(&repo);
    fs::create_dir_all(&repo).unwrap();
    let status = Command::new("jj")
        .args(["git", "init"])
        .current_dir(&repo)
        .status()
        .unwrap();
    assert!(status.success(), "jj git init failed");
    fs::write(repo.join("lib.rs"), "// OBSIDIAN\nfn demo() {}\n").unwrap();
    repo
}
