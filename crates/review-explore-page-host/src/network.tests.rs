use std::net::TcpStream;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use review_explore_page::RoundStage;

use super::*;
use crate::test_page::{
    PAST, Shared, no_round, path, published, share_on_loopback, status, working,
};

#[test]
fn the_page_opens_on_the_network_before_any_round_and_stays_with_the_round_it_starts() {
    let shared = Shared::start();
    assert!(
        shared
            .first
            .starts_with(&format!("http://{}/?token=", shared.address)),
        "{}",
        shared.first
    );
    assert_eq!(shared.open(&shared.first), 303);
    assert_eq!(shared.load(&shared.first), 200);

    shared.start_round("r1");
    assert_eq!(
        shared.load(&shared.first),
        200,
        "the page that started the round"
    );
    shared.round.publish(
        Some(published("r1")),
        RoundStage::Interrupted {
            request: None,
            attempt: None,
            interruption: review_explore_page::Interruption::Stopped,
            answer: None,
        },
    );
    assert_eq!(shared.open(&shared.first), 303, "the round keeps its token");
}

#[test]
fn a_round_that_replaces_another_opens_behind_a_token_of_its_own() {
    let shared = Shared::start();
    shared.start_round("r1");

    let second = shared.replace_round("r2");

    assert_ne!(second, shared.first);
    assert_eq!(
        shared.open(&shared.first),
        403,
        "the token of a closed round"
    );
    assert_eq!(shared.load(&shared.first), 403);
    assert_eq!(shared.open(&second), 303);
}

#[test]
fn a_reset_closes_the_rounds_page_and_opens_a_new_one_for_the_next_round() {
    let shared = Shared::start();
    shared.start_round("r1");

    shared.round.publish(None, no_round());

    let next = shared.next_announcement();
    assert_ne!(next, shared.first);
    assert_eq!(shared.open(&shared.first), 403);
    assert_eq!(shared.load(&shared.first), 403);
    assert_eq!(shared.load(&next), 200);
    shared.round.publish(Some(published("r2")), working());
    assert_eq!(shared.next_announcement(), next);
    assert_eq!(
        shared.load(&next),
        200,
        "the page that started the next round"
    );
}

fn socket(
    address: std::net::SocketAddr,
    url: &str,
    path: &str,
) -> tokio_tungstenite::tungstenite::WebSocket<TcpStream> {
    use tokio_tungstenite::tungstenite::client;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let token = url.rsplit('=').next().unwrap();
    let mut upgrade = format!("ws://{address}{path}")
        .into_client_request()
        .unwrap();
    let headers = upgrade.headers_mut();
    let cookie = format!("explore_token_{}={token}", address.port());
    headers.insert("cookie", cookie.parse().unwrap());
    headers.insert("origin", format!("http://{address}").parse().unwrap());
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    client(upgrade, stream).unwrap().0
}

fn first_view<S: std::io::Read + std::io::Write>(
    socket: &mut tokio_tungstenite::tungstenite::WebSocket<S>,
) -> serde_json::Value {
    use tokio_tungstenite::tungstenite::Message;

    loop {
        let Message::Text(text) = socket.read().unwrap() else {
            continue;
        };
        let message: serde_json::Value = serde_json::from_str(&text).unwrap();
        if message["method"] == "state" {
            return message["params"]["view"].clone();
        }
    }
}

#[test]
fn the_tailscale_page_lists_and_opens_past_rounds() {
    let shared = Shared::start();
    let path = format!("/ws?past={PAST}");

    let mut on_tailscale = socket(shared.address, &shared.first, &path);

    let view = first_view(&mut on_tailscale);
    assert_eq!(view["past"]["round"], PAST);
    assert_eq!(view["past_rounds"][0]["rounds"][0]["id"], PAST);
}

#[test]
fn a_reset_on_the_network_page_hands_that_page_the_start_screens_token() {
    use tokio_tungstenite::tungstenite::Message;

    let shared = Shared::start();
    shared.start_round("r1");
    let mut socket = socket(shared.address, &shared.first, "/ws");

    let reset = r#"{"id":1,"method":"reset","params":{"round":"r1"}}"#;
    socket.send(Message::Text(reset.into())).unwrap();
    let reply = loop {
        let Message::Text(text) = socket.read().unwrap() else {
            continue;
        };
        let message: serde_json::Value = serde_json::from_str(&text).unwrap();
        if message["id"] == 1 {
            break message;
        }
    };

    let next = shared.next_announcement();
    assert_ne!(next, shared.first);
    assert_eq!(
        reply["result"]["reopen"].as_str(),
        next.rsplit('=').next(),
        "the page opens with the start screen's token"
    );
    assert_eq!(shared.load(&next), 200, "the page shows the start screen");
    assert_eq!(shared.load(&shared.first), 403, "the round's token ended");
}

#[test]
fn the_network_page_answers_only_the_address_it_gave_out() {
    let shared = Shared::start();
    shared.start_round("r1");
    let target = path(&shared.first);

    for host in [
        "rebound.example",
        &format!("localhost:{}", shared.address.port()),
    ] {
        assert_eq!(
            status(shared.address, "GET", target, &[("Host", host)]),
            403,
            "{host}"
        );
    }
    let origin = format!("http://{}", shared.address);
    assert_eq!(
        shared.status("POST", "/csp-report", &[("Origin", &origin)]),
        204
    );
    assert_eq!(
        shared.status(
            "POST",
            "/csp-report",
            &[("Origin", "http://foreign.example")]
        ),
        403
    );
}

#[test]
fn the_network_listener_serves_neither_mcp_nor_unknown_tokens() {
    let shared = Shared::start();
    shared.start_round("r1");

    assert_eq!(shared.status("POST", "/mcp", &[]), 404);
    assert_eq!(shared.status("GET", "/?token=wrong", &[]), 403);
}

#[test]
fn a_taken_port_moves_the_page_to_the_next_free_one() {
    let taken = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = taken.local_addr().unwrap().port();

    let listener = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, port, None).unwrap();

    let chosen = listener.address().port();
    assert!(
        chosen > port && chosen <= port.saturating_add(NetworkListener::PORTS_TRIED - 1),
        "{chosen}"
    );
}

#[test]
fn unsharing_closes_the_page_on_the_network_and_announces_nothing_more() {
    let shared = Shared::start();
    shared.start_round("r1");

    shared.host.network().unshare();

    assert!(TcpStream::connect(shared.address).is_err());
    shared.round.publish(Some(published("r2")), working());
    assert_eq!(
        shared.announced.try_recv(),
        Err(mpsc::TryRecvError::Disconnected),
        "the page left the network with what announced its address"
    );
}

#[test]
fn sharing_again_moves_the_page_to_the_new_listener() {
    let shared = Shared::start();
    shared.start_round("r1");

    let (address, announced) = share_on_loopback(&shared.host);

    let url = announced
        .recv_timeout(Duration::from_secs(5))
        .expect("the address on the new listener");
    assert!(
        url.starts_with(&format!("http://{address}/?token=")),
        "{url}"
    );
    assert!(TcpStream::connect(shared.address).is_err());
    let host = address.to_string();
    assert_eq!(status(address, "GET", path(&url), &[("Host", &host)]), 303);
}

#[test]
fn the_port_of_the_page_taken_off_the_network_is_free_at_once() {
    let shared = Shared::start();

    shared.host.network().unshare();

    let again = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, shared.address.port(), None).unwrap();
    assert_eq!(again.address(), shared.address);
}

#[test]
fn tailscale_address_uses_cli_status_or_falls_back_to_interfaces() {
    let cli = Ipv4Addr::new(100, 100, 1, 2);
    let ts_if = Ipv4Addr::new(100, 64, 0, 5);
    let utun = Ipv4Addr::new(100, 127, 255, 254);
    let lan = Ipv4Addr::new(192, 168, 1, 45);
    let public = Ipv4Addr::new(84, 32, 54, 13);

    assert_eq!(
        resolve_tailscale_ip(TailscaleCli::Connected(cli), || {
            panic!("interfaces should not be queried when the CLI returns an IP")
        })
        .unwrap(),
        cli
    );
    let disconnected = resolve_tailscale_ip(TailscaleCli::Disconnected, || {
        Ok(vec![("tailscale0".into(), ts_if), ("utun4".into(), utun)])
    })
    .unwrap_err();
    assert_eq!(disconnected.kind(), io::ErrorKind::NotFound);

    assert_eq!(
        resolve_tailscale_ip(TailscaleCli::Unavailable, || {
            Ok(vec![("wlan0".into(), lan), ("tailscale0".into(), ts_if)])
        })
        .unwrap(),
        ts_if
    );
    assert_eq!(
        resolve_tailscale_ip(TailscaleCli::Unavailable, || {
            Ok(vec![
                ("en0".into(), lan),
                ("utun0".into(), Ipv4Addr::new(10, 0, 0, 2)),
                ("utun4".into(), utun),
            ])
        })
        .unwrap(),
        utun
    );
    let error = resolve_tailscale_ip(TailscaleCli::Unavailable, || {
        Ok(vec![
            ("eth0".into(), public),
            ("wlan0".into(), lan),
            ("utun0".into(), Ipv4Addr::new(100, 63, 255, 255)),
            ("utun1".into(), Ipv4Addr::new(100, 128, 0, 1)),
        ])
    })
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

const PAGE_CERTIFICATE: &[u8] = include_bytes!("test-certificates/page.pem");

const TEST_CA: &[u8] = include_bytes!("test-certificates/ca.pem");

type Announced = mpsc::Receiver<(String, Option<String>)>;

fn share_with_certificate(host: &crate::PageHost, pem: &[u8]) -> (std::net::SocketAddr, Announced) {
    let listener = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, 0, None)
        .unwrap()
        .with_certificate("page.test", pem.to_vec());
    let address = listener.address();
    let (announce, announced) = mpsc::channel();
    host.network().share(listener, move |page| {
        let _ = announce.send((page.url.to_owned(), page.plain_http.map(str::to_owned)));
    });
    (address, announced)
}

fn tls(address: std::net::SocketAddr) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    use rustls::pki_types::CertificateDer;
    use rustls::pki_types::pem::PemObject;

    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(TEST_CA).unwrap())
        .unwrap();
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    let connection =
        rustls::ClientConnection::new(Arc::new(config), "page.test".try_into().unwrap()).unwrap();
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    rustls::StreamOwned::new(connection, stream)
}

fn https_head(address: std::net::SocketAddr, target: &str, headers: &[(&str, &str)]) -> String {
    use std::fmt::Write as _;
    use std::io::{BufRead, BufReader, Write};

    let mut stream = tls(address);
    let mut request = format!("GET {target} HTTP/1.1\r\nConnection: close\r\n");
    for (name, value) in headers {
        let _ = write!(request, "{name}: {value}\r\n");
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut head = String::new();
    let mut reader = BufReader::new(stream);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            return head;
        }
        head.push_str(&line);
    }
}

fn head_status(head: &str) -> u16 {
    head.split(' ').nth(1).unwrap().parse().unwrap()
}

#[test]
fn a_page_with_a_certificate_is_served_over_https_at_its_domain() {
    let state = tempfile::tempdir().unwrap();
    let (_round, host) = crate::test_page::page_host(state.path());
    let (address, announced) = share_with_certificate(&host, PAGE_CERTIFICATE);
    let port = address.port();

    let (url, plain_http) = announced.recv().unwrap();

    assert!(
        url.starts_with(&format!("https://page.test:{port}/?token=")),
        "{url}"
    );
    assert_eq!(plain_http, None);
    let domain = format!("page.test:{port}");
    let opened = https_head(address, path(&url), &[("Host", &domain)]);
    assert_eq!(head_status(&opened), 303, "{opened}");
    let cookie_line = set_cookie(&opened);
    assert!(
        cookie_line.starts_with(&format!("explore_token_{port}=")),
        "{cookie_line}"
    );
    assert!(cookie_line.contains("; Secure"), "{cookie_line}");

    let cookie = page_cookie(&opened);
    let shown = https_head(address, "/", &[("Host", &domain), ("Cookie", &cookie)]);
    assert_eq!(head_status(&shown), 200, "{shown}");
    assert!(
        shown.contains(&format!("wss://page.test:{port}")),
        "{shown}"
    );
    let ip_host = address.to_string();
    let by_ip = https_head(address, "/", &[("Host", &ip_host), ("Cookie", &cookie)]);
    assert_eq!(
        head_status(&by_ip),
        403,
        "only the domain is the page's host"
    );
    let http_origin = format!("http://page.test:{port}");
    let foreign = https_head(
        address,
        "/",
        &[
            ("Host", &domain),
            ("Cookie", &cookie),
            ("Origin", &http_origin),
        ],
    );
    assert_eq!(head_status(&foreign), 403, "the page's origin is https");
}

#[test]
fn the_socket_of_an_https_page_opens_over_wss() {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let state = tempfile::tempdir().unwrap();
    let (_round, host) = crate::test_page::page_host(state.path());
    let (address, announced) = share_with_certificate(&host, PAGE_CERTIFICATE);
    let (url, _) = announced.recv().unwrap();
    let port = address.port();
    let domain = format!("page.test:{port}");
    let cookie = page_cookie(&https_head(address, path(&url), &[("Host", &domain)]));
    let mut upgrade = format!("wss://{domain}/ws").into_client_request().unwrap();
    let headers = upgrade.headers_mut();
    headers.insert("cookie", cookie.parse().unwrap());
    let origin = format!("https://page.test:{port}");
    headers.insert("origin", origin.parse().unwrap());

    let mut socket = tokio_tungstenite::tungstenite::client(upgrade, tls(address))
        .unwrap()
        .0;

    let view = first_view(&mut socket);
    assert_eq!(view["past_rounds"][0]["rounds"][0]["id"], PAST);
}

#[test]
fn a_certificate_that_cannot_be_used_leaves_the_page_on_plain_http_and_says_why() {
    let state = tempfile::tempdir().unwrap();
    let (_round, host) = crate::test_page::page_host(state.path());
    let (address, announced) = share_with_certificate(&host, b"not a certificate");

    let (url, plain_http) = announced.recv().unwrap();

    assert!(
        url.starts_with(&format!("http://{address}/?token=")),
        "{url}"
    );
    let reason = plain_http.expect("the reason the page is on plain HTTP");
    assert!(reason.contains("no usable HTTPS certificate"), "{reason}");
    let host_header = address.to_string();
    assert_eq!(
        status(address, "GET", path(&url), &[("Host", &host_header)]),
        303
    );
}

#[test]
fn a_preferred_port_outside_the_first_port_range_is_not_taken() {
    let (base, held) = free_range(NetworkListener::PORTS_TRIED + 1);
    let outside = base + NetworkListener::PORTS_TRIED;
    let inside = base + 3;
    drop(held);

    let preferred = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, base, Some(inside)).unwrap();
    let ignored = NetworkListener::bind_at(Ipv4Addr::LOCALHOST, base, Some(outside)).unwrap();

    assert_eq!(preferred.address().port(), inside);
    assert_eq!(ignored.address().port(), base);
}

fn set_cookie(response: &str) -> &str {
    response
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("set-cookie")
                .then_some(value.trim())
        })
        .expect("a Set-Cookie header")
}

fn page_cookie(response: &str) -> String {
    let cookie = set_cookie(response);
    cookie.split(';').next().unwrap_or(cookie).to_owned()
}

fn free_range(count: u16) -> (u16, Vec<std::net::TcpListener>) {
    for base in (40_000..=u16::MAX - count).step_by(usize::from(count)) {
        let held: Vec<_> = (0..count)
            .map_while(|offset| {
                std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, base + offset)).ok()
            })
            .collect();
        if held.len() == usize::from(count) {
            return (base, held);
        }
    }
    panic!("no free range of {count} loopback ports");
}
