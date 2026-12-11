use std::env;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use fs2::FileExt;
use herdr_client::client::HerdrClient;
use herdr_client::protocol::PluginContext;
use reviewer::control::{PaneAction, PaneActions};

#[path = "reviewer-control/diagrams.rs"]
mod diagrams;
#[path = "reviewer-control/explore_page.rs"]
mod explore_page;
#[path = "reviewer-control/help.rs"]
mod help;
#[path = "reviewer-control/herdr_app_mod.rs"]
mod herdr_app_mod;
#[path = "reviewer-control/mcp_cleanup.rs"]
mod mcp_cleanup;
#[path = "reviewer-control/stats.rs"]
mod stats;
#[path = "reviewer-control/tools.rs"]
mod tools;

#[derive(Debug)]
struct Control {
    action: PaneAction,
    context: PluginContext,
    client: HerdrClient,
    _lock: File,
}

impl Control {
    fn from_env(action: PaneAction) -> eyre::Result<Self> {
        let context = serde_json::from_str(
            &env::var("HERDR_PLUGIN_CONTEXT_JSON")
                .map_err(|_| eyre::eyre!("HERDR_PLUGIN_CONTEXT_JSON is not set"))?,
        )?;
        let state_dir = PathBuf::from(
            env::var_os("HERDR_PLUGIN_STATE_DIR")
                .ok_or_else(|| eyre::eyre!("HERDR_PLUGIN_STATE_DIR is not set"))?,
        );
        std::fs::create_dir_all(&state_dir)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(state_dir.join("actions.lock"))?;
        lock.lock_exclusive()?;
        Ok(Self {
            action,
            context,
            client: HerdrClient::from_env()?,
            _lock: lock,
        })
    }

    fn run(&self) -> eyre::Result<()> {
        PaneActions::new(&self.client).run(self.action, &self.context)?;
        Ok(())
    }
}

fn codex_plugin(args: &[String]) -> eyre::Result<()> {
    let control = env::current_exe()?;
    match args.first().map(String::as_str) {
        Some("install") if args.len() == 1 => codex_hooks::install(&control),
        Some("uninstall") if args.len() == 1 => codex_hooks::uninstall(&control),
        _ => Err(eyre::eyre!(
            "usage: reviewer-control codex-plugin <install|uninstall>"
        )),
    }
}

fn antigravity_plugin(args: &[String]) -> eyre::Result<()> {
    let control = env::current_exe()?;
    match args.first().map(String::as_str) {
        Some("install") if args.len() == 1 => antigravity_hooks::install(&control),
        Some("uninstall") if args.len() == 1 => antigravity_hooks::uninstall(),
        _ => Err(eyre::eyre!(
            "usage: reviewer-control antigravity-plugin <install|uninstall>"
        )),
    }
}

fn restart_reviewers(args: &[String]) -> eyre::Result<()> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{}", help::RESTART_REVIEWERS);
        return Ok(());
    }
    if !args.is_empty() {
        eyre::bail!("usage: reviewer-control restart-reviewers");
    }
    report_restarts()
}

#[cfg(not(target_os = "linux"))]
fn report_restarts() -> eyre::Result<()> {
    println!("Cannot list the open reviewers here: reopen their panes to run the new build.");
    Ok(())
}

#[cfg(target_os = "linux")]
fn report_restarts() -> eyre::Result<()> {
    let control = env::current_exe()?;
    let restarts = reviewer_restart::restart_outdated(&control.with_file_name("reviewer"))?;
    if !restarts.asked.is_empty() {
        println!(
            "Asked {} to restart onto the new build: each restarts at once, or once its \
             Explore turn ends.",
            reviewers(restarts.asked.len())
        );
    }
    if !restarts.unrestartable.is_empty() {
        println!(
            "{} started before reviewers could restart, and still run the old build: reopen \
             their panes (processes {}).",
            reviewers(restarts.unrestartable.len()),
            restarts
                .unrestartable
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn reviewers(count: usize) -> String {
    if count == 1 {
        "1 open reviewer".to_owned()
    } else {
        format!("{count} open reviewers")
    }
}

fn agents_guide(args: &[String]) -> eyre::Result<()> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        print!("{}", help::AGENTS_HELP);
        return Ok(());
    }
    if !args.is_empty() {
        eyre::bail!("usage: reviewer-control agents");
    }
    print!("{}", help::AGENTS);
    Ok(())
}

fn pane_action(command: &str) -> Option<PaneAction> {
    match command {
        "open" => Some(PaneAction::Open),
        "close" => Some(PaneAction::Close),
        "toggle" => Some(PaneAction::Toggle),
        _ => None,
    }
}

fn dispatch_hook(command: &str) -> Option<eyre::Result<()>> {
    match command {
        "fork-exec" => Some(Err(agent_fork::run_wrapper(env::args_os().skip(2)).into())),
        "fork-guard" => std::process::exit(claude_fork::run_guard()),
        claude_hooks::SUBCOMMAND => {
            claude_hooks::run_hook();
            Some(Ok(()))
        }
        codex_hooks::SUBCOMMAND => {
            codex_hooks::run_hook();
            Some(Ok(()))
        }
        antigravity_hooks::SUBCOMMAND => {
            antigravity_hooks::run_hook();
            Some(Ok(()))
        }
        _ => None,
    }
}

fn dispatch_admin(command: &str, rest: &[String]) -> eyre::Result<()> {
    if let Some(action) = pane_action(command) {
        return Control::from_env(action)?.run();
    }
    if let Some(result) = dispatch_hook(command) {
        return result;
    }
    if let Some(result) = dispatch_setup(command, rest) {
        return result;
    }
    match command {
        "stats" => stats::Stats::from_args(rest.iter().cloned())?.run(),
        "explore-page" => explore_page::OpenExplorePage::from_env()?.run(),
        "explore-page-address" | "open-url" => {
            explore_page::run_page_key_command(command, rest.iter().cloned())
        }
        other => Err(eyre::eyre!(
            "unknown command `{other}`; run `reviewer-control --help`"
        )),
    }
}

fn dispatch_setup(command: &str, rest: &[String]) -> Option<eyre::Result<()>> {
    Some(match command {
        "mcp-cleanup" => mcp_cleanup::run(rest),
        "codex-plugin" => codex_plugin(rest),
        "antigravity-plugin" => antigravity_plugin(rest),
        "herdr-app-mod" => herdr_app_mod::run(rest),
        "restart-reviewers" => restart_reviewers(rest),
        _ => return None,
    })
}

fn main() -> eyre::Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some((command, rest)) = args.split_first() else {
        print!("{}", help::MAIN);
        return Ok(());
    };
    if matches!(command.as_str(), "-h" | "--help") {
        print!("{}", help::MAIN);
        return Ok(());
    }
    if command == "help" {
        return run_help(rest);
    }
    dispatch_command(command, rest)
}

fn run_help(rest: &[String]) -> eyre::Result<()> {
    match rest {
        [] => {
            print!("{}", help::MAIN);
            Ok(())
        }
        [target] => match help::for_command(target) {
            Some(text) => {
                print!("{text}");
                Ok(())
            }
            None => Err(eyre::eyre!(
                "no help page for `{target}`; run `reviewer-control --help`"
            )),
        },
        _ => Err(eyre::eyre!("usage: reviewer-control help [command]")),
    }
}

fn dispatch_command(command: &str, rest: &[String]) -> eyre::Result<()> {
    if command == "agents" {
        return agents_guide(rest);
    }
    if let Some(result) = tools::dispatch(command, rest) {
        return result;
    }
    dispatch_admin(command, rest)
}
