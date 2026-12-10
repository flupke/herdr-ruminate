use std::net::Ipv4Addr;
use std::os::unix::fs::PermissionsExt;

use herdr_client::protocol::{TabId, WorkspaceId};
use review_explore_page::{CommandRefusal, CommandSender, RoundPublisher};

use super::*;

fn place(workspace: &str, tab: &str) -> PanePlace {
    PanePlace {
        workspace: WorkspaceId(workspace.into()),
        tab: TabId(tab.into()),
    }
}

pub(crate) fn page_round(round: &RoundPublisher) -> PageRound {
    let commands = CommandSender::new(|_, reply| {
        reply.send(Err(CommandRefusal::Failed(
            "No session in this test".into(),
        )));
    });
    PageRound::new(round.subscribe(), commands)
}

fn shared_host(directory: &PageDirectory, place: PanePlace) -> (RoundPublisher, PageHost) {
    let round = RoundPublisher::default();
    let host = PageHost::start(page_round(&round), directory.clone(), place).unwrap();
    let listener = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, 0, None).unwrap();
    host.network().share(listener, |_| {});
    (round, host)
}

fn token(url: &str) -> &str {
    url.rsplit('=').next().unwrap()
}

#[test]
fn an_unshared_host_records_no_page_address() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let round = RoundPublisher::default();
    let host = PageHost::start(page_round(&round), directory.clone(), place("w1", "t1")).unwrap();

    assert_eq!(host.url(), None);
    assert_eq!(directory.address(&place("w1", "t1")).unwrap(), None);
}

#[test]
fn a_second_open_reviewer_at_the_same_place_gets_a_token_of_its_own() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_r1, first) = shared_host(&directory, place("w1", "t1"));
    let (_r2, second) = shared_host(&directory, place("w1", "t1"));

    assert_ne!(token(&first.url().unwrap()), token(&second.url().unwrap()));
}

#[test]
fn the_action_finds_the_page_of_its_tabs_open_reviewer_until_it_closes() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_round, host) = shared_host(&directory, place("w1", "t1"));

    let url = directory.address(&place("w1", "t1")).unwrap().unwrap();
    assert_eq!(Some(url.as_str()), host.url().as_deref());
    assert!(url.contains("/?token="), "{url}");

    drop(host);
    assert_eq!(directory.address(&place("w1", "t1")).unwrap(), None);
}

#[test]
fn each_workspace_finds_the_page_of_its_own_reviewer() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_r1, first) = shared_host(&directory, place("w1", "t1"));
    let (_r2, second) = shared_host(&directory, place("w2", "t1"));

    assert_eq!(directory.address(&place("w1", "t1")).unwrap(), first.url());
    assert_eq!(directory.address(&place("w2", "t1")).unwrap(), second.url());
    assert_ne!(first.url(), second.url());
    assert_eq!(directory.address(&place("w3", "t1")).unwrap(), None);
}

#[test]
fn each_tab_of_a_workspace_finds_the_page_of_its_own_reviewer() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_r1, first) = shared_host(&directory, place("w1", "t1"));
    let (_r2, second) = shared_host(&directory, place("w1", "t2"));

    assert_eq!(directory.address(&place("w1", "t1")).unwrap(), first.url());
    assert_eq!(directory.address(&place("w1", "t2")).unwrap(), second.url());
    assert_eq!(directory.address(&place("w1", "t3")).unwrap(), None);
}

#[test]
fn ids_that_join_into_the_same_text_name_two_records() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_r1, first) = shared_host(&directory, place("w1", "t2"));
    let (_r2, second) = shared_host(&directory, place("w1t", "2"));

    assert_eq!(directory.address(&place("w1", "t2")).unwrap(), first.url());
    assert_eq!(directory.address(&place("w1t", "2")).unwrap(), second.url());
}

#[test]
fn the_page_of_a_reviewer_that_died_is_not_found() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_round, host) = shared_host(&directory, place("w1", "t1"));
    let record = std::fs::read(directory.record(&place("w1", "t1"))).unwrap();
    drop(host);
    std::fs::write(directory.record(&place("w1", "t1")), record).unwrap();

    assert_eq!(directory.address(&place("w1", "t1")).unwrap(), None);
}

#[test]
fn a_closing_reviewer_leaves_the_record_of_a_newer_one_in_place() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_r1, older) = shared_host(&directory, place("w1", "t1"));
    let (_r2, newer) = shared_host(&directory, place("w1", "t1"));

    drop(older);

    assert_eq!(directory.address(&place("w1", "t1")).unwrap(), newer.url());
}

#[test]
fn only_the_user_can_read_the_address_and_its_token() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_round, _host) = shared_host(&directory, place("w1", "t1"));

    let mode =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&directory.record(&place("w1", "t1"))), 0o600);
    assert_eq!(mode(&state.path().join("explore-page")), 0o700);
}

fn announcing_host(
    directory: &PageDirectory,
    place: PanePlace,
    port: u16,
) -> (RoundPublisher, PageHost, std::sync::mpsc::Receiver<String>) {
    let round = RoundPublisher::default();
    let host = PageHost::start(page_round(&round), directory.clone(), place).unwrap();
    let (announce, announced) = std::sync::mpsc::channel();
    let listener = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, port, None).unwrap();
    host.network().share(listener, move |page| {
        let _ = announce.send(page.url.to_owned());
    });
    (round, host, announced)
}

fn next_url(announced: &std::sync::mpsc::Receiver<String>) -> String {
    announced
        .recv_timeout(Duration::from_secs(5))
        .expect("the page's next address")
}

fn renew_token(round: &RoundPublisher, announced: &std::sync::mpsc::Receiver<String>) -> String {
    round.publish(
        Some(crate::test_page::published("r1")),
        crate::test_page::working(),
    );
    next_url(announced);
    round.publish(None, crate::test_page::no_round());
    next_url(announced)
}

#[test]
fn a_new_token_updates_the_recorded_address_and_live_url() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (round, host, announced) = announcing_host(&directory, place("w1", "t1"), 0);
    let first = next_url(&announced);

    let next = renew_token(&round, &announced);

    assert_ne!(next, first);
    assert_eq!(host.url().as_deref(), Some(next.as_str()));
    assert_eq!(
        directory.address(&place("w1", "t1")).unwrap().as_deref(),
        Some(next.as_str())
    );
}

#[test]
fn a_new_token_of_an_older_reviewer_leaves_the_record_of_a_newer_one_in_place() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (round, _older, announced) = announcing_host(&directory, place("w1", "t1"), 0);
    next_url(&announced);
    let (_r2, newer) = shared_host(&directory, place("w1", "t1"));

    renew_token(&round, &announced);

    assert_eq!(directory.address(&place("w1", "t1")).unwrap(), newer.url());
}

#[test]
fn a_record_whose_port_another_reviewer_took_over_is_not_found() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let (_r1, gone, announced) = announcing_host(&directory, place("w1", "t1"), 0);
    let port = next_url(&announced)
        .rsplit_once(':')
        .and_then(|(_, rest)| rest.split('/').next())
        .and_then(|port| port.parse().ok())
        .expect("a port in the address");
    gone.network().unshare();

    let (_r2, _other, _) = announcing_host(&directory, place("w1", "t2"), port);

    assert_eq!(directory.address(&place("w1", "t1")).unwrap(), None);
}

fn restarted_host(
    directory: &PageDirectory,
    place: PanePlace,
) -> (RoundPublisher, PageHost, std::sync::mpsc::Receiver<String>) {
    let round = RoundPublisher::default();
    let host = PageHost::start(page_round(&round), directory.clone(), place).unwrap();
    host.take_over();
    let (announce, announced) = std::sync::mpsc::channel();
    let preferred = host.network().preferred_port();
    let listener = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, 0, preferred).unwrap();
    host.network().share(listener, move |page| {
        let _ = announce.send(page.url.to_owned());
    });
    (round, host, announced)
}

fn hand_over_round(directory: &PageDirectory, round_id: &str) -> String {
    let (round, old, announced) = announcing_host(directory, place("w1", "t1"), 0);
    next_url(&announced);
    round.publish(
        Some(crate::test_page::published(round_id)),
        crate::test_page::working(),
    );
    let url = next_url(&announced);
    old.hand_over().unwrap();
    url
}

#[test]
fn a_restarted_reviewer_keeps_the_address_and_token_of_its_round() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let before = hand_over_round(&directory, "r1");

    let (round, host, announced) = restarted_host(&directory, place("w1", "t1"));

    assert_eq!(next_url(&announced), before);
    round.publish(
        Some(crate::test_page::published("r1")),
        crate::test_page::working(),
    );
    assert_eq!(
        next_url(&announced),
        before,
        "the round loads with its token"
    );
    assert_eq!(host.url().as_deref(), Some(before.as_str()));
    assert_eq!(
        directory.address(&place("w1", "t1")).unwrap().as_deref(),
        Some(before.as_str())
    );
}

#[test]
fn a_restarted_reviewer_whose_round_changed_gives_its_page_a_new_token() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let before = hand_over_round(&directory, "r1");

    let (round, _host, announced) = restarted_host(&directory, place("w1", "t1"));
    next_url(&announced);
    round.publish(
        Some(crate::test_page::published("r2")),
        crate::test_page::working(),
    );

    let after = next_url(&announced);
    assert_ne!(token(&after), token(&before));
}

#[test]
fn a_hand_over_older_than_a_minute_is_not_taken() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let before = hand_over_round(&directory, "r1");
    let file = state
        .path()
        .join(format!("explore-page/hand-over-{}", std::process::id()));
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_secs(120))
        .unwrap();

    let (_round, host, announced) = restarted_host(&directory, place("w1", "t1"));

    assert_ne!(token(&next_url(&announced)), token(&before));
    assert!(!file.exists(), "{} is left behind", file.display());
    drop(host);
}

#[test]
fn a_hand_over_written_by_the_previous_build_is_taken() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let port = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let dir = state.path().join("explore-page");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("hand-over-{}", std::process::id())),
        format!(r#"{{"port":{port},"token":"handed-0ver_token","round":"r1"}}"#),
    )
    .unwrap();

    let (_round, _host, announced) = restarted_host(&directory, place("w1", "t1"));

    assert_eq!(
        next_url(&announced),
        format!("http://127.0.0.1:{port}/?token=handed-0ver_token")
    );
}

#[test]
fn a_reviewer_restarted_again_before_it_shared_its_page_passes_on_its_address_and_token() {
    let state = tempfile::tempdir().unwrap();
    let directory = PageDirectory::new(state.path());
    let before = hand_over_round(&directory, "r1");
    let unshared = PageHost::start(
        page_round(&RoundPublisher::default()),
        directory.clone(),
        place("w1", "t1"),
    )
    .unwrap();
    unshared.take_over();
    unshared.hand_over().unwrap();
    drop(unshared);

    let (_round, _host, announced) = restarted_host(&directory, place("w1", "t1"));

    assert_eq!(next_url(&announced), before);
}
