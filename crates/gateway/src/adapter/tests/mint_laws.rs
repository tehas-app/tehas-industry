//! The laws of the credential the gateway mints (#1773 part c): the
//! `adapter` class, `/v1/mint/cycle` and `/v1/signin/exchange`, against a
//! fake that answers as GitHub's API and as the supplier at one loopback
//! address over the test CA. The paths it answers are the ones
//! github-client writes ([`installation_path`], [`access_tokens_path`]),
//! so this file writes none of GitHub's own.

use std::sync::atomic::{AtomicUsize, Ordering};

use github_client::app::{App, access_tokens_path, installation_path};
use serde_json::json;

use super::*;

/// The API host of the laws: one of the test certificate's names, and
/// listed with the credential, so `adapter` reaches it.
const API: &str = "supplier.test";
/// A host listed with the credential that is not GitHub's API.
const ELSEWHERE: &str = "other.supplier.test";
/// What the fake's installation grants: what a mint may ask, and no more.
const GRANTED: [(&str, &str); 4] = [
    ("contents", "read"),
    ("issues", "write"),
    ("metadata", "read"),
    ("pull_requests", "write"),
];
/// The expiry of every token the fake mints.
const EXPIRES: &str = "2999-01-01T00:00:00Z";
/// The words of every token the fake mints, before its number.
const MINTED: &str = "minted-token-";

/// How the fake answers a mint.
#[derive(Clone, Copy)]
enum Goes {
    /// A token, when the body asks no more than [`GRANTED`]; else 422.
    Minted,
    /// This status, with GitHub's message.
    Status(u16),
    /// A token, after longer than any deadline of the laws.
    Hang,
}

/// The test App: github-client's test key.
fn app() -> App {
    let pem = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../github-client/tests/fixtures/test-app-key.pem"),
    )
    .unwrap();
    App { id: 4242, pem }
}

/// The installation of each owner: acme 77, beta 88, any other 99.
fn installation_of(target: &str) -> u64 {
    if target == installation_path("acme/web").unwrap() {
        77
    } else if target == installation_path("beta/web").unwrap() {
        88
    } else {
        99
    }
}

fn is_mint(g: &Got) -> bool {
    g.method == "POST" && [77, 88, 99].iter().any(|i| g.target == access_tokens_path(*i))
}

fn is_lookup(g: &Got) -> bool {
    g.method == "GET" && g.target.ends_with("/installation")
}

/// The fake: GitHub's installation look up and mint as `goes` says, and
/// the supplier's `200` for anything else.
fn github(goes: Goes) -> Script {
    let minted = Arc::new(AtomicUsize::new(0));
    Script::Route(Arc::new(move |got: &Got| {
        let now = Duration::ZERO;
        let jwt = got
            .header("authorization")
            .is_some_and(|a| a.starts_with(b"Bearer eyJ"));
        if is_lookup(got) {
            if !jwt {
                return (401, Vec::new(), b"{}".to_vec(), now);
            }
            let id = installation_of(&got.target);
            let body = json!({"id": id}).to_string().into_bytes();
            return (200, json_headers("LOOKUP:1"), body, now);
        }
        if is_mint(got) {
            if !jwt {
                return (401, Vec::new(), b"{}".to_vec(), now);
            }
            let asked: serde_json::Value = serde_json::from_slice(&got.body).unwrap();
            let within = asked["permissions"].as_object().is_some_and(|p| {
                p.iter().all(|(name, level)| {
                    GRANTED.iter().any(|(n, l)| {
                        n == name && (level == *l || (level == "read" && *l == "write"))
                    })
                })
            });
            let delay = match goes {
                Goes::Status(s) => {
                    let body = json!({"message": "refused"}).to_string().into_bytes();
                    return (s, json_headers("MINT:refused"), body, now);
                }
                Goes::Hang => Duration::from_secs(30),
                Goes::Minted => now,
            };
            if !within {
                let body = json!({"message": "The permissions requested are not granted"});
                return (
                    422,
                    json_headers("MINT:422"),
                    body.to_string().into_bytes(),
                    now,
                );
            }
            let n = minted.fetch_add(1, Ordering::SeqCst) + 1;
            let body = json!({"token": format!("{MINTED}{n}"), "expires_at": EXPIRES});
            return (
                201,
                json_headers(&format!("MINT:{n}")),
                body.to_string().into_bytes(),
                delay,
            );
        }
        (
            200,
            json_headers("ABCD:1234:5678"),
            b"{\"items\":[1,2]}".to_vec(),
            now,
        )
    }))
}

fn json_headers(id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("content-type", "application/json".into()),
        ("x-github-request-id", id.into()),
    ]
}

/// The requests the fake saw that were forwarded, not GitHub's mint or
/// look up.
fn forwarded(sup: &Fake) -> Vec<Got> {
    sup.got
        .lock()
        .unwrap()
        .iter()
        .filter(|g| !is_mint(g) && !is_lookup(g))
        .cloned()
        .collect()
}

/// The bodies of the mints asked of the fake, in order.
fn mints(sup: &Fake) -> Vec<serde_json::Value> {
    sup.got
        .lock()
        .unwrap()
        .iter()
        .filter(|g| is_mint(g))
        .map(|g| serde_json::from_slice(&g.body).unwrap())
        .collect()
}

/// A factory's binding, for the laws.
fn bound(factory: &str, repo: &str, own_app: bool) -> Bound {
    Bound {
        factory: factory.into(),
        repo: repo.into(),
        origins: BTreeMap::from([
            (API.to_owned(), true),
            (ELSEWHERE.to_owned(), true),
            ("files.supplier.test".to_owned(), false),
        ]),
        own_app,
    }
}

/// A listener whose client a is acme-web (acme/web), b is beta-web
/// (beta/web) and c is solo-web (solo/web, its own App), minting with
/// `app` at the fake at `addr`, which answers as GitHub's API at [`API`]
/// and as every supplier.
async fn start_minting(addr: SocketAddr, app: Option<App>) -> Running {
    let dir = testing::TestDir::new("gateway-adapter-mint");
    let mut pins = Pins::new();
    pins.insert(pin_of("a"), bound("acme-web", "acme/web", false));
    pins.insert(pin_of("b"), bound("beta-web", "beta/web", false));
    pins.insert(pin_of("c"), bound("solo-web", "solo/web", true));
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        pins,
        app: None,
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier_at(addr));
    ready.minter = Arc::new(mint::Minter::new(app, API));
    let records = ready.records.clone();
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let local = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    Running {
        addr: local,
        records,
        _dir: dir,
    }
}

async fn send_as(run: &Running, letter: &str, text: &str) -> String {
    send(
        run.addr,
        client(&[&version::TLS13], Some(letter), ALPN_H1),
        text,
    )
    .await
    .unwrap()
}

fn adapter_get(target: &str, permissions: &str, deadline: &str) -> String {
    request(
        "GET",
        "adapter",
        target,
        &format!("Tehas-Permissions: {permissions}\r\n"),
        "",
        deadline,
    )
}

fn cycle(permissions: &str, deadline: &str) -> String {
    format!(
        "POST /v1/mint/cycle HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: req-c\r\n\
         Tehas-Deadline: {deadline}\r\nTehas-Permissions: {permissions}\r\n\
         Connection: close\r\n\r\n"
    )
}

fn signin(content_type: &str, body: &str) -> String {
    format!(
        "POST /v1/signin/exchange HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: req-s\r\n\
         Tehas-Deadline: {FAR}\r\nContent-Type: {content_type}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A path of the factory's repository on GitHub's API, as github-client
/// writes a repository's paths.
fn repo_path(repo: &str, rest: &str) -> String {
    installation_path(repo)
        .unwrap()
        .replace("/installation", rest)
}

fn soon(seconds: i64) -> String {
    (Utc::now() + chrono::Duration::seconds(seconds)).to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Every byte the listener wrote beside its records.
fn written(run: &Running) -> String {
    let mut all = String::new();
    for entry in std::fs::read_dir(run.records.parent().unwrap()).unwrap() {
        all.push_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap_or_default());
    }
    all
}

/// The secrets no answer and no record may hold: the App key's body, a
/// JSON web token's head, and a minted token.
#[track_caller]
fn holds_no_secret(what: &str, text: &str, token_too: bool) {
    let pem = app().pem;
    let key_line = pem.lines().nth(5).unwrap();
    assert!(!text.contains(key_line), "{what} holds the App key");
    assert!(!text.contains("eyJ"), "{what} holds a JSON web token");
    if token_too {
        assert!(!text.contains(MINTED), "{what} holds a minted token");
    }
}

#[tokio::test]
async fn adapter_mints_once_narrowed_and_forwards_with_that_token_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let target = format!("{API}{}", repo_path("acme/web", "/issues?state=open"));
    let got = send_a(&run, &adapter_get(&target, "issues:read contents:read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(body_of(&got), "{\"items\":[1,2]}");
    holds_no_secret("the answer", &got, true);
    assert_eq!(
        mints(&sup),
        [json!({"repositories": ["web"], "permissions": {"issues": "read", "contents": "read"}})],
        "one mint, of the factory's one repository and the permissions named"
    );
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1);
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token, and nothing of the factory's"
    );
    assert_eq!(out[0].header("host"), Some(API.as_bytes()));
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("adapter"));
    assert_eq!(l.request_id.as_deref(), Some("req-9"));
    assert_eq!(l.supplier_request_id.as_deref(), Some("ABCD:1234:5678"));
    assert_eq!(l.status, 200);
    holds_no_secret("the record", text, true);
    holds_no_secret("the records' folder", &written(&run), true);
}

#[tokio::test]
async fn adapter_never_takes_the_factorys_authorization() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let text = request(
        "GET",
        "adapter",
        &format!("{API}/items"),
        "Tehas-Permissions: issues:read\r\nAuthorization: Bearer factory-own\r\n",
        "",
        FAR,
    );
    let got = send_a(&run, &text).await;
    assert_eq!(status_of(&got), 400, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn a_token_is_kept_per_factory_and_exact_permission_set_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let acme = format!("{API}{}", repo_path("acme/web", "/issues"));
    let beta = format!("{API}{}", repo_path("beta/web", "/issues"));
    let auth = |sup: &Fake| {
        forwarded(sup)
            .last()
            .and_then(|g| g.header("authorization").map(<[u8]>::to_vec))
            .unwrap()
    };
    // The same set twice, in another order the second time: one mint.
    send_a(&run, &adapter_get(&acme, "issues:read contents:read", FAR)).await;
    send_a(&run, &adapter_get(&acme, "contents:read issues:read", FAR)).await;
    assert_eq!(mints(&sup).len(), 1, "the same set is kept");
    assert_eq!(auth(&sup), format!("Bearer {MINTED}1").into_bytes());
    // Another set of the same factory: a mint of its own.
    send_a(&run, &adapter_get(&acme, "issues:read", FAR)).await;
    assert_eq!(mints(&sup).len(), 2);
    assert_eq!(auth(&sup), format!("Bearer {MINTED}2").into_bytes());
    // The first set from another factory: never the first factory's token.
    let got = send_as(&run, "b", &adapter_get(&beta, "issues:read contents:read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 3);
    assert_eq!(auth(&sup), format!("Bearer {MINTED}3").into_bytes());
    assert_eq!(
        mints(&sup)[2],
        json!({"repositories": ["web"], "permissions": {"issues": "read", "contents": "read"}})
    );
    // A cycle's credential is never served from the adapter's keep, nor kept.
    for _ in 0..2 {
        let got = send_a(&run, &cycle("issues:read contents:read", FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
    }
    assert_eq!(mints(&sup).len(), 5);
}

#[tokio::test]
async fn a_mint_github_refuses_or_fails_is_a_named_error_with_nothing_sent() {
    for status in [401, 403, 404, 422, 500, 503] {
        let sup = fake("supplier", github(Goes::Status(status))).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let target = format!("{API}/items");
        let got = send_a(&run, &adapter_get(&target, "issues:read", FAR)).await;
        assert_eq!(status_of(&got), 502, "{status}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"), "{status}");
        assert!(forwarded(&sup).is_empty(), "{status}: nothing sent upstream");
        let got = send_a(&run, &cycle("contents:read", FAR)).await;
        assert_eq!(status_of(&got), 502, "{status}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"), "{status}");
        holds_no_secret("the answer", &got, true);
        let lines = lines(&run.records, 2).await;
        assert_eq!(lines[0].0.status, 502);
        assert_eq!(lines[1].0.class.as_deref(), Some("mint"));
        assert_eq!(lines[1].0.request_id.as_deref(), Some("req-c"));
    }
}

#[tokio::test]
async fn a_mint_past_the_deadline_is_cut_with_nothing_sent() {
    let sup = fake("supplier", github(Goes::Hang)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let started = std::time::Instant::now();
    let got = send_a(&run, &adapter_get(&format!("{API}/items"), "issues:read", &soon(3))).await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    let got = send_a(&run, &cycle("contents:read", &soon(3))).await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    assert!(started.elapsed() < Duration::from_secs(15), "cut at the deadline");
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
}

#[tokio::test]
async fn a_deadline_already_past_mints_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let past = "2000-01-01T00:00:00Z";
    for text in [
        adapter_get(&format!("{API}/items"), "issues:read", past),
        cycle("contents:read", past),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 503, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn a_permission_the_app_lacks_or_a_level_above_its_own_is_refused() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for permissions in ["administration:write", "contents:write", "issues:write secrets:read"] {
        let got = send_a(&run, &adapter_get(&format!("{API}/items"), permissions, FAR)).await;
        assert_eq!(status_of(&got), 502, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        let got = send_a(&run, &cycle(permissions, FAR)).await;
        assert_eq!(status_of(&got), 502, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        holds_no_secret("the answer", &got, true);
    }
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
    // Each asked exactly what was named, never a narrower set GitHub took.
    for body in mints(&sup) {
        assert_eq!(body["repositories"], json!(["web"]));
    }
}

#[tokio::test]
async fn another_repository_on_githubs_api_is_refused_before_a_mint() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for repo in ["beta/web", "acme/other", "ACME/other"] {
        let target = format!("{API}{}", repo_path(repo, "/issues"));
        let got = send_a(&run, &adapter_get(&target, "issues:read", FAR)).await;
        assert_eq!(status_of(&got), 403, "{repo}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("repository"), "{repo}");
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
    // The factory's own, in another case, passes.
    let target = format!("{API}{}", repo_path("ACME/Web", "/issues"));
    let got = send_a(&run, &adapter_get(&target, "issues:read", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
}

#[tokio::test]
async fn adapter_to_a_host_that_is_not_githubs_api_mints_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &adapter_get(&format!("{ELSEWHERE}/items"), "issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn a_factory_with_its_own_app_is_refused_by_name() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for text in [
        adapter_get(&format!("{API}/items"), "issues:read", FAR),
        cycle("contents:read", FAR),
        signin("application/json", "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb\"}"),
    ] {
        let got = send_as(&run, "c", &text).await;
        assert_eq!(status_of(&got), 503, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("own-app"));
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn without_an_app_nothing_is_minted() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, None).await;
    for text in [
        adapter_get(&format!("{API}/items"), "issues:read", FAR),
        cycle("contents:read", FAR),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 503, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    }
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn an_unknown_pin_mints_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let dir = testing::TestDir::new("gateway-adapter-mint-pin");
    let mut pins = Pins::new();
    pins.insert(pin_of("a"), bound("acme-web", "acme/web", false));
    let setup = Setup {
        listen: "127.0.0.1:0".parse().unwrap(),
        cert: fixture("server.pem"),
        key: fixture("server.key"),
        pins,
        app: None,
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier_at(sup.addr));
    ready.minter = Arc::new(mint::Minter::new(Some(app()), API));
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    let got = send(
        addr,
        client(&[&version::TLS13], Some("c"), ALPN_H1),
        &cycle("contents:read", FAR),
    )
    .await;
    refused_in_handshake(&got);
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn mint_cycle_answers_the_narrowed_token_and_its_expiry() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &cycle("contents:read issues:write", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(header_of(&got, "cache-control"), Some("no-store"));
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    assert_eq!(
        answer,
        json!({"token": format!("{MINTED}1"), "expires_at": EXPIRES})
    );
    assert_eq!(
        mints(&sup),
        [json!({"repositories": ["web"], "permissions": {"contents": "read", "issues": "write"}})]
    );
    assert!(forwarded(&sup).is_empty(), "a mint forwards nothing");
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("mint"));
    assert_eq!(l.request_id.as_deref(), Some("req-c"));
    assert_eq!(l.supplier_request_id.as_deref(), Some("MINT:1"));
    assert_eq!(l.status, 200);
    holds_no_secret("the record", text, true);
    holds_no_secret("the records' folder", &written(&run), true);
    holds_no_secret("the answer", &got, false);
}

#[tokio::test]
async fn signin_refuses_a_body_not_of_its_form_and_sends_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let good = "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb\"}";
    for (content_type, body) in [
        ("application/json", "{}"),
        ("application/json", "not json"),
        ("application/json", "[\"c0de\"]"),
        ("application/json", "{\"code\":\"c0de\"}"),
        ("application/json", "{\"redirect_uri\":\"https://a.test/cb\"}"),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb\",\"client_secret\":\"x\"}",
        ),
        ("application/json", "{\"code\":\"\",\"redirect_uri\":\"https://a.test/cb\"}"),
        ("application/json", "{\"code\":\"c 0\",\"redirect_uri\":\"https://a.test/cb\"}"),
        ("application/json", "{\"code\":7,\"redirect_uri\":\"https://a.test/cb\"}"),
        ("application/json", "{\"code\":\"c0de\",\"redirect_uri\":\"http://a.test/cb\"}"),
        ("application/x-www-form-urlencoded", "code=c0de&redirect_uri=x"),
        ("text/plain", good),
    ] {
        let got = send_a(&run, &signin(content_type, body)).await;
        assert_eq!(status_of(&got), 400, "{body}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"), "{body}");
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing sent");
    // The spec's form passes the form check; the exchange is not served
    // until github-client names its path.
    let got = send_a(&run, &signin("application/json", good)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing sent");
    assert!(!written(&run).contains("c0de"), "the code is never recorded");
}
