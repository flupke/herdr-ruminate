use std::time::Duration;

use serde_json::Value;

use crate::{Endpoint, WireRequest, wire::WireResponse};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

pub fn call(endpoint: Endpoint, request: &WireRequest) -> Result<Value, String> {
    let client = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|error| error.to_string())?;
    let response = client
        .post(endpoint.url())
        .json(request)
        .send()
        .map_err(|error| transport_error(&error))?;
    if !response.status().is_success() {
        return Err(format!(
            "The reviewer returned HTTP {}",
            response.status().as_u16()
        ));
    }
    let body: WireResponse = response
        .json()
        .map_err(|error| format!("The reviewer returned an unreadable response: {error}"))?;
    match body {
        WireResponse::Ok(value) => Ok(value),
        WireResponse::Error(error) => Err(error),
    }
}

fn transport_error(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return "The reviewer did not respond; retry with identical arguments".into();
    }
    if error.is_connect() {
        return "The reviewer is closed or unavailable; open it and retry the same call".into();
    }
    format!("Could not reach the reviewer: {error}")
}
