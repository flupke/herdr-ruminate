use component_core::ComponentEventBus;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use review_repository::repository::DiffStatistics;
use review_state::{ReviewProgress, ReviewState};
use ui_actions::Action;
use ui_events::{FilesOverviewChanged, RepositoryChanged, SearchStatusChanged};
use ui_theme::Theme;

use super::StatusComponent;

#[test]
fn external_events_change_visible_header_output() {
    let mut bus = ComponentEventBus::<Action>::new();
    let target = bus.mount(StatusComponent::new);
    bus.publish(RepositoryChanged {
        review_checkpoint: review_source::ReviewCheckpoint::new("change", "snapshot"),
        files: Vec::new(),
        metadata: ui_events::RepositoryMetadata {
            display_id: "\x1b[31mab\x1b[90mcd1234\x1b[0m".to_owned(),
            group: Vec::new(),

            description: "Component migration\nbody".to_owned(),
            issues: Vec::new(),
        },
    })
    .unwrap();
    let lines = |lines_added| DiffStatistics {
        lines_added,
        lines_removed: 0,
    };
    let progress: ReviewProgress = [
        (lines(2), &ReviewState::unreviewed(lines(2), None)),
        (lines(1), &ReviewState::reviewed()),
    ]
    .into_iter()
    .collect();
    bus.publish(FilesOverviewChanged {
        progress,
        lines_added: 12,
        lines_removed: 3,
    })
    .unwrap();
    let mut buffer = Buffer::empty(Rect::new(0, 0, 80, 1));
    bus.get::<StatusComponent>(target).unwrap().render_header(
        buffer.area,
        &mut buffer,
        Theme::default().palette,
    );
    let rendered = buffer
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect::<String>();
    let palette = Theme::default().palette;
    assert!(rendered.starts_with(" abcd1234  Component migration"));
    assert_eq!(buffer[(1, 0)].fg, ratatui::style::Color::Red);
    assert_eq!(buffer[(3, 0)].fg, ratatui::style::Color::DarkGray);
    assert_eq!(buffer[(11, 0)].fg, palette.text);
    assert!(buffer[(11, 0)].modifier.contains(Modifier::BOLD));
    assert!(rendered.ends_with("+12 -3  ━━━━━━━━━━━━ 33% reviewed "));
    let bar = u16::try_from(rendered.chars().count() - 26).unwrap();
    assert_eq!(buffer[(bar + 3, 0)].fg, palette.insertion);
    assert_eq!(buffer[(bar + 4, 0)].fg, palette.border);
}

#[test]
fn active_search_replaces_the_output_status_with_match_position() {
    let mut bus = ComponentEventBus::<Action>::new();
    let target = bus.mount(StatusComponent::new);
    bus.publish(SearchStatusChanged {
        query: Some("needle".to_owned()),
        current_match: 2,
        total_matches: 5,
    })
    .unwrap();
    let mut buffer = Buffer::empty(Rect::new(0, 0, 80, 1));
    bus.get::<StatusComponent>(target).unwrap().render_footer(
        buffer.area,
        &mut buffer,
        Theme::default().palette,
        &[],
    );
    let rendered = buffer
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect::<String>();
    assert!(rendered.starts_with("/needle"));
    assert!(rendered.ends_with("[2/5]"));
    assert!(!rendered.contains("Output:"));
    assert!(!rendered.contains("open"));
    assert!(!rendered.contains("new replies"));
    assert!(!rendered.contains("waiting"));
}

#[test]
fn long_subject_leaves_revision_id_and_statistics_visible() {
    let mut bus = ComponentEventBus::<Action>::new();
    let target = bus.mount(StatusComponent::new);
    bus.publish(RepositoryChanged {
        review_checkpoint: review_source::ReviewCheckpoint::new("change", "snapshot"),
        files: Vec::new(),
        metadata: ui_events::RepositoryMetadata {
            display_id: "abcd1234".to_owned(),
            group: Vec::new(),

            description: "A long subject repeated many times ".repeat(10),
            issues: Vec::new(),
        },
    })
    .unwrap();
    let mut buffer = Buffer::empty(Rect::new(0, 0, 40, 1));
    bus.get::<StatusComponent>(target).unwrap().render_header(
        buffer.area,
        &mut buffer,
        Theme::default().palette,
    );
    let rendered = buffer
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect::<String>();
    assert!(rendered.starts_with(" abcd1234  A long"));
    assert!(rendered.ends_with("+0 -0  0% reviewed "));
}

fn footer(
    bus: &ComponentEventBus<Action>,
    target: component_core::ComponentTarget,
    width: u16,
) -> String {
    footer_with(bus, target, width, &[])
}

fn footer_with(
    bus: &ComponentEventBus<Action>,
    target: component_core::ComponentTarget,
    width: u16,
    hints: &[ui_controls::KeyHint],
) -> String {
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, 1));
    bus.get::<StatusComponent>(target).unwrap().render_footer(
        buffer.area,
        &mut buffer,
        Theme::default().palette,
        hints,
    );
    buffer
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect::<String>()
}

#[test]
fn the_footer_points_to_help_with_its_key_in_the_accent() {
    let mut bus = ComponentEventBus::<Action>::new();
    let target = bus.mount(StatusComponent::new);
    let palette = Theme::default().palette;
    let mut buffer = Buffer::empty(Rect::new(0, 0, 40, 1));
    bus.get::<StatusComponent>(target).unwrap().render_footer(
        buffer.area,
        &mut buffer,
        palette,
        &[],
    );

    assert_eq!(footer(&bus, target, 40).trim_end(), "? help");
    assert_eq!(buffer[(0, 0)].fg, palette.focus);
    assert_eq!(buffer[(2, 0)].fg, palette.dim);
}

#[test]
fn the_footer_shows_the_keys_of_the_open_pane_before_help_and_leaves_out_those_that_do_not_fit() {
    let mut bus = ComponentEventBus::<Action>::new();
    let target = bus.mount(StatusComponent::new);
    let hints = [
        ui_controls::KeyHint::new("s", "start"),
        ui_controls::KeyHint::new("p", "in the pane"),
    ];

    assert_eq!(
        footer_with(&bus, target, 40, &hints).trim_end(),
        "s start  p in the pane  ? help"
    );
    assert_eq!(
        footer_with(&bus, target, 20, &hints).trim_end(),
        "s start  ? help",
        "the help key stays"
    );
    assert_eq!(footer_with(&bus, target, 8, &hints).trim_end(), "? help");
}

fn issue(id: &str) -> linear_issues::LinearIssue {
    linear_issues::LinearIssue {
        id: id.to_owned(),
        url: format!("https://linear.app/acme/issue/{id}"),
    }
}

fn header_with_issues(title: &str, issues: &[&str], width: u16) -> (String, Buffer) {
    let mut bus = ComponentEventBus::<Action>::new();
    let target = bus.mount(StatusComponent::new);
    bus.publish(RepositoryChanged {
        review_checkpoint: review_source::ReviewCheckpoint::new("change", "snapshot"),
        files: Vec::new(),
        metadata: ui_events::RepositoryMetadata {
            display_id: "abcd1234".to_owned(),
            group: Vec::new(),

            description: title.to_owned(),
            issues: issues.iter().map(|id| issue(id)).collect(),
        },
    })
    .unwrap();
    let mut buffer = Buffer::empty(Rect::new(0, 0, width, 1));
    bus.get::<StatusComponent>(target).unwrap().render_header(
        buffer.area,
        &mut buffer,
        Theme::default().palette,
    );
    let rendered = buffer
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect::<String>();
    (rendered, buffer)
}

#[test]
fn the_issues_show_as_links_before_the_summary_and_the_title_gives_way() {
    let (rendered, buffer) = header_with_issues(
        &"A long subject repeated many times ".repeat(4),
        &["ENG-12", "OPS-3"],
        90,
    );

    let summary = "+0 -0  ━━━━━━━━━━━━ 0% reviewed ";
    assert!(
        rendered.ends_with(&format!("  ENG-12  OPS-3  {summary}")),
        "{rendered:?}"
    );
    let issue = u16::try_from(rendered.chars().count() - summary.chars().count() - 15).unwrap();
    assert_eq!(
        &rendered[usize::from(issue)..usize::from(issue) + 6],
        "ENG-12"
    );
    let palette = Theme::default().palette;
    assert_eq!(buffer[(issue, 0)].fg, palette.focus);
    assert!(buffer[(issue, 0)].modifier.contains(Modifier::UNDERLINED));
    assert!(
        !buffer[(issue - 1, 0)]
            .modifier
            .contains(Modifier::UNDERLINED)
    );
    assert!(rendered.starts_with(" abcd1234  A long subject"));
}

#[test]
fn a_narrow_header_leaves_out_the_issues_that_would_crowd_the_title_from_the_last() {
    let title = "A long subject repeated many times ".repeat(4);

    let (rendered, _) = header_with_issues(&title, &["ENG-12", "OPS-3"], 64);
    assert!(rendered.contains("  ENG-12  +0 -0"), "{rendered:?}");
    assert!(!rendered.contains("OPS-3"), "{rendered:?}");

    let (rendered, _) = header_with_issues(&title, &["ENG-12", "OPS-3"], 50);
    assert!(!rendered.contains("ENG-12"), "{rendered:?}");
    assert!(rendered.starts_with(" abcd1234  A long subject"));
}

#[test]
fn a_short_title_leaves_the_issues_more_room() {
    let (rendered, _) = header_with_issues("Fix", &["ENG-12", "OPS-3"], 50);

    assert!(
        rendered.starts_with(" abcd1234  Fix  ENG-12  OPS-3  +0 -0"),
        "{rendered:?}"
    );
}
