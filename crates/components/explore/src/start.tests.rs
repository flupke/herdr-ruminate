use std::sync::Arc;

use component_core::ComponentEventBus;
use ratatui::layout::Rect;
use review_explore::{
    ChangeAuthor, Command, Comparison, Exploration, ExploreRound, StartBlock, TurnRequest,
};
use review_explore_page_opening::PageScreen;
use review_source::ReviewCheckpoint;
use ui_actions::{Action, ExplorePageAction};
use ui_controls::KeyHint;
use ui_events::{
    ExplorePageStart, ExplorePosted, ExploreProgress, ExploreRestored, ExploreStartBlock,
    ExploreStartStep,
};

use super::rows;
use crate::flow::{Content, ConversationLayout};
use crate::{ExploreComponent, Progress};

struct Pane {
    bus: ComponentEventBus<Action>,
    target: component_core::ComponentTarget,
}

impl Pane {
    fn starting() -> Self {
        let mut bus = ComponentEventBus::<Action>::new();
        let target = bus.mount(|events| {
            ExploreComponent::with_keymap(events, comment_editor::KeymapSetting::default())
        });
        bus.publish(ExploreRestored {
            implementations: Vec::new(),
            result: Ok(None),
            view: None,
            historical: false,
            storage_error: None,
            progress: ExploreProgress::Ready,
            turn_paths: std::collections::BTreeMap::new(),
        })
        .unwrap();
        Self { bus, target }
    }

    fn component(&mut self) -> &mut ExploreComponent {
        self.bus.get_mut::<ExploreComponent>(self.target).unwrap()
    }

    fn press(&mut self, key: char) -> Vec<Action> {
        self.bus
            .dispatch_input(
                &component_core::EventEnvelope::new(ui_shortcuts::Key::Char(key)),
                self.target,
            )
            .unwrap()
            .into_results()
            .into_iter()
            .flat_map(component_core::DispatchResult::into_actions)
            .collect()
    }

    fn start_from_page(&mut self) -> TurnRequest {
        self.bus.publish(ExplorePageStart(Ok(()))).unwrap();
        let comparison = Arc::new(Comparison {
            checkpoint: ReviewCheckpoint::new("review", "checkpoint"),
            repository_root: "/tmp".into(),
            files: vec![],
            diffs: vec![],
            context: vec![],
            manifest: vec![],
            sources: vec![],
            base: None,
        });
        let mut exploration = Exploration::new(comparison);
        let mut round = ExploreRound::new(exploration.clone());
        let kickoff = exploration.request(None, None).unwrap();
        round.post(&kickoff).unwrap();
        round.revision = 1;
        self.bus
            .publish(ExplorePosted {
                request: kickoff.clone(),
                result: Ok(Arc::new(round)),
            })
            .unwrap();
        kickoff
    }

    fn block(&mut self, block: Option<StartBlock>) {
        self.bus.publish(ExploreStartBlock(block)).unwrap();
    }

    fn layout(&mut self) -> ConversationLayout {
        let mut layout = ConversationLayout::new(Rect::new(0, 0, 120, 40));
        self.component()
            .status_controls(&mut layout, ui_theme::Theme::default().palette);
        layout
    }

    fn controls(&mut self) -> Vec<(String, bool)> {
        self.layout()
            .items
            .iter()
            .flat_map(|item| match &item.content {
                Content::Controls(buttons) => buttons
                    .iter()
                    .map(|button| (button.text.trim().to_owned(), button.control.is_some()))
                    .collect(),
                _ => Vec::new(),
            })
            .collect()
    }
}

fn open_page() -> Vec<Action> {
    vec![Action::ExplorePage(ExplorePageAction::Open(
        PageScreen::Current,
    ))]
}

fn past_rounds() -> Vec<Action> {
    vec![Action::ExplorePage(ExplorePageAction::Open(
        PageScreen::PastRounds,
    ))]
}

#[test]
fn whose_change_shows_as_radio_buttons_and_emits_the_chosen_author() {
    let mut pane = Pane::starting();
    assert_eq!(
        pane.controls(),
        [
            ("Whose change:".to_owned(), false),
            ("● Mine".to_owned(), true),
            ("○ Others".to_owned(), true),
            ("Open the Explore page".to_owned(), true),
            ("Past rounds on the Explore page".to_owned(), true),
        ]
    );

    assert_eq!(
        pane.press('a'),
        [Action::Explore(Command::SetAuthor(ChangeAuthor::Other))]
    );
    assert_eq!(
        pane.controls()[..3],
        [
            ("Whose change:".to_owned(), false),
            ("○ Mine".to_owned(), true),
            ("● Others".to_owned(), true),
        ]
    );

    assert_eq!(
        pane.press('a'),
        [Action::Explore(Command::SetAuthor(ChangeAuthor::Reviewer))]
    );
    assert_eq!(
        pane.controls()[..3],
        [
            ("Whose change:".to_owned(), false),
            ("● Mine".to_owned(), true),
            ("○ Others".to_owned(), true),
        ]
    );
}

#[test]
fn start_and_start_in_the_pane_keys_do_nothing_on_the_start_screen() {
    let mut pane = Pane::starting();

    assert_eq!(pane.press('s'), []);
    assert_eq!(pane.press('p'), []);
    assert!(pane.component().exploration.is_none());
    assert!(pane.component().progress == Progress::Ready);
}

#[test]
fn open_page_key_opens_the_explore_page_from_the_start_screen() {
    let mut pane = Pane::starting();

    assert_eq!(pane.press('o'), open_page());
    assert_eq!(
        pane.component().footer_hints(),
        [
            KeyHint::new("a", "whose change"),
            KeyHint::new("o", "open the page"),
            KeyHint::new("H", "past rounds"),
        ]
    );
}

#[test]
fn a_page_start_shows_each_step_it_waits_for_until_the_kickoff_is_posted() {
    let mut pane = Pane::starting();
    pane.bus.publish(ExplorePageStart(Ok(()))).unwrap();

    pane.bus
        .publish(ExploreStartStep("Waiting for the agent…".into()))
        .unwrap();
    assert_eq!(pane.component().status, "Waiting for the agent…");

    pane.start_from_page();
    pane.bus
        .publish(ExploreStartStep("Too late".into()))
        .unwrap();
    assert_ne!(pane.component().status, "Too late");
}

#[test]
fn stop_waiting_ends_a_start_on_the_page_s_screen_of_the_pane() {
    let mut pane = Pane::starting();
    pane.bus.publish(ExplorePageStart(Ok(()))).unwrap();
    assert!(pane.component().shows_page_round());

    let stopped = pane.press('c');

    assert_eq!(
        stopped,
        [Action::Explore(Command::Cancel)],
        "the key asks the session to stop"
    );
    assert!(pane.component().progress == Progress::Ready);
}

#[test]
fn with_nothing_left_to_review_the_start_screen_explains_why_and_keeps_page_links() {
    let mut pane = Pane::starting();

    pane.block(Some(StartBlock::NothingToReview));

    let layout = pane.layout();
    assert!(
        rows(&layout).contains(&StartBlock::NothingToReview.reason().to_owned()),
        "{:?}",
        rows(&layout)
    );
    assert_eq!(pane.press('o'), open_page());
    assert_eq!(pane.press('H'), past_rounds());
}

#[test]
fn past_rounds_opens_the_page_on_them_without_starting_a_round() {
    let mut pane = Pane::starting();

    assert_eq!(pane.press('H'), past_rounds());

    let component = pane.component();
    assert!(component.exploration.is_none());
    assert!(component.progress == Progress::Ready);
}

#[test]
fn past_rounds_does_nothing_once_a_round_runs() {
    let mut pane = Pane::starting();
    pane.start_from_page();

    assert!(
        !pane
            .controls()
            .iter()
            .any(|(label, _)| label.starts_with("Past rounds"))
    );
    assert_eq!(pane.press('H'), []);
}
