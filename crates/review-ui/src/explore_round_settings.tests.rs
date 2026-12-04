use super::*;
use review_explore_round_settings::{ExploreRoundSettings, WritingStyle};
use ui_events::ExploreRoundSettingsLoaded;

fn saved(actions: &[Action]) -> Option<WritingStyle> {
    actions.iter().find_map(|action| match action {
        Action::Settings(SettingsAction::SaveExploreWritingStyle(writing)) => Some(*writing),
        _ => None,
    })
}

fn start_in_pane(fixture: &mut ExploreUi) -> TurnRequest {
    fixture.app.update(UserInput::Key(Key::Char('p')));
    let captured = fixture.app.publish(ExploreCaptured {
        result: Ok(fixture.comparison.clone()),
    });
    ExploreUi::request(captured)
}

#[test]
fn the_next_round_is_written_in_simplified_technical_english_by_default() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);

    let text = fixture.text();
    assert!(
        text.contains("Writing style of the next round: Simplified Technical English"),
        "{text}"
    );
    assert_eq!(
        start_in_pane(&mut fixture).writing,
        WritingStyle::SimplifiedTechnicalEnglish
    );
}

#[test]
fn the_writing_style_key_saves_the_next_style_and_the_next_round_takes_it() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);

    let actions = fixture.app.update(UserInput::Key(Key::Char('W')));

    assert_eq!(saved(&actions), Some(WritingStyle::Concise));
    assert!(
        fixture
            .text()
            .contains("Writing style of the next round: concise")
    );
    assert_eq!(start_in_pane(&mut fixture).writing, WritingStyle::Concise);
}

#[test]
fn the_pane_shows_the_writing_style_as_saved() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);

    fixture
        .app
        .publish(ExploreRoundSettingsLoaded(ExploreRoundSettings {
            writing: WritingStyle::Plain,
        }));
    let actions = fixture.click_actions(" Writing style of the next round: plain ");

    assert_eq!(
        saved(&actions),
        Some(WritingStyle::SimplifiedTechnicalEnglish)
    );
}

#[test]
fn the_pane_offers_no_setting_that_turns_run_ahead_off() {
    let fixture = ExploreUi::start_screen(BASE, POLICY);

    let text = fixture.text();
    assert!(text.contains("Explore round settings:"), "{text}");
    assert!(!text.to_lowercase().contains("run ahead"), "{text}");
}

#[test]
fn the_round_settings_say_why_run_ahead_is_not_available_for_the_agent_until_it_is() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);
    let why = "the Codex agent runs without the app-server daemon (--no-daemon)";

    fixture
        .app
        .publish(ui_events::ExploreRunAheadUnavailable(Some(why.into())));
    let text = fixture.text();
    assert!(
        text.contains("Run-ahead is not available for this agent: the Codex agent runs"),
        "{text}"
    );

    fixture
        .app
        .publish(ui_events::ExploreRunAheadUnavailable(None));
    let text = fixture.text();
    assert!(!text.contains("not available"), "{text}");
}
