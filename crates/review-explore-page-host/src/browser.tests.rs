use std::net::Ipv4Addr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use herdr_client::protocol::{TabId, WorkspaceId};
use review_explore_page::RoundPublisher;

use super::*;
use crate::tests::page_round;
use crate::{NetworkListener, PageHost};

fn in_tab(tab: &str) -> PanePlace {
    PanePlace {
        workspace: WorkspaceId("w1".into()),
        tab: TabId(tab.into()),
    }
}

fn place() -> PanePlace {
    in_tab("t1")
}

fn host_at(state: &Path, place: PanePlace) -> (RoundPublisher, PageHost) {
    let round = RoundPublisher::default();
    let host = PageHost::start(page_round(&round), PageDirectory::new(state), place).unwrap();
    let listener = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, 0, None).unwrap();
    host.network().share(listener, |_| {});
    (round, host)
}

fn host(state: &Path) -> (RoundPublisher, PageHost) {
    host_at(state, place())
}

fn opener_at(state: &Path, place: PanePlace, browser: Browser) -> PageOpener {
    PageOpener::new(PageDirectory::new(state), place, browser)
}

fn opener(state: &Path, browser: Browser) -> PageOpener {
    opener_at(state, place(), browser)
}

fn browser(directory: &Path, address_file: &Path, status: u8) -> Browser {
    let script = directory.join("browser");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf %s \"$2\" > '{}'\nexit {status}\n",
            address_file.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    Browser::command(&format!("{} --new-tab", script.display()))
}

#[test]
fn the_opener_opens_the_page_of_its_tabs_reviewer_in_the_browser() {
    let state = tempfile::tempdir().unwrap();
    let (_round, host) = host(state.path());
    let address_file = state.path().join("address_file");

    opener(state.path(), browser(state.path(), &address_file, 0))
        .open(PageScreen::Current)
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(&address_file).unwrap(),
        host.url().unwrap()
    );
}

#[test]
fn each_tab_opens_the_page_of_its_own_reviewer_whichever_started_last() {
    let state = tempfile::tempdir().unwrap();
    let (_r1, first) = host_at(state.path(), in_tab("t1"));
    let (_r2, second) = host_at(state.path(), in_tab("t2"));
    let opened = |tab: &str| {
        let address_file = state.path().join(format!("opened-from-{tab}"));
        opener_at(
            state.path(),
            in_tab(tab),
            browser(state.path(), &address_file, 0),
        )
        .open(PageScreen::Current)
        .unwrap();
        std::fs::read_to_string(&address_file).unwrap()
    };

    assert_eq!(opened("t1"), first.url().unwrap());
    assert_eq!(opened("t2"), second.url().unwrap());
}

#[test]
fn the_opener_opens_the_page_on_its_past_rounds_at_the_shared_address() {
    let state = tempfile::tempdir().unwrap();
    let (_round, host) = host(state.path());
    let address_file = state.path().join("address_file");

    opener(state.path(), browser(state.path(), &address_file, 0))
        .open(PageScreen::PastRounds)
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(&address_file).unwrap(),
        format!("{}#past-rounds", host.url().unwrap())
    );
}

#[test]
fn without_an_open_reviewer_the_opener_opens_nothing_and_says_why() {
    let state = tempfile::tempdir().unwrap();
    let address_file = state.path().join("address_file");

    let failure = opener(state.path(), browser(state.path(), &address_file, 0))
        .open(PageScreen::Current)
        .unwrap_err();

    assert_eq!(failure.url, None);
    assert!(!address_file.exists());
}

#[test]
fn an_unshared_live_opener_opens_nothing_and_says_why() {
    let state = tempfile::tempdir().unwrap();
    let round = RoundPublisher::default();
    let host = PageHost::start(
        page_round(&round),
        PageDirectory::new(state.path()),
        place(),
    )
    .unwrap();
    let address_file = state.path().join("address_file");

    let failure = host
        .opener(browser(state.path(), &address_file, 0))
        .open(PageScreen::Current)
        .unwrap_err();

    assert_eq!(failure.url, None);
    assert!(failure.reason.contains("Tailscale"), "{}", failure.reason);
    assert!(!address_file.exists());
}

#[test]
fn an_opener_of_a_page_no_longer_shared_opens_nothing_and_says_why() {
    let state = tempfile::tempdir().unwrap();
    let (_round, host) = host(state.path());
    let address_file = state.path().join("address_file");

    host.network().unshare();
    let failure = host
        .opener(browser(state.path(), &address_file, 0))
        .open(PageScreen::Current)
        .unwrap_err();

    assert_eq!(host.url(), None);
    assert_eq!(failure.url, None);
    assert!(!address_file.exists());
}

#[test]
fn a_browser_that_fails_leaves_the_address_to_open_by_hand() {
    let state = tempfile::tempdir().unwrap();
    let (_round, host) = host(state.path());
    let address_file = state.path().join("address_file");

    let failure = opener(state.path(), browser(state.path(), &address_file, 3))
        .open(PageScreen::Current)
        .unwrap_err();

    assert_eq!(failure.url, Some(host.url().unwrap()));
    assert!(failure.reason.contains('3'), "{}", failure.reason);
}

#[test]
fn a_missing_browser_program_leaves_the_address_to_open_by_hand() {
    let state = tempfile::tempdir().unwrap();
    let (_round, host) = host(state.path());
    let missing = state.path().join("no-such-browser");

    let failure = opener(
        state.path(),
        Browser::command(&missing.display().to_string()),
    )
    .open(PageScreen::Current)
    .unwrap_err();

    assert_eq!(failure.url, Some(host.url().unwrap()));
}
