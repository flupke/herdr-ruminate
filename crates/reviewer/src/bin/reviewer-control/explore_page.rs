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

pub(super) fn run_page_key_command(
    command: &str,
    args: impl Iterator<Item = String>,
) -> eyre::Result<()> {
    match command {
        "explore-page-address" => PrintPageAddress::from_args(args)?.run(),
        _ => open_url(args),
    }
}

struct PrintPageAddress {
    place: PanePlace,
}

const NO_PAGE: i32 = 3;

impl PrintPageAddress {
    fn from_args(args: impl Iterator<Item = String>) -> eyre::Result<Self> {
        let [workspace, tab] = <[String; 2]>::try_from(args.collect::<Vec<_>>()).map_err(|_| {
            eyre::eyre!("usage: reviewer-control explore-page-address <space> <tab>")
        })?;
        Ok(Self {
            place: PanePlace {
                workspace: WorkspaceId(workspace),
                tab: TabId(tab),
            },
        })
    }

    fn run(&self) -> eyre::Result<()> {
        let directory = PageDirectory::new(&reviewer_dirs::state_root()?);
        let Some(url) = directory.address(&self.place)? else {
            std::process::exit(NO_PAGE);
        };
        println!("{url}");
        Ok(())
    }
}

fn open_url(args: impl Iterator<Item = String>) -> eyre::Result<()> {
    let [url] = <[String; 1]>::try_from(args.collect::<Vec<_>>())
        .map_err(|_| eyre::eyre!("usage: reviewer-control open-url <url>"))?;
    Browser::from_env()
        .open(&url)
        .map_err(|error| eyre::eyre!(error))
}
