use http_body_util::BodyExt;
use hyper::StatusCode;
use hyper::header::{self, HeaderMap, HeaderValue};
use serde_json::{Value, json};
use site::{
    answer, bearer, bearer_value, error, escape, kind_of, not_found, problem, problem_body,
    segments,
};

#[test]
fn bearer_takes_a_trimmed_key_and_refuses_an_empty_one() {
    let mut h = HeaderMap::new();
    assert_eq!(bearer(&h), None);
    h.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("Bearer  abc "),
    );
    assert_eq!(bearer(&h), Some("abc"));
    h.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer "));
    assert_eq!(bearer(&h), None);
    h.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic abc"));
    assert_eq!(bearer(&h), None);
    assert_eq!(
        bearer_value(&HeaderValue::from_static("Bearer k")),
        Some("k")
    );
}

#[test]
fn escape_covers_text_and_attributes() {
    assert_eq!(
        escape(r#"<a href="x">'&'</a>"#),
        "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;"
    );
}

#[test]
fn error_is_json_with_the_status() {
    let r = error(StatusCode::NOT_FOUND, "gone");
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "application/json");
}

#[test]
fn not_found_is_plain_text() {
    let r = not_found();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        r.headers()[header::CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );
}

#[tokio::test]
async fn problem_is_the_one_error_shape() {
    let r = problem(
        StatusCode::NOT_FOUND,
        "not-a-pool-path",
        "not a pool's /v1 path",
    );
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    assert_eq!(
        r.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
    let body: Value =
        serde_json::from_slice(&r.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["type"], "urn:tehas:industry:not-a-pool-path");
    assert_eq!(body["title"], "not a pool's /v1 path");
    assert_eq!(body["status"], 404);
    // The sentence stays under error while the readers move (#2093).
    assert_eq!(body["error"], "not a pool's /v1 path");
}

#[test]
fn a_problem_keeps_its_extensions_and_never_lets_them_rename_it() {
    let body = json!(problem_body(
        StatusCode::CONFLICT,
        "conflict",
        "The millwright waits.",
        &json!({ "ask": { "id": 7 }, "type": "x", "title": "y", "status": 1, "error": "z" }),
    ));
    assert_eq!(body["ask"], json!({ "id": 7 }));
    assert_eq!(body["type"], "urn:tehas:industry:conflict");
    assert_eq!(body["title"], "The millwright waits.");
    assert_eq!(body["status"], 409);
    assert_eq!(body["error"], "The millwright waits.");
    // No extension at all is the plain problem.
    let plain = json!(problem_body(
        StatusCode::NOT_FOUND,
        "not-found",
        "gone",
        &()
    ));
    let keys: Vec<&String> = plain.as_object().unwrap().keys().collect();
    assert_eq!(keys.len(), 4, "{plain}");
}

#[test]
fn each_refused_status_has_its_kind() {
    for (status, kind) in [
        (StatusCode::BAD_REQUEST, "bad-request"),
        (StatusCode::UNPROCESSABLE_ENTITY, "bad-request"),
        (StatusCode::LOCKED, "bad-request"),
        (StatusCode::IM_A_TEAPOT, "bad-request"),
        (StatusCode::UNAUTHORIZED, "sign-in"),
        (StatusCode::FORBIDDEN, "forbidden"),
        (StatusCode::NOT_FOUND, "not-found"),
        (StatusCode::CONFLICT, "conflict"),
        (StatusCode::PAYLOAD_TOO_LARGE, "too-large"),
        (StatusCode::TOO_MANY_REQUESTS, "too-many"),
        (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        (StatusCode::NOT_IMPLEMENTED, "internal"),
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
        (StatusCode::BAD_GATEWAY, "bad-gateway"),
        (StatusCode::GATEWAY_TIMEOUT, "internal"),
    ] {
        assert_eq!(kind_of(status), kind, "{status}");
    }
}

#[test]
fn an_answer_is_a_problem_only_when_it_refuses() {
    let ok = answer(StatusCode::OK, &json!({ "ok": true }));
    assert_eq!(ok.headers()[header::CONTENT_TYPE], "application/json");
    let no = answer(StatusCode::CONFLICT, &json!({ "title": "no" }));
    assert_eq!(no.status(), StatusCode::CONFLICT);
    assert_eq!(
        no.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
}

#[test]
fn segments_split_after_the_one_leading_slash() {
    assert_eq!(segments("/"), [""]);
    assert_eq!(segments("/health"), ["health"]);
    assert_eq!(segments("/f/acme/lines"), ["f", "acme", "lines"]);
    // A trailing slash is a route of its own.
    assert_eq!(segments("/f/"), ["f", ""]);
    // A second leading slash is not dropped, so `//f/acme` matches no
    // route that `/f/acme` does.
    assert_eq!(segments("//f/acme"), ["", "f", "acme"]);
    // A path the server has already cut, with no slash in front.
    assert_eq!(segments("ticket/7"), ["ticket", "7"]);
}
