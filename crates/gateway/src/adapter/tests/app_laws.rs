//! The laws of the App question: the gateway's own `GET /v2/app`, answered
//! for real (#3100). The factory's adapter host asks it beside the mint to
//! learn what its App is and how far it reaches, and both sides test against
//! one sample: the repository of the row, the App's own account, the four
//! grants at their levels, and the state word. The answer is whole JSON with
//! four keys and no secret; the refusals stand apart as kinds to the last
//! byte, and what cannot be told fails closed.

use std::collections::BTreeMap;

use crate::adapter::app::installation_path;
use settings::view::LISTENER_NAME;

use super::mint_laws::*;
use super::*;

/// The one sample both sides test against: a published App installed in
/// acme/web, granting the four permissions at the levels the factory needs.
const SAMPLE: &str = r#"{"repository":"acme/web","account":{"id":"9001","login":"tehas-factory[bot]"},"grants":{"contents":"write","issues":"write","metadata":"read","pull_requests":"write"},"state":"installed"}"#;
/// The four grants of that sample, in the order the sample writes them.
const SAMPLE_GRANTS: [(&str, &str); 4] = [
    ("contents", "write"),
    ("issues", "write"),
    ("metadata", "read"),
    ("pull_requests", "write"),
];

/// The App question, with request id `id` and deadline `deadline`.
pub(super) fn app_ask(id: &str, deadline: &str) -> String {
    format!(
        "GET /v2/app HTTP/1.1\r\nHost: localhost\r\n\
         Tehas-Request-Id: {id}\r\nTehas-Deadline: {deadline}\r\n\
         Connection: close\r\n\r\n"
    )
}

/// The answer read back as the contract draws it: four keys and no other,
/// the levels as words.
#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    repository: String,
    account: Account,
    grants: BTreeMap<String, String>,
    state: String,
}

/// The App's own account: both parts stand, or it is no answer.
#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Account {
    id: String,
    login: String,
}

/// The body of a spent refusal: one key, the moment to come back.
#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Until {
    until: String,
}

/// The sample read back for the row of `repo`.
fn sample_read(repo: &str) -> Read {
    Read {
        repository: repo.to_owned(),
        account: Account {
            id: BOT_ID.to_string(),
            login: format!("{SLUG}[bot]"),
        },
        grants: SAMPLE_GRANTS
            .iter()
            .map(|(n, l)| (n.to_string(), l.to_string()))
            .collect(),
        state: "installed".to_owned(),
    }
}

/// The answer body read as the contract draws it.
#[track_caller]
fn read(got: &str) -> Read {
    serde_json::from_str(body_of(got)).expect("the answer is the contract's object")
}

/// The listener asked as acme-web by one of the fake's shapes.
async fn asked(goes: Goes) -> (Fake, Running, String) {
    let sup = fake("supplier", github(goes)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &app_ask("req-a", FAR)).await;
    (sup, run, got)
}

/// The answer reads field for field against the one sample, and the two
/// look ups it cost are the App's own and the installation of the row.
#[tokio::test]
async fn the_app_answer_reads_field_for_field_against_the_one_sample() {
    let (sup, run, got) = asked(Goes::Sample).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(header_of(&got, "cache-control"), Some("no-store"));
    assert_eq!(
        header_of(&got, "x-github-request-id"),
        Some("LOOKUP:1"),
        "GitHub's request id rides the answer"
    );
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None);
    assert_eq!(body_of(&got), SAMPLE);
    keys_written_in_order(body_of(&got), &["repository", "account", "grants", "state"]);
    assert_eq!(read(&got), sample_read("acme/web"));
    let asks = sup.got.lock().unwrap().clone();
    assert_eq!(asks.len(), 2, "{asks:?}");
    assert_eq!(asks[0].target, app_target(), "the App's own comes first");
    assert_eq!(
        asks[1].target,
        installation_path("acme/web").unwrap(),
        "the installation of the row"
    );
    assert!(
        asks.iter().all(|g| g.method == "GET"),
        "the App question mints nothing"
    );
    let (seen, _) = lines(&run.records, 1).await.remove(0);
    assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 200));
    assert_eq!(seen.request_id.as_deref(), Some("req-a"));
    assert_eq!(seen.supplier_request_id.as_deref(), Some("LOOKUP:1"));
    assert_eq!((seen.host.as_deref(), seen.path.as_deref()), (None, None));
    assert_eq!(seen.cause, None);
}

/// The answer bytes hold no key, no token, no name of another project:
/// the row's own repository is the only one named.
#[tokio::test]
async fn the_answer_holds_no_key_no_token_and_no_name_of_another_project() {
    let (sup, run, got) = asked(Goes::Sample).await;
    assert_eq!(status_of(&got), 200, "{got}");
    holds_no_secret("the answer", body_of(&got), true);
    for other in ["beta/web", "solo/web", "other/web"] {
        assert!(!body_of(&got).contains(other), "the answer names {other}");
    }
    key_went_nowhere(&sup, &run);
}

/// Not installed is a `200` with the state word, never a refusal: the
/// App stands, only this repository holds no installation of it.
#[tokio::test]
async fn not_installed_answers_the_state_word_as_a_200_not_a_refusal() {
    let (_sup, run, got) = asked(Goes::Missing).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None, "not a refusal");
    let answer = read(&got);
    assert_eq!(answer.state, "not-installed");
    assert!(answer.grants.is_empty(), "nothing is granted");
    assert_eq!(answer.repository, "acme/web");
    assert_eq!(answer.account.login, format!("{SLUG}[bot]"));
    let (seen, _) = lines(&run.records, 1).await.remove(0);
    assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 200));
    assert_eq!(seen.supplier_request_id.as_deref(), Some("LOOKUP:404"));
    assert_eq!(seen.cause, None);
}

/// A suspended installation answers not-installed, and the gateway's own
/// record line carries the suspended cause. A word nobody knows cannot be
/// told as either state: it fails closed.
#[tokio::test]
async fn a_suspended_installation_answers_not_installed_and_records_its_cause() {
    let (_sup, run, got) = asked(Goes::Suspension("suspended")).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None, "not a refusal");
    let answer = read(&got);
    assert_eq!(answer.state, "not-installed");
    assert!(answer.grants.is_empty(), "a suspension grants nothing");
    let (seen, text) = lines(&run.records, 1).await.remove(0);
    assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 200));
    assert_eq!(seen.cause.as_deref(), Some("suspended"), "{text}");
    let (_sup, _run, got) = asked(Goes::Suspension("pending")).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("app"));
}

/// The sign-in refusal stands its kind end to end: the header word, the
/// status, and the record line naming GitHub's answer of the last ask.
#[tokio::test]
async fn the_signin_refusal_stands_its_kind_end_to_end() {
    for (goes, id, asks) in [
        (Goes::AppStatus(401), "APP:refused", 1),
        (Goes::InstallStatus(401), "LOOKUP:refused", 2),
    ] {
        let (sup, run, got) = asked(goes).await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("signin"));
        assert_eq!(sup.got.lock().unwrap().len(), asks, "asked no further");
        let (seen, _) = lines(&run.records, 1).await.remove(0);
        assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 502));
        assert_eq!(seen.request_id.as_deref(), Some("req-a"));
        assert_eq!(seen.supplier_request_id.as_deref(), Some(id));
        assert_eq!(seen.cause, None);
        holds_no_secret("the refusal", body_of(&got), true);
    }
}

/// The spent refusal keeps its kind and its `until`: one body, one key, a
/// moment ahead drawn from the answer's `Retry-After`.
#[tokio::test]
async fn the_spent_refusal_keeps_its_until() {
    for (goes, id) in [
        (Goes::AppStatus(429), "APP:refused"),
        (Goes::InstallStatus(429), "LOOKUP:refused"),
    ] {
        let (_sup, run, got) = asked(goes).await;
        assert_eq!(status_of(&got), 429, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("spent"));
        let words: Until = serde_json::from_str(body_of(&got)).expect("the spent body is one key");
        assert!(
            words.until.len() == 20 && words.until.ends_with('Z'),
            "{}",
            words.until
        );
        let until = DateTime::parse_from_rfc3339(&words.until).unwrap();
        let left = until
            .signed_duration_since(Utc::now().fixed_offset())
            .num_seconds();
        assert!(
            (20..=45).contains(&left),
            "the fake's thirty seconds: {left}"
        );
        let (seen, _) = lines(&run.records, 1).await.remove(0);
        assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 429));
        assert_eq!(seen.request_id.as_deref(), Some("req-a"));
        assert_eq!(seen.supplier_request_id.as_deref(), Some(id));
    }
}

/// An unknown field of GitHub's answers is taken and spoils nothing, and an
/// unknown level drops that permission alone: the rest stand.
#[tokio::test]
async fn an_unknown_field_is_taken_and_an_unknown_level_drops_its_permission_alone() {
    let (_sup, _run, got) = asked(Goes::UnknownField).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(body_of(&got), SAMPLE, "the unknown fields never reach it");
    let (_sup, _run, got) = asked(Goes::UnknownLevel).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer = read(&got);
    assert_eq!(answer.state, "installed");
    assert_eq!(answer.grants.len(), 3, "{:?}", answer.grants);
    assert_eq!(answer.grants.get("metadata"), None, "dropped alone");
    assert_eq!(
        answer.grants.get("contents").map(String::as_str),
        Some("write")
    );
    assert_eq!(
        answer.grants.get("issues").map(String::as_str),
        Some("write")
    );
    assert_eq!(
        answer.grants.get("pull_requests").map(String::as_str),
        Some("write")
    );
}

/// The answer names only the row's own repository: asked as another
/// factory, it names that row and no other, and looks that row up alone.
#[tokio::test]
async fn the_answer_names_only_the_row_s_own_repository() {
    let sup = fake("supplier", github(Goes::Sample)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_as(&run, "b", &app_ask("req-b", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(body_of(&got), SAMPLE.replace("acme/web", "beta/web"));
    assert!(!body_of(&got).contains("acme"), "another row is not named");
    let asks = sup.got.lock().unwrap();
    assert_eq!(
        asks[1].target,
        installation_path("beta/web").unwrap(),
        "the row's own installation"
    );
}

/// A row that holds no `owner/name` is refused before any App token is
/// signed and before any request leaves the listener.
#[tokio::test]
async fn a_row_that_holds_no_project_is_refused_before_anything_is_asked() {
    let sup = fake("supplier", github(Goes::Sample)).await;
    let dir = testing::TestDir::new("gateway-adapter-app-row");
    let mut pins = Pins::new();
    pins.insert(
        pin_of("d"),
        Bound {
            factory: "delta-web".into(),
            repo: "broken".into(),
            origins: listed(),
            own_app: false,
            row: false,
        },
    );
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        name: LISTENER_NAME.to_owned(),
        pins,
        by_factory: BTreeMap::new(),
        rows: None,
        app: None,
        client: None,
        key_missing: None,
        table: None,
        entry_origins: None,
        operations: None,
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier_at(sup.addr));
    let holder = Arc::new(Holder::new(Some(app()), None));
    ready.minter = Arc::new(Minter::new(holder, API));
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    let got = send(
        addr,
        client(&[&version::TLS13], Some("d"), ALPN_H1),
        &app_ask("req-r", FAR),
    )
    .await
    .unwrap();
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("row"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing was asked");
}

/// An account without its login or its id is no answer: the App's own
/// look up names both, or the question fails closed at the first ask.
#[tokio::test]
async fn an_account_without_its_login_or_its_id_is_no_answer() {
    for goes in [Goes::NoBotId, Goes::NoSlug] {
        let (sup, run, got) = asked(goes).await;
        assert_eq!(status_of(&got), 502, "{got:?}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("app"));
        assert_eq!(sup.got.lock().unwrap().len(), 1, "the row was not asked");
        let (seen, _) = lines(&run.records, 1).await.remove(0);
        assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 502));
        assert_eq!(seen.supplier_request_id.as_deref(), Some("APP:1"));
    }
}

/// The two look ups dial only the row's reachable addresses with the
/// App's own token: no person's credential, no minted token, no mint.
#[tokio::test]
async fn the_look_ups_dial_only_the_row_s_host_with_the_app_s_own_token() {
    let (sup, _run, got) = asked(Goes::Sample).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let asks = sup.got.lock().unwrap().clone();
    assert_eq!(asks.len(), 2, "exactly the two look ups");
    for g in &asks {
        assert!(as_app(g), "{} {} carried no App token", g.method, g.target);
        assert_eq!(g.header("host"), Some(API.as_bytes()));
        assert!(g.header("authorization").unwrap().len() > "Bearer ".len());
        assert!(g.header("user-agent").is_some());
    }
    let seen = seen_bytes(&sup);
    assert!(
        !seen.contains(PERSON_TOKEN),
        "a person's credential went out"
    );
    assert!(!seen.contains(MINTED), "a minted token went out");
}

/// A listener without its App answers the question not-served, as it
/// answers the mint routes, and asks nothing.
#[tokio::test]
async fn without_an_app_the_app_question_is_not_served() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, None).await;
    let got = send_a(&run, &app_ask("req-n", FAR)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    assert!(sup.got.lock().unwrap().is_empty());
    let (seen, _) = lines(&run.records, 1).await.remove(0);
    assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 503));
}

/// End to end on the shipped plan: the question crosses the listener's
/// own road, both look ups go under the call's request id, and the caller
/// stands with the whole sample in hand.
#[tokio::test]
async fn the_app_question_walks_the_shipped_listener_to_the_whole_answer() {
    let sup = fake("supplier", github(Goes::Sample)).await;
    let run = start_shipped(sup.addr).await;
    let got = send_a(&run, &app_ask("req-e", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(body_of(&got), SAMPLE);
    let (seen, _) = lines(&run.records, 1).await.remove(0);
    assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 200));
    assert_eq!(seen.request_id.as_deref(), Some("req-e"));
    assert_eq!(seen.supplier_request_id.as_deref(), Some("LOOKUP:1"));
    let asks = sup.got.lock().unwrap();
    assert_eq!(asks.len(), 2, "the two look ups and nothing else");
    assert!(asks.iter().all(as_app));
    assert_eq!(
        asks[1].target,
        installation_path("acme/web").unwrap(),
        "the row's own installation on the shipped road"
    );
    assert_eq!(asks[0].header("host"), Some(shipped_api().as_bytes()));
}
