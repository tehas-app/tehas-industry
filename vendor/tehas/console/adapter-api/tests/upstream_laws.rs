//! The laws of the gate on the upstream path
//! (docs/specs/2026-11-25-plugins-2.0.0-operator.md 5.2, 10.3, 10.4 and
//! 10.7), on a wire and keys held in memory: what a request carries to an
//! upstream, the requests held before the wire for want of what the
//! upstream needs, and the answers an upstream names its own error in,
//! which never read as success.

use std::collections::VecDeque;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tehas_adapter_api::bindings::tehas::adapter::http::{Answer, Error, Host, Outbound, Rule};
use tehas_adapter_api::bindings::tehas::adapter::outcome::Sent as WSent;
use tehas_adapter_api::http::grant::{Body, Call, Credential, Grant, Limits, Origin, Route};
use tehas_adapter_api::http::wire::{
    Cause, Decision, Fault, Incoming, Keys, Outgoing, Stamp, Wire,
};
use tehas_adapter_api::http::Gate;
use tehas_ports::{At, Scope, Secret, Sent, Token};

const FACTORY: &str = "factory-token-bytes";
const PERSON: &str = "person-token-bytes";
const METHOD: &str = "tickets.list";

const FINE: u16 = 200;
const FOUND: u16 = 302;
const FORM: u16 = 400;
const DESTINATION: u16 = 403;
const GATEWAY: u16 = 502;
const UNSERVED: u16 = 503;
const LATE: u16 = 504;

/// The answers an upstream may name its own error over: a success and a
/// redirect too, which must never read as either.
const TOLD: [u16; 7] = [FINE, FOUND, FORM, DESTINATION, GATEWAY, UNSERVED, LATE];

/// One request as the wire saw it, every field the upstream needs.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    url: String,
    credential: Option<String>,
    class: Credential,
    call: String,
    until: SystemTime,
    deadline: Instant,
    /// The wall clock and the instant as the wire took the request.
    at: (SystemTime, Instant),
    request: Option<[u8; 16]>,
    bound: Option<Vec<(String, String)>>,
    resolved: Vec<(String, Vec<IpAddr>)>,
}

struct FakeWire {
    upstream: bool,
    script: VecDeque<Result<Incoming, Fault>>,
    seen: Vec<Seen>,
}

impl Wire for FakeWire {
    fn send(&mut self, out: &Outgoing<'_>) -> Result<Incoming, Fault> {
        self.seen.push(Seen {
            method: out.method.to_string(),
            url: out.url.to_string(),
            credential: out.credential.map(|t| t.secret.expose().to_string()),
            class: out.class,
            call: out.call.to_string(),
            until: out.until,
            deadline: out.deadline,
            at: (SystemTime::now(), Instant::now()),
            request: out.request.copied(),
            bound: out.bound.map(<[(String, String)]>::to_vec),
            resolved: out.resolved.to_vec(),
        });
        self.script.pop_front().unwrap_or_else(|| Ok(ok()))
    }
    fn upstream(&self) -> bool {
        self.upstream
    }
}

/// Keys that give a stamp the law sets, and the factory's token when
/// asked, counting the asks, and keep every cause they are told of.
struct FakeKeys {
    stamp: Arc<Mutex<Stamp>>,
    failed: Vec<Cause>,
    asked: u32,
    token: Option<Token>,
}

impl Keys for FakeKeys {
    fn factory(&mut self, _call: &str, _by: Instant) -> Option<Token> {
        self.asked += 1;
        self.token.clone()
    }
    fn secret_in(&self, bytes: &[u8]) -> bool {
        bytes
            .windows(FACTORY.len())
            .any(|w| w == FACTORY.as_bytes())
    }
    fn longest_secret(&self) -> usize {
        FACTORY.len()
    }
    fn stamp(&self) -> Stamp {
        self.stamp.lock().expect("one lock").clone()
    }
    fn failed(&mut self, cause: Cause) {
        self.failed.push(cause);
    }
}

type G = Gate<FakeWire, FakeKeys>;

fn s(v: &str) -> String {
    v.to_string()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn token(secret: &str, secs_left: i64) -> Token {
    Token::new(Secret::new(secret), At::new(now() + secs_left))
}

fn ok() -> Incoming {
    answer(FINE, &[("Content-Type", "application/json")])
}

fn answer(status: u16, headers: &[(&str, &str)]) -> Incoming {
    Incoming {
        status,
        headers: headers.iter().map(|(k, v)| (s(k), s(v))).collect(),
        body: b"{}".to_vec(),
        peer: None,
    }
}

fn moved(to: &str) -> Incoming {
    answer(FOUND, &[("Location", to)])
}

const ID: [u8; 16] = [7; 16];

/// The pairs the wire carries for a scope, from the one table.
fn table(scope: Option<Scope>) -> Option<Vec<(String, String)>> {
    scope.map(|scope| {
        tehas_adapter_api::stamp::permissions(scope, false)
            .iter()
            .map(|(name, level)| (name.to_string(), level.to_string()))
            .collect()
    })
}

/// The law's scope: one word, and its pairs are the table's.
const SCOPE: Scope = Scope::Read;

fn bound() -> Vec<(String, String)> {
    table(Some(SCOPE)).expect("a named scope")
}

fn resolved() -> Vec<(String, Vec<IpAddr>)> {
    let at: IpAddr = "192.0.2.7".parse().expect("an address");
    vec![(s("up.example"), vec![at])]
}

/// Everything core sends with a call.
fn full() -> Stamp {
    Stamp {
        request: Some(ID),
        port: None,
        scope: Some(SCOPE),
        resolved: resolved(),
    }
}

fn grant() -> Grant {
    Grant::new(
        vec![
            Origin::new(
                "api",
                "https://api.example.com",
                true,
                &["GET", "HEAD", "POST"],
                Body::Bounded(4096),
            )
            .expect("an exact origin"),
            Origin::new(
                "objects",
                "https://objects.example.net",
                false,
                &["GET"],
                Body::None,
            )
            .expect("an exact origin"),
        ],
        &[],
        &[],
    )
    .expect("the grant is kept")
}

fn route(origin: &str, method: &str, path: &str, write: bool) -> Route {
    Route {
        origin: s(origin),
        method: s(method),
        path: s(path),
        vars: Vec::new(),
        query: Vec::new(),
        body: write.then_some(1024),
        write,
        idempotent: !write,
        persisted: None,
    }
}

fn routes() -> Vec<Route> {
    vec![
        route("api", "GET", "/items", false),
        route("api", "GET", "/moved", false),
        route("api", "POST", "/items", true),
        route("api", "POST", "/moved", true),
        // The query road: a POST of a route that writes nothing.
        Route {
            body: Some(1024),
            ..route("api", "POST", "/gql", false)
        },
        route("objects", "GET", "/blobs", false),
    ]
}

fn call(credential: Credential) -> Call {
    Call {
        method: s(METHOD),
        credential,
        routes: routes(),
        writes: 2,
    }
}

/// A gate on an upstream wire or a direct one, its keys giving `stamp`
/// and the factory's token, with a call of `class` begun.
fn begun(upstream: bool, class: Credential, stamp: Stamp) -> G {
    begun_with(upstream, class, stamp, Some(token(FACTORY, 3600)))
}

fn begun_with(upstream: bool, class: Credential, stamp: Stamp, factory: Option<Token>) -> G {
    let wire = FakeWire {
        upstream,
        script: VecDeque::new(),
        seen: Vec::new(),
    };
    let keys = FakeKeys {
        stamp: Arc::new(Mutex::new(stamp)),
        failed: Vec::new(),
        asked: 0,
        token: factory,
    };
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant(),
        Limits::default(),
        wire,
        keys,
    );
    let person = (class == Credential::Person).then(|| token(PERSON, 3600));
    g.begin(call(class), soon(), person)
        .expect("the call begins");
    g
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

fn get(origin: &str, path: &str) -> Outbound {
    Outbound {
        origin: s(origin),
        method: s("GET"),
        path: s(path),
        args: Vec::new(),
        query: Vec::new(),
        headers: Vec::new(),
        body: None,
    }
}

fn post(path: &str) -> Outbound {
    Outbound {
        method: s("POST"),
        body: Some(b"{}".to_vec()),
        ..get("api", path)
    }
}

fn script(g: &mut G, answers: Vec<Result<Incoming, Fault>>) {
    g.wire_mut().script.extend(answers);
}

fn last(g: &G) -> Decision {
    g.records()
        .last()
        .expect("the request is recorded")
        .decision
}

const CLASSES: [Credential; 3] = [Credential::Factory, Credential::Person, Credential::None];

#[test]
fn an_adapter_call_upstream_asks_no_token_and_leaves_with_its_bound() {
    let mut g = begun(true, Credential::Factory, full());
    let a = g
        .request(get("api", "/items"))
        .expect("the request is answered");
    assert_eq!(a.status, FINE);
    assert_eq!(g.keys().asked, 0, "the upstream mints: no token is asked");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].credential, None);
    assert_eq!(seen[0].class, Credential::Factory);
    assert_eq!(seen[0].call, METHOD);
    assert_eq!(seen[0].bound, Some(bound()));
    assert_eq!(seen[0].request, Some(ID));
    assert_eq!(seen[0].resolved, resolved());
    assert_eq!(
        seen[0].url, "https://api.example.com/items",
        "the supplier's URL"
    );
}

#[test]
fn a_direct_adapter_call_with_no_token_still_stops_before_the_wire() {
    let mut g = begun_with(false, Credential::Factory, full(), None);
    let got = g.request(get("api", "/items"));
    assert_eq!(got.map(|_| ()), Err(Error::Unavailable(WSent::No)));
    assert!(g.wire().seen.is_empty(), "nothing went out");
    assert_eq!(g.keys().asked, 1, "the direct path asks core for the token");
    assert_eq!(last(&g), Decision::Held);
}

#[test]
fn a_person_call_upstream_carries_the_persons_token_and_no_bound() {
    let mut g = begun(true, Credential::Person, full());
    g.request(get("api", "/items"))
        .expect("the request is answered");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].credential.as_deref(), Some(PERSON));
    assert_eq!(seen[0].class, Credential::Person);
    assert_eq!(seen[0].bound, None, "a person's request carries no bound");
    assert_eq!(seen[0].request, Some(ID));
    assert_eq!(g.keys().asked, 0);
}

#[test]
fn a_person_call_upstream_with_no_token_is_held_unsent() {
    let wire = FakeWire {
        upstream: true,
        script: VecDeque::new(),
        seen: Vec::new(),
    };
    let keys = FakeKeys {
        stamp: Arc::new(Mutex::new(full())),
        failed: Vec::new(),
        asked: 0,
        token: None,
    };
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant(),
        Limits::default(),
        wire,
        keys,
    );
    // The person's token has run out before the request.
    g.begin(call(Credential::Person), soon(), Some(token(PERSON, -10)))
        .expect("the call begins");
    let got = g.request(get("api", "/items"));
    assert_eq!(got.map(|_| ()), Err(Error::Unavailable(WSent::No)));
    assert!(g.wire().seen.is_empty(), "nothing went out");
}

#[test]
fn a_none_call_upstream_carries_no_credential_and_no_bound() {
    let mut g = begun(true, Credential::None, full());
    g.request(get("api", "/items"))
        .expect("the request is answered");
    let seen = &g.wire().seen;
    assert_eq!(seen[0].credential, None);
    assert_eq!(seen[0].class, Credential::None);
    assert_eq!(seen[0].bound, None);
    assert_eq!(seen[0].request, Some(ID));
    assert_eq!(seen[0].resolved, resolved());
}

#[test]
fn the_class_is_the_effective_kind() {
    // An origin of no credential: the factory's call sends it as none.
    let mut g = begun(true, Credential::Factory, full());
    g.request(get("objects", "/blobs"))
        .expect("the request is answered");
    assert_eq!(g.wire().seen[0].class, Credential::None);
    assert_eq!(g.wire().seen[0].bound, None);
    // A hop off the call's first origin is none too.
    let mut g = begun(true, Credential::Factory, full());
    script(&mut g, vec![Ok(moved("https://objects.example.net/blobs"))]);
    g.request(get("api", "/moved"))
        .expect("the redirect is followed");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].class, Credential::Factory);
    assert_eq!(seen[0].bound, Some(bound()));
    assert_eq!(seen[1].class, Credential::None);
    assert_eq!(seen[1].bound, None, "a hop of class none carries no bound");
    assert_eq!(g.keys().asked, 0);
}

#[test]
fn every_hop_carries_the_calls_request_id_and_port_method() {
    let mut g = begun(true, Credential::Factory, full());
    script(&mut g, vec![Ok(moved("/items"))]);
    g.request(get("api", "/moved"))
        .expect("the redirect is followed");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 2);
    for hop in seen {
        assert_eq!(hop.request, Some(ID), "{}", hop.url);
        assert_eq!(hop.call, METHOD, "{}", hop.url);
    }
}

#[test]
fn tehas_deadline_is_never_later_than_the_gates_end() {
    for limits in [
        Limits::default(),
        Limits {
            request: Duration::from_secs(3),
            ..Limits::default()
        },
    ] {
        let wire = FakeWire {
            upstream: true,
            script: VecDeque::new(),
            seen: Vec::new(),
        };
        let keys = FakeKeys {
            stamp: Arc::new(Mutex::new(full())),
            failed: Vec::new(),
            asked: 0,
            token: None,
        };
        let mut g = Gate::new("adapter", "tehas-tehas", None, grant(), limits, wire, keys);
        let wall = SystemTime::now();
        let deadline = Instant::now() + Duration::from_secs(30);
        g.begin(call(Credential::Factory), deadline, None)
            .expect("the call begins");
        script(&mut g, vec![Ok(moved("/items"))]);
        g.request(get("api", "/moved"))
            .expect("the redirect is followed");
        for hop in &g.wire().seen {
            let (sys, inst) = hop.at;
            // The wall clock of the hop's own end, read as the wire took it.
            let end = sys + hop.deadline.saturating_duration_since(inst);
            assert!(
                hop.until <= end + Duration::from_millis(50),
                "{:?} past {:?}",
                hop.until,
                end
            );
            assert!(hop.until <= wall + Duration::from_secs(30).saturating_sub(limits.margin));
            assert!(hop.until <= wall + limits.request + Duration::from_millis(50));
            assert!(hop.until > sys, "the hop still has time");
        }
    }
}

/// A request held before the wire for want of what the upstream needs:
/// answered unavailable with nothing sent, recorded with its cause, not
/// charged, and the cause told to the keys.
fn held_unsent(g: &mut G, out: Outbound, cause: Cause, what: &str) {
    let left = g.left();
    let got = g.request(out);
    assert_eq!(
        got.map(|_| ()),
        Err(Error::Unavailable(WSent::No)),
        "{what}"
    );
    assert!(g.wire().seen.is_empty(), "{what}: the wire was not asked");
    assert_eq!(
        last(g),
        Decision::Failed(Fault::Upstream(Sent::No, cause)),
        "{what}"
    );
    assert_eq!(g.left(), left, "{what}: nothing is charged");
    assert_eq!(g.keys().failed, [cause], "{what}");
    assert_eq!(g.keys().asked, 0, "{what}");
}

#[test]
fn an_upstream_call_with_no_address_is_held_unsent() {
    for class in CLASSES {
        let stamp = Stamp {
            resolved: Vec::new(),
            ..full()
        };
        let mut g = begun(true, class, stamp);
        held_unsent(
            &mut g,
            get("api", "/items"),
            Cause::NoAddress,
            &format!("{class:?}"),
        );
    }
}

#[test]
fn an_upstream_call_with_no_request_id_is_held_unsent() {
    for class in CLASSES {
        let stamp = Stamp {
            request: None,
            ..full()
        };
        let mut g = begun(true, class, stamp);
        held_unsent(
            &mut g,
            get("api", "/items"),
            Cause::Unformed,
            &format!("{class:?}"),
        );
    }
}

#[test]
fn an_adapter_call_with_no_scope_is_held_unsent_and_person_and_none_go() {
    let unbound = || Stamp {
        scope: None,
        ..full()
    };
    let mut g = begun(true, Credential::Factory, unbound());
    held_unsent(&mut g, get("api", "/items"), Cause::Unformed, "factory");
    for class in [Credential::Person, Credential::None] {
        let mut g = begun(true, class, unbound());
        g.request(get("api", "/items"))
            .unwrap_or_else(|e| panic!("{class:?}: {e:?}"));
        assert_eq!(g.wire().seen.len(), 1, "{class:?}");
        assert!(g.keys().failed.is_empty(), "{class:?}");
    }
    // A factory request off its first origin goes as none, unbound.
    let mut g = begun(true, Credential::Factory, unbound());
    g.request(get("objects", "/blobs"))
        .expect("a request of class none goes");
}

#[test]
fn an_answer_naming_an_upstream_error_is_never_success() {
    let words = [
        "busy",
        "not-served",
        "destination",
        "timeout",
        "tls",
        "body-cap",
        " Busy ",
        "",
        "something-new",
        "deadline",
        "Deadline",
    ];
    for told in TOLD {
        for word in words {
            let mut g = begun(true, Credential::Factory, full());
            let headers = [
                ("tehas-upstream-error", word),
                ("Location", "https://api.example.com/items"),
            ];
            script(&mut g, vec![Ok(answer(told, &headers))]);
            let got = g.request(get("api", "/moved"));
            let what = format!("{told} {word:?}");
            assert_eq!(g.wire().seen.len(), 1, "{what}: never followed");
            let r = g.records().last().expect("recorded").clone();
            assert_eq!(r.status, Some(told), "{what}");
            if word.trim().eq_ignore_ascii_case("deadline") {
                assert_eq!(got.map(|_| ()), Err(Error::Timeout(WSent::Maybe)), "{what}");
                assert_eq!(
                    r.decision,
                    Decision::Failed(Fault::Timeout(Sent::Maybe)),
                    "{what}"
                );
            } else {
                let cause = Cause::named(&[(s("Tehas-Upstream-Error"), s(word))])
                    .expect("the header names a cause");
                assert_eq!(
                    got.map(|_| ()),
                    Err(Error::Unavailable(WSent::Maybe)),
                    "{what}"
                );
                assert_eq!(
                    r.decision,
                    Decision::Failed(Fault::Upstream(Sent::Maybe, cause)),
                    "{what}"
                );
                assert_eq!(g.keys().failed, [cause], "{what}");
            }
        }
    }
    // The name of the header is read in any case.
    let mut g = begun(true, Credential::Factory, full());
    script(
        &mut g,
        vec![Ok(answer(UNSERVED, &[("TEHAS-UPSTREAM-ERROR", "busy")]))],
    );
    assert_eq!(
        g.request(get("api", "/items")).map(|_| ()),
        Err(Error::Unavailable(WSent::Maybe))
    );
    assert_eq!(
        last(&g),
        Decision::Failed(Fault::Upstream(Sent::Maybe, Cause::Busy))
    );
}

/// `unknown-query` is believed of a stored query alone. On any other request,
/// a read or a write, it is a word like one nobody knows, and names no cure.
#[test]
fn the_word_for_an_unknown_query_names_nothing_on_a_request_that_is_none() {
    for request in [get("api", "/items"), post("/items")] {
        let mut g = begun(true, Credential::Factory, full());
        let headers = [("Tehas-Upstream-Error", "unknown-query")];
        script(&mut g, vec![Ok(answer(403, &headers))]);
        let got = g.request(request);
        assert_eq!(got.map(|_| ()), Err(Error::Unavailable(WSent::Maybe)));
        assert_eq!(
            last(&g),
            Decision::Failed(Fault::Upstream(Sent::Maybe, Cause::Other))
        );
        assert_eq!(g.keys().failed, [Cause::Other]);
    }
}

#[test]
fn an_upstream_error_on_a_write_holds_its_route() {
    let mut g = begun(true, Credential::Factory, full());
    script(
        &mut g,
        vec![Ok(answer(GATEWAY, &[("Tehas-Upstream-Error", "connect")]))],
    );
    assert_eq!(
        g.request(post("/items")).map(|_| ()),
        Err(Error::Unavailable(WSent::Maybe))
    );
    let got = g.request(post("/items"));
    assert_eq!(got.map(|_| ()), Err(Error::Refused(Rule::Writes)));
    assert_eq!(g.wire().seen.len(), 1, "the second write never left");
}

#[test]
fn a_cause_known_only_from_an_answer_is_never_sent_no() {
    for cause in [
        Cause::Destination,
        Cause::NotServed,
        Cause::Busy,
        Cause::Supplier,
        Cause::Other,
    ] {
        let mut g = begun(true, Credential::Factory, full());
        script(&mut g, vec![Err(Fault::Upstream(Sent::No, cause))]);
        let got = g.request(get("api", "/items"));
        assert_eq!(
            got.map(|_| ()),
            Err(Error::Unavailable(WSent::Maybe)),
            "{cause:?}"
        );
        assert_eq!(
            last(&g),
            Decision::Failed(Fault::Upstream(Sent::Maybe, cause)),
            "{cause:?}"
        );
        assert_eq!(g.keys().failed, [cause]);
    }
}

#[test]
fn an_upstream_fault_before_the_first_byte_is_sent_no_and_after_a_hop_maybe() {
    for cause in [
        Cause::KeyMismatch,
        Cause::CertificateMissing,
        Cause::CertificateExpired,
        Cause::CertificateRefused,
        Cause::Down,
        Cause::NoAddress,
        Cause::Unformed,
    ] {
        let mut g = begun(true, Credential::Factory, full());
        script(&mut g, vec![Err(Fault::Upstream(Sent::No, cause))]);
        let got = g.request(get("api", "/items"));
        assert_eq!(
            got.map(|_| ()),
            Err(Error::Unavailable(WSent::No)),
            "{cause:?}"
        );
        assert_eq!(last(&g), Decision::Failed(Fault::Upstream(Sent::No, cause)));
        assert_eq!(g.keys().failed, [cause], "{cause:?}");
        // The same fault on a redirect's hop: the first hop went out.
        let mut g = begun(true, Credential::Factory, full());
        script(
            &mut g,
            vec![Ok(moved("/items")), Err(Fault::Upstream(Sent::No, cause))],
        );
        let got = g.request(get("api", "/moved"));
        assert_eq!(
            got.map(|_| ()),
            Err(Error::Unavailable(WSent::Maybe)),
            "{cause:?}"
        );
        assert_eq!(g.keys().failed, [cause], "{cause:?}");
    }
    let mut g = begun(true, Credential::Factory, full());
    script(&mut g, vec![Err(Fault::Upstream(Sent::Maybe, Cause::Down))]);
    let got = g.request(get("api", "/items"));
    assert_eq!(got.map(|_| ()), Err(Error::Unavailable(WSent::Maybe)));
    assert_eq!(
        last(&g),
        Decision::Failed(Fault::Upstream(Sent::Maybe, Cause::Down))
    );
}

/// An upstream answer that refuses: its word beside limit words and bytes of its own.
fn refusal(status: u16, word: &str) -> Incoming {
    Incoming {
        status,
        headers: vec![
            (s("tehas-upstream-error"), s(word)),
            (s("retry-after"), s("30")),
            (s("x-ratelimit-remaining"), s("0")),
        ],
        body: b"twelve bytes".to_vec(),
        peer: None,
    }
}

/// The site's four refusal words are refusals, not failures of the way
/// out: every road, the streamed download among them, answers with a
/// plain denial, an empty json object under a 403 with no limit word
/// and no budget header, so the plugin never waits. The record keeps
/// the told status, the wire's bytes and which refusal it was. A write
/// of them ends not sent: the call may write again.
#[test]
fn the_refusal_words_of_an_upstream_answer_end_as_a_plain_denial() {
    for word in ["absent", " SCOPE ", "Permissions", "code"] {
        let cause = Cause::named(&[(s("Tehas-Upstream-Error"), s(word))]).expect("named");
        for road in ["rest", "query", "write", "sink"] {
            let mut g = begun(true, Credential::Factory, full());
            let out = match road {
                "rest" | "sink" => get("api", "/items"),
                "query" => Outbound {
                    body: Some(b"{}".to_vec()),
                    ..post("/gql")
                },
                _ => post("/items"),
            };
            let told = if road == "sink" { FINE } else { GATEWAY };
            script(&mut g, vec![Ok(refusal(told, word))]);
            let what = format!("{word} {road}");
            let mut file = Vec::new();
            let a = if road == "sink" {
                g.request_sink(out, 1 << 20, &mut file)
            } else {
                g.request(out)
            }
            .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            assert_eq!(
                (a.status, a.body.as_slice(), a.headers.as_slice()),
                (DESTINATION, &b"{}"[..], &[][..]),
                "{what}: a plain denial, no limit word crosses: {a:?}"
            );
            let r = g.records().last().expect("recorded");
            assert_eq!(
                r.decision,
                Decision::Failed(Fault::Upstream(Sent::Maybe, cause)),
                "{what}: the record keeps which refusal it was"
            );
            // What the keys hold back of a refused answer never
            // reaches the file of the caller: the sink road streams its
            // twelve bytes whole into the checker's hold-back and the
            // refusal drops the tail, while the read roads answer whole.
            assert_eq!(
                (r.status, r.got),
                (Some(told), if road == "sink" { 0 } else { 12 }),
                "{what}"
            );
            assert!(file.is_empty(), "{what}: no held byte reached the file");
            assert_eq!(g.keys().failed, [cause], "{what}");
            if road == "write" {
                script(&mut g, vec![Ok(ok())]);
                let again = g.request(post("/items")).map(|w| w.status);
                assert_eq!(again, Ok(FINE), "{what}: the call may write again");
            }
        }
    }
}

/// A word nobody knows, a non-ascii word among them, names none of the
/// site's refusals: it stays the catch-all and ends unavailable.
#[test]
fn an_unknown_word_names_no_refusal_and_ends_unavailable() {
    for word in ["not-installed", "abst\u{e9}n"] {
        let mut g = begun(true, Credential::Factory, full());
        script(&mut g, vec![Ok(refusal(UNSERVED, word))]);
        let got = g.request(get("api", "/items")).map(|_| ());
        assert_eq!(got, Err(Error::Unavailable(WSent::Maybe)), "{word}");
    }
}

/// A plain 404 names no refusal: the site's own word that it lacks the thing.
#[test]
fn a_plain_not_found_answer_stands_as_the_sites_own_word() {
    let mut g = begun(true, Credential::Factory, full());
    script(
        &mut g,
        vec![Ok(answer(404, &[("Content-Type", "application/json")]))],
    );
    let got = g
        .request(get("api", "/items"))
        .map(|a| (a.status, last(&g)));
    assert_eq!(got, Ok((404, Decision::Answered)));
}

/// The fold is upstream-road only: on the direct wire the header means nothing.
#[test]
fn a_direct_answer_naming_a_site_refusal_stands_as_it_came() {
    for word in ["absent", "scope", "code"] {
        let mut g = begun(false, Credential::Factory, full());
        script(&mut g, vec![Ok(refusal(GATEWAY, word))]);
        let got = g
            .request(get("api", "/items"))
            .map(|a| (a.status, last(&g)));
        assert_eq!(got, Ok((GATEWAY, Decision::Answered)), "{word}");
    }
}

#[test]
fn a_suppliers_error_upstream_passes_as_the_suppliers() {
    for told in [FORM, DESTINATION, GATEWAY, UNSERVED, LATE] {
        let mut g = begun(true, Credential::Factory, full());
        script(
            &mut g,
            vec![Ok(answer(told, &[("Content-Type", "text/plain")]))],
        );
        let a: Answer = g
            .request(get("api", "/items"))
            .unwrap_or_else(|e| panic!("{told}: {e:?}"));
        assert_eq!(a.status, told);
        assert_eq!(last(&g), Decision::Answered);
        assert!(g.keys().failed.is_empty());
    }
}

#[test]
fn the_upstream_error_header_on_the_direct_path_is_never_read() {
    for told in TOLD {
        if told == FOUND {
            continue;
        }
        let mut g = begun(false, Credential::Factory, full());
        script(
            &mut g,
            vec![Ok(answer(told, &[("Tehas-Upstream-Error", "busy")]))],
        );
        let a = g
            .request(get("api", "/items"))
            .unwrap_or_else(|e| panic!("{told}: {e:?}"));
        assert_eq!(a.status, told);
        assert!(
            a.headers
                .iter()
                .all(|(k, _)| !k.eq_ignore_ascii_case("tehas-upstream-error")),
            "the adapter never reads it"
        );
        assert_eq!(last(&g), Decision::Answered);
        assert!(g.keys().failed.is_empty());
    }
}

#[test]
fn an_upstream_redirect_follows_the_gates_rules() {
    let mut g = begun(true, Credential::Factory, full());
    script(&mut g, vec![Ok(moved("/items"))]);
    g.request(get("api", "/moved"))
        .expect("the redirect is followed");
    let seen = g.wire().seen.clone();
    assert_eq!(seen[0].url, "https://api.example.com/moved");
    assert_eq!(
        seen[1].url, "https://api.example.com/items",
        "joined on the supplier's URL"
    );
    assert_eq!(seen[1].method, "GET");
    assert_eq!(seen[0].request, seen[1].request);
    assert_eq!(seen[1].request, Some(ID));
    assert_eq!(seen[1].class, Credential::Factory);
    assert_eq!(
        g.records().iter().map(|r| r.decision).collect::<Vec<_>>(),
        [Decision::Answered, Decision::Answered]
    );
    // A write is never followed.
    let mut g = begun(true, Credential::Factory, full());
    script(&mut g, vec![Ok(moved("/items"))]);
    let got = g.request(post("/moved"));
    assert_eq!(
        got.map(|_| ()),
        Err(Error::RefusedAfterSend(Rule::Redirect))
    );
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn an_upstream_redirect_to_the_upstreams_own_host_is_refused_after_send() {
    for to in [
        "https://up.example/v1/adapter/api.example.com/items",
        "https://elsewhere.example.org/items",
    ] {
        let mut g = begun(true, Credential::Factory, full());
        script(&mut g, vec![Ok(moved(to))]);
        let got = g.request(get("api", "/moved"));
        assert_eq!(
            got.map(|_| ()),
            Err(Error::RefusedAfterSend(Rule::Redirect)),
            "{to}"
        );
        assert_eq!(g.wire().seen.len(), 1, "{to}");
    }
}

#[test]
fn each_call_carries_its_own_stamp() {
    let mut g = begun(true, Credential::Factory, full());
    let stamp = g.keys().stamp.clone();
    g.request(get("api", "/items"))
        .expect("the first call's request");
    g.end();
    let other = Stamp {
        request: Some([9; 16]),
        port: None,
        scope: Some(Scope::Cycle),
        resolved: Vec::new(),
    };
    *stamp.lock().expect("one lock") = Stamp {
        resolved: resolved(),
        ..other.clone()
    };
    g.begin(call(Credential::Factory), soon(), None)
        .expect("the next call begins");
    g.request(get("api", "/items"))
        .expect("the next call's request");
    // What the keys give after a call began is not that call's.
    *stamp.lock().expect("one lock") = Stamp::default();
    g.request(get("api", "/items"))
        .expect("the call keeps its own");
    let seen = &g.wire().seen;
    assert_eq!(seen[0].request, Some(ID));
    assert_eq!(seen[1].request, Some([9; 16]));
    assert_eq!(seen[1].bound, table(other.scope));
    assert_eq!(seen[2].request, Some([9; 16]));
}

#[test]
fn every_upstream_request_records_its_request_id() {
    let mut g = begun(true, Credential::Factory, full());
    script(&mut g, vec![Ok(moved("/items"))]);
    g.request(get("api", "/moved"))
        .expect("the redirect is followed");
    let _ = g.request(get("api", "/nowhere"));
    assert_eq!(g.records().len(), 3);
    for r in g.records() {
        assert_eq!(r.request, Some(ID), "{r:?}");
    }
    let stamp = Stamp {
        resolved: Vec::new(),
        ..full()
    };
    let mut g = begun(true, Credential::Factory, stamp);
    let _ = g.request(get("api", "/items"));
    assert_eq!(g.records()[0].request, Some(ID), "a held request too");
}

#[test]
fn each_cause_says_its_10_7_words() {
    assert_eq!(Cause::KeyMismatch.to_string(), "upstream key mismatch");
    assert_eq!(
        Cause::CertificateExpired.to_string(),
        "client certificate expired"
    );
    assert_eq!(Cause::MintFailed.to_string(), "mint failed");
    assert_eq!(Cause::Down.to_string(), "upstream down");
    // Each true cause keeps its own whole sentence, the host's own words.
    assert_eq!(
        Cause::NotInstalled.to_string(),
        "the app is not installed on this project"
    );
    assert_eq!(
        Cause::NotAllowed.to_string(),
        "the app is installed and may not do this"
    );
    let all = [
        Cause::KeyMismatch,
        Cause::CertificateMissing,
        Cause::CertificateExpired,
        Cause::CertificateRefused,
        Cause::Down,
        Cause::NoAddress,
        Cause::Unformed,
        Cause::Destination,
        Cause::NotInstalled,
        Cause::NotAllowed,
        Cause::ScopeNotServed,
        Cause::ScopeCut,
        Cause::NotServed,
        Cause::Query,
        Cause::Busy,
        Cause::Supplier,
        Cause::MintFailed,
        Cause::Other,
    ];
    let words: Vec<String> = all.iter().map(Cause::to_string).collect();
    for (n, w) in words.iter().enumerate() {
        assert!(!words[..n].contains(w), "{w} is said once");
    }
    // The words are the host's own: an upstream's word is never repeated.
    let header = |w: &str| vec![(s("Tehas-Upstream-Error"), s(w))];
    assert_eq!(Cause::named(&header("x\u{e9}y")), Some(Cause::Other));
    assert_eq!(
        Cause::named(&header("evil words")).map(|c| c.to_string()),
        Some(s("upstream error"))
    );
    assert_eq!(Cause::named(&header("BUSY")), Some(Cause::Busy));
    assert_eq!(
        Cause::named(&header(" not-served ")),
        Some(Cause::NotServed)
    );
    assert_eq!(Cause::named(&[(s("Content-Type"), s("busy"))]), None);
}

/// Past the pass's count of unsent requests, a request held for want of
/// what the upstream needs is answered `cut` and recorded held, as any
/// other past it: core is told no cause of it, since no record says the
/// upstream path failed.
#[test]
fn past_the_unsent_cap_a_held_upstream_call_tells_no_cause() {
    let wire = FakeWire {
        upstream: true,
        script: VecDeque::new(),
        seen: Vec::new(),
    };
    let keys = FakeKeys {
        stamp: Arc::new(Mutex::new(Stamp {
            request: Some(ID),
            port: None,
            scope: None,
            resolved: Vec::new(),
        })),
        failed: Vec::new(),
        asked: 0,
        token: None,
    };
    let limits = Limits {
        unsent: 1,
        ..Limits::default()
    };
    let mut g = Gate::new("adapter", "tehas-tehas", None, grant(), limits, wire, keys);
    g.begin(call(Credential::None), soon(), None)
        .expect("the call begins");
    let got = g.request(get("api", "/items")).map(|_| ());
    assert_eq!(got, Err(Error::Unavailable(WSent::No)));
    assert_eq!(
        last(&g),
        Decision::Failed(Fault::Upstream(Sent::No, Cause::NoAddress))
    );
    let got = g.request(get("api", "/items")).map(|_| ());
    assert_eq!(got, Err(Error::Cut));
    assert_eq!(last(&g), Decision::Held);
    assert_eq!(g.keys().failed, vec![Cause::NoAddress], "told once");
    assert!(g.wire().seen.is_empty(), "nothing went out");
}
