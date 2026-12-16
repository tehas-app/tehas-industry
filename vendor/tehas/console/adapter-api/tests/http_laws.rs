//! The laws of `http.request` (docs/specs/2026-11-25-plugins-2.0.0-operator.md,
//! 10.3 and 10.4), each through the host function the adapter calls, on a
//! wire and keys held in memory: what reaches the wire is what the gate
//! sent, and nothing else went out.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tehas_adapter_api::bindings::tehas::adapter::http::{Answer, Error, Host, Outbound, Rule};
use tehas_adapter_api::bindings::tehas::adapter::outcome::Sent as WSent;
use tehas_adapter_api::http::grant::{
    Body, Call, Credential, Grant, Limits, Origin, Route, Type, Var,
};
use tehas_adapter_api::http::wire::{
    Cause, Decision, Fault, Incoming, Keys, Outgoing, Stamp, Wire,
};
use tehas_adapter_api::http::{Begin, Gate};
use tehas_ports::{At, Secret, Sent, Token};

const FACTORY: &str = "factory-token-bytes";
const PERSON: &str = "person-token-bytes";

/// One request as the wire saw it.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    url: String,
    credential: Option<String>,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    /// When the gate told the wire to stop waiting.
    deadline: Instant,
}

#[derive(Default)]
struct FakeWire {
    script: VecDeque<Result<Incoming, Fault>>,
    seen: Vec<Seen>,
    /// How long each request takes on the wire.
    pause: Duration,
    /// Whether the wire is an upstream's.
    upstream: bool,
}

impl Wire for FakeWire {
    fn send(&mut self, out: &Outgoing<'_>) -> Result<Incoming, Fault> {
        self.seen.push(Seen {
            method: out.method.to_string(),
            url: out.url.to_string(),
            credential: out.credential.map(|t| t.secret.expose().to_string()),
            headers: out.headers.to_vec(),
            body: out.body.map(<[u8]>::to_vec),
            deadline: out.deadline,
        });
        std::thread::sleep(self.pause);
        self.script.pop_front().unwrap_or_else(|| Ok(ok(b"{}")))
    }
    fn upstream(&self) -> bool {
        self.upstream
    }
}

/// Keys that mint a token when asked and keep it while it has the
/// renewal time left, so one mint serves many requests: `asked` counts
/// the mints. They watch for every token they gave.
struct FakeKeys {
    tokens: VecDeque<Token>,
    asked: u32,
    secrets: Vec<Vec<u8>>,
    /// How long each token takes to come.
    pause: Duration,
    /// When the gate said each token's request must leave by.
    by: Vec<Instant>,
    /// The token last minted.
    kept: Option<Token>,
    /// A token with less than this left is minted again.
    renew: Duration,
    /// Set, the keys have no token to give, kept or new.
    gone: Arc<AtomicBool>,
    /// Whether the keys watch for the tokens they mint.
    watching: bool,
    /// What core sent with the call beside its token.
    stamp: Stamp,
}

impl FakeKeys {
    fn new(tokens: Vec<Token>, renew: Duration) -> FakeKeys {
        FakeKeys {
            tokens: tokens.into(),
            asked: 0,
            secrets: vec![b"the-app-key".to_vec()],
            pause: Duration::ZERO,
            by: Vec::new(),
            kept: None,
            renew,
            gone: Arc::new(AtomicBool::new(false)),
            watching: true,
            stamp: Stamp::default(),
        }
    }
}

impl Keys for FakeKeys {
    fn factory(&mut self, _call: &str, by: Instant) -> Option<Token> {
        if self.gone.load(Ordering::Relaxed) {
            self.kept = None;
            return None;
        }
        let renew = self.renew.as_secs() as i64;
        if let Some(t) = self
            .kept
            .as_ref()
            .filter(|t| t.until.secs() - now() >= renew)
        {
            return Some(t.clone());
        }
        self.asked += 1;
        self.by.push(by);
        std::thread::sleep(self.pause);
        self.kept = self.tokens.pop_front();
        if let Some(t) = self.kept.as_ref().filter(|_| self.watching) {
            self.secrets.push(t.secret.expose().as_bytes().to_vec());
        }
        self.kept.clone()
    }
    fn secret_in(&self, bytes: &[u8]) -> bool {
        self.secrets
            .iter()
            .any(|s| bytes.windows(s.len()).any(|w| w == s.as_slice()))
    }
    fn stamp(&self) -> Stamp {
        self.stamp.clone()
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn token(secret: &str, secs_left: i64) -> Token {
    Token::new(Secret::new(secret), At::new(now() + secs_left))
}

fn ok(body: &[u8]) -> Incoming {
    answer(200, &[("Content-Type", "application/json")], body)
}

fn answer(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Incoming {
    Incoming {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: body.to_vec(),
        peer: None,
    }
}

fn grant() -> Grant {
    Grant::new(
        vec![
            Origin::new(
                "api",
                "https://api.example.com",
                true,
                &["GET", "HEAD", "POST", "PATCH"],
                Body::Bounded(4096),
            )
            .unwrap(),
            Origin::new(
                "uploads",
                "https://uploads.example.com",
                true,
                &["GET"],
                Body::None,
            )
            .unwrap(),
            Origin::new(
                "objects",
                "https://objects.example.net",
                false,
                &["GET"],
                Body::None,
            )
            .unwrap(),
        ],
        &["X-Api-Version"],
        &["X-Request-Id"],
    )
    .unwrap()
}

fn s(v: &str) -> String {
    v.to_string()
}

fn read_route() -> Route {
    Route {
        origin: s("api"),
        method: s("GET"),
        path: s("/spaces/{space}/{project}/items/{item}"),
        vars: vec![
            (s("space"), Var::Instance(s("acme"))),
            (s("project"), Var::Instance(s("widgets"))),
            (s("item"), Var::Adapter(Type::Number)),
        ],
        query: vec![(s("page"), Type::Number), (s("since"), Type::Datetime)],
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    }
}

fn label_route() -> Route {
    Route {
        origin: s("api"),
        method: s("POST"),
        path: s("/spaces/{space}/{project}/items/{item}/marks/{mark}"),
        vars: vec![
            (s("space"), Var::Instance(s("acme"))),
            (s("project"), Var::Instance(s("widgets"))),
            (s("item"), Var::Intent(s("7"))),
            (s("mark"), Var::Adapter(Type::Label)),
        ],
        query: vec![],
        body: Some(1024),
        write: true,
        idempotent: false,
        persisted: None,
    }
}

fn asset_route(origin: &str) -> Route {
    Route {
        origin: s(origin),
        method: s("GET"),
        path: s("/assets/{asset}"),
        vars: vec![(s("asset"), Var::Adapter(Type::BigId))],
        query: vec![],
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    }
}

fn call(credential: Credential, routes: Vec<Route>, writes: u32) -> Call {
    Call {
        method: s("tickets.ticket"),
        credential,
        routes,
        writes,
    }
}

fn reads() -> Call {
    call(
        Credential::Factory,
        vec![
            read_route(),
            asset_route("api"),
            asset_route("uploads"),
            asset_route("objects"),
        ],
        0,
    )
}

fn gate_with(limits: Limits, tokens: Vec<Token>) -> Gate<FakeWire, FakeKeys> {
    Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant(),
        limits,
        FakeWire::default(),
        FakeKeys::new(tokens, limits.renew),
    )
}

fn gate() -> Gate<FakeWire, FakeKeys> {
    gate_with(Limits::default(), vec![token(FACTORY, 3600)])
}

/// A gate with the factory's token, on an upstream's wire with all that
/// core sends beside the token, or on a direct one.
fn gate_on(limits: Limits, upstream: bool) -> Gate<FakeWire, FakeKeys> {
    let mut keys = FakeKeys::new(vec![token(FACTORY, 3600)], limits.renew);
    if upstream {
        let at: IpAddr = "192.0.2.7".parse().unwrap();
        keys.stamp = Stamp {
            request: Some([7; 16]),
            bound: Some(vec![(s("issues"), s("write"))]),
            resolved: vec![(s("api.example.com"), vec![at])],
        };
    }
    Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant(),
        limits,
        FakeWire {
            upstream,
            ..FakeWire::default()
        },
        keys,
    )
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

fn get(path: &str, args: &[(&str, &str)]) -> Outbound {
    Outbound {
        origin: s("api"),
        method: s("GET"),
        path: s(path),
        args: args.iter().map(|(k, v)| (s(k), s(v))).collect(),
        query: vec![],
        headers: vec![],
        body: None,
    }
}

fn item(n: &str) -> Outbound {
    get("/spaces/{space}/{project}/items/{item}", &[("item", n)])
}

fn label(mark: &str) -> Outbound {
    Outbound {
        origin: s("api"),
        method: s("POST"),
        path: s("/spaces/{space}/{project}/items/{item}/marks/{mark}"),
        args: vec![(s("mark"), s(mark))],
        query: vec![],
        headers: vec![(s("Content-Type"), s("application/json"))],
        body: Some(b"{}".to_vec()),
    }
}

fn refused(r: Result<Answer, Error>) -> Rule {
    match r {
        Err(Error::Refused(rule)) => rule,
        other => panic!("not refused: {other:?}"),
    }
}

fn after_send(r: Result<Answer, Error>) -> Rule {
    match r {
        Err(Error::RefusedAfterSend(rule)) => rule,
        other => panic!("not refused after the send: {other:?}"),
    }
}

#[test]
fn a_request_with_no_call_in_flight_is_refused_and_recorded() {
    let mut g = gate();
    assert_eq!(refused(g.request(item("7"))), Rule::NoCall);
    assert!(g.wire().seen.is_empty());
    assert_eq!(g.records().len(), 1);
    assert_eq!(g.records()[0].decision, Decision::Refused(Rule::NoCall));
    g.begin(reads(), soon(), None).unwrap();
    g.end();
    assert_eq!(refused(g.request(item("7"))), Rule::NoCall);
    assert!(g.wire().seen.is_empty());
}

#[test]
fn a_request_outside_the_calls_routes_is_refused() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![read_route()], 0),
        soon(),
        None,
    )
    .unwrap();
    let other = get("/spaces/{space}/{project}/secrets/{item}", &[("item", "7")]);
    assert_eq!(refused(g.request(other)), Rule::Route);
    let mut post = item("7");
    post.method = s("POST");
    assert_eq!(refused(g.request(post)), Rule::Route);
    let mut put = item("7");
    put.method = s("PUT");
    assert_eq!(refused(g.request(put)), Rule::Method);
    let mut elsewhere = item("7");
    elsewhere.origin = s("evil");
    assert_eq!(refused(g.request(elsewhere)), Rule::Origin);
    let mut url = item("7");
    url.origin = s("https://api.example.com");
    assert_eq!(refused(g.request(url)), Rule::Origin);
    assert!(g.wire().seen.is_empty());
    assert!(g.request(item("7")).is_ok());
    assert_eq!(
        g.wire().seen[0].url,
        "https://api.example.com/spaces/acme/widgets/items/7"
    );
}

#[test]
fn the_credential_follows_the_route_never_the_adapter() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    let mut asks = item("7");
    asks.headers = vec![(s("Authorization"), s("Bearer mine"))];
    assert_eq!(refused(g.request(asks)), Rule::Header);
    g.request(item("7")).unwrap();
    g.request(get("/assets/{asset}", &[("asset", "9")]))
        .unwrap();
    let mut no_key = get("/assets/{asset}", &[("asset", "9")]);
    no_key.origin = s("objects");
    g.request(no_key).unwrap();
    g.end();
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].credential.as_deref(), Some(FACTORY));
    assert_eq!(seen[1].credential.as_deref(), Some(FACTORY));
    assert_eq!(seen[2].credential, None, "a credential-less origin");
    assert_eq!(g.keys_asked(), 1, "one mint for the call");

    // A call of no credential carries none.
    let mut g = gate();
    g.begin(call(Credential::None, vec![read_route()], 0), soon(), None)
        .unwrap();
    g.request(item("7")).unwrap();
    assert_eq!(g.wire().seen[0].credential, None);
    assert_eq!(g.keys_asked(), 0);
}

#[test]
fn a_persons_token_is_good_only_in_the_call_it_came_with() {
    let mut g = gate();
    let person = call(Credential::Person, vec![read_route()], 0);
    assert!(matches!(
        g.begin(person.clone(), soon(), None),
        Err(Begin::Invalid(_))
    ));
    assert!(matches!(
        g.begin(reads(), soon(), Some(token(PERSON, 3600))),
        Err(Begin::Invalid(_))
    ));
    g.begin(person, soon(), Some(token(PERSON, 3600))).unwrap();
    g.request(item("7")).unwrap();
    g.end();
    g.begin(reads(), soon(), None).unwrap();
    g.request(item("8")).unwrap();
    let seen = &g.wire().seen;
    assert_eq!(seen[0].credential.as_deref(), Some(PERSON));
    assert_eq!(seen[1].credential.as_deref(), Some(FACTORY));
}

#[test]
fn the_gate_asks_the_keys_at_each_request_and_keeps_no_token() {
    // Keys that stop giving a token: the next request of the same call
    // has none, though the one before had a valid one.
    let mut g = gate();
    let gone = g.keys().gone.clone();
    g.begin(reads(), soon(), None).unwrap();
    g.request(item("7")).unwrap();
    gone.store(true, Ordering::Relaxed);
    assert_eq!(g.request(item("8")), Err(Error::Unavailable(WSent::No)));
    assert_eq!(g.wire().seen.len(), 1, "nothing went with the old token");
    assert_eq!(g.wire().seen[0].credential.as_deref(), Some(FACTORY));
}

#[test]
fn a_token_near_its_end_is_renewed_and_a_missing_one_sends_nothing() {
    let mut g = gate_with(
        Limits::default(),
        vec![token("short-lived", 300), token("renewed", 3600)],
    );
    g.begin(reads(), soon(), None).unwrap();
    g.request(item("7")).unwrap();
    g.request(item("8")).unwrap();
    g.request(item("9")).unwrap();
    assert_eq!(g.keys_asked(), 2);
    assert_eq!(g.wire().seen[0].credential.as_deref(), Some("short-lived"));
    assert_eq!(g.wire().seen[1].credential.as_deref(), Some("renewed"));
    assert_eq!(g.wire().seen[2].credential.as_deref(), Some("renewed"));

    let mut g = gate_with(Limits::default(), vec![]);
    g.begin(reads(), soon(), None).unwrap();
    assert_eq!(g.request(item("7")), Err(Error::Unavailable(WSent::No)));
    assert!(g.wire().seen.is_empty());

    let mut g = gate_with(Limits::default(), vec![token("gone", -1)]);
    g.begin(reads(), soon(), None).unwrap();
    assert_eq!(g.request(item("7")), Err(Error::Unavailable(WSent::No)));
    assert!(g.wire().seen.is_empty());

    let mut g = gate();
    g.begin(
        call(Credential::Person, vec![read_route()], 0),
        soon(),
        Some(token(PERSON, -1)),
    )
    .unwrap();
    assert_eq!(g.request(item("7")), Err(Error::Unavailable(WSent::No)));
    assert!(g.wire().seen.is_empty());
}

#[test]
fn the_instance_and_the_intent_fill_what_is_theirs() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 3),
        soon(),
        None,
    )
    .unwrap();
    let mut repo = label("x");
    repo.args.push((s("project"), s("other")));
    assert_eq!(refused(g.request(repo)), Rule::Path);
    let mut owner = label("x");
    owner.args.push((s("space"), s("acme")));
    assert_eq!(refused(g.request(owner)), Rule::Path, "even the right one");
    let mut other_item = label("x");
    other_item.args.push((s("item"), s("8")));
    assert_eq!(refused(g.request(other_item)), Rule::Path);
    assert!(g.wire().seen.is_empty());
    let mut same_item = label("kind:bug");
    same_item.args.push((s("item"), s("7")));
    g.request(same_item).unwrap();
    assert_eq!(
        g.wire().seen[0].url,
        "https://api.example.com/spaces/acme/widgets/items/7/marks/kind%3Abug"
    );
}

#[test]
fn a_segment_value_outside_its_rules_is_refused() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route(), read_route()], 1),
        soon(),
        None,
    )
    .unwrap();
    for mark in [
        "",
        ".",
        "..",
        "a/b",
        "a%2Fb",
        "kind%3Abug",
        "a\u{1}",
        "a\0",
        "a b",
        &"a".repeat(51),
    ] {
        assert_eq!(refused(g.request(label(mark))), Rule::Path, "{mark:?}");
    }
    for n in ["", "x", "12345678901", "-1", "7/8"] {
        assert_eq!(refused(g.request(item(n))), Rule::Path, "{n:?}");
    }
    assert_eq!(
        refused(g.request(get("/spaces/{space}/{project}/items/{item}", &[]))),
        Rule::Path
    );
    let mut extra = item("7");
    extra.args.push((s("page"), s("2")));
    assert_eq!(refused(g.request(extra)), Rule::Path);
    assert!(g.wire().seen.is_empty());
}

#[test]
fn the_query_is_the_routes_and_the_host_encodes_it() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    let with = |q: &[(&str, &str)]| {
        let mut r = item("7");
        r.query = q.iter().map(|(k, v)| (s(k), s(v))).collect();
        r
    };
    assert_eq!(refused(g.request(with(&[("state", "all")]))), Rule::Query);
    assert_eq!(refused(g.request(with(&[("page", "two")]))), Rule::Query);
    assert_eq!(
        refused(g.request(with(&[("page", "1"), ("page", "2")]))),
        Rule::Query
    );
    assert!(g.wire().seen.is_empty());
    g.request(with(&[("page", "2"), ("since", "2026-12-07T08:00:00Z")]))
        .unwrap();
    assert_eq!(
        g.wire().seen[0].url,
        "https://api.example.com/spaces/acme/widgets/items/7?page=2&since=2026-12-07T08%3A00%3A00Z"
    );
}

#[test]
fn headers_go_by_allow_list_both_ways() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    let long = "a".repeat(1025);
    for (k, v) in [
        ("Host", "evil.example"),
        ("Proxy-Authorization", "x"),
        ("Forwarded", "x"),
        ("X-Forwarded-Host", "x"),
        ("Connection", "close"),
        ("Transfer-Encoding", "chunked"),
        ("Content-Length", "1"),
        ("Authorization", "x"),
        ("Cookie", "x"),
        ("Tehas-Call", "x"),
        ("Idempotency-Key", "x"),
        ("X-Unlisted", "x"),
        ("Accept", "a\r\nX-Evil: 1"),
        ("Accept", "a\nb"),
        ("Accept", "a\0"),
        ("Accept", "a\u{1}b"),
        ("Accept", "a\u{7f}"),
        ("Accept", "a\u{1b}[0m"),
        ("Accept", "caf\u{e9}"),
        ("Accept", " leading"),
        ("Accept", "trailing\t"),
        ("Accept", long.as_str()),
    ] {
        let mut r = item("7");
        r.headers = vec![(s(k), s(v))];
        assert_eq!(refused(g.request(r)), Rule::Header, "{k} {v:?}");
    }
    for twice in [["Accept", "Accept"], ["Accept", "accept"]] {
        let mut r = item("7");
        r.headers = twice
            .iter()
            .map(|k| (s(k), s("application/json")))
            .collect();
        assert_eq!(refused(g.request(r)), Rule::Header, "{twice:?}");
    }
    assert!(g.wire().seen.is_empty());
    g.wire_mut().script.push_back(Ok(answer(
        200,
        &[
            ("Content-Type", "application/json"),
            ("ETag", "\"abc\""),
            ("X-Request-Id", "r1"),
            ("Set-Cookie", "s=1"),
            ("WWW-Authenticate", "Bearer"),
            ("Location", "https://api.example.com/x"),
            ("X-Unlisted", "1"),
        ],
        b"{}",
    )));
    let mut r = item("7");
    r.headers = vec![
        (s("Accept"), s("application/json")),
        (s("X-Api-Version"), s("2022-11-28")),
    ];
    let a = g.request(r).unwrap();
    let names: Vec<&str> = a.headers.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(names, ["Content-Type", "ETag", "X-Request-Id"]);
    assert_eq!(g.wire().seen[0].headers.len(), 2);
}

#[test]
fn a_body_keeps_its_route_and_its_caps() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route(), read_route()], 5),
        soon(),
        None,
    )
    .unwrap();
    let mut on_read = item("7");
    on_read.body = Some(b"x".to_vec());
    assert_eq!(refused(g.request(on_read)), Rule::Body);
    let mut big = label("x");
    big.body = Some(vec![b'a'; 1025]);
    assert_eq!(refused(g.request(big)), Rule::Body);
    assert!(g.wire().seen.is_empty());
    let mut fits = label("x");
    fits.body = Some(vec![b'a'; 1024]);
    g.request(fits).unwrap();
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn writes_stop_at_the_calls_number_and_after_a_maybe() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 2),
        soon(),
        None,
    )
    .unwrap();
    g.request(label("a")).unwrap();
    g.request(label("b")).unwrap();
    assert_eq!(refused(g.request(label("c"))), Rule::Writes);
    assert_eq!(g.wire().seen.len(), 2);
    g.end();

    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 3),
        soon(),
        None,
    )
    .unwrap();
    g.wire_mut()
        .script
        .push_back(Err(Fault::Unavailable(Sent::Maybe)));
    assert_eq!(g.request(label("a")), Err(Error::Unavailable(WSent::Maybe)));
    assert_eq!(refused(g.request(label("a"))), Rule::Writes);
    assert_eq!(g.wire().seen.len(), 1);
}

/// 5.4: a write that is not idempotent, answered past the answer's cap,
/// the wire's or the gate's own, may have been made: it is sent maybe and
/// never made again. An idempotent write is made again as before.
#[test]
fn a_write_answered_past_either_cap_is_maybe_and_never_made_again() {
    let small = Limits {
        answer: 8,
        ..Limits::default()
    };
    let past = |wire: bool| {
        if wire {
            Err(Fault::TooLarge)
        } else {
            Ok(ok(b"past the cap of the gate"))
        }
    };
    for (limits, wire) in [(Limits::default(), true), (small, false)] {
        let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
        g.begin(
            call(Credential::Factory, vec![label_route()], 3),
            soon(),
            None,
        )
        .unwrap();
        g.wire_mut().script.push_back(past(wire));
        assert_eq!(g.request(label("a")), Err(Error::TooLarge), "wire {wire}");
        assert_eq!(refused(g.request(label("a"))), Rule::Writes, "wire {wire}");
        assert_eq!(
            g.wire().seen.len(),
            1,
            "wire {wire}: the write was made once"
        );

        let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
        g.begin(
            call(Credential::Factory, vec![lock_route()], 3),
            soon(),
            None,
        )
        .unwrap();
        g.wire_mut().script.push_back(past(wire));
        assert_eq!(g.request(lock("7")), Err(Error::TooLarge), "wire {wire}");
        g.request(lock("7"))
            .unwrap_or_else(|e| panic!("wire {wire}: the idempotent write goes again: {e:?}"));
        assert_eq!(g.wire().seen.len(), 2, "wire {wire}");
    }
}

/// One write sent and refused or failed after it left, as
/// `a_write_refused_after_the_send_is_maybe_and_never_made_again` holds it.
struct Gone {
    name: &'static str,
    limits: Limits,
    pause: Duration,
    writes: u32,
    routes: Vec<Route>,
    /// Whether the wire is an upstream's, core's stamp full.
    upstream: bool,
    req: fn() -> Outbound,
    script: Vec<Result<Incoming, Fault>>,
    want: Error,
}

/// 5.4: a write that is not idempotent, once its request left or may
/// have, may have been made, whatever ends it but its answer: a redirect
/// refused, an answer holding a secret, an answer past either cap, a fault
/// of the wire sent maybe, an answer an upstream names its own error in,
/// and every hop of a write redirected on a read method that is held,
/// timed out or failed past the first. Each holds the write's routes, so
/// the same write is refused and never made again. A write refused before
/// it left, or that the wire never sent, is made again as before, and so
/// is an idempotent write, even where a hop past it is one that is not.
#[test]
fn a_write_refused_after_the_send_is_maybe_and_never_made_again() {
    let d = Limits::default();
    let none = Duration::ZERO;
    let unlock_route = || item_route("unlock", true, false);
    let to = |n: u32| redirect_to(&format!("/spaces/acme/widgets/items/{n}/unlock"));
    // A hop past the first onto a write route of its own, so that what
    // ends it is the hop and not the route the first hop left on.
    let close = |n: u32| redirect_to(&format!("/spaces/acme/widgets/items/{n}/close"));
    let both = || vec![unlock_route(), item_route("close", true, false)];
    let seven = || unlock("7");
    let marked = || label("x");
    let after = Error::RefusedAfterSend;
    let cases = vec![
        Gone {
            name: "a write answered 303",
            limits: d,
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: false,
            req: marked,
            script: vec![Ok(answer(
                303,
                &[("Location", "/spaces/acme/widgets/items/7/marks/x")],
                b"",
            ))],
            want: after(Rule::Redirect),
        },
        Gone {
            name: "a write redirected off the grant",
            limits: d,
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: false,
            req: marked,
            script: vec![Ok(answer(
                302,
                &[("Location", "https://evil.example/x")],
                b"",
            ))],
            want: after(Rule::Redirect),
        },
        Gone {
            name: "a write answered with the factory's token",
            limits: d,
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: false,
            req: marked,
            script: vec![Ok(ok(format!("{{\"t\":\"{FACTORY}\"}}").as_bytes()))],
            want: after(Rule::Secret),
        },
        Gone {
            name: "a write answered with a key the host keeps",
            limits: d,
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: false,
            req: marked,
            script: vec![Ok(answer(200, &[("ETag", "the-app-key")], b""))],
            want: after(Rule::Secret),
        },
        Gone {
            name: "a write answered past the wire's cap",
            limits: d,
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: false,
            req: marked,
            script: vec![Err(Fault::TooLarge)],
            want: Error::TooLarge,
        },
        Gone {
            name: "a write answered past the gate's cap",
            limits: Limits { answer: 8, ..d },
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: false,
            req: marked,
            script: vec![Ok(ok(b"past the cap of the gate"))],
            want: Error::TooLarge,
        },
        Gone {
            name: "a write the wire says may have left",
            limits: d,
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: false,
            req: marked,
            script: vec![Err(Fault::Timeout(Sent::Maybe))],
            want: Error::Timeout(WSent::Maybe),
        },
        Gone {
            name: "a write the upstream answered with its own fault",
            limits: d,
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: false,
            req: marked,
            script: vec![Err(Fault::Upstream(Sent::No, Cause::Supplier))],
            want: Error::Unavailable(WSent::Maybe),
        },
        Gone {
            name: "a write an upstream answered with its error header",
            limits: d,
            pause: none,
            writes: 5,
            routes: vec![label_route()],
            upstream: true,
            req: marked,
            script: vec![Ok(answer(
                502,
                &[("Tehas-Upstream-Error", "supplier")],
                b"",
            ))],
            want: Error::Unavailable(WSent::Maybe),
        },
        Gone {
            name: "a write redirected past the redirects",
            limits: Limits { redirects: 1, ..d },
            pause: none,
            writes: 5,
            routes: both(),
            upstream: false,
            req: seven,
            script: vec![close(8), close(9)],
            want: after(Rule::Redirect),
        },
        Gone {
            name: "a write redirected onto its route, writes to spare",
            limits: d,
            pause: none,
            writes: 2,
            routes: vec![unlock_route()],
            upstream: false,
            req: seven,
            script: vec![to(8)],
            want: after(Rule::Writes),
        },
        Gone {
            name: "a write redirected past the deadline",
            limits: Limits {
                request: Duration::from_millis(50),
                ..d
            },
            pause: Duration::from_millis(100),
            writes: 5,
            routes: both(),
            upstream: false,
            req: seven,
            script: vec![close(8)],
            want: Error::Timeout(WSent::Maybe),
        },
        Gone {
            name: "a write redirected with no credential to send",
            limits: Limits {
                renew: Duration::from_secs(7200),
                ..d
            },
            pause: none,
            writes: 5,
            routes: both(),
            upstream: false,
            req: seven,
            script: vec![close(8)],
            want: Error::Unavailable(WSent::Maybe),
        },
        Gone {
            name: "a write redirected to a hop the wire could not send",
            limits: d,
            pause: none,
            writes: 5,
            routes: both(),
            upstream: false,
            req: seven,
            script: vec![close(8), Err(Fault::Unavailable(Sent::No))],
            want: Error::Unavailable(WSent::Maybe),
        },
        Gone {
            name: "a write redirected to a hop the wire timed out unsent",
            limits: d,
            pause: none,
            writes: 5,
            routes: both(),
            upstream: false,
            req: seven,
            script: vec![close(8), Err(Fault::Timeout(Sent::No))],
            want: Error::Timeout(WSent::Maybe),
        },
    ];
    let mut again = Vec::new();
    for c in cases {
        let name = c.name;
        let mut g = gate_on(c.limits, c.upstream);
        g.begin(call(Credential::Factory, c.routes, c.writes), soon(), None)
            .unwrap();
        g.wire_mut().pause = c.pause;
        g.wire_mut().script.extend(c.script);
        assert_eq!(g.request((c.req)()), Err(c.want), "{name}");
        let sent = g.wire().seen.len();
        assert!(sent > 0, "{name}: the write left");
        let second = g.request((c.req)());
        if second != Err(Error::Refused(Rule::Writes)) || g.wire().seen.len() != sent {
            again.push(format!("{name}: {second:?}"));
        }
    }
    assert!(again.is_empty(), "made again: {again:#?}");

    // Refused before it left, or never sent by the wire: made again.
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 5),
        soon(),
        None,
    )
    .unwrap();
    let mut big = label("x");
    big.body = Some(vec![b'a'; 1025]);
    assert_eq!(refused(g.request(big)), Rule::Body);
    assert!(g.wire().seen.is_empty());
    g.wire_mut()
        .script
        .push_back(Err(Fault::Unavailable(Sent::No)));
    assert_eq!(g.request(label("x")), Err(Error::Unavailable(WSent::No)));
    g.request(label("x"))
        .unwrap_or_else(|e| panic!("a write that never left goes again: {e:?}"));
    assert_eq!(g.wire().seen.len(), 2);

    // An idempotent write refused after its send is made again.
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![lock_route()], 5),
        soon(),
        None,
    )
    .unwrap();
    g.wire_mut()
        .script
        .push_back(Ok(ok(format!("{{\"t\":\"{FACTORY}\"}}").as_bytes())));
    assert_eq!(after_send(g.request(lock("7"))), Rule::Secret);
    g.request(lock("7"))
        .unwrap_or_else(|e| panic!("the idempotent write goes again: {e:?}"));
    assert_eq!(g.wire().seen.len(), 2);

    // An idempotent write redirected onto one that is not: the hop that
    // left holds its route, the first hop's holds nothing.
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![lock_route(), unlock_route()], 5),
        soon(),
        None,
    )
    .unwrap();
    g.wire_mut().script.extend([
        redirect_to("/spaces/acme/widgets/items/8/unlock"),
        Ok(ok(format!("{{\"t\":\"{FACTORY}\"}}").as_bytes())),
    ]);
    assert_eq!(after_send(g.request(lock("7"))), Rule::Secret);
    assert_eq!(g.wire().seen.len(), 2);
    assert_eq!(refused(g.request(unlock("8"))), Rule::Writes);
    assert_eq!(
        g.wire().seen.len(),
        2,
        "the write the hop made is not made again"
    );
    g.request(lock("7"))
        .unwrap_or_else(|e| panic!("the idempotent write goes again: {e:?}"));
    assert_eq!(g.wire().seen.len(), 3);
}

/// 5.4 within one request: a write that is not idempotent on a read
/// method, redirected onto a route one of its hops already left on, may
/// already have been made. The hop is held and never sent, however many
/// redirects the supplier answers, and the same write is not made again
/// in the call.
#[test]
fn a_write_redirected_onto_a_route_it_left_on_is_sent_once() {
    let mut g = gate();
    g.begin(
        call(
            Credential::Factory,
            vec![item_route("unlock", true, false)],
            5,
        ),
        soon(),
        None,
    )
    .unwrap();
    let again = || redirect_to("/spaces/acme/widgets/items/7/unlock");
    g.wire_mut()
        .script
        .extend([again(), again(), Ok(ok(b"{}"))]);
    assert_eq!(after_send(g.request(unlock("7"))), Rule::Writes);
    assert_eq!(g.wire().seen.len(), 1, "the write left once");
    assert_eq!(refused(g.request(unlock("7"))), Rule::Writes);
    assert_eq!(g.wire().seen.len(), 1, "and is not made again");

    // A hop whose path two routes name is held where any of them, not the
    // first alone, is a route the request left on.
    let mut g = gate();
    g.begin(
        call(
            Credential::Factory,
            vec![
                item_route("unlock", true, false),
                item_route("{what}", true, false),
            ],
            5,
        ),
        soon(),
        None,
    )
    .unwrap();
    g.wire_mut().script.extend([again(), Ok(ok(b"{}"))]);
    assert_eq!(after_send(g.request(what("7", "other"))), Rule::Writes);
    assert_eq!(g.wire().seen.len(), 1, "the write left once");
}

fn lock_route() -> Route {
    Route {
        origin: s("api"),
        method: s("GET"),
        path: s("/spaces/{space}/{project}/items/{item}/lock"),
        vars: vec![
            (s("space"), Var::Instance(s("acme"))),
            (s("project"), Var::Instance(s("widgets"))),
            (s("item"), Var::Adapter(Type::Number)),
        ],
        query: vec![],
        body: None,
        write: true,
        idempotent: true,
        persisted: None,
    }
}

fn lock(n: &str) -> Outbound {
    get(
        "/spaces/{space}/{project}/items/{item}/lock",
        &[("item", n)],
    )
}

#[test]
fn a_write_on_a_read_method_is_held_to_its_writes_at_every_redirect_hop() {
    let limits = Limits {
        pass: 5,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.begin(
        call(Credential::Factory, vec![lock_route()], 1),
        soon(),
        None,
    )
    .unwrap();
    assert_eq!(g.left(), 4);
    g.wire_mut().script.extend([
        redirect_to("/spaces/acme/widgets/items/8/lock"),
        redirect_to("/spaces/acme/widgets/items/9/lock"),
    ]);
    assert_eq!(after_send(g.request(lock("7"))), Rule::Writes);
    assert_eq!(
        g.wire().seen.len(),
        1,
        "the hop past the writes is not sent"
    );
    assert_eq!(g.records().len(), 1);
    assert_eq!(
        g.records()[0].decision,
        Decision::RefusedAfterSend(Rule::Writes)
    );
    g.end();
    assert_eq!(g.left(), 4, "the write made is spent, and end never wraps");

    // With writes to spare, each hop spends one and the last is answered.
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.begin(
        call(Credential::Factory, vec![lock_route()], 3),
        soon(),
        None,
    )
    .unwrap();
    g.wire_mut().script.extend([
        redirect_to("/spaces/acme/widgets/items/8/lock"),
        redirect_to("/spaces/acme/widgets/items/9/lock"),
    ]);
    g.request(lock("7")).unwrap();
    assert_eq!(g.wire().seen.len(), 3);
    g.end();
    assert_eq!(g.left(), 2);
}

/// A call of one write over a read route and a write route on the same
/// read method.
fn read_and_lock(writes: u32) -> Call {
    call(
        Credential::Factory,
        vec![read_route(), lock_route()],
        writes,
    )
}

#[test]
fn a_read_redirected_to_a_write_route_is_refused_and_not_followed_with_the_credential() {
    let limits = Limits {
        pass: 5,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.begin(read_and_lock(1), soon(), None).unwrap();
    assert_eq!(g.left(), 4);
    g.wire_mut().script.extend([
        redirect_to("/spaces/acme/widgets/items/8/lock"),
        redirect_to("/spaces/acme/widgets/items/9/lock"),
    ]);
    assert_eq!(after_send(g.request(item("7"))), Rule::Redirect);
    let seen: Vec<&str> = g.wire().seen.iter().map(|w| w.url.as_str()).collect();
    assert_eq!(
        seen,
        ["https://api.example.com/spaces/acme/widgets/items/7"],
        "no hop onto the write route left the host"
    );
    assert_eq!(
        g.records()[0].decision,
        Decision::RefusedAfterSend(Rule::Redirect)
    );
    assert_eq!(g.left(), 3, "the read is charged to the pass");

    // The second redirect of the proof was never asked for. The write the
    // call holds is still its own, and only one.
    assert_eq!(g.wire_mut().script.len(), 1);
    g.wire_mut().script.clear();
    g.request(lock("5")).unwrap();
    assert_eq!(refused(g.request(lock("6"))), Rule::Writes);
    let locks = g
        .wire()
        .seen
        .iter()
        .filter(|w| w.url.ends_with("/lock"))
        .count();
    assert_eq!(locks, 1, "write route requests never pass the cap of one");
    g.end();
    assert_eq!(g.left(), 3, "end hands back no write that was spent");

    // A write redirected to a read route changes its class too: refused.
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.begin(read_and_lock(2), soon(), None).unwrap();
    g.wire_mut()
        .script
        .push_back(redirect_to("/spaces/acme/widgets/items/8"));
    assert_eq!(after_send(g.request(lock("7"))), Rule::Redirect);
    assert_eq!(g.wire().seen.len(), 1);
    assert_eq!(g.left(), 3, "the refused hop spends no read");
    g.end();
    assert_eq!(g.left(), 4, "the write made is spent, the other goes back");
}

/// A route of `class` (write, idempotent) on the read method under
/// items/{item}, ending in `last`, a literal or the variable `{what}`.
fn item_route(last: &str, write: bool, idempotent: bool) -> Route {
    let mut vars = vec![
        (s("space"), Var::Instance(s("acme"))),
        (s("project"), Var::Instance(s("widgets"))),
        (s("item"), Var::Adapter(Type::Number)),
    ];
    if last == "{what}" {
        vars.push((s("what"), Var::Adapter(Type::Label)));
    }
    Route {
        origin: s("api"),
        method: s("GET"),
        path: format!("/spaces/{{space}}/{{project}}/items/{{item}}/{last}"),
        vars,
        query: vec![],
        body: None,
        write,
        idempotent,
        persisted: None,
    }
}

fn what(n: &str, w: &str) -> Outbound {
    get(
        "/spaces/{space}/{project}/items/{item}/{what}",
        &[("item", n), ("what", w)],
    )
}

fn unlock(n: &str) -> Outbound {
    get(
        "/spaces/{space}/{project}/items/{item}/unlock",
        &[("item", n)],
    )
}

#[test]
fn a_route_set_where_both_classes_name_one_path_never_begins() {
    let mut marked = lock_route();
    marked.path = s("/spaces/{space}/{project}/items/marked");
    marked.vars.retain(|(k, _)| k != "item");
    for routes in [
        vec![read_route(), marked.clone()],
        vec![marked, read_route()],
    ] {
        let mut g = gate();
        assert!(matches!(
            g.begin(call(Credential::Factory, routes, 1), soon(), None),
            Err(Begin::Invalid(_))
        ));
        assert_eq!(g.left(), Limits::default().pass, "nothing was reserved");
        assert_eq!(refused(g.request(item("7"))), Rule::NoCall);
        assert!(g.wire().seen.is_empty());
    }
}

#[test]
fn the_round_three_proof_fails_closed_at_begin() {
    // A read route whose last segment the adapter fills, and a write route
    // on the same method whose path it can name: the adapter would reach
    // the write route's path as reads, past the call's one write.
    let limits = Limits {
        pass: 5,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    let routes = vec![item_route("{what}", false, true), lock_route()];
    assert!(matches!(
        g.begin(call(Credential::Factory, routes, 1), soon(), None),
        Err(Begin::Invalid(_))
    ));
    assert_eq!(g.left(), 5, "nothing was reserved");
    assert_eq!(refused(g.request(what("8", "lock"))), Rule::NoCall);
    assert_eq!(refused(g.request(what("9", "lock"))), Rule::NoCall);
    assert_eq!(refused(g.request(lock("5"))), Rule::NoCall);
    assert!(
        g.wire().seen.is_empty(),
        "no request on the write path left"
    );
    g.end();
    assert_eq!(g.left(), 5);
}

#[test]
fn two_write_routes_that_differ_in_idempotence_and_name_one_path_never_begin() {
    for routes in [
        vec![
            item_route("{what}", true, true),
            item_route("unlock", true, false),
        ],
        vec![
            item_route("unlock", true, false),
            item_route("{what}", true, true),
        ],
        vec![
            item_route("{what}", false, true),
            item_route("unlock", false, false),
        ],
    ] {
        let mut g = gate();
        assert!(matches!(
            g.begin(call(Credential::Factory, routes, 3), soon(), None),
            Err(Begin::Invalid(_))
        ));
        assert!(g.wire().seen.is_empty());
    }
}

#[test]
fn routes_a_supplier_may_read_as_one_path_never_begin() {
    // A read route ending in a slash beside a write route on the same
    // method: a supplier that drops the slash serves the write route's
    // path to a read. The overlap test reads a trailing slash as absent.
    let slashed = Route {
        path: s("/spaces/{space}/{project}/items/{item}/{what}/"),
        ..item_route("{what}", false, true)
    };
    // And a read route that is the write route's path with a slash.
    let lock_slash = Route {
        path: s("/spaces/{space}/{project}/items/{item}/lock/"),
        write: false,
        ..lock_route()
    };
    // A read route and a write route whose literals differ in case alone:
    // a supplier may read them as one path. They overlap.
    let upper = item_route("Lock", false, true);
    for routes in [
        vec![slashed.clone(), lock_route()],
        vec![lock_route(), slashed.clone()],
        vec![lock_slash.clone(), lock_route()],
        vec![lock_route(), lock_slash],
        vec![upper.clone(), lock_route()],
        vec![lock_route(), upper],
        vec![
            item_route("UNLOCK", true, true),
            item_route("unlock", true, false),
        ],
    ] {
        let mut g = gate();
        assert!(matches!(
            g.begin(call(Credential::Factory, routes, 1), soon(), None),
            Err(Begin::Invalid(_))
        ));
        assert_eq!(g.left(), Limits::default().pass, "nothing was reserved");
        assert_eq!(refused(g.request(lock("8"))), Rule::NoCall);
        assert!(g.wire().seen.is_empty());
    }

    // A template that ends in a slash is accepted, and its request is sent
    // as the template names it.
    let mut g = gate();
    g.begin(call(Credential::Factory, vec![slashed], 0), soon(), None)
        .unwrap();
    let notes = get(
        "/spaces/{space}/{project}/items/{item}/{what}/",
        &[("item", "7"), ("what", "notes")],
    );
    g.request(notes).unwrap();
    assert_eq!(
        g.wire().seen[0].url,
        "https://api.example.com/spaces/acme/widgets/items/7/notes/"
    );

    // A redirect onto the write route's path with a trailing slash, or in
    // another case, fits no route as it was written: refused after the
    // send.
    for to in [
        "/spaces/acme/widgets/items/8/lock/",
        "/spaces/acme/widgets/items/8/LOCK",
    ] {
        let mut g = gate();
        g.begin(read_and_lock(1), soon(), None).unwrap();
        g.wire_mut().script.push_back(redirect_to(to));
        assert_eq!(after_send(g.request(lock("7"))), Rule::Redirect, "{to}");
        assert_eq!(g.wire().seen.len(), 1, "{to}");
    }
}

#[test]
fn a_route_set_without_overlap_still_works() {
    // Different segment counts, different literals, or different methods
    // never name one path, whatever their classes.
    let mut g = gate();
    let routes = vec![
        read_route(),
        lock_route(),
        item_route("unlock", true, false),
        label_route(),
    ];
    g.begin(call(Credential::Factory, routes, 3), soon(), None)
        .unwrap();
    g.request(item("7")).unwrap();
    g.request(lock("7")).unwrap();
    g.request(unlock("7")).unwrap();
    g.request(label("a")).unwrap();
    assert_eq!(g.wire().seen.len(), 4);
    assert_eq!(refused(g.request(lock("8"))), Rule::Writes);
    g.end();

    // Routes of one class may name one path: a request is charged the same
    // whichever names it.
    let mut g = gate();
    let routes = vec![
        item_route("notes", false, true),
        item_route("{what}", false, true),
    ];
    g.begin(call(Credential::Factory, routes, 0), soon(), None)
        .unwrap();
    g.request(what("7", "notes")).unwrap();
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn every_hop_the_first_included_is_charged_to_the_routes_its_path_names() {
    // Two write routes, neither idempotent, that both name items/5/unlock.
    let routes = || {
        vec![
            item_route("{what}", true, false),
            item_route("unlock", true, false),
        ]
    };

    // A maybe on the named route holds the first hop on the other.
    let mut g = gate();
    g.begin(call(Credential::Factory, routes(), 3), soon(), None)
        .unwrap();
    g.wire_mut()
        .script
        .push_back(Err(Fault::Unavailable(Sent::Maybe)));
    assert_eq!(
        g.request(unlock("5")),
        Err(Error::Unavailable(WSent::Maybe))
    );
    assert_eq!(refused(g.request(what("5", "unlock"))), Rule::Writes);
    assert_eq!(refused(g.request(unlock("5"))), Rule::Writes);
    assert_eq!(
        g.wire().seen.len(),
        1,
        "the path that may be done is sent once"
    );
    g.end();

    // And the other way round, and at a redirect hop from a write route
    // that names no path of theirs.
    let mut close = lock_route();
    close.path = s("/spaces/{space}/{project}/close/{item}");
    let mut g = gate();
    let mut three = routes();
    three.push(close);
    g.begin(call(Credential::Factory, three, 3), soon(), None)
        .unwrap();
    g.wire_mut()
        .script
        .push_back(Err(Fault::Timeout(Sent::Maybe)));
    assert_eq!(
        g.request(what("5", "unlock")),
        Err(Error::Timeout(WSent::Maybe))
    );
    assert_eq!(refused(g.request(unlock("5"))), Rule::Writes);
    g.wire_mut()
        .script
        .push_back(redirect_to("/spaces/acme/widgets/items/5/unlock"));
    let close = get("/spaces/{space}/{project}/close/{item}", &[("item", "6")]);
    assert_eq!(after_send(g.request(close)), Rule::Writes);
    assert_eq!(g.wire().seen.len(), 2);
    g.end();

    // Every first hop spends one of the call's writes, whichever route the
    // adapter named, and none of the pass's reads.
    let limits = Limits {
        pass: 5,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.begin(call(Credential::Factory, routes(), 2), soon(), None)
        .unwrap();
    assert_eq!(g.left(), 3);
    g.request(what("5", "unlock")).unwrap();
    g.request(what("6", "close")).unwrap();
    assert_eq!(refused(g.request(unlock("7"))), Rule::Writes);
    assert_eq!(g.wire().seen.len(), 2);
    g.end();
    assert_eq!(g.left(), 3, "no read was charged, no write given back");
}

#[test]
fn a_path_two_write_routes_name_is_held_to_the_strictest_whatever_their_order() {
    // The example of the issue: an idempotent write route whose last
    // segment the adapter fills, and a write route that is not idempotent
    // and names one of its paths. Listed either way, the call never
    // begins, so no request can be held to the laxer route's flags.
    let lax = || item_route("{what}", true, true);
    let strict = || item_route("unlock", true, false);
    for routes in [vec![lax(), strict()], vec![strict(), lax()]] {
        let mut g = gate();
        assert!(matches!(
            g.begin(call(Credential::Factory, routes, 3), soon(), None),
            Err(Begin::Invalid(_))
        ));
        assert_eq!(refused(g.request(unlock("5"))), Rule::NoCall);
        assert!(g.wire().seen.is_empty());
    }

    // Routes of one class that name one path: a maybe on that path holds
    // every route that names it, listed either way, at the first hop and
    // at a redirect hop alike.
    let mut close = lock_route();
    close.path = s("/spaces/{space}/{project}/close/{item}");
    let both = || item_route("{what}", true, false);
    for routes in [
        vec![both(), strict(), close.clone()],
        vec![strict(), both(), close.clone()],
    ] {
        let mut g = gate();
        g.begin(call(Credential::Factory, routes, 3), soon(), None)
            .unwrap();
        g.wire_mut()
            .script
            .push_back(Err(Fault::Timeout(Sent::Maybe)));
        assert_eq!(g.request(unlock("5")), Err(Error::Timeout(WSent::Maybe)));
        assert_eq!(refused(g.request(what("5", "unlock"))), Rule::Writes);
        g.wire_mut()
            .script
            .push_back(redirect_to("/spaces/acme/widgets/items/5/unlock"));
        let shut = get("/spaces/{space}/{project}/close/{item}", &[("item", "6")]);
        assert_eq!(after_send(g.request(shut)), Rule::Writes);
        let unlocks = g
            .wire()
            .seen
            .iter()
            .filter(|w| w.url.ends_with("/items/5/unlock"))
            .count();
        assert_eq!(unlocks, 1, "the path that may be done is sent once");
    }
}

#[test]
fn a_chain_of_write_redirects_never_passes_the_write_cap() {
    let limits = Limits {
        pass: 6,
        redirects: 5,
        ..Limits::default()
    };
    for cap in 1..=3u32 {
        let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
        g.begin(read_and_lock(cap), soon(), None).unwrap();
        g.wire_mut()
            .script
            .extend((8..13).map(|n| redirect_to(&format!("/spaces/acme/widgets/items/{n}/lock"))));
        assert_eq!(after_send(g.request(lock("7"))), Rule::Writes);
        assert_eq!(g.wire().seen.len() as u32, cap, "cap {cap}");
        assert_eq!(refused(g.request(lock("5"))), Rule::Writes);
        assert_eq!(g.left(), 6 - cap, "no read is charged for a write hop");
        g.end();
        assert_eq!(g.left(), 6 - cap, "end hands back no write that was spent");
    }
}

#[test]
fn a_write_call_reserves_its_writes_or_sends_nothing() {
    let limits = Limits {
        pass: 3,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    let writes = call(Credential::Factory, vec![label_route()], 4);
    assert_eq!(g.begin(writes, soon(), None), Err(Begin::Spent));
    assert_eq!(refused(g.request(label("a"))), Rule::NoCall);
    assert!(g.wire().seen.is_empty());
    g.begin(
        call(Credential::Factory, vec![label_route()], 2),
        soon(),
        None,
    )
    .unwrap();
    assert_eq!(g.left(), 1);
    g.request(label("a")).unwrap();
    g.end();
    assert_eq!(g.left(), 2, "the write not made goes back");
}

#[test]
fn the_paging_limit_cuts_and_the_budget_is_spent() {
    let limits = Limits {
        call: 2,
        pass: 3,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600), token(FACTORY, 3600)]);
    g.begin(reads(), soon(), None).unwrap();
    g.request(item("1")).unwrap();
    g.request(item("2")).unwrap();
    assert_eq!(g.request(item("3")), Err(Error::Cut));
    g.end();
    g.begin(reads(), soon(), None).unwrap();
    g.request(item("4")).unwrap();
    assert_eq!(g.request(item("5")), Err(Error::Spent));
    assert_eq!(g.wire().seen.len(), 3);
}

#[test]
fn requests_answered_unsent_cost_from_a_cap_of_their_own() {
    let limits = Limits {
        unsent: 3,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    assert_eq!(refused(g.request(item("7"))), Rule::NoCall);
    g.begin(reads(), soon(), None).unwrap();
    assert_eq!(refused(g.request(item("x"))), Rule::Path);
    let mut bad = item("7");
    bad.headers = vec![(s("X-Unlisted"), s("1"))];
    assert_eq!(refused(g.request(bad.clone())), Rule::Header);
    for _ in 0..10_000 {
        assert_eq!(g.request(bad.clone()), Err(Error::Cut));
    }
    let decisions: Vec<Decision> = g.records().iter().map(|r| r.decision).collect();
    assert_eq!(
        decisions,
        [
            Decision::Refused(Rule::NoCall),
            Decision::Refused(Rule::Path),
            Decision::Refused(Rule::Header),
            Decision::Held
        ]
    );
    assert_eq!(g.left(), Limits::default().pass);
    assert!(g.wire().seen.is_empty());
    // A request the gate lets through still goes out and is recorded.
    g.request(item("7")).unwrap();
    assert_eq!(g.records().len(), 5);
    assert_eq!(g.wire().seen.len(), 1);

    // A request held at the paging limit is one of them too.
    let limits = Limits {
        call: 1,
        unsent: 2,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.begin(reads(), soon(), None).unwrap();
    g.request(item("1")).unwrap();
    for _ in 0..1000 {
        assert_eq!(g.request(item("2")), Err(Error::Cut));
    }
    assert_eq!(g.records().len(), 4);
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn past_the_calls_deadline_nothing_is_sent() {
    // Half a second left is inside the one second margin: the call does
    // not begin, so no request of it can leave.
    let mut g = gate();
    assert_eq!(
        g.begin(reads(), Instant::now() + Duration::from_millis(500), None),
        Err(Begin::Late)
    );
    assert_eq!(refused(g.request(item("7"))), Rule::NoCall);
    assert!(g.wire().seen.is_empty());
}

#[test]
fn a_call_begun_at_or_past_its_deadline_less_the_margin_never_begins() {
    // #4493: begin takes the call's deadline, and one begun at it, past
    // it, or within the one second margin of it is refused before any
    // byte leaves. A write call so refused reserves nothing.
    let now = Instant::now();
    for (what, deadline) in [
        (
            "past",
            now.checked_sub(Duration::from_secs(1)).unwrap_or(now),
        ),
        ("at", now),
        ("inside the margin", now + Duration::from_millis(900)),
    ] {
        let mut g = gate();
        let left = g.left();
        assert_eq!(
            g.begin(
                call(Credential::Factory, vec![label_route()], 3),
                deadline,
                None
            ),
            Err(Begin::Late),
            "{what}"
        );
        assert_eq!(g.left(), left, "{what}: no write was reserved");
        assert_eq!(refused(g.request(label("bug"))), Rule::NoCall, "{what}");
        assert!(g.wire().seen.is_empty(), "{what}: nothing left");
        assert_eq!(g.keys_asked(), 0, "{what}: no token was asked for");
    }
    let mut g = gate();
    g.begin(reads(), Instant::now() + Duration::from_secs(3), None)
        .expect("a call with time past its margin begins");
    g.request(item("7")).expect("and its request leaves");
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn each_hop_takes_what_remains_less_the_one_second_margin() {
    // The deadline the wire is given is the call's, less one second: the
    // margin this hop keeps before it hands the rest on.
    let mut g = gate();
    let deadline = Instant::now() + Duration::from_secs(10);
    g.begin(reads(), deadline, None).unwrap();
    g.request(item("7")).unwrap();
    assert_eq!(
        g.wire().seen[0].deadline,
        deadline - Duration::from_secs(1),
        "the wire stops one second before the call does"
    );
}

#[test]
fn a_token_that_comes_past_the_margin_sends_nothing_and_answers_the_timeout() {
    // The keys may wait on the caller for a renewal: the clock is read
    // again once the token came, and a request whose time went while it
    // waited is held, sent no.
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant(),
        Limits::default(),
        FakeWire::default(),
        FakeKeys {
            secrets: Vec::new(),
            pause: Duration::from_secs(2),
            ..FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew)
        },
    );
    let deadline = Instant::now() + Duration::from_millis(2500);
    g.begin(reads(), deadline, None).unwrap();
    assert_eq!(g.request(item("7")), Err(Error::Timeout(WSent::No)));
    assert!(g.wire().seen.is_empty(), "nothing left past the margin");
    assert_eq!(g.keys_asked(), 1);
    assert_eq!(
        g.keys().by,
        [deadline - Duration::from_secs(1)],
        "the keys were told the request's own end"
    );
    assert_eq!(g.records()[0].decision, Decision::Held);
}

#[test]
fn a_call_that_enters_just_before_its_deadline_and_pages_sends_nothing_past_it() {
    // #4493, the gate's half: with the margin of 10.9, a call begun with
    // a little more than its margin left sends its first page, and the
    // page asked once the margin is reached answers the timeout, sent no.
    let mut g = gate();
    let deadline = Instant::now() + Duration::from_millis(1600);
    g.begin(reads(), deadline, None)
        .expect("the call begins in time");
    g.request(item("1")).expect("the first page leaves");
    std::thread::sleep(
        (deadline - Duration::from_secs(1)).saturating_duration_since(Instant::now())
            + Duration::from_millis(50),
    );
    assert_eq!(g.request(item("2")), Err(Error::Timeout(WSent::No)));
    assert_eq!(g.wire().seen.len(), 1, "nothing left past the margin");
    assert_eq!(g.records()[1].decision, Decision::Held);
}

#[test]
fn a_call_that_pages_past_its_deadline_sends_nothing_past_it() {
    // The deadline a call opens with holds every request of it, not the
    // first alone: a component that entered before it and pages on is
    // answered `timeout`, sent no, for the request past it.
    let limits = Limits {
        margin: Duration::ZERO,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    // Ten seconds: the first request must leave before the deadline even
    // when a loaded runner stalls the test thread for seconds, and the law
    // waits out only what is left of them.
    let end = Instant::now() + Duration::from_secs(10);
    g.begin(reads(), end, None).unwrap();
    g.request(item("1")).unwrap();
    std::thread::sleep(end.saturating_duration_since(Instant::now()) + Duration::from_millis(50));
    assert_eq!(g.request(item("2")), Err(Error::Timeout(WSent::No)));
    assert_eq!(g.wire().seen.len(), 1);
    assert_eq!(g.records()[1].decision, Decision::Held);
}

#[test]
fn the_wires_faults_are_named_errors() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    g.wire_mut().script.extend([
        Err(Fault::Timeout(Sent::Maybe)),
        Err(Fault::TooLarge),
        Err(Fault::Unavailable(Sent::No)),
    ]);
    assert_eq!(g.request(item("1")), Err(Error::Timeout(WSent::Maybe)));
    assert_eq!(g.request(item("2")), Err(Error::TooLarge));
    assert_eq!(g.request(item("3")), Err(Error::Unavailable(WSent::No)));
    let limits = Limits {
        answer: 4,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.begin(reads(), soon(), None).unwrap();
    g.wire_mut().script.push_back(Ok(ok(b"12345")));
    assert_eq!(g.request(item("1")), Err(Error::TooLarge));
}

/// The gate checks the answer for the token of every hop of the request,
/// not the last hop's alone, whatever its keys watch: keys that watch
/// nothing and give each hop a token of its own still see an answer that
/// carries the first hop's refused, after it was sent.
#[test]
fn an_answer_carrying_any_hops_token_is_refused_by_the_gate_itself() {
    for leak in [&b"{\"leak\":\"hop-one\"}"[..], b"{\"leak\":\"hop-two\"}"] {
        let mut keys = FakeKeys::new(
            vec![token("hop-one", 3600), token("hop-two", 3600)],
            Duration::from_secs(7200),
        );
        keys.watching = false;
        keys.secrets.clear();
        let mut g = Gate::new(
            "adapter",
            "tehas-tehas",
            None,
            grant(),
            Limits::default(),
            FakeWire::default(),
            keys,
        );
        g.begin(reads(), soon(), None).unwrap();
        g.wire_mut()
            .script
            .push_back(redirect_to("/spaces/acme/widgets/items/8"));
        g.wire_mut().script.push_back(Ok(ok(leak)));
        let got = g.request(item("7"));
        assert!(
            matches!(got, Err(Error::RefusedAfterSend(Rule::Secret))),
            "{got:?}"
        );
        let sent: Vec<_> = g.wire().seen.iter().map(|s| s.credential.clone()).collect();
        assert_eq!(sent, [Some(s("hop-one")), Some(s("hop-two"))]);
    }
}

fn redirect_to(location: &str) -> Result<Incoming, Fault> {
    Ok(answer(302, &[("Location", location)], b""))
}

fn asset(origin: &str) -> Outbound {
    let mut r = get("/assets/{asset}", &[("asset", "9")]);
    r.origin = s(origin);
    r
}

#[test]
fn a_redirect_to_a_route_of_the_call_is_followed_and_the_credential_stays_home() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    g.wire_mut().script.extend([
        redirect_to("/assets/10"),
        redirect_to("https://objects.example.net/assets/11"),
        Ok(ok(b"file")),
    ]);
    let a = g.request(asset("api")).unwrap();
    assert_eq!(a.body, b"file");
    let seen = &g.wire().seen;
    let urls: Vec<&str> = seen.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://api.example.com/assets/9",
            "https://api.example.com/assets/10",
            "https://objects.example.net/assets/11"
        ]
    );
    assert_eq!(seen[1].credential.as_deref(), Some(FACTORY));
    assert_eq!(seen[2].credential, None);
    assert!(seen.iter().all(|s| s.method == "GET" && s.body.is_none()));
    assert_eq!(g.records().len(), 3);

    // To another credentialed origin: no credential either.
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    g.wire_mut()
        .script
        .push_back(redirect_to("https://uploads.example.com/assets/11"));
    g.request(asset("api")).unwrap();
    assert_eq!(g.wire().seen[1].credential, None);
}

#[test]
fn a_redirect_off_the_grant_or_its_routes_is_refused_after_the_send() {
    for to in [
        "https://evil.example/assets/1",
        "http://api.example.com/assets/1",
        "https://api.example.com:8443/assets/1",
        "https://u:p@api.example.com/assets/1",
        "https://api.example.com/secrets/1",
        "https://api.example.com/assets/1/more",
        "https://api.example.com/assets/%2e%2e",
        "//evil.example/assets/1",
    ] {
        let mut g = gate();
        g.begin(reads(), soon(), None).unwrap();
        g.wire_mut().script.push_back(redirect_to(to));
        assert_eq!(after_send(g.request(asset("api"))), Rule::Redirect, "{to}");
        assert_eq!(g.wire().seen.len(), 1, "{to}");
        let r = &g.records()[0];
        assert_eq!(r.decision, Decision::RefusedAfterSend(Rule::Redirect));
        assert_eq!(r.status, Some(302), "the record says it went out");
    }
    // Two hops are followed; a third is refused.
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    g.wire_mut().script.extend([
        redirect_to("/assets/1"),
        redirect_to("/assets/2"),
        redirect_to("/assets/3"),
    ]);
    assert_eq!(after_send(g.request(asset("api"))), Rule::Redirect);
    assert_eq!(g.wire().seen.len(), 3);
    // A write's redirect is never followed, and its body never sent again.
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 1),
        soon(),
        None,
    )
    .unwrap();
    g.wire_mut().script.push_back(Ok(answer(
        307,
        &[("Location", "/spaces/acme/widgets/items/7/marks/x")],
        b"",
    )));
    assert_eq!(after_send(g.request(label("x"))), Rule::Redirect);
    assert_eq!(g.wire().seen.len(), 1);
    assert_eq!(g.wire().seen[0].method, "POST");
    assert_eq!(g.wire().seen[0].body.as_deref(), Some(&b"{}"[..]));
}

#[test]
fn a_redirect_is_held_to_the_fill_rules_and_the_routes_query() {
    let items = "https://api.example.com/spaces/acme/widgets/items";
    for to in [
        "/spaces/other/widgets/items/7",
        "/spaces/acme/gadgets/items/7",
        "/spaces/acme/widgets/items/seven",
        "/spaces/acme/widgets/items/7?state=all",
        "/spaces/acme/widgets/items/7?page=two",
        "/spaces/acme/widgets/items/7?page=1&page=2",
        "/assets/9?sig=abc",
        "https://objects.example.net/assets/9?sig=abc",
    ] {
        let mut g = gate();
        g.begin(reads(), soon(), None).unwrap();
        g.wire_mut().script.push_back(redirect_to(to));
        assert_eq!(after_send(g.request(item("7"))), Rule::Redirect, "{to}");
        assert_eq!(g.wire().seen.len(), 1, "{to}");
    }
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    g.wire_mut().script.extend([
        redirect_to("/spaces/acme/widgets/items/8?page=2"),
        redirect_to("/spaces/acme/widgets/items/%39"),
    ]);
    g.request(item("7")).unwrap();
    let urls: Vec<&str> = g.wire().seen.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            format!("{items}/7"),
            format!("{items}/8?page=2"),
            format!("{items}/%39")
        ]
    );
    // The intent's value holds a redirect as it holds a request.
    let mine = Route {
        path: s("/items/{item}"),
        vars: vec![(s("item"), Var::Intent(s("7")))],
        query: vec![],
        ..read_route()
    };
    for (to, followed) in [("/items/8", false), ("/items/7", true)] {
        let mut g = gate();
        g.begin(
            call(Credential::Factory, vec![mine.clone()], 0),
            soon(),
            None,
        )
        .unwrap();
        g.wire_mut().script.push_back(redirect_to(to));
        let r = g.request(get("/items/{item}", &[]));
        assert_eq!(r.is_ok(), followed, "{to}");
        assert_eq!(g.wire().seen.len(), 1 + usize::from(followed), "{to}");
    }
}

#[test]
fn a_followed_redirect_sends_the_query_it_checked_never_the_raw_one() {
    // A route whose query keys take a branch name and a text: a decoded
    // check splits on `&` alone, so the pair `ref=main;sig=abc` keeps the
    // branch rules while a raw `;` would carry a key the route does not
    // list to a server that also splits on it.
    let tree = Route {
        path: s("/trees"),
        vars: vec![],
        query: vec![(s("ref"), Type::Ref), (s("note"), Type::Text(64))],
        ..read_route()
    };
    let base = "https://api.example.com/trees";
    for (to, sent) in [
        ("/trees?ref=main;sig=abc", "?ref=main%3Bsig%3Dabc"),
        ("/trees?note=a;b%3Bc", "?note=a%3Bb%3Bc"),
        ("/trees?ref=main&note=x%20y", "?ref=main&note=x+y"),
        ("/trees?", ""),
        ("/trees", ""),
    ] {
        let mut g = gate();
        g.begin(
            call(Credential::Factory, vec![tree.clone()], 0),
            soon(),
            None,
        )
        .unwrap();
        g.wire_mut().script.push_back(redirect_to(to));
        g.request(get("/trees", &[])).unwrap();
        let urls: Vec<&str> = g.wire().seen.iter().map(|w| w.url.as_str()).collect();
        assert_eq!(urls, [base.to_string(), format!("{base}{sent}")], "{to}");
    }
}

#[test]
fn an_answer_holding_a_secret_never_reaches_the_adapter() {
    for body in [
        format!("{{\"t\":\"{FACTORY}\"}}"),
        "{\"k\":\"the-app-key\"}".to_string(),
    ] {
        let mut g = gate();
        g.begin(reads(), soon(), None).unwrap();
        g.wire_mut().script.push_back(Ok(ok(body.as_bytes())));
        assert_eq!(after_send(g.request(item("7"))), Rule::Secret);
    }
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    g.wire_mut()
        .script
        .push_back(Ok(answer(200, &[("ETag", FACTORY)], b"{}")));
    assert_eq!(after_send(g.request(item("7"))), Rule::Secret);
    assert_eq!(
        g.records()[0].decision,
        Decision::RefusedAfterSend(Rule::Secret)
    );
}

#[test]
fn a_post_answered_303_is_refused_after_the_send_and_sent_once() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 2),
        soon(),
        None,
    )
    .unwrap();
    g.wire_mut().script.push_back(Ok(answer(
        303,
        &[("Location", "/spaces/acme/widgets/items/7/marks/x")],
        b"",
    )));
    assert_eq!(after_send(g.request(label("x"))), Rule::Redirect);
    assert_eq!(g.wire().seen.len(), 1, "the host sends it once");
    let r = &g.records()[0];
    assert_eq!(r.decision, Decision::RefusedAfterSend(Rule::Redirect));
    assert_eq!((r.status, r.sent), (Some(303), 2));
    // The write was answered: it may have been made, and is never made
    // again (5.4).
    assert_eq!(refused(g.request(label("x"))), Rule::Writes);
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn a_write_answered_with_a_held_secret_is_refused_after_the_send_and_not_sent_again() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 2),
        soon(),
        None,
    )
    .unwrap();
    let body = format!("{{\"t\":\"{FACTORY}\"}}");
    g.wire_mut().script.push_back(Ok(ok(body.as_bytes())));
    assert_eq!(after_send(g.request(label("x"))), Rule::Secret);
    assert_eq!(g.wire().seen.len(), 1, "the host does not send it again");
    let r = &g.records()[0];
    assert_eq!(r.decision, Decision::RefusedAfterSend(Rule::Secret));
    assert_eq!(r.status, Some(200));
}

#[test]
fn no_exit_claims_nothing_was_sent_once_a_byte_left() {
    let d = Limits::default();
    let none = Duration::ZERO;
    let cut = Limits { call: 2, ..d };
    let budget = Limits { pass: 2, ..d };
    let small = Limits { answer: 8, ..d };
    let brief = Limits {
        request: Duration::from_millis(50),
        ..d
    };
    let stale = Limits {
        renew: Duration::from_secs(7200),
        ..d
    };
    let write = || call(Credential::Factory, vec![label_route(), lock_route()], 1);
    let off = || Ok(answer(303, &[("Location", "https://evil.example/x")], b""));
    let hop = |n: u32| redirect_to(&format!("/assets/{n}"));
    let after = Error::RefusedAfterSend;
    type Case = (
        &'static str,
        Limits,
        Duration,
        Call,
        Outbound,
        Vec<Result<Incoming, Fault>>,
        Error,
    );
    let cases: Vec<Case> = vec![
        (
            "off the grant",
            d,
            none,
            reads(),
            asset("api"),
            vec![off()],
            after(Rule::Redirect),
        ),
        (
            "to no route",
            d,
            none,
            reads(),
            asset("api"),
            vec![redirect_to("/secrets/1")],
            after(Rule::Redirect),
        ),
        (
            "past the redirects",
            d,
            none,
            reads(),
            asset("api"),
            vec![hop(1), hop(2), hop(3)],
            after(Rule::Redirect),
        ),
        (
            "a write's redirect",
            d,
            none,
            write(),
            label("x"),
            vec![off()],
            after(Rule::Redirect),
        ),
        (
            "a hop past the writes",
            d,
            none,
            write(),
            lock("7"),
            vec![redirect_to("/spaces/acme/widgets/items/8/lock")],
            after(Rule::Writes),
        ),
        (
            "a held secret",
            d,
            none,
            reads(),
            item("7"),
            vec![Ok(ok(FACTORY.as_bytes()))],
            after(Rule::Secret),
        ),
        (
            "a key the host keeps",
            d,
            none,
            write(),
            label("x"),
            vec![Ok(answer(200, &[("ETag", "the-app-key")], b""))],
            after(Rule::Secret),
        ),
        (
            "a hop past the paging limit",
            cut,
            none,
            reads(),
            asset("api"),
            vec![hop(1), hop(2)],
            after(Rule::Paging),
        ),
        (
            "a hop past the budget",
            budget,
            none,
            reads(),
            asset("api"),
            vec![hop(1), hop(2)],
            after(Rule::Budget),
        ),
        (
            "a hop past the deadline",
            brief,
            Duration::from_millis(100),
            reads(),
            asset("api"),
            vec![hop(1)],
            Error::Timeout(WSent::Maybe),
        ),
        (
            "a hop with no credential to send",
            stale,
            none,
            reads(),
            asset("api"),
            vec![hop(1)],
            Error::Unavailable(WSent::Maybe),
        ),
        (
            "a hop the wire says timed out unsent",
            d,
            none,
            reads(),
            asset("api"),
            vec![hop(1), Err(Fault::Timeout(Sent::No))],
            Error::Timeout(WSent::Maybe),
        ),
        (
            "a hop the wire could not send",
            d,
            none,
            reads(),
            asset("api"),
            vec![hop(1), Err(Fault::Unavailable(Sent::No))],
            Error::Unavailable(WSent::Maybe),
        ),
        (
            "too large",
            small,
            none,
            reads(),
            item("7"),
            vec![Ok(ok(b"123456789"))],
            Error::TooLarge,
        ),
        (
            "a fault",
            d,
            none,
            write(),
            label("x"),
            vec![Err(Fault::Unavailable(Sent::Maybe))],
            Error::Unavailable(WSent::Maybe),
        ),
    ];
    for (name, limits, pause, c, req, script, want) in cases {
        let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
        g.begin(c, soon(), None).unwrap();
        g.wire_mut().pause = pause;
        g.wire_mut().script.extend(script);
        let got = g.request(req);
        assert!(!g.wire().seen.is_empty(), "{name}: a byte left");
        assert!(
            !matches!(
                got,
                Ok(_)
                    | Err(Error::Refused(_)
                        | Error::Timeout(WSent::No)
                        | Error::Unavailable(WSent::No)
                        | Error::Cut
                        | Error::Spent)
            ),
            "{name}: {got:?}"
        );
        assert_eq!(got, Err(want), "{name}");
        assert!(
            g.records()
                .iter()
                .all(|r| !matches!(r.decision, Decision::Refused(_))),
            "{name}"
        );
    }
}

#[test]
fn no_record_holds_a_query_a_header_value_a_body_or_a_secret() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![read_route(), label_route()], 1),
        soon(),
        None,
    )
    .unwrap();
    let mut r = item("7");
    r.query = vec![(s("since"), s("2026-12-07T08:00:00Z"))];
    r.headers = vec![(s("If-None-Match"), s("etag-value-xyz"))];
    g.request(r).unwrap();
    let mut w = label("x");
    w.body = Some(b"body-bytes-xyz".to_vec());
    g.request(w).unwrap();
    let mut bad = item("7");
    bad.headers = vec![(s("Authorization"), s("adapter-secret-xyz"))];
    g.request(bad).unwrap_err();
    let text = format!("{:?}", g.records());
    for needle in [
        "2026-12-07T08",
        "since",
        "etag-value-xyz",
        "body-bytes-xyz",
        "adapter-secret-xyz",
        FACTORY,
    ] {
        assert!(!text.contains(needle), "{needle} in {text}");
    }
    let r = &g.records()[0];
    assert_eq!(
        (
            r.call.as_str(),
            r.origin.as_str(),
            r.method.as_str(),
            r.path.as_str()
        ),
        (
            "tickets.ticket",
            "api",
            "GET",
            "/spaces/acme/widgets/items/7"
        )
    );
    assert_eq!(
        (r.plugin.as_str(), r.instance.as_str()),
        ("adapter", "tehas-tehas")
    );
    assert_eq!((r.status, r.decision), (Some(200), Decision::Answered));
    assert_eq!(g.records()[1].sent, 14);
    assert_eq!(g.records()[2].decision, Decision::Refused(Rule::Header));
}

#[test]
fn a_call_that_breaks_a_route_rule_never_begins() {
    let mut g = gate();
    let mut r = read_route();
    r.origin = s("unknown");
    assert!(matches!(
        g.begin(call(Credential::Factory, vec![r], 0), soon(), None),
        Err(Begin::Invalid(_))
    ));
    g.begin(reads(), soon(), None).unwrap();
    assert_eq!(g.begin(reads(), soon(), None), Err(Begin::InFlight));
}

#[test]
fn the_gate_links_as_the_http_import() {
    use tehas_adapter_api::bindings::tehas::adapter::http;
    use wasmtime::component::{HasSelf, Linker};
    let engine = wasmtime::Engine::default();
    let mut linker: Linker<Gate<FakeWire, FakeKeys>> = Linker::new(&engine);
    http::add_to_linker::<_, HasSelf<_>>(&mut linker, |g| g).expect("http links");
}

trait Asked {
    fn keys_asked(&self) -> u32;
}

impl Asked for Gate<FakeWire, FakeKeys> {
    fn keys_asked(&self) -> u32 {
        self.keys().asked
    }
}

// The comment-edit rule: what the gate holds, in the call that edits a
// comment, to what the supplier answered, not to what the component
// claims. The laws run the call through the real gate against a fake
// wire that answers with the supplier's JSON, once on the direct wire
// and once on an upstream's with a full stamp.

/// The factory's own account id, as the shim hands it to an edit call.
const BOT_ID: u64 = 4_711;

/// The two words of a comment path, each held once so no line of the
/// laws writes the supplier's path whole.
const ISSUES: &str = "issues";
const COMMENTS: &str = "comments";

/// The template of a comment route of the laws: the instance's
/// repository path, the two comment words as spelled, the id the adapter
/// fills, and a trailing slash where asked.
fn comment_template(issues: &str, comments: &str, trailing: bool) -> String {
    let slash = if trailing { "/" } else { "" };
    format!("/repos/acme/widgets/{issues}/{comments}/{{id}}{slash}")
}

fn comment_route(method: &str, path: &str) -> Route {
    let write = method != "GET";
    Route {
        origin: s("api"),
        method: s(method),
        path: s(path),
        vars: vec![(s("id"), Var::Adapter(Type::BigId))],
        query: vec![],
        body: write.then_some(1024),
        write,
        idempotent: false,
        persisted: None,
    }
}

fn comment_ask(method: &str, path: &str, id: &str) -> Outbound {
    Outbound {
        origin: s("api"),
        method: s(method),
        path: s(path),
        args: vec![(s("id"), s(id))],
        query: vec![],
        headers: vec![],
        body: (!matches!(method, "GET" | "HEAD")).then(|| b"{}".to_vec()),
    }
}

/// The same route of the comment path on another origin.
fn comment_route_on(origin: &str, method: &str, path: &str) -> Route {
    Route {
        origin: s(origin),
        ..comment_route(method, path)
    }
}

/// The same ask of the comment path on another origin.
fn comment_ask_on(origin: &str, method: &str, path: &str, id: &str) -> Outbound {
    Outbound {
        origin: s(origin),
        ..comment_ask(method, path, id)
    }
}

fn bot() -> NonZeroU64 {
    NonZeroU64::new(BOT_ID).expect("a number")
}

/// GitHub's answer to a read of comment `n`, naming an account of id
/// `id` and type `kind` as its author.
fn author_body(n: u64, id: u64, kind: &str) -> Vec<u8> {
    format!("{{\"id\":{n},\"user\":{{\"id\":{id},\"type\":\"{kind}\"}}}}").into_bytes()
}

/// The gate of the comment laws, on the direct wire or an upstream's
/// with all that core sends beside the token. `wide` grants the verbs no
/// edit call sends today, so a law can ask them of the gate.
fn comment_gate_on(upstream: bool, wide: bool) -> Gate<FakeWire, FakeKeys> {
    let methods: &[&str] = if wide {
        &["GET", "HEAD", "POST", "PATCH", "PUT", "DELETE"]
    } else {
        &["GET", "HEAD", "PATCH"]
    };
    let grant = Grant::new(
        vec![Origin::new(
            "api",
            "https://api.example.com",
            true,
            methods,
            Body::Bounded(4096),
        )
        .expect("the origin is exact")],
        &["X-Api-Version"],
        &["X-Request-Id"],
    )
    .expect("the grant is made");
    let mut keys = FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew);
    if upstream {
        let at: IpAddr = "192.0.2.7".parse().expect("an address");
        keys.stamp = Stamp {
            request: Some([7; 16]),
            bound: Some(vec![(s("issues"), s("write"))]),
            resolved: vec![(s("api.example.com"), vec![at])],
        };
    }
    Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant,
        Limits::default(),
        FakeWire {
            upstream,
            ..FakeWire::default()
        },
        keys,
    )
}

/// The gate of the origin laws: the credentialed api, and a second
/// origin the host gives no credential to, so the supplier's word there
/// is its word alone. On an upstream wire, with all that core sends
/// beside the token.
fn comment_gate_second(upstream: bool) -> Gate<FakeWire, FakeKeys> {
    let grant = Grant::new(
        vec![
            Origin::new(
                "api",
                "https://api.example.com",
                true,
                &["GET", "HEAD", "PATCH"],
                Body::Bounded(4096),
            )
            .expect("the origin is exact"),
            Origin::new(
                "mirror",
                "https://mirror.example.net",
                false,
                &["GET"],
                Body::None,
            )
            .expect("the origin is exact"),
        ],
        &["X-Api-Version"],
        &["X-Request-Id"],
    )
    .expect("the grant is made");
    let mut keys = FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew);
    if upstream {
        let at: IpAddr = "192.0.2.7".parse().expect("an address");
        keys.stamp = Stamp {
            request: Some([7; 16]),
            bound: Some(vec![(s(ISSUES), s("write"))]),
            resolved: vec![(s("api.example.com"), vec![at])],
        };
    }
    Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant,
        Limits::default(),
        FakeWire {
            upstream,
            ..FakeWire::default()
        },
        keys,
    )
}

/// The laws' comment call of port method `method`, one write, and the
/// edit rule set with the named id and bot where given.
fn begin_comment(
    g: &mut Gate<FakeWire, FakeKeys>,
    method: &str,
    routes: Vec<Route>,
    named: Option<&str>,
    bot: Option<NonZeroU64>,
) {
    let call = Call {
        method: s(method),
        credential: Credential::Factory,
        routes,
        writes: 1,
    };
    g.begin(call, soon(), None).expect("the call begins");
    g.edits(named, bot);
}

/// The plain path's read and write routes of the laws.
fn comment_routes() -> Vec<Route> {
    let t = comment_template(ISSUES, COMMENTS, false);
    vec![comment_route("GET", &t), comment_route("PATCH", &t)]
}

/// A PATCH of comment `id` on the plain path.
fn comment_patch(g: &mut Gate<FakeWire, FakeKeys>, id: &str) -> Result<Answer, Error> {
    let t = comment_template(ISSUES, COMMENTS, false);
    g.request(comment_ask("PATCH", &t, id))
}

/// The methods the wire saw, in order.
fn sent(g: &Gate<FakeWire, FakeKeys>) -> Vec<String> {
    g.wire().seen.iter().map(|w| w.method.clone()).collect()
}

/// The decision of the call's last request.
fn last(g: &Gate<FakeWire, FakeKeys>) -> Decision {
    g.records().last().expect("a record").decision
}

/// Run `law` on a fresh gate of each wire: the direct one, and an
/// upstream's with a full stamp.
fn on_wires(wide: bool, law: impl Fn(&mut Gate<FakeWire, FakeKeys>)) {
    for upstream in [false, true] {
        let mut g = comment_gate_on(upstream, wide);
        law(&mut g);
    }
}

#[test]
fn a_comment_edit_whose_author_is_a_person_is_refused_with_nothing_sent() {
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "User"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(refused(comment_patch(g, "9")), Rule::Route);
        assert_eq!(sent(g), ["GET"], "only the read left the host");
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn a_comment_edit_whose_author_is_another_bot_is_refused() {
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID + 1, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(refused(comment_patch(g, "9")), Rule::Route);
        assert_eq!(
            sent(g),
            ["GET"],
            "another bot's comment is not the factory's"
        );
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn a_comment_edit_of_another_id_than_read_is_refused() {
    // The call names 9 and reads 9, own: a PATCH of 10 is refused.
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(refused(comment_patch(g, "10")), Rule::Route);
        assert_eq!(sent(g), ["GET"], "no write of another comment leaves");
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
    // The call names 9: an own read of 10 and a PATCH of 10 is refused,
    // so no record of any own comment serves the write.
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(10, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "10")).unwrap();
        assert_eq!(refused(comment_patch(g, "10")), Rule::Route);
        assert_eq!(
            sent(g),
            ["GET"],
            "the call edits no comment it did not name"
        );
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn a_comment_edit_with_no_read_before_it_is_refused() {
    on_wires(false, |g| {
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        assert_eq!(refused(comment_patch(g, "9")), Rule::Route);
        assert!(
            g.wire().seen.is_empty(),
            "a write with no read sent nothing"
        );
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn a_comment_edit_outside_an_edit_call_is_refused() {
    // The same calls of the read and the own author, in a call that is
    // no edit: every write on the comment path is refused, of whatever
    // verb, and the plugin's own word about the author counts for naught.
    on_wires(true, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprints.comments_by_id",
            vec![
                comment_route("GET", &t),
                comment_route("PATCH", &t),
                comment_route("PUT", &t),
                comment_route("DELETE", &t),
            ],
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        for verb in ["PATCH", "PUT", "DELETE"] {
            assert_eq!(
                refused(g.request(comment_ask(verb, &t, "9"))),
                Rule::Route,
                "{verb}"
            );
        }
        assert_eq!(sent(g), ["GET"], "no write of another call's leaves");
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn a_comment_edit_with_no_bot_id_is_refused() {
    // An own-shaped answer and a call given no bot id: the write fails
    // closed, for the gate has no factory to hold the author to.
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            None,
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(refused(comment_patch(g, "9")), Rule::Route);
        assert_eq!(sent(g), ["GET"]);
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn the_factorys_own_comment_is_edited_with_exactly_one_request() {
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        g.request(comment_ask("PATCH", &t, "9")).unwrap();
        assert_eq!(sent(g), ["GET", "PATCH"]);
        // The call's one write is spent: the same PATCH again is held to
        // the writes, so the comment is edited once.
        assert_eq!(refused(comment_patch(g, "9")), Rule::Writes);
        assert_eq!(sent(g), ["GET", "PATCH"], "the edit was made exactly once");
    });
}

#[test]
fn a_comment_read_lasts_its_call_alone() {
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        g.end();
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        assert_eq!(refused(comment_patch(g, "9")), Rule::Route);
        assert_eq!(
            sent(g),
            ["GET"],
            "the read of one call serves no write of another"
        );
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn a_comment_path_in_another_spelling_is_still_held() {
    let plain = comment_template(ISSUES, COMMENTS, false);
    let cases = [
        (comment_template("Issues", "Comments", false), "9", true),
        (comment_template(ISSUES, COMMENTS, true), "9", true),
        // The fill refuses an escaped id before the rule is asked.
        (plain.clone(), "%39", false),
    ];
    for (path, id, held) in cases {
        on_wires(false, |g| {
            begin_comment(
                g,
                "blueprint-writes.edit_comment",
                vec![comment_route("PATCH", &path)],
                Some("9"),
                Some(bot()),
            );
            assert!(
                matches!(
                    g.request(comment_ask("PATCH", &path, id)),
                    Err(Error::Refused(_))
                ),
                "{path} {id}: held"
            );
            assert!(g.wire().seen.is_empty(), "{path} {id}: nothing sent");
            if held {
                assert_eq!(last(g), Decision::Refused(Rule::Route));
            }
        });
    }
    // The own read of 9 holds no write of an id that is not written
    // plain: the PATCH of 009 is refused even with the record of 9 held,
    // and only the read leaves.
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            vec![comment_route("GET", &t), comment_route("PATCH", &plain)],
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(
            refused(g.request(comment_ask("PATCH", &plain, "009"))),
            Rule::Route
        );
        assert_eq!(sent(g), ["GET"], "009 is no id the rule knows");
    });
}

#[test]
fn an_answer_for_another_comment_records_nothing() {
    // The read of 9 answers a comment that is not 9, own-shaped: it
    // records nothing, and the PATCH of 9 is refused.
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            comment_routes(),
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(10, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(refused(comment_patch(g, "9")), Rule::Route);
        assert_eq!(sent(g), ["GET"]);
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn an_own_answer_from_an_uncredentialed_origin_records_nothing() {
    // The read goes to a granted origin the host gives no credential to,
    // and its own-shaped answer records nothing: the PATCH on the api
    // origin has no record to pass, and only the read leaves.
    for upstream in [false, true] {
        let mut g = comment_gate_second(upstream);
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            &mut g,
            "blueprint-writes.edit_comment",
            vec![
                comment_route_on("mirror", "GET", &t),
                comment_route("PATCH", &t),
            ],
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask_on("mirror", "GET", &t, "9")).unwrap();
        assert_eq!(refused(comment_patch(&mut g, "9")), Rule::Route);
        assert_eq!(
            sent(&g),
            ["GET"],
            "the write of an uncredentialed read never leaves"
        );
        assert_eq!(last(&g), Decision::Refused(Rule::Route));
    }
}

#[test]
fn an_own_answer_reached_by_a_redirect_records_nothing() {
    // The read on the api origin redirects onto the uncredentialed one,
    // whose answer is own-shaped: the hop carried no credential, records
    // nothing, and the PATCH on the api origin is refused.
    for upstream in [false, true] {
        let mut g = comment_gate_second(upstream);
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            &mut g,
            "blueprint-writes.edit_comment",
            vec![
                comment_route("GET", &t),
                comment_route("PATCH", &t),
                comment_route_on("mirror", "GET", &t),
            ],
            Some("9"),
            Some(bot()),
        );
        g.wire_mut().script.push_back(redirect_to(&format!(
            "https://mirror.example.net{}",
            t.replace("{id}", "9")
        )));
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(refused(comment_patch(&mut g, "9")), Rule::Route);
        assert_eq!(
            sent(&g),
            ["GET", "GET"],
            "only the read and its redirect hop left"
        );
        assert_eq!(last(&g), Decision::Refused(Rule::Route));
    }
}

#[test]
fn an_edit_of_another_path_than_the_read_is_refused() {
    // The read names its comment on the repository's path: the PATCH of
    // the same id on another path of the same origin has no record to
    // pass, and only the read leaves.
    on_wires(false, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        let other = t.replace("widgets", "other");
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            vec![
                comment_route("GET", &t),
                comment_route("PATCH", &t),
                comment_route("PATCH", &other),
            ],
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(
            refused(g.request(comment_ask("PATCH", &other, "9"))),
            Rule::Route
        );
        assert_eq!(
            sent(g),
            ["GET"],
            "the read of one path holds no write of another"
        );
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn an_own_answer_that_is_not_an_ok_records_nothing() {
    // The supplier's word is its 2xx answer alone: an own-shaped body
    // carried by a 404 or a 500 records no author, and the PATCH is
    // refused.
    for status in [404u16, 500] {
        on_wires(false, |g| {
            let t = comment_template(ISSUES, COMMENTS, false);
            begin_comment(
                g,
                "blueprint-writes.edit_comment",
                comment_routes(),
                Some("9"),
                Some(bot()),
            );
            g.wire_mut().script.push_back(Ok(answer(
                status,
                &[("Content-Type", "application/json")],
                &author_body(9, BOT_ID, "Bot"),
            )));
            g.request(comment_ask("GET", &t, "9")).unwrap();
            assert_eq!(refused(comment_patch(g, "9")), Rule::Route);
            assert_eq!(
                sent(g),
                ["GET"],
                "the {status} answer of the read records no author"
            );
            assert_eq!(last(g), Decision::Refused(Rule::Route));
        });
    }
}

#[test]
fn only_the_patch_of_an_edit_call_passes_the_author_rule() {
    // An own read of the named id, then the other verbs of the write:
    // each is refused as a route the call may not make, and only the
    // read leaves. The edit call's one write is PATCH alone.
    on_wires(true, |g| {
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            g,
            "blueprint-writes.edit_comment",
            vec![
                comment_route("GET", &t),
                comment_route("PATCH", &t),
                comment_route("PUT", &t),
                comment_route("POST", &t),
                comment_route("DELETE", &t),
            ],
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        for verb in ["DELETE", "PUT", "POST"] {
            assert_eq!(
                refused(g.request(comment_ask(verb, &t, "9"))),
                Rule::Route,
                "{verb}"
            );
        }
        assert_eq!(
            sent(g),
            ["GET"],
            "no verb but the PATCH of an edit call reaches the wire"
        );
        assert_eq!(last(g), Decision::Refused(Rule::Route));
    });
}

#[test]
fn the_interface_is_one_function_whose_errors_carry_no_text() {
    use wit_parser::{Resolve, Type as W, TypeDefKind};
    let mut resolve = Resolve::new();
    let (package, _) = resolve
        .push_dir(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../api/adapter"))
        .expect("api/adapter resolves");
    let (_, http) = resolve
        .interfaces
        .iter()
        .find(|(_, i)| i.name.as_deref() == Some("http") && i.package == Some(package))
        .expect("the adapter package's http");
    let functions: Vec<&str> = http.functions.keys().map(String::as_str).collect();
    assert_eq!(functions, ["request"]);
    let kind = |name: &str| &resolve.types[http.types[name]].kind;
    let TypeDefKind::Enum(rule) = kind("rule") else {
        panic!("rule is not an enum");
    };
    let rules: Vec<&str> = rule.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        rules,
        [
            "no-call", "origin", "method", "route", "path", "query", "header", "body", "writes",
            "redirect", "secret", "paging", "budget", "unknown"
        ]
    );
    let TypeDefKind::Variant(error) = kind("error") else {
        panic!("error is not a variant");
    };
    assert!(error.cases.iter().all(|c| c.ty != Some(W::String)));
    let names: Vec<&str> = error.cases.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "refused",
            "refused-after-send",
            "timeout",
            "unavailable",
            "too-large",
            "cut",
            "spent"
        ]
    );
    let rule_id = http.types["rule"];
    for case in &error.cases[..2] {
        assert_eq!(
            case.ty,
            Some(W::Id(rule_id)),
            "{} carries a rule",
            case.name
        );
    }
    let TypeDefKind::Record(outbound) = kind("outbound") else {
        panic!("outbound is not a record");
    };
    let fields: Vec<&str> = outbound.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        fields,
        ["origin", "method", "path", "args", "query", "headers", "body"]
    );
}
