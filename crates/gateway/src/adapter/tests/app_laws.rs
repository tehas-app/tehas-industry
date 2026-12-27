//! The laws of the App question: the gateway's own `GET /v2/app`, answered
//! for real (#3100). The factory's adapter host asks it beside the mint to
//! learn what its App is and how far it reaches, and both sides test against
//! one sample: the repository of the row, the App's own account, the four
//! grants at their levels, and the state word. The answer is whole JSON with
//! the sample's keys, the release beside them, and no secret; the refusals stand apart as kinds to the last
//! byte, and what cannot be told fails closed.

use std::collections::BTreeMap;

use crate::adapter::app::installation_path;
use settings::view::LISTENER_NAME;
use sha2::{Digest, Sha256};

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
/// Every permission of the wide installation answer at a level GitHub
/// names: the wide holds six, `metadata` and `statuses` at levels no
/// reader knows.
const WIDE_KEPT: [(&str, &str); 5] = [
    ("actions", "read"),
    ("checks", "admin"),
    ("contents", "write"),
    ("issues", "write"),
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

/// The answer read back as the contract draws it: four keys, the release
/// where the listener holds one, and no other,
/// the levels as words.
#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Read {
    repository: String,
    account: Account,
    grants: BTreeMap<String, String>,
    state: String,
    adapter: Option<Named>,
}

/// The release whose stored queries are served, and its list's sha256.
#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    release: String,
    operations: String,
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
        adapter: None,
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
    assert_eq!(asks.len(), 3, "{asks:?}");
    assert_eq!(asks[0].target, app_target(), "the App's own comes first");
    assert_eq!(asks[1].target, bot_target(), "then the bot, unasked");
    assert_eq!(
        asks[2].target,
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

/// The answer of the listener as the product plans it names the release its
/// stored queries are of and the sha256 of that release's list: the bytes of
/// the list itself give the same sum, and the names and hashes in it are the
/// ones the listener serves by, so the sum is of no other list. A factory
/// whose installation is gone is told them too.
#[tokio::test]
async fn the_app_answer_names_the_release_and_the_checksum_of_its_list() {
    let list = std::fs::read(fixture("board-operations.json")).expect("the released list");
    let sum: String = Sha256::digest(&list)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let held: serde_json::Value = serde_json::from_slice(&list).expect("the list reads");
    let named: BTreeMap<String, String> = held["operations"]
        .as_array()
        .expect("its operations")
        .iter()
        .map(|op| {
            let word = |key: &str| op[key].as_str().expect("a word").to_owned();
            (word("name"), word("sha256"))
        })
        .collect();
    assert_eq!(named, shipped_operations(), "the list is the one served");
    let tag = port_site::entry::SHIPPED_PIN
        .lines()
        .find_map(|line| line.strip_prefix("tag "))
        .expect("the pin's tag");
    for goes in [Goes::Sample, Goes::Missing] {
        let (_sup, run) = shipped_over(goes).await;
        let got = send_a(&run, &app_ask("req-a", FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
        keys_written_in_order(
            body_of(&got),
            &["repository", "account", "grants", "state", "adapter"],
        );
        assert_eq!(
            read(&got).adapter,
            Some(Named {
                release: tag.to_owned(),
                operations: sum.clone(),
            }),
        );
        holds_no_secret("the answer", body_of(&got), true);
    }
}

/// The adapter host's own reader takes the answer with the release in it as
/// it takes the sample of the ports, which has none: the same facts, member
/// for member, and beside them that the gateway knows the words of the
/// containers' calls, and the release it names with the sum of its list.
#[tokio::test]
async fn the_hosts_reader_takes_the_answer_that_names_a_release() {
    use tehas_ports::{APP_ANSWER, Knows, read_app};
    let (_sup, run) = shipped_over(Goes::Sample).await;
    let got = send_a(&run, &app_ask("req-a", FAR)).await;
    let named = read(&got).adapter.expect("the answer names a release");
    let whole = read_app(body_of(&got).as_bytes(), "acme/web").expect("the host reads it");
    let mut sample = read_app(APP_ANSWER.as_bytes(), "acme/web").expect("the sample");
    assert!(!sample.container_words, "the sample names no release");
    sample.container_words = true;
    sample.knows = Some(Knows::new(named.release, named.operations));
    assert_eq!(whole, sample);
}

/// No refusal names the release, and a certificate the listener does not
/// know hears nothing at all: the release is told in the App answer alone.
#[tokio::test]
async fn the_release_is_told_in_no_refusal() {
    let tag = port_site::entry::released(port_site::entry::SHIPPED_PIN)
        .expect("the pin")
        .release;
    let (_sup, run) = shipped_over(Goes::AppStatus(401)).await;
    let refused = send_a(&run, &app_ask("req-a", FAR)).await;
    assert_eq!(status_of(&refused), 502, "{refused}");
    assert!(!refused.contains(&tag), "{refused}");
    let body = board_laws::board_body("NoSuchQuery", "query NoSuchQuery { viewer }", "{}");
    let ask = board_laws::board_post(&board_laws::persisted_target(), &body);
    let refused = send_a(&run, &ask).await;
    assert_eq!(status_of(&refused), 403, "{refused}");
    assert!(!refused.contains(&tag), "{refused}");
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

/// A `suspended_at` of a date-time answers not-installed, and the
/// gateway's own record line carries the suspended cause. A value that
/// names no date-time, and a field that is not there at all, tell
/// neither state: they fail closed.
#[tokio::test]
async fn a_suspended_installation_answers_not_installed_and_records_its_cause() {
    let (_sup, run, got) = asked(Goes::Suspension(Some("2026-12-19T00:00:00Z"))).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None, "not a refusal");
    let answer = read(&got);
    assert_eq!(answer.state, "not-installed");
    assert!(answer.grants.is_empty(), "a suspension grants nothing");
    let (seen, text) = lines(&run.records, 1).await.remove(0);
    assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 200));
    assert_eq!(seen.cause.as_deref(), Some("suspended"), "{text}");
    for goes in [Goes::Suspension(Some("pending")), Goes::Suspension(None)] {
        let (_sup, _run, got) = asked(goes).await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("app"));
    }
}

/// The sign-in refusal stands its kind end to end: the header word, the
/// status, and the record line naming GitHub's answer of the last ask.
/// The sign-in is the `401` of the two signed asks alone: it tells a
/// person that GitHub will not take the App's key. A `403` says
/// something else, and a `403` the spent rule catches is spent before
/// any of this.
#[tokio::test]
async fn the_signin_refusal_stands_its_kind_end_to_end() {
    for (goes, id, asks) in [
        (Goes::AppStatus(401), "APP:refused", 1),
        (Goes::InstallStatus(401), "LOOKUP:refused", 3),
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

/// A bare `403` says something other than the key turned away: a blocked
/// address, a policy. It ends as the `app` refusal on each of the three
/// asks, and so does a `401` on the bot's ask, which sends no credential
/// at all and can never be told the token was sent away.
#[tokio::test]
async fn a_bare_403_ends_as_the_app_refusal_and_a_401_of_the_bot_ask_too() {
    for (goes, id, asks) in [
        (Goes::AppStatus(403), "APP:refused", 1),
        (Goes::InstallStatus(403), "LOOKUP:refused", 3),
        (Goes::BotStatus(403), "BOT:refused", 2),
        (Goes::BotStatus(401), "BOT:refused", 2),
    ] {
        let (sup, run, got) = asked(goes).await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("app"));
        assert_eq!(sup.got.lock().unwrap().len(), asks, "asked no further");
        let (seen, _) = lines(&run.records, 1).await.remove(0);
        assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 502));
        assert_eq!(seen.request_id.as_deref(), Some("req-a"));
        assert_eq!(seen.supplier_request_id.as_deref(), Some(id));
        assert_eq!(seen.cause, None);
        holds_no_secret("the refusal", body_of(&got), true);
    }
}

/// The spent refusal keeps its kind and its `until`: one body, one key,
/// on `403` as on `429`. A `429` is spent whatever it names. A `403` is
/// spent when the remaining is zero or a `Retry-After` names a number:
/// the second kind of limit comes that way while the remaining is not
/// zero. Where the remaining is zero a reset names the moment, the
/// `Retry-After` beside it, and with neither the hour; where it is not
/// zero the `Retry-After` stands alone, the reset then belonging to
/// another budget. The bits name the headers the fake sends: 1 the reset
/// ten minutes ahead, 2 the `Retry-After` of thirty seconds, 4 the
/// remaining of zero, 8 the remaining of forty.
#[tokio::test]
async fn the_spent_refusal_keeps_its_until() {
    for (goes, id, left) in [
        (Goes::AppSpent(429, 5), "APP:refused", 590..=610),
        (Goes::InstallSpent(429, 5), "LOOKUP:refused", 590..=610),
        (Goes::AppSpent(429, 6), "APP:refused", 20..=45),
        (Goes::InstallSpent(429, 6), "LOOKUP:refused", 20..=45),
        (Goes::AppSpent(429, 4), "APP:refused", 3595..=3605),
        (Goes::InstallSpent(403, 6), "LOOKUP:refused", 20..=45),
        // The second kind: a `403` with a `Retry-After` while the
        // remaining is not zero is spent, on the `Retry-After`' seconds.
        (Goes::AppSpent(403, 10), "APP:refused", 20..=45),
        (Goes::InstallSpent(403, 10), "LOOKUP:refused", 20..=45),
        // A bare `429` with no rate headers at all is spent, the hour.
        (Goes::AppSpent(429, 0), "APP:refused", 3595..=3605),
        (Goes::InstallSpent(429, 0), "LOOKUP:refused", 3595..=3605),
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
        let got_left = until
            .signed_duration_since(Utc::now().fixed_offset())
            .num_seconds();
        assert!(left.contains(&got_left), "{left:?}: {got_left}");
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
        asks[2].target,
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
        pin_of("c"),
        Bound {
            factory: "delta-web".into(),
            repo: "broken".into(),
            origins: Some(listed()),
            own_app: false,
            row: false,
            workshop: false,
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
        released: None,
        settings_repo: None,
        shown: Shown::of(None),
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
        client(&[&version::TLS13], Some("c"), ALPN_H1),
        &app_ask("req-r", FAR),
    )
    .await
    .unwrap();
    assert_eq!(status_of(&got), 403, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("row"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing was asked");
}

/// An account without its login or its id is no answer: the App's own
/// look up names the slug, and the bot's its type and its id, or the
/// question fails closed there and the row is never asked.
#[tokio::test]
async fn an_account_without_its_login_or_its_id_is_no_answer() {
    for (goes, asks, id) in [
        (Goes::NoSlug, 1, "APP:1"),
        (Goes::NoBotId, 2, "BOT:1"),
        (Goes::BotType("User"), 2, "BOT:1"),
    ] {
        let (sup, run, got) = asked(goes).await;
        assert_eq!(status_of(&got), 502, "{got:?}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("app"));
        assert_eq!(sup.got.lock().unwrap().len(), asks, "the row was not asked");
        let (seen, _) = lines(&run.records, 1).await.remove(0);
        assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 502));
        assert_eq!(seen.supplier_request_id.as_deref(), Some(id));
    }
}

/// The three look ups dial only the row's reachable addresses: the two
/// of the App with the App's own token, the bot's with none, as the
/// site's small budget for asks without a credential is spent once. No
/// person's credential, no minted token, no mint.
#[tokio::test]
async fn the_look_ups_dial_only_the_row_s_host_with_the_app_s_own_token() {
    let (sup, _run, got) = asked(Goes::Sample).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let asks = sup.got.lock().unwrap().clone();
    assert_eq!(asks.len(), 3, "exactly the three look ups");
    for g in [&asks[0], &asks[2]] {
        assert!(as_app(g), "{} {} carried no App token", g.method, g.target);
        assert_eq!(g.header("host"), Some(API.as_bytes()));
        assert!(g.header("authorization").unwrap().len() > "Bearer ".len());
        assert!(g.header("user-agent").is_some());
    }
    assert_eq!(
        asks[1].header("authorization"),
        None,
        "the bot asks unsigned"
    );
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
/// stands with the whole sample in hand, and the release beside it.
#[tokio::test]
async fn the_app_question_walks_the_shipped_listener_to_the_whole_answer() {
    let (sup, run) = shipped_over(Goes::Sample).await;
    let got = send_a(&run, &app_ask("req-e", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let mut answer = read(&got);
    assert!(answer.adapter.take().is_some(), "{got}");
    assert_eq!(answer, sample_read("acme/web"));
    let (seen, _) = lines(&run.records, 1).await.remove(0);
    assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 200));
    assert_eq!(seen.request_id.as_deref(), Some("req-e"));
    assert_eq!(seen.supplier_request_id.as_deref(), Some("LOOKUP:1"));
    let asks = sup.got.lock().unwrap();
    assert_eq!(asks.len(), 3, "the three look ups and nothing else");
    assert!(
        as_app(&asks[0]) && as_app(&asks[2]),
        "the App's asks signed"
    );
    assert_eq!(asks[1].target, bot_target(), "the bot asked unasked");
    assert_eq!(asks[1].header("authorization"), None, "no signing");
    assert_eq!(
        asks[2].target,
        installation_path("acme/web").unwrap(),
        "the row's own installation on the shipped road"
    );
    assert_eq!(asks[0].header("host"), Some(shipped_api().as_bytes()));
}

/// The bot's id never changes for an App, so it is held for the life of
/// the process, keyed by slug: the second App question of the same
/// listener asks the site nothing, and the small budget for asks
/// without a credential is not spent by each setup.
#[tokio::test]
async fn the_bot_id_is_held_for_the_life_of_the_process_and_asks_once() {
    let sup = fake("supplier", github(Goes::Sample)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &app_ask("req-h1", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let got = send_a(&run, &app_ask("req-h2", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let asks = sup.got.lock().unwrap().clone();
    assert_eq!(asks.len(), 5, "{asks:?}");
    assert_eq!(
        asks.iter().filter(|g| g.target == bot_target()).count(),
        1,
        "the held id answers the second question"
    );
}

/// The slug is not among the required fields of the App's own look up:
/// an answer without it is refused as `app`, and no id is asked then.
#[tokio::test]
async fn an_answer_without_its_slug_refuses_and_asks_no_id() {
    let (sup, _run, got) = asked(Goes::NoSlug).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("app"));
    let asks = sup.got.lock().unwrap().clone();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert_eq!(asks[0].target, app_target(), "the App's own, refused");
    assert!(
        !asks.iter().any(|g| g.target == bot_target()),
        "no id was asked without a slug to name it by"
    );
}

/// The bot ask goes unsigned: no `Authorization` header stands on the
/// request the fake received. A signed one the fake would send away.
#[tokio::test]
async fn the_bot_ask_carries_no_authorization_header() {
    let (sup, _run, got) = asked(Goes::Sample).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let asks = sup.got.lock().unwrap().clone();
    let bot = asks
        .iter()
        .find(|g| g.target == bot_target())
        .expect("the bot was asked");
    assert_eq!(
        bot.header("authorization"),
        None,
        "the ask of the bot account carries no credential"
    );
}

/// The budget of the bot ask is spent as the signed asks' is: on `403`
/// as on `429`, a remaining of zero with a reset or a `Retry-After`
/// gives the spent refusal with its `until`, and with neither the hour.
#[tokio::test]
async fn a_spent_bot_ask_is_spent_with_its_until() {
    for (goes, left) in [
        (Goes::BotSpent(403, 5), 590..=610),
        (Goes::BotSpent(429, 6), 20..=45),
        (Goes::BotSpent(403, 4), 3595..=3605),
        (Goes::BotSpent(403, 10), 20..=45),
        (Goes::BotSpent(429, 0), 3595..=3605),
    ] {
        let (_sup, run, got) = asked(goes).await;
        assert_eq!(status_of(&got), 429, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("spent"));
        let words: Until = serde_json::from_str(body_of(&got)).expect("the spent body is one key");
        let until = DateTime::parse_from_rfc3339(&words.until).unwrap();
        let got_left = until
            .signed_duration_since(Utc::now().fixed_offset())
            .num_seconds();
        assert!(left.contains(&got_left), "{left:?}: {got_left}");
        let (seen, _) = lines(&run.records, 1).await.remove(0);
        assert_eq!((seen.class.as_deref(), seen.status), (Some("app"), 429));
        assert_eq!(seen.supplier_request_id.as_deref(), Some("BOT:refused"));
    }
}

/// The grants are what the form says: every permission the
/// installation's answer holds at a level GitHub names is handed on,
/// not the four fixed names; an unknown level still drops its
/// permission alone.
#[tokio::test]
async fn the_grants_hand_on_every_permission_the_installation_holds() {
    let (_sup, _run, got) = asked(Goes::Wide).await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer = read(&got);
    assert_eq!(answer.state, "installed");
    for (name, level) in WIDE_KEPT {
        assert_eq!(
            answer.grants.get(name).map(String::as_str),
            Some(level),
            "{name}"
        );
    }
    assert_eq!(answer.grants.len(), WIDE_KEPT.len(), "{:?}", answer.grants);
    assert_eq!(
        answer.grants.get("statuses"),
        None,
        "an unknown level drops its permission alone"
    );
}

/// The two halves of a repository's name go into a path as they are, so a
/// name with anything else in it is refused, in the gateway's own words.
#[test]
fn a_repository_is_two_plain_names_and_nothing_else() {
    for (good, halves) in [("o/n", ("o", "n")), ("a-b/c_d.e", ("a-b", "c_d.e"))] {
        assert_eq!(app::split_repo(good), Ok(halves));
    }
    for bad in [
        "", "o", "/n", "o/", "./n", "../n", "o/.", "o/..", "o/n/x", "o/n?x", "o/n#x", "o/%2e",
        "o/a b", "o\\n/x", "o/ä",
    ] {
        assert_eq!(
            app::split_repo(bad),
            Err("a repository is owner/name".to_owned()),
            "{bad:?}"
        );
    }
}
