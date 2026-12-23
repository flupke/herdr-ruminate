use std::env;
use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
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
#[path = "reviewer-control/review_commits.rs"]
mod review_commits;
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

#[derive(Parser)]
#[command(
    name = "reviewer-control",
    about = "Talk to the running progressive reviewer",
    help_template = "{about}\n\n{usage-heading} {usage}\n\n{before-help}Options:\n{options}{after-help}",
    after_help = "Run reviewer-control agents for the agent manual. Use help <command> for details."
)]
enum Cli {
    #[command(flatten)]
    Threads(tools::ThreadCommand),
    #[command(flatten)]
    Explore(tools::Explore),
    #[command(flatten)]
    PaneAndPage(PaneAndPage),
    #[command(flatten)]
    Setup(Setup),
    #[command(about = "Print the agent manual")]
    Agents,
    #[command(flatten)]
    Callback(Callback),
}

#[derive(Subcommand)]
enum Callback {
    #[command(hide = true, name = claude_hooks::SUBCOMMAND)]
    AgentHook,
    #[command(hide = true, name = codex_hooks::SUBCOMMAND)]
    CodexHook,
    #[command(hide = true, name = antigravity_hooks::SUBCOMMAND)]
    AntigravityHook,
    #[command(hide = true)]
    ForkGuard,
    #[command(hide = true)]
    ForkExec {
        parent: u32,
        #[arg(trailing_var_arg = true, required = true, num_args = 1.., value_name = "PROGRAM")]
        command: Vec<OsString>,
    },
}

#[derive(Subcommand)]
enum Setup {
    #[command(subcommand, about = "Manage the Codex hooks plugin")]
    CodexPlugin(Plugin),
    #[command(subcommand, about = "Manage the Antigravity hooks plugin")]
    AntigravityPlugin(Plugin),
    #[command(subcommand, about = "Install the reviewer on a herdr-app client")]
    HerdrAppMod(Mod),
    #[command(about = "Remove legacy MCP registrations and update tool grants", long_about = help::MCP_CLEANUP)]
    McpCleanup(mcp_cleanup::Options),
    #[command(about = "Restart open reviewers onto the installed build", long_about = help::RESTART_REVIEWERS)]
    RestartReviewers,
}

#[derive(Subcommand)]
enum Plugin {
    #[command(about = "Install the plugin")]
    Install,
    #[command(about = "Remove the plugin")]
    Uninstall,
}

#[derive(Subcommand)]
enum Mod {
    #[command(about = "Print a self-contained mod installer", long_about = help::HERDR_APP_MOD)]
    Script,
}

impl Setup {
    fn run(self) -> eyre::Result<()> {
        match self {
            Self::CodexPlugin(Plugin::Install) => codex_hooks::install(&env::current_exe()?),
            Self::CodexPlugin(Plugin::Uninstall) => codex_hooks::uninstall(&env::current_exe()?),
            Self::AntigravityPlugin(Plugin::Install) => {
                antigravity_hooks::install(&env::current_exe()?)
            }
            Self::AntigravityPlugin(Plugin::Uninstall) => antigravity_hooks::uninstall(),
            Self::HerdrAppMod(Mod::Script) => herdr_app_mod::print_script(),
            Self::McpCleanup(options) => mcp_cleanup::run(&options),
            Self::RestartReviewers => report_restarts(),
        }
    }
}

fn main() -> eyre::Result<()> {
    let mut command = Cli::command();
    command.build();
    let overview = help::overview(&command);
    command = command.before_help(overview);
    if env::args_os().len() == 1 {
        return Ok(command.print_help()?);
    }
    let matches = command.get_matches_mut();
    let cli = Cli::from_arg_matches(&matches)?;
    match cli {
        Cli::Threads(threads) => threads.run(),
        Cli::Explore(explore) => explore.run(matches.subcommand_name().expect("required command")),
        Cli::PaneAndPage(action) => action.run(),
        Cli::Setup(setup) => setup.run(),
        Cli::Callback(callback) => callback.run(),
        Cli::Agents => {
            help::print_agent_manual(&mut command);
            Ok(())
        }
    }
}

impl Callback {
    fn run(self) -> eyre::Result<()> {
        match self {
            Self::ForkExec { parent, command } => {
                let (program, arguments) = command.split_first().expect("required program");
                return Err(agent_fork::run_wrapper(parent, program, arguments).into());
            }
            Self::ForkGuard => std::process::exit(claude_fork::run_guard()),
            Self::AgentHook => claude_hooks::run_hook(),
            Self::CodexHook => codex_hooks::run_hook(),
            Self::AntigravityHook => antigravity_hooks::run_hook(),
        }
        Ok(())
    }
}

#[derive(Subcommand)]
enum PaneAndPage {
    #[command(flatten)]
    Pane(PaneAction),
    #[command(about = "Open the Explore page in a browser")]
    ExplorePage,
    #[command(about = "Print the Explore page address for a space and tab")]
    ExplorePageAddress {
        #[arg(help = "Space ID of the review pane")]
        space: String,
        #[arg(help = "Tab ID of the review pane")]
        tab: String,
    },
    #[command(about = "Open a URL in the configured browser")]
    OpenUrl {
        #[arg(help = "Address to open")]
        url: String,
    },
    #[command(about = "Review a group of commits as one diff", long_about = help::REVIEW_COMMITS)]
    ReviewCommits(review_commits::ReviewCommits),
    #[command(about = "Show Explore round and run-ahead statistics")]
    Stats(stats::Stats),
}

impl PaneAndPage {
    fn run(self) -> eyre::Result<()> {
        match self {
            Self::Pane(action) => Control::from_env(action)?.run(),
            Self::ExplorePage => explore_page::OpenExplorePage::from_env()?.run(),
            Self::ExplorePageAddress { space, tab } => explore_page::print_address(space, tab),
            Self::OpenUrl { url } => explore_page::open_url(&url),
            Self::ReviewCommits(commits) => commits.run(),
            Self::Stats(stats) => stats.run(),
        }
    }
}
