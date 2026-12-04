use super::*;
use review_explore::ChangeAuthor;
use review_explore_page_settings::{ExplorePageSetting, ExplorePageSettings};
use ui_events::ExplorePageSettingsLoaded;

fn saved(actions: &[Action]) -> Option<ExplorePageSetting> {
    actions.iter().find_map(|action| match action {
        Action::Settings(SettingsAction::SaveExplorePage(setting)) => Some(*setting),
        _ => None,
    })
}

impl ExploreUi {
    fn press(&mut self, key: Key) -> Vec<Action> {
        self.app.update(UserInput::Key(key))
    }

    fn type_text(&mut self, text: &str) -> Vec<Action> {
        text.chars()
            .flat_map(|character| self.press(Key::Char(character)))
            .collect()
    }
}

#[test]
fn the_start_screen_shows_radio_settings_and_first_port_without_removed_settings() {
    let fixture = ExploreUi::start_screen(BASE, POLICY);

    let text = fixture.text();
    for label in [
        "Whose change:",
        "● Mine",
        "○ Others",
        "First port: 8790",
        "Share over a tunnel:",
        "● Off",
        "○ On",
    ] {
        assert!(text.contains(label), "{label}: {text}");
    }
    let without_intro = text.replace("Start a question-first", "");
    for removed in [
        "Open the page on Start",
        "Serve on the network",
        "Interface:",
        " Start ",
        " Start in the pane ",
    ] {
        assert!(
            !without_intro.contains(removed),
            "{removed} stayed in: {text}"
        );
    }
}

#[test]
fn clicking_whose_change_radio_options_sets_the_author_idempotently() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);

    assert_eq!(fixture.click_actions("● Mine"), []);

    let actions = fixture.click_actions("○ Others");
    assert_eq!(
        actions,
        [Action::Explore(Command::SetAuthor(ChangeAuthor::Other))]
    );
    let text = fixture.text();
    assert!(
        text.contains("○ Mine") && text.contains("● Others"),
        "{text}"
    );

    assert_eq!(fixture.click_actions("● Others"), []);

    let actions = fixture.click_actions("○ Mine");
    assert_eq!(
        actions,
        [Action::Explore(Command::SetAuthor(ChangeAuthor::Reviewer))]
    );
    let text = fixture.text();
    assert!(
        text.contains("● Mine") && text.contains("○ Others"),
        "{text}"
    );
}

#[test]
fn the_start_screen_shows_the_settings_the_reviewer_read_when_it_started() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);
    let mut settings = ExplorePageSettings::default();
    settings.set(ExplorePageSetting::first_port("9100").unwrap());

    fixture.app.publish(ExplorePageSettingsLoaded(settings));

    assert!(fixture.text().contains("First port: 9100"));
}

#[test]
fn a_first_port_that_is_not_a_port_says_why_and_saves_nothing_until_it_is_corrected() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);

    fixture.press(Key::Char('#'));
    fixture.type_text("x");
    let refused = fixture.press(Key::Enter);

    assert_eq!(saved(&refused), None);
    let text = fixture.text();
    assert!(text.contains("8790x"), "the editor keeps the text: {text}");
    assert!(text.contains("from 1 to 65535"), "{text}");
    for _ in 0.."8790x".len() {
        fixture.press(Key::Backspace);
    }
    fixture.type_text("9000");
    let actions = fixture.press(Key::Enter);
    assert_eq!(saved(&actions), Some(ExplorePageSetting::FirstPort(9000)));
    let text = fixture.text();
    assert!(text.contains("First port: 9000"), "{text}");
    assert!(!text.contains("from 1 to 65535"), "{text}");
}

#[test]
fn while_a_setting_is_typed_the_footer_offers_no_start_keys() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);
    assert!(fixture.footer().contains("o open the page"));

    fixture.press(Key::Char('#'));

    assert!(
        !fixture.footer().contains("o open the page"),
        "{}",
        fixture.footer()
    );
    fixture.press(Key::Tab);
    assert!(fixture.footer().contains("o open the page"));
}

#[test]
fn tab_leaves_a_field_without_saving_it() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);

    fixture.press(Key::Char('#'));
    fixture.type_text("1");
    let actions = fixture.press(Key::Tab);

    assert_eq!(saved(&actions), None);
    let text = fixture.text();
    assert!(!text.contains("87901"), "{text}");
    assert!(text.contains("First port: 8790"), "{text}");
    assert_eq!(
        fixture.press(Key::Char('a')),
        [Action::Explore(Command::SetAuthor(ChangeAuthor::Other))],
        "the keys of the start screen work again"
    );
}

#[test]
fn the_settings_saved_since_show_in_place_of_the_ones_the_pane_had() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);
    fixture.press(Key::Char('#'));
    let mut saved_settings = ExplorePageSettings::default();
    saved_settings.network.first_port = 9200;

    fixture
        .app
        .publish(ExplorePageSettingsLoaded(saved_settings));

    let text = fixture.text();
    assert!(text.contains("First port: 9200"), "{text}");
    assert!(
        text.contains("First port · Enter save"),
        "the setting being typed stays: {text}"
    );
}

#[test]
fn a_round_on_the_page_takes_the_keys_of_the_settings() {
    let (mut fixture, _) = ExploreUi::started_on_page(BASE, POLICY);
    assert!(fixture.text().contains("runs on the Explore page"));

    fixture.press(Key::Char('#'));
    let typed = fixture.type_text("io");
    assert!(typed.is_empty(), "typing opens nothing: {typed:?}");
    assert!(fixture.text().contains("First port · Enter save"));
}

#[test]
fn another_control_leaves_the_setting_being_typed_unsaved() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);
    fixture.press(Key::Char('#'));
    fixture.type_text("1");

    let actions = fixture.click_actions(" Open the Explore page ");

    assert_eq!(saved(&actions), None);
    assert!(!fixture.text().contains("First port · Enter save"));
}
