use axum::http::{HeaderMap, HeaderValue, header};

use super::*;

#[test]
fn a_page_on_the_default_https_port_is_named_without_its_port_and_keeps_its_cookie_on_443() {
    let origin = PageOrigin::https("kawa.tail085fe0.ts.net", 443);
    let mut headers = HeaderMap::new();
    headers.insert(
        header::HOST,
        HeaderValue::from_static("kawa.tail085fe0.ts.net"),
    );
    headers.insert(
        header::ORIGIN,
        HeaderValue::from_static("https://kawa.tail085fe0.ts.net"),
    );

    let url = Token::chosen("t".into()).unwrap().url(&origin);

    assert_eq!(url, "https://kawa.tail085fe0.ts.net/?token=t");
    let scope = Hosts::network(&origin).admit(&headers).unwrap();
    let mut sent = HeaderMap::new();
    sent.insert(header::SET_COOKIE, TokenCookie::set("t", true).unwrap());
    scope.send(&mut sent);
    let cookie = sent[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("explore_token_443=t;"), "{cookie}");
}
