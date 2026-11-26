//! GitHub's rate limit on an installation, as the ports' sites read it.
//! The workshop and the factories of an industry share one installation, so
//! once GitHub says its budget is spent, every request a site would make
//! with that installation's token only spends what the factories need. The
//! site holds those requests until the reset GitHub gave, and a caller says
//! so with [`spent`]'s reason.
//!
//! GitHub answers a spent budget two ways: a REST 403 or 429 with
//! `x-ratelimit-remaining: 0` or `retry-after`, and a GraphQL 200 whose
//! `errors` say `RATE_LIMITED`. REST, GraphQL and search have budgets of
//! their own, so each is held apart.

use crate::{Answer, HeaderMap};

/// What a spent budget's words say after the code host's name.
macro_rules! spent_words {
    () => {
        "rate limit for this app is spent"
    };
}
/// What an outage's words say after the code host's name.
macro_rules! unreachable_words {
    () => {
        "could not be reached"
    };
}

/// The words every reason of a held request starts with.
pub(crate) const SPENT: &str = concat!("GitHub's ", spent_words!());
/// The line a loop logs once a hold it said has ended.
pub const RENEWED: &str = "GitHub's rate limit for this app is renewed; reads go out again";
/// How long to hold when GitHub gives no reset, or one that is not ahead.
const WAIT_SECS: i64 = 60;
/// An installation's budget renews within the hour, so a later time is wrong.
const WAIT_MAX_SECS: i64 = 3600;

/// One of GitHub's budgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Budget {
    Rest,
    Graphql,
    Search,
}

impl Budget {
    /// The budget a request to `path`, under the API root, spends. Only
    /// the path's start says it, so an owner or a repository named `search`
    /// or `graphql` is still on the REST budget.
    pub fn of(path: &str) -> Budget {
        let path = path.split(['?', '#']).next().unwrap_or("");
        if path == "/graphql" {
            Budget::Graphql
        } else if path.starts_with("/search/") {
            Budget::Search
        } else {
            Budget::Rest
        }
    }
}

/// What an answer says of its budget.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    /// Nothing that holds the budget.
    Nothing,
    /// The answer is good, and it was the last the budget allowed: hold
    /// from now until this time.
    Last(i64),
    /// GitHub refused the request for the budget: hold until this time.
    Refused(i64),
}

fn number(headers: &HeaderMap, name: &str) -> Option<i64> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse().ok())
}

/// When the budget renews, as GitHub's headers say, at `now`.
fn until(headers: &HeaderMap, now: i64) -> i64 {
    number(headers, "retry-after")
        .map(|secs| now.saturating_add(secs))
        .or_else(|| number(headers, "x-ratelimit-reset"))
        .filter(|t| *t > now)
        .unwrap_or(now + WAIT_SECS)
        .min(now + WAIT_MAX_SECS)
}

/// Whether `body`'s bytes hold `word`, ASCII case aside. A cheap look before
/// an answer is read as JSON: most answers never name a rate limit.
pub(crate) fn mentions(body: &[u8], word: &str) -> bool {
    let word = word.as_bytes();
    body.windows(word.len())
        .any(|w| w.eq_ignore_ascii_case(word))
}

/// Whether a GraphQL answer's `errors` say the budget is spent.
fn graphql_limited(body: &[u8]) -> bool {
    if !mentions(body, "rate_limited") && !mentions(body, "rate limit") {
        return false;
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return false;
    };
    v["errors"].as_array().into_iter().flatten().any(|e| {
        e["type"].as_str() == Some("RATE_LIMITED")
            || e["message"]
                .as_str()
                .is_some_and(|m| m.to_ascii_lowercase().contains("rate limit"))
    })
}

/// What `answer`, to a request on `budget`, says of the budget at `now`.
pub(crate) fn said(answer: &Answer, budget: Budget, now: i64) -> Said {
    let headers = &answer.headers;
    let remaining = number(headers, "x-ratelimit-remaining");
    let refused = match answer.status {
        403 | 429 => {
            remaining == Some(0)
                || headers.contains_key("retry-after")
                || mentions(&answer.body, "rate limit")
        }
        200 if budget == Budget::Graphql => graphql_limited(&answer.body),
        _ => false,
    };
    if refused {
        Said::Refused(until(headers, now))
    } else if remaining == Some(0) && headers.contains_key("x-ratelimit-reset") {
        Said::Last(until(headers, now))
    } else {
        Said::Nothing
    }
}

/// The reason of a request held until `until`, seconds since the epoch.
pub fn spent(until: i64) -> String {
    spent_named("GitHub's", until)
}

/// [`spent`] with the code host named by `host_s`, its possessive
/// ("GitHub's", or "the code host's" for a reader whose words never name
/// the product).
pub fn spent_named(host_s: &str, until: i64) -> String {
    let day = until.rem_euclid(86_400);
    format!(
        "{host_s} {} until {:02}:{:02} UTC",
        spent_words!(),
        day / 3600,
        (day % 3600) / 60
    )
}

/// Whether `reason` is, or holds, the reason of a held request.
pub fn is_spent(reason: &str) -> bool {
    reason.contains(SPENT)
}

/// The words a reason holds when GitHub could not be reached in time
/// (`Outcome::Unavailable`: an outage, a timeout), which a caller writes
/// and a [`Notice`] reads as a passing failure.
pub const UNREACHABLE: &str = concat!("GitHub ", unreachable_words!());

/// [`UNREACHABLE`] with the code host named by `host` ("GitHub", or "the
/// code host" for a reader whose words never name the product).
pub fn unreachable_named(host: &str) -> String {
    format!("{host} {}", unreachable_words!())
}

/// What a loop that reads GitHub over and over logs of a hold or an
/// outage: each once when it starts and once when it ends, not on every
/// pass, so a code host that times out or holds the App's requests for an
/// hour makes one line, and one more when it answers again. An outage is
/// said again when its words change. Any other failure (a credential
/// GitHub no longer takes, a refusal, a project not found) is one an
/// operator must act on, so it is said on every pass, as in 1.x.
#[derive(Debug, Default)]
pub struct Notice {
    said: Option<Spoke>,
}

/// What a [`Notice`] last said and swallows a repeat of.
#[derive(Debug, PartialEq, Eq)]
enum Spoke {
    /// A hold of the App's requests (a spent budget), whatever its time.
    Hold,
    /// An outage or a timeout, by its reason.
    Outage(String),
}

/// What a [`Notice`] says when a pass works after an outage it said.
pub const WORKS_AGAIN: &str = "it works again";

impl Notice {
    /// The line to log for a pass that failed with `why`, if any: none when
    /// the last line said a hold, for any time, or the same outage.
    pub fn failed(&mut self, why: &str) -> Option<String> {
        let now = if is_spent(why) {
            Spoke::Hold
        } else if why.contains(UNREACHABLE) {
            Spoke::Outage(why.to_owned())
        } else {
            self.said = None;
            return Some(why.to_owned());
        };
        if self.said.as_ref() == Some(&now) {
            return None;
        }
        self.said = Some(now);
        Some(why.to_owned())
    }

    /// The line to log for a pass that worked: [`RENEWED`] after a hold
    /// this notice said, [`WORKS_AGAIN`] after an outage.
    pub fn worked(&mut self) -> Option<&'static str> {
        match self.said.take()? {
            Spoke::Hold => Some(RENEWED),
            Spoke::Outage(_) => Some(WORKS_AGAIN),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Bytes, HeaderValue};

    fn answer(status: u16, headers: &[(&'static str, &str)], body: &str) -> Answer {
        let mut h = HeaderMap::new();
        for (k, v) in headers {
            h.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        Answer {
            status,
            headers: h,
            body: Bytes::from(body.to_owned()),
        }
    }

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn a_rest_refusal_with_no_budget_left_holds_until_the_reset() {
        let reset = (NOW + 600).to_string();
        let a = answer(
            403,
            &[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", &reset),
            ],
            r#"{"message":"API rate limit exceeded for this installation."}"#,
        );
        assert_eq!(said(&a, Budget::Rest, NOW), Said::Refused(NOW + 600));
    }

    #[test]
    fn retry_after_is_taken_over_the_reset() {
        let a = answer(429, &[("retry-after", "30")], "{}");
        assert_eq!(said(&a, Budget::Rest, NOW), Said::Refused(NOW + 30));
    }

    #[test]
    fn a_secondary_limit_with_no_time_holds_a_minute() {
        let a = answer(
            403,
            &[],
            r#"{"message":"You have exceeded a secondary rate limit."}"#,
        );
        assert_eq!(said(&a, Budget::Rest, NOW), Said::Refused(NOW + 60));
    }

    #[test]
    fn a_403_that_is_not_the_limit_holds_nothing() {
        let a = answer(
            403,
            &[("x-ratelimit-remaining", "4000")],
            r#"{"message":"Resource not accessible by integration"}"#,
        );
        assert_eq!(said(&a, Budget::Rest, NOW), Said::Nothing);
    }

    #[test]
    fn a_graphql_rate_limited_error_holds() {
        let reset = (NOW + 120).to_string();
        let a = answer(
            200,
            &[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", &reset),
            ],
            r#"{"errors":[{"type":"RATE_LIMITED","message":"API rate limit already exceeded for this installation."}]}"#,
        );
        assert_eq!(said(&a, Budget::Graphql, NOW), Said::Refused(NOW + 120));
        let by_message = answer(
            200,
            &[],
            r#"{"errors":[{"message":"API rate limit exceeded"}]}"#,
        );
        assert_eq!(
            said(&by_message, Budget::Graphql, NOW),
            Said::Refused(NOW + 60)
        );
    }

    #[test]
    fn an_issue_that_talks_of_rate_limits_holds_nothing() {
        let a = answer(
            200,
            &[("x-ratelimit-remaining", "4000")],
            r#"{"data":{"repository":{"issues":{"nodes":[{"body":"the API rate limit is RATE_LIMITED"}]}}}}"#,
        );
        assert_eq!(said(&a, Budget::Graphql, NOW), Said::Nothing);
    }

    #[test]
    fn the_last_good_answer_holds_from_now() {
        let reset = (NOW + 300).to_string();
        let a = answer(
            200,
            &[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", &reset),
            ],
            "[]",
        );
        assert_eq!(said(&a, Budget::Rest, NOW), Said::Last(NOW + 300));
    }

    #[test]
    fn a_reset_past_the_hour_or_behind_now_is_bounded() {
        let far = answer(
            403,
            &[
                ("x-ratelimit-remaining", "0"),
                ("x-ratelimit-reset", "9999999999"),
            ],
            "{}",
        );
        assert_eq!(said(&far, Budget::Rest, NOW), Said::Refused(NOW + 3600));
        let behind = answer(
            403,
            &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1")],
            "{}",
        );
        assert_eq!(said(&behind, Budget::Rest, NOW), Said::Refused(NOW + 60));
    }

    #[test]
    fn budgets_are_told_apart_by_the_path() {
        assert_eq!(Budget::of("/graphql"), Budget::Graphql);
        assert_eq!(Budget::of("/search/issues?q=x"), Budget::Search);
        assert_eq!(Budget::of("/repos/o/r/issues?q=/graphql"), Budget::Rest);
    }

    #[test]
    fn an_owner_or_repository_named_like_a_budget_is_rest() {
        for path in [
            "/repos/search/web/issues",
            "/repos/o/search/issues?state=open",
            "/repos/o/r/search/x",
            "/repos/graphql/graphql",
            "/repos/o/graphql",
        ] {
            assert_eq!(Budget::of(path), Budget::Rest, "{path}");
        }
    }

    #[test]
    fn the_reason_names_the_time_in_utc() {
        // 2027-01-15T08:00:00Z, and five minutes and a few seconds past it.
        assert_eq!(
            spent(1_800_000_000 + 305),
            format!("{SPENT} until 08:05 UTC")
        );
        assert!(is_spent(&format!("the issues query: {}", spent(0))));
    }

    #[test]
    fn a_hold_is_said_once_when_it_starts_and_once_when_it_ends() {
        let mut n = Notice::default();
        let why = format!("the issues query: {}", spent(NOW));
        assert_eq!(n.failed(&why), Some(why.clone()));
        assert_eq!(n.failed(&why), None);
        assert_eq!(n.failed(&why), None);
        assert_eq!(n.worked(), Some(RENEWED));
        assert_eq!(n.worked(), None);
        assert_eq!(n.worked(), None);
    }

    /// An outage is said once while its words stand, again when they
    /// change, and once when a pass works. A failure an operator must act
    /// on is said on every pass.
    #[test]
    fn an_outage_is_said_once_and_a_failure_to_act_on_every_time() {
        let mut n = Notice::default();
        let down = format!("the open tickets' read: {UNREACHABLE}");
        assert_eq!(n.failed(&down), Some(down.clone()));
        assert_eq!(n.failed(&down), None);
        let other = format!("the closed issues' read: {UNREACHABLE}");
        assert_eq!(n.failed(&other), Some(other.clone()));
        let held = format!("the issues query: {}", spent(NOW));
        assert_eq!(n.failed(&held), Some(held.clone()));
        assert_eq!(
            n.failed(&format!("the issues query: {}", spent(NOW + 60))),
            None
        );
        assert_eq!(n.failed(&down), Some(down.clone()));
        assert_eq!(n.worked(), Some(WORKS_AGAIN));
        assert_eq!(n.worked(), None);
        let signed_out = "the open tickets' read: GitHub no longer takes the App's token";
        for _ in 0..3 {
            assert_eq!(n.failed(signed_out), Some(signed_out.to_owned()));
        }
        assert_eq!(n.worked(), None);
        assert_eq!(n.failed(&down), Some(down.clone()));
        assert_eq!(n.failed(signed_out), Some(signed_out.to_owned()));
        assert_eq!(n.failed(&down), Some(down));
    }
}
