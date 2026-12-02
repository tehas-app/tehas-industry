use http_body_util::BodyExt;
use hyper::StatusCode;
use hyper::header::{self, HeaderMap, HeaderValue};
use serde_json::Value;
use site::{bearer, bearer_value, error, escape, not_found, problem, problem_with, segments};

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

#[tokio::test]
async fn problem_with_adds_extensions_and_never_shadows_a_named_member() {
    let r = problem_with(
        StatusCode::CONFLICT,
        "draft-filed",
        "the draft is filed",
        &[
            ("sign_in", serde_json::json!(true)),
            ("error", serde_json::json!("other words")),
        ],
    );
    assert_eq!(r.status(), StatusCode::CONFLICT);
    assert_eq!(
        r.headers()[header::CONTENT_TYPE],
        "application/problem+json"
    );
    let body: Value =
        serde_json::from_slice(&r.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["sign_in"], true);
    assert_eq!(body["status"], 409);
    assert_eq!(body["error"], "the draft is filed");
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
