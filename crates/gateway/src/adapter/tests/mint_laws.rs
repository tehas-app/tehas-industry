//! The laws of the credential the gateway mints (#1773 part c): the
//! `adapter` class, `/v1/mint/cycle` and `/v1/signin/exchange`, against a
//! fake that answers as GitHub's API and as the supplier at one loopback
//! address over the test CA. A request that carries the App's JSON web
//! token is GitHub's look up (a `GET`) or its mint (a `POST`); any other is
//! a forwarded one. The repository paths are github-client's
//! ([`installation_path`]) and the two routes off a repository are the
//! adapter's ([`GRAPHQL_PATH`], [`ISSUE_SEARCH_PATH`]), so this file
//! writes none of GitHub's paths in the clear.

use std::sync::atomic::{AtomicUsize, Ordering};

use github_client::app::{App, installation_path};
use serde_json::json;

use super::*;

/// The API host of the laws: one of the test certificate's names, and
/// listed with the credential, so `adapter` reaches it.
const API: &str = "supplier.test";
/// A host listed with the credential that is not GitHub's API.
const ELSEWHERE: &str = "other.supplier.test";
/// What the fake's installation grants: what a mint may ask, and no more.
const GRANTED: [(&str, &str); 7] = [
    ("checks", "write"),
    ("contents", "write"),
    ("issues", "read"),
    ("members", "read"),
    ("metadata", "read"),
    ("organization_administration", "write"),
    ("pull_requests", "write"),
];
/// The expiry of every token the fake mints, but a short one's.
const EXPIRES: &str = "2999-01-01T00:00:00Z";
/// The words of every token the fake mints, before its number.
const MINTED: &str = "minted-token-";
/// The GitHub id the fake gives each repository of a mint's answer, the
/// number GitHub puts in `repositories` beside `name` and `full_name`.
const REPOSITORY_ID: u64 = 123_456_789;

/// How the fake answers a mint.
#[derive(Clone, Copy)]
enum Goes {
    /// A token, when the body asks no more than [`GRANTED`]; else 422.
    Minted,
    /// A token that expires in five minutes.
    Short,
    /// A token GitHub says reaches more than was asked.
    Wider,
    /// This status, with GitHub's message.
    Status(u16),
    /// A token, after longer than any deadline of the laws.
    Hang,
    /// A token whose answer names no repositories.
    Unlisted,
    /// A token whose answer says it reaches every repository of the
    /// installation.
    Every,
    /// A token, in an answer of a content coding other than identity.
    Gzip,
    /// The installation's look up answered in a content coding other than
    /// identity.
    LookupGzip,
    /// A token whose answer lists its repositories twice.
    Two,
    /// A token whose one repository names no `id`.
    NoId,
    /// A token whose one repository names no `full_name`.
    NoFullName,
    /// A token whose one repository's `full_name` names another owner.
    OtherOwner,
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

/// Whether the fake saw the App's own JSON web token on `g`: GitHub's
/// look up or mint, never a forwarded request.
fn as_app(g: &Got) -> bool {
    g.header("authorization")
        .is_some_and(|a| a.starts_with(b"Bearer eyJ"))
}

fn is_mint(g: &Got) -> bool {
    as_app(g) && g.method == "POST"
}

fn is_lookup(g: &Got) -> bool {
    as_app(g) && g.method == "GET"
}

/// The installation of each repository: acme/web 77, beta/web 88; any
/// other is not installed.
fn fake_installation(target: &str) -> Option<u64> {
    if target == installation_path("acme/web").unwrap() {
        Some(77)
    } else if target == installation_path("beta/web").unwrap() {
        Some(88)
    } else {
        None
    }
}

fn json_headers(id: &str) -> Vec<(&'static str, String)> {
    vec![
        ("content-type", "application/json".into()),
        ("x-github-request-id", id.into()),
    ]
}

/// The fake: GitHub's installation look up and mint as `goes` says, and
/// the supplier's `200` for anything else.
fn github(goes: Goes) -> Script {
    let minted = Arc::new(AtomicUsize::new(0));
    Script::Route(Arc::new(move |got: &Got| {
        let now = Duration::ZERO;
        if is_lookup(got) {
            let Some(id) = fake_installation(&got.target) else {
                return (404, json_headers("LOOKUP:404"), b"{}".to_vec(), now);
            };
            let granted: serde_json::Map<String, serde_json::Value> = GRANTED
                .iter()
                .map(|(n, l)| ((*n).to_owned(), json!(l)))
                .collect();
            let body = json!({"id": id, "permissions": granted});
            let mut headers = json_headers("LOOKUP:1");
            if let Goes::LookupGzip = goes {
                headers.push(("content-encoding", "gzip".into()));
            }
            return (200, headers, body.to_string().into_bytes(), now);
        }
        if is_mint(got) {
            let id = if got.target.contains("/77/") { 77 } else { 88 };
            // The repository's owner is the installation's: acme/web 77,
            // beta/web 88, as [`fake_installation`] pairs them.
            let owner = if id == 77 { "acme" } else { "beta" };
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
                _ => now,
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
            let expires = match goes {
                Goes::Short => (Utc::now() + chrono::Duration::minutes(5))
                    .to_rfc3339_opts(SecondsFormat::Secs, true),
                _ => EXPIRES.to_owned(),
            };
            let mut permissions = asked["permissions"].clone();
            permissions["metadata"] = json!("read");
            if let Goes::Wider = goes {
                permissions["administration"] = json!("write");
            }
            // GitHub answers each repository of the mint as a whole
            // object, not the bare name it was asked with: its id, its
            // name and its full name of owner and name.
            let repositories: Vec<serde_json::Value> = asked["repositories"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|name| {
                    let name = name.as_str().unwrap();
                    json!({
                        "id": REPOSITORY_ID,
                        "name": name,
                        "full_name": format!("{owner}/{name}"),
                    })
                })
                .collect();
            let mut body = json!({
                "token": format!("{MINTED}{n}"),
                "expires_at": expires,
                "permissions": permissions,
                "repository_selection": "selected",
                "repositories": repositories,
                "installation": id,
            });
            match goes {
                Goes::Unlisted => {
                    body.as_object_mut().unwrap().remove("repositories");
                }
                Goes::Every => body["repository_selection"] = json!("all"),
                Goes::Two => {
                    let repos = body["repositories"].as_array_mut().unwrap();
                    let second = repos.first().cloned().unwrap();
                    repos.push(second);
                }
                Goes::NoId => {
                    let only = body["repositories"][0].as_object_mut().unwrap();
                    only.remove("id");
                }
                Goes::NoFullName => {
                    let only = body["repositories"][0].as_object_mut().unwrap();
                    only.remove("full_name");
                }
                Goes::OtherOwner => {
                    let only = body["repositories"][0].as_object_mut().unwrap();
                    let name = only["name"].as_str().unwrap().to_owned();
                    only["full_name"] = json!(format!("other/{name}"));
                }
                _ => {}
            }
            let mut headers = json_headers(&format!("MINT:{n}"));
            if let Goes::Gzip = goes {
                headers.push(("content-encoding", "gzip".into()));
            }
            return (201, headers, body.to_string().into_bytes(), delay);
        }
        (
            200,
            vec![
                ("content-type", "application/json".into()),
                ("x-github-request-id", "ABCD:1234:5678".into()),
                ("set-cookie", "s=1".into()),
                ("www-authenticate", "Basic".into()),
            ],
            b"{\"items\":[1,2]}".to_vec(),
            now,
        )
    }))
}

/// The requests the fake saw that were forwarded, not GitHub's mint or
/// look up.
fn forwarded(sup: &Fake) -> Vec<Got> {
    sup.got
        .lock()
        .unwrap()
        .iter()
        .filter(|g| !as_app(g))
        .cloned()
        .collect()
}

/// The body of a mint: the repositories and the permissions it asks,
/// and nothing else.
#[derive(Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    repositories: Vec<String>,
    permissions: BTreeMap<String, String>,
}

/// A mint of `web` alone with `permissions`.
fn of_web(permissions: &[(&str, &str)]) -> Asked {
    Asked {
        repositories: vec!["web".to_owned()],
        permissions: permissions
            .iter()
            .map(|(n, l)| ((*n).to_owned(), (*l).to_owned()))
            .collect(),
    }
}

/// The bodies of the mints asked of the fake, in order.
fn mints(sup: &Fake) -> Vec<Asked> {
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
    start_reaching(addr, app, None).await
}

/// The sign-in client of the laws, as github-client's fake knows it.
const CLIENT_ID: &str = "client-id";
const CLIENT_SECRET: &str = "client-secret";

/// A listener as [`start_minting`]'s with no App, whose sign-in exchange
/// goes to GitHub's web root `web` as the client `client`, when given.
async fn start_signing(web: &str, client: Option<(&str, &str)>) -> Running {
    let unused: SocketAddr = "127.0.0.1:9".parse().unwrap();
    let client = client.map(|(id, secret)| signin::Client::new(id.into(), secret.into()));
    start_reaching(unused, None, Some(signin::Exchanger::new(client, web))).await
}

async fn start_reaching(
    addr: SocketAddr,
    app: Option<App>,
    signin: Option<signin::Exchanger>,
) -> Running {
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
        client: None,
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier_at(addr));
    ready.minter = Arc::new(mint::Minter::new(app, API));
    if let Some(signin) = signin {
        ready.signin = Arc::new(signin);
    }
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

fn signin_by(content_type: &str, body: &str, deadline: &str) -> String {
    format!(
        "POST /v1/signin/exchange HTTP/1.1\r\nHost: localhost\r\nTehas-Request-Id: req-s\r\n\
         Tehas-Deadline: {deadline}\r\nContent-Type: {content_type}\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn signin(content_type: &str, body: &str) -> String {
    signin_by(content_type, body, FAR)
}

/// The spec's form of a sign-in exchange.
const GOOD_SIGNIN: &str = "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb\"}";

/// A path of `repo` on GitHub's API, as github-client writes a
/// repository's paths, then `rest`.
fn repo_path(repo: &str, rest: &str) -> String {
    installation_path(repo)
        .unwrap()
        .replace("/installation", rest)
}

fn acme_issues() -> String {
    format!("{API}{}", repo_path("acme/web", "/issues?state=open"))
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

/// Every byte the fake saw, heads and bodies.
fn seen_bytes(sup: &Fake) -> String {
    let mut all = String::new();
    for g in sup.got.lock().unwrap().iter() {
        all.push_str(&g.method);
        all.push_str(&g.target);
        for (n, v) in &g.headers {
            all.push_str(n);
            all.push_str(&String::from_utf8_lossy(v));
        }
        all.push_str(&String::from_utf8_lossy(&g.body));
    }
    all
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(c) if c.is_ascii_whitespace()) {
        i += 1;
    }
    i
}

/// The string that starts at `at` with its opening quote, and the byte
/// right after its closing one. An escape carries the byte after the
/// backslash with it, so a quote or a brace inside a value is never
/// taken for structure.
fn read_string<'a>(b: &[u8], at: usize, body: &'a str) -> (&'a str, usize) {
    assert_eq!(b.get(at), Some(&b'"'), "no string at byte {at} of {body}");
    let mut i = at + 1;
    while let Some(c) = b.get(i) {
        match c {
            b'\\' => i += 2,
            b'"' => return (&body[at + 1..i], i + 1),
            _ => i += 1,
        }
    }
    panic!("the string at byte {at} never closes in {body}");
}

/// The byte right after the JSON value that starts at `at`.
fn after_value(b: &[u8], at: usize, body: &str) -> usize {
    let Some(c) = b.get(at) else {
        panic!("no value at byte {at} of {body}");
    };
    match c {
        b'"' => read_string(b, at, body).1,
        b'{' => object_members(body, at).1,
        b'[' => {
            let mut i = skip_ws(b, at + 1);
            if b.get(i) == Some(&b']') {
                return i + 1;
            }
            loop {
                i = skip_ws(b, after_value(b, skip_ws(b, i), body));
                match b.get(i) {
                    Some(b',') => i = skip_ws(b, i + 1),
                    Some(b']') => return i + 1,
                    other => panic!(
                        "byte {i} is neither a comma nor a closing bracket in {body}: {other:?}"
                    ),
                }
            }
        }
        _ => {
            // A number, true, false or null: the run of its characters.
            let mut j = at;
            while matches!(b.get(j), Some(x) if x.is_ascii_alphanumeric() || matches!(x, b'-' | b'+' | b'.'))
            {
                j += 1;
            }
            assert!(j > at, "no value at byte {at} of {body}");
            j
        }
    }
}

/// The keys of the object whose `{` sits at `open`, in the order they
/// were written, each once for each time it was written, with the byte
/// at which its value starts, and the byte right after the object's
/// closing brace.
fn object_members(body: &str, open: usize) -> (Vec<(String, usize)>, usize) {
    let b = body.as_bytes();
    assert_eq!(
        b.get(open),
        Some(&b'{'),
        "no object opens at byte {open} of {body}"
    );
    let mut members = Vec::new();
    let mut i = skip_ws(b, open + 1);
    if b.get(i) == Some(&b'}') {
        return (members, i + 1);
    }
    loop {
        let (key, after) = read_string(b, skip_ws(b, i), body);
        i = skip_ws(b, after);
        assert_eq!(
            b.get(i),
            Some(&b':'),
            "no colon after the key {key:?} in {body}"
        );
        let value = skip_ws(b, i + 1);
        members.push((key.to_owned(), value));
        i = skip_ws(b, after_value(b, value, body));
        match b.get(i) {
            Some(b',') => i = skip_ws(b, i + 1),
            Some(b'}') => return (members, i + 1),
            other => {
                panic!("byte {i} is neither a comma nor the closing brace in {body}: {other:?}")
            }
        }
    }
}

/// The raw answer body writes exactly these top level keys, in this
/// order, none repeated and none left in: the bytes are read as
/// written. Sorting the parsed keys cannot say this: serde_json's map
/// would answer either way.
#[track_caller]
fn keys_written_in_order(body: &str, keys: &[&str]) {
    let members = object_members(body, 0).0;
    let got: Vec<&str> = members.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        got, keys,
        "the top level keys of the answer, as written: {body}"
    );
}

/// The same for the keys of the one object of the `repositories` array.
#[track_caller]
fn repository_keys_written_in_order(body: &str, keys: &[&str]) {
    let (members, _) = object_members(body, 0);
    let (_, repos) = members
        .into_iter()
        .find(|(k, _)| k == "repositories")
        .unwrap_or_else(|| panic!("no repositories key in the answer: {body}"));
    let b = body.as_bytes();
    assert_eq!(b[repos], b'[', "repositories is not an array: {body}");
    let only = skip_ws(b, repos + 1);
    let members = object_members(body, only).0;
    let got: Vec<&str> = members.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        got, keys,
        "the keys of the one repository, as written: {body}"
    );
}

/// The secrets no answer and no record may hold: the App key's body, a
/// JSON web token, and (with `token_too`) a minted token.
#[track_caller]
fn holds_no_secret(what: &str, text: &str, token_too: bool) {
    for line in app().pem.lines().filter(|l| !l.starts_with("-----")) {
        assert!(!text.contains(line), "{what} holds the App key");
    }
    assert!(!text.contains("eyJ"), "{what} holds a JSON web token");
    if token_too {
        assert!(!text.contains(MINTED), "{what} holds a minted token");
    }
}

/// The App key went nowhere: not to the fake, not to any record.
#[track_caller]
fn key_went_nowhere(sup: &Fake, run: &Running) {
    let (seen, written) = (seen_bytes(sup), written(run));
    for line in app().pem.lines().filter(|l| !l.starts_with("-----")) {
        assert!(!seen.contains(line), "the App key was sent");
        assert!(!written.contains(line), "the App key was written");
    }
}

#[tokio::test]
async fn adapter_mints_once_narrowed_and_forwards_with_that_token_alone() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &adapter_get(&acme_issues(), "issues:read contents:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(body_of(&got), "{\"items\":[1,2]}");
    assert_eq!(
        header_of(&got, "x-github-request-id"),
        Some("ABCD:1234:5678")
    );
    for gone in ["set-cookie", "www-authenticate"] {
        assert_eq!(header_of(&got, gone), None, "{gone} passed back");
    }
    holds_no_secret("the answer", &got, true);
    assert_eq!(
        mints(&sup),
        [of_web(&[("issues", "read"), ("contents", "read")])],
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
    assert_eq!(out[0].header("tehas-permissions"), None);
    assert_eq!(out[0].header("tehas-request-id"), Some(&b"req-9"[..]));
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("adapter"));
    assert_eq!(l.request_id.as_deref(), Some("req-9"));
    assert_eq!(l.supplier_request_id.as_deref(), Some("ABCD:1234:5678"));
    assert_eq!(l.status, 200);
    holds_no_secret("the record", text, true);
    holds_no_secret("the records' folder", &written(&run), true);
    key_went_nowhere(&sup, &run);
}

#[tokio::test]
async fn adapter_never_takes_the_factorys_authorization() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let text = request(
        "GET",
        "adapter",
        &acme_issues(),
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
    let beta = format!("{API}{}", repo_path("beta/web", "/issues"));
    let auth = |sup: &Fake| {
        forwarded(sup)
            .last()
            .and_then(|g| g.header("authorization").map(<[u8]>::to_vec))
            .unwrap()
    };
    // The same set twice, in another order the second time: one mint.
    for permissions in ["issues:read contents:read", "contents:read issues:read"] {
        let got = send_a(&run, &adapter_get(&acme_issues(), permissions, FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
    }
    assert_eq!(mints(&sup).len(), 1, "the same set is kept");
    assert_eq!(auth(&sup), format!("Bearer {MINTED}1").into_bytes());
    // Another set of the same factory: a mint of its own.
    send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
    assert_eq!(mints(&sup).len(), 2);
    assert_eq!(auth(&sup), format!("Bearer {MINTED}2").into_bytes());
    // The first set from another factory: never the first factory's token.
    let got = send_as(
        &run,
        "b",
        &adapter_get(&beta, "issues:read contents:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(mints(&sup).len(), 3);
    assert_eq!(auth(&sup), format!("Bearer {MINTED}3").into_bytes());
    assert_eq!(
        mints(&sup)[2],
        of_web(&[("issues", "read"), ("contents", "read")])
    );
    // A cycle's credential is never served from the adapter's keep, nor
    // kept: each asks a mint of its own.
    for n in [4, 5] {
        let got = send_a(&run, &cycle("issues:read contents:read", FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
        assert!(body_of(&got).contains(&format!("{MINTED}{n}\"")), "{got}");
    }
    assert_eq!(mints(&sup).len(), 5);
    // And the adapter's keep still holds its own.
    send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
    assert_eq!(mints(&sup).len(), 5);
    assert_eq!(auth(&sup), format!("Bearer {MINTED}2").into_bytes());
}

#[tokio::test]
async fn a_token_close_to_its_expiry_is_not_kept() {
    let sup = fake("supplier", github(Goes::Short)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for _ in 0..2 {
        let got = send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
    }
    assert_eq!(mints(&sup).len(), 2, "five minutes left is too few to keep");
}

#[tokio::test]
async fn a_mint_github_refuses_or_fails_is_a_named_error_with_nothing_sent() {
    for status in [401, 403, 404, 422, 500, 503] {
        let sup = fake("supplier", github(Goes::Status(status))).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
        assert_eq!(status_of(&got), 502, "{status}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"), "{status}");
        holds_no_secret("the answer", &got, true);
        assert!(
            forwarded(&sup).is_empty(),
            "{status}: nothing sent upstream"
        );
        let got = send_a(&run, &cycle("contents:write", FAR)).await;
        assert_eq!(status_of(&got), 502, "{status}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"), "{status}");
        holds_no_secret("the answer", &got, true);
        let lines = lines(&run.records, 2).await;
        assert_eq!(lines[0].0.status, 502);
        assert_eq!(lines[0].0.request_id.as_deref(), Some("req-9"));
        assert_eq!(lines[1].0.class.as_deref(), Some("mint"));
        assert_eq!(lines[1].0.request_id.as_deref(), Some("req-c"));
        assert_eq!(lines[1].0.status, 502);
        // GitHub's request id of the refused mint is kept on each line.
        for (l, _) in &lines {
            assert_eq!(
                l.supplier_request_id.as_deref(),
                Some("MINT:refused"),
                "{status}"
            );
        }
        key_went_nowhere(&sup, &run);
    }
}

#[tokio::test]
async fn a_mint_wider_than_asked_is_refused_and_never_used() {
    let sup = fake("supplier", github(Goes::Wider)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    let got = send_a(&run, &cycle("contents:write", FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    holds_no_secret("the answer", &got, true);
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
}

#[tokio::test]
async fn a_mint_past_the_deadline_is_cut_with_nothing_sent() {
    let sup = fake("supplier", github(Goes::Hang)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let started = std::time::Instant::now();
    let got = send_a(&run, &adapter_get(&acme_issues(), "issues:read", &soon(3))).await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    let got = send_a(&run, &cycle("contents:write", &soon(3))).await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "cut at the deadline"
    );
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
}

#[tokio::test]
async fn a_deadline_already_past_mints_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let past = "2000-01-01T00:00:00Z";
    for text in [
        adapter_get(&acme_issues(), "issues:read", past),
        cycle("contents:write", past),
        signin_by("application/json", GOOD_SIGNIN, past),
    ] {
        let got = send_a(&run, &text).await;
        assert_eq!(status_of(&got), 503, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
}

#[tokio::test]
async fn a_permission_the_app_lacks_or_a_level_above_its_own_is_refused_before_a_mint() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for permissions in [
        "administration:write",
        "issues:write",
        "contents:read secrets:read",
    ] {
        let got = send_a(&run, &adapter_get(&acme_issues(), permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
        let got = send_a(&run, &cycle(permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
        holds_no_secret("the answer", &got, true);
    }
    assert!(mints(&sup).is_empty(), "nothing minted");
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
}

#[tokio::test]
async fn mint_cycle_refuses_more_than_the_cycles_bound_before_github() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // checks:write the App holds, and the cycle's bound has not.
    for permissions in ["checks:write", "contents:write metadata:read"] {
        let got = send_a(&run, &cycle(permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
    }
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
    // The same names on adapter are the installation's to grant.
    let got = send_a(&run, &adapter_get(&acme_issues(), "checks:write", FAR)).await;
    assert_eq!(status_of(&got), 200, "{got}");
}

/// The first word of github-client's repository paths, as it writes it.
fn repos_word() -> String {
    let path = installation_path("acme/web").unwrap();
    path.split('/').nth(1).unwrap().to_owned()
}

#[tokio::test]
async fn another_repository_on_githubs_api_is_refused_before_a_mint() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let word = repos_word();
    let escaped = format!("%{:02x}{}", word.as_bytes()[0], &word[1..]);
    let double = format!("%25{:02x}{}", word.as_bytes()[0], &word[1..]);
    let mixed = format!("{}{}", word[..1].to_ascii_uppercase(), &word[1..]);
    for target in [
        repo_path("beta/web", "/issues"),
        repo_path("acme/other", "/issues"),
        repo_path("acme/webx", "/issues"),
        format!("/{word}/acme"),
        format!("/{word}"),
        format!("/{}/beta/web/issues", word.to_ascii_uppercase()),
        format!("/{mixed}/beta/web/issues"),
        // Another repository by an escaped first word, or by its id.
        format!("/{escaped}/beta/web/issues"),
        "/repositories/88/issues".to_owned(),
        // Double encoding, of the first word or of the factory's own
        // name: what is left to decode after one decoding is refused.
        format!("/{double}/acme/web/issues"),
        format!("/{word}/acme/w%2565b/issues"),
        // A path of no repository: the organisation, GitHub's own reads.
        "/orgs/acme/members".to_owned(),
        "/rate_limit".to_owned(),
        "/".to_owned(),
    ] {
        let got = send_a(
            &run,
            &adapter_get(&format!("{API}{target}"), "issues:read", FAR),
        )
        .await;
        assert_off_the_repository(&got, &target);
    }
    // A trailing dot segment, raw or escaped, never reaches the repository
    // check: the gate refuses it first.
    for target in [
        repo_path("acme/web", "/.."),
        repo_path("acme/web", "/issues/.."),
        repo_path("acme/web", "/%2e%2e"),
    ] {
        let got = send_a(
            &run,
            &adapter_get(&format!("{API}{target}"), "issues:read", FAR),
        )
        .await;
        assert_eq!(status_of(&got), 400, "{target}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
    // The factory's own, in another case, escaped, or the repository
    // itself, pass.
    for target in [
        repo_path("ACME/Web", "/issues"),
        format!("/{mixed}/acme/web/issues"),
        format!("/{word}/acme/w%65b/issues"),
        format!("/{escaped}/acme/web/pulls"),
        format!("/{word}/acme/web"),
    ] {
        let got = send_a(
            &run,
            &adapter_get(&format!("{API}{target}"), "issues:read", FAR),
        )
        .await;
        assert_eq!(status_of(&got), 200, "{target}: {got}");
    }
}

#[tokio::test]
async fn graphql_is_forwarded_with_the_minted_token_and_nothing_else_off_the_repository() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // The path the adapter itself names, sent as given; the escaped form
    // is refused (the law below).
    let graphql = GRAPHQL_PATH;
    // The gateway reads no body: this one is opaque to it.
    let body = "{\"opaque\":1}";
    let post = |target: &str| {
        request(
            "POST",
            "adapter",
            &format!("{API}{target}"),
            "Tehas-Permissions: issues:read\r\nContent-Type: application/json\r\n",
            body,
            FAR,
        )
    };
    let got = send_a(&run, &post(graphql)).await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(
        mints(&sup),
        [of_web(&[("issues", "read")])],
        "one mint, of the factory's one repository and the permissions named"
    );
    let out = forwarded(&sup);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].method, "POST");
    assert_eq!(out[0].target, graphql);
    assert_eq!(
        out[0].header("authorization"),
        Some(format!("Bearer {MINTED}1").as_bytes()),
        "the minted token"
    );
    assert_eq!(out[0].body, body.as_bytes());
    let l = lines(&run.records, 1).await;
    assert_eq!(
        l[0].0.supplier_request_id.as_deref(),
        Some("ABCD:1234:5678")
    );
    // Any other method, an escape, a word after it, or the same word under
    // another prefix, is a path of no repository: refused before a mint.
    let refused = [
        adapter_get(&format!("{API}{graphql}"), "issues:read", FAR),
        request(
            "PATCH",
            "adapter",
            &format!("{API}{graphql}"),
            "Tehas-Permissions: issues:read\r\n",
            body,
            FAR,
        ),
        post("/%67raphql"),
        // A query string, even an empty one: the path is written exactly so.
        post(&format!("{graphql}?x=1")),
        post(&format!("{graphql}?")),
        post(&format!("{graphql}/x")),
        post(&format!("{graphql}/")),
        post(&format!("/api{graphql}")),
        post(&format!("/v3{graphql}")),
        post(&format!("/orgs/acme{graphql}")),
        post(&repo_path("beta/web", graphql)),
    ];
    for text in refused {
        let got = send_a(&run, &text).await;
        assert_off_the_repository(&got, &text);
    }
    assert_eq!(mints(&sup).len(), 1, "nothing more minted");
    assert_eq!(forwarded(&sup).len(), 1, "nothing more sent");
}

/// The factory's built in adapter's blueprint search, as `gh api -X GET
/// search/issues -f q=.. -f per_page=.. -f page=..` sends it: its q is
/// `repo:<owner>/<repo> is:issue <in:title or in:title,body> "<word>"..`
/// and an optional `is:open` or `is:closed`, form encoded, keys in order.
const FACTORY_SEARCHES: [&str; 4] = [
    "page=1&per_page=100&q=repo%3Aacme%2Fweb+is%3Aissue+in%3Atitle+%22fix%22+%22login%22+is%3Aopen",
    "page=2&per_page=100&q=repo%3Aacme%2Fweb+is%3Aissue+in%3Atitle%2Cbody+%22d%C3%A9j%C3%A0%22",
    "page=1&per_page=100&q=repo%3Aacme%2Fweb+is%3Aissue+in%3Atitle+%22a%28b%29%22+is%3Aclosed",
    // The repository compared as its path is: in any case.
    "q=repo%3AACME%2FWeb+is%3Aissue+in%3Atitle+%22x%22",
];

#[tokio::test]
async fn the_issue_search_of_the_own_repository_alone_is_forwarded_with_the_minted_token() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let search = ISSUE_SEARCH_PATH;
    let get = |query: &str| adapter_get(&format!("{API}{search}?{query}"), "issues:read", FAR);
    for query in FACTORY_SEARCHES {
        let got = send_a(&run, &get(query)).await;
        assert_eq!(status_of(&got), 200, "{query}: {got}");
    }
    let out = forwarded(&sup);
    assert_eq!(out.len(), FACTORY_SEARCHES.len());
    for (sent, query) in out.iter().zip(FACTORY_SEARCHES) {
        assert_eq!(sent.method, "GET");
        assert_eq!(
            sent.target,
            format!("{search}?{query}"),
            "forwarded as given"
        );
        assert_eq!(
            sent.header("authorization"),
            Some(format!("Bearer {MINTED}1").as_bytes()),
            "the minted token"
        );
    }
    assert_eq!(mints(&sup), [of_web(&[("issues", "read")])]);

    let own = "repo%3Aacme%2Fweb";
    let refused_queries = [
        // No q, an empty one, or one the rule cannot read.
        String::new(),
        "per_page=100".into(),
        "q=".into(),
        "q".into(),
        format!("q={own}+%zz"),
        format!("q={own}+%22%FF%22"),
        format!("q={own}+%22a%2525b%22"),
        // Another or a second q, by any name GitHub might read as one.
        format!("q={own}&q=repo%3Abeta%2Fweb"),
        format!("q={own}&Q=repo%3Abeta%2Fweb"),
        format!("q={own}&%71=repo%3Abeta%2Fweb"),
        format!("q={own}&q%5B%5D=repo%3Abeta%2Fweb"),
        format!("q={own}&advanced_search=true"),
        format!("q={own}&page=1%3B"),
        // Not the own repository first, or not it alone.
        "q=repo%3Abeta%2Fweb".into(),
        "q=repo%3Aacme%2Fweb2".into(),
        "q=repo%3Aacme%2Fwe".into(),
        "q=repo%3Aacme".into(),
        "q=repo%3Aacme%2Fweb%2Fx".into(),
        "q=repo%3Aacme%2Fweb%2Cbeta%2Fweb".into(),
        "q=REPO%3Aacme%2Fweb".into(),
        "q=Repo%3Aacme%2Fweb".into(),
        format!("q=%22x%22+{own}"),
        format!("q=+{own}"),
        format!("q=is%3Aissue+{own}"),
        // Another repo, org, user or owner qualifier, in any spelling.
        format!("q={own}+repo%3Abeta%2Fweb"),
        format!("q={own}+REPO%3Abeta%2Fweb"),
        format!("q={own}+Repo%3Abeta%2Fweb"),
        format!("q={own}+%22repo%3Abeta%2Fweb%22"),
        format!("q={own}+repo%3A%22beta%2Fweb%22"),
        format!("q={own}+-repo%3Abeta%2Fweb"),
        format!("q={own}+NOT+repo%3Abeta%2Fweb"),
        format!("q={own}+%22x%22+OR+repo%3Abeta%2Fweb"),
        format!("q={own}+%28is%3Aissue+OR+repo%3Abeta%2Fweb%29"),
        format!("q={own}+%28repo%3Abeta%2Fweb%29"),
        format!("q={own}+{own}"),
        format!("q={own}+repo%3AACME%2Fweb"),
        format!("q={own}+org%3Abeta"),
        format!("q={own}+ORG%3Abeta"),
        format!("q={own}+user%3Abeta"),
        format!("q={own}+owner%3Abeta"),
        format!("q={own}%09org%3Abeta"),
        format!("q={own}%0Aorg%3Abeta"),
        format!("q={own}%C2%A0org%3Abeta"),
        format!("q={own}%E3%80%80org%3Abeta"),
        format!("q={own}++org%3Abeta"),
        format!("q={own}+org%EF%BC%9Abeta"),
        format!("q={own}+org%253Abeta"),
        format!("q={own}+org:beta"),
        format!("q={own}%2Borg%3Abeta"),
        // A boolean word or a group, which could widen the search past
        // the repository with no qualifier at all.
        format!("q={own}+%22x%22+OR+%22y%22"),
        format!("q={own}+%28%22x%22%29"),
        format!("q={own}+-%22x%22"),
        // A qualifier off the factory's list, or a word unquoted.
        format!("q={own}+label%3Abug"),
        format!("q={own}+is%3AIssue"),
        format!("q={own}+fix"),
        format!("q={own}+%22%22"),
        format!("q={own}+%22a%22b%22"),
        format!("q={own}+%22a%5Cb%22"),
    ];
    let mut refused: Vec<String> = refused_queries.iter().map(|query| get(query)).collect();
    // A query of a search the factory is allowed, but no other path or
    // method.
    let good = FACTORY_SEARCHES[0];
    for path in [
        search.replace("issues", "code"),
        search.replace("issues", "commits"),
        search.replace("issues", "repositories"),
        search.replace("issues", "users"),
        search.replace("issues", "Issues"),
        search.replace("issues", "issue%73"),
        format!("{search}/"),
        format!("{search}/x"),
        "/%73earch/issues".into(),
        format!("/api{search}"),
    ] {
        refused.push(adapter_get(
            &format!("{API}{path}?{good}"),
            "issues:read",
            FAR,
        ));
    }
    for method in ["POST", "PUT", "PATCH", "DELETE", "HEAD"] {
        refused.push(request(
            method,
            "adapter",
            &format!("{API}{search}?{good}"),
            "Tehas-Permissions: issues:read\r\n",
            "",
            FAR,
        ));
    }
    for text in refused {
        let got = send_a(&run, &text).await;
        assert_off_the_repository(&got, &text);
    }
    assert_eq!(mints(&sup).len(), 1, "nothing more minted");
    assert_eq!(
        forwarded(&sup).len(),
        FACTORY_SEARCHES.len(),
        "nothing more sent"
    );
}

/// The body of every `repository` refusal: one text, true of a path of
/// another repository, a search that is not of the factory's own
/// repository alone and a query string on GraphQL's endpoint.
const OFF_THE_REPOSITORY: &str = "the request is not a path of the factory's own repository, a search of it alone or the GraphQL endpoint written exactly so\n";

/// `got` is the `repository` refusal, `403` with its word and its text.
fn assert_off_the_repository(got: &str, what: &str) {
    assert_eq!(status_of(got), 403, "{what}: {got}");
    assert_eq!(header_of(got, UPSTREAM_ERROR), Some("repository"), "{what}");
    // A HEAD answer has no body.
    let body = if what.starts_with("HEAD ") {
        ""
    } else {
        OFF_THE_REPOSITORY
    };
    assert_eq!(body_of(got), body, "{what}");
}

/// Sends each of `queries` as an issue search for `acme/web` and checks
/// that each is refused with nothing minted or forwarded, after the
/// factory's own searches went through.
async fn refused_searches(queries: &[String]) {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let search = ISSUE_SEARCH_PATH;
    let get = |query: &str| adapter_get(&format!("{API}{search}?{query}"), "issues:read", FAR);
    for query in FACTORY_SEARCHES {
        let got = send_a(&run, &get(query)).await;
        assert_eq!(status_of(&got), 200, "the factory's own {query}: {got}");
    }
    for query in queries {
        let got = send_a(&run, &get(query)).await;
        assert_off_the_repository(&got, query);
    }
    assert_eq!(mints(&sup).len(), 1, "nothing more minted");
    assert_eq!(
        forwarded(&sup).len(),
        FACTORY_SEARCHES.len(),
        "nothing more sent"
    );
}

#[tokio::test]
async fn an_issue_search_holding_a_separator_a_parser_may_use_is_refused() {
    let own = "repo%3Aacme%2Fweb";
    refused_searches(&[
        // A parser that splits on `;` as well as `&`, last q winning,
        // would read `y"`, a search with no repository at all.
        format!("q={own}+%22x;q=y%22"),
        format!("q={own}+%22x;y%22"),
        // A raw `;` before q and after it.
        format!("page=1;&q={own}"),
        format!("per_page=100;q={own}"),
        format!("q={own}+%22x%22;q=y"),
        format!("q={own};"),
        format!("q={own}&per_page=100;q=y"),
        // `;`, `=` and `&` decoded inside a quote.
        format!("q={own}+%22x%3Bq%3Dy%22"),
        format!("q={own}+%22a%3Db%22"),
        format!("q={own}+%22a%26q%3Dy%22"),
        format!("q={own}+%22%26%22"),
    ])
    .await;
}

#[tokio::test]
async fn an_issue_search_with_a_second_q_is_refused_in_either_order() {
    let own = "repo%3Aacme%2Fweb";
    refused_searches(&[
        // Another q first and the own one last, and the reverse, so the
        // refusal holds whichever q a parser keeps.
        format!("q=repo%3Abeta%2Fweb&q={own}"),
        format!("q={own}&q=repo%3Abeta%2Fweb"),
        format!("q=is%3Aissue&q={own}"),
        format!("q={own}&q=is%3Aissue"),
        // Both the own repository: still two.
        format!("q={own}&q={own}"),
    ])
    .await;
}

#[tokio::test]
async fn a_quoted_word_holds_only_what_the_factory_sends() {
    let own = "repo%3Aacme%2Fweb";
    refused_searches(&[
        // White space other than the one space between words.
        format!("q={own}+%22a%09b%22"),
        format!("q={own}+%22a%0Ab%22"),
        format!("q={own}+%22a%0Db%22"),
        format!("q={own}+%22a%C2%A0b%22"),
        format!("q={own}+%22a%E3%80%80b%22"),
        // A control byte, ASCII or beyond it.
        format!("q={own}+%22a%00b%22"),
        format!("q={own}+%22a%1Bb%22"),
        format!("q={own}+%22a%7Fb%22"),
        format!("q={own}+%22a%C2%85b%22"),
        // Non ASCII that is not a letter or a digit.
        format!("q={own}+%22%E2%80%9Cx%E2%80%9D%22"),
        format!("q={own}+%22a%EF%BC%9Ab%22"),
    ])
    .await;
}

#[tokio::test]
async fn an_organisation_level_permission_is_refused_before_github_is_asked() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // The fake's installation grants both: only the list refuses them.
    for permissions in [
        "members:read",
        "organization_administration:write",
        "issues:read members:read",
    ] {
        let got = send_a(&run, &adapter_get(&acme_issues(), permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
        let got = send_a(&run, &cycle(permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
    }
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
}

#[tokio::test]
async fn a_mint_answer_that_does_not_say_it_is_narrow_is_never_used() {
    for goes in [Goes::Unlisted, Goes::Every] {
        let sup = fake("supplier", github(goes)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        let got = send_a(&run, &cycle("contents:write", FAR)).await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        holds_no_secret("the answer", &got, true);
        assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
    }
}

#[tokio::test]
async fn a_mint_answered_in_another_content_coding_is_the_mint_word() {
    let sup = fake("supplier", github(Goes::Gzip)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    let got = send_a(&run, &cycle("contents:write", FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
    // GitHub's request id of each refused answer is kept on its line.
    let lines = lines(&run.records, 2).await;
    assert_eq!(lines[0].0.supplier_request_id.as_deref(), Some("MINT:1"));
    assert_eq!(lines[1].0.supplier_request_id.as_deref(), Some("MINT:2"));
}

#[tokio::test]
async fn an_installation_look_up_answered_in_another_content_coding_mints_nothing() {
    let sup = fake("supplier", github(Goes::LookupGzip)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    let got = send_a(&run, &cycle("contents:write", FAR)).await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
    assert!(mints(&sup).is_empty(), "no mint asked");
    assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
    // GitHub's request id of the look up is kept on each line.
    for (l, _) in lines(&run.records, 2).await {
        assert_eq!(l.supplier_request_id.as_deref(), Some("LOOKUP:1"));
    }
}

#[tokio::test]
async fn mint_cycle_refuses_a_permission_that_is_not_a_repositorys_by_that_reason() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    // The cycle's bound would refuse these too, by its own reason: the
    // repository rule is read first, on mint/cycle as on adapter.
    for permissions in ["members:read", "contents:write members:read"] {
        let got = send_a(&run, &cycle(permissions, FAR)).await;
        assert_eq!(status_of(&got), 403, "{permissions}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("permissions"));
        assert!(
            body_of(&got).contains("not a repository's"),
            "{permissions}: {got}"
        );
    }
    assert!(
        sup.got.lock().unwrap().is_empty(),
        "nothing asked of GitHub"
    );
}

#[test]
fn a_path_of_the_own_repository_fails_closed_on_an_escape_a_hollow_word_and_a_dot_word() {
    let own = |rest: &str| own_repository("acme/web", &repo_path("acme/web", rest));
    for good in [
        "",
        "/issues",
        "/issues/",
        "/contents/a.txt",
        "/contents/.github",
    ] {
        assert!(own(good), "{good}");
    }
    for bad in [
        // An escape left once decoded: `%` or `\` itself.
        "/contents/a%2525b",
        "/contents/a%25",
        "/contents/a%5Cb",
        "/contents/a%5cb",
        "/contents/a\\b",
        // An empty word before the last.
        "/issues//1",
        "//issues",
        // A dot word under the repository, raw or escaped.
        "/issues/./1",
        "/issues/../1",
        "/.",
        "/..",
        "/issues/%2e/1",
        "/issues/%2E%2E/1",
    ] {
        assert!(!own(bad), "{bad}");
    }
}

#[tokio::test]
async fn a_path_that_holds_an_escape_once_decoded_is_refused_on_the_wire() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    for rest in ["/contents/a%2525b", "/contents/a%25"] {
        let target = format!("{API}{}", repo_path("acme/web", rest));
        let got = send_a(&run, &adapter_get(&target, "contents:read", FAR)).await;
        assert_off_the_repository(&got, rest);
    }
    // An escaped backslash never reaches the repository check: the gate's
    // path rules refuse it first.
    let target = format!("{API}{}", repo_path("acme/web", "/contents/a%5Cb"));
    let got = send_a(&run, &adapter_get(&target, "contents:read", FAR)).await;
    assert_eq!(status_of(&got), 400, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing minted or sent");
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
        adapter_get(
            &format!("{API}{}", repo_path("solo/web", "/issues")),
            "issues:read",
            FAR,
        ),
        cycle("contents:write", FAR),
        signin("application/json", GOOD_SIGNIN),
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
        adapter_get(&acme_issues(), "issues:read", FAR),
        cycle("contents:write", FAR),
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
        client: None,
    };
    let mut ready = setup.ready(&dir.path().join("records.jsonl")).unwrap();
    ready.supplier = Arc::new(supplier_at(sup.addr));
    ready.minter = Arc::new(mint::Minter::new(Some(app()), API));
    let listener = TcpListener::bind(ready.listen).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(serve(ready, listener));
    for text in [
        cycle("contents:write", FAR),
        adapter_get(&acme_issues(), "issues:read", FAR),
    ] {
        let got = send(addr, client(&[&version::TLS13], Some("c"), ALPN_H1), &text).await;
        refused_in_handshake(&got);
    }
    assert!(sup.got.lock().unwrap().is_empty());
}

#[tokio::test]
async fn mint_cycle_answers_the_narrowed_token_and_its_expiry() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &cycle("contents:write pull_requests:write issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(header_of(&got, "cache-control"), Some("no-store"));
    assert_eq!(header_of(&got, "x-github-request-id"), Some("MINT:1"));
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None);
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    assert_eq!(answer["token"], json!(format!("{MINTED}1")));
    assert_eq!(answer["expires_at"], json!(EXPIRES));
    assert_eq!(
        mints(&sup),
        [of_web(&[
            ("contents", "write"),
            ("pull_requests", "write"),
            ("issues", "read")
        ])]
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
    key_went_nowhere(&sup, &run);
}

/// The cycle's answer is exactly four keys, and nothing else of GitHub's
/// answer (its `repository_selection`, its `installation`) passes through.
#[tokio::test]
async fn the_cycle_answer_holds_exactly_the_four_keys() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &cycle("contents:write pull_requests:write issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    let mut keys: Vec<&String> = answer.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["expires_at", "permissions", "repositories", "token"]);
    // And exactly these keys, in the order the contract names them, as
    // written: the pins the sorted keys cannot hold, none repeated and
    // none left in.
    keys_written_in_order(
        body_of(&got),
        &["token", "expires_at", "permissions", "repositories"],
    );
}

/// The token's permissions go out as GitHub answered them: the three the
/// cycle asked, and GitHub's `metadata` at `read` beside them, which a
/// check of the answer against the bound must take.
#[tokio::test]
async fn the_cycle_answer_hands_on_the_permissions_as_answered_with_metadata_read() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &cycle("contents:write pull_requests:write issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    assert_eq!(
        answer["permissions"],
        json!({
            "contents": "write",
            "pull_requests": "write",
            "issues": "read",
            "metadata": "read",
        })
    );
    assert_eq!(answer["permissions"]["metadata"], "read");
}

/// The repositories are one object, no more and no less: GitHub's id of
/// the factory's repository, its name and its full name.
#[tokio::test]
async fn the_cycle_answer_carries_the_one_repository_with_its_id_name_and_full_name() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let got = send_a(
        &run,
        &cycle("contents:write pull_requests:write issues:read", FAR),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    let repos = answer["repositories"].as_array().unwrap();
    assert_eq!(repos.len(), 1, "{:?}", answer["repositories"]);
    let only = repos[0].as_object().unwrap();
    let mut keys: Vec<&String> = only.keys().collect();
    keys.sort();
    assert_eq!(keys, ["full_name", "id", "name"]);
    // Written in the order the contract names them, as the body shows:
    // the pins the sorted keys cannot hold, none repeated and none left
    // in.
    repository_keys_written_in_order(body_of(&got), &["id", "name", "full_name"]);
    assert_eq!(only["id"], json!(REPOSITORY_ID));
    assert_eq!(only["name"], json!("web"));
    assert_eq!(only["full_name"], json!("acme/web"));
}

/// A GitHub answer that cannot be read into the one named repository is
/// `502` with `mint`, with no token in the body and GitHub's request id
/// on the record, as the wider and unlisted answers are: the two entries
/// (which `narrow` alone takes), the entry with no id, the one with no
/// full name, and the one whose full name names another owner.
#[tokio::test]
async fn a_cycle_answer_that_cannot_name_the_one_repository_is_refused_as_mint() {
    for goes in [Goes::Two, Goes::NoId, Goes::NoFullName, Goes::OtherOwner] {
        let sup = fake("supplier", github(goes)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(
            &run,
            &cycle("contents:write pull_requests:write issues:read", FAR),
        )
        .await;
        assert_eq!(status_of(&got), 502, "{got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("mint"));
        holds_no_secret("the answer", &got, true);
        assert!(forwarded(&sup).is_empty(), "nothing sent upstream");
        let lines = lines(&run.records, 1).await;
        assert_eq!(lines[0].0.supplier_request_id.as_deref(), Some("MINT:1"));
    }
}

/// The stricter repository read is the cycle's alone: the `adapter` class
/// still takes what `narrow` takes, the two entries among them, and uses
/// the token and nothing else of GitHub's answer.
#[tokio::test]
async fn the_adapter_class_still_takes_what_the_cycle_refuses() {
    for goes in [Goes::Two, Goes::NoId, Goes::NoFullName, Goes::OtherOwner] {
        let sup = fake("supplier", github(goes)).await;
        let run = start_minting(sup.addr, Some(app())).await;
        let got = send_a(&run, &adapter_get(&acme_issues(), "issues:read", FAR)).await;
        assert_eq!(status_of(&got), 200, "{got}");
        let sent = forwarded(&sup);
        assert_eq!(sent.len(), 1, "one forwarded: {sent:#?}");
        assert!(
            sent[0]
                .header("authorization")
                .is_some_and(|a| a.starts_with(b"Bearer minted-token-")),
            "the forwarded request carries the minted token"
        );
    }
}

#[tokio::test]
async fn signin_refuses_a_body_not_of_its_form_and_sends_nothing() {
    let sup = fake("supplier", github(Goes::Minted)).await;
    let run = start_minting(sup.addr, Some(app())).await;
    let bad = [
        ("application/json", "{}"),
        ("application/json", "not json"),
        ("application/json", "[\"c0de\"]"),
        ("application/json", "{\"code\":\"c0de\"}"),
        (
            "application/json",
            "{\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb\",\"client_secret\":\"x\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"code\":\"c1de\",\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"\",\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c 0\",\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":7,\"redirect_uri\":\"https://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"http://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://u@a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test:99999/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test:0/cb\"}",
        ),
        // A fragment (RFC 6749, 3.1.2), even an empty one, and a scheme
        // not in lower case.
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb#frag\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"https://a.test/cb#\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"HTTPS://a.test/cb\"}",
        ),
        (
            "application/json",
            "{\"code\":\"c0de\",\"redirect_uri\":\"Https://a.test/cb\"}",
        ),
        (
            "application/x-www-form-urlencoded",
            "code=c0de&redirect_uri=x",
        ),
        ("text/plain", GOOD_SIGNIN),
    ];
    for (content_type, body) in bad {
        let got = send_a(&run, &signin(content_type, body)).await;
        assert_eq!(status_of(&got), 400, "{body}: {got}");
        assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"), "{body}");
    }
    assert!(sup.got.lock().unwrap().is_empty(), "nothing sent");
    // The spec's form passes the form check; with no sign-in client in the
    // settings the exchange is not served.
    let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    assert!(sup.got.lock().unwrap().is_empty(), "nothing sent");
    let lines = lines(&run.records, bad.len() + 1).await;
    for (l, _) in &lines {
        assert_eq!(l.class.as_deref(), Some("signin"));
        assert_eq!(l.request_id.as_deref(), Some("req-s"));
    }
    assert!(
        !written(&run).contains("c0de"),
        "the code is never recorded"
    );
}

/// A sign-in body of `code` coming back to `redirect`.
fn signin_of(code: &str, redirect: &str) -> String {
    json!({"code": code, "redirect_uri": redirect}).to_string()
}

/// The bytes no answer, record or log line of a sign-in may hold: the
/// client's secret, the code and the person's token.
#[track_caller]
fn holds_no_signin_secret(what: &str, text: &str, code: &str) {
    assert!(!text.contains(CLIENT_SECRET), "{what} holds the secret");
    assert!(!text.contains(code), "{what} holds the code");
    assert!(
        !text.contains(github_client::fake::USER_TOKEN),
        "{what} holds the person's token"
    );
}

#[tokio::test]
async fn signin_exchanges_the_code_with_the_client_secret_and_answers_the_token_and_its_expiry() {
    let gh = github_client::fake::start(github_client::fake::Script::default());
    let run = start_signing(&gh.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
    let before = Utc::now();
    let redirect = "https://a.test/cb?x=1";
    let got = send_a(
        &run,
        &signin("application/json", &signin_of("c0de", redirect)),
    )
    .await;
    assert_eq!(status_of(&got), 200, "{got}");
    assert_eq!(header_of(&got, "content-type"), Some("application/json"));
    assert_eq!(header_of(&got, "cache-control"), Some("no-store"));
    assert_eq!(header_of(&got, UPSTREAM_ERROR), None);
    assert!(!got.contains(CLIENT_SECRET), "the answer holds the secret");
    let answer: serde_json::Value = serde_json::from_str(body_of(&got)).unwrap();
    let mut keys: Vec<&String> = answer.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        ["expires_at", "token"],
        "the token and its expiry, and nothing else"
    );
    assert_eq!(answer["token"], github_client::fake::USER_TOKEN);
    let expires: DateTime<Utc> = answer["expires_at"].as_str().unwrap().parse().unwrap();
    // The fake grants eight hours.
    let hours = (expires - before).num_minutes();
    assert!((479..=481).contains(&hours), "{expires}");
    // One exchange, with the client and the code and the redirect URI as
    // given, in its body alone.
    let calls = gh.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let (method, _, auth, body) = &calls[0];
    assert_eq!(method, "POST");
    assert_eq!(auth, "");
    assert_eq!(
        body,
        &json!({
            "client_id": CLIENT_ID,
            "client_secret": CLIENT_SECRET,
            "code": "c0de",
            "redirect_uri": redirect,
        })
    );
    let lines = lines(&run.records, 1).await;
    let (l, text) = &lines[0];
    assert_eq!(l.class.as_deref(), Some("signin"));
    assert_eq!(l.request_id.as_deref(), Some("req-s"));
    assert_eq!(l.status, 200);
    holds_no_signin_secret("the record", text, "c0de");
    holds_no_signin_secret("the records' folder", &written(&run), "c0de");
}

#[tokio::test]
async fn a_code_github_refuses_is_a_named_refusal_and_nothing_else() {
    let gh = github_client::fake::start(github_client::fake::Script::default());
    let run = start_signing(&gh.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
    let got = send_a(
        &run,
        &signin("application/json", &signin_of("bad", "https://a.test/cb")),
    )
    .await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("code"));
    // Nothing of GitHub's answer passes back.
    assert!(!got.contains("bad_verification_code"), "{got}");
    holds_no_signin_secret("the answer", &got, "bad");
    // A client GitHub does not take is the gateway's own failure, never
    // the person's code.
    let other = start_signing(&gh.url, Some((CLIENT_ID, "another-secret"))).await;
    let got = send_a(
        &other,
        &signin("application/json", &signin_of("c0de", "https://a.test/cb")),
    )
    .await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("signin"));
    assert!(!got.contains("another-secret"), "{got}");
    // A token with no expiry is no short lived token: GitHub's answer is
    // no sign-in, by a word of its own.
    let got = send_a(
        &run,
        &signin(
            "application/json",
            &signin_of("forever", "https://a.test/cb"),
        ),
    )
    .await;
    assert_eq!(status_of(&got), 502, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("signin"));
    holds_no_signin_secret("the answer", &got, "forever");
    let lines = lines(&run.records, 2).await;
    for (l, text) in &lines {
        assert_eq!(l.class.as_deref(), Some("signin"));
        assert_eq!(l.status, 502);
        holds_no_signin_secret("the record", text, "bad");
        holds_no_signin_secret("the record", text, "forever");
    }
    holds_no_signin_secret("the records' folder", &written(&run), "bad");
    holds_no_signin_secret("the records' folder", &written(&run), "forever");
}

/// A web root of GitHub's web flow that answers every exchange `status`
/// and `body`, with GitHub's request id `id`.
fn web_root(status: u16, body: &str, id: &str) -> testing::fake_http::Fake {
    let (body, id) = (body.to_owned(), id.to_owned());
    testing::fake_http::start_with(move |_| {
        testing::fake_http::Answer::new(status, body.as_str())
            .with_header("content-type", "application/json")
            .with_header("x-github-request-id", &id)
    })
}

#[tokio::test]
async fn only_githubs_refusal_of_the_code_is_the_code_word() {
    let error = |word: &str| json!({ "error": word }).to_string();
    let cases = [
        // GitHub's word for a code wrong, past its time or used.
        (200, error("bad_verification_code"), "code"),
        // The gateway's own client refused, a redirect URI GitHub does not
        // take, the person's unverified email, or any other word: the
        // exchange failed, not the code.
        (200, error("incorrect_client_credentials"), "signin"),
        (200, error("redirect_uri_mismatch"), "signin"),
        (200, error("unverified_user_email"), "signin"),
        (200, error("something_new"), "signin"),
        // A status not of success is read before any error word.
        (503, error("bad_verification_code"), "signin"),
        (400, error("bad_verification_code"), "signin"),
        (500, error("service_unavailable"), "signin"),
        (502, "{}".to_owned(), "signin"),
        (401, "not json".to_owned(), "signin"),
    ];
    for (status, body, word) in cases {
        let web = web_root(status, &body, "WEB:1");
        let run = start_signing(&web.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
        let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
        assert_eq!(status_of(&got), 502, "{status} {body}: {got}");
        assert_eq!(
            header_of(&got, UPSTREAM_ERROR),
            Some(word),
            "{status} {body}"
        );
        // Nothing of GitHub's answer passes back.
        assert!(!got.contains(&body), "{got}");
        for (_, text) in lines(&run.records, 1).await {
            holds_no_signin_secret("the record", &text, "c0de");
        }
        assert_eq!(web.seen().len(), 1, "one exchange");
    }
}

#[tokio::test]
async fn signin_records_githubs_request_id_of_a_good_a_refused_and_a_failed_exchange() {
    let cases = [
        (
            200,
            r#"{"access_token":"ghu_person","token_type":"bearer","expires_in":28800}"#,
            "WEB:good",
            200,
        ),
        (
            200,
            r#"{"error":"bad_verification_code"}"#,
            "WEB:refused",
            502,
        ),
        (
            200,
            r#"{"error":"incorrect_client_credentials"}"#,
            "WEB:client",
            502,
        ),
        (503, "{}", "WEB:down", 502),
    ];
    for (status, body, id, answered) in cases {
        let web = web_root(status, body, id);
        let run = start_signing(&web.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
        let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
        assert_eq!(status_of(&got), answered, "{id}: {got}");
        let lines = lines(&run.records, 1).await;
        let (l, text) = &lines[0];
        assert_eq!(l.class.as_deref(), Some("signin"));
        assert_eq!(l.request_id.as_deref(), Some("req-s"), "{id}");
        assert_eq!(l.supplier_request_id.as_deref(), Some(id), "{id}");
        assert_eq!(l.status, answered, "{id}");
        holds_no_signin_secret("the record", text, "c0de");
        assert!(
            !text.contains("ghu_person"),
            "{id}: the record holds the token"
        );
    }
}

#[tokio::test]
async fn signin_records_githubs_request_id_up_to_128_bytes_as_the_other_routes_do() {
    let good = r#"{"access_token":"ghu_person","token_type":"bearer","expires_in":28800}"#;
    for (id, recorded) in [("A".repeat(128), true), ("A".repeat(129), false)] {
        let web = web_root(200, good, &id);
        let run = start_signing(&web.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
        let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
        assert_eq!(status_of(&got), 200, "{got}");
        let lines = lines(&run.records, 1).await;
        assert_eq!(
            lines[0].0.supplier_request_id.as_deref(),
            recorded.then_some(id.as_str()),
            "{} bytes",
            id.len()
        );
    }
}

#[tokio::test]
async fn a_signin_exchange_past_the_deadline_is_cut() {
    // A web root that takes the connection and never answers.
    let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let web = format!("http://{}", silent.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((tcp, _)) = silent.accept().await {
            held.push(tcp);
        }
    });
    let run = start_signing(&web, Some((CLIENT_ID, CLIENT_SECRET))).await;
    let started = std::time::Instant::now();
    let got = send_a(
        &run,
        &signin_by(
            "application/json",
            &signin_of("c0de", "https://a.test/cb"),
            &soon(3),
        ),
    )
    .await;
    assert_eq!(status_of(&got), 504, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("deadline"));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "cut at the deadline"
    );
}

#[tokio::test]
async fn the_redirect_uri_is_passed_as_given_and_never_reached() {
    let gh = github_client::fake::start(github_client::fake::Script::default());
    // A host the redirect URI names, which must never be reached.
    let elsewhere = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = elsewhere.local_addr().unwrap().port();
    let reached = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&reached);
    tokio::spawn(async move {
        while elsewhere.accept().await.is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let run = start_signing(&gh.url, Some((CLIENT_ID, CLIENT_SECRET))).await;
    for redirect in [
        format!("https://127.0.0.1:{port}/cb"),
        format!("https://localhost:{port}/cb?next=https://other.test/"),
    ] {
        let got = send_a(
            &run,
            &signin("application/json", &signin_of("c0de", &redirect)),
        )
        .await;
        assert_eq!(status_of(&got), 200, "{got}");
        let calls = gh.calls();
        assert_eq!(calls.last().unwrap().3["redirect_uri"], redirect.as_str());
    }
    assert_eq!(gh.calls().len(), 2, "GitHub's web root alone was asked");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        reached.load(Ordering::SeqCst),
        0,
        "the redirect URI was reached"
    );
}

#[tokio::test]
async fn without_a_signin_client_the_exchange_is_not_served() {
    let gh = github_client::fake::start(github_client::fake::Script::default());
    let run = start_signing(&gh.url, None).await;
    let got = send_a(&run, &signin("application/json", GOOD_SIGNIN)).await;
    assert_eq!(status_of(&got), 503, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("not-served"));
    // A body not of the form is still the protocol's 400.
    let got = send_a(&run, &signin("application/json", "{}")).await;
    assert_eq!(status_of(&got), 400, "{got}");
    assert_eq!(header_of(&got, UPSTREAM_ERROR), Some("protocol"));
    assert!(gh.calls().is_empty(), "nothing sent");
}
