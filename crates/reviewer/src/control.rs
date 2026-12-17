use herdr_client::protocol::{
    EntrypointId, HerdrReader, HerdrWriter, OpenPluginPane, PaneId, PanePlacement, PaneSize,
    PluginContext, PluginPane, TabId,
};
use review_repository::repository::Repository;

const REVIEW_ENTRYPOINT: &str = "review";

#[derive(Clone, Copy, Debug, Eq, PartialEq, clap::Subcommand)]
pub enum PaneAction {
    #[command(about = "Open or focus the review pane")]
    Open,
    #[command(about = "Close the review pane")]
    Close,
    #[command(about = "Open or close the review pane")]
    Toggle,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PaneActionResult {
    Opened(PaneId),
    Focused(PaneId),
    Closed,
    AlreadyClosed,
}

#[derive(Debug)]
pub struct PaneActions<'a, C> {
    client: &'a C,
}

impl<'a, C> PaneActions<'a, C>
where
    C: HerdrReader + HerdrWriter,
{
    pub fn new(client: &'a C) -> Self {
        Self { client }
    }

    pub fn run(
        &self,
        action: PaneAction,
        context: &PluginContext,
    ) -> eyre::Result<PaneActionResult> {
        let tab = context
            .tab_id
            .as_ref()
            .ok_or_else(|| missing_context("tab ID"))?;
        let panes = self.review_panes(tab)?;
        match action {
            PaneAction::Open => self.open(context, tab, &panes),
            PaneAction::Toggle if panes.is_empty() => self.open(context, tab, &panes),
            PaneAction::Close | PaneAction::Toggle => self.close(panes),
        }
    }

    fn open(
        &self,
        context: &PluginContext,
        tab: &TabId,
        panes: &[PluginPane],
    ) -> eyre::Result<PaneActionResult> {
        if let Some(pane) = panes.first() {
            self.close_duplicates(panes)?;
            self.client.focus_plugin_pane(&pane.pane_id)?;
            return Ok(PaneActionResult::Focused(pane.pane_id.clone()));
        }

        let target_pane_id = context
            .focused_pane_id
            .clone()
            .ok_or_else(|| missing_context("focused pane ID"))?;
        let cwd = context
            .focused_pane_cwd
            .clone()
            .ok_or_else(|| missing_context("focused pane directory"))?;
        Repository::discover(&cwd)?;
        // A pane Herdr cannot measure opens where Herdr chooses.
        let direction = self
            .client
            .pane_size(&target_pane_id)
            .ok()
            .map(PaneSize::split_direction);
        let opened = self.client.open_plugin_pane(&OpenPluginPane {
            entrypoint: EntrypointId(REVIEW_ENTRYPOINT.to_owned()),
            placement: PanePlacement::Split,
            target_pane_id,
            direction,
            cwd,
            focus: true,
        })?;

        let panes = self.review_panes(tab)?;
        let winner = panes.first().unwrap_or(&opened).pane_id.clone();
        self.close_duplicates(&panes)?;
        if winner == opened.pane_id {
            Ok(PaneActionResult::Opened(winner))
        } else {
            self.client.focus_plugin_pane(&winner)?;
            Ok(PaneActionResult::Focused(winner))
        }
    }

    fn close(&self, panes: Vec<PluginPane>) -> eyre::Result<PaneActionResult> {
        if panes.is_empty() {
            return Ok(PaneActionResult::AlreadyClosed);
        }
        for pane in panes {
            self.client.close_plugin_pane(&pane.pane_id)?;
        }
        Ok(PaneActionResult::Closed)
    }

    fn review_panes(&self, tab: &TabId) -> eyre::Result<Vec<PluginPane>> {
        Ok(self
            .client
            .list_plugin_panes(tab)?
            .into_iter()
            .filter(|pane| pane.entrypoint_id.0 == REVIEW_ENTRYPOINT)
            .collect())
    }

    fn close_duplicates(&self, panes: &[PluginPane]) -> eyre::Result<()> {
        for pane in panes.iter().skip(1) {
            self.client.close_plugin_pane(&pane.pane_id)?;
        }
        Ok(())
    }
}

fn missing_context(field: &'static str) -> herdr_client::Error {
    herdr_client::Error::Protocol {
        operation: "read Herdr plugin context".to_owned(),
        detail: field,
    }
}
