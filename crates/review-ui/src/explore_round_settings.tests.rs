use super::*;

#[test]
fn the_pane_offers_no_round_setting() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);

    fixture.app.update(UserInput::Key(Key::Char('W')));
    let text = fixture.text();
    assert!(!text.contains("Explore round settings"), "{text}");
    assert!(!text.to_lowercase().contains("run ahead"), "{text}");
    assert!(!text.contains("Writing style"), "{text}");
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
