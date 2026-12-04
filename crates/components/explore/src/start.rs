use review_explore::{ChangeAuthor, Command, StartBlock};
use ui_actions::Action;
use ui_controls::KeyHint;
use ui_shortcuts::{
    ExploreSettingShortcut, ExploreShortcut, ExploreTurnShortcut, ShortcutSubscription,
};
use ui_theme::Palette;

use super::flow::ConversationLayout;
use super::{Control, ExploreComponent, SettingControl};

#[derive(Clone, Copy)]
pub(super) struct PageRoundButton {
    pub(super) label: &'static str,
    pub(super) control: FrontControl,
    pub(super) shortcut: ExploreTurnShortcut,
    pub(super) hint: &'static str,
}

impl PageRoundButton {
    const OPEN_PAGE: Self = Self {
        label: "Open the Explore page",
        control: FrontControl::OpenPage,
        shortcut: ExploreTurnShortcut::OpenPage,
        hint: "open the page",
    };

    pub(super) const ALL: [Self; 2] = [
        Self::OPEN_PAGE,
        Self {
            label: "Continue in the pane",
            control: FrontControl::ContinueInPane,
            shortcut: ExploreTurnShortcut::ContinueInPane,
            hint: "continue in the pane",
        },
    ];

    pub(super) fn of(shortcut: ExploreTurnShortcut) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|button| button.shortcut == shortcut)
    }

    pub(super) fn hints() -> Vec<KeyHint> {
        Self::ALL
            .into_iter()
            .filter_map(|button| key_hint(button.shortcut, button.hint))
            .collect()
    }
}

pub(super) struct StartScreen;

impl StartScreen {
    pub(super) fn hints() -> Vec<KeyHint> {
        [
            key_hint(
                ExploreTurnShortcut::Setting(ExploreSettingShortcut::Whose),
                "whose change",
            ),
            key_hint(
                PageRoundButton::OPEN_PAGE.shortcut,
                PageRoundButton::OPEN_PAGE.hint,
            ),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub(super) fn lay_out(
        block: Option<StartBlock>,
        author: ChangeAuthor,
        layout: &mut ConversationLayout,
        palette: Palette,
    ) {
        if let Some(block) = block {
            layout.text(block.reason(), palette.dim, None);
            layout.gap();
        }
        layout.radio_group(
            "Whose change:",
            [
                (
                    "Mine",
                    author == ChangeAuthor::Reviewer,
                    Control::Setting(SettingControl::Author(ChangeAuthor::Reviewer)),
                ),
                (
                    "Others",
                    author == ChangeAuthor::Other,
                    Control::Setting(SettingControl::Author(ChangeAuthor::Other)),
                ),
            ],
        );
        layout.gap();
        layout.controls([
            (
                PageRoundButton::OPEN_PAGE.label.into(),
                Control::Front(PageRoundButton::OPEN_PAGE.control),
            ),
            (
                "Past rounds on the Explore page".into(),
                Control::PastRounds,
            ),
        ]);
    }
}

impl ExploreComponent {
    pub(super) fn set_author(&mut self, author: ChangeAuthor) -> Vec<Action> {
        if !self.shows_start_screen() || self.author == author {
            return Vec::new();
        }
        self.author = author;
        vec![Action::Explore(Command::SetAuthor(author))]
    }

    pub(super) fn turn_over_whose(&mut self) -> Vec<Action> {
        if !self.shows_start_screen() {
            return Vec::new();
        }
        let mut next = self.author;
        next.toggle();
        self.set_author(next)
    }
}

pub(super) fn key_hint(shortcut: ExploreTurnShortcut, hint: &str) -> Option<KeyHint> {
    let key = ExploreShortcut::Turn(shortcut).keys().next()?;
    Some(KeyHint::new(key.label(), hint))
}

#[derive(Clone, Copy, Debug)]
pub(super) enum FrontControl {
    OpenPage,
    ContinueInPane,
}
