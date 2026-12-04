use review_explore_page_opening::PageScreen;
use ui_actions::Action;
use ui_controls::KeyHint;
use ui_shortcuts::ExploreTurnShortcut;

use super::ExploreComponent;
use super::start::key_hint;

impl ExploreComponent {
    pub(super) fn open_past_rounds(&mut self) -> Vec<Action> {
        if !self.shows_start_screen() {
            return Vec::new();
        }
        self.open_page(PageScreen::PastRounds)
    }

    pub(super) fn past_rounds_hint(&self) -> Option<KeyHint> {
        self.shows_start_screen()
            .then(|| key_hint(ExploreTurnShortcut::PastRounds, "past rounds"))
            .flatten()
    }
}
