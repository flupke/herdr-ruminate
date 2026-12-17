use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use clap::builder::TypedValueParser as _;
use eyre::WrapErr;
use hc_client::HcClient;
use herdr_app_focus::AppHome;
use herdr_client::client::HerdrClient;
use herdr_client::protocol::{AgentHost, PaneId, PluginContext, TabId, WorkspaceId};

#[derive(clap::Parser, Debug, Default, Eq, PartialEq)]
#[command(name = "reviewer", about = "Run the review pane in Herdr or herdr-app")]
pub(super) struct Arguments {
    #[arg(long, value_name = "TERMINAL", value_parser = clap::builder::StringValueParser::new().map(PaneId), help = "Terminal focused when the pane opened")]
    pub(super) focused_terminal: Option<PaneId>,
    #[arg(
        long,
        value_name = "FOLDER",
        help = "Home folder of the herdr-app window that opened the pane"
    )]
    herdr_app_home: Option<PathBuf>,
}

pub(super) struct Host {
    pub(super) agents: Arc<dyn AgentHost>,
    pub(super) workspace_id: WorkspaceId,
    pub(super) tab_id: TabId,
    pub(super) initial_agent: Option<PaneId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum HostKind {
    Herdr,
    HerdrCore,
}

// A Herdr started from a herdr-app terminal may pass that terminal's herdr-core variables on to
// its panes, while its agents live in Herdr.
pub(super) fn host_kind(var: impl Fn(&str) -> Option<OsString>) -> Option<HostKind> {
    let set = |name: &str| var(name).is_some_and(|value| !value.is_empty());
    if set("HERDR_SOCKET_PATH") {
        Some(HostKind::Herdr)
    } else if set("HC_TERMINAL_SOCKET") {
        Some(HostKind::HerdrCore)
    } else {
        None
    }
}

impl Host {
    pub(super) fn from_env(arguments: Arguments) -> eyre::Result<Self> {
        match host_kind(|name| std::env::var_os(name)) {
            Some(HostKind::Herdr) => Self::herdr(),
            Some(HostKind::HerdrCore) => Self::herdr_core(arguments),
            None => Err(eyre::eyre!(
                "neither HERDR_SOCKET_PATH nor HC_TERMINAL_SOCKET is set: the reviewer runs in a \
                 pane of Herdr or a terminal of herdr-app"
            )),
        }
    }

    fn herdr() -> eyre::Result<Self> {
        let var = |name: &str| std::env::var(name).wrap_err_with(|| format!("{name} is not set"));
        let context: PluginContext = serde_json::from_str(&var("HERDR_PLUGIN_CONTEXT_JSON")?)?;
        Ok(Self {
            agents: Arc::new(HerdrClient::from_env()?),
            workspace_id: WorkspaceId(var("HERDR_WORKSPACE_ID")?),
            tab_id: TabId(var("HERDR_TAB_ID")?),
            initial_agent: context.focused_pane_id,
        })
    }

    // herdr-app shows a terminal in the space and the tab its labels name.
    fn herdr_core(arguments: Arguments) -> eyre::Result<Self> {
        let mut client = HcClient::from_env()?;
        if let Some(home) = focus_home(arguments.herdr_app_home, |name| std::env::var_os(name)) {
            client = client.following_focus(home);
        }
        let terminal =
            PaneId(std::env::var("HC_TERMINAL_ID").wrap_err("HC_TERMINAL_ID is not set")?);
        let (workspace_id, tab_id) = client.place(&terminal)?.ok_or_else(|| {
            eyre::eyre!(
                "terminal {} has no herdr.space and herdr.tab labels: herdr-app does not show it",
                terminal.0
            )
        })?;
        Ok(Self {
            agents: Arc::new(client),
            workspace_id,
            tab_id,
            initial_agent: arguments.focused_terminal,
        })
    }
}

fn focus_home(named: Option<PathBuf>, var: impl Fn(&str) -> Option<OsString>) -> Option<AppHome> {
    named.map(AppHome::new).or_else(|| {
        var("HOME")
            .filter(|home| !home.is_empty())
            .map(|home| AppHome::default_in(home.as_ref()))
    })
}

#[cfg(test)]
#[path = "host.tests.rs"]
mod tests;
