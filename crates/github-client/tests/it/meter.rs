//! The count of what the App's requests cost: the names it counts under, the
//! cost asked of a query and read from its answer, and the lines a window
//! gives.

use github_client::limit::Budget;
use github_client::meter::{
    self, Headers, Meter, Use, cost_of, counted_name, others, rest_name, with_cost,
};
use github_client::{HeaderMap, HeaderValue};

const NOW: i64 = 1_800_000_000;

fn call(points: u64) -> Use {
    Use {
        calls: 1,
        points,
        hits: 0,
    }
}

fn headers(used: i64, reset: i64) -> Option<Headers> {
    Some(Headers {
        used,
        remaining: 5000 - used,
        limit: 5000,
        reset,
    })
}

#[test]
fn a_query_is_asked_its_cost_and_a_mutation_is_not() {
    let q = "query($owner: String!, $after: String) {\n  repository(owner: $owner) { issues(first: 50, orderBy: {field: CREATED_AT}) { nodes { number } } } }";
    let asked = with_cost(q).unwrap();
    assert!(
        asked.starts_with(
            "query($owner: String!, $after: String) { rateLimit { cost remaining resetAt }\n  repository("
        ),
        "{asked}"
    );
    assert_eq!(
        with_cost("{ viewer { login } }").unwrap(),
        "{ rateLimit { cost remaining resetAt } viewer { login } }"
    );
    assert_eq!(
        with_cost("mutation($a: ID!) { x(input: {a: $a}) { y } }"),
        None
    );
    assert_eq!(with_cost("  mutation { x }"), None);
    assert_eq!(with_cost("query { rateLimit { cost } }"), None);
    assert_eq!(
        with_cost("fragment F on Issue { number } query { x }"),
        None
    );
}

#[test]
fn a_default_value_with_braces_is_passed_over() {
    let q = r#"query($by: IssueOrder = {field: CREATED_AT}, $s: String = "a{b") { x }"#;
    assert_eq!(
        with_cost(q).unwrap(),
        r#"query($by: IssueOrder = {field: CREATED_AT}, $s: String = "a{b") { rateLimit { cost remaining resetAt } x }"#
    );
}

#[test]
fn the_cost_is_read_from_the_answer() {
    let body = br#"{"data":{"rateLimit":{"cost":6,"remaining":4000,"resetAt":"2027-01-15T09:00:00Z"},"repository":{}}}"#;
    assert_eq!(cost_of(body), Some(6));
    let spaced = br#"{ "data" : { "rateLimit" : { "cost" : 3 } } }"#;
    assert_eq!(cost_of(spaced), Some(3));
    // An issue's text that names it is inside a string, its quotes escaped.
    let text = br#"{"data":{"repository":{"body":"see \"rateLimit\": {\"cost\": 99}"}}}"#;
    assert_eq!(cost_of(text), None);
    assert_eq!(cost_of(br#"{"errors":[{"message":"x"}]}"#), None);
}

#[test]
fn digits_count_as_one_caller() {
    assert_eq!(counted_name("type of #12"), "type of #N");
    assert_eq!(
        counted_name("blocked by link of #7"),
        "blocked by link of #N"
    );
    assert_eq!(counted_name("issues query"), "issues query");
}

#[test]
fn a_rest_request_is_named_by_its_kinds_alone() {
    assert_eq!(
        rest_name(
            "GET",
            "/repos/acme/acme-web/issues/12/comments?per_page=100"
        ),
        "GET /repos/:repo/issues/:n/comments"
    );
    assert_eq!(
        rest_name("GET", "/repos/acme/acme-web/milestones?state=all&page=2"),
        "GET /repos/:repo/milestones"
    );
    assert_eq!(
        rest_name("GET", "/repos/acme/acme-web/git/ref/heads/some-branch"),
        "GET /repos/:repo/git/ref/heads/:x"
    );
    assert_eq!(
        rest_name("GET", "/repos/acme/acme-web/contents/docs/a.md?ref=abc"),
        "GET /repos/:repo/contents"
    );
    assert_eq!(
        rest_name(
            "GET",
            "/repos/acme/acme-web/collaborators/someone/permission"
        ),
        "GET /repos/:repo/collaborators/:x/permission"
    );
    assert_eq!(
        rest_name("POST", "/app/installations/42/access_tokens"),
        "POST /app/installations/:n/access_tokens"
    );
    assert_eq!(rest_name("POST", "/graphql"), "graphql request");
}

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

#[test]
fn a_window_is_summed_up_when_the_reset_moves_on() {
    let mut m = Meter::new();
    let reset = NOW + 1800;
    assert!(
        m.record(
            "acme",
            Budget::Graphql,
            "issues query",
            call(6),
            headers(100, reset),
            NOW
        )
        .is_empty()
    );
    assert!(
        m.record(
            "acme",
            Budget::Graphql,
            "issues query",
            call(6),
            headers(150, reset),
            NOW + 60
        )
        .is_empty()
    );
    let hit = Use {
        calls: 0,
        points: 0,
        hits: 1,
    };
    assert!(
        m.record("acme", Budget::Graphql, "issues query", hit, None, NOW + 61)
            .is_empty()
    );
    assert!(
        m.record(
            "acme",
            Budget::Graphql,
            "review read",
            call(2),
            headers(160, reset),
            NOW + 90
        )
        .is_empty()
    );
    assert_eq!(
        m.usage("acme", Budget::Graphql)["issues query"],
        Use {
            calls: 2,
            points: 12,
            hits: 1
        }
    );
    // Another owner and another budget are counted apart.
    assert!(
        m.record("other", Budget::Rest, "GET /user", call(1), None, NOW + 90)
            .is_empty()
    );
    let lines = m.record(
        "acme",
        Budget::Graphql,
        "issues query",
        call(6),
        headers(6, reset + 3600),
        reset + 10,
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line = &lines[0];
    assert!(
        line.starts_with("github budget: acme graphql as the app, window to "),
        "{line}"
    );
    assert!(
        line.contains("this process spent 14 points in 3 calls, 1 hits"),
        "{line}"
    );
    assert!(
        line.contains("GitHub counted 160 of 5000 with 4840 left, 146 by others"),
        "{line}"
    );
    assert!(
        line.contains(
            "top: issues query 12 points (2 calls, 1 hits), review read 2 points (1 calls, 0 hits)"
        ),
        "{line}"
    );
    // The new window starts from the request that began it.
    assert_eq!(m.usage("acme", Budget::Graphql)["issues query"], call(6));
    assert!(!m.usage("acme", Budget::Graphql).contains_key("review read"));
}

#[test]
fn an_hour_without_a_new_window_is_summed_up_too() {
    let mut m = Meter::new();
    assert!(
        m.record(
            "acme",
            Budget::Rest,
            "GET /repos/:repo/tags",
            call(1),
            None,
            NOW
        )
        .is_empty()
    );
    let lines = m.record(
        "acme",
        Budget::Rest,
        "GET /repos/:repo/tags",
        call(1),
        None,
        NOW + meter::SUMMARY_EVERY_SECS,
    );
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].contains("GitHub said nothing of the budget"),
        "{}",
        lines[0]
    );
}

#[test]
fn the_low_line_is_said_once_a_window() {
    let mut m = Meter::new();
    let reset = NOW + 600;
    assert!(
        m.record(
            "acme",
            Budget::Graphql,
            "issues query",
            call(6),
            headers(4400, reset),
            NOW
        )
        .is_empty()
    );
    let lines = m.record(
        "acme",
        Budget::Graphql,
        "issues query",
        call(6),
        headers(4501, reset),
        NOW + 1,
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].starts_with("github budget low: acme graphql as the app: 499 of 5000 left until "),
        "{}",
        lines[0]
    );
    assert!(
        lines[0].contains("this process spent 12 points of the 4501 counted, 4489 by others"),
        "{}",
        lines[0]
    );
    assert!(
        m.record(
            "acme",
            Budget::Graphql,
            "issues query",
            call(6),
            headers(4600, reset),
            NOW + 2
        )
        .is_empty()
    );
    // A new window may be low again.
    let lines = m.record(
        "acme",
        Budget::Graphql,
        "issues query",
        call(6),
        headers(4800, reset + 3600),
        reset + 1,
    );
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[1].starts_with("github budget low: "), "{}", lines[1]);
}

#[test]
fn others_never_go_below_none() {
    assert_eq!(others(100, 40), 60);
    assert_eq!(others(10, 40), 0);
    assert_eq!(others(-1, 0), 0);
}

#[test]
fn the_app_and_a_person_are_counted_in_windows_of_their_own() {
    use github_client::meter::who;
    let app = who("ghs_installationtoken");
    let alice = who("ghu_alicestoken");
    let bob = who("ghu_bobstoken");
    assert_eq!(app.1, "the app");
    assert_eq!(alice.1, "a person");
    assert_ne!(alice.0, bob.0, "two people's budgets are apart");
    assert!(!alice.0.contains("alicestoken"), "no token in the key");
    let mut m = Meter::new();
    let app_reset = NOW + 1800;
    let person_reset = NOW + 3000;
    // Answers for the app and for a person come in turn, each with its own
    // reset: neither ends the other's window, so no line is said.
    for i in 0..6 {
        let (w, reset) = if i % 2 == 0 {
            (&app, app_reset)
        } else {
            (&alice, person_reset)
        };
        let lines = m.record_as(
            "acme",
            Budget::Graphql,
            (&w.0, w.1),
            "issues query",
            call(3),
            headers(100 + i, reset),
            NOW + i,
        );
        assert!(lines.is_empty(), "{lines:?}");
    }
    // A person's own window ends with a line that says whose it was.
    let lines = m.record_as(
        "acme",
        Budget::Graphql,
        (&alice.0, alice.1),
        "issues query",
        call(3),
        headers(3, person_reset + 3600),
        person_reset + 5,
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("graphql as a person, window"),
        "{}",
        lines[0]
    );
    assert!(!lines[0].contains("alicestoken"), "{}", lines[0]);
}

#[test]
fn two_installations_on_one_owner_keep_a_window_each() {
    // Two apps installed on one organisation answer in turn, each with the
    // reset of its own budget: neither ends the other's window, a low line
    // is said once for each, and each is summed up once its reset passes.
    let mut m = Meter::new();
    let first = NOW + 600;
    let second = NOW + 1800;
    let mut low = 0;
    for i in 0..40 {
        let (used, reset) = if i % 2 == 0 {
            (4520 + i, first)
        } else {
            (100 + i, second)
        };
        let lines = m.record(
            "acme",
            Budget::Graphql,
            "issues query",
            call(3),
            headers(used, reset),
            NOW + i,
        );
        assert!(
            lines.iter().all(|l| l.starts_with("github budget low: ")),
            "{lines:?}"
        );
        low += lines.len();
    }
    assert_eq!(low, 1, "one low line, for the window that is low");
    let lines = m.record(
        "acme",
        Budget::Graphql,
        "issues query",
        call(3),
        headers(5, first + 3600),
        first + 1,
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("this process spent 60 points in 20 calls"),
        "{}",
        lines[0]
    );
    let lines = m.record(
        "acme",
        Budget::Graphql,
        "issues query",
        call(3),
        headers(6, first + 3600),
        second + 1,
    );
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("this process spent 60 points in 20 calls"),
        "{}",
        lines[0]
    );
}
