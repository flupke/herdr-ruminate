use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
    routing::post,
};
use tokio::sync::oneshot;

use crate::{
    Endpoint, Request,
    wire::{WireRequest, WireResponse, format_response},
};

type Dispatch = Arc<dyn Fn(Request) -> Result<(), String> + Send + Sync>;

#[derive(Clone)]
struct AppState {
    host: String,
    dispatch: Dispatch,
}

pub struct Server {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(
        endpoint: Endpoint,
        dispatch: impl Fn(Request) -> Result<(), String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let listener = std::net::TcpListener::bind(endpoint.address())
            .map_err(|error| format!("Cannot open reviewer API at {}: {error}", endpoint.url()))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let (stop, stopped) = oneshot::channel();
        let state = AppState {
            host: endpoint.address().to_string(),
            dispatch: Arc::new(dispatch),
        };
        let thread = thread::spawn(move || {
            runtime.block_on(async move {
                let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
                    return;
                };
                let app = Router::new()
                    .route("/call", post(handle_call))
                    .with_state(state);
                let _ = axum::serve(listener, app)
                    .with_graceful_shutdown(async move {
                        let _ = stopped.await;
                    })
                    .await;
            });
        });
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

async fn handle_call(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> impl IntoResponse {
    if !allowed_headers(&headers, &state.host) {
        return (
            StatusCode::FORBIDDEN,
            Json(WireResponse::Error("Forbidden host or origin".into())),
        );
    }
    let request: WireRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => {
            return (
                StatusCode::OK,
                Json(WireResponse::Error(format!(
                    "Invalid request JSON: {error}"
                ))),
            );
        }
    };
    let response = dispatch_call(&state.dispatch, request).await;
    (StatusCode::OK, Json(response))
}

fn allowed_headers(headers: &HeaderMap, expected_host: &str) -> bool {
    if headers.contains_key(header::ORIGIN) {
        return false;
    }
    headers
        .get(header::HOST)
        .is_none_or(|host| host.to_str().is_ok_and(|value| value == expected_host))
}

async fn dispatch_call(dispatch: &Dispatch, wire: WireRequest) -> WireResponse {
    let operation = match wire.operation.into_operation() {
        Ok(operation) => operation,
        Err(error) => return WireResponse::Error(error),
    };
    let (mut request, received) = Request::new(wire.access, operation);
    request.agent_session = wire.agent_session;
    if let Err(error) = dispatch(request) {
        return WireResponse::Error(error);
    }
    match tokio::time::timeout(Duration::from_secs(15), received).await {
        Err(_) => WireResponse::Error(
            "The reviewer did not respond; retry with identical arguments".into(),
        ),
        Ok(Err(_)) => WireResponse::Error("The reviewer is closed".into()),
        Ok(Ok(Ok(response))) => WireResponse::Ok(format_response(response)),
        Ok(Ok(Err(error))) => WireResponse::Error(error),
    }
}
