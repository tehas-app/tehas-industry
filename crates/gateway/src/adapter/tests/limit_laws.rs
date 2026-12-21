//! The laws of a limit answer through the listener. The plugin ends a pause
//! at the answer's `date` plus its `retry-after`, so the `date` it reads
//! must be GitHub's own, never the listener's clock. Client a is the
//! factory acme-web, on the upstream road, and c a row of the workshop.

use super::mint_laws::{
    Goes, adapter_v2, as_app, forwarded, github, own_project, send_as, shipped_api,
    start_shipped_as,
};
use super::rows_laws::place;
use super::*;
use port_site::entry::SHIPPED_LIST;

/// GitHub's own date on the limit answer, far from the listener's clock.
const GITHUB_DATE: &str = "Sat, 01 Jan 2005 00:00:00 GMT";

/// The headers of GitHub's limit answer: a pause asked while calls are
/// left, with the date it was asked at.
fn limit_headers() -> Vec<(&'static str, String)> {
    vec![
        ("content-type", "application/json".into()),
        ("x-github-request-id", "LIMIT:1".into()),
        ("date", GITHUB_DATE.into()),
        ("retry-after", "60".into()),
        ("x-ratelimit-limit", "5000".into()),
        ("x-ratelimit-remaining", "5".into()),
        ("x-ratelimit-reset", "1104541200".into()),
        ("x-ratelimit-used", "4995".into()),
        ("x-ratelimit-resource", "core".into()),
    ]
}

/// The fake GitHub that mints as [`Goes::Minted`] and answers every
/// forwarded call with a limit of `status`.
fn limited(status: u16) -> Script {
    let Script::Route(minting) = github(Goes::Minted) else {
        unreachable!("the fake GitHub routes")
    };
    Script::Route(Arc::new(move |got: &Got| {
        if as_app(got) {
            return minting(got);
        }
        let body = br#"{"message":"You have exceeded a secondary rate limit."}"#.to_vec();
        (status, limit_headers(), body, Duration::ZERO)
    }))
}

/// A limit answer, a `403` or a `429` with `retry-after`, reaches the
/// factory and the row of the workshop with GitHub's own `date` and
/// `retry-after` and every `x-ratelimit-*` header as they came, and with
/// one `date` alone.
#[tokio::test]
async fn a_limit_answer_keeps_githubs_own_date_on_both_roads() {
    let target = format!("{}{}/issues", shipped_api(), own_project());
    for status in [403, 429] {
        let sup = fake("supplier", limited(status)).await;
        let run = start_shipped_as(sup.addr, SHIPPED_LIST, None, &[], None).await;
        place(&run, &[("c", "workshop", "0000beef", "acme/web")]);
        for (n, letter) in ["a", "c"].into_iter().enumerate() {
            let got = send_as(&run, letter, &adapter_v2(&target, "read", FAR)).await;
            let what = format!("{status} to {letter}");
            assert_eq!(status_of(&got), status, "{what}: {got}");
            assert_eq!(forwarded(&sup).len(), n + 1, "{what}: forwarded");
            for (name, value) in limit_headers() {
                assert_eq!(header_of(&got, name), Some(value.as_str()), "{what}: {got}");
            }
            let head = got.split("\r\n\r\n").next().unwrap();
            let dates = head
                .lines()
                .filter(|l| l.to_ascii_lowercase().starts_with("date:"))
                .count();
            assert_eq!(dates, 1, "{what}: one date: {got}");
        }
    }
}
