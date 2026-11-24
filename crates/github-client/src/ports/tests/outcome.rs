//! GitHub's answers as outcomes, one row each: the status, the headers and
//! the body GitHub gives, the kind of request, and the outcome.

use tehas_ports::{At, Lost, Outcome, Passing, Pool, Refusal, Sent, Unread};

use super::super::outcome::{of, of_fault};
use super::super::pools::{Asked, GRAPHQL};
use super::super::wire::Fault;
use super::REPO_PATH;
use crate::{Answer, Bytes, HeaderMap, HeaderValue};

const NOW: i64 = 1_800_000_000;

fn answer(status: u16, headers: &[(&'static str, String)], body: &str) -> Answer {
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

fn spent_headers(reset: i64) -> Vec<(&'static str, String)> {
    vec![
        ("x-ratelimit-remaining", "0".to_owned()),
        ("x-ratelimit-reset", reset.to_string()),
    ]
}

fn spent(pool: Pool, until: i64) -> Result<(), Outcome> {
    Err(Outcome::Spent {
        pool,
        until: At::new(until),
    })
}

const SERVER: Outcome = Outcome::Unavailable {
    why: Passing::Server,
    sent: Sent::Maybe,
};

/// A status, its headers and body, the kind of request, and its outcome.
type Row = (
    u16,
    Vec<(&'static str, String)>,
    &'static str,
    Asked,
    Result<(), Outcome>,
);

#[test]
fn every_answer_maps_to_its_outcome() {
    let none: Vec<(&'static str, String)> = Vec::new();
    let secondary = r#"{"message":"You have exceeded a secondary rate limit. Please wait a few minutes before you try again."}"#;
    let retry = vec![("retry-after", "60".to_owned())];
    let table: Vec<Row> = vec![
        (200, none.clone(), "{}", Asked::Read, Ok(())),
        (201, none.clone(), "{}", Asked::Write, Ok(())),
        (204, none.clone(), "", Asked::Write, Ok(())),
        (304, none.clone(), "", Asked::Read, Ok(())),
        (
            400,
            none.clone(),
            r#"{"message":"Problems parsing JSON"}"#,
            Asked::Write,
            Err(Outcome::Refused(Refusal::Invalid)),
        ),
        (
            401,
            none.clone(),
            r#"{"message":"Bad credentials"}"#,
            Asked::Read,
            Err(Outcome::SignedOut),
        ),
        (
            403,
            none.clone(),
            r#"{"message":"Resource not accessible by integration"}"#,
            Asked::Write,
            Err(Outcome::Forbidden),
        ),
        (
            404,
            none.clone(),
            r#"{"message":"Not Found"}"#,
            Asked::Read,
            Err(Outcome::NotFound),
        ),
        (
            410,
            none.clone(),
            r#"{"message":"Issues are disabled"}"#,
            Asked::Read,
            Err(Outcome::NotFound),
        ),
        (
            409,
            none.clone(),
            r#"{"message":"Head branch was modified"}"#,
            Asked::Write,
            Err(Outcome::Conflict(Lost::Changed)),
        ),
        (
            422,
            none.clone(),
            r#"{"message":"Validation Failed","errors":[{"resource":"Label","code":"invalid","field":"color"}]}"#,
            Asked::Write,
            Err(Outcome::Refused(Refusal::Invalid)),
        ),
        (
            422,
            none.clone(),
            r#"{"message":"Validation Failed","errors":[{"resource":"Label","code":"already_exists","field":"name"}]}"#,
            Asked::Write,
            Err(Outcome::Refused(Refusal::Exists)),
        ),
        (500, none.clone(), "", Asked::Read, Err(SERVER)),
        (502, none.clone(), "<html>", Asked::Write, Err(SERVER)),
        (503, none.clone(), "", Asked::Mutation, Err(SERVER)),
        (
            418,
            none.clone(),
            "",
            Asked::Read,
            Err(Outcome::Unread(Unread::Malformed)),
        ),
        (
            301,
            none.clone(),
            "",
            Asked::Read,
            Err(Outcome::Unread(Unread::Malformed)),
        ),
        // The primary limits, each on its own pool.
        (
            403,
            spent_headers(NOW + 600),
            r#"{"message":"API rate limit exceeded for installation ID 77."}"#,
            Asked::Read,
            spent(Pool::Calls, NOW + 600),
        ),
        (
            403,
            spent_headers(NOW + 600),
            r#"{"message":"API rate limit exceeded for installation ID 77."}"#,
            Asked::Write,
            spent(Pool::Calls, NOW + 600),
        ),
        (
            403,
            spent_headers(NOW + 60),
            r#"{"message":"API rate limit exceeded"}"#,
            Asked::Search,
            spent(Pool::Search, NOW + 60),
        ),
        (
            403,
            spent_headers(NOW + 120),
            r#"{"message":"API rate limit exceeded for the app"}"#,
            Asked::App,
            spent(Pool::Calls, NOW + 120),
        ),
        (
            200,
            spent_headers(NOW + 900),
            r#"{"errors":[{"type":"RATE_LIMITED","message":"API rate limit already exceeded for this installation."}]}"#,
            Asked::Query,
            spent(Pool::Priced, NOW + 900),
        ),
        (
            429,
            vec![("retry-after", "30".to_owned())],
            "",
            Asked::Read,
            spent(Pool::Calls, NOW + 30),
        ),
        (
            429,
            none.clone(),
            "",
            Asked::Query,
            spent(Pool::Priced, NOW + 60),
        ),
        // The secondary limit stops writes on their own pool, and a read
        // on its primary one.
        (
            403,
            retry.clone(),
            secondary,
            Asked::Write,
            spent(Pool::Writes, NOW + 60),
        ),
        (
            403,
            retry.clone(),
            secondary,
            Asked::Mutation,
            spent(Pool::Writes, NOW + 60),
        ),
        (
            403,
            retry.clone(),
            secondary,
            Asked::Read,
            spent(Pool::Calls, NOW + 60),
        ),
        (
            403,
            retry.clone(),
            secondary,
            Asked::Query,
            spent(Pool::Priced, NOW + 60),
        ),
        // GraphQL: the error's type, read from the body.
        (
            200,
            none.clone(),
            r#"{"data":{"repository":{"id":"R_1"}}}"#,
            Asked::Query,
            Ok(()),
        ),
        (
            200,
            none.clone(),
            r#"{"data":{"repository":null},"errors":[{"type":"NOT_FOUND","path":["repository"],"message":"Could not resolve to a Repository with the name 'acme/gone'."}]}"#,
            Asked::Query,
            Err(Outcome::NotFound),
        ),
        (
            200,
            none.clone(),
            r#"{"data":null,"errors":[{"type":"FORBIDDEN","message":"Resource not accessible by integration"}]}"#,
            Asked::Mutation,
            Err(Outcome::Forbidden),
        ),
        (
            200,
            none.clone(),
            r#"{"data":null,"errors":[{"type":"UNPROCESSABLE","message":"Title can't be blank"}]}"#,
            Asked::Mutation,
            Err(Outcome::Refused(Refusal::Invalid)),
        ),
        (
            200,
            none.clone(),
            r#"{"data":{"addBlockedBy":null},"errors":[{"message":"An error occurred while adding the blocking issue to the issue. Validation failed: would create a cycle"}]}"#,
            Asked::Mutation,
            Err(Outcome::Refused(Refusal::Invalid)),
        ),
        (
            200,
            none.clone(),
            r#"{"data":{"repository":{"issues":null}},"errors":[{"type":"SOMETHING_NEW","message":"?"}]}"#,
            Asked::Query,
            Err(Outcome::Unread(Unread::Malformed)),
        ),
        (
            200,
            none.clone(),
            r#"{"errors":[{"type":"INTERNAL","message":"Something went wrong"}]}"#,
            Asked::Query,
            Err(SERVER),
        ),
        (
            200,
            none.clone(),
            "{}",
            Asked::Query,
            Err(Outcome::Unread(Unread::Malformed)),
        ),
        (
            200,
            none.clone(),
            "not json",
            Asked::Query,
            Err(Outcome::Unread(Unread::Malformed)),
        ),
        (
            502,
            none.clone(),
            r#"{"errors":[{"type":"NOT_FOUND"}]}"#,
            Asked::Query,
            Err(SERVER),
        ),
    ];
    for (status, headers, body, asked, want) in table {
        let got = of(&answer(status, &headers, body), asked, NOW);
        assert_eq!(got, want, "{status} {asked:?} {body}");
    }
}

#[test]
fn a_request_with_no_whole_answer_says_whether_it_went_out() {
    let table = [
        (
            Fault::Past,
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::No,
            },
        ),
        (
            Fault::NotSent,
            Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::No,
            },
        ),
        (Fault::BadToken, Outcome::SignedOut),
        (Fault::Unbuilt, Outcome::Refused(Refusal::Invalid)),
        (
            Fault::Lost,
            Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::Maybe,
            },
        ),
        (
            Fault::Late,
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            },
        ),
        (Fault::BrokeOff, Outcome::Unread(Unread::Malformed)),
        (Fault::Unrecorded, Outcome::Unread(Unread::Inconsistent)),
    ];
    for (fault, want) in table {
        assert_eq!(of_fault(fault), want, "{fault:?}");
    }
}

#[test]
fn each_kind_of_request_draws_on_its_pools() {
    use crate::Method;
    let table = [
        (
            Method::GET,
            format!("{REPO_PATH}/issues?page=2"),
            false,
            Asked::Read,
            &[Pool::Calls][..],
        ),
        (
            Method::POST,
            format!("{REPO_PATH}/issues"),
            false,
            Asked::Write,
            &[Pool::Calls, Pool::Writes],
        ),
        (
            Method::PATCH,
            format!("{REPO_PATH}/labels/x"),
            false,
            Asked::Write,
            &[Pool::Calls, Pool::Writes],
        ),
        (
            Method::POST,
            GRAPHQL.to_owned(),
            false,
            Asked::Query,
            &[Pool::Priced],
        ),
        (
            Method::POST,
            GRAPHQL.to_owned(),
            true,
            Asked::Mutation,
            &[Pool::Priced, Pool::Writes],
        ),
        (
            Method::GET,
            "/search/issues?q=x".to_owned(),
            false,
            Asked::Search,
            &[Pool::Search],
        ),
        (
            Method::POST,
            crate::app::access_tokens_path(77),
            false,
            Asked::App,
            &[Pool::Calls],
        ),
        (
            Method::GET,
            format!("{REPO_PATH}/installation"),
            false,
            Asked::App,
            &[Pool::Calls],
        ),
        (
            Method::GET,
            "/orgs/acme/installation".to_owned(),
            false,
            Asked::App,
            &[Pool::Calls],
        ),
        // A file named `installation` is the code host's, and a write.
        (
            Method::PUT,
            format!("{REPO_PATH}/contents/docs/installation"),
            false,
            Asked::Write,
            &[Pool::Calls, Pool::Writes],
        ),
        // A file whose path ends as GraphQL's does is the project's, a read.
        (
            Method::GET,
            format!("{REPO_PATH}/contents/search{GRAPHQL}"),
            false,
            Asked::Read,
            &[Pool::Calls],
        ),
    ];
    // GitHub's GraphQL endpoint, pinned once: the rows above build on it.
    assert_eq!(GRAPHQL, "/graphql");
    for (method, path, mutation, kind, pools) in table {
        let asked = Asked::of(&method, &path, mutation);
        assert_eq!(asked, kind, "{method} {path}");
        assert_eq!(asked.pools(), pools, "{method} {path}");
        assert_eq!(asked.writes(), pools.contains(&Pool::Writes));
    }
}
