use super::*;
use crate::ExplorePageAction;
use review_explore_page_opening::PageNotOpened;

const PAGE: &str = "http://100.64.0.1:8790/?token=0123456789abcdef0123456789abcdef";

fn opens_page(actions: &[Action]) -> bool {
    actions.contains(&Action::ExplorePage(ExplorePageAction::Open(
        review_explore_page_opening::PageScreen::Current,
    )))
}

#[test]
fn opening_the_explore_page_works_by_key_and_button_on_the_start_screen() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);
    assert!(opens_page(
        &fixture.app.update(UserInput::Key(Key::Char('o')))
    ));
    assert!(opens_page(
        &fixture.click_actions(" Open the Explore page ")
    ));
}

#[test]
fn the_footer_of_the_start_screen_shows_whose_change_open_page_and_past_rounds() {
    let mut fixture = ExploreUi::start_screen(BASE, POLICY);

    let footer = fixture.footer();
    for key in ["a whose change", "o open the page", "H past rounds"] {
        assert!(footer.contains(key), "{key:?} missing from {footer:?}");
    }
    assert!(!footer.contains("s start"), "{footer:?}");
    assert!(!footer.contains("p in the pane"), "{footer:?}");
    assert!(footer.contains("? help"));

    fixture
        .app
        .publish(ReviewNavigationChanged(ReviewNavigation::Files));
    assert_eq!(
        fixture.footer().trim_end(),
        "? help",
        "Files has no Explore keys"
    );

    fixture
        .app
        .publish(ReviewNavigationChanged(ReviewNavigation::Explore));
    fixture.start_round_on_page();
    fixture.app.update(UserInput::Key(Key::Char('i')));
    assert_eq!(
        fixture.footer().trim_end(),
        "? help",
        "a round in the pane has no start keys"
    );
}

#[test]
fn a_page_the_browser_could_not_open_shows_why_and_its_address_until_opened_again() {
    const REASON: &str = "xdg-open failed (exit status: 3)";
    let (mut fixture, request) = ExploreUi::started_on_page(BASE, POLICY);

    fixture
        .app
        .publish(ui_events::ExplorePageNotOpened(PageNotOpened {
            url: Some(PAGE.into()),
            reason: REASON.into(),
        }));
    assert!(fixture.text().contains(REASON), "{}", fixture.text());
    assert!(fixture.text().contains(PAGE));

    fixture.respond(&request, 1);
    fixture.app.update(UserInput::MouseScroll {
        column: 0,
        row: 4,
        delta: 500,
    });
    assert!(fixture.text().contains(REASON), "the round still shows it");
    assert!(fixture.text().contains(PAGE));

    fixture.app.update(UserInput::Key(Key::Char('o')));
    assert!(!fixture.text().contains(REASON), "opening again forgets it");
}

#[test]
fn a_click_on_the_address_of_a_page_the_browser_could_not_open_copies_it() {
    let (mut fixture, _) = ExploreUi::started_on_page(BASE, POLICY);
    fixture
        .app
        .publish(ui_events::ExplorePageNotOpened(PageNotOpened {
            url: Some(PAGE.into()),
            reason: "xdg-open failed (exit status: 3)".into(),
        }));

    assert_eq!(
        fixture.click_actions("http://100.64.0.1:8790"),
        [Action::Terminal(crate::TerminalAction::CopyToClipboard(
            PAGE.into()
        ))]
    );
    assert!(
        fixture.text().contains("Copied the page's address"),
        "{}",
        fixture.text()
    );
}
