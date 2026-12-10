use super::*;
use crate::ExplorePageAction;

const URL: &str = "http://100.64.0.1:8790/?token=0123456789abcdef0123456789abcdef";
const NEXT_URL: &str = "http://100.64.0.1:8790/?token=fedcba9876543210fedcba9876543210";

impl ExploreUi {
    fn scroll_to_end(&mut self) {
        self.app.update(UserInput::MouseScroll {
            column: 0,
            row: 4,
            delta: 500,
        });
    }

    fn shows_qr_code(&self) -> bool {
        self.text().contains(&"▀".repeat(30))
    }
}

#[test]
fn a_running_round_shows_the_qr_code_and_the_address_of_its_page() {
    let (mut fixture, request) = ExploreUi::new();
    assert!(
        !fixture.shows_qr_code(),
        "the page is not on the network yet"
    );

    fixture.app.publish(ui_events::ExplorePageShared {
        url: URL.into(),
        plain_http: None,
    });
    assert!(fixture.text().contains(URL));
    assert!(fixture.shows_qr_code());

    fixture.respond(&request, 1);
    fixture.scroll_to_end();
    assert!(fixture.text().contains(URL));
    assert!(fixture.shows_qr_code());
}

#[test]
fn the_start_screen_shows_the_address_of_the_page_that_starts_the_next_round() {
    let (mut fixture, _) = ExploreUi::new();
    fixture.app.publish(ui_events::ExplorePageShared {
        url: URL.into(),
        plain_http: None,
    });

    fixture.reset();
    fixture.app.publish(ui_events::ExplorePageShared {
        url: NEXT_URL.into(),
        plain_http: None,
    });

    assert!(fixture.text().contains(NEXT_URL));
    assert!(fixture.shows_qr_code());
    fixture.app.publish(ui_events::ExploreRestored {
        implementations: Vec::new(),
        result: Ok(None),
        view: None,
        historical: false,
        storage_error: None,
        progress: ui_events::ExploreProgress::Ready,
        turn_paths: std::collections::BTreeMap::new(),
    });
    assert!(
        fixture.text().contains(NEXT_URL),
        "a reopened start screen keeps the address"
    );
}

#[test]
fn a_page_that_cannot_be_shared_says_why_in_place_of_the_address() {
    const REASON: &str = "Network is unreachable (os error 101)";
    let (mut fixture, request) = ExploreUi::new();

    fixture
        .app
        .publish(ui_events::ExplorePageNotShared(REASON.into()));
    assert!(fixture.text().contains(REASON), "{}", fixture.text());
    assert!(!fixture.shows_qr_code());
    assert_eq!(
        fixture.click_actions("Retry"),
        [Action::ExplorePage(ExplorePageAction::RetryShare)]
    );

    fixture.respond(&request, 1);
    fixture.scroll_to_end();
    assert!(fixture.text().contains(REASON), "{}", fixture.text());
}

#[test]
fn a_page_on_plain_http_shows_its_address_with_the_reason_and_a_retry() {
    const REASON: &str = "Tailscale gives HTTPS certificates only to root and its operator";
    let (mut fixture, _) = ExploreUi::new();

    fixture.app.publish(ui_events::ExplorePageShared {
        url: URL.into(),
        plain_http: Some(REASON.into()),
    });

    let text = fixture.text();
    assert!(text.contains(URL), "{text}");
    assert!(fixture.shows_qr_code());
    assert!(text.contains(REASON), "{text}");
    assert!(text.contains("desktop notifications"), "{text}");
    assert_eq!(
        fixture.click_actions("Retry"),
        [Action::ExplorePage(ExplorePageAction::RetryShare)]
    );
}

#[test]
fn the_pane_says_it_waits_for_the_certificate_until_the_page_is_shared_over_https() {
    const HTTPS_URL: &str = "https://kawa.tail085fe0.ts.net:8790/?token=0123456789abcdef";
    let (mut fixture, _) = ExploreUi::new();

    fixture
        .app
        .publish(ui_events::ExplorePageAwaitingCertificate);
    assert!(
        fixture.text().contains("HTTPS certificate from Tailscale"),
        "{}",
        fixture.text()
    );
    assert!(!fixture.shows_qr_code());

    fixture.app.publish(ui_events::ExplorePageShared {
        url: HTTPS_URL.into(),
        plain_http: None,
    });
    let text = fixture.text();
    assert!(!text.contains("HTTPS certificate from Tailscale"), "{text}");
    assert!(text.contains(HTTPS_URL), "{text}");
    assert!(!text.contains("Retry"), "{text}");
}

#[test]
fn a_click_on_the_address_or_its_qr_code_copies_the_address() {
    let (mut fixture, _) = ExploreUi::new();
    fixture.app.publish(ui_events::ExplorePageShared {
        url: URL.into(),
        plain_http: None,
    });
    let copy = [Action::Terminal(crate::TerminalAction::CopyToClipboard(
        URL.into(),
    ))];

    assert_eq!(fixture.click_actions("http://100.64.0.1"), copy);
    assert!(
        fixture.text().contains("Copied the page's address"),
        "{}",
        fixture.text()
    );
    assert_eq!(fixture.click_actions(&"▀".repeat(30)), copy);
}
