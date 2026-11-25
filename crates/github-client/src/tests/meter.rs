//! GitHub's rate limit headers on one answer, as the ledger's watch reads
//! them (`ports::health`).

use crate::meter::Headers;
use crate::{HeaderMap, HeaderValue};

#[test]
fn the_headers_are_read_when_all_four_are_there() {
    let mut h = HeaderMap::new();
    for (k, v) in [
        ("x-ratelimit-used", "1200"),
        ("x-ratelimit-remaining", "3800"),
        ("x-ratelimit-limit", "5000"),
    ] {
        h.insert(k, HeaderValue::from_static(v));
    }
    assert_eq!(Headers::of(&h), None);
    h.insert("x-ratelimit-reset", HeaderValue::from_static("1800003600"));
    assert_eq!(
        Headers::of(&h),
        Some(Headers {
            used: 1200,
            remaining: 3800,
            limit: 5000,
            reset: 1_800_003_600
        })
    );
}
