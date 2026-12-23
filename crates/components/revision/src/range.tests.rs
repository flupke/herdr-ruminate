use component_core::{ComponentEventBus, ComponentTarget, EventEnvelope};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use review_repository::repository::{ChangeId, CommitRange, RevisionHistoryLine, SnapshotId};
use review_types::ReviewUnit;
use ui_actions::{Action, RepositoryAction};
use ui_events::{
    CurrentReviewLocationChanged, PointerInput, PointerInputKind, PointerPosition, ReviewLocation,
    RevisionHistoryLoadId, RevisionHistoryLoaded, ViewportChanged,
};
use ui_shortcuts::Key;
use ui_theme::Theme;

use crate::RevisionComponent;

const WIDTH: u16 = 80;
const HEIGHT: u16 = 12;

struct Selector {
    bus: ComponentEventBus<Action>,
    target: ComponentTarget,
}

fn commit(id: &str, parents: &[&str]) -> RevisionHistoryLine {
    RevisionHistoryLine {
        text: format!("○  {id} title"),
        plain_text: format!("○  {id} title"),
        graph_end: Some("○  ".len()),
        short_change_id: Some(id.to_owned()),
        change_id: Some(ChangeId::from(id.to_owned())),
        commit_id: Some(SnapshotId::from(format!("commit-{id}"))),
        is_current: false,
        is_immutable: false,
        parents: parents
            .iter()
            .map(|parent| SnapshotId::from(format!("commit-{parent}")))
            .collect(),
        refs: Vec::new(),
    }
}

fn graph_line() -> RevisionHistoryLine {
    RevisionHistoryLine {
        text: "├─╯".to_owned(),
        plain_text: "├─╯".to_owned(),
        graph_end: None,
        short_change_id: None,
        change_id: None,
        commit_id: None,
        parents: Vec::new(),
        ..commit("graph", &[])
    }
}

impl Selector {
    fn new(lines: Vec<RevisionHistoryLine>) -> Self {
        let mut bus = ComponentEventBus::new();
        let target = bus.mount(|events| RevisionComponent::new(events, Theme::default().palette));
        bus.publish(ViewportChanged {
            width: WIDTH,
            height: HEIGHT,
        })
        .unwrap();
        bus.publish(CurrentReviewLocationChanged {
            location: Some(ReviewLocation::Revision {
                review_unit: ReviewUnit::from("before".to_owned()),
            }),
        })
        .unwrap();
        let mut selector = Self { bus, target };
        selector.press("vv");
        selector
            .bus
            .publish(RevisionHistoryLoaded {
                load_id: RevisionHistoryLoadId::new(0),
                result: Ok(lines),
            })
            .unwrap();
        selector.screen();
        selector
    }

    fn on_a_line() -> Self {
        Self::new(vec![
            commit("d", &["c"]),
            commit("c", &["b"]),
            commit("side", &["a"]),
            commit("b", &["a"]),
            graph_line(),
            commit("a", &["root"]),
        ])
    }

    fn press(&mut self, keys: &str) -> Vec<Action> {
        keys.chars()
            .flat_map(|key| self.key(Key::Char(key)))
            .collect()
    }

    fn key(&mut self, key: Key) -> Vec<Action> {
        self.bus
            .dispatch_global_input(&EventEnvelope::new(key))
            .unwrap()
            .into_results()
            .into_iter()
            .flat_map(component_core::DispatchResult::into_actions)
            .collect()
    }

    fn screen(&self) -> Vec<String> {
        let component = self.bus.get::<RevisionComponent>(self.target).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(WIDTH, HEIGHT)).unwrap();
        terminal
            .draw(|frame| component.render(frame.area(), frame.buffer_mut()))
            .unwrap();
        terminal
            .backend()
            .to_string()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn row_of(&self, text: &str) -> u16 {
        let row = self.screen().iter().position(|row| row.contains(text));
        u16::try_from(row.unwrap_or_else(|| panic!("no row shows {text}"))).unwrap()
    }

    fn marked(&self) -> Vec<String> {
        self.screen()
            .iter()
            .filter_map(|row| {
                let (before, title) = row.split_once(" title")?.0.rsplit_once(' ')?;
                (before.contains('●') || before.matches('│').count() > 1).then(|| title.to_owned())
            })
            .collect()
    }

    fn footer(&self) -> String {
        let screen = self.screen();
        screen
            .iter()
            .find(|row| row.contains('╰'))
            .cloned()
            .unwrap()
    }

    fn pointer(&mut self, kind: PointerInputKind, row: u16) {
        self.bus
            .dispatch_hovered_input(
                &EventEnvelope::new(PointerInput {
                    kind,
                    position: Some(PointerPosition {
                        terminal_column: WIDTH / 2,
                        terminal_row: row,
                        component_column: 0,
                        component_row: 0,
                    }),
                }),
                self.target,
            )
            .unwrap();
        self.screen();
    }
}

fn review(first: &str, last: &str) -> Vec<Action> {
    vec![Action::Repository(RepositoryAction::ReviewCommits(
        CommitRange {
            first: ChangeId::from(first.to_owned()),
            last: ChangeId::from(last.to_owned()),
        },
    ))]
}

fn edit(change: &str) -> Vec<Action> {
    vec![Action::Repository(RepositoryAction::EditRevision {
        change_id: ChangeId::from(change.to_owned()),
    })]
}

#[test]
fn space_marks_two_ends_and_enter_reviews_the_commits_of_their_line() {
    let mut selector = Selector::on_a_line();
    selector.press("j ");
    assert_eq!(selector.marked(), ["c"]);

    selector.press("jjj ");

    assert_eq!(selector.marked(), ["c", "b", "a"]);
    assert!(selector.footer().contains("review 3 commits"));
    assert_eq!(selector.key(Key::Enter), review("a", "c"));
}

#[test]
fn ends_marked_from_the_oldest_give_the_same_range() {
    let mut selector = Selector::on_a_line();
    selector.press("jjjj kkk ");
    assert_eq!(selector.key(Key::Enter), review("a", "c"));
}

#[test]
fn space_on_a_marked_end_unmarks_it_and_a_third_end_starts_over() {
    let mut selector = Selector::on_a_line();
    selector.press(" j ");
    assert_eq!(selector.marked(), ["d", "c"]);

    selector.press(" ");
    assert_eq!(selector.marked(), ["d"]);

    selector.press(" jjj ");
    assert_eq!(selector.marked(), ["a"]);
    assert_eq!(selector.key(Key::Enter), edit("a"));
}

#[test]
fn ends_on_two_lines_say_so_and_open_nothing() {
    let mut selector = Selector::on_a_line();
    selector.press(" jj ");

    assert!(
        selector.footer().contains("not on one line"),
        "{}",
        selector.footer()
    );
    assert_eq!(selector.key(Key::Enter), []);
    assert_eq!(selector.marked(), ["d", "side"]);
}

#[test]
fn a_range_with_a_merge_is_refused() {
    let mut selector = Selector::new(vec![
        commit("top", &["merge"]),
        commit("merge", &["a", "side"]),
        commit("a", &["root"]),
    ]);
    selector.press(" jj ");
    assert!(selector.footer().contains("merge"), "{}", selector.footer());
    assert_eq!(selector.key(Key::Enter), []);
}

#[test]
fn dragging_over_rows_marks_the_range_from_the_pressed_row() {
    let mut selector = Selector::on_a_line();
    let (from, over_graph, to) = (
        selector.row_of("d title"),
        selector.row_of("├─╯"),
        selector.row_of("a title"),
    );
    selector.pointer(PointerInputKind::Click, from);
    assert_eq!(selector.marked(), [""; 0]);
    selector.pointer(PointerInputKind::Drag, over_graph);
    selector.pointer(PointerInputKind::Drag, to);
    selector.pointer(PointerInputKind::Release, to);
    assert_eq!(selector.marked(), ["d", "c", "b", "a"]);

    selector.pointer(PointerInputKind::Drag, from);
    assert_eq!(selector.key(Key::Enter), review("a", "d"));
}

#[test]
fn a_click_selects_a_commit_and_forgets_the_range() {
    let mut selector = Selector::on_a_line();
    selector.press(" j ");
    let row = selector.row_of("b title");
    selector.pointer(PointerInputKind::Click, row);
    selector.pointer(PointerInputKind::Release, row);
    assert_eq!(selector.marked(), [""; 0]);
    assert_eq!(selector.key(Key::Enter), edit("b"));
}

#[test]
fn a_drag_follows_the_rows_of_a_scrolled_history_past_the_edge() {
    let names = (0..30)
        .map(|index| format!("c{index:02}"))
        .collect::<Vec<_>>();
    let mut selector = Selector::new(
        names
            .iter()
            .enumerate()
            .map(|(index, name)| commit(name, &[names.get(index + 1).map_or("root", |name| name)]))
            .collect(),
    );
    selector.press(&"j".repeat(20));
    let row = selector.row_of("c15 title");
    selector.pointer(PointerInputKind::Click, row);
    assert_eq!(selector.row_of("c15 title"), row);
    for _ in 0..8 {
        selector.pointer(PointerInputKind::Drag, 0);
    }
    for _ in 0..20 {
        selector.pointer(PointerInputKind::Drag, HEIGHT - 1);
    }

    let Action::Repository(RepositoryAction::ReviewCommits(range)) =
        selector.key(Key::Enter).remove(0)
    else {
        panic!("a drag marks a range");
    };
    assert_eq!(range.last.as_str(), "c15");
    assert!(range.first.as_str() > "c15", "{:?}", range.first);
}

#[test]
fn space_types_in_the_filter() {
    let mut selector = Selector::on_a_line();
    selector.press("/a t");
    assert!(selector.screen().iter().any(|row| row.contains("/a t")));
    assert_eq!(selector.marked(), [""; 0]);
    assert_eq!(selector.key(Key::Enter), edit("a"));
}
