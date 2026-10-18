//! A private dashboard's `/health`: the status code and one word, read
//! from the factory's health file (tehas `libexec/health`, whose status is
//! `pass`, `warn` or `fail`).

use hyper::StatusCode;

/// The answer for monitors from the factory's own `/health` answer, or
/// from none at all.
pub fn word(answer: Option<(u16, &[u8])>) -> (StatusCode, &'static str) {
    let down = (StatusCode::SERVICE_UNAVAILABLE, "down");
    let Some((code, body)) = answer else {
        return down;
    };
    if !(200..300).contains(&code) {
        return down;
    }
    let status = serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|v| v.get("status")?.as_str().map(str::to_owned));
    match status.as_deref() {
        Some("pass") => (StatusCode::OK, "ok"),
        Some("warn") => (StatusCode::OK, "warn"),
        _ => down,
    }
}
