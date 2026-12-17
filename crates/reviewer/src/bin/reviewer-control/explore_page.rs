use std::env;
use std::path::PathBuf;

use herdr_client::protocol::{PluginContext, TabId, WorkspaceId};
use review_explore_page_host::{Browser, PageDirectory, PageOpener, PanePlace};
use review_explore_page_opening::PageScreen;

pub(super) struct OpenExplorePage(PageOpener);

impl OpenExplorePage {
    pub(super) fn from_env() -> eyre::Result<Self> {
        let context: PluginContext = serde_json::from_str(
            &env::var("HERDR_PLUGIN_CONTEXT_JSON")
                .map_err(|_| eyre::eyre!("HERDR_PLUGIN_CONTEXT_JSON is not set"))?,
        )?;
        let state_dir = PathBuf::from(
            env::var_os("HERDR_PLUGIN_STATE_DIR")
                .ok_or_else(|| eyre::eyre!("HERDR_PLUGIN_STATE_DIR is not set"))?,
        );
        let place = PanePlace {
            workspace: context
                .workspace_id
                .ok_or_else(|| eyre::eyre!("Herdr gave the action no workspace"))?,
            tab: context
                .tab_id
                .ok_or_else(|| eyre::eyre!("Herdr gave the action no tab"))?,
        };
        Ok(Self(PageOpener::new(
            PageDirectory::new(&state_dir),
            place,
            Browser::from_env(),
        )))
    }

    pub(super) fn run(&self) -> eyre::Result<()> {
        Ok(self.0.open(PageScreen::Current)?)
    }
}

const NO_PAGE: i32 = 3;

pub(super) fn print_address(space: String, tab: String) -> eyre::Result<()> {
    let place = PanePlace {
        workspace: WorkspaceId(space),
        tab: TabId(tab),
    };
    let directory = PageDirectory::new(&reviewer_dirs::state_root()?);
    let Some(url) = directory.address(&place)? else {
        std::process::exit(NO_PAGE);
    };
    println!("{url}");
    Ok(())
}

pub(super) fn open_url(url: &str) -> eyre::Result<()> {
    Browser::from_env()
        .open(url)
        .map_err(|error| eyre::eyre!(error))
}
