use std::sync::Arc;

use component_core::ComponentEventBus;
use ratatui::layout::Rect;
use review_explore::{ChangeAuthor, Comparison, StartBlock, TurnRequest};
use review_explore_page_opening::PageScreen;
use review_source::ReviewCheckpoint;
use ui_actions::{Action, ExplorePageAction};
use ui_controls::KeyHint;
use ui_events::{
    ExploreCaptured, ExplorePosted, ExploreProgress, ExploreRestored, ExploreStartBlock,
    ExploreStartStep,
};

use super::rows;
use crate::flow::{Content, ConversationLayout};
use crate::start::StartButton;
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

    fn capture(&mut self) -> TurnRequest {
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
        let actions = self
            .bus
            .publish(ExploreCaptured {
                result: Ok(comparison),
            })
            .unwrap()
            .into_iter()
            .flat_map(component_core::DispatchResult::into_actions)
            .collect::<Vec<_>>();
        let Some(Action::Explore(review_explore::Command::Turn(kickoff))) = actions.first() else {
            panic!("the pane sends its kickoff: {actions:?}");
        };
        (**kickoff).clone()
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

    fn buttons(&mut self) -> Vec<(String, bool)> {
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

fn labels(active: bool) -> Vec<(String, bool)> {
    active
        .then(|| ("Whose change: mine".to_owned(), true))
        .into_iter()
        .chain(
            StartButton::ALL
                .iter()
                .map(|button| (button.label.to_owned(), active)),
        )
        .chain([("Past rounds on the Explore page".to_owned(), true)])
        .collect()
}

fn past_rounds() -> Vec<Action> {
    vec![Action::ExplorePage(ExplorePageAction::Open(
        PageScreen::PastRounds,
    ))]
}

#[test]
fn a_round_on_someone_elses_change_started_in_the_pane_says_so_in_its_kickoff() {
    let mut pane = Pane::starting();
    assert_eq!(pane.buttons()[0], ("Whose change: mine".to_owned(), true));

    pane.press('a');

    assert_eq!(
        pane.buttons()[0],
        (
            "Whose change: someone else's (learn it, then review it for its author)".to_owned(),
            true
        )
    );
    pane.component().start(StartButton::START_IN_PANE.front);
    assert_eq!(pane.capture().author, ChangeAuthor::Other);
}

#[test]
fn the_start_screen_says_what_start_does_to_the_agent() {
    let mut pane = Pane::starting();

    let layout = pane.layout();

    let shown = rows(&layout).join(" ");
    assert!(
        shown.contains("Start replaces the agent beside the pane"),
        "{shown}"
    );
}

#[test]
fn a_start_shows_each_step_it_waits_for_until_the_capture() {
    let mut pane = Pane::starting();
    pane.component().start(StartButton::START_IN_PANE.front);

    pane.bus
        .publish(ExploreStartStep("Waiting for the agent…".into()))
        .unwrap();
    assert_eq!(pane.component().status, "Waiting for the agent…");

    pane.capture();
    pane.bus
        .publish(ExploreStartStep("Too late".into()))
        .unwrap();
    assert_ne!(pane.component().status, "Too late");
}

#[test]
fn stop_waiting_ends_a_start_on_the_page_s_screen_of_the_pane() {
    let mut pane = Pane::starting();
    pane.component().start(StartButton::START.front);
    assert!(pane.component().shows_page_round());

    let stopped = pane.press('c');

    assert_eq!(
        stopped,
        [Action::Explore(review_explore::Command::Cancel)],
        "the key asks the session to stop"
    );
    pane.bus
        .publish(ExploreCaptured {
            result: Err("Stopped.".into()),
        })
        .unwrap();
    assert!(pane.component().progress == Progress::Retryable);
}

#[test]
fn the_whose_change_key_turns_back_to_mine() {
    let mut pane = Pane::starting();

    pane.press('a');
    pane.press('a');

    pane.component().start(StartButton::START_IN_PANE.front);
    assert_eq!(pane.capture().author, ChangeAuthor::Reviewer);
}

#[test]
fn with_nothing_left_to_review_the_starts_are_inactive_and_say_why() {
    let mut pane = Pane::starting();

    pane.block(Some(StartBlock::NothingToReview));

    assert_eq!(pane.buttons(), labels(false));
    let layout = pane.layout();
    assert!(
        rows(&layout).contains(&StartBlock::NothingToReview.reason().to_owned()),
        "{:?}",
        rows(&layout)
    );
    for button in StartButton::ALL {
        assert!(
            pane.component().start(button.front).is_empty(),
            "{} starts nothing",
            button.label
        );
    }
    assert_eq!(
        pane.component().footer_hints(),
        [KeyHint::new("H", "past rounds")],
        "the footer shows no key that does nothing"
    );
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
fn with_nothing_left_to_review_past_rounds_still_opens_the_page_on_them() {
    let mut pane = Pane::starting();
    pane.block(Some(StartBlock::NothingToReview));

    assert_eq!(pane.press('H'), past_rounds());
}

#[test]
fn after_a_start_that_failed_past_rounds_still_opens_the_page_on_them() {
    let mut pane = Pane::starting();
    pane.component().start(StartButton::START_IN_PANE.front);
    pane.bus
        .publish(ExploreCaptured {
            result: Err("Repository comparison is not ready; retry Start".into()),
        })
        .unwrap();

    assert_eq!(
        pane.component().footer_hints(),
        [KeyHint::new("H", "past rounds")]
    );
    assert_eq!(pane.press('H'), past_rounds());
}

#[test]
fn past_rounds_does_nothing_once_a_round_runs() {
    let mut pane = Pane::starting();
    pane.component().start(StartButton::START_IN_PANE.front);
    pane.capture();

    assert!(
        !pane
            .buttons()
            .iter()
            .any(|(label, _)| label.starts_with("Past rounds"))
    );
    assert_eq!(pane.press('H'), []);
}

#[test]
fn a_start_that_failed_offers_the_inactive_starts_in_place_of_retry_once_nothing_is_left() {
    let mut pane = Pane::starting();
    pane.component().start(StartButton::START_IN_PANE.front);
    pane.bus
        .publish(ExploreCaptured {
            result: Err("Repository comparison is not ready; retry Start".into()),
        })
        .unwrap();
    assert_eq!(
        pane.buttons(),
        [
            ("Retry".to_owned(), true),
            ("Past rounds on the Explore page".to_owned(), true)
        ]
    );

    pane.block(Some(StartBlock::NothingToReview));

    assert_eq!(pane.buttons(), labels(false));
    assert!(rows(&pane.layout()).contains(&StartBlock::NothingToReview.reason().to_owned()));
}

#[test]
fn once_a_line_is_unreviewed_the_starts_are_active_again() {
    let mut pane = Pane::starting();
    pane.block(Some(StartBlock::NothingToReview));
    pane.press('a');

    pane.block(None);

    assert_eq!(pane.buttons(), labels(true));
    assert!(!rows(&pane.layout()).contains(&StartBlock::NothingToReview.reason().to_owned()));
    assert!(!pane.component().footer_hints().is_empty());
    assert!(
        !pane
            .component()
            .start(StartButton::START_IN_PANE.front)
            .is_empty()
    );
}

#[test]
fn a_kickoff_with_nothing_left_to_review_returns_the_pane_to_its_start_screen() {
    let mut pane = Pane::starting();
    pane.component().start(StartButton::START_IN_PANE.front);
    let kickoff = pane.capture();
    assert_eq!(
        kickoff.instance,
        pane.component().exploration.as_ref().unwrap().instance
    );

    pane.block(Some(StartBlock::NothingToReview));
    pane.bus
        .publish(ExplorePosted {
            request: kickoff,
            result: Err(StartBlock::NothingToReview.reason().into()),
        })
        .unwrap();

    let component = pane.component();
    assert!(component.exploration.is_none());
    assert!(component.progress == Progress::Ready);
    assert!(
        component.status.contains("could not start"),
        "{}",
        component.status
    );
    assert_eq!(pane.buttons(), labels(false));
    assert!(
        rows(&pane.layout()).contains(&StartBlock::NothingToReview.reason().to_owned()),
        "the line under the start buttons says why"
    );
}

#[test]
fn a_refused_kickoff_keeps_someone_elses_change_for_the_next_start() {
    let mut pane = Pane::starting();
    pane.press('a');
    pane.component().start(StartButton::START_IN_PANE.front);
    let kickoff = pane.capture();

    pane.bus
        .publish(ExplorePosted {
            request: kickoff,
            result: Err("The agent could not take the kickoff".into()),
        })
        .unwrap();

    assert!(pane.component().exploration.is_none());
    pane.component().start(StartButton::START.front);
    assert_eq!(pane.capture().author, ChangeAuthor::Other);
}
