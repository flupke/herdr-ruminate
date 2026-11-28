use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{Endpoint, Response, Server, WireOperation, WireRequest, call};

struct ServerFixture {
    endpoint: Endpoint,
    _repository: tempfile::TempDir,
    _port: review_test_support::TestPort,
}

impl ServerFixture {
    fn new() -> Self {
        let repository = tempfile::tempdir().unwrap();
        let endpoint = Endpoint::for_repository(repository.path(), None).unwrap();
        assert_eq!(
            endpoint,
            Endpoint::for_repository(&repository.path().join("."), None).unwrap()
        );
        assert!(Endpoint::for_repository(repository.path(), Some(0)).is_err());
        let port = review_test_support::TestPort::new();
        let endpoint = Endpoint::for_repository(repository.path(), Some(port.number())).unwrap();
        Self {
            endpoint,
            _repository: repository,
            _port: port,
        }
    }

    fn start(&self) -> Server {
        Server::start(self.endpoint, |request| {
            request.respond(Ok(Response::Threads(Vec::new())));
            Ok(())
        })
        .unwrap()
    }

    fn rejected_request(&self, host: &str, origin: Option<&str>) {
        let mut stream = TcpStream::connect(self.endpoint.address()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let origin_line = origin
            .map(|value| format!("Origin: {value}\r\n"))
            .unwrap_or_default();
        write!(
            stream,
            "POST /call HTTP/1.1\r\nHost: {host}\r\n{origin_line}Content-Type: application/json\r\n\
             Content-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 403"), "{response}");
    }
}

#[test]
fn a_closed_reviewer_is_unavailable_and_a_client_reconnects_after_reopening() {
    let fixture = ServerFixture::new();
    let probe = WireRequest {
        access: "token".into(),
        agent_session: None,
        operation: WireOperation::ListThreads,
    };
    let closed = call(fixture.endpoint, &probe).unwrap_err();
    assert!(closed.contains("closed or unavailable"), "{closed}");

    for _ in 0..2 {
        let server = fixture.start();
        assert!(Server::start(fixture.endpoint, |_| Ok(())).is_err());
        let result = call(fixture.endpoint, &probe).unwrap();
        assert_eq!(result, serde_json::json!({"threads": []}));
        drop(server);
        assert!(TcpStream::connect(fixture.endpoint.address()).is_err());
    }
}

#[test]
fn the_server_forwards_agent_session_and_rejects_foreign_origins_and_hosts() {
    let fixture = ServerFixture::new();
    let seen = Arc::new(Mutex::new(None));
    let recorded = Arc::clone(&seen);
    let _server = Server::start(fixture.endpoint, move |request| {
        *recorded.lock().unwrap() = request.agent_session.clone();
        request.respond(Ok(Response::Threads(Vec::new())));
        Ok(())
    })
    .unwrap();

    call(
        fixture.endpoint,
        &WireRequest {
            access: "token".into(),
            agent_session: Some("codex-session-42".into()),
            operation: WireOperation::ListThreads,
        },
    )
    .unwrap();
    assert_eq!(seen.lock().unwrap().as_deref(), Some("codex-session-42"));

    fixture.rejected_request(
        &fixture.endpoint.address().to_string(),
        Some("https://foreign.example"),
    );
    fixture.rejected_request("foreign.example", None);
}
