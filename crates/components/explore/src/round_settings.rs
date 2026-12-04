use ui_events::ExploreRunAheadUnavailable;
use ui_theme::Palette;

use super::ExploreComponent;
use super::flow::ConversationLayout;

#[derive(Default)]
pub(super) struct RoundSettings {
    run_ahead_unavailable: Option<String>,
}

impl RoundSettings {
    fn lay_out(&self, layout: &mut ConversationLayout, palette: Palette) {
        if let Some(why) = &self.run_ahead_unavailable {
            layout.gap();
            layout.text(
                format!("Run-ahead is not available for this agent: {why}."),
                palette.dim,
                None,
            );
        }
    }
}

impl ExploreComponent {
    pub(super) fn run_ahead_unavailable(&mut self, event: &ExploreRunAheadUnavailable) {
        self.round_settings
            .run_ahead_unavailable
            .clone_from(&event.0);
    }

    pub(super) fn lay_out_round_settings(&self, layout: &mut ConversationLayout, palette: Palette) {
        self.round_settings.lay_out(layout, palette);
    }
}
