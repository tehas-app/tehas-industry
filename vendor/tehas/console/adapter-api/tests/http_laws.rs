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
use tehas_adapter_api::http::{Begin, Gate, SIGNED_QUERY, SINK_CALL_CAP};
use tehas_ports::{At, Secret, Sent, Token};

const FACTORY: &str = "factory-token-bytes";
const PERSON: &str = "person-token-bytes";
const OWN: &[u8] = b"the-keys-own-secret-0123456789";

/// One request as the wire saw it.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    url: String,
    credential: Option<String>,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    /// The class the gate gave the hop.
    class: Credential,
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
    /// Where set, the wire streams a 200: these chunks are the body,
    /// each written through the caller's writer as it would arrive, and
    /// a body past the call's limit is cut at the chunk that crosses it.
    chunks: Option<Vec<Vec<u8>>>,
}

impl Wire for FakeWire {
    fn send(&mut self, out: &Outgoing<'_>) -> Result<Incoming, Fault> {
        self.seen.push(Seen {
            method: out.method.to_string(),
            url: out.url.to_string(),
            credential: out.credential.map(|t| t.secret.expose().to_string()),
            headers: out.headers.to_vec(),
            body: out.body.map(<[u8]>::to_vec),
            class: out.class,
            deadline: out.deadline,
        });
        std::thread::sleep(self.pause);
        self.script.pop_front().unwrap_or_else(|| Ok(ok(b"{}")))
    }
    fn send_into(
        &mut self,
        out: &Outgoing<'_>,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Result<Incoming, Fault> {
        self.seen.push(Seen {
            method: out.method.to_string(),
            url: out.url.to_string(),
            credential: out.credential.map(|t| t.secret.expose().to_string()),
            headers: out.headers.to_vec(),
            body: out.body.map(<[u8]>::to_vec),
            class: out.class,
            deadline: out.deadline,
        });
        std::thread::sleep(self.pause);
        let Some(chunks) = self.chunks.take() else {
            return self.script.pop_front().unwrap_or_else(|| Ok(ok(b"{}")));
        };
        let mut got: u64 = 0;
        for chunk in &chunks {
            if got.saturating_add(chunk.len() as u64) > limit {
                // The bound cuts at the chunk that crosses it: what was
                // already passed on stays written.
                return Err(Fault::TooLarge);
            }
            into.write_all(chunk)
                .map_err(|_| Fault::Unavailable(Sent::Maybe))?;
            got += chunk.len() as u64;
        }
        Ok(answer(
            200,
            &[("Content-Type", "application/octet-stream")],
            b"",
        ))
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
    fn longest_secret(&self) -> usize {
        self.secrets.iter().map(|s| s.len()).max().unwrap_or(0)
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

/// The reach the gates of these laws judge on: the roots the adapter
/// opens, the two rows it may read and pin, the writes it makes with its
/// own words, and the authored comment. One fixture, read by every law
/// and by the gate alike.
fn reach() -> tehas_ports::Reach {
    use std::collections::BTreeMap;
    use tehas_ports::{Chosen, Class, Exact, Root, Search, Source, Var as Kind};
    let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    let pins = |method: &str, port: &str| Exact {
        origin: s("api"),
        method: s(method),
        path: s("/pins/{id}"),
        vars: [(
            s("id"),
            Kind {
                ty: s("number"),
                source: Source::Argument,
                after: None,
            },
        )]
        .into_iter()
        .collect(),
        keys: BTreeMap::new(),
        body: None,
        credential: Class::Factory,
        search: None,
        methods: words(&[port]),
        at: None,
        answer: None,
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    };
    let comment = format!("/repos/acme/widgets/{ISSUES}/{COMMENTS}/{{id}}");
    tehas_ports::Reach {
        roots: vec![Root {
            origin: s("api"),
            path: s("/spaces/{owner}/{name}"),
            barred: vec![],
        }],
        locators: vec![],
        exact: vec![pins("GET", "tickets.pins"), pins("POST", "tickets.pin")],
        chosen: vec![
            Chosen {
                method: s("POST"),
                path: s("/spaces/{owner}/{name}/items/{item}/marks/{mark}"),
                carried: None,
            },
            Chosen {
                method: s("PATCH"),
                path: comment.clone(),
                carried: None,
            },
            Chosen {
                method: s("PUT"),
                path: comment.clone(),
                carried: None,
            },
            Chosen {
                method: s("POST"),
                path: comment.clone(),
                carried: None,
            },
            Chosen {
                method: s("DELETE"),
                path: comment.clone(),
                carried: None,
            },
        ],
        persisted: None,
        search: Some(Search {
            scope: s("repo"),
            plain: words(&["is", "label", "in", "state", "no"]),
            dated: words(&["closed", "created", "updated"]),
            refused: words(&["org", "user"]),
            field: Some(s("search")),
            argument: Some(s("query")),
            key: Some(s("q")),
            order: Some(
                [
                    (s("sort"), words(&["created", "updated"])),
                    (s("order"), words(&["asc", "desc"])),
                ]
                .into_iter()
                .collect(),
            ),
        }),
        authored: Some(tehas_ports::Authored {
            path: comment,
            write: s("PATCH"),
            id: words(&["id"]),
            author: words(&["user", "id"]),
            kind: Some(words(&["user", "type"])),
            own: Some(s("Bot")),
        }),
        answers: None,
        headers: Default::default(),
    }
}

fn grant() -> Grant {
    Grant::with_reach(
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
        reach(),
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
            (s("item"), Var::Intent(Type::Number, s("7"))),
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

/// A file tail under the fixture root: a GET read whose last segment
/// the adapter fills with text.
fn file_route() -> Route {
    Route {
        origin: s("api"),
        method: s("GET"),
        path: s("/spaces/{space}/{project}/files/{path}"),
        vars: vec![
            (s("space"), Var::Instance(s("acme"))),
            (s("project"), Var::Instance(s("widgets"))),
            (s("path"), Var::Adapter(Type::Text(1024))),
        ],
        query: vec![],
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    }
}

#[test]
fn a_file_of_a_project_is_sent_by_its_whole_path() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![file_route()], 0),
        soon(),
        None,
    )
    .expect("the tail route begins");
    let a = g.request(get(
        "/spaces/{space}/{project}/files/{path}",
        &[("path", "src/a/b.txt")],
    ));
    assert!(a.is_ok(), "the gate refused it: {a:?}");
    g.end();
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1, "one request went out");
    assert_eq!(
        seen[0].url,
        "https://api.example.com/spaces/acme/widgets/files/src/a/b.txt"
    );
}

#[test]
fn a_file_tail_beside_a_route_of_another_class_never_begins() {
    let deep = Route {
        origin: s("api"),
        method: s("GET"),
        path: s("/spaces/{space}/{project}/files/{a}/{b}"),
        vars: vec![
            (s("space"), Var::Instance(s("acme"))),
            (s("project"), Var::Instance(s("widgets"))),
            (s("a"), Var::Adapter(Type::Label)),
            (s("b"), Var::Adapter(Type::Label)),
        ],
        query: vec![],
        body: None,
        write: false,
        idempotent: false,
        persisted: None,
    };
    for routes in [vec![file_route(), deep.clone()], vec![deep, file_route()]] {
        let mut g = gate();
        assert!(matches!(
            g.begin(call(Credential::Factory, routes, 0), soon(), None),
            Err(Begin::Invalid(_))
        ));
        assert!(g.wire().seen.is_empty(), "nothing begins");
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
            port: None,
            scope: Some(tehas_ports::Scope::Full),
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

fn propose_ref_route() -> Route {
    Route {
        origin: s("api"),
        method: s("PATCH"),
        path: s("/repos/{owner}/{repo}/git/refs/{ref}"),
        vars: vec![
            (s("owner"), Var::Instance(s("acme"))),
            (s("repo"), Var::Instance(s("widgets"))),
            (s("ref"), Var::Intent(Type::Ref, s("heads/feat/x"))),
        ],
        query: vec![],
        body: Some(1024),
        write: true,
        idempotent: false,
        persisted: None,
    }
}

#[test]
fn the_branch_of_the_call_goes_out_whole_and_no_other_moves_the_ref() {
    // The proposal moves its own branch: the word of the call goes out
    // as the last segments, each part encoded as it stands; a second
    // branch the plugin gives, or main, is refused and nothing leaves
    // (tehas-app/tehas-factory#5609).
    let mut g = gate();
    g.begin(
        Call {
            method: s("code-host-writes.propose"),
            credential: Credential::Factory,
            routes: vec![propose_ref_route()],
            writes: 1,
        },
        soon(),
        None,
    )
    .unwrap();
    let moved = |word: &str| Outbound {
        origin: s("api"),
        method: s("PATCH"),
        path: s("/repos/{owner}/{repo}/git/refs/{ref}"),
        args: vec![(s("ref"), s(word))],
        query: vec![],
        headers: vec![],
        body: None,
    };
    g.request(moved("heads/feat/x")).unwrap();
    assert_eq!(
        g.wire().seen[0].url,
        "https://api.example.com/repos/acme/widgets/git/refs/heads/feat/x"
    );
    for other in ["main", "refs/heads/feat/x", "feat/x"] {
        assert_eq!(refused(g.request(moved(other))), Rule::Path, "{other}");
    }
    assert_eq!(g.wire().seen.len(), 1, "no second word left");
}

#[test]
fn the_component_never_moves_a_branch_the_call_does_not_carry() {
    // Law 3, higher up: through the gate, a component that asks to move
    // main while the call in flight carries its own branch is refused,
    // and nothing of it goes on the wire (tehas-app/tehas-factory#5609).
    let mut g = gate();
    g.begin(
        Call {
            method: s("code-host-writes.propose"),
            credential: Credential::Factory,
            routes: vec![Route {
                origin: s("api"),
                method: s("PATCH"),
                path: s("/repos/{owner}/{repo}/git/refs/{ref}"),
                vars: vec![
                    (s("owner"), Var::Instance(s("acme"))),
                    (s("repo"), Var::Instance(s("widgets"))),
                    (s("ref"), Var::Intent(Type::Ref, s("issue-5/a-b"))),
                ],
                query: vec![],
                body: Some(1024),
                write: true,
                idempotent: false,
                persisted: None,
            }],
            writes: 2,
        },
        soon(),
        None,
    )
    .unwrap();
    let moved = |word: &str| Outbound {
        origin: s("api"),
        method: s("PATCH"),
        path: s("/repos/{owner}/{repo}/git/refs/{ref}"),
        args: vec![(s("ref"), s(word))],
        query: vec![],
        headers: vec![],
        body: None,
    };
    assert_eq!(
        refused(g.request(moved("main"))),
        Rule::Path,
        "main is no word of this call"
    );
    assert_eq!(
        refused(g.request(moved("issue-9/z-y"))),
        Rule::Path,
        "nor a second branch"
    );
    assert!(g.wire().seen.is_empty(), "nothing of a refused word left");
    g.request(moved("issue-5/a-b")).unwrap();
    assert_eq!(g.wire().seen.len(), 1, "its own branch goes once");
    assert!(
        g.wire().seen[0]
            .url
            .ends_with("/repos/acme/widgets/git/refs/issue-5/a-b"),
        "{:?}",
        g.wire().seen[0].url
    );
}

#[test]
fn a_mark_of_a_proposal_goes_out_encoded_and_a_bad_one_never_leaves() {
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 3),
        soon(),
        None,
    )
    .unwrap();
    g.request(label("kind/bug")).unwrap();
    assert!(
        g.wire().seen[0]
            .url
            .ends_with("/spaces/acme/widgets/items/7/marks/kind%2Fbug"),
        "{:?}",
        g.wire().seen[0].url
    );
    for mark in ["/x", "x/", "a//b", "a/./b", "a/../b"] {
        assert_eq!(refused(g.request(label(mark))), Rule::Path, "{mark:?}");
    }
    assert_eq!(g.wire().seen.len(), 1, "the bad marks never left");
}

#[test]
fn a_mark_with_a_dot_or_a_space_goes_out_in_one_segment() {
    // A project's mark whose name holds a dot or a space is taken off as
    // it was put on: the space written `%20`, the dot plain, one segment,
    // and the lone dot and two dots still refused with nothing sent
    // (tehas-app/tehas-factory#5609).
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![label_route()], 3),
        soon(),
        None,
    )
    .unwrap();
    g.request(label("needs review")).unwrap();
    g.request(label("v2.2")).unwrap();
    let urls: Vec<&str> = g.wire().seen.iter().map(|r| r.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://api.example.com/spaces/acme/widgets/items/7/marks/needs%20review",
            "https://api.example.com/spaces/acme/widgets/items/7/marks/v2.2",
        ]
    );
    for mark in [".", ".."] {
        assert_eq!(refused(g.request(label(mark))), Rule::Path, "{mark:?}");
    }
    assert_eq!(g.wire().seen.len(), 2, "the dots never left");
}

#[test]
fn the_proposal_call_carries_the_bound_of_the_files_it_was_given() {
    // The host armed this one call's body row from the files the caller
    // gave it; the bound of the origin does not cut it, and no other
    // call carries the big body (tehas-app/tehas-factory#5609).
    let blob = Route {
        origin: s("api"),
        method: s("POST"),
        path: s("/repos/acme/widgets/git/blobs"),
        vars: vec![],
        query: vec![],
        body: Some(8192),
        write: true,
        idempotent: false,
        persisted: None,
    };
    let big = || Outbound {
        origin: s("api"),
        method: s("POST"),
        path: s("/repos/acme/widgets/git/blobs"),
        args: vec![],
        query: vec![],
        headers: vec![],
        body: Some(vec![b'a'; 8192]),
    };
    let mut g = gate();
    g.begin(
        Call {
            method: s("code-host-writes.propose"),
            credential: Credential::Factory,
            routes: vec![blob.clone()],
            writes: 1,
        },
        soon(),
        None,
    )
    .unwrap();
    g.request(big()).unwrap();
    assert_eq!(g.wire().seen.len(), 1);
    let mut g = gate();
    g.begin(
        Call {
            method: s("code-host.delta"),
            credential: Credential::Factory,
            routes: vec![blob],
            writes: 1,
        },
        soon(),
        None,
    )
    .unwrap();
    assert_eq!(
        refused(g.request(big())),
        Rule::Body,
        "the next call is back"
    );
    assert!(g.wire().seen.is_empty());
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
        "a%2Fb",
        "kind%3Abug",
        "a\u{1}",
        "a\0",
        &"a".repeat(51),
        "/x",
        "x/",
        "a//b",
        "a/./b",
        "a/../b",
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

/// The archive row of these laws: a download of the store's origin with
/// the instance's own words in its path, the tag the component gives, of
/// no credential (the shape of the published archive rows).
fn archive_route() -> Route {
    Route {
        origin: s("objects"),
        method: s("GET"),
        path: s("/{owner}/{name}/archive/{tag}"),
        vars: vec![
            (s("owner"), Var::Instance(s("acme"))),
            (s("name"), Var::Instance(s("widgets"))),
            (s("tag"), Var::Adapter(Type::Label)),
        ],
        query: vec![],
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    }
}

/// The instance's words in a download row are the host's alone (10.3,
/// 10.4, tehas-app/tehas-factory#5557): an argument standing another
/// project's owner and name, or even one word of the right owner's own
/// name, is refused at the fill, before the first byte of the call. The
/// wire stays empty and no key is asked. The row of no such argument
/// goes out filled with the instance's own words.
#[test]
fn a_download_of_another_project_is_refused_before_anything_goes_out() {
    let mut g = gate();
    g.begin(
        call(Credential::None, vec![archive_route()], 0),
        soon(),
        None,
    )
    .expect("the download call begins");
    let bare = || {
        let mut r = get("/{owner}/{name}/archive/{tag}", &[("tag", "v1")]);
        r.origin = s("objects");
        r
    };
    let mut other = bare();
    other.args.push((s("owner"), s("stranger")));
    other.args.push((s("name"), s("gadget")));
    assert_eq!(
        refused(g.request(other)),
        Rule::Path,
        "another project's owner and name never begin a download"
    );
    let mut right_owner = bare();
    right_owner.args.push((s("owner"), s("acme")));
    assert_eq!(
        refused(g.request(right_owner)),
        Rule::Path,
        "even the right owner's word is the host's to give"
    );
    let mut right_name = bare();
    right_name.args.push((s("name"), s("widgets")));
    assert_eq!(
        refused(g.request(right_name)),
        Rule::Path,
        "even the right name's word is the host's to give"
    );
    assert!(g.wire().seen.is_empty(), "no request went out");
    assert_eq!(g.keys_asked(), 0, "no key was asked");
    // The row itself is real: with the instance's words standing unfilled,
    // the very same download goes out on the store's host.
    let mut have = Vec::new();
    g.request_sink(bare(), 1 << 20, &mut have)
        .expect("the row of the instance's own words goes out");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1, "one request went out");
    assert_eq!(
        seen[0].url, "https://objects.example.net/acme/widgets/archive/v1",
        "the instance's own words fill the row"
    );
    assert_eq!(
        seen[0].credential, None,
        "a row of no credential carries none"
    );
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
    let told = g.records()[1].decision;
    assert_eq!(told, Decision::Failed(Fault::TooLarge));
    assert_eq!(g.request(item("3")), Err(Error::Unavailable(WSent::No)));
    // An answer past the cap that the wire hands over all the same is
    // recorded as one that the wire refused itself.
    let limits = Limits {
        answer: 4,
        ..Limits::default()
    };
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.begin(reads(), soon(), None).unwrap();
    g.wire_mut().script.push_back(Ok(ok(b"12345")));
    assert_eq!(g.request(item("1")), Err(Error::TooLarge));
    assert_eq!(g.records()[0].decision, told);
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
fn a_removal_is_never_redirected() {
    let grant = Grant::with_reach(
        vec![Origin::new(
            "api",
            "https://api.example.com",
            true,
            &["GET", "DELETE"],
            Body::None,
        )
        .unwrap()],
        &[],
        &[],
        tehas_ports::Reach {
            chosen: vec![tehas_ports::Chosen {
                method: s("DELETE"),
                path: s("/spaces/{owner}/{name}/items/{item}/marks/{mark}"),
                carried: None,
            }],
            ..reach()
        },
    )
    .unwrap();
    let route = Route {
        method: s("DELETE"),
        body: None,
        ..label_route()
    };
    for (mark, to) in [("x", "y"), ("kind/bug", "kind%2Ffix")] {
        for status in [301, 302, 303, 307, 308] {
            let mut g = Gate::new(
                "adapter",
                "tehas-tehas",
                None,
                grant.clone(),
                Limits::default(),
                FakeWire::default(),
                FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew),
            );
            let call = call(Credential::Factory, vec![route.clone()], 2);
            g.begin(call, soon(), None).unwrap();
            let at = format!("/spaces/acme/widgets/items/7/marks/{to}");
            let answer = answer(status, &[("Location", &at)], b"");
            g.wire_mut().script.push_back(Ok(answer));
            let asked = Outbound {
                method: s("DELETE"),
                headers: vec![],
                body: None,
                ..label(mark)
            };
            assert_eq!(after_send(g.request(asked)), Rule::Redirect, "{status}");
            assert_eq!(g.wire().seen.len(), 1, "{status}: one request went out");
            assert_eq!(g.wire().seen[0].method, "DELETE");
        }
    }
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
        vars: vec![(s("item"), Var::Intent(Type::Number, s("7")))],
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
    let grant = Grant::with_reach(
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
        reach(),
    )
    .expect("the grant is made");
    let mut keys = FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew);
    if upstream {
        let at: IpAddr = "192.0.2.7".parse().expect("an address");
        keys.stamp = Stamp {
            request: Some([7; 16]),
            port: None,
            scope: Some(tehas_ports::Scope::Full),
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
    let grant = Grant::with_reach(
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
                &["GET", "PATCH"],
                Body::Bounded(1024),
            )
            .expect("the origin is exact"),
        ],
        &["X-Api-Version"],
        &["X-Request-Id"],
        reach(),
    )
    .expect("the grant is made");
    let mut keys = FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew);
    if upstream {
        let at: IpAddr = "192.0.2.7".parse().expect("an address");
        keys.stamp = Stamp {
            request: Some([7; 16]),
            port: None,
            scope: Some(tehas_ports::Scope::Full),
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
fn a_comment_write_names_the_origin_its_read_went_to() {
    // The read goes out under the credential on the api origin and its
    // answer names the factory's own bot: the PATCH of that comment on
    // the same plain path of the second granted origin is refused as a
    // route, nothing of it on the wire, while the same PATCH toward the
    // origin the read went to goes. The write is held to where the read
    // went, not to where the path stands in words.
    for upstream in [false, true] {
        let mut g = comment_gate_second(upstream);
        let t = comment_template(ISSUES, COMMENTS, false);
        begin_comment(
            &mut g,
            "blueprint-writes.edit_comment",
            vec![
                comment_route("GET", &t),
                comment_route("PATCH", &t),
                comment_route_on("mirror", "PATCH", &t),
            ],
            Some("9"),
            Some(bot()),
        );
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(
            refused(g.request(comment_ask_on("mirror", "PATCH", &t, "9"))),
            Rule::Route
        );
        assert_eq!(
            sent(&g),
            ["GET"],
            "the write toward the other origin sends nothing"
        );
        assert_eq!(last(&g), Decision::Refused(Rule::Route));
        g.request(comment_ask("PATCH", &t, "9")).unwrap();
        assert_eq!(
            sent(&g),
            ["GET", "PATCH"],
            "the same write toward the origin the read went to goes"
        );
    }
    // The turned case: the read goes to the origin of no credential,
    // its own-shaped answer records nothing, and the PATCH toward the
    // credentialed origin is refused: a bare read holds no write.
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
        assert_eq!(sent(&g), ["GET"], "the write of a bare read never leaves");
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

/// The reach answers which of its rows, documents and roots a path is,
/// and the gate judges with the same answers: a path the reach fits is
/// judged by what it fits, and one it fits as nothing is refused.
#[test]
fn the_gates_answers_match_the_reachs_fits() {
    let r = reach();
    assert!(matches!(
        r.template(
            "api",
            "GET",
            "/spaces/acme/widgets",
            tehas_ports::Class::Factory
        ),
        Ok(tehas_ports::Fit::Root)
    ));
    assert!(matches!(
        r.template("api", "GET", "/pins/7", tehas_ports::Class::Factory),
        Ok(tehas_ports::Fit::Exact(row)) if row.method == "GET"
    ));
    assert!(r
        .template("api", "GET", "/nowhere", tehas_ports::Class::Factory)
        .is_err());
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    g.request(item("7")).unwrap();
    assert_eq!(g.wire().seen.len(), 1);
    let pins = Route {
        origin: s("api"),
        method: s("GET"),
        path: s("/pins/{id}"),
        vars: vec![(s("id"), Var::Adapter(Type::Number))],
        query: vec![],
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    };
    let mut g = gate();
    g.begin(call(Credential::Factory, vec![pins], 0), soon(), None)
        .unwrap();
    g.request(get("/pins/{id}", &[("id", "7")])).unwrap();
    assert_eq!(g.wire().seen.len(), 1);
    assert_eq!(refused(g.request(get("/nowhere", &[]))), Rule::Route);
}

/// An exact write row of the reach carries no body: the gate refuses a
/// byte from the adapter on it before anything is sent, and sends the
/// same route whole when it names none.
#[test]
fn an_exact_write_takes_no_byte_from_the_adapter() {
    let r = reach();
    assert!(matches!(
        r.template("api", "POST", "/pins/7", tehas_ports::Class::Factory),
        Ok(tehas_ports::Fit::Exact(row)) if row.body.is_none()
    ));
    let pins = Route {
        origin: s("api"),
        method: s("POST"),
        path: s("/pins/{id}"),
        vars: vec![(s("id"), Var::Adapter(Type::Number))],
        query: vec![],
        body: Some(1024),
        write: true,
        idempotent: false,
        persisted: None,
    };
    let mut g = gate();
    g.begin(call(Credential::Factory, vec![pins], 1), soon(), None)
        .unwrap();
    let mut with = get("/pins/{id}", &[("id", "7")]);
    with.method = s("POST");
    with.body = Some(b"{}".to_vec());
    assert_eq!(refused(g.request(with)), Rule::Body);
    let mut without = get("/pins/{id}", &[("id", "7")]);
    without.method = s("POST");
    g.request(without).unwrap();
    assert_eq!(g.wire().seen.len(), 1);
}

/// The edit call is open only where the reach authors a document: with
/// no authored row the begin is refused, whatever the routes look like.
#[test]
fn an_edit_route_without_an_authored_row_is_refused() {
    let mut r = reach();
    r.authored = None;
    let grant = Grant::with_reach(
        vec![Origin::new(
            "api",
            "https://api.example.com",
            true,
            &["GET", "HEAD", "PATCH"],
            Body::Bounded(4096),
        )
        .expect("the origin is exact")],
        &["X-Api-Version"],
        &["X-Request-Id"],
        r,
    )
    .expect("the grant is made");
    let limits = Limits::default();
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant,
        limits,
        FakeWire::default(),
        FakeKeys::new(vec![token(FACTORY, 3600)], limits.renew),
    );
    let t = comment_template(ISSUES, COMMENTS, false);
    let call = Call {
        method: s("blueprint-writes.edit_comment"),
        credential: Credential::Factory,
        routes: vec![comment_route("GET", &t), comment_route("PATCH", &t)],
        writes: 1,
    };
    assert!(matches!(
        g.begin(call, soon(), None),
        Err(Begin::Invalid(_))
    ));
}

/// The authored row of the reach is the shape the author rule reads: the
/// words of the row find the author, and an answer shaped otherwise
/// records nothing and leaves the write refused.
#[test]
fn a_comment_write_follows_the_authored_row() {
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
        comment_patch(g, "9").unwrap();
        assert_eq!(sent(g), ["GET", "PATCH"]);
    });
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
            .push_back(Ok(ok(br#"{"id":9,"author":{"id":4711,"type":"Bot"}}"#)));
        g.request(comment_ask("GET", &t, "9")).unwrap();
        assert_eq!(refused(comment_patch(g, "9")), Rule::Route);
    });
}

/// A write under a root takes the adapter's word into its path only
/// where the reach's chosen names the route: the marks route is chosen
/// and begins with an adapter's mark, a route beside it is not and never
/// begins.
#[test]
fn a_write_under_a_root_takes_the_adapters_word_only_when_chosen() {
    let begun = gate().begin(
        call(Credential::Factory, vec![label_route()], 1),
        soon(),
        None,
    );
    assert!(begun.is_ok(), "the chosen marks route: {begun:?}");
    let mut wider = label_route();
    wider.path = s("/spaces/{space}/{project}/items/{item}/stars/{star}");
    let begun = gate().begin(call(Credential::Factory, vec![wider], 1), soon(), None);
    assert!(
        matches!(begun, Err(Begin::Invalid(_))),
        "an unchosen write of the adapter's word: {begun:?}"
    );
}

/// A file of the port's own bound passes the gate whole, in chunks,
/// where the same bytes read whole are past the answer's cap: the sink's
/// bytes are the port's `limit` to bound, not the answer's, and nothing
/// of the file stands in the gate between the wire and the writer. A
/// call that is no sink keeps the answer's cap: the same 200 read whole
/// is too large, never passed on.
#[test]
fn a_sink_of_20_mib_passes_in_chunks() {
    let limits = Limits {
        answer: 1 << 20,
        ..Limits::default()
    };
    let whole = vec![9u8; 20 << 20];
    let chunks: Vec<Vec<u8>> = whole.chunks(64 << 10).map(<[u8]>::to_vec).collect();
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.wire_mut().chunks = Some(chunks);
    g.begin(reads(), soon(), None).unwrap();
    let mut have = Vec::new();
    let answer = g
        .request_sink(
            get("/assets/{asset}", &[("asset", "7")]),
            1 << 30,
            &mut have,
        )
        .expect("the sink passes its file in chunks");
    assert_eq!(answer.status, 200);
    assert!(
        answer.body.is_empty(),
        "the bytes are the caller's, not the gate's"
    );
    assert_eq!(have, whole, "the file crossed byte for byte");
    assert_eq!(
        g.records()[0].got,
        whole.len() as u64,
        "the record counts what passed on"
    );

    // The very same answer, read whole by a call that is no sink, is
    // past the answer's cap: what a caller without the bound cannot do
    // is carry a file the answer's cap would refuse.
    let mut g = gate_with(limits, vec![token(FACTORY, 3600)]);
    g.wire_mut().script.push_back(Ok(ok(&whole)));
    g.begin(reads(), soon(), None).unwrap();
    assert_eq!(g.request(item_path()), Err(Error::TooLarge));
}

/// The path of an asset, as a sink asks it.
fn item_path() -> Outbound {
    get("/assets/{asset}", &[("asset", "7")])
}

/// The port's own bound cuts the stream, and what was written stays
/// written: the caller holds a file cut short, not a whole one and not a
/// lie of one. A caller without the bound cannot grow past it: the read
/// ends at the chunk that crosses, and the answer is the gate's too
/// large for the shim to read as a break.
#[test]
fn a_sink_stops_at_its_limit() {
    let mut g = gate();
    let chunks = vec![vec![3u8; 60], vec![3u8; 60]];
    g.wire_mut().chunks = Some(chunks.clone());
    g.begin(reads(), soon(), None).unwrap();
    let mut have = Vec::new();
    assert_eq!(
        g.request_sink(item_path(), 100, &mut have),
        Err(Error::TooLarge)
    );
    // The tail the checker still holds back, the longest secret minus
    // one, is not written before the cut: what was checked is written,
    // the rest of the chunk was not passed on.
    let held_back = FACTORY.len() - 1;
    assert_eq!(
        have,
        vec![3u8; chunks[0].len() - held_back],
        "the bytes written before the cut stay written"
    );
}

/// A secret that straddles two chunks is found before a byte of it is
/// passed on: the checker holds back, at the tail of what it was given,
/// the length of the longest secret minus one, so no byte of a token
/// leaves the gate until the bytes that follow it have been read with
/// it. The hit ends the call and says the file is not to be used; a
/// caller without the check would have passed the token on.
#[test]
fn a_secret_across_two_chunks_is_found_before_a_byte_of_it_is_passed_on() {
    let secret = PERSON.as_bytes();
    // The token straddles the chunks in two halves, and neither half
    // alone is a token: the first round passes its filler and holds back
    // the tail, and the second is read with that tail, where the whole
    // token appears and the stream ends.
    let half = secret.len() / 2;
    let first = secret[..half].to_vec();
    let mut second = secret[half..].to_vec();
    second.extend_from_slice(b"---trailing---");
    let mut g = gate();
    g.wire_mut().chunks = Some(vec![first, second]);
    let person_call = call(
        Credential::Person,
        vec![read_route(), asset_route("api")],
        0,
    );
    g.begin(person_call, soon(), Some(token(PERSON, 3600)))
        .unwrap();
    let mut have = Vec::new();
    assert_eq!(
        after_send(g.request_sink(item_path(), 1 << 20, &mut have)),
        Rule::Secret
    );
    // The token occupies the stream from offset 17: not one of its
    // bytes was passed on, and the token itself appears nowhere.
    assert!(
        have.len() <= 17,
        "a byte past the token's first was passed on: {have:?}",
    );
    assert!(
        !have.windows(secret.len()).any(|w| w == secret),
        "the token was passed on: {have:?}",
    );
    assert_eq!(
        g.records().last().map(|r| r.decision),
        Some(Decision::RefusedAfterSend(Rule::Secret)),
        "the call is refused after the send, as a held-back whole answer is"
    );
}

/// Keys that keep the one secret `OWN` and carry no token of their own.
struct OwnKeys;

impl Keys for OwnKeys {
    fn factory(&mut self, _call: &str, _by: Instant) -> Option<Token> {
        None
    }
    fn secret_in(&self, bytes: &[u8]) -> bool {
        bytes.windows(OWN.len()).any(|w| w == OWN)
    }
    fn longest_secret(&self) -> usize {
        OWN.len()
    }
}

/// The stream tail hold-back never streams a secret the keys themselves
/// call a secret: these keys name OWN, the secret straddles two chunks,
/// and neither half alone is one they answer true for. The hold-back
/// must keep the first until the second arrives and reads with it.
#[test]
fn the_stream_tail_holds_back_a_secret_the_keys_call_a_secret() {
    let half = OWN.len() / 2;
    let mut second = OWN[half..].to_vec();
    second.extend_from_slice(b"---trailing---");
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        grant(),
        Limits::default(),
        FakeWire::default(),
        OwnKeys,
    );
    g.wire_mut().chunks = Some(vec![OWN[..half].to_vec(), second]);
    let c = call(Credential::None, vec![read_route(), asset_route("api")], 0);
    g.begin(c, soon(), None).expect("the call begins");
    let mut have = Vec::new();
    let r = g.request_sink(item_path(), 1 << 20, &mut have);
    assert!(r.is_err(), "the stream ended as a good file: {r:?}");
    assert!(!have.windows(OWN.len()).any(|w| w == OWN), "leaked");
}

/// A call that is no sink keeps its bounds: the request's bound of the
/// poll stands on it, while the sink call runs to its own longer time,
/// both short of the deadline the call carries. And no streaming wire
/// carries a whole read past the answer's cap.
#[test]
fn a_call_that_is_no_sink_keeps_its_bounds() {
    let far = Instant::now() + Duration::from_secs(3600);
    let mut g = gate();
    g.begin(reads(), far, None).unwrap();
    g.request(item("7")).unwrap();
    let seen = g.wire().seen[0].deadline;
    assert!(
        seen <= Instant::now() + Limits::default().request + Duration::from_secs(1),
        "a call that is no sink answers by the request's bound: {:?}",
        seen.elapsed(),
    );

    let mut g = gate();
    g.wire_mut().chunks = Some(vec![vec![7u8; 8]]);
    g.begin(reads(), far, None).unwrap();
    let mut have = Vec::new();
    g.request_sink(item_path(), 1 << 20, &mut have).unwrap();
    let seen = g.wire().seen[0].deadline;
    let left = seen.saturating_duration_since(Instant::now());
    assert!(
        left > Duration::from_secs(590) && left <= SINK_CALL_CAP,
        "a sink call runs to its own cap, not to the served call's: {left:?}",
    );
    assert_eq!(have, vec![7u8; 8]);
}

// The credential rows (tehas-app/tehas-factory#5179): the gate renders
// them from the call's values, records them by their template, and lets
// the row's own class say who signs. The rows here stand as a shipped
// table would write them: the made row asks for the App's own
// credential, the exchange row takes the token and its end, and the
// person read goes under the token that row took.

/// The keys of the credential laws: the factory's token, and the App's
/// assertion where the caller's holder has one to give. `app_asks`
/// counts the questions the gate put.
struct CredKeys {
    app: Option<Token>,
    app_asks: u32,
}

impl Keys for CredKeys {
    fn factory(&mut self, _call: &str, _by: Instant) -> Option<Token> {
        Some(token(FACTORY, 3600))
    }
    fn secret_in(&self, _bytes: &[u8]) -> bool {
        false
    }
    fn longest_secret(&self) -> usize {
        0
    }
    fn app(&mut self, _by: Instant) -> Option<Token> {
        self.app_asks += 1;
        self.app.clone()
    }
}

const APP_ASSERTION: &str = "assertion-bytes";
const CODE: &str = "c0d3-exch4nge-code";
const EXCHANGE_TOKEN: &str = "exch4nge-tok3n";

fn cred_grant(reach: tehas_ports::Reach) -> Grant {
    Grant::with_reach(
        vec![Origin::new(
            "api",
            "https://api.example.com",
            true,
            &["GET", "POST"],
            Body::Bounded(4096),
        )
        .expect("the origin is exact")],
        &["X-Api-Version"],
        &["X-Request-Id"],
        reach,
    )
    .expect("the grant is made")
}

fn cred_gate(app: Option<&str>) -> Gate<FakeWire, CredKeys> {
    Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        cred_grant(cred_reach()),
        Limits::default(),
        FakeWire::default(),
        CredKeys {
            app: app.map(|a| token(a, 3600)),
            app_asks: 0,
        },
    )
}

/// The reach of the credential laws: the made row, which the App signs
/// and whose path carries the setup code; the exchange row, which the
/// host fills with the code and whose answer takes the token and its
/// end; and the person read, which goes under the taken token.
fn cred_reach() -> tehas_ports::Reach {
    use std::collections::BTreeMap;
    use tehas_ports::reach::{Answer, Member, Shape};
    let row = |method: &str,
               path: &str,
               credential: tehas_ports::Class,
               vars: Vec<(&str, &str)>,
               body: Option<Shape>,
               methods: Vec<&str>,
               take: Vec<(&str, Vec<&str>)>,
               show: Option<Vec<&str>>| {
        tehas_ports::Exact {
            origin: s("api"),
            method: s(method),
            path: s(path),
            vars: vars
                .into_iter()
                .map(|(name, ty)| {
                    (
                        name.to_string(),
                        tehas_ports::Var {
                            ty: ty.to_string(),
                            source: tehas_ports::Source::Argument,
                            after: None,
                        },
                    )
                })
                .collect(),
            keys: BTreeMap::new(),
            body,
            credential,
            search: None,
            methods: methods.into_iter().map(str::to_string).collect(),
            at: None,
            answer: (!take.is_empty()).then_some(Answer {
                take: take
                    .into_iter()
                    .map(|(word, path)| {
                        (
                            word.to_string(),
                            path.into_iter()
                                .map(|m| match m.parse::<u8>() {
                                    Ok(digit) => Member::Zero(digit),
                                    Err(_) => Member::Word(m.to_string()),
                                })
                                .collect(),
                        )
                    })
                    .collect(),
                equal: BTreeMap::new(),
                standings: BTreeMap::new(),
                show: show.map(|s| s.into_iter().map(str::to_string).collect()),
            }),
            app: None,
            grants: None,
            needs: None,
            pages: None,
            form: None,
        }
    };
    let code_var = Shape::Text("{code}".to_string());
    let mut made_row = row(
        "POST",
        "/apps/{code}/token",
        tehas_ports::Class::App,
        vec![("code", "code"), ("name", "text(100)")],
        Some(Shape::Map(
            [
                (
                    "repositories".to_string(),
                    Shape::List(vec![Shape::Text("{name}".to_string())]),
                ),
                (
                    "scopes".to_string(),
                    Shape::Text("{permissions}".to_string()),
                ),
            ]
            .into_iter()
            .collect(),
        )),
        vec!["credentials.app_made"],
        vec![
            ("token", vec!["access_token"]),
            ("project", vec!["repositories", "0", "full_name"]),
            ("project-id", vec!["repositories", "0", "id"]),
            ("permissions", vec!["permissions"]),
            ("until", vec!["expires_at"]),
        ],
        Some(vec![]),
    );
    made_row.app = Some(tehas_ports::AppSpec {
        assertion: "jwt-rs256".to_string(),
        levels: vec!["read".to_string(), "write".to_string()],
        beside: BTreeMap::new(),
    });
    made_row.grants = Some(
        [(
            "read".to_string(),
            [("metadata".to_string(), "read".to_string())]
                .into_iter()
                .collect(),
        )]
        .into_iter()
        .collect(),
    );
    made_row.vars.insert(
        "name".to_string(),
        tehas_ports::Var {
            ty: "text(100)".to_string(),
            source: tehas_ports::Source::Instance,
            after: None,
        },
    );
    tehas_ports::Reach {
        roots: vec![tehas_ports::Root {
            origin: s("api"),
            path: s("/spaces/{owner}/{name}"),
            barred: vec![],
        }],
        locators: vec![],
        exact: vec![
            made_row,
            row(
                "POST",
                "/login/oauth/access_token",
                tehas_ports::Class::None,
                vec![("code", "code")],
                Some(Shape::Map(
                    [("code".to_string(), code_var)].into_iter().collect(),
                )),
                vec!["credentials.signed_in"],
                vec![
                    ("token", vec!["access_token"]),
                    ("until", vec!["expires_at"]),
                ],
                Some(vec![]),
            ),
            row(
                "GET",
                "/user",
                tehas_ports::Class::Taken,
                vec![],
                None,
                vec!["credentials.signed_in"],
                vec![("login", vec!["login"])],
                None,
            ),
        ],
        chosen: vec![],
        persisted: None,
        search: None,
        authored: None,
        answers: None,
        headers: Default::default(),
    }
}

fn cred_route(method: &str, path: &str, body: Option<u32>) -> Route {
    Route {
        origin: s("api"),
        method: s(method),
        path: s(path),
        vars: if path.contains("{code}") {
            vec![(s("code"), Var::Adapter(Type::Label))]
        } else {
            Vec::new()
        },
        query: vec![],
        body,
        write: method == "POST",
        idempotent: method == "GET",
        persisted: None,
    }
}

fn cred_call(routes: Vec<Route>) -> Call {
    cred_call_under("credentials.signed_in", routes)
}

/// The call as the host enters it under one method name: the row of
/// the call is the row that names it, with no fallback to a row of
/// another method at the same place, so each law enters under the
/// method its own row carries.
fn cred_call_under(method: &str, routes: Vec<Route>) -> Call {
    let writes = routes
        .iter()
        .filter(|r| r.write)
        .count()
        .try_into()
        .expect("the writes of a call");
    // The method of a call has one name against the rows, with the
    // underscore, as the rows and the design have it.
    Call {
        method: s(method),
        credential: Credential::None,
        routes,
        writes,
    }
}

fn cred_values() -> tehas_ports::reach::edge::Values {
    cred_values_under(None)
}

fn cred_values_under(scope: Option<tehas_ports::Scope>) -> tehas_ports::reach::edge::Values {
    tehas_ports::reach::edge::Values {
        project: "acme/widgets".to_string(),
        scope,
        code: Some(Secret::new(CODE)),
        back: None,
        name: None,
        client: None,
    }
}

/// The calendar text a row proves as a token's end, one hour on.
fn expires_in_an_hour() -> String {
    tehas_ports::events::rfc3339::text(At::new(now() + 3600)).expect("the calendar text")
}

/// The decision of the last request of a credential law's gate.
fn cred_last<K: tehas_adapter_api::http::wire::Keys>(g: &Gate<FakeWire, K>) -> Decision {
    g.records().last().expect("a record").decision
}

#[test]
fn the_made_row_is_recorded_by_its_template_and_signs_with_the_holders_assertion() {
    let mut g = cred_gate(Some(APP_ASSERTION));
    g.begin(
        cred_call_under(
            "credentials.app_made",
            vec![cred_route("POST", "/apps/{code}/token", Some(1024))],
        ),
        soon(),
        None,
    )
    .expect("the call begins");
    g.arm_credential(cred_values_under(Some(tehas_ports::Scope::Read)));
    g.wire_mut().script.push_back(Ok(ok(
        format!(
            "{{\"access_token\":\"m4de-tok3n\",\"repositories\":[{{\"full_name\":\"acme/widgets\",\"id\":7}}],\"permissions\":{{\"metadata\":\"read\"}},\"expires_at\":\"{}\"}}",
            expires_in_an_hour()
        )
        .as_bytes(),
    )));
    let mut ask = get("/apps/{code}/token", &[]);
    ask.method = s("POST");
    g.request(ask).expect("the row leaves");
    assert_eq!(
        g.keys().app_asks,
        1,
        "the row's own class asks the holder once"
    );
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].credential.as_deref(),
        Some(APP_ASSERTION),
        "the row that signs is the request call on an App row, not the call's class"
    );
    assert!(
        seen[0].url.contains(CODE),
        "the code rides the path as sent: {}",
        seen[0].url
    );
    let record = g.records().last().expect("a record");
    assert_eq!(
        record.path, "POST /apps/{code}/token",
        "the row is recorded by its template, the name it was armed under"
    );
    assert!(
        !record.path.contains(CODE),
        "the setup code that rode the path lands in no line"
    );
    g.end();
}

#[test]
fn a_holder_with_no_assertion_sends_no_row_that_signs() {
    let mut g = cred_gate(None);
    g.begin(
        cred_call_under(
            "credentials.app_made",
            vec![cred_route("POST", "/apps/{code}/token", Some(1024))],
        ),
        soon(),
        None,
    )
    .expect("the call begins");
    g.arm_credential(cred_values());
    let mut ask = get("/apps/{code}/token", &[]);
    ask.method = s("POST");
    // The row is found by the call's own method, so the refusal below
    // is the holder's: a class App row goes only under the holder's
    // assertion, and this holder has none to give.
    assert_eq!(
        g.request(ask),
        Err(Error::Unavailable(WSent::No)),
        "the row is held unsent for want of the holder's assertion, not refused at the route"
    );
    assert!(g.wire().seen.is_empty(), "nothing left the host");
    assert_eq!(
        cred_last(&g),
        Decision::Held,
        "a holder with nothing to give holds the row unsent"
    );
    g.end();
}

#[test]
fn a_taken_row_goes_under_the_token_an_earlier_row_took() {
    // The clock is read once: the calendar text of the answer and the
    // end the law asserts are made from one and the same second, or a
    // second passing between two reads fails the law of its own accord.
    let at = now();
    let mut g = cred_gate(None);
    g.begin(
        cred_call(vec![
            cred_route("POST", "/login/oauth/access_token", Some(1024)),
            cred_route("GET", "/user", None),
        ]),
        soon(),
        None,
    )
    .expect("the call begins");
    g.arm_credential(cred_values());
    let exchange_answer = format!(
        "{{\"access_token\":\"{EXCHANGE_TOKEN}\",\"expires_at\":\"{}\"}}",
        tehas_ports::events::rfc3339::text(At::new(at + 3600)).expect("the calendar text")
    );
    g.wire_mut()
        .script
        .push_back(Ok(ok(exchange_answer.as_bytes())));
    let mut exchange = get("/login/oauth/access_token", &[]);
    exchange.method = s("POST");
    g.request(exchange).expect("the exchange leaves");
    assert_eq!(
        g.wire().seen[0].body.as_deref().expect("the filled body"),
        format!("{{\"code\":\"{CODE}\"}}").as_bytes(),
        "the code of the call fills the row's body, the component never holds it"
    );
    let taken = g.credential_taken().expect("the call took");
    assert_eq!(
        taken
            .secret(tehas_adapter_api::credential::row::TOKEN)
            .map(|s| s.expose()),
        Some(EXCHANGE_TOKEN),
        "the row took its token as a secret"
    );
    assert_eq!(
        tehas_adapter_api::credential::row::until(taken),
        Some(At::new(at + 3600)),
        "the row proved its end as the calendar text, the reader reads the seconds back"
    );
    g.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"login":"tehas-person","id":77}"#)));
    g.request(get("/user", &[]))
        .expect("the person read leaves");
    assert_eq!(
        g.wire().seen[1].credential.as_deref(),
        Some(EXCHANGE_TOKEN),
        "the row of class taken goes under the token its call took, with the end the row proved read back from its calendar text"
    );
    g.end();
}

#[test]
fn a_taken_row_before_the_row_that_takes_is_held_unsent() {
    let mut g = cred_gate(None);
    g.begin(
        cred_call(vec![
            cred_route("POST", "/login/oauth/access_token", Some(1024)),
            cred_route("GET", "/user", None),
        ]),
        soon(),
        None,
    )
    .expect("the call begins");
    g.arm_credential(cred_values());
    assert!(
        g.request(get("/user", &[])).is_err(),
        "a row that goes under a token nothing took cannot go"
    );
    assert!(g.wire().seen.is_empty(), "nothing left unsent");
    assert_eq!(cred_last(&g), Decision::Held);
    g.end();
}

// The token rows of an origin of no credential (tehas-app/tehas-factory
// #5515): an origin the grant gives no credential to carries the
// factory's token on one request alone, the one an exact row of the
// entry names and says factory for.

/// The laws' origin of no credential: the supplier's page host, where
/// most of what it serves must never see a token.
const PAGES: &str = "pages";
const PAGES_URL: &str = "https://pages.example.net";

/// One exact row of the laws' reach on the origin of no credential: a
/// plain GET of `path`, under the credential `credential`, answering
/// the port methods `methods`. With `board` it names the two-place
/// thread path of the laws; without, the authored thread path.
fn v_row(
    path: &str,
    credential: tehas_ports::Class,
    methods: &[&str],
    board: bool,
) -> tehas_ports::Exact {
    // The kind words are the words of the route's own types: the arm
    // asks the row's variables to be the route's, kind and source
    // (tehas-app/tehas-factory#5515), so the standing row of these
    // laws must read as the table reads.
    let var = |ty: &str| tehas_ports::Var {
        ty: ty.to_string(),
        source: tehas_ports::Source::Adapter,
        after: None,
    };
    let mut vars: std::collections::BTreeMap<String, tehas_ports::Var> =
        std::collections::BTreeMap::new();
    if board {
        vars.insert(s("board"), var("label"));
    }
    vars.insert(s("id"), var("bigid"));
    tehas_ports::Exact {
        origin: s(PAGES),
        method: s("GET"),
        path: s(path),
        vars,
        keys: std::collections::BTreeMap::new(),
        body: None,
        credential,
        search: None,
        methods: methods.iter().map(|m| s(m)).collect(),
        at: None,
        answer: None,
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

/// The reach of the token-row laws: the two thread paths of the origin
/// of no credential, one its row of the factory word, one its plain
/// neighbour, and the authored thread shape the edit rule reads.
fn vetted_reach() -> tehas_ports::Reach {
    use tehas_ports::Class;
    tehas_ports::Reach {
        // The grant names between one and four roots: the laws' rows
        // ride the origin of no credential, so the one root stands on
        // the credentialed origin, where no request of these laws
        // travels and no row of theirs can hide under it.
        roots: vec![tehas_ports::Root {
            origin: s("api"),
            path: s("/boards/{owner}/{repo}"),
            barred: vec![],
        }],
        locators: vec![],
        exact: vec![
            v_row(
                "/boards/{board}/threads/{id}",
                Class::Factory,
                &["files.read"],
                true,
            ),
            v_row(
                "/boards/{board}/plain/{id}",
                Class::None,
                &["files.read"],
                true,
            ),
            v_row(
                "/boards/threads/{id}",
                Class::Factory,
                &["blueprint-writes.edit_comment"],
                false,
            ),
        ],
        // The edit of the authored thread is a chosen write: the one
        // place of these laws whose path the adapter's word fills, and
        // the reach names it as such.
        chosen: vec![tehas_ports::Chosen {
            method: s("PATCH"),
            path: s("/boards/threads/{id}"),
            carried: None,
        }],
        persisted: None,
        search: None,
        authored: Some(tehas_ports::Authored {
            path: s("/boards/threads/{id}"),
            write: s("PATCH"),
            id: vec![s("id")],
            author: vec![s("user"), s("id")],
            kind: Some(vec![s("user"), s("type")]),
            own: Some(s("Bot")),
        }),
        answers: None,
        headers: Default::default(),
    }
}

/// The grant of the token-row laws: the credentialed api, and the
/// origin of no credential its rows ride.
fn vetted_grant() -> Grant {
    Grant::with_reach(
        vec![
            Origin::new(
                "api",
                "https://api.example.com",
                true,
                &["GET", "HEAD"],
                Body::None,
            )
            .expect("the origin is exact"),
            Origin::new(
                PAGES,
                PAGES_URL,
                false,
                &["GET", "PATCH"],
                Body::Bounded(1024),
            )
            .expect("the origin is exact"),
        ],
        &["X-Api-Version"],
        &["X-Request-Id"],
        vetted_reach(),
    )
    .expect("the grant is made")
}

/// A gate of the token-row laws, on the direct wire or an upstream's
/// with all that core sends beside the token.
fn vetted_gate_on(upstream: bool) -> Gate<FakeWire, FakeKeys> {
    let mut keys = FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew);
    if upstream {
        let at: IpAddr = "192.0.2.7".parse().expect("an address");
        keys.stamp = Stamp {
            request: Some([7; 16]),
            port: None,
            scope: Some(tehas_ports::Scope::Full),
            resolved: vec![(s("pages.example.net"), vec![at])],
        };
    }
    Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        vetted_grant(),
        Limits::default(),
        FakeWire {
            upstream,
            ..FakeWire::default()
        },
        keys,
    )
}

fn vetted_gate() -> Gate<FakeWire, FakeKeys> {
    vetted_gate_on(false)
}

fn v_call(routes: Vec<Route>) -> Call {
    Call {
        method: s("files.read"),
        credential: Credential::Factory,
        routes,
        writes: 0,
    }
}

/// The thread path of the laws as a route of `origin`, with `query` as
/// its keys where one law needs them.
fn thread_route(origin: &str, query: Vec<(String, Type)>) -> Route {
    Route {
        origin: s(origin),
        method: s("GET"),
        path: s("/boards/{board}/threads/{id}"),
        vars: vec![
            (s("board"), Var::Adapter(Type::Label)),
            (s("id"), Var::Adapter(Type::BigId)),
        ],
        query,
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    }
}

fn plain_route() -> Route {
    Route {
        path: s("/boards/{board}/plain/{id}"),
        ..thread_route(PAGES, vec![])
    }
}

/// The thread path spelled out whole: the shape of the row, built by no
/// template.
fn literal_route() -> Route {
    Route {
        path: s("/boards/other/threads/9"),
        vars: vec![],
        ..thread_route(PAGES, vec![])
    }
}

fn sheet_route() -> Route {
    Route {
        path: s("/sheets/{sheet}"),
        vars: vec![(s("sheet"), Var::Adapter(Type::Label))],
        ..thread_route(PAGES, vec![])
    }
}

fn thread_patch_route() -> Route {
    Route {
        origin: s(PAGES),
        method: s("PATCH"),
        path: s("/boards/threads/{id}"),
        vars: vec![(s("id"), Var::Adapter(Type::BigId))],
        query: vec![],
        body: Some(1024),
        write: true,
        idempotent: false,
        persisted: None,
    }
}

/// The GET of the authored one-place path: the read the author rule
/// reads its answer by, and the row of the arm that carries the token.
fn thread_get_route() -> Route {
    Route {
        path: s("/boards/threads/{id}"),
        vars: vec![(s("id"), Var::Adapter(Type::BigId))],
        ..thread_route(PAGES, vec![])
    }
}

/// A GET of the authored one-place thread path on `origin`, the id `9`:
/// the read whose answer names the author.
fn thread_one(origin: &str) -> Outbound {
    Outbound {
        origin: s(origin),
        method: s("GET"),
        path: s("/boards/threads/{id}"),
        args: vec![(s("id"), s("9"))],
        query: vec![],
        headers: vec![],
        body: None,
    }
}

/// A GET of the laws' thread path on `origin`: board `other`, id `9`.
fn thread(origin: &str) -> Outbound {
    Outbound {
        origin: s(origin),
        method: s("GET"),
        path: s("/boards/{board}/threads/{id}"),
        args: vec![(s("board"), s("other")), (s("id"), s("9"))],
        query: vec![],
        headers: vec![],
        body: None,
    }
}

/// The laws' thread id.
fn thread_id() -> &'static str {
    "9"
}

#[test]
fn an_exact_factory_row_sends_the_token_on_an_origin_of_no_credential() {
    let mut g = vetted_gate();
    g.begin(v_call(vec![thread_route(PAGES, vec![])]), soon(), None)
        .expect("the call begins");
    g.request(thread(PAGES)).expect("the row's request goes");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].url, format!("{PAGES_URL}/boards/other/threads/9"));
    assert_eq!(
        seen[0].credential.as_deref(),
        Some(FACTORY),
        "the row says factory, so the hop carries the token"
    );
    assert_eq!(seen[0].class, Credential::Factory);
    assert_eq!(g.keys_asked(), 1);
}

#[test]
fn a_row_speaks_for_its_own_path_and_every_neighbour_goes_bare() {
    let mut g = vetted_gate();
    g.begin(
        v_call(vec![
            thread_route(PAGES, vec![]),
            plain_route(),
            sheet_route(),
        ]),
        soon(),
        None,
    )
    .expect("the call begins");
    g.request(thread(PAGES)).unwrap();
    let mut plain = thread(PAGES);
    plain.path = s("/boards/{board}/plain/{id}");
    g.request(plain.clone()).unwrap();
    let mut sheet = thread(PAGES);
    sheet.path = s("/sheets/{sheet}");
    sheet.args = vec![(s("sheet"), s("first"))];
    g.request(sheet).unwrap();
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[0].credential.as_deref(), Some(FACTORY));
    assert_eq!(
        seen[1].credential, None,
        "the neighbour of another word rides bare"
    );
    assert_eq!(
        seen[2].credential, None,
        "every other request of the origin rides bare"
    );
    assert_eq!(g.keys_asked(), 1, "one mint, for the row's hop alone");
}

/// The row speaks for its variables as well as its template: a row
/// that stands on the route's path with a variable of another kind is
/// no row of the route, and its origin rides bare with no mint spent.
#[test]
fn a_row_of_another_kind_than_the_route_ride_bare() {
    let mut reach = vetted_reach();
    reach.exact[0].vars.insert(
        s("board"),
        tehas_ports::Var {
            ty: s("sha"),
            source: tehas_ports::Source::Adapter,
            after: None,
        },
    );
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        Grant::with_reach(
            vetted_grant_origins(),
            &["X-Api-Version"],
            &["X-Request-Id"],
            reach,
        )
        .expect("the grant is made"),
        Limits::default(),
        FakeWire::default(),
        FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew),
    );
    g.begin(v_call(vec![thread_route(PAGES, vec![])]), soon(), None)
        .expect("the call begins");
    g.request(thread(PAGES)).expect("the request goes");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].credential, None,
        "the row's board is no board of the route"
    );
    assert_eq!(
        g.keys_asked(),
        0,
        "no mint for a row that is not the route's"
    );
}

/// The source of a variable speaks too: a row whose variable the host
/// fills from an intent the route does not name is no row of the
/// route, and the origin rides bare.
#[test]
fn a_row_of_another_source_than_the_route_ride_bare() {
    let mut reach = vetted_reach();
    reach.exact[0].vars.insert(
        s("board"),
        tehas_ports::Var {
            ty: s("label"),
            source: tehas_ports::Source::Intent,
            after: None,
        },
    );
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        Grant::with_reach(
            vetted_grant_origins(),
            &["X-Api-Version"],
            &["X-Request-Id"],
            reach,
        )
        .expect("the grant is made"),
        Limits::default(),
        FakeWire::default(),
        FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew),
    );
    g.begin(v_call(vec![thread_route(PAGES, vec![])]), soon(), None)
        .expect("the call begins");
    g.request(thread(PAGES)).expect("the request goes");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].credential, None,
        "the row's board is filled by another hand than the route's"
    );
    assert_eq!(
        g.keys_asked(),
        0,
        "no mint for a row that is not the route's"
    );
}

#[test]
fn a_redirect_back_to_the_row_hops_bare() {
    // The redirect comes back to the very origin of the first hop: the
    // arm may not lean on that sameness, only on the hop count. The
    // row's own route names the filled path the redirect arrives by,
    // so the call carries the row's route alone: the riding hop needs
    // no twin beside it (a twin with no variables would keep the token
    // home, which its own law says).
    let mut g = vetted_gate();
    g.begin(v_call(vec![thread_route(PAGES, vec![])]), soon(), None)
        .expect("the call begins");
    g.wire_mut()
        .script
        .extend([redirect_to("/boards/other/threads/9"), Ok(ok(b"page"))]);
    g.request(thread(PAGES)).unwrap();
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].credential.as_deref(), Some(FACTORY));
    assert_eq!(
        seen[1].credential, None,
        "a redirect never carries the token, also back to the same origin"
    );
    assert_eq!(seen[1].class, Credential::None);
}

#[test]
fn a_redirect_from_a_credentialed_origin_onto_the_row_hops_bare() {
    let mut g = vetted_gate();
    g.begin(
        v_call(vec![thread_route("api", vec![]), literal_route()]),
        soon(),
        None,
    )
    .expect("the call begins");
    g.wire_mut().script.extend([
        redirect_to(&format!("{PAGES_URL}/boards/other/threads/9")),
        Ok(ok(b"page")),
    ]);
    g.request(thread("api")).unwrap();
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].credential.as_deref(), Some(FACTORY));
    assert_eq!(seen[1].credential, None, "the credential stays home");
}

#[test]
fn a_plain_path_of_the_rows_shape_built_by_no_template_goes_bare() {
    // The row is found by the template the component spoke, never by a
    // built URL: a request that spells the row's shape as a plain path
    // stands on no row and rides bare.
    let mut g = vetted_gate();
    g.begin(v_call(vec![literal_route()]), soon(), None)
        .expect("the call begins");
    let mut spelled = thread(PAGES);
    spelled.path = s("/boards/other/threads/9");
    spelled.args = vec![];
    g.request(spelled).expect("the literal route answers");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].credential, None, "no template, no row, no token");
    assert_eq!(g.keys_asked(), 0);
}

/// The token of the factory answers the factory's own call alone: the
/// same row sends no token to a call the host bared for a stranger,
/// and none to a person's call, which rides their own token alone.
#[test]
fn a_bared_call_and_a_persons_call_ride_the_vetted_row_bare() {
    for (word, class, person) in [
        ("stranger's", Credential::None, None),
        ("person's", Credential::Person, Some(token(PERSON, 3600))),
    ] {
        let mut g = vetted_gate();
        let call = Call {
            credential: class,
            ..v_call(vec![thread_route(PAGES, vec![])])
        };
        g.begin(call, soon(), person)
            .unwrap_or_else(|e| panic!("the {word} call begins: {e:?}"));
        g.request(thread(PAGES))
            .unwrap_or_else(|e| panic!("the {word} read sends: {e:?}"));
        let seen = &g.wire().seen;
        assert_eq!(seen.len(), 1, "the {word} read leaves the gate");
        assert_eq!(
            seen[0].class,
            Credential::None,
            "the {word} hop is no factory hop"
        );
        assert_eq!(seen[0].credential, None, "no token rides a {word} call");
        assert_eq!(g.keys_asked(), 0, "no key is asked for a {word} call");
    }
}

#[test]
fn a_query_added_by_the_component_carries_no_token() {
    let mut g = vetted_gate();
    g.begin(
        v_call(vec![thread_route(PAGES, vec![(s("page"), Type::Number)])]),
        soon(),
        None,
    )
    .expect("the call begins");
    let mut asked = thread(PAGES);
    asked.query = vec![(s("page"), s("1"))];
    g.request(asked).expect("the route takes the key");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].credential, None,
        "a GET alone of no query rides the row"
    );
    assert_eq!(g.keys_asked(), 0);
}

#[test]
fn an_answer_repeating_the_vetted_token_is_refused_after_the_send() {
    let mut g = vetted_gate();
    g.begin(v_call(vec![thread_route(PAGES, vec![])]), soon(), None)
        .expect("the call begins");
    g.wire_mut()
        .script
        .push_back(Ok(ok(format!("{{\"page\":\"{FACTORY}\"}}").as_bytes())));
    assert_eq!(after_send(g.request(thread(PAGES))), Rule::Secret);
    assert_eq!(g.wire().seen[0].credential.as_deref(), Some(FACTORY));
}

#[test]
fn a_vetted_read_of_an_authored_thread_counts_among_the_credentialed_hops() {
    // One run of the edit call on a reach where the authored row wears
    // the credential `word`: it returns the gate after the read, with
    // the author line asked for its write.
    let run = |word: tehas_ports::Class| {
        let mut reach = vetted_reach();
        reach.exact[2].credential = word;
        let mut g = Gate::new(
            "adapter",
            "tehas-tehas",
            None,
            Grant::with_reach(
                vetted_grant_origins(),
                &["X-Api-Version"],
                &["X-Request-Id"],
                reach,
            )
            .expect("the grant is made"),
            Limits::default(),
            FakeWire::default(),
            FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew),
        );
        g.begin(
            Call {
                method: s("blueprint-writes.edit_comment"),
                credential: Credential::Factory,
                routes: vec![thread_get_route(), thread_patch_route()],
                writes: 1,
            },
            soon(),
            None,
        )
        .expect("the edit call begins");
        g.edits(Some(thread_id()), Some(bot()));
        g.wire_mut()
            .script
            .push_back(Ok(ok(&author_body(9, BOT_ID, "Bot"))));
        g
    };
    let edit_ask = || Outbound {
        origin: s(PAGES),
        method: s("PATCH"),
        path: s("/boards/threads/{id}"),
        args: vec![(s("id"), s(thread_id()))],
        query: vec![],
        headers: vec![(s("Content-Type"), s("application/json"))],
        body: Some(b"{}".to_vec()),
    };
    // The read that carried the token: the author line counts it as the
    // other credentialed hops count, and the write of the authored
    // thread goes.
    let mut g = run(tehas_ports::Class::Factory);
    g.request(thread_one(PAGES))
        .expect("the row's read goes under the token");
    assert_eq!(g.wire().seen[0].credential.as_deref(), Some(FACTORY));
    g.request(edit_ask())
        .expect("the credentialed read counts among the credentialed hops");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].method, "PATCH");
    assert_eq!(seen[1].credential, None, "the write itself rides bare");

    // The same read of no token, on a reach whose row says none: the
    // author line finds no credentialed hop, and the write is refused
    // with nothing but the read sent.
    let mut g = run(tehas_ports::Class::None);
    g.request(thread_one(PAGES)).expect("the bare read goes");
    assert_eq!(g.wire().seen[0].credential, None);
    assert_eq!(refused(g.request(edit_ask())), Rule::Route);
    assert_eq!(g.wire().seen.len(), 1, "only the read left the host");
}

#[test]
fn through_the_upstream_the_row_travels_as_a_class_and_no_token_is_asked() {
    let mut g = vetted_gate_on(true);
    g.begin(
        v_call(vec![thread_route(PAGES, vec![]), plain_route()]),
        soon(),
        None,
    )
    .expect("the call begins");
    g.request(thread(PAGES)).unwrap();
    let mut plain = thread(PAGES);
    plain.path = s("/boards/{board}/plain/{id}");
    g.request(plain).unwrap();
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 2);
    assert_eq!(
        seen[0].class,
        Credential::Factory,
        "the class travels; the upstream decides by its own row"
    );
    assert_eq!(
        seen[0].credential, None,
        "through an upstream the gate asks no token for the class"
    );
    assert_eq!(seen[1].class, Credential::None);
    assert_eq!(g.keys_asked(), 0, "no mint goes out on the upstream wire");

    // The direct wire of the same law still mints: the class alone is
    // never a token.
    let mut g = vetted_gate();
    g.begin(v_call(vec![thread_route(PAGES, vec![])]), soon(), None)
        .expect("the call begins");
    g.request(thread(PAGES)).unwrap();
    assert_eq!(g.wire().seen[0].credential.as_deref(), Some(FACTORY));
    assert_eq!(g.keys_asked(), 1);
}

#[test]
fn the_keys_are_asked_once_for_the_row_and_never_for_a_bare_hop() {
    let mut g = vetted_gate();
    g.begin(
        v_call(vec![
            thread_route(PAGES, vec![]),
            plain_route(),
            sheet_route(),
        ]),
        soon(),
        None,
    )
    .expect("the call begins");
    g.request(thread(PAGES)).unwrap();
    // The row's own path riding bare is the twin route's door and
    // stands under its own law
    // a_second_route_naming_the_row_path_with_no_variable_keeps_the_token_home;
    // a twin of the call would bend this law's row hop bare too.
    for (path, args) in [
        (
            "/boards/{board}/plain/{id}",
            vec![(s("board"), s("other")), (s("id"), s("9"))],
        ),
        ("/sheets/{sheet}", vec![(s("sheet"), s("first"))]),
    ] {
        let mut bare = thread(PAGES);
        bare.path = s(path);
        bare.args = args;
        g.request(bare).unwrap();
    }
    assert_eq!(g.wire().seen.len(), 3);
    assert_eq!(
        g.keys_asked(),
        1,
        "the tokens asked for: one, for the row's hop"
    );
}

/// The closed side of the row pairing: a call that carries a second
/// route naming the same path with no variable cannot tell the gate
/// which route it asked by, and the row's braces are not that route's,
/// so the arm reads every route that names the path and the call asks
/// no mint. The published table of the plugin spells no braceless twin
/// beside any of its rows (tehas-app/tehas-plugin-github@v2.0.0-alpha.11),
/// so this closes a door and bends no road
/// (tehas-app/tehas-factory#5515).
#[test]
fn a_second_route_naming_the_row_path_with_no_variable_keeps_the_token_home() {
    let mut g = vetted_gate();
    g.begin(
        v_call(vec![thread_route(PAGES, vec![]), literal_route()]),
        soon(),
        None,
    )
    .expect("the call begins");
    g.request(thread(PAGES)).unwrap();
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(
        seen[0].credential, None,
        "the twin route keeps the row's hop bare"
    );
    assert_eq!(
        g.keys_asked(),
        0,
        "no mint for a call whose routes cannot all be the row's"
    );
}

/// The arm reads the row's list of port methods as a word of its own:
/// the row of the path speaks for the calls it names and for no other,
/// so a call of the very same shape of path whose port method the row
/// leaves unnamed — of the same origin, GET, no keys, no body — still
/// rides bare. The check for the naming is the gate's, not the
/// component's: the component could spell any call under the path.
#[test]
fn the_row_carries_only_the_port_method_it_names() {
    let mut g = vetted_gate();
    let mut call = v_call(vec![thread_route(PAGES, vec![])]);
    call.method = s("files.list");
    g.begin(call, soon(), None).expect("the call begins");
    g.request(thread(PAGES))
        .expect("the un-named call's request goes");
    assert_eq!(g.wire().seen.len(), 1);
    assert_eq!(
        g.wire().seen[0].credential,
        None,
        "the row names files.read alone: a call it leaves unnamed rides bare"
    );
    assert_eq!(
        g.keys_asked(),
        0,
        "no mint goes out for a call outside the row's naming"
    );
}

/// A call of a credentials method in flight stands above the token
/// row: even where the row of an origin of no credential names its
/// method and says the factory's word, no token rides this arm for it.
/// Its rows are decided by its own call, above, and the hop that
/// leaves goes bare of the factory's token.
#[test]
fn a_credentials_call_in_flight_takes_nothing_from_the_token_row() {
    let mut reach = vetted_reach();
    // The place of this law is one plain path of the origin of no
    // credential, of no variable. Two rows stand at it: the standing
    // row of the credential ports, the call's own row decided by its
    // call above, and the token row of the arm, naming the call's
    // method and saying the factory's word. A credentials call sends
    // its rows by that call alone, so the standing row is the door
    // this hop leaves by, and the arm may only be asked the question
    // the line below answers: a call of its own in flight is above it.
    let plain = |methods: &[&str], answer: Option<tehas_ports::reach::Answer>| tehas_ports::Exact {
        origin: s(PAGES),
        method: s("GET"),
        path: s("/boards/standing"),
        vars: std::collections::BTreeMap::new(),
        keys: std::collections::BTreeMap::new(),
        body: None,
        credential: tehas_ports::Class::Factory,
        search: None,
        methods: methods.iter().map(|m| s(m)).collect(),
        at: None,
        answer,
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    };
    reach.exact.push(plain(
        &["identity.standing"],
        Some(tehas_ports::reach::Answer {
            take: [
                ("login", vec!["login"]),
                ("level", vec!["level"]),
                ("account-id", vec!["id"]),
                ("account-login", vec!["login"]),
            ]
            .into_iter()
            .map(|(w, p)| {
                (
                    w.to_string(),
                    p.into_iter()
                        .map(|m| tehas_ports::reach::Member::Word(m.to_string()))
                        .collect(),
                )
            })
            .collect(),
            equal: Default::default(),
            standings: Default::default(),
            show: None,
        }),
    ));
    reach
        .exact
        .push(plain(&["blueprint-writes.edit_comment"], None));
    let keys = FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew);
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        Grant::with_reach(
            vetted_grant_origins(),
            &["X-Api-Version"],
            &["X-Request-Id"],
            reach,
        )
        .expect("the grant is made"),
        Limits::default(),
        FakeWire::default(),
        keys,
    );
    g.begin(
        Call {
            method: s("blueprint-writes.edit_comment"),
            credential: Credential::Factory,
            routes: vec![Route {
                origin: s(PAGES),
                method: s("GET"),
                path: s("/boards/standing"),
                vars: vec![],
                query: vec![],
                body: None,
                write: false,
                idempotent: true,
                persisted: None,
            }],
            writes: 0,
        },
        soon(),
        None,
    )
    .expect("the credentials call begins");
    g.arm_credential(cred_values());
    g.request(Outbound {
        origin: s(PAGES),
        method: s("GET"),
        path: s("/boards/standing"),
        args: vec![],
        query: vec![],
        headers: vec![],
        body: None,
    })
    .expect("the place has a row that names the call's method");
    assert_eq!(
        g.keys_asked(),
        0,
        "the token row asks no key for a credentials call in flight"
    );
    let seen = g.wire().seen.first().expect("the hop left");
    assert!(
        seen.credential.is_none(),
        "the hop went bare of the factory's token: {:?}",
        seen.credential
    );
}

fn vetted_grant_origins() -> Vec<Origin> {
    vec![
        Origin::new(
            "api",
            "https://api.example.com",
            true,
            &["GET", "HEAD"],
            Body::None,
        )
        .expect("the origin is exact"),
        Origin::new(
            PAGES,
            PAGES_URL,
            false,
            &["GET", "PATCH"],
            Body::Bounded(1024),
        )
        .expect("the origin is exact"),
    ]
}

#[test]
fn an_answer_that_proves_nothing_leaves_the_whole_call_unread() {
    for body in [
        // A token with a space in it is no token.
        format!(
            "{{\"access_token\":\"no token at all\",\"expires_at\":\"{}\"}}",
            expires_in_an_hour()
        ),
        // An end past the day ahead is no end.
        format!(
            "{{\"access_token\":\"{EXCHANGE_TOKEN}\",\"expires_at\":\"{}\"}}",
            tehas_ports::events::rfc3339::text(At::new(now() + 90_000)).expect("text")
        ),
    ] {
        let mut g = cred_gate(None);
        g.begin(
            cred_call(vec![cred_route(
                "POST",
                "/login/oauth/access_token",
                Some(1024),
            )]),
            soon(),
            None,
        )
        .expect("the call begins");
        g.arm_credential(cred_values());
        g.wire_mut().script.push_back(Ok(ok(body.as_bytes())));
        let mut exchange = get("/login/oauth/access_token", &[]);
        exchange.method = s("POST");
        assert!(
            matches!(
                g.request(exchange),
                Err(Error::RefusedAfterSend(Rule::Body))
            ),
            "the row refuses the whole answer: {body}"
        );
        assert!(
            g.credential_unread(),
            "an answer that proved nothing is read as one the host cannot read whole, never as empty"
        );
    }
}

// The store's signed download address (tehas-app/tehas-factory#5526):
// a redirect from a release download answers with an address whose
// query carries a signature and some fifteen more values, of names the
// table lists none of. The laws hold the one case a hop may carry
// keys its route does not list, and the holds of that hop.

/// The store's path, as measured on a public release.
const STORE_PATH: &str = "/github-production-release-asset/123456/7890";

/// The store's answer as measured, with made up values: the signature
/// beside the session words, of names no route lists.
const SIGNED_PAIRS: [(&str, &str); 4] = [
    ("sp", "1734516000"),
    ("sig", "a1b2c3d4e5f60718293a4b5c6d7e8f90"),
    ("se", "1734519600"),
    ("jwt", "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9"),
];

/// The store's whole address on its origin, with these query pairs.
fn signed_location(pairs: &[(&str, &str)]) -> String {
    let q: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("https://objects.example.net{STORE_PATH}?{}", q.join("&"))
}

/// The store's answer address with these query pairs, at a path written
/// as the server wrote it: the dash plain, or the dash percent-written.
fn signed_at(path: &str, pairs: &[(&str, &str)]) -> String {
    let q: Vec<String> = pairs.iter().map(|(k, v)| format!("{k}={v}")).collect();
    format!("https://objects.example.net{path}?{}", q.join("&"))
}

/// The store's download route: a read of the asset path, no key listed,
/// as the published table holds it.
fn store_route(origin: &str, query: Vec<(String, Type)>) -> Route {
    Route {
        origin: s(origin),
        method: s("GET"),
        path: s("/github-production-release-asset/{no}/{id}"),
        vars: vec![
            (s("no"), Var::Adapter(Type::BigId)),
            (s("id"), Var::Adapter(Type::BigId)),
        ],
        query,
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    }
}

/// The download call of these laws, as the table has it: of the
/// factory credential, the asset read of the api beside the store
/// route of no key listed.
fn downloads() -> Call {
    call(
        Credential::Factory,
        vec![asset_route("api"), store_route("objects", vec![])],
        0,
    )
}

/// The store download as the component asks it, with a query of its own.
fn store_get(query: Vec<(String, String)>) -> Outbound {
    let mut r = get(
        "/github-production-release-asset/{no}/{id}",
        &[("no", "123456"), ("id", "7890")],
    );
    r.origin = s("objects");
    r.query = query;
    r
}

/// A sink call after the store: the asset read goes out, the store
/// answer comes at the location, and the file follows.
fn sink_follow(g: &mut Gate<FakeWire, FakeKeys>, location: &str) -> Result<Answer, Error> {
    g.wire_mut().script.push_back(redirect_to(location));
    g.wire_mut().script.push_back(Ok(ok(b"file")));
    let mut have = Vec::new();
    g.request_sink(asset("api"), 1 << 20, &mut have)
}

/// A row of the store's place, of the given credential word.
fn p_row(path: &str, credential: tehas_ports::Class) -> tehas_ports::Exact {
    let var = || tehas_ports::Var {
        ty: s("number"),
        source: tehas_ports::Source::Adapter,
        after: None,
    };
    let mut vars = std::collections::BTreeMap::new();
    vars.insert(s("no"), var());
    vars.insert(s("id"), var());
    tehas_ports::Exact {
        origin: s("objects"),
        method: s("GET"),
        path: s(path),
        vars,
        keys: std::collections::BTreeMap::new(),
        body: None,
        credential,
        search: None,
        methods: vec![s("releases.download")],
        at: None,
        answer: None,
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    }
}

/// The grant of these laws with one row standing at the store's place.
fn place_gate(row: tehas_ports::Exact) -> Gate<FakeWire, FakeKeys> {
    let mut reach = reach();
    reach.exact.push(row);
    Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        Grant::with_reach(
            vec![
                Origin::new(
                    "api",
                    "https://api.example.com",
                    true,
                    &["GET", "HEAD", "POST", "PATCH"],
                    Body::Bounded(4096),
                )
                .expect("the origin is exact"),
                Origin::new(
                    "uploads",
                    "https://uploads.example.com",
                    true,
                    &["GET"],
                    Body::None,
                )
                .expect("the origin is exact"),
                Origin::new(
                    "objects",
                    "https://objects.example.net",
                    false,
                    &["GET"],
                    Body::None,
                )
                .expect("the origin is exact"),
            ],
            &["X-Api-Version"],
            &["X-Request-Id"],
            reach,
        )
        .expect("the grant is made"),
        Limits::default(),
        FakeWire::default(),
        FakeKeys::new(vec![token(FACTORY, 3600)], Limits::default().renew),
    )
}

#[test]
fn the_measured_signed_download_address_is_followed_to_its_end() {
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    let location = signed_location(&SIGNED_PAIRS);
    let a = sink_follow(&mut g, &location).expect("the store's answer is followed to its end");
    assert_eq!(a.status, 200, "the file answer came whole");
    assert_eq!(a.body, b"file");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 2, "the read and the store hop went out");
    assert_eq!(seen[0].url, "https://api.example.com/assets/9");
    assert_eq!(seen[1].url, location, "the query rode whole to its end");
    assert!(
        seen[1].url.contains("sp=") && seen[1].url.contains("jwt="),
        "all four keys"
    );
    assert_eq!(
        seen[0].credential.as_deref(),
        Some(FACTORY),
        "the download begins with the factory token"
    );
    assert!(
        seen[1].credential.is_none(),
        "the hop to the store carries none of it: {:?}",
        seen[1].credential
    );
    assert_eq!(g.keys_asked(), 1, "no key is asked for the hop");
    assert!(seen.iter().all(|s| s.method == "GET" && s.body.is_none()));
    assert_eq!(g.records().len(), 2, "one record a hop");
}

#[test]
fn a_first_request_of_the_stores_signed_query_is_refused_by_the_query_rule() {
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    let pairs: Vec<(String, String)> = SIGNED_PAIRS.iter().map(|(k, v)| (s(k), s(v))).collect();
    assert_eq!(refused(g.request(store_get(pairs))), Rule::Query);
    assert!(g.wire().seen.is_empty(), "nothing left for a written query");
}

#[test]
fn a_hop_on_to_an_origin_with_a_credential_takes_no_unlisted_query() {
    let routes = vec![
        asset_route("api"),
        store_route("objects", vec![]),
        store_route("uploads", vec![]),
    ];
    // The store's signed address, answered from the credentialed
    // uploads origin: the keys are refused.
    let to = signed_location(&SIGNED_PAIRS).replace("objects.example.net", "uploads.example.com");
    let mut g = gate();
    g.begin(call(Credential::Factory, routes.clone(), 0), soon(), None)
        .unwrap();
    assert_eq!(after_send(sink_follow(&mut g, &to)), Rule::Redirect);
    assert_eq!(g.wire().seen.len(), 1, "the hop never left");
    // The very same address of the origin of no credential is followed.
    let mut g = gate();
    g.begin(call(Credential::Factory, routes, 0), soon(), None)
        .unwrap();
    let a = sink_follow(&mut g, &signed_location(&SIGNED_PAIRS)).expect("the store hop goes");
    assert_eq!(a.status, 200);
}

#[test]
fn a_hop_to_the_store_without_a_route_of_the_call_is_refused() {
    // The store is followed only when the method of the call lists its
    // route: the hit is of the call's routes alone, and the plugin's
    // table brings the store path to the download method
    // (tehas-app/tehas-plugin-github#278).
    let mut g = gate();
    g.begin(
        call(Credential::Factory, vec![asset_route("api")], 0),
        soon(),
        None,
    )
    .unwrap();
    assert_eq!(
        after_send(sink_follow(&mut g, &signed_location(&SIGNED_PAIRS))),
        Rule::Redirect,
        "no route of the call names the store's path"
    );
    assert_eq!(g.wire().seen.len(), 1, "only the read went out");
}

#[test]
fn a_hop_that_is_no_sink_takes_no_unlisted_query() {
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    let location = signed_location(&SIGNED_PAIRS);
    g.wire_mut().script.push_back(redirect_to(&location));
    g.wire_mut().script.push_back(Ok(ok(b"file")));
    assert_eq!(
        after_send(g.request(asset("api"))),
        Rule::Redirect,
        "a call that is no sink follows no signed address"
    );
    assert_eq!(g.wire().seen.len(), 1, "only the read went out");
    assert_eq!(
        g.records()[0].status,
        Some(302),
        "the record says it went out"
    );
}

#[test]
fn a_hop_where_a_row_of_another_credential_word_stands_is_refused() {
    // The words whose rows the validator lets stand at this place: the
    // reach itself refuses a row of `app` or `taken` that holds an
    // adapter variable (H15), so those two words stand under the
    // reach's own law a_h15_row_of_taken_credential_is_in_credentials_methods_alone.
    for word in [tehas_ports::Class::Factory, tehas_ports::Class::Person] {
        let mut g = place_gate(p_row("/github-production-release-asset/{no}/{id}", word));
        g.begin(downloads(), soon(), None).unwrap();
        assert_eq!(
            after_send(sink_follow(&mut g, &signed_location(&SIGNED_PAIRS))),
            Rule::Redirect,
            "a row of the {word:?} word at the place refuses the unlisted keys"
        );
        assert_eq!(g.wire().seen.len(), 1);
    }
    // A row of none at the place, and a row of another word beside the
    // place, leave the hop carried.
    for row in [
        p_row(
            "/github-production-release-asset/{no}/{id}",
            tehas_ports::Class::None,
        ),
        p_row(
            "/github-production-release-asset/{no}/other",
            tehas_ports::Class::Person,
        ),
    ] {
        let mut g = place_gate(row);
        g.begin(downloads(), soon(), None).unwrap();
        let a = sink_follow(&mut g, &signed_location(&SIGNED_PAIRS)).expect("the hop is carried");
        assert_eq!(a.status, 200);
    }
}

/// The attachment read of the call: the published table's download row
/// path, at the store's origin, of no key listed.
fn attachment_route(origin: &str) -> Route {
    Route {
        origin: s(origin),
        method: s("GET"),
        path: s("/user-attachments/assets/{id}"),
        vars: vec![(s("id"), Var::Adapter(Type::BigId))],
        query: vec![],
        body: None,
        write: false,
        idempotent: true,
        persisted: None,
    }
}

/// The download call of the attachment law: the asset read of the api
/// beside the attachment read of the store origin, of no key listed.
fn attachment_downloads() -> Call {
    call(
        Credential::Factory,
        vec![asset_route("api"), attachment_route("objects")],
        0,
    )
}

#[test]
fn a_signed_hop_to_the_attachment_row_is_refused_whichever_way_the_dash_is_written() {
    // The carry fence compares the arriving path decoded, as the fill
    // rules read the very same hop: the row of a credential word at the
    // attachment place refuses the carried keys whether the server wrote
    // the dash plain or percent-written, and only the percent-written
    // answer tells the two readings apart (tehas-app/tehas-factory#5526).
    for written in ["/user%2Dattachments/assets/7", "/user-attachments/assets/7"] {
        let mut g = place_gate(p_row(
            "/user-attachments/assets/{id}",
            tehas_ports::Class::Person,
        ));
        g.begin(attachment_downloads(), soon(), None).unwrap();
        assert_eq!(
            after_send(sink_follow(&mut g, &signed_at(written, &SIGNED_PAIRS))),
            Rule::Redirect,
            "the row at the place refuses the hop written {written}"
        );
        assert_eq!(g.wire().seen.len(), 1, "only the read went out: {written}");
    }
    // With the row of none at the place the percent-written hop is
    // carried: the refusal above is the row's, not a rule of the path.
    let mut g = place_gate(p_row(
        "/user-attachments/assets/{id}",
        tehas_ports::Class::None,
    ));
    g.begin(attachment_downloads(), soon(), None).unwrap();
    let a = sink_follow(
        &mut g,
        &signed_at("/user%2Dattachments/assets/7", &SIGNED_PAIRS),
    )
    .expect("with no row of a word the written dash is carried whole");
    assert_eq!(a.status, 200, "the file came whole past the written dash");
    assert_eq!(g.wire().seen.len(), 2, "the read and the carried hop");
}

#[test]
fn a_signed_query_within_the_cap_is_carried() {
    let mut pairs: Vec<(&str, String)> =
        vec![("sp", s("1")), ("sig", "x".repeat(7000)), ("se", s("2"))];
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    let borrowed: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let a = sink_follow(&mut g, &signed_location(&borrowed)).expect("the cap holds the hop");
    assert_eq!(a.status, 200);
    pairs[1].1 = "x".repeat(8300);
    let borrowed: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    assert_eq!(
        after_send(sink_follow(&mut g, &signed_location(&borrowed))),
        Rule::Redirect,
        "past the cap of the hop the address is refused"
    );
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn a_signed_query_past_the_cap_is_refused() {
    let wide: Vec<(&str, String)> = vec![("sig", "y".repeat(3000)); 4];
    let borrowed: Vec<(&str, &str)> = wide.iter().map(|(k, v)| (*k, v.as_str())).collect();
    assert!(
        signed_location(&borrowed).len()
            > SIGNED_QUERY + "https://objects.example.net".len() + STORE_PATH.len() + 1,
        "the pairs pass the cap once encoded"
    );
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    assert_eq!(
        after_send(sink_follow(&mut g, &signed_location(&borrowed))),
        Rule::Redirect
    );
    assert_eq!(g.wire().seen.len(), 1, "the hop never left");
}

#[test]
fn a_hop_with_a_key_that_stands_twice_is_refused() {
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    let pairs = [("sp", "1"), ("sp", "2"), ("sig", "abc")];
    assert_eq!(
        after_send(sink_follow(&mut g, &signed_location(&pairs))),
        Rule::Redirect,
        "a key twice is no key once"
    );
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn a_hop_with_a_value_holding_a_control_character_is_refused() {
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    let pairs = [("sp", "1"), ("sig", "a%01b")];
    assert_eq!(
        after_send(sink_follow(&mut g, &signed_location(&pairs))),
        Rule::Redirect,
        "a control character of a value stays refused"
    );
    assert_eq!(g.wire().seen.len(), 1);
}

#[test]
fn a_listed_key_of_the_wrong_type_is_still_refused_on_a_hop() {
    let routes = vec![
        asset_route("api"),
        store_route("objects", vec![(s("page"), Type::Number)]),
    ];
    // The signed keys ride, but the one key the route lists keeps its
    // type: of the wrong one it is refused, of its own it passes.
    let wrong = [("page", "abc"), ("sp", "1"), ("sig", "abc")];
    let mut g = gate();
    g.begin(call(Credential::Factory, routes.clone(), 0), soon(), None)
        .unwrap();
    assert_eq!(
        after_send(sink_follow(&mut g, &signed_location(&wrong))),
        Rule::Redirect,
        "a listed key of the wrong type is refused as ever"
    );
    let right = [("page", "7"), ("sp", "1"), ("sig", "abc")];
    let mut g = gate();
    g.begin(call(Credential::Factory, routes, 0), soon(), None)
        .unwrap();
    let a =
        sink_follow(&mut g, &signed_location(&right)).expect("the listed key of its type rides");
    assert_eq!(a.status, 200);
}

#[test]
fn a_credentials_call_in_flight_takes_no_unlisted_query() {
    // A credentials call is led by its rows: a place that holds no row
    // naming the call's method sends nothing, and the gate holds the
    // first request unsent. The signed address never gets its turn to
    // be followed: the call is refused before the send, and no byte,
    // no token and no query leaves.
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    g.arm_credential(cred_values());
    assert_eq!(
        refused(sink_follow(&mut g, &signed_location(&SIGNED_PAIRS))),
        Rule::Route,
        "a credentials call of a place that holds no row of its method is refused before the send"
    );
    assert!(
        g.wire().seen.is_empty(),
        "nothing left the host: no token and no query"
    );
    assert_eq!(g.keys_asked(), 0, "no token was even asked");
}

#[test]
fn no_record_and_no_error_shows_a_signed_value() {
    let text: Vec<String> = SIGNED_PAIRS.iter().map(|(_, v)| s(v)).collect();
    // The followed hop: its records hold the keys' home and nothing of
    // the values.
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    sink_follow(&mut g, &signed_location(&SIGNED_PAIRS)).expect("the hop goes");
    let book = format!("{:?}", g.records());
    for value in &text {
        assert!(!book.contains(value), "a record shows the value {value}");
    }
    assert!(
        g.records().iter().all(|r| !r.path.contains('?')),
        "a record holds the path without its query"
    );
    // A refused hop: its error names the rule and never a value.
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    let pairs = [("sp", "1"), ("sp", "2"), ("sig", "deadbeef0123456789")];
    let err = sink_follow(&mut g, &signed_location(&pairs)).expect_err("the hop is refused");
    let shown = format!("{err:?}");
    assert!(
        !shown.contains("deadbeef0123456789"),
        "the error says the rule, not the value: {shown}"
    );
    let book = format!("{:?}", g.records());
    assert!(
        !book.contains("deadbeef0123456789"),
        "no record of it stands"
    );
}

#[test]
fn a_hop_on_from_the_store_proves_the_same_holds_again() {
    let on =
        "https://objects.example.net/github-production-release-asset/222/333?sig=secondone&sp=2";
    // The store's answer redirects on to a second address: its query
    // meets the very same holds, and a good one rides to the end.
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    g.wire_mut().script.extend([
        redirect_to(&signed_location(&SIGNED_PAIRS)),
        redirect_to(on),
        Ok(ok(b"file")),
    ]);
    let mut have = Vec::new();
    let a = g
        .request_sink(asset("api"), 1 << 20, &mut have)
        .expect("the second hop is followed too");
    assert_eq!(a.status, 200);
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 3, "the read, the store and the second address");
    assert!(
        seen[2].url.contains("sig=secondone"),
        "the second query rode"
    );
    // Past the cap on the second hop alone: refused there, the proof
    // that the holds are of every hop alike.
    let fat = format!("{on}&se={}", "z".repeat(8300));
    let mut g = gate();
    g.begin(downloads(), soon(), None).unwrap();
    g.wire_mut().script.extend([
        redirect_to(&signed_location(&SIGNED_PAIRS)),
        redirect_to(&fat),
        Ok(ok(b"file")),
    ]);
    let mut have = Vec::new();
    assert_eq!(
        after_send(g.request_sink(asset("api"), 1 << 20, &mut have)),
        Rule::Redirect,
        "the second hop proves the cap again"
    );
    assert_eq!(g.wire().seen.len(), 2, "the second address never left");
}

/// Condition four of the credential plan (tehas-app/tehas-factory#5533):
/// the bytes a credential call carries — the setup code, the tokens its
/// rows took, the holder's client words and its assertion — cross no
/// line the gate leaves behind. The made conversion and the sign-in
/// walk here run on the shipped rows, as the entry laws below run
/// them; then every record word, every byte the adapter is told of the
/// sending and every answer header is read for them. That half of the
/// wall stands green before any further cure, and is named so: the made
/// row is recorded by its template alone, and a row that takes a secret
/// is told to the adapter by its shown members alone — the token the
/// exchange took never enters the answer the component sees.
#[test]
fn no_record_no_told_line_and_no_outcome_carries_a_credential_byte() {
    const CLIENT_ID: &str = "cli-9f8e7d";
    const CLIENT_SECRET: &str = "cl13nt-s3cr3t";
    const KEY_BODY: &str = "bWFrZXNoaWZ0";
    // The made conversion on its shipped row, the code riding its path.
    let mut g = entry_gate(Some(APP_ASSERTION));
    g.begin_entry(
        cred_call_under(
            "credentials.app_made",
            vec![entry_route(
                "api",
                "POST",
                "/app-manifests/{code}/conversions",
                None,
            )],
        ),
        soon(),
    )
    .expect("the made conversion begins");
    let mut values = cred_values();
    values.client = Some(tehas_ports::reach::edge::Client {
        id: CLIENT_ID.to_string(),
        secret: Secret::new(CLIENT_SECRET),
    });
    g.arm_credential(values);
    g.wire_mut().script.push_back(Ok(ok(
        format!(
            "{{\"id\":500,\"slug\":\"tehas-new\",\"pem\":\"-----BEGIN RSA PRIVATE KEY-----\\n{KEY_BODY}\\n-----END RSA PRIVATE KEY-----\\n\",\"client_id\":\"{CLIENT_ID}\",\"client_secret\":\"{CLIENT_SECRET}\"}}"
        )
        .as_bytes(),
    )));
    let mut ask = get("/app-manifests/{code}/conversions", &[]);
    ask.method = s("POST");
    let made = g.request(ask).expect("the made row leaves");
    g.end();
    // The exchange on its shipped row, and the read that goes under the
    // token it took.
    let mut e = entry_gate(None);
    e.begin_entry(
        cred_call_under(
            "credentials.signed_in",
            vec![
                entry_route("web", "POST", "/login/oauth/access_token", Some(4096)),
                entry_route("api", "GET", "/user", None),
            ],
        ),
        soon(),
    )
    .expect("the sign-in begins");
    let mut person_values = cred_values();
    person_values.back = Some("https://tehas.app/callback".to_string());
    person_values.client = Some(tehas_ports::reach::edge::Client {
        id: CLIENT_ID.to_string(),
        secret: Secret::new(CLIENT_SECRET),
    });
    e.arm_credential(person_values);
    e.wire_mut().script.push_back(Ok(ok(format!(
        "{{\"access_token\":\"{EXCHANGE_TOKEN}\",\"expires_in\":3600,\"token_type\":\"bearer\"}}"
    )
    .as_bytes())));
    let mut exchange = get("/login/oauth/access_token", &[]);
    exchange.origin = s("web");
    exchange.method = s("POST");
    let took = e.request(exchange).expect("the exchange leaves");
    e.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"id":77,"login":"tehas-person","type":"User"}"#)));
    let person = e
        .request(get("/user", &[]))
        .expect("the person read leaves");
    e.end();
    // The witness: the bytes no line may carry.
    let secrets = [
        CODE,
        EXCHANGE_TOKEN,
        APP_ASSERTION,
        CLIENT_ID,
        CLIENT_SECRET,
        KEY_BODY,
    ];
    let told = |a: &Answer| -> String {
        let body = String::from_utf8_lossy(&a.body).into_owned();
        let heads = a
            .headers
            .iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("; ");
        format!("{} {heads} {body}", a.status)
    };
    let lines: Vec<String> = g
        .records()
        .iter()
        .chain(e.records())
        .map(|r| {
            format!(
                "{} {} {} {} {:?}",
                r.call, r.origin, r.method, r.path, r.decision
            )
        })
        .chain([told(&made), told(&took), told(&person)])
        .collect();
    // The lines are there to read: a law of nothing is no law.
    assert!(
        lines.len() >= 5,
        "the two walks left records and answers: {lines:?}"
    );
    for line in &lines {
        for secret in secrets {
            assert!(
                !line.contains(secret),
                "a credential byte stands in a line the gate leaves: {line}"
            );
        }
    }
}

/// The five credential calls' entry rows, as the vetted entry gives
/// them: the App read, the mint's read of the grant and write of the
/// token, the exchange and the person read, the group question, and the
/// made conversion. The rows are read from the vetted entry that
/// stands beside the checkout, the one the vetting tool wrote from the
/// pinned release: entry and release move or fall together, and no
/// made-up row stands anywhere (tehas-app/tehas-factory#5533). Each
/// law walks one call through the entry's own opening
/// ([`Gate::begin_entry`]) to the wire, where the request that leaves
/// is held to the row. The laws are therefore red in the branch until
/// the pin moves to the release whose rows these are, and green from
/// that move on.
/// The paths the standing read's entry rows speak, and the two rows of
/// the credential place beside them: named once for the laws that walk
/// on them (tehas-app/tehas-factory#5243).
const STANDING_ACCOUNT_PATH: &str = "/user/{id}";
const STANDING_PERMISSION_PATH: &str =
    "/repos/{owner}/{name}/collaborators/{account-login}/permission";
const INSTALLATION_PATH: &str = "/repos/{owner}/{name}/installation";
const TOKEN_PATH: &str = "/app/installations/{grant}/access_tokens";

fn entry_reach() -> tehas_ports::Reach {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../api/plugins-default");
    let bytes = std::fs::read(&here).expect("the vetted entry stands beside the crate");
    let all: serde_json::Value = serde_json::from_slice(&bytes).expect("the entry reads");
    let mut reach: tehas_ports::Reach =
        serde_json::from_value(all["entries"][0]["entry"]["reach"].clone())
            .expect("the entry's reach reads as the ports' reach");
    standing_pair_into(&mut reach);
    reach
}

/// The standing pair of the entry, as the standing read holds it
/// (tehas-app/tehas-factory#5243): the account row is armed by the host
/// with the caller's own argument and takes the login, and the
/// permission row stands beside it under the standing port method
/// alone, its closed table turning the level word and its answer
/// carrying the account id for the comparison.
fn standing_pair_into(reach: &mut tehas_ports::Reach) {
    use std::collections::BTreeMap;
    use tehas_ports::reach::{Answer, Member, StandingLevel};
    use tehas_ports::Source;
    let take = |pairs: &[(&str, &[&str])]| -> BTreeMap<String, Vec<Member>> {
        pairs
            .iter()
            .map(|(w, p)| {
                (
                    w.to_string(),
                    p.iter().map(|m| Member::Word(m.to_string())).collect(),
                )
            })
            .collect()
    };
    // The pair is the law's own, whole: whatever standing rows the
    // entry carries come out and the two the law walks on go in, so no
    // law reads against a row it did not write.
    reach.exact.retain(|r| !r.is_standing());
    let mut account_vars = BTreeMap::new();
    account_vars.insert(
        "id".to_string(),
        tehas_ports::Var {
            ty: "bigid".to_string(),
            source: Source::Argument,
            after: None,
        },
    );
    reach.exact.push(tehas_ports::Exact {
        origin: s("api"),
        method: s("GET"),
        path: s(STANDING_ACCOUNT_PATH),
        vars: account_vars,
        keys: BTreeMap::new(),
        body: None,
        credential: tehas_ports::Class::Factory,
        search: None,
        methods: vec![s("identity.standing")],
        at: None,
        answer: Some(Answer {
            take: take(&[("account-id", &["id"]), ("account-login", &["login"])]),
            equal: BTreeMap::new(),
            standings: BTreeMap::new(),
            show: None,
        }),
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    });
    let mut standings = BTreeMap::new();
    standings.insert("member".to_string(), StandingLevel::Read);
    standings.insert("admin".to_string(), StandingLevel::Admin);
    let mut vars = BTreeMap::new();
    for (name, ty, source) in [
        ("owner", "word", Source::Instance),
        ("name", "word", Source::Instance),
        ("account-login", "login", Source::Taken),
    ] {
        vars.insert(
            name.to_string(),
            tehas_ports::Var {
                ty: ty.to_string(),
                source,
                after: None,
            },
        );
    }
    reach.exact.push(tehas_ports::Exact {
        origin: s("api"),
        method: s("GET"),
        path: s(STANDING_PERMISSION_PATH),
        vars,
        keys: BTreeMap::new(),
        body: None,
        credential: tehas_ports::Class::Factory,
        search: None,
        methods: vec![s("identity.standing")],
        at: None,
        answer: Some(Answer {
            take: take(&[
                ("level", &["role"]),
                ("account-id", &["user", "id"]),
                ("account-login", &["user", "login"]),
            ]),
            equal: BTreeMap::new(),
            standings,
            show: None,
        }),
        app: None,
        grants: None,
        needs: None,
        pages: None,
        form: None,
    });
}

/// The permission row of that pair, read back off the reach the laws
/// walk on.
fn standing_permission(reach: &tehas_ports::Reach) -> tehas_ports::Exact {
    reach
        .exact
        .iter()
        .find(|r| r.is_standing() && r.path == STANDING_PERMISSION_PATH)
        .expect("the entry carries the permission row")
        .clone()
}

/// The gate of the entry's opening laws: the grant carries the api
/// origin and the web origin the shipped exchange row names, and the
/// holder's assertion stands where a law signs.
fn entry_gate(app: Option<&str>) -> Gate<FakeWire, CredKeys> {
    Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        Grant::with_reach(
            vec![
                Origin::new(
                    "api",
                    "https://api.example.com",
                    true,
                    &["GET", "POST"],
                    Body::Bounded(4096),
                )
                .expect("the api origin is exact"),
                Origin::new(
                    "web",
                    "https://github.example.com",
                    false,
                    &["POST"],
                    Body::Bounded(4096),
                )
                .expect("the web origin is exact"),
            ],
            &["X-Api-Version"],
            &["X-Request-Id"],
            entry_reach(),
        )
        .expect("the grant is made"),
        Limits::default(),
        FakeWire::default(),
        CredKeys {
            app: app.map(|a| token(a, 3600)),
            app_asks: 0,
        },
    )
}

/// One route of the entry's plan as the host makes it: the origin, the
/// verb and the bounds of the row, with the variables, the query and
/// the persisted document empty, for the host fills the row and the
/// gate holds it by the row itself (tehas-app/tehas-factory#5533).
fn entry_route(origin: &str, method: &str, path: &str, body: Option<u32>) -> Route {
    let write = matches!(method, "POST" | "PATCH" | "PUT" | "DELETE");
    Route {
        origin: s(origin),
        method: s(method),
        path: s(path),
        vars: vec![],
        query: vec![],
        body,
        write,
        idempotent: !write,
        persisted: None,
    }
}

/// The App call through the entry's opening: the one row the entry
/// carries leaves as that row, over the holder's assertion and nothing
/// else, with no variable of the component's in its place; the answer
/// proves the figure and the slug the row takes, as the published App
/// row words them (tehas-app/tehas-factory#5533).
#[test]
fn the_app_entry_call_sends_the_request_of_its_row() {
    let mut g = entry_gate(Some(APP_ASSERTION));
    g.begin_entry(
        cred_call_under(
            "credentials.app",
            vec![entry_route("api", "GET", "/app", None)],
        ),
        soon(),
    )
    .expect("the App read of the entry begins");
    g.arm_credential(cred_values());
    g.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"id":99,"slug":"tehas-factory"}"#)));
    g.request(get("/app", &[])).expect("the App read leaves");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1, "the call of one row sends one request");
    assert_eq!(seen[0].method, "GET");
    assert_eq!(seen[0].url, "https://api.example.com/app");
    assert_eq!(
        seen[0].credential.as_deref(),
        Some(APP_ASSERTION),
        "the App row goes over the holder's assertion"
    );
    g.end();
}

/// The group question through the entry's opening: it asks no
/// credential, so its request leaves with none, and the account it
/// asks about stands in the place the row named, filled whole. The
/// published row names its variable with the group word, and the
/// argument arm of the fill holds the words it knows alone
/// (tehas-app/tehas-factory#5533).
#[test]
fn the_group_question_entry_call_sends_the_request_of_its_row() {
    let mut g = entry_gate(None);
    g.begin_entry(
        cred_call_under(
            "credentials.is_group",
            vec![entry_route("api", "GET", "/users/{group}", None)],
        ),
        soon(),
    )
    .expect("the group question of the entry begins");
    let mut values = cred_values();
    values.name = Some("octo-cat".to_string());
    g.arm_credential(values);
    g.request(get("/users/{group}", &[]))
        .expect("the group question leaves");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method, "GET");
    assert_eq!(
        seen[0].url, "https://api.example.com/users/octo-cat",
        "the account fills the place the row named"
    );
    assert_eq!(
        seen[0].credential, None,
        "the group question asks no credential and carries none"
    );
    g.end();
}

/// The mint through the entry's opening: the read of the grant leaves
/// first over the holder's assertion, the write of the token follows
/// with the figure that read took, in the very place the row named,
/// its body naming the repositories of the instance as the shipped row
/// binds them. The answers carry every word the rows take, as GitHub
/// answers the mint: the figure and its permissions, then the token
/// under the word the row shows, its end, the selection the request
/// names and the one repository with its name and figure. A row proves
/// each word it takes or the call is unread (tehas-app/tehas-factory#5533).
#[test]
fn the_mint_entry_call_sends_the_requests_of_its_rows() {
    let mut g = entry_gate(Some(APP_ASSERTION));
    g.begin_entry(
        cred_call_under(
            "credentials.mint",
            vec![
                entry_route("api", "GET", INSTALLATION_PATH, None),
                entry_route("api", "POST", TOKEN_PATH, Some(4096)),
            ],
        ),
        soon(),
    )
    .expect("the mint of the entry begins");
    g.arm_credential(cred_values_under(Some(tehas_ports::Scope::Files)));
    g.wire_mut().script.push_back(Ok(ok(
        br#"{"id":7,"repository_selection":"selected","permissions":{"contents":"read","metadata":"read"}}"#,
    )));
    g.request(get(INSTALLATION_PATH, &[]))
        .expect("the read of the grant leaves");
    g.wire_mut().script.push_back(Ok(ok(
        format!(
            "{{\"token\":\"m1nt-t0k3n\",\"expires_at\":\"{}\",\"repository_selection\":\"selected\",\"repositories\":[{{\"full_name\":\"acme/widgets\",\"id\":9}}],\"permissions\":{{\"contents\":\"read\",\"metadata\":\"read\"}}}}",
            expires_in_an_hour()
        )
        .as_bytes(),
    )));
    let mut ask = get(TOKEN_PATH, &[]);
    ask.method = s("POST");
    g.request(ask).expect("the write of the token leaves");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 2, "the mint sends its read and then its write");
    assert_eq!(
        seen[0].url, "https://api.example.com/repos/acme/widgets/installation",
        "the instance's words fill the grant's place whole"
    );
    assert_eq!(seen[0].credential.as_deref(), Some(APP_ASSERTION));
    assert_eq!(
        seen[1].url, "https://api.example.com/app/installations/7/access_tokens",
        "the figure the read took stands where the write's row named it"
    );
    assert_eq!(seen[1].credential.as_deref(), Some(APP_ASSERTION));
    let body = String::from_utf8_lossy(seen[1].body.as_deref().unwrap_or_default()).into_owned();
    assert!(
        body.contains("widgets") && body.contains("repositories"),
        "the body names the instance's repository by the row's own template: {body}"
    );
    g.end();
}

/// The sign-in through the entry's opening: the exchange leaves with
/// no credential, from the origin the row names, the code the call
/// gave and the holder's client riding the body the row binds; the
/// person read follows under the token that exchange took, the token of
/// the answer and never one the component named. The rows prove their
/// words as GitHub answers them, the end of the token among them
/// (tehas-app/tehas-factory#5533).
#[test]
fn the_sign_in_entry_call_sends_the_requests_of_its_rows() {
    let mut g = entry_gate(None);
    g.begin_entry(
        cred_call_under(
            "credentials.signed_in",
            vec![
                entry_route("web", "POST", "/login/oauth/access_token", Some(4096)),
                entry_route("api", "GET", "/user", None),
            ],
        ),
        soon(),
    )
    .expect("the sign-in of the entry begins");
    let mut values = cred_values();
    values.back = Some("https://tehas.app/callback".to_string());
    values.client = Some(tehas_ports::reach::edge::Client {
        id: "cli-9f8e7d".to_string(),
        secret: Secret::new("cl13nt-s3cr3t"),
    });
    g.arm_credential(values);
    g.wire_mut().script.push_back(Ok(ok(format!(
        "{{\"access_token\":\"{EXCHANGE_TOKEN}\",\"expires_in\":3600,\"token_type\":\"bearer\"}}"
    )
    .as_bytes())));
    let mut exchange = get("/login/oauth/access_token", &[]);
    exchange.origin = s("web");
    exchange.method = s("POST");
    g.request(exchange).expect("the exchange leaves");
    g.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"id":77,"login":"tehas-person","type":"User"}"#)));
    g.request(get("/user", &[]))
        .expect("the person read leaves");
    let seen = &g.wire().seen;
    assert_eq!(
        seen.len(),
        2,
        "the exchange and then the read of the person"
    );
    assert_eq!(
        seen[0].url, "https://github.example.com/login/oauth/access_token",
        "the exchange leaves from the origin its row names"
    );
    assert_eq!(
        seen[0].credential, None,
        "the exchange asks no credential: it is the one that buys it"
    );
    let body = String::from_utf8_lossy(seen[0].body.as_deref().unwrap_or_default()).into_owned();
    assert!(
        body.contains(CODE) && body.contains("callback"),
        "the code and the caller's own back ride the body the row binds: {body}"
    );
    assert_eq!(seen[1].url, "https://api.example.com/user");
    assert_eq!(
        seen[1].credential.as_deref(),
        Some(EXCHANGE_TOKEN),
        "the person read goes under the token the exchange took"
    );
    g.end();
}

/// A 200 of the exchange that answers its error word and no token: the
/// sign-in is refused at the site, and the call ends as a refusal —
/// the caller reads it Forbidden, never empty — and no person read
/// goes under a token nothing took (tehas-app/tehas-factory#5533).
#[test]
fn an_exchange_that_answers_an_error_with_no_token_ends_forbidden() {
    let mut g = entry_gate(None);
    g.begin_entry(
        cred_call_under(
            "credentials.signed_in",
            vec![
                entry_route("web", "POST", "/login/oauth/access_token", Some(4096)),
                entry_route("api", "GET", "/user", None),
            ],
        ),
        soon(),
    )
    .expect("the sign-in of the entry begins");
    let mut values = cred_values();
    values.back = Some("https://tehas.app/callback".to_string());
    values.client = Some(tehas_ports::reach::edge::Client {
        id: "cli-9f8e7d".to_string(),
        secret: Secret::new("cl13nt-s3cr3t"),
    });
    g.arm_credential(values);
    g.wire_mut().script.push_back(Ok(ok(
        br#"{"error":"bad_verification_code","error_description":"The code passed was incorrect"}"#,
    )));
    let mut exchange = get("/login/oauth/access_token", &[]);
    exchange.origin = s("web");
    exchange.method = s("POST");
    assert!(
        matches!(
            g.request(exchange),
            Err(Error::RefusedAfterSend(Rule::Body))
        ),
        "the row refuses the error answer whole"
    );
    assert!(
        g.credential_refused(),
        "a 200 exchange of an error word and no token is refused at the site, and its caller reads Forbidden"
    );
    assert!(
        g.credential_unread(),
        "the call stays fail-closed: unread first, never empty"
    );
    assert!(
        g.request(get("/user", &[])).is_err(),
        "a row that goes under a token nothing took cannot go"
    );
    g.end();
}

/// The made conversion through the entry's opening: it asks no
/// credential, the setup code rides the place the row named, and the
/// request that leaves holds no other byte the call was armed with.
/// The answer proves the key and the client words the row takes, and
/// the row shows nothing of them to the component
/// (tehas-app/tehas-factory#5533).
#[test]
fn the_app_made_entry_call_sends_the_request_of_its_row() {
    let mut g = entry_gate(None);
    g.begin_entry(
        cred_call_under(
            "credentials.app_made",
            vec![entry_route(
                "api",
                "POST",
                "/app-manifests/{code}/conversions",
                None,
            )],
        ),
        soon(),
    )
    .expect("the made conversion of the entry begins");
    let mut values = cred_values();
    values.client = Some(tehas_ports::reach::edge::Client {
        id: "cli-9f8e7d".to_string(),
        secret: Secret::new("cl13nt-s3cr3t"),
    });
    g.arm_credential(values);
    g.wire_mut().script.push_back(Ok(ok(
        br#"{"id":500,"slug":"tehas-new","pem":"-----BEGIN RSA PRIVATE KEY-----\nbWFrZXNoaWZ0\n-----END RSA PRIVATE KEY-----\n","client_id":"cli-9f8e7d","client_secret":"cl13nt-s3cr3t"}"#,
    )));
    let mut ask = get("/app-manifests/{code}/conversions", &[]);
    ask.method = s("POST");
    g.request(ask).expect("the made conversion leaves");
    let seen = &g.wire().seen;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method, "POST");
    assert!(
        seen[0]
            .url
            .starts_with("https://api.example.com/app-manifests/")
            && seen[0].url.ends_with("/conversions")
            && seen[0].url.contains(CODE),
        "the code rides the place the row named: {}",
        seen[0].url
    );
    assert_eq!(
        seen[0].credential, None,
        "the conversion asks no credential"
    );
    let line = format!("{} {}", seen[0].url, seen[0].method);
    assert!(
        !line.contains("cl13nt-s3cr3t") && !line.contains("cli-9f8e7d"),
        "the holder's client words stand in no leaving request: {line}"
    );
    g.end();
}

/// A row of the credential call leaves once: the mark stands as the
/// request leaves, not when the answer is read, and a second ask of the
/// same row, a read as well as a write, meets the refusal before the
/// first byte of the second request. A hostile plugin that asks the
/// token row in a loop sends one token, never a hundred
/// (tehas-app/tehas-factory#5533).
fn a_second_ask_leaves_no_request(
    mut g: Gate<FakeWire, CredKeys>,
    method: &str,
    routes: Vec<Route>,
    values: tehas_ports::reach::edge::Values,
    asks: Vec<(Outbound, Vec<u8>)>,
    again: Outbound,
) {
    g.begin_entry(cred_call_under(method, routes), soon())
        .expect("the call of the entry begins");
    g.arm_credential(values);
    for (ask, body) in asks {
        g.wire_mut().script.push_back(Ok(ok(&body)));
        g.request(ask).expect("the row of the call leaves");
    }
    let before = g.wire().seen.len();
    assert!(
        matches!(g.request(again), Err(Error::Refused(Rule::Route))),
        "the second ask of a row of the call is refused before it leaves"
    );
    assert_eq!(
        g.wire().seen.len(),
        before,
        "the wire stands with the requests of the call, never one of the second ask"
    );
    g.end();
}

/// The App read asked twice: the row of the call leaves once.
#[test]
fn a_second_ask_of_the_app_row_leaves_no_request() {
    a_second_ask_leaves_no_request(
        entry_gate(Some(APP_ASSERTION)),
        "credentials.app",
        vec![entry_route("api", "GET", "/app", None)],
        cred_values(),
        vec![(
            get("/app", &[]),
            br#"{"id":99,"slug":"tehas-factory"}"#.to_vec(),
        )],
        get("/app", &[]),
    );
}

/// The mint: the read of the grant and the write of the token leave,
/// and the loop that asks the token row again sends no second token.
#[test]
fn a_second_ask_of_the_mint_token_row_leaves_no_request() {
    let mut write = get(TOKEN_PATH, &[]);
    write.method = s("POST");
    a_second_ask_leaves_no_request(
        entry_gate(Some(APP_ASSERTION)),
        "credentials.mint",
        vec![
            entry_route("api", "GET", INSTALLATION_PATH, None),
            entry_route(
                "api",
                "POST",
                TOKEN_PATH,
                Some(4096),
            ),
        ],
        cred_values_under(Some(tehas_ports::Scope::Files)),
        vec![
            (
                get(INSTALLATION_PATH, &[]),
                br#"{"id":7,"repository_selection":"selected","permissions":{"contents":"read","metadata":"read"}}"#.to_vec(),
            ),
            (
                write.clone(),
                format!(
                    "{{\"token\":\"m1nt-t0k3n\",\"expires_at\":\"{}\",\"repository_selection\":\"selected\",\"repositories\":[{{\"full_name\":\"acme/widgets\",\"id\":9}}],\"permissions\":{{\"contents\":\"read\",\"metadata\":\"read\"}}}}",
                    expires_in_an_hour()
                )
                .into_bytes(),
            ),
        ],
        write,
    );
}

/// The row that has left meets the code host redirect the same stand
/// as the second ask of the plugin: the walk follows the Location to
/// the row of the call, finds the row already gone, and refuses the hop
/// before its first byte: the row stands seen once upon the wire
/// (tehas-app/tehas-factory#5533).
#[test]
fn a_redirect_onto_the_row_that_has_left_is_refused() {
    let mut g = entry_gate(Some(APP_ASSERTION));
    g.begin_entry(
        cred_call_under(
            "credentials.app",
            vec![entry_route("api", "GET", "/app", None)],
        ),
        soon(),
    )
    .expect("the App read of the entry begins");
    g.arm_credential(cred_values());
    g.wire_mut().script.push_back(Ok(answer(
        302,
        &[("Location", "https://api.example.com/app")],
        b"",
    )));
    let went = g.request(get("/app", &[]));
    assert!(
        matches!(went, Err(Error::RefusedAfterSend(Rule::Route))),
        "the redirect back onto the row that already left is refused: {went:?}"
    );
    assert_eq!(
        g.wire().seen.len(),
        1,
        "the row of the call is seen once: the refused hop never left"
    );
    g.end();
}

/// The bots row of the App call may not carry the assertion back. The
/// App row goes first and asks the assertion once, so the call keeps
/// it; the bots row asks no credential and rides none, yet the words
/// of the call alone, the kept assertion among them, must be read
/// against its answer: an answer echoing the kept assertion leaves the
/// whole call unread, and the plugin is never shown the word. The keys
/// of this law claim no secret of their own, so no reading beside the
/// words of the call could refuse the echo (tehas-app/tehas-factory#5533).
#[test]
fn the_bots_row_of_the_app_call_may_not_echo_the_assertion() {
    let mut g = entry_gate(Some(APP_ASSERTION));
    g.begin_entry(
        cred_call_under(
            "credentials.app",
            vec![
                entry_route("api", "GET", "/app", None),
                entry_route("api", "GET", "/users/{bot}", None),
            ],
        ),
        soon(),
    )
    .expect("the App call of the entry begins");
    let mut values = cred_values();
    values.name = Some("acme-ci-bot".to_string());
    g.arm_credential(values);
    g.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"id":99,"slug":"tehas-factory"}"#)));
    g.request(get("/app", &[]))
        .expect("the App row leaves under the kept assertion");
    g.wire_mut().script.push_back(Ok(ok(format!(
        r#"{{"id":100,"login":"acme-ci-bot","note":"{APP_ASSERTION}"}}"#
    )
    .as_bytes())));
    let shown = g.request(get("/users/{bot}", &[]));
    assert!(
        matches!(shown, Err(Error::RefusedAfterSend(Rule::Secret))),
        "an answer echoing the kept assertion is refused after the send: {shown:?}"
    );
    assert!(
        g.credential_unread(),
        "the whole call reads unread, never as an answer half shown"
    );
    assert_eq!(
        g.wire().seen.len(),
        2,
        "the two rows left and the echoing answer never reached the plugin"
    );
    g.end();
}

/// The group question asked twice: its one row goes out once.
#[test]
fn a_second_ask_of_the_group_row_leaves_no_request() {
    let mut values = cred_values();
    values.name = Some("octo-cat".to_string());
    a_second_ask_leaves_no_request(
        entry_gate(None),
        "credentials.is_group",
        vec![entry_route("api", "GET", "/users/{group}", None)],
        values,
        vec![(
            get("/users/{group}", &[]),
            br#"{"login":"octo-cat","type":"Organization"}"#.to_vec(),
        )],
        get("/users/{group}", &[]),
    );
}

/// The sign-in: exchange and person read leave, and the loop that asks
/// the exchange again buys no second token with a second posting of the
/// code and the client secret.
#[test]
fn a_second_ask_of_the_exchange_row_leaves_no_request() {
    let mut exchange = get("/login/oauth/access_token", &[]);
    exchange.origin = s("web");
    exchange.method = s("POST");
    let mut values = cred_values();
    values.back = Some("https://tehas.app/callback".to_string());
    values.client = Some(tehas_ports::reach::edge::Client {
        id: "cli-9f8e7d".to_string(),
        secret: Secret::new("cl13nt-s3cr3t"),
    });
    a_second_ask_leaves_no_request(
        entry_gate(Some(APP_ASSERTION)),
        "credentials.signed_in",
        vec![
            entry_route("web", "POST", "/login/oauth/access_token", Some(4096)),
            entry_route("api", "GET", "/user", None),
        ],
        values,
        vec![
            (
                exchange.clone(),
                format!(
                    "{{\"access_token\":\"{EXCHANGE_TOKEN}\",\"expires_in\":3600,\"token_type\":\"bearer\"}}"
                )
                .into_bytes(),
            ),
            (
                get("/user", &[]),
                br#"{"id":77,"login":"tehas-person","type":"User"}"#.to_vec(),
            ),
        ],
        exchange,
    );
}

/// The made conversion asked twice: one conversion, one request, and
/// the setup code rides the wire once.
#[test]
fn a_second_ask_of_the_made_row_leaves_no_request() {
    let mut ask = get("/app-manifests/{code}/conversions", &[]);
    ask.method = s("POST");
    let mut values = cred_values();
    values.client = Some(tehas_ports::reach::edge::Client {
        id: "cli-9f8e7d".to_string(),
        secret: Secret::new("cl13nt-s3cr3t"),
    });
    a_second_ask_leaves_no_request(
        entry_gate(None),
        "credentials.app_made",
        vec![entry_route(
            "api",
            "POST",
            "/app-manifests/{code}/conversions",
            None,
        )],
        values,
        vec![(
            ask.clone(),
            br#"{"id":500,"slug":"tehas-new","pem":"-----BEGIN RSA PRIVATE KEY-----\nbWFrZXNoaWZ0\n-----END RSA PRIVATE KEY-----\n","client_id":"cli-9f8e7d","client_secret":"cl13nt-s3cr3t"}"#.to_vec(),
        )],
        ask,
    );
}

/// Once a request of the call has left, no end of it says that nothing
/// was sent: the exchange left with its miss and took no token, and the
/// person read that cannot go under a token nothing took says so under
/// a maybe, the one request that left standing on the wire
/// (tehas-app/tehas-factory#5533).
#[test]
fn a_request_after_one_has_left_never_says_nothing_was_sent() {
    let mut g = entry_gate(Some(APP_ASSERTION));
    g.begin_entry(
        cred_call_under(
            "credentials.signed_in",
            vec![
                entry_route("web", "POST", "/login/oauth/access_token", Some(4096)),
                entry_route("api", "GET", "/user", None),
            ],
        ),
        soon(),
    )
    .expect("the sign-in of the entry begins");
    let mut values = cred_values();
    values.back = Some("https://tehas.app/callback".to_string());
    values.client = Some(tehas_ports::reach::edge::Client {
        id: "cli-9f8e7d".to_string(),
        secret: Secret::new("cl13nt-s3cr3t"),
    });
    g.arm_credential(values);
    g.wire_mut().script.push_back(Ok(answer(
        404,
        &[("Content-Type", "application/json")],
        b"{}",
    )));
    let mut exchange = get("/login/oauth/access_token", &[]);
    exchange.origin = s("web");
    exchange.method = s("POST");
    g.request(exchange)
        .expect("the exchange leaves with its miss, taking no token");
    assert_eq!(g.wire().seen.len(), 1, "the miss is the one request so far");
    assert_eq!(
        g.request(get("/user", &[])),
        Err(Error::Unavailable(WSent::Maybe)),
        "a call whose request left never ends saying nothing was sent"
    );
    assert_eq!(
        g.wire().seen.len(),
        1,
        "the person read that rides no token never went out"
    );
    g.end();
}

/// The standing read through the entry's opening: the account row leaves
/// first with the asked id the host armed the call with, the permission
/// row follows with the login that read took standing in the place the
/// row named, and the level and the account id stand in the taken the
/// gate proved, turned by the row's closed table alone
/// (tehas-app/tehas-factory#5243).
#[test]
fn the_standing_entry_call_sends_the_requests_of_its_rows() {
    let mut g = entry_gate(None);
    g.begin_entry(
        cred_call_under(
            "identity.standing",
            vec![
                entry_route("api", "GET", STANDING_ACCOUNT_PATH, None),
                entry_route("api", "GET", STANDING_PERMISSION_PATH, None),
            ],
        ),
        soon(),
    )
    .expect("the standing read of the entry begins");
    let mut values = cred_values();
    values.name = Some("7".to_string());
    g.arm_credential(values);
    g.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"login":"acme-dev","id":7,"site_admin":true}"#)));
    g.request(get(STANDING_ACCOUNT_PATH, &[]))
        .expect("the account read leaves");
    g.wire_mut().script.push_back(Ok(ok(
        br#"{"role":"admin","user":{"id":7,"login":"acme-dev"}}"#,
    )));
    g.request(get(STANDING_PERMISSION_PATH, &[]))
        .expect("the permission read leaves");
    let seen = &g.wire().seen;
    assert_eq!(
        seen.len(),
        2,
        "the standing sends its read and then its read"
    );
    assert_eq!(
        seen[0].url, "https://api.example.com/user/7",
        "the asked id the host armed rides the place the row named"
    );
    assert_eq!(
        seen[1].url,
        "https://api.example.com/repos/acme/widgets/collaborators/acme-dev/permission",
        "the login the account read took fills the permission row, and the instance named the project"
    );
    let taken = g
        .credential_taken()
        .expect("the standing call took its words");
    assert_eq!(
        taken.text("account-login"),
        Some("acme-dev"),
        "the account row took the login the permission row wears",
    );
    let row = standing_permission(&entry_reach());
    assert_eq!(
        row.standing(taken),
        tehas_ports::reach::StandingLevel::Admin,
        "the table turns the word the permission row answered"
    );
    assert!(
        row.account_is_the_asked(taken, 7),
        "the id the permission row answered is the one asked"
    );
    g.end();
}

/// A row of another call answers no standing: the plan of the standing
/// read holds only the two rows the entry carries under the standing
/// port method, and one borrowed from the mint refuses the call whole
/// (tehas-app/tehas-factory#5243).
#[test]
fn a_standing_entry_call_under_a_row_of_another_call_refuses() {
    let mut g = entry_gate(None);
    let begun = g.begin_entry(
        cred_call_under(
            "identity.standing",
            vec![
                entry_route("api", "GET", STANDING_ACCOUNT_PATH, None),
                entry_route("api", "GET", INSTALLATION_PATH, None),
            ],
        ),
        soon(),
    );
    assert!(
        begun.is_err(),
        "no row of the mint answers the standing read"
    );
}

/// The standing read goes under both of its rows or not at all: an entry
/// plan missing the permission row refuses the call whole, as the host
/// can read no standing from the account alone (tehas-app/tehas-factory#5243).
#[test]
fn an_entry_without_both_standing_rows_refuses_the_standing_call() {
    let mut g = entry_gate(None);
    let begun = g.begin_entry(
        cred_call_under(
            "identity.standing",
            vec![entry_route("api", "GET", STANDING_ACCOUNT_PATH, None)],
        ),
        soon(),
    );
    assert!(
        begun.is_err(),
        "the account row alone is no standing: the call is refused whole"
    );
}

/// A login renamed and taken between the two readings sends no standing:
/// the account read still answers for the asked id, while the permission
/// row answers for another account, and it is that id which the reading
/// compares, so the standing stands for nothing (tehas-app/tehas-factory#5243).
#[test]
fn the_standing_read_refuses_a_foreign_permission_answer() {
    let mut g = entry_gate(None);
    g.begin_entry(
        cred_call_under(
            "identity.standing",
            vec![
                entry_route("api", "GET", STANDING_ACCOUNT_PATH, None),
                entry_route("api", "GET", STANDING_PERMISSION_PATH, None),
            ],
        ),
        soon(),
    )
    .expect("the standing read of the entry begins");
    let mut values = cred_values();
    values.name = Some("7".to_string());
    g.arm_credential(values);
    g.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"login":"acme-dev","id":7,"site_admin":true}"#)));
    g.request(get(STANDING_ACCOUNT_PATH, &[]))
        .expect("the account read leaves");
    g.wire_mut().script.push_back(Ok(ok(
        br#"{"role":"admin","user":{"id":8,"login":"acme-dev"}}"#,
    )));
    let foreign = g.request(get(STANDING_PERMISSION_PATH, &[]));
    assert!(
        foreign.is_err(),
        "the permission row that answers another account is refused whole"
    );
    assert!(g.credential_unread(), "and the standing read ends unread");
    let taken = g
        .credential_taken()
        .expect("the account row took its words");
    assert_eq!(
        taken.text("level"),
        None,
        "the foreign admin stands for nothing: no level was taken"
    );
    assert_eq!(
        taken.number("account-id"),
        Some(7),
        "the id the caller asked stands; the foreign answer never entered"
    );
    g.end();
}

/// The host's reading of the pair, kept as the rows of the entry carry
/// them: two rows under the standing port method, the account row and
/// the permission row (tehas-app/tehas-factory#5243).
fn standing_pair_reach() -> tehas_ports::Reach {
    let mut reach = entry_reach();
    reach.exact.retain(|row| row.is_standing());
    assert_eq!(
        reach.exact.len(),
        2,
        "the entry carries exactly the standing pair"
    );
    reach
}

/// The standing read begun and armed with the caller's own asked id,
/// the host's plan holding the pair (tehas-app/tehas-factory#5243).
fn begin_standing(g: &mut Gate<FakeWire, CredKeys>) {
    g.begin_entry(
        cred_call_under(
            "identity.standing",
            vec![
                entry_route("api", "GET", STANDING_ACCOUNT_PATH, None),
                entry_route("api", "GET", STANDING_PERMISSION_PATH, None),
            ],
        ),
        soon(),
    )
    .expect("the standing read of the entry begins");
    let mut values = cred_values();
    values.name = Some("7".to_string());
    g.arm_credential(values);
}

/// Send the two requests of the standing pair: the account row answers
/// `account` and the permission row `permission`, where None is its 404.
/// The result of each request comes back as it left the gate.
fn send_standing_pair(
    g: &mut Gate<FakeWire, CredKeys>,
    account: &[u8],
    permission: Option<&[u8]>,
) -> Vec<bool> {
    g.wire_mut().script.push_back(Ok(ok(account)));
    let account_left = g.request(get(STANDING_ACCOUNT_PATH, &[])).is_ok();
    match permission {
        Some(body) => g.wire_mut().script.push_back(Ok(ok(body))),
        None => g.wire_mut().script.push_back(Ok(answer(
            404,
            &[("Content-Type", "application/json")],
            b"{}",
        ))),
    }
    let permission_left = g.request(get(STANDING_PERMISSION_PATH, &[])).is_ok();
    vec![account_left, permission_left]
}

/// The standing is the pair's reading alone: the pair says read and the
/// component served admin, and the call ends read. The component's ok
/// is needed and its word rides no row (tehas-app/tehas-factory#5243).
#[test]
fn the_pair_reads_the_standing_and_the_served_word_rides_no_row() {
    use tehas_adapter_api::shim;
    use tehas_ports::Standing;
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    let left = send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"member","user":{"id":7,"login":"acme-dev"}}"#),
    );
    assert_eq!(left, vec![true, true], "both reads left");
    let taken = g.credential_taken().expect("the pair took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(read, shim::StandingRead::Stands(Standing::Read));
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Ok(Standing::Read),
        "the served admin is turned down by the rows: it decides nothing"
    );
    g.end();
}

/// A component that served admin while its pair gave way admits nobody:
/// beside a silence on the permission the served word is refused, and
/// beside an answer for another account the call reads unread
/// (tehas-app/tehas-factory#5243).
#[test]
fn a_served_admin_stands_for_nothing_when_the_pair_gives_way() {
    use tehas_adapter_api::shim;
    use tehas_ports::{Outcome, Refusal, Standing};
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    send_standing_pair(&mut g, br#"{"login":"acme-dev","id":7}"#, None);
    let taken = g
        .credential_taken()
        .expect("the account row took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(read, shim::StandingRead::Silent, "the 404 is a silence");
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Err(Outcome::Refused(Refusal::Invalid)),
        "a served admin beside a silent pair is refused, never let through"
    );
    g.end();

    let mut g = entry_gate(None);
    begin_standing(&mut g);
    send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"admin","user":{"id":8,"login":"acme-dev"}}"#),
    );
    assert!(
        g.credential_unread(),
        "the foreign answer makes the call unread"
    );
    let taken = g
        .credential_taken()
        .expect("the account row took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(read, shim::StandingRead::Unread);
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Err(Outcome::Unread(tehas_ports::Unread::Malformed)),
        "a served admin beside a foreign account reads unread, not admitted"
    );
    g.end();
}

/// A 404 on the permission answers no access and is not a fault: the
/// silence beside an honest served none ends as none, under no error
/// (tehas-app/tehas-factory#5243).
#[test]
fn a_404_on_the_permission_answers_no_access_and_not_a_fault() {
    use tehas_adapter_api::shim;
    use tehas_ports::Standing;
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    let left = send_standing_pair(&mut g, br#"{"login":"acme-dev","id":7}"#, None);
    assert!(left[1], "the miss leaves as an answer, not as a fault");
    let taken = g
        .credential_taken()
        .expect("the account row took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(read, shim::StandingRead::Silent);
    assert_eq!(shim::standing_end(Standing::None, read), Ok(Standing::None));
    g.end();
}

/// Both words of yes make the only yes of the write answer: the pair
/// reads high beside the served yes and the end stands write or higher;
/// the entry that holds no pair refuses the served yes whole, so no
/// way leads from a failed reading to the bare word of the plugin
/// (tehas-app/tehas-factory#5587).
#[test]
fn the_write_answer_is_both_words_of_yes_or_no_right_at_all() {
    use tehas_adapter_api::shim;
    use tehas_ports::{Outcome, Refusal, Standing};
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"admin","user":{"id":7,"login":"acme-dev"}}"#),
    );
    let taken = g.credential_taken().expect("the pair took its words");
    let read = shim::standing_of(&standing_pair_reach(), taken, 7, Some("acme-dev"), false);
    assert_eq!(read, shim::StandingRead::Stands(Standing::Admin));
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Ok(Standing::Admin)
    );
    let mut bare = standing_pair_reach();
    bare.exact.clear();
    let read = shim::standing_of(&bare, taken, 7, Some("acme-dev"), false);
    assert_eq!(read, shim::StandingRead::Missing, "the entry holds no pair");
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Err(Outcome::Refused(Refusal::Invalid)),
        "a served yes beside an entry without the pair is refused, never passed on"
    );
    g.end();
}

/// The pair answers the login the caller asked, letter case aside: an
/// account that changed hands between the resolve and the pair reads
/// as a silence and the served yes beside it is refused, while the
/// same rows stand for the caller that asked that other login
/// (tehas-app/tehas-factory#5587).
#[test]
fn a_login_that_changed_hands_between_the_calls_falls() {
    use tehas_adapter_api::shim;
    use tehas_ports::{Outcome, Refusal, Standing};
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    send_standing_pair(
        &mut g,
        br#"{"login":"someone-else","id":7}"#,
        Some(br#"{"role":"admin","user":{"id":7,"login":"someone-else"}}"#),
    );
    let taken = g.credential_taken().expect("the pair took its words");
    let read = shim::standing_of(&standing_pair_reach(), taken, 7, Some("acme-dev"), false);
    assert_eq!(
        read,
        shim::StandingRead::Silent,
        "the pair answers another login than the asked"
    );
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Err(Outcome::Refused(Refusal::Invalid)),
        "a served yes beside a pair that fell on the name is refused"
    );
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        Some("Someone-Else"),
        false,
    );
    assert_eq!(
        read,
        shim::StandingRead::Stands(Standing::Admin),
        "the same rows stand, letter case aside, for the login they answer"
    );
    g.end();
}

/// The pair of the write answer stands in the shipped entry, not in a
/// table written by the test: the read entry carries the two factory
/// rows under `identity.standing`, the account row answering the id and
/// the login, and the permission row carrying the closed table and the
/// level to turn. The law is named red: it falls until the plugin
/// alpha.15 pin rewrites the entry with the pair, and stands from that
/// move on (tehas-app/tehas-factory#5587, tehas-app/tehas-factory#5243).
#[test]
fn the_shipped_entry_carries_the_standing_pair_of_the_write_answer() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../api/plugins-default");
    let bytes = std::fs::read(&here).expect("the vetted entry stands beside the crate");
    let all: serde_json::Value = serde_json::from_slice(&bytes).expect("the entry reads");
    let rows: Vec<tehas_ports::Exact> =
        serde_json::from_value(all["entries"][0]["entry"]["reach"]["exact"].clone())
            .expect("the rows read");
    let pair: Vec<&tehas_ports::Exact> = rows.iter().filter(|r| r.is_standing()).collect();
    assert_eq!(
        pair.len(),
        2,
        "the shipped entry carries the two rows of the standing pair"
    );
    assert!(
        pair.iter().any(|r| r.path == STANDING_ACCOUNT_PATH
            && r.answer.as_ref().is_some_and(
                |a| a.take.contains_key("account-id") && a.take.contains_key("account-login")
            )),
        "the account row answers the id and the login"
    );
    assert!(
        pair.iter().any(|r| r.path == STANDING_PERMISSION_PATH
            && r.answer
                .as_ref()
                .is_some_and(|a| a.take.contains_key("level") && !a.standings.is_empty())),
        "the permission row carries the closed table and the level to turn"
    );
}

/// The id the rows answered is compared with the caller's own argument
/// on both rows: an adapter that names another account than the asked
/// one gets no row, whoever it served, while the same answer stands for
/// the caller that asked for it (tehas-app/tehas-factory#5243).
#[test]
fn both_answered_ids_fall_by_the_callers_own_argument() {
    use tehas_adapter_api::shim;
    use tehas_ports::{Outcome, Refusal, Standing};
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":8}"#,
        Some(br#"{"role":"admin","user":{"id":8,"login":"acme-dev"}}"#),
    );
    let taken = g.credential_taken().expect("the pair took its words");
    let reach = standing_pair_reach();
    let read = shim::standing_of(&reach, taken, 7, None, g.credential_unread());
    assert_eq!(
        read,
        shim::StandingRead::Silent,
        "both rows answered id 8 while the caller asked 7: no row for anyone"
    );
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Err(Outcome::Refused(Refusal::Invalid)),
    );
    assert_eq!(shim::standing_end(Standing::None, read), Ok(Standing::None));
    assert_eq!(
        shim::standing_of(&reach, taken, 8, None, false),
        shim::StandingRead::Stands(Standing::Admin),
        "the same answers stand for the caller that asked 8: the argument decides"
    );
    g.end();
}

/// An entry with no such two rows fails closed: the plan has nothing to
/// hold, and a pair read without one of its rows is a refusal that
/// admits nobody, never a none dressed as a result
/// (tehas-app/tehas-factory#5243).
#[test]
fn a_pair_that_is_not_whole_admits_nobody_whatever_was_served() {
    use tehas_adapter_api::shim;
    use tehas_ports::{Outcome, Refusal, Standing};
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"admin","user":{"id":7,"login":"acme-dev"}}"#),
    );
    let taken = g.credential_taken().expect("the pair took its words");
    let mut reach = standing_pair_reach();
    reach
        .exact
        .retain(|row| !row.path.contains("collaborators"));
    assert_eq!(
        shim::standing_of(&reach, taken, 7, None, false),
        shim::StandingRead::Missing,
        "an entry carrying one row of the pair is missing the other"
    );
    g.end();

    let mut g = entry_gate(None);
    begin_standing(&mut g);
    assert!(
        g.request(get(STANDING_PERMISSION_PATH, &[])).is_err(),
        "the permission of a login never taken cannot go out"
    );
    let taken = g
        .credential_taken()
        .expect("the standing call stands armed");
    assert_eq!(
        taken.number("account-id"),
        None,
        "the read that never went took nothing"
    );
    let read = shim::standing_of(&standing_pair_reach(), taken, 7, None, false);
    assert_eq!(
        read,
        shim::StandingRead::Missing,
        "the account row that never went leaves the pair unread whole"
    );
    assert_eq!(
        shim::standing_end(Standing::None, read),
        Err(Outcome::Refused(Refusal::Invalid)),
        "the missing row is a refusal, never a none dressed as a result"
    );
    g.end();
}

/// Both requests of the pair go out under the factory's token: the rows
/// say factory, so the hop signs both as it signs every factory row, and
/// the account is asked and the permission asked in its name
/// (tehas-app/tehas-factory#5243).
#[test]
fn both_requests_of_the_pair_carry_the_factory_token() {
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    let left = send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"member","user":{"id":7,"login":"acme-dev"}}"#),
    );
    assert_eq!(left, vec![true, true], "both reads left");
    let seen = &g.wire().seen;
    for (i, what) in [(0, "account"), (1, "permission")] {
        assert_eq!(
            seen[i].credential.as_deref(),
            Some(FACTORY),
            "the {what} read goes out under the factory's token"
        );
        assert_eq!(
            seen[i].class,
            Credential::Factory,
            "the {what} row is factory"
        );
    }
    g.end();
}

/// The account row answered for the asked id while the permission was
/// never asked, as for a bot or an organisation: none is the lowest
/// there is, so the component's word of none decides none and no higher
/// word of it raises anything (tehas-app/tehas-factory#5243).
#[test]
fn an_unasked_permission_decides_none_and_never_stands_for_more() {
    use tehas_adapter_api::shim;
    use tehas_ports::{Outcome, Refusal, Standing};
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    g.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"login":"acme-dev","id":7}"#)));
    g.request(get(STANDING_ACCOUNT_PATH, &[]))
        .expect("the account read leaves");
    let taken = g
        .credential_taken()
        .expect("the account row took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(
        read,
        shim::StandingRead::Unasked,
        "the account answered for the asked id and the permission never went"
    );
    assert_eq!(
        shim::standing_end(Standing::None, read),
        Ok(Standing::None),
        "none beside an unasked permission is none, not a refusal"
    );
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Err(Outcome::Refused(Refusal::Invalid)),
        "the component's word may lower an unasked permission, never raise it"
    );
    g.end();
}

/// An unasked permission is none only where an account row has answered
/// for the asked id: beside an account that never answered, or answered
/// another, the pair is missing and admits nobody
/// (tehas-app/tehas-factory#5243).
#[test]
fn an_unasked_permission_without_an_answered_account_stays_a_refusal() {
    use tehas_adapter_api::shim;
    use tehas_ports::{Outcome, Refusal, Standing};
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":8}"#,
        Some(br#"{"role":"member","user":{"id":8,"login":"acme-dev"}}"#),
    );
    let taken = g.credential_taken().expect("the pair took their words");
    assert_eq!(
        shim::standing_of(&standing_pair_reach(), taken, 7, None, false),
        shim::StandingRead::Silent,
        "the pair answered another account than the asked"
    );
    g.end();

    let mut g = entry_gate(None);
    begin_standing(&mut g);
    g.wire_mut()
        .script
        .push_back(Ok(ok(br#"{"login":"acme-dev","id":8}"#)));
    g.request(get(STANDING_ACCOUNT_PATH, &[]))
        .expect("the account read leaves");
    let taken = g
        .credential_taken()
        .expect("the account row took its words");
    let read = shim::standing_of(&standing_pair_reach(), taken, 7, None, false);
    assert_eq!(
        read,
        shim::StandingRead::Missing,
        "no account row answered for the asked id: the unasked permission saves nothing"
    );
    assert_eq!(
        shim::standing_end(Standing::None, read),
        Err(Outcome::Refused(Refusal::Invalid)),
        "where no row answered the asked id, the reading is a refusal"
    );
    g.end();
}

/// The host's plan of the standing read is the pair and nothing else:
/// the two rows the entry carries under the standing port method, held
/// whole; an entry without them yields no plan and the call is refused
/// (tehas-app/tehas-factory#5243).
#[test]
fn the_standing_plan_holds_the_pair_whole_or_there_is_no_plan() {
    use tehas_adapter_api::shim;
    let reach = entry_reach();
    let call = shim::standing_plan(&reach).expect("the entry carries the pair");
    assert_eq!(call.method, shim::STANDING_PORT);
    assert_eq!(
        call.credential,
        Credential::Factory,
        "the pair are factory rows: the plan carries the factory's credential"
    );
    assert_eq!(call.writes, 0, "the standing read asks; it never writes");
    let pair = standing_pair_reach();
    let held: Vec<(String, String, String)> = call
        .routes
        .iter()
        .map(|r| (r.origin.clone(), r.method.clone(), r.path.clone()))
        .collect();
    let wanted: Vec<(String, String, String)> = pair
        .exact
        .iter()
        .map(|r| (r.origin.clone(), r.method.clone(), r.path.clone()))
        .collect();
    assert_eq!(
        held, wanted,
        "the plan holds the pair, each by the row itself"
    );
    let mut bare = entry_reach();
    bare.exact.retain(|row| !row.is_standing());
    assert!(
        shim::standing_plan(&bare).is_none(),
        "an entry with no standing rows gives the host no plan to hold"
    );
}

/// The pair is whole or not at all beside one row too: an entry that
/// carries exactly one of the two rows gives the host no plan, the
/// standing ask asks nothing and no standing stands
/// (tehas-app/tehas-factory#5243).
#[test]
fn an_entry_with_one_row_of_the_pair_asks_nothing_and_stands_as_none() {
    use tehas_adapter_api::shim;
    for keep in ["account", "permission"] {
        let mut reach = entry_reach();
        reach.exact.retain(|row| {
            !row.is_standing() || (keep == "permission") == row.path.contains("permission")
        });
        assert!(
            shim::standing_plan(&reach).is_none(),
            "one row of the pair is no pair: the ask asks nothing and stands as none"
        );
    }
}

/// A level the rows' closed table does not name is a role of the
/// project's own: it reads at the most, and no word of the component
/// opens with it a page the rows did not read
/// (tehas-app/tehas-factory#5243).
#[test]
fn a_named_level_outside_the_table_reads_and_never_opens_the_admin_page() {
    use tehas_adapter_api::shim;
    use tehas_ports::Standing;
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    let left = send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"owner","user":{"id":7,"login":"acme-dev"}}"#),
    );
    assert_eq!(left, vec![true, true], "both reads left");
    let taken = g.credential_taken().expect("the pair took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(
        read,
        shim::StandingRead::Stands(Standing::Read),
        "a word the table does not name reads at the most, though it names a keeper of the house"
    );
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Ok(Standing::Read),
        "the served admin opens no page the rows did not read"
    );
    g.end();
}

/// The word `none` is none through the rows: the account read stands,
/// the permission read answers the site's word for no standing, and the
/// pair says no access without a fault
/// (tehas-app/tehas-factory#5243).
#[test]
fn the_word_none_is_none_through_the_rows() {
    use tehas_adapter_api::shim;
    use tehas_ports::Standing;
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    let left = send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"none","user":{"id":7,"login":"acme-dev"}}"#),
    );
    assert_eq!(left, vec![true, true], "both reads left");
    let taken = g.credential_taken().expect("the pair took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(
        read,
        shim::StandingRead::Stands(Standing::None),
        "none is none"
    );
    assert_eq!(shim::standing_end(Standing::None, read), Ok(Standing::None));
    g.end();
}

/// A 200 permission answer whose level word is empty names no role: the
/// whole read is refused at the gate, not taken and read as none
/// (tehas-app/tehas-factory#5243).
#[test]
fn an_empty_level_on_an_ok_answer_refuses_whole() {
    use tehas_adapter_api::shim;
    use tehas_ports::{Outcome, Standing};
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    let left = send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"","user":{"id":7,"login":"acme-dev"}}"#),
    );
    assert!(!left[1], "the empty level is refused at the take");
    assert!(
        g.credential_unread(),
        "and the call reads unread to its caller"
    );
    let taken = g
        .credential_taken()
        .expect("the account row took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(
        read,
        shim::StandingRead::Unread,
        "the unread call reads no standing whatever the rows took before"
    );
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Err(Outcome::Unread(tehas_ports::Unread::Malformed)),
        "and the served word rides no row of a read the gate refused"
    );
    assert_eq!(
        shim::standing_end(Standing::None, read),
        Err(Outcome::Unread(tehas_ports::Unread::Malformed)),
        "the refusal stands beside an honest served word too"
    );
    g.end();
}

/// A row that says factory goes out under the factory's token or not at
/// all: the standing pair held at an origin that takes no credential
/// meets the refusal whole, never a bare outing under no token
/// (tehas-app/tehas-factory#5243).
#[test]
fn a_standing_pair_row_on_an_origin_of_no_credential_is_refused() {
    let mut reach = entry_reach();
    for row in reach.exact.iter_mut().filter(|r| r.is_standing()) {
        row.origin = s("web");
    }
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        None,
        Grant::with_reach(
            vec![
                Origin::new("api", "https://api.example.com", true, &["GET"], Body::None)
                    .expect("the api origin is exact"),
                Origin::new(
                    "web",
                    "https://github.example.com",
                    false,
                    &["GET", "POST"],
                    Body::None,
                )
                .expect("the web origin is exact"),
            ],
            &["X-Api-Version"],
            &["X-Request-Id"],
            reach,
        )
        .expect("the grant is made"),
        Limits::default(),
        FakeWire::default(),
        CredKeys {
            app: None,
            app_asks: 0,
        },
    );
    g.begin_entry(
        cred_call_under(
            "identity.standing",
            vec![
                entry_route("web", "GET", STANDING_ACCOUNT_PATH, None),
                entry_route("web", "GET", STANDING_PERMISSION_PATH, None),
            ],
        ),
        soon(),
    )
    .expect("the standing read begins at the origin of no credential");
    let mut values = cred_values();
    values.name = Some("7".to_string());
    g.arm_credential(values);
    g.wire_mut().script.push_back(Ok(ok(b"page")));
    let account = Outbound {
        origin: s("web"),
        ..get(STANDING_ACCOUNT_PATH, &[])
    };
    assert!(
        g.request(account).is_err(),
        "the armed factory row goes out under its token or not at all"
    );
    assert!(
        g.wire().seen.is_empty(),
        "the bare outing is refused, not sent"
    );
    g.end();
}

/// The end is the lower of the two words: the pair reads admin and the
/// component serves read, and the call ends read. The component's word
/// may lower the standing and never raise it
/// (tehas-app/tehas-factory#5243).
#[test]
fn the_served_word_may_lower_the_read_standing_and_never_raise_it() {
    use tehas_adapter_api::shim;
    use tehas_ports::Standing;
    let mut g = entry_gate(None);
    begin_standing(&mut g);
    let left = send_standing_pair(
        &mut g,
        br#"{"login":"acme-dev","id":7}"#,
        Some(br#"{"role":"admin","user":{"id":7,"login":"acme-dev"}}"#),
    );
    assert_eq!(left, vec![true, true], "both reads left");
    let taken = g.credential_taken().expect("the pair took its words");
    let read = shim::standing_of(
        &standing_pair_reach(),
        taken,
        7,
        None,
        g.credential_unread(),
    );
    assert_eq!(read, shim::StandingRead::Stands(Standing::Admin));
    assert_eq!(
        shim::standing_end(Standing::Read, read),
        Ok(Standing::Read),
        "the served read is the lower word of the two: it ends the call"
    );
    assert_eq!(
        shim::standing_end(Standing::Admin, read),
        Ok(Standing::Admin),
        "the served word equal to the rows' stands whole"
    );
    g.end();
}

// The gateway's question on the shipped entry (tehas-app/tehas-factory#5570):
// the gateway of tehas-industry decides by `filled` alone, and the hold
// beside it answers a bound segment by the same rule the host's fill
// keeps. These laws read the rows the release ships, each through the
// instance `acme/widgets`.

/// What stands on a path of the shipped entry: its rows, by their
/// records, the document and the root by their words.
fn shipped_stands(
    origin: &str,
    method: &str,
    class: tehas_ports::Class,
    path: &str,
) -> Vec<String> {
    entry_reach()
        .filled(
            "acme/widgets",
            class,
            &tehas_ports::Asked {
                origin,
                method,
                path,
                query: None,
            },
        )
        .iter()
        .map(|f| match f {
            tehas_ports::Fit::Exact(row) => row.record(),
            tehas_ports::Fit::Persisted => "the document".to_string(),
            tehas_ports::Fit::Root => "the root".to_string(),
        })
        .collect()
}

/// One wrong value for each kind a path of the entry uses, as the
/// shipped rows type them: it stands on nothing, and the good value of
/// each line keeps its row. The first line is the issue's own:
/// `/user/repos` on nothing, `/user/583231` on its row.
#[test]
fn one_wrong_value_of_each_kind_a_shipped_path_uses_stands_on_nothing() {
    let (factory, app, none) = (
        tehas_ports::Class::Factory,
        tehas_ports::Class::App,
        tehas_ports::Class::None,
    );
    for (class, origin, method, good, bad, row) in [
        (
            factory,
            "api",
            "GET",
            "/user/583231",
            "/user/repos",
            "GET /user/{id}",
        ),
        (
            factory,
            "api",
            "GET",
            "/users/octocat",
            "/users/-bad",
            "GET /users/{who}",
        ),
        (
            app,
            "api",
            "POST",
            "/app/installations/7/access_tokens",
            "/app/installations/x/access_tokens",
            "POST /app/installations/{grant}/access_tokens",
        ),
        (
            none,
            "api",
            "POST",
            "/app-manifests/abc123/conversions",
            "/app-manifests/a.b/conversions",
            "POST /app-manifests/{code}/conversions",
        ),
        (
            factory,
            "web",
            "GET",
            "/user-attachments/assets/abc123",
            "/user-attachments/assets/a~b",
            "GET /user-attachments/assets/{id}",
        ),
    ] {
        assert!(
            shipped_stands(origin, method, class, good).contains(&row.to_string()),
            "the good value of {row} stands: {good}"
        );
        assert!(
            shipped_stands(origin, method, class, bad).is_empty(),
            "one wrong value of {row} stands on nothing: {bad}"
        );
    }
}

/// The asset rows of the entry, each with a file of the shape the host
/// could send it: every one still fills.
#[test]
fn the_shipped_asset_rows_still_fill() {
    let (factory, none) = (tehas_ports::Class::Factory, tehas_ports::Class::None);
    for (class, origin, path, row) in [
        (
            factory,
            "web",
            "/user-attachments/files/7/report.txt",
            "GET /user-attachments/files/{no}/{file}",
        ),
        (
            factory,
            "web",
            "/user-attachments/assets/abc123",
            "GET /user-attachments/assets/{id}",
        ),
        (
            factory,
            "web",
            "/acme/widgets/files/7/report.txt",
            "GET /{owner}/{name}/files/{no}/{file}",
        ),
        (
            factory,
            "web",
            "/acme/widgets/assets/7/abc123",
            "GET /{owner}/{name}/assets/{no}/{id}",
        ),
        (none, "images", "/123/report.png", "GET /{uid}/{file}"),
        (
            none,
            "user-asset",
            "/123456789/photo.jpg",
            "GET /{no}/{file}",
        ),
        (
            none,
            "objects",
            "/github-production-repository-file-5c1aeb/7/123",
            "GET /github-production-repository-file-5c1aeb/{no}/{at}",
        ),
    ] {
        assert!(
            shipped_stands(origin, "GET", class, path).contains(&row.to_string()),
            "the asset of a good name stands on its row: {path}"
        );
    }
}

/// A file with a space: refused plain by the request itself, and
/// refused escaped as well, for no percent rides the kind that names
/// the file. The gate built no such path today, its own fill holding
/// the value to the kind.
#[test]
fn a_file_with_a_space_stands_on_nothing() {
    let factory = tehas_ports::Class::Factory;
    assert!(
        shipped_stands("web", "GET", factory, "/user-attachments/files/7/my file").is_empty(),
        "a plain space is refused by the request itself"
    );
    assert!(
        shipped_stands("web", "GET", factory, "/user-attachments/files/7/my%20file").is_empty(),
        "an escaped space is no byte of the file kind"
    );
}

/// A file with a tilde: under the kind that names the file a tilde is
/// a good byte, so report~1 stands on the file rows, its own and the
/// repository's. Beside it what the kind still keeps on none: an
/// escaped percent, an escaped slash, and the two dots alone; the
/// space of a file stands on none by the law above.
#[test]
fn a_file_with_a_tilde_stands_on_its_file_rows() {
    let factory = tehas_ports::Class::Factory;
    assert!(
        shipped_stands("web", "GET", factory, "/user-attachments/files/7/report~1")
            .contains(&"GET /user-attachments/files/{no}/{file}".to_string()),
        "the file kind takes the tilde, so report~1 stands on its row"
    );
    assert!(
        shipped_stands("web", "GET", factory, "/acme/widgets/files/7/report~1")
            .contains(&"GET /{owner}/{name}/files/{no}/{file}".to_string()),
        "so too the file of a repository"
    );
    for (bad, why) in [
        ("/user-attachments/files/7/report%251", "an escaped percent"),
        ("/user-attachments/files/7/report%2F1", "an escaped slash"),
        ("/user-attachments/files/7/..", "the two dots alone"),
    ] {
        assert!(
            shipped_stands("web", "GET", factory, bad).is_empty(),
            "{why} stands on no file row: {bad}"
        );
    }
}

/// The bots row of the pair: the literal behind the value rides the
/// segment the gateway sees, and the row of the literal stands on no
/// login that lacks it.
#[test]
fn a_login_with_the_bot_literal_stands_on_its_row() {
    let none = tehas_ports::Class::None;
    assert!(
        shipped_stands("api", "GET", none, "/users/octocat[bot]")
            .contains(&"GET /users/{bot}".to_string()),
        "the bot row stands behind its login and its literal"
    );
    assert!(
        !shipped_stands("api", "GET", none, "/users/octocat")
            .contains(&"GET /users/{bot}".to_string()),
        "the bot row holds no login that carries no literal"
    );
}

/// The rows a given address can reach (H15): each leaves over the path
/// the host renders from its template, filled by the same rule, so each
/// stands on its row before the gateway too.
#[test]
fn a_credential_row_stands_on_the_path_the_host_renders_it() {
    let (app, taken, none, factory) = (
        tehas_ports::Class::App,
        tehas_ports::Class::Taken,
        tehas_ports::Class::None,
        tehas_ports::Class::Factory,
    );
    for (class, origin, method, path, row) in [
        (
            app,
            "api",
            "GET",
            "/repos/acme/widgets/installation",
            "GET /repos/{owner}/{name}/installation",
        ),
        (
            app,
            "api",
            "POST",
            "/app/installations/7/access_tokens",
            "POST /app/installations/{grant}/access_tokens",
        ),
        (app, "api", "GET", "/app", "GET /app"),
        (
            app,
            "api",
            "GET",
            "/app/installations",
            "GET /app/installations",
        ),
        (
            none,
            "api",
            "GET",
            "/users/octocat[bot]",
            "GET /users/{bot}",
        ),
        (
            none,
            "web",
            "POST",
            "/login/oauth/access_token",
            "POST /login/oauth/access_token",
        ),
        (taken, "api", "GET", "/user", "GET /user"),
        (
            none,
            "api",
            "POST",
            "/app-manifests/abc123/conversions",
            "POST /app-manifests/{code}/conversions",
        ),
        (
            factory,
            "api",
            "GET",
            "/repos/acme/widgets/collaborators/octocat/permission",
            "GET /repos/{owner}/{name}/collaborators/{account-login}/permission",
        ),
        (none, "api", "GET", "/users/octocat", "GET /users/{group}"),
    ] {
        assert!(
            shipped_stands(origin, method, class, path).contains(&row.to_string()),
            "the rendered path of a credential row stands on it: {path}"
        );
    }
}

/// One good value of every kind a row names fills every row of the
/// shipped entry: the instance's own words for its braces, the literal
/// behind a value where a row carries one. No row goes silent.
#[test]
fn every_shipped_row_stands_on_one_good_value_of_every_kind_it_names() {
    let r = entry_reach();
    for row in &r.exact {
        let mut path = String::new();
        for seg in row.path.split('/').filter(|s| !s.is_empty()) {
            path.push('/');
            let Some(name) = seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
                path.push_str(seg);
                continue;
            };
            let v = row
                .vars
                .get(name)
                .expect("every brace of the entry names a variable");
            if v.source == tehas_ports::reach::Source::Instance {
                path.push_str(if name == "owner" { "acme" } else { "widgets" });
                continue;
            }
            path.push_str(&good_value(&v.ty));
            if let Some(a) = &v.after {
                path.push_str(a);
            }
        }
        let asked = tehas_ports::Asked {
            origin: &row.origin,
            method: &row.method,
            path: &path,
            query: None,
        };
        assert!(
            r.filled("acme/widgets", row.credential, &asked)
                .iter()
                .any(|f| matches!(f, tehas_ports::Fit::Exact(x) if x.record() == row.record())),
            "the row {} goes silent on {path:?}",
            row.record()
        );
    }
}

/// The house word for one good value of each kind a row names: a kind
/// the entry speaks that holds none says so by name.
fn good_value(ty: &str) -> String {
    let kind = ty.strip_suffix('?').unwrap_or(ty);
    if kind
        .strip_prefix("text(")
        .and_then(|k| k.strip_suffix(')'))
        .is_some()
    {
        return "widgets".to_string();
    }
    match kind {
        "number" | "cursor" => "7",
        "bigid" => "1234567890",
        "sha" => "0123456789abcdef0123456789abcdef01234567",
        "ref" => "main",
        "tag" => "v2",
        "filename" => ".env.example",
        "label" => "ready",
        "login" => "octocat",
        "datetime" => "2026-12-19T00:00:00Z",
        "bool" => "true",
        "word" => "widgets",
        "code" => "abc123",
        "client" => "Iv1.abc123",
        "link" => "https://example.com/a",
        other => panic!("the entry names a kind the law has no good value for: {other}"),
    }
    .to_string()
}

/// The instance words of the entry: the owner and the name fill their
/// rows as the instance speaks them, in shapes no kind word admits.
#[test]
fn the_instance_words_fill_their_shipped_rows_in_their_own_shapes() {
    assert!(
        !tehas_ports::reach::login_ok("-acme-") && !tehas_ports::reach::tag_ok("wid~g.et"),
        "the shapes below are ones no kind word admits"
    );
    let r = entry_reach();
    for (origin, method, class, path, row) in [
        (
            "api",
            "GET",
            tehas_ports::Class::App,
            "/repos/-acme-/wid~g.et/installation",
            "GET /repos/{owner}/{name}/installation",
        ),
        (
            "web",
            "GET",
            tehas_ports::Class::Factory,
            "/-acme-/wid~g.et/files/7/report.txt",
            "GET /{owner}/{name}/files/{no}/{file}",
        ),
    ] {
        let asked = tehas_ports::Asked {
            origin,
            method,
            path,
            query: None,
        };
        assert!(
            r.filled("-acme-/wid~g.et", class, &asked)
                .iter()
                .any(|f| matches!(f, tehas_ports::Fit::Exact(x) if x.record() == row)),
            "the owner and the name fill the row in their own shapes: {path}"
        );
    }
}
