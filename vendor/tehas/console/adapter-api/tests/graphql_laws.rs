//! The laws of the persisted GraphQL operations at `http.request`
//! (docs/specs/2026-11-25-plugins-2.0.0-operator.md, 10.3): the adapter
//! names an operation of the port call in flight and gives no variable,
//! and the host sends the text it holds with every variable filled, the
//! repository from the instance and the rest from the port call's typed
//! arguments. Each law runs through the host function on a wire held in
//! memory, so what reaches the wire is what the gate sent, and a refused
//! request leaves nothing on it.

use std::collections::VecDeque;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use tehas_adapter_api::bindings::tehas::adapter::http::{Answer, Error, Host, Outbound, Rule};
use tehas_adapter_api::http::grant::{
    Body, Call, Credential, Grant, Kind, Limits, Operation, Origin, Route, Type, Var,
};
use tehas_adapter_api::http::wire::{Decision, Fault, Incoming, Keys, Outgoing, Wire};
use tehas_adapter_api::http::{Begin, Gate};
use tehas_adapter_api::words::{Cause, Stamp};
use tehas_ports::{At, Scope, Secret, Sent, Token};

const EXTRAS: &str = "query TicketExtras($owner: String!, $name: String!, $number: Int!) { repository(owner: $owner, name: $name) { issue(number: $number) { id title } } }";

const LABELS: &str = "query Labels($owner: String!, $name: String!) { repository(owner: $owner, name: $name) { labels(first: 100) { nodes { ...L } } } } fragment L on Label { name }";

const LABEL_ADD: &str = "mutation LabelAdd($labelable: ID!, $labels: [ID!]!) { addLabelsToLabelable(input: {labelableId: $labelable, labelIds: $labels}) { clientMutationId } }";

/// The path of the reach's persisted document: the endpoint word the gate
/// reads, named once so no law writes it whole again.
const GQL: &str = "/graphql";

#[derive(Default)]
struct FakeWire {
    seen: Vec<Vec<u8>>,
    /// The URL of each request sent.
    urls: Vec<String>,
    /// The answers given before the plain one, in order.
    script: VecDeque<Incoming>,
    /// Whether it stands as the way through an industry's gateway.
    upstream: bool,
}

impl Wire for FakeWire {
    fn send(&mut self, out: &Outgoing<'_>) -> Result<Incoming, Fault> {
        self.seen
            .push(out.body.map(<[u8]>::to_vec).unwrap_or_default());
        self.urls.push(out.url.to_string());
        Ok(self.script.pop_front().unwrap_or(Incoming {
            status: 200,
            headers: vec![],
            body: b"{\"data\":{}}".to_vec(),
            peer: None,
        }))
    }
    fn upstream(&self) -> bool {
        self.upstream
    }
}

struct FakeKeys;

impl Keys for FakeKeys {
    fn stamp(&self) -> Stamp {
        Stamp {
            request: Some([9; 16]),
            scope: Some(Scope::Full),
            port: None,
            resolved: vec![(s("api.example.com"), vec![[192, 0, 2, 1].into()])],
        }
    }
    fn factory(&mut self, _call: &str, _by: std::time::Instant) -> Option<Token> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        Some(Token::new(Secret::new("factory"), At::new(now + 3600)))
    }
    fn secret_in(&self, _bytes: &[u8]) -> bool {
        false
    }
    fn longest_secret(&self) -> usize {
        0
    }
}

fn s(v: &str) -> String {
    v.to_string()
}

fn sum(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn op_new(name: &str, kind: Kind, sha: &str, text: &str) -> Result<Operation, String> {
    Operation::new(name, kind, sha, text, &search())
}

fn op(name: &str, kind: Kind, text: &str) -> Operation {
    op_new(name, kind, &sum(text), text).unwrap()
}

/// The search the operations and routes are judged against: one
/// repository's issues, its words and key named once, here and nowhere
/// else. The gate reads the same words the reach holds.
fn search() -> tehas_ports::Search {
    let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    tehas_ports::Search {
        scope: s("repo"),
        plain: words(&["is", "label", "in", "state", "no", "sort"]),
        dated: words(&["closed", "created", "updated"]),
        refused: vec![],
        field: Some(s("search")),
        argument: Some(s("query")),
        key: Some(s("q")),
        order: Some(
            [
                (
                    s("sort"),
                    words(&["created", "updated", "created-asc", "updated-desc"]),
                ),
                (s("order"), words(&["asc", "desc"])),
            ]
            .into_iter()
            .collect(),
        ),
    }
}

/// How an answer is taken apart: the fields the host reads by name, so
/// that a persisted document may be reached at all.
fn answers() -> tehas_ports::Answers {
    use std::collections::BTreeMap;
    use tehas_ports::{AnswerIdentity, AnswerRoot, Answers};
    let words = |list: &[&str]| list.iter().map(|w| w.to_string()).collect::<Vec<_>>();
    Answers {
        data: s("data"),
        roots: [
            (s("nodes"), AnswerRoot::Own),
            (s("edges"), AnswerRoot::Found),
        ]
        .into_iter()
        .collect::<BTreeMap<_, _>>(),
        identity: AnswerIdentity {
            at: words(&["id"]),
            number: s("number"),
            name: s("name"),
        },
        references: words(&["repository"]),
        accounts: words(&["login"]),
        account_keys: words(&["user"]),
        self_keys: words(&["viewer"]),
        stub_keys: vec![],
        bare_keys: vec![],
        connection: words(&["pager"]),
        items: s("nodes"),
        linked: words(&["label"]),
        cut: Some(s("truncated")),
    }
}

/// The reach the gate judges on: the repository's root, the persisted
/// document at the endpoint, the search beside them, and the answers.
/// The laws and the gate read this one table.
fn reach() -> tehas_ports::Reach {
    tehas_ports::Reach {
        roots: vec![tehas_ports::Root {
            origin: s("api"),
            path: s("/workspaces/{owner}/{name}"),
            barred: vec![],
        }],
        locators: vec![],
        exact: vec![],
        chosen: vec![],
        persisted: Some(tehas_ports::Persisted {
            origin: s("api"),
            path: s(GQL),
        }),
        search: Some(search()),
        authored: None,
        answers: Some(answers()),
        headers: Default::default(),
    }
}

fn grant() -> Grant {
    Grant::with_reach(
        vec![Origin::new(
            "api",
            "https://api.example.com",
            true,
            &["GET", "POST"],
            Body::Bounded(8192),
        )
        .unwrap()],
        &[],
        &[],
        reach(),
    )
    .unwrap()
}

/// `owner` and `name`, which the host fills from the instance.
fn repo() -> Vec<(String, Var)> {
    vec![
        (s("owner"), Var::Instance(s("acme"))),
        (s("name"), Var::Instance(s("widgets"))),
    ]
}

/// The variable `name`, which the host fills with `value` of `ty`, the
/// port call's argument.
fn arg(name: &str, ty: Type, value: &str) -> (String, Var) {
    (s(name), Var::Argument(ty, Some(s(value))))
}

/// The graphql route of `operation`, each of its variables filled by the
/// host as `vars` say.
fn route(operation: Operation, write: bool, vars: Vec<(String, Var)>) -> Route {
    Route {
        origin: s("api"),
        method: s("POST"),
        path: s("/operations"),
        vars,
        query: vec![],
        body: Some(4096),
        write,
        idempotent: false,
        persisted: Some(operation),
    }
}

/// The route of `TicketExtras`, for the ticket 7.
fn extras() -> Route {
    let mut vars = repo();
    vars.push(arg("number", Type::Number, "7"));
    route(op("TicketExtras", Kind::Query, EXTRAS), false, vars)
}

/// The route of `Labels`.
fn labels() -> Route {
    route(op("Labels", Kind::Query, LABELS), false, repo())
}

/// The route of `LabelAdd`, on a write route or not.
fn label_add(write: bool) -> Route {
    route(
        op("LabelAdd", Kind::Mutation, LABEL_ADD),
        write,
        vec![
            arg("labelable", Type::Text(64), "I_1"),
            (s("labels"), Var::Arguments(Type::Text(64), vec![s("L_1")])),
        ],
    )
}

/// The body the adapter sends for the operation `name`: its name, and no
/// variable.
fn named(name: &str) -> String {
    serde_json::json!({"operation": name, "variables": {}}).to_string()
}

fn call(routes: Vec<Route>, writes: u32) -> Call {
    Call {
        method: s("tickets.extras"),
        credential: Credential::Factory,
        routes,
        writes,
    }
}

/// A read call of the two queries.
fn reads() -> Call {
    call(vec![extras(), labels()], 0)
}

/// A gate of the instance repository `acme/widgets`.
fn gate() -> Gate<FakeWire, FakeKeys> {
    gate_of(Some("acme/widgets"))
}

/// A gate of the instance repository `repository`.
fn gate_of(repository: Option<&str>) -> Gate<FakeWire, FakeKeys> {
    Gate::new(
        "adapter",
        "tehas-tehas",
        repository,
        grant(),
        Limits::default(),
        FakeWire::default(),
        FakeKeys,
    )
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

fn post(body: &str) -> Outbound {
    Outbound {
        origin: s("api"),
        method: s("POST"),
        path: s("/operations"),
        args: vec![],
        query: vec![],
        headers: vec![(s("Content-Type"), s("application/json"))],
        body: Some(body.as_bytes().to_vec()),
    }
}

fn refused(r: Result<Answer, Error>) -> Rule {
    match r {
        Err(Error::Refused(rule)) => rule,
        other => panic!("not refused: {other:?}"),
    }
}

/// The request was refused before its first byte, and recorded so.
fn nothing_sent(g: &Gate<FakeWire, FakeKeys>, rule: Rule) {
    assert!(g.wire().seen.is_empty(), "sent: {:?}", g.wire().seen);
    let last = g.records().last().expect("a record");
    assert_eq!(last.decision, Decision::Refused(rule));
}

/// The JSON text at `at` in the body of the `k`th request sent, `null`
/// where it has none.
fn sent(g: &Gate<FakeWire, FakeKeys>, k: usize, at: &str) -> String {
    let body: serde_json::Value = serde_json::from_slice(&g.wire().seen[k]).expect("a JSON body");
    body.pointer(at)
        .map_or_else(|| s("null"), ToString::to_string)
}

/// `v` as JSON text.
fn js(v: impl serde::Serialize) -> String {
    serde_json::to_string(&v).unwrap()
}

#[test]
fn a_named_operation_goes_out_as_the_hosts_text_with_its_repository() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    g.request(post(&named("TicketExtras"))).unwrap();
    g.request(post(&named("Labels"))).unwrap();
    assert_eq!(sent(&g, 0, "/query"), js(EXTRAS));
    assert_eq!(sent(&g, 0, "/operationName"), js("TicketExtras"));
    assert_eq!(
        sent(&g, 0, "/variables"),
        js(serde_json::json!({"owner": "acme", "name": "widgets", "number": 7}))
    );
    assert_eq!(sent(&g, 1, "/query"), js(LABELS));
    assert_eq!(
        sent(&g, 1, "/variables"),
        js(serde_json::json!({"owner": "acme", "name": "widgets"}))
    );
    assert_eq!(g.wire().seen.len(), 2);
}

#[test]
fn an_unknown_operation_is_refused() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    for name in ["Viewer", "ticketextras", "TicketExtras ", ""] {
        assert_eq!(
            refused(g.request(post(&named(name)))),
            Rule::Route,
            "{name:?}"
        );
        nothing_sent(&g, Rule::Route);
    }
    for body in [
        r#"{"operation":7,"variables":{}}"#,
        r#"{"variables":{}}"#,
        r#"{"operationName":"TicketExtras","variables":{}}"#,
    ] {
        assert_eq!(refused(g.request(post(body))), Rule::Body, "{body}");
        nothing_sent(&g, Rule::Body);
    }
}

/// An operation is held to the hash of its text when it is made: a text
/// one byte longer is another document.
#[test]
fn an_operation_whose_text_differs_from_its_hash_is_never_made() {
    assert!(op_new("TicketExtras", Kind::Query, &sum(EXTRAS), EXTRAS).is_ok());
    let longer = format!("{EXTRAS} ");
    assert!(op_new("TicketExtras", Kind::Query, &sum(EXTRAS), &longer).is_err());
    assert!(op_new("Other", Kind::Query, &sum(EXTRAS), EXTRAS).is_err());
}

/// A mutation is no read: a read call may not hold one, a write call may
/// not hold one on a read route, and in a read call a mutation's name is
/// an operation the call does not have.
#[test]
fn a_mutation_in_a_read_call_is_refused() {
    assert!(op_new("LabelAdd", Kind::Query, &sum(LABEL_ADD), LABEL_ADD).is_err());
    assert!(op_new("TicketExtras", Kind::Mutation, &sum(EXTRAS), EXTRAS).is_err());
    let mut g = gate();
    let read = call(vec![label_add(true)], 0);
    assert!(matches!(
        g.begin(read, soon(), None),
        Err(Begin::Invalid(_))
    ));
    let on_a_read_route = call(vec![label_add(false)], 1);
    assert!(matches!(
        g.begin(on_a_read_route, soon(), None),
        Err(Begin::Invalid(_))
    ));
    let query_on_a_write_route = call(
        vec![Route {
            write: true,
            ..extras()
        }],
        1,
    );
    assert!(matches!(
        g.begin(query_on_a_write_route, soon(), None),
        Err(Begin::Invalid(_))
    ));
    g.begin(reads(), soon(), None).unwrap();
    let body = named("LabelAdd");
    assert_eq!(refused(g.request(post(&body))), Rule::Route);
    nothing_sent(&g, Rule::Route);
    g.end();
    g.begin(call(vec![label_add(true)], 1), soon(), None)
        .unwrap();
    g.request(post(&body)).unwrap();
    assert_eq!(sent(&g, 0, "/query"), js(LABEL_ADD));
    assert_eq!(
        sent(&g, 0, "/variables"),
        js(serde_json::json!({"labelable": "I_1", "labels": ["L_1"]}))
    );
}

/// A call that holds a query and a mutation on one path is refused: a
/// request is charged by its path, so the two would be one class.
#[test]
fn a_call_that_mixes_a_query_and_a_mutation_on_one_path_is_refused() {
    let mut g = gate();
    let mixed = call(vec![extras(), label_add(true)], 1);
    assert!(matches!(
        g.begin(mixed, soon(), None),
        Err(Begin::Invalid(_))
    ));
    let plain = Route {
        persisted: None,
        vars: vec![],
        ..extras()
    };
    let beside = call(vec![extras(), plain], 0);
    assert!(matches!(
        g.begin(beside, soon(), None),
        Err(Begin::Invalid(_))
    ));
    let twice = call(vec![extras(), extras()], 0);
    assert!(matches!(
        g.begin(twice, soon(), None),
        Err(Begin::Invalid(_))
    ));
    assert!(g.wire().seen.is_empty());
}

/// The host fills the repository: the adapter's `owner` and `name`, and
/// any variable named like a repository's locator, are refused, another
/// repository's and this one's alike, as is any variable at all.
#[test]
fn another_repositorys_owner_and_name_are_refused() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    for vars in [
        r#"{"owner":"evil","name":"widgets","number":7}"#,
        r#"{"name":"secrets","number":7}"#,
        r#"{"owner":"acme","number":7}"#,
        r#"{"repo":"evil/secrets","number":7}"#,
        r#"{"repository":"evil/secrets","number":7}"#,
        r#"{"repositoryId":"R_1","number":7}"#,
        r#"{"nameWithOwner":"evil/secrets","number":7}"#,
        r#"{"repository_id":"R_1","number":7}"#,
        r#"{"Owner":"evil","number":7}"#,
        r#"[{"number":7}]"#,
        r#""evil/secrets""#,
        "null",
    ] {
        let body = format!(r#"{{"operation":"TicketExtras","variables":{vars}}}"#);
        assert_eq!(refused(g.request(post(&body))), Rule::Body, "{vars}");
        nothing_sent(&g, Rule::Body);
    }
    g.request(post(&named("TicketExtras"))).unwrap();
    assert_eq!(sent(&g, 0, "/variables/owner"), js("acme"));
    assert_eq!(sent(&g, 0, "/variables/name"), js("widgets"));
}

/// A variable the host fills is the host's whatever its name: the adapter
/// giving it is refused, not overwritten, the port call's argument as the
/// instance's.
#[test]
fn a_variable_the_host_fills_is_never_the_adapters() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    for vars in [r#"{"number":8}"#, r#"{"number":7}"#, r#"{"number":"7"}"#] {
        let body = format!(r#"{{"operation":"TicketExtras","variables":{vars}}}"#);
        assert_eq!(refused(g.request(post(&body))), Rule::Body, "{vars}");
        nothing_sent(&g, Rule::Body);
    }
    g.request(post(&named("TicketExtras"))).unwrap();
    assert_eq!(sent(&g, 0, "/variables/number"), "7");
}

/// The adapter never sends a document: a body that carries one, beside
/// the name or instead of it, is refused, and so is a document of two
/// operations, which no operation can be made of.
#[test]
fn a_document_of_two_operations_is_refused() {
    let two = format!("{EXTRAS} query Other {{ viewer {{ login }} }}");
    assert!(op_new("TicketExtras", Kind::Query, &sum(&two), &two).is_err());
    let with_a_mutation = format!("{EXTRAS} {LABEL_ADD}");
    assert!(op_new(
        "TicketExtras",
        Kind::Query,
        &sum(&with_a_mutation),
        &with_a_mutation
    )
    .is_err());
    let anonymous = "{ viewer { login } }";
    assert!(op_new("Viewer", Kind::Query, &sum(anonymous), anonymous).is_err());
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    for body in [
        serde_json::json!({ "operation": "TicketExtras", "variables": {}, "query": two }),
        serde_json::json!({ "operation": "TicketExtras", "variables": {}, "query": EXTRAS }),
        serde_json::json!({ "query": two, "variables": {} }),
        serde_json::json!({ "operation": "TicketExtras", "variables": {}, "operationName": "Other" }),
        serde_json::json!({ "operation": "TicketExtras", "variables": {}, "extensions": {} }),
    ] {
        assert_eq!(
            refused(g.request(post(&body.to_string()))),
            Rule::Body,
            "{body}"
        );
        nothing_sent(&g, Rule::Body);
    }
}

/// A batch, an array of operations, is no body the host takes; nor is a
/// body that is not one JSON object, or none at all.
#[test]
fn a_batched_body_is_refused() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    let mut none = post("");
    none.body = None;
    assert_eq!(refused(g.request(none)), Rule::Body);
    nothing_sent(&g, Rule::Body);
    for body in [
        r#"[{"operation":"TicketExtras","variables":{"number":7}},{"operation":"Labels"}]"#,
        r#"[{"operation":"TicketExtras","variables":{"number":7}}]"#,
        r#"[]"#,
        r#""TicketExtras""#,
        r#"{"operation":"TicketExtras"} {"operation":"Labels"}"#,
        "",
        "not json",
    ] {
        assert_eq!(refused(g.request(post(body))), Rule::Body, "{body}");
        nothing_sent(&g, Rule::Body);
    }
}

/// A subscription is no operation the host makes, of either type.
#[test]
fn a_subscription_is_refused() {
    let sub = "subscription Events($owner: String!) { events(owner: $owner) { id } }";
    for kind in [Kind::Query, Kind::Mutation] {
        assert!(op_new("Events", kind, &sum(sub), sub).is_err());
    }
    let hidden = format!("{EXTRAS} {sub}");
    assert!(op_new("TicketExtras", Kind::Query, &sum(&hidden), &hidden).is_err());
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    assert_eq!(refused(g.request(post(&named("Events")))), Rule::Route);
    nothing_sent(&g, Rule::Route);
}

/// What the host parses passes where GraphQL allows it: aliases,
/// fragments, directives on fields, strings holding brackets and quotes,
/// a block string. A comment, an operation named twice or text that does
/// not close does not.
#[test]
fn aliases_fragments_and_strings_pass_and_broken_text_does_not() {
    for (name, text) in [
        (
            "A",
            "query A { s0: issue(number: 1) @include(if: true) { n } }",
        ),
        (
            "A",
            "query A { ...F } fragment F on Query { viewer { login } }",
        ),
        ("A", "query A { a(b: \"{ ) } mutation M { x }\") { c } }"),
        (
            "A",
            "query A { a(b: \"\"\" } \" mutation M { x } \"\"\") { c } }",
        ),
        ("A", "query A($x: [String!] = [\"a\"]) { a(x: $x) { c } }"),
    ] {
        assert!(
            op_new(name, Kind::Query, &sum(text), text).is_ok(),
            "{text}"
        );
    }
    for text in [
        "query A { a # } mutation M { x }\n }",
        "query A { a # c\n }",
        "query A { a(b: 1} )",
        "query A { a(b: [1)] }",
        "query A { a } fragment F on Query { b } query A { a }",
        "query A { a } mutation A { a }",
        "query A { a ",
        "query A { a } }",
        "query A { a(b: \"x) }",
        "query A { a(b: \"\"\"x) }",
        "query A @live { a }",
        "query A B { a }",
        "query A { a } junk",
        "query A [x] { a }",
        "query A (x) (y) { a }",
        "query A ( mutation B { x } ) { a }",
        "query A { a } ( subscription S { e } )",
        "query A { a } [x]",
        "query (x) A { a }",
        "query A { a } (x)",
        "fragment F on Query (x) { a } query A { a }",
        "",
    ] {
        assert!(
            op_new("A", Kind::Query, &sum(text), text).is_err(),
            "{text}"
        );
    }
}

/// Our repository's search, its quoted words of letters beyond ASCII and
/// of ASCII marks that are refused outside quotes.
const OURS_ABROAD: &str =
    "repo:acme/widgets is:issue in:title \"h\u{e9}llo\" \"\u{65e5}\u{672c}\" \"don't\" \"a<b>c|[d]\"";

const SEARCH: &str = "query SearchIssues($q: String!, $first: Int!) { hits: search(type: ISSUE, first: $first, query: $q) { issueCount } }";

/// The search's route, its query `q` as the port call gives it.
fn search_route(q: Var) -> Route {
    route(
        op("SearchIssues", Kind::Query, SEARCH),
        false,
        vec![(s("q"), q), arg("first", Type::Number, "5")],
    )
}

/// A read call of the search for `q`.
fn searches(q: &str) -> Call {
    call(
        vec![search_route(Var::Argument(Type::Text(256), Some(s(q))))],
        0,
    )
}

/// What a gate of the repository `acme/widgets` answers a search for
/// `q`, and whether it sent it.
fn search_for(q: &str) -> Result<(), Rule> {
    search_by(Var::Argument(Type::Text(256), Some(s(q))))
}

/// As [`search_for`], the query filled as `q` says.
fn search_by(q: Var) -> Result<(), Rule> {
    let mut g = gate();
    g.begin(call(vec![search_route(q.clone())], 0), soon(), None)
        .unwrap();
    match g.request(post(&named("SearchIssues"))) {
        Ok(_) => {
            if let Var::Argument(_, Some(q)) = q {
                assert_eq!(sent(&g, 0, "/variables/q"), js(&q));
            }
            Ok(())
        }
        Err(e) => {
            let rule = refused(Err(e));
            nothing_sent(&g, rule);
            Err(rule)
        }
    }
}

/// The search strings that ask another repository's issues, or more than
/// this one's, or that the host cannot read as one repository's.
const WIDER: [&str; 64] = [
    "repo:evil/secrets is:issue",
    "is:issue repo:evil/secrets",
    "repo:acme/widgets-evil is:issue",
    "repo:acme/widgets/extra is:issue",
    "repo:acme/widgets,evil/secrets is:issue",
    "repo:\"acme/widgets\" is:issue",
    "repo:\"evil/secrets\" is:issue",
    "-repo:acme/widgets is:issue",
    "REPO:evil/secrets repo:acme/widgets",
    "repo:acme/widgets OR is:open",
    "repo:acme/widgets or label:x",
    "repo:acme/widgets NOT is:open",
    "repo:acme/widgets (is:open)",
    "repo:acme/widgets\tis:issue",
    "repo:acme/widgets\nrepo:evil/secrets",
    "repo:acme/widgets\u{a0}repo:evil/secrets",
    "repo:acme/widgets+repo:evil/secrets",
    "repo:acme/widgets%20repo:evil/secrets",
    "repo:acme/widgets is:issue \"open",
    "repo:acme/widgets label:\"a\\\" repo:evil/secrets \\\"b\"",
    "repo:acme/widgets label:x:repo:evil/secrets",
    "repo:acme/widgets \"x\"repo:evil/secrets",
    "repo:acme/widgets owner:evil",
    "repo:acme/widgets fork:true",
    "repo:acme/widgets :evil",
    "repo:",
    "repo:acme",
    "\"repo:acme/widgets\" is:issue",
    "",
    "repo:acme/widgets a\"b repo:evil/secrets c\"",
    "repo:acme/widgets label:\"x\"y\" repo:evil/secrets \"",
    "repo:acme/widgets is:issue\" repo:evil/secrets \"",
    "repo:acme/widgets label:a\"b repo:evil/secrets \"c",
    "repo:acme/widgets sort:x\"y repo:evil/secrets\"",
    "repo:acme/widgets created:\"x\"repo:evil/secrets",
    "repo:acme/widgets created:repo:evil/secrets",
    "repo:acme/widgets created:x:repo:evil/secrets",
    "repo:acme/widgets created:2020,repo:evil/secrets",
    "repo:acme/widgets \"a\",repo:evil/secrets",
    "repo:acme/widgets label:\"x\u{a0}repo:evil/secrets\"",
    "repo:acme/widgets \"x\u{2028}repo:evil/secrets\"",
    "repo:acme/widgets \"a\u{feff}b\"",
    "repo:acme/widgets \"a\u{201d} repo:evil/secrets \u{201c}b\"",
    "repo:acme/widgets \"x\u{201d} repo:evil/secrets \u{201c}y\"",
    "repo:acme/widgets \"x\u{ff02} repo:evil/secrets \u{ff02}y\"",
    "repo:acme/widgets \"x\u{2033} repo:evil/secrets \u{2033}y\"",
    "repo:acme/widgets \"x\u{2019}y\"",
    "repo:acme/widgets \"x\u{180e}repo:evil/secrets\"",
    "repo:acme/widgets \"x\u{ad}y\"",
    "repo:acme/widgets \"x\u{3164}y\"",
    "repo:acme/widgets \"x\u{115f}y\"",
    "repo:acme/widgets \"x\u{ffa0}y\"",
    "repo:acme/widgets \"x\u{17b4}y\"",
    "repo:acme/widgets \"x\u{e0020}y\"",
    "repo:acme/widgets \"x\u{e0100}y\"",
    "repo:acme/widgets |",
    "repo:acme/widgets x|y",
    "repo:acme/widgets [repo:evil/secrets]",
    "repo:acme/widgets {x}",
    "repo:acme/widgets <x",
    "repo:acme/widgets x>",
    "repo:acme/widgets 'x'",
    "repo:acme/widgets \"a\\b\"",
    "repo:acme/widgets a\\b",
];

/// Texts that search with anything but one variable as the `query` of
/// `search`: a string in the text, a block string, a `search` or a
/// `query` split by a character GraphQL ignores, no `query`, two, or a
/// variable with a default, its `$` spaced from its name or not. The
/// adapter host's own gate laws run the same.
const HIDDEN: [&str; 10] = [
    "query S { search(type: ISSUE, query: \"repo:evil/secrets\", first: 5) { issueCount } }",
    "query S { search(type: ISSUE, query: \"\"\"repo:evil/secrets\"\"\", first: 5) { issueCount } }",
    "query S { search\u{feff}(type: ISSUE, query: \"repo:evil/secrets\", first: 5) { issueCount } }",
    "query S { search(type: ISSUE, query\u{feff}: \"repo:evil/secrets\", first: 5) { issueCount } }",
    "query S { search(type: ISSUE, first: 5) { issueCount } }",
    "query S($q: String!) { search(type: ISSUE, query: $q, query: \"repo:evil/secrets\", first: 5) { issueCount } }",
    "query S($q: String = \"repo:evil/secrets\") { search(type: ISSUE, query: $q, first: 5) { issueCount } }",
    "query S($q: String!) { search(type: ISSUE, query: $q, first: 5) { issueCount } a: search(type: ISSUE, query: \"repo:evil/secrets\", first: 5) { issueCount } }",
    "query S($ q: String = \"repo:evil/secrets\") { search(type: ISSUE, query: $q, first: 5) { issueCount } }",
    "query S($,q: String = \"repo:evil/secrets\") { search(type: ISSUE, query: $q, first: 5) { issueCount } }",
];

/// A search whose string is not the adapter's one variable cannot be held
/// to the repository: the host makes no operation of its text. A
/// character outside a string that is not printable ASCII or GraphQL's
/// whitespace is refused anywhere. One variable, however it is spaced,
/// and such a character inside a string pass.
#[test]
fn a_search_given_any_way_but_one_variable_is_refused() {
    for text in HIDDEN {
        assert!(
            op_new("S", Kind::Query, &sum(text), text).is_err(),
            "{text:?}"
        );
    }
    for text in [
        "query A { a\u{feff} }",
        "query A { a\u{a0}b }",
        "query A\u{2028}{ a }",
    ] {
        assert_eq!(
            op_new("A", Kind::Query, &sum(text), text),
            Err(s("A: a character GraphQL skips or does not take")),
            "{text:?}"
        );
    }
    for text in [
        SEARCH,
        "query S($q: String!) {\n\tsearch ,(query:$q,type: ISSUE) { issueCount }\r\n}",
        "query S($q: String!) { a(b: \"\u{feff}\u{a0}\") search(query: $q, type: ISSUE) { issueCount } }",
    ] {
        let name = if text == SEARCH { "SearchIssues" } else { "S" };
        assert!(
            op_new(name, Kind::Query, &sum(text), text).is_ok(),
            "{text:?}"
        );
    }
}

/// A search string names the handle's repository: one with another
/// repository in it is not sent.
#[test]
fn another_repository_in_a_search_string_is_refused() {
    for q in ["repo:evil/secrets is:issue", "is:issue repo:evil/secrets"] {
        assert_eq!(search_for(q), Err(Rule::Body), "{q}");
    }
    for q in WIDER {
        assert_eq!(search_for(q), Err(Rule::Body), "{q:?}");
    }
}

/// A search string with no repository searches every repository the
/// token sees: it is not sent, and nor is a search the call gives as a
/// null, a number or a list, or the adapter as its own variable.
#[test]
fn a_search_string_with_no_repository_is_refused() {
    for q in [
        "is:issue",
        "is:issue label:\"repo:acme/widgets\"",
        "widgets",
    ] {
        assert_eq!(search_for(q), Err(Rule::Body), "{q}");
    }
    for q in [
        Var::Argument(Type::Text(256), None),
        Var::Argument(Type::Number, Some(s("7"))),
        Var::Arguments(Type::Text(256), vec![s("repo:acme/widgets")]),
    ] {
        assert_eq!(search_by(q.clone()), Err(Rule::Body), "{q:?}");
    }
    let mut g = gate();
    g.begin(searches("repo:acme/widgets"), soon(), None)
        .unwrap();
    let body = r#"{"operation":"SearchIssues","variables":{"q":"repo:acme/widgets"}}"#;
    assert_eq!(refused(g.request(post(body))), Rule::Body);
    nothing_sent(&g, Rule::Body);
}

/// Two repository qualifiers search both: one ours and one not is refused,
/// and so is ours twice.
#[test]
fn a_search_string_with_two_repositories_is_refused() {
    for q in [
        "repo:acme/widgets repo:evil/secrets is:issue",
        "repo:evil/secrets repo:acme/widgets",
        "repo:acme/widgets repo:acme/widgets",
    ] {
        assert_eq!(search_for(q), Err(Rule::Body), "{q}");
    }
}

/// An `org:` or `user:` qualifier scopes a search to an account's
/// repositories: it is refused beside our repository and alone.
#[test]
fn an_org_or_user_qualifier_in_a_search_string_is_refused() {
    for q in [
        "repo:acme/widgets org:evil",
        "repo:acme/widgets user:evil",
        "org:acme is:issue",
        "user:acme is:issue",
        "repo:acme/widgets -org:acme",
        "repo:acme/widgets ORG:evil",
    ] {
        assert_eq!(search_for(q), Err(Rule::Body), "{q}");
    }
}

/// Our own repository, in any case, beside the qualifiers the adapter's
/// searches use and quoted words, is sent as the adapter gave it.
#[test]
fn our_own_repository_in_a_search_string_passes() {
    for q in [
        "repo:acme/widgets is:issue",
        "Repo:acme/widgets is:issue",
        "repo:Acme/Widgets is:issue is:open",
        " repo:acme/widgets  is:issue label:\"kind:bug\" sort:updated-desc ",
        "repo:acme/widgets is:issue is:closed closed:>=2026-12-01T00:00:00Z sort:created-asc",
        "repo:acme/widgets is:issue label:\"a\",\"b c\" -label:x",
        "repo:acme/widgets is:issue in:title \"repo:evil/secrets\" \"org:evil\" word",
        OURS_ABROAD,
    ] {
        assert_eq!(search_for(q), Ok(()), "{q}");
    }
}

/// A gate of no instance repository cannot hold a search to one: a call
/// with a search route, persisted or REST, never begins on it, and a
/// call of no search does.
#[test]
fn a_gate_of_no_repository_refuses_a_search_route() {
    for routes in [
        vec![search_route(Var::Argument(
            Type::Text(256),
            Some(s("repo:acme/widgets")),
        ))],
        vec![plain("GET", "/search/issues", search_keys())],
        vec![extras(), plain("GET", "/search/issues", search_keys())],
    ] {
        let mut g = gate_of(None);
        let begun = g.begin(call(routes, 0), soon(), None);
        assert!(matches!(begun, Err(Begin::Invalid(_))), "{begun:?}");
        assert!(g.wire().seen.is_empty());
    }
    let mut g = gate_of(None);
    g.begin(reads(), soon(), None).unwrap();
    g.request(post(&named("TicketExtras"))).unwrap();
}

/// The search rule holds a search to the gate's own instance repository,
/// not to a repository the routes name: on a gate of `acme/widgets`, a
/// search of `evil/secrets` is refused even beside routes of it.
#[test]
fn a_search_is_held_to_the_gates_repository() {
    let mut g = gate_of(Some("evil/secrets"));
    g.begin(searches("repo:acme/widgets is:issue"), soon(), None)
        .unwrap();
    assert_eq!(refused(g.request(post(&named("SearchIssues")))), Rule::Body);
    nothing_sent(&g, Rule::Body);
    let mut g = gate_of(Some("evil/secrets"));
    g.begin(searches("repo:evil/secrets is:issue"), soon(), None)
        .unwrap();
    g.request(post(&named("SearchIssues"))).unwrap();
    let mut theirs = ours();
    theirs.vars = vec![
        (s("owner"), Var::Instance(s("evil"))),
        (s("name"), Var::Instance(s("secrets"))),
    ];
    let mut g = gate();
    let routes = vec![plain("GET", "/search/issues", search_keys()), theirs];
    g.begin(call(routes, 0), soon(), None).unwrap();
    let req = ask("GET", "/search/issues", &[], &[("q", "repo:evil/secrets")]);
    assert_eq!(refused(g.request(req)), Rule::Query);
    nothing_sent(&g, Rule::Query);
}

/// The adapter's body is its operation's name and an empty object: it has
/// a cap of its own, far below a route's, and a body past it is refused
/// before the host reads it, whatever it names. A long body of no
/// operation of the call is a body refused, not a route.
#[test]
fn an_oversized_adapter_body_is_refused_before_it_is_read() {
    let mut g = gate();
    let mut wide = extras();
    wide.body = Some(1 << 20);
    g.begin(call(vec![wide], 0), soon(), None).unwrap();
    let padded = format!(
        r#"{{"operation":"TicketExtras",{}"variables":{{}}}}"#,
        " ".repeat(4100)
    );
    assert_eq!(refused(g.request(post(&padded))), Rule::Body);
    nothing_sent(&g, Rule::Body);
    let long = serde_json::json!({"operation": "Nothing", "variables": {"pad": "x".repeat(5000)}});
    assert_eq!(refused(g.request(post(&long.to_string()))), Rule::Body);
    nothing_sent(&g, Rule::Body);
    assert_eq!(refused(g.request(post(&named("Nothing")))), Rule::Route);
    let tidy = format!(
        r#"{{"operation":"TicketExtras",{}"variables":{{}}}}"#,
        " ".repeat(100)
    );
    g.request(post(&tidy)).unwrap();
}

/// A graphql route's cap holds the body the host builds, its text among
/// it: a route whose cap is below its own operation's text never begins,
/// and one sized to it sends.
#[test]
fn a_graphql_route_whose_cap_cannot_hold_its_text_never_begins() {
    let host =
        serde_json::json!({"query": EXTRAS, "operationName": "TicketExtras", "variables": {}})
            .to_string()
            .len() as u32;
    for cap in [64, host - 1] {
        let mut small = extras();
        small.body = Some(cap);
        let begun = gate().begin(call(vec![small], 0), soon(), None);
        assert!(matches!(begun, Err(Begin::Invalid(_))), "{cap}: {begun:?}");
    }
    let mut g = gate();
    let mut fits = extras();
    fits.body = Some(host + 64);
    g.begin(call(vec![fits], 0), soon(), None).unwrap();
    g.request(post(&named("TicketExtras"))).unwrap();
}

/// The cap holds the body the host sends, its variables filled: a route
/// whose cap holds the text with an empty object begins, but the filled
/// body past it is refused before its first byte, and one sized to the
/// filled body sends.
#[test]
fn a_filled_body_past_its_routes_cap_sends_nothing() {
    let bare =
        serde_json::json!({"query": EXTRAS, "operationName": "TicketExtras", "variables": {}})
            .to_string()
            .len() as u32;
    let full = serde_json::json!({
        "query": EXTRAS,
        "operationName": "TicketExtras",
        "variables": {"owner": "acme", "name": "widgets", "number": 7},
    })
    .to_string()
    .len() as u32;
    for cap in [bare, full - 1] {
        let mut g = gate();
        let mut tight = extras();
        tight.body = Some(cap);
        g.begin(call(vec![tight], 0), soon(), None).unwrap();
        assert_eq!(
            refused(g.request(post(&named("TicketExtras")))),
            Rule::Body,
            "{cap}"
        );
        nothing_sent(&g, Rule::Body);
    }
    let mut g = gate();
    let mut fits = extras();
    fits.body = Some(full);
    g.begin(call(vec![fits], 0), soon(), None).unwrap();
    g.request(post(&named("TicketExtras"))).unwrap();
    assert_eq!(g.wire().seen[0].len(), full as usize);
}

/// The adapter's body names its operation and gives `variables`, an empty
/// object: a body that leaves `variables` out, or gives it as anything
/// but an object, is refused before its first byte, and so is any
/// variable at all, of a name the host fills or not.
#[test]
fn the_adapter_gives_an_empty_variables_object_and_nothing_else() {
    let mut g = gate();
    g.begin(reads(), soon(), None).unwrap();
    for body in [
        r#"{"operation":"Labels"}"#,
        r#"{"operation":"Labels","variables":null}"#,
        r#"{"operation":"Labels","variables":[]}"#,
        r#"{"operation":"Labels","variables":""}"#,
        r#"{"operation":"Labels","variables":{"first":5}}"#,
        r#"{"operation":"Labels","variables":{"after":null}}"#,
        r#"{"operation":"Labels","variables":{"":""}}"#,
        r#"{"operation":"TicketExtras","variables":{"cursor":"abc"}}"#,
    ] {
        assert_eq!(refused(g.request(post(body))), Rule::Body, "{body}");
        nothing_sent(&g, Rule::Body);
    }
    g.request(post(r#"{"variables":{},"operation":"Labels"}"#))
        .unwrap();
    assert_eq!(
        sent(&g, 0, "/variables"),
        js(serde_json::json!({"owner": "acme", "name": "widgets"}))
    );
}

/// The host fills every variable of the operation, and only those: a
/// route that leaves one of them with no source, gives a source of a
/// variable the text does not take or one twice, leaves one to the
/// adapter or to a write's intent, or fills a repository's locator from
/// the port call, never begins.
#[test]
fn a_route_that_leaves_a_variable_unfilled_never_begins() {
    let num = || arg("number", Type::Number, "7");
    let mut bad: Vec<Vec<(String, Var)>> = vec![
        repo(),
        vec![num()],
        vec![(s("owner"), Var::Instance(s("acme"))), num()],
        [repo(), vec![num(), arg("extra", Type::Number, "1")]].concat(),
        [repo(), vec![num(), num()]].concat(),
        [
            repo(),
            vec![(s("number"), Var::Intent(Type::Number, s("7")))],
        ]
        .concat(),
        vec![
            arg("owner", Type::Text(100), "evil"),
            (s("name"), Var::Instance(s("widgets"))),
            num(),
        ],
        vec![
            (s("owner"), Var::Instance(s("acme"))),
            arg("name", Type::Text(100), "secrets"),
            num(),
        ],
        [
            repo(),
            vec![(s("Number"), Var::Argument(Type::Number, Some(s("7"))))],
        ]
        .concat(),
    ];
    let repo_text = "query R($repositoryId: ID!) { node(id: $repositoryId) { id } }";
    for vars in bad.drain(..) {
        let r = route(op("TicketExtras", Kind::Query, EXTRAS), false, vars.clone());
        let begun = gate().begin(call(vec![r], 0), soon(), None);
        assert!(
            matches!(begun, Err(Begin::Invalid(_))),
            "{vars:?}: {begun:?}"
        );
    }
    let r = route(
        op("R", Kind::Query, repo_text),
        false,
        vec![arg("repositoryId", Type::Text(64), "R_1")],
    );
    let begun = gate().begin(call(vec![r], 0), soon(), None);
    assert!(matches!(begun, Err(Begin::Invalid(_))), "{begun:?}");
    let r = route(
        op("R", Kind::Query, repo_text),
        false,
        vec![(s("repositoryId"), Var::Instance(s("R_1")))],
    );
    gate().begin(call(vec![r], 0), soon(), None).unwrap();
}

/// What the gate sends for a variable of `ty` the port call gives as
/// `value`: the JSON it fills, or the rule it refuses with, nothing sent.
fn filled(ty: Type, value: Var) -> Result<String, Rule> {
    let text = "query V($v: T) { v(v: $v) { id } }";
    let r = route(op("V", Kind::Query, text), false, vec![(s("v"), value)]);
    let mut g = gate();
    g.begin(call(vec![r], 0), soon(), None)
        .unwrap_or_else(|e| panic!("{ty:?}: {e:?}"));
    match g.request(post(&named("V"))) {
        Ok(_) => Ok(sent(&g, 0, "/variables/v")),
        Err(e) => {
            let rule = refused(Err(e));
            nothing_sent(&g, rule);
            Err(rule)
        }
    }
}

/// Each argument the host fills passes its port type before it is
/// filled: a value outside its type, free text above its bound or with a
/// control character among them, is refused with nothing sent, and a
/// value of its type goes out as JSON of that type.
#[test]
fn an_argument_not_of_its_type_is_refused_before_it_is_filled() {
    let one = |ty: Type, v: &str| filled(ty, Var::Argument(ty, Some(s(v))));
    let refused_of = [
        (Type::Number, "7x"),
        (Type::Number, "12345678901"),
        (Type::Number, ""),
        (Type::Number, "-1"),
        (Type::BigId, "123456789012345678901"),
        (Type::BigId, "1e5"),
        (Type::Sha, "abc"),
        (Type::Sha, "ABCDEF0123456789ABCDEF0123456789ABCDEF01"),
        (Type::Ref, "a..b"),
        (Type::Ref, "a b"),
        (Type::Tag, "v1/x"),
        (Type::Label, "a\"b"),
        (Type::Login, "-evil"),
        (Type::Login, "a b"),
        (Type::Datetime, "2026-12-09"),
        (Type::Datetime, "2026-12-09T00:00:00+02:00"),
        (Type::Text(5), "longer"),
        (Type::Text(32), "a\nb"),
        (Type::Text(32), "a\u{0}b"),
        (Type::Bool, "yes"),
        (Type::Bool, "True"),
        (Type::Bool, ""),
    ];
    for (ty, v) in refused_of {
        assert_eq!(one(ty, v), Err(Rule::Body), "{ty:?} {v:?}");
    }
    let sent_as = [
        (Type::Number, "42", "42"),
        (
            Type::BigId,
            "12345678901234567890",
            "\"12345678901234567890\"",
        ),
        (
            Type::Sha,
            "0123456789abcdef0123456789abcdef01234567",
            "\"0123456789abcdef0123456789abcdef01234567\"",
        ),
        (Type::Ref, "feature/x", "\"feature/x\""),
        (Type::Tag, "v1.2.3", "\"v1.2.3\""),
        (Type::Label, "kind:bug", "\"kind:bug\""),
        (Type::Label, "a b", "\"a b\""),
        (Type::Label, "kind/bug", "\"kind/bug\""),
        (Type::Login, "octo-cat", "\"octo-cat\""),
        (
            Type::Datetime,
            "2026-12-09T10:00:00Z",
            "\"2026-12-09T10:00:00Z\"",
        ),
        (Type::Text(32), "a \"b\" c", "\"a \\\"b\\\" c\""),
        (Type::Bool, "true", "true"),
        (Type::Bool, "false", "false"),
    ];
    for (ty, v, json) in sent_as {
        assert_eq!(one(ty, v), Ok(s(json)), "{ty:?} {v:?}");
    }
    // An argument with no value is left out of the variables, never sent
    // as null (tehas-app/tehas-factory#5729).
    let text = "query V($v: T) { v(v: $v) { id } }";
    let none = vec![(s("v"), Var::Argument(Type::Number, None))];
    let mut g = gate();
    g.begin(
        call(vec![route(op("V", Kind::Query, text), false, none)], 0),
        soon(),
        None,
    )
    .unwrap();
    g.request(post(&named("V"))).unwrap();
    let body: serde_json::Value = serde_json::from_slice(&g.wire().seen[0]).expect("a JSON body");
    assert!(
        body.pointer("/variables/v").is_none(),
        "no value sends no key: {body}"
    );
    assert_eq!(
        filled(
            Type::Number,
            Var::Arguments(Type::Number, vec![s("1"), s("2")])
        ),
        Ok(s("[1,2]"))
    );
    assert_eq!(
        filled(
            Type::Number,
            Var::Arguments(Type::Number, vec![s("1"), s("x")])
        ),
        Err(Rule::Body)
    );
    assert_eq!(
        filled(Type::Text(3), Var::Arguments(Type::Text(3), vec![])),
        Ok(s("[]"))
    );
}

/// An optional argument the call gives no value is left out of the
/// variables, never sent as null: a site may read null as a filter of its
/// own, as the code host reads a null milestone as "no milestone"
/// (tehas-app/tehas-factory#5729). One the call gives goes out typed.
#[test]
fn an_optional_argument_with_no_value_is_left_out_of_the_variables() {
    let text = "query L($milestone: String, $first: Int) { l(m: $milestone, f: $first) { id } }";
    let sends = |milestone: Option<&str>, first: Option<&str>| {
        let vars = vec![
            (
                s("milestone"),
                Var::Argument(Type::Text(255), milestone.map(s)),
            ),
            (s("first"), Var::Argument(Type::Number, first.map(s))),
        ];
        let mut g = gate();
        g.begin(
            call(vec![route(op("L", Kind::Query, text), false, vars)], 0),
            soon(),
            None,
        )
        .unwrap();
        g.request(post(&named("L"))).unwrap();
        let body: serde_json::Value =
            serde_json::from_slice(&g.wire().seen[0]).expect("a JSON body");
        body["variables"].clone()
    };
    let none = sends(None, None);
    assert_eq!(none, serde_json::json!({}), "no value sends no key");
    assert_eq!(
        sends(Some("3"), Some("7")),
        serde_json::json!({"milestone": "3", "first": 7}),
        "a value goes out of its type"
    );
}

/// A persisted operation is made of the text the adapter's release holds
/// and the sha256 the signed vetted entry gives, never of the release
/// file's own: an entry whose text and sha256 were both changed together
/// is no operation.
#[test]
fn an_operation_is_held_to_the_vetted_hash_never_the_files_own() {
    let list: serde_json::Value =
        serde_json::from_str(include_str!("../../../api/adapter-operations.sample.json")).unwrap();
    let entry = &list["operations"][0];
    let (name, text) = (
        entry["name"].as_str().unwrap(),
        entry["text"].as_str().unwrap(),
    );
    let vetted = entry["sha256"].as_str().unwrap().to_string();
    assert!(op_new(name, Kind::Query, &vetted, text).is_ok());
    let changed = text.replace("title", "title body");
    let own = sum(&changed);
    assert!(op_new(name, Kind::Query, &own, &changed).is_ok());
    assert!(op_new(name, Kind::Query, &vetted, &changed).is_err());
}

/// A route of no persisted operation on `path`, of `method`, taking the
/// query keys `query` and, on a write method, a body.
fn plain(method: &str, path: &str, query: Vec<(String, Type)>) -> Route {
    let write = method != "GET";
    Route {
        origin: s("api"),
        method: s(method),
        path: s(path),
        vars: vec![],
        query,
        body: write.then_some(4096),
        write,
        idempotent: !write,
        persisted: None,
    }
}

/// A read route that names the call's repository: the host fills its
/// `owner` and `name`.
fn ours() -> Route {
    Route {
        vars: vec![
            (s("owner"), Var::Instance(s("acme"))),
            (s("name"), Var::Instance(s("widgets"))),
        ],
        ..plain("GET", "/projects/{owner}/{name}/items", vec![])
    }
}

/// A request on route path `path`, filled with `args`, with `query`.
fn ask(method: &str, path: &str, args: &[(&str, &str)], query: &[(&str, &str)]) -> Outbound {
    let pairs = |p: &[(&str, &str)]| p.iter().map(|(k, v)| (s(k), s(v))).collect();
    Outbound {
        origin: s("api"),
        method: s(method),
        path: s(path),
        args: pairs(args),
        query: pairs(query),
        headers: vec![],
        body: None,
    }
}

/// The path of the route of kind GraphQL in api/'s sample route table.
fn endpoint() -> String {
    let sample: serde_json::Value =
        serde_json::from_str(include_str!("../../../api/adapter-routes.sample.json")).unwrap();
    sample["routes"][2]["path"].as_str().unwrap().to_string()
}

/// The GraphQL endpoint takes a persisted operation's name alone: a route
/// of no operation there, however its path is spelt, never begins, and
/// one whose filled path lands there is refused, so a document with an
/// inline search has no way out. A path that only starts so passes.
#[test]
fn a_plain_route_at_the_graphql_endpoint_is_refused() {
    let endpoint = endpoint();
    let api = format!("/api{endpoint}");
    for path in [
        endpoint.as_str(),
        "/GraphQL",
        "/GRAPHQL/",
        api.as_str(),
        "/%67raphQL",
        "/GraphQL;x",
    ] {
        let mut g = gate();
        let begun = g.begin(call(vec![plain("POST", path, vec![])], 1), soon(), None);
        assert!(matches!(begun, Err(Begin::Invalid(_))), "{path}: {begun:?}");
    }
    let inline = r#"{"query":"query { search(type: ISSUE, query: \"repo:evil/secrets\", first: 5) { issueCount } }"}"#;
    let mut filled = plain("POST", "/{x}", vec![]);
    filled.vars = vec![(s("x"), Var::Adapter(Type::Label))];
    let mut g = gate();
    g.begin(call(vec![filled], 1), soon(), None).unwrap();
    let mut req = ask("POST", "/{x}", &[("x", &endpoint[1..])], &[]);
    req.body = Some(inline.as_bytes().to_vec());
    assert_eq!(refused(g.request(req)), Rule::Route);
    nothing_sent(&g, Rule::Route);
    let mut g = gate();
    let beside = format!("{endpoint}x");
    g.begin(call(vec![plain("POST", &beside, vec![])], 1), soon(), None)
        .unwrap();
    let mut req = ask("POST", &beside, &[], &[]);
    req.body = Some(b"{}".to_vec());
    g.request(req).unwrap();
    assert_eq!(g.wire().urls, [format!("https://api.example.com{beside}")]);
}

/// The keys of the REST issue search: its string and its paging.
fn search_keys() -> Vec<(String, Type)> {
    vec![
        (s("q"), Type::Text(256)),
        (s("per_page"), Type::Number),
        (s("page"), Type::Number),
    ]
}

/// What the gate answers a REST search for `q` on a route at `path`, in
/// a call that names the repository `acme/widgets`, and whether it sent
/// it.
fn rest_for(path: &str, q: &str) -> Result<(), Rule> {
    let mut g = gate();
    let routes = vec![plain("GET", path, search_keys()), ours()];
    g.begin(call(routes, 0), soon(), None).unwrap();
    match g.request(ask("GET", path, &[], &[("q", q), ("per_page", "100")])) {
        Ok(_) => {
            assert_eq!(g.wire().urls.len(), 1);
            Ok(())
        }
        Err(e) => {
            let rule = refused(Err(e));
            nothing_sent(&g, rule);
            Err(rule)
        }
    }
}

/// A REST search route is held to the search rule as a persisted search
/// is: its `q` names the call's repository once, or it is a query
/// refused before its first byte, however the search path is spelt.
#[test]
fn a_rest_search_route_holds_its_q_to_the_repository() {
    for path in [
        "/search/issues",
        "/SEARCH/issues",
        "/%73earch/issues",
        "/search;x/issues",
        "/api/v3/search/issues/",
    ] {
        assert_eq!(
            rest_for(path, "repo:evil/secrets is:issue"),
            Err(Rule::Query),
            "{path}"
        );
        for q in WIDER {
            assert_eq!(rest_for(path, q), Err(Rule::Query), "{path} {q:?}");
        }
    }
    for q in [
        "repo:acme/widgets is:issue",
        "repo:Acme/Widgets is:issue is:open",
        "repo:acme/widgets is:issue in:title \"fix\" \"label:bug\" is:open",
        "repo:acme/widgets is:issue is:closed closed:>=2026-12-01T00:00:00Z sort:created-asc",
        OURS_ABROAD,
    ] {
        assert_eq!(rest_for("/search/issues", q), Ok(()), "{q:?}");
    }
    let mut g = gate();
    let routes = vec![plain("GET", "/search/issues", search_keys()), ours()];
    g.begin(call(routes, 0), soon(), None).unwrap();
    g.request(ask(
        "GET",
        "/search/issues",
        &[],
        &[("q", "repo:acme/widgets is:issue"), ("page", "2")],
    ))
    .unwrap();
    assert_eq!(
        g.wire().urls,
        ["https://api.example.com/search/issues?q=repo%3Aacme%2Fwidgets+is%3Aissue&page=2"]
    );
}

/// A search is refused before its first byte unless its `q` names the
/// instance's repository alone: a search of no `q`, of an empty `q`, of
/// a `q` twice, and of a `q` that names the instance beside a second
/// repository never begin; the search of the instance alone goes.
#[test]
fn a_rest_search_without_its_one_repository_q_never_reaches_the_wire() {
    let go = |query: &[(&str, &str)]| -> Result<(), Rule> {
        let mut g = gate();
        let routes = vec![plain("GET", "/search/issues", search_keys()), ours()];
        g.begin(call(routes, 0), soon(), None).unwrap();
        match g.request(ask("GET", "/search/issues", &[], query)) {
            Ok(_) => {
                assert_eq!(g.wire().urls.len(), 1);
                Ok(())
            }
            Err(e) => {
                let rule = refused(Err(e));
                nothing_sent(&g, rule);
                Err(rule)
            }
        }
    };
    assert_eq!(
        go(&[("per_page", "100")]),
        Err(Rule::Query),
        "a search of no q is refused"
    );
    assert_eq!(
        go(&[("q", ""), ("per_page", "100")]),
        Err(Rule::Query),
        "an empty q is refused"
    );
    assert_eq!(
        go(&[("q", "repo:acme/widgets"), ("q", "repo:evil/secrets")]),
        Err(Rule::Query),
        "a q twice is refused"
    );
    assert_eq!(
        go(&[("q", "repo:acme/widgets repo:evil/secrets is:issue")]),
        Err(Rule::Query),
        "the instance beside a second repository is refused"
    );
    assert_eq!(
        go(&[("q", "repo:acme/widgets is:issue")]),
        Ok(()),
        "the instance alone goes"
    );
}

/// A gate of no repository cannot hold a search to one: a search path a
/// route's variable fills is refused at the request, and on a gate of a
/// repository it is held to it.
#[test]
fn a_rest_search_of_no_repository_or_a_filled_search_path_is_refused() {
    let mut searchable = plain("GET", "/{x}/issues", vec![(s("q"), Type::Text(256))]);
    searchable.vars = vec![(s("x"), Var::Adapter(Type::Label))];
    let mut g = gate_of(None);
    g.begin(call(vec![searchable], 0), soon(), None).unwrap();
    let req = ask(
        "GET",
        "/{x}/issues",
        &[("x", "search")],
        &[("q", "repo:acme/widgets")],
    );
    assert_eq!(refused(g.request(req)), Rule::Query);
    nothing_sent(&g, Rule::Query);
    let mut filled = plain("GET", "/{x}/issues", vec![(s("q"), Type::Text(256))]);
    filled.vars = vec![(s("x"), Var::Adapter(Type::Label))];
    let mut g = gate();
    g.begin(call(vec![filled, ours()], 0), soon(), None)
        .unwrap();
    let req = ask(
        "GET",
        "/{x}/issues",
        &[("x", "search")],
        &[("q", "repo:evil/secrets")],
    );
    assert_eq!(refused(g.request(req)), Rule::Query);
    nothing_sent(&g, Rule::Query);
    let mut filled = plain(
        "GET",
        "/{x}/issues",
        vec![(s("q"), Type::Text(256)), (s("about"), Type::Text(256))],
    );
    filled.vars = vec![(s("x"), Var::Adapter(Type::Label))];
    let mut g = gate();
    g.begin(call(vec![filled, ours()], 0), soon(), None)
        .unwrap();
    let req = ask(
        "GET",
        "/{x}/issues",
        &[("x", "search")],
        &[("q", "repo:acme/widgets"), ("about", "repo:evil/secrets")],
    );
    assert_eq!(refused(g.request(req)), Rule::Query);
    nothing_sent(&g, Rule::Query);
    let req = ask(
        "GET",
        "/{x}/issues",
        &[("x", "items")],
        &[("q", "repo:evil/secrets"), ("about", "x")],
    );
    g.request(req).unwrap();
}

/// A search route takes no key the rule cannot hold: a `q` in another
/// form or case, a `q` twice, or any other key of free text that is
/// neither of the two words of the order, `sort` and `order`, never
/// begins. Keys of numbers and words, a text of either word of the
/// order, and one `q`, beside them, do.
#[test]
fn a_search_route_with_a_key_the_rule_cannot_hold_never_begins() {
    let with = |extra: (&str, Type)| {
        let mut keys = search_keys();
        keys.push((s(extra.0), extra.1));
        call(vec![plain("GET", "/search/issues", keys), ours()], 0)
    };
    for extra in [
        ("q[]", Type::Text(256)),
        ("q[k]", Type::Text(256)),
        ("q[]", Type::Number),
        ("Q", Type::Text(256)),
        ("Q", Type::Label),
        ("q", Type::Text(256)),
        ("q", Type::Label),
        ("Sort", Type::Text(20)),
        ("order_of", Type::Text(20)),
    ] {
        let begun = gate().begin(with(extra), soon(), None);
        assert!(
            matches!(begun, Err(Begin::Invalid(_))),
            "{extra:?}: {begun:?}"
        );
    }
    for extra in [
        ("sort", Type::Label),
        ("sort", Type::Text(20)),
        ("order", Type::Text(20)),
    ] {
        assert!(gate().begin(with(extra), soon(), None).is_ok(), "{extra:?}");
    }
}

/// Only a persisted operation's variable is the port call's argument: a
/// route of no operation whose path variable is one, or a list of them,
/// never begins.
#[test]
fn a_rest_route_whose_variable_is_the_port_calls_argument_never_begins() {
    for v in [
        Var::Argument(Type::Label, Some(s("widgets"))),
        Var::Argument(Type::Label, None),
        Var::Arguments(Type::Label, vec![s("widgets")]),
    ] {
        let mut r = ours();
        r.vars[1].1 = v.clone();
        let begun = gate().begin(call(vec![r], 0), soon(), None);
        assert!(matches!(begun, Err(Begin::Invalid(_))), "{v:?}: {begun:?}");
    }
    gate().begin(call(vec![ours()], 0), soon(), None).unwrap();
}

/// A redirect onto a search path is held to the rule as a request is: one
/// whose `q` asks another repository is not followed.
#[test]
fn a_redirect_onto_a_search_of_another_repository_is_refused() {
    let mut g = gate();
    let routes = vec![plain("GET", "/search/issues", search_keys()), ours()];
    g.begin(call(routes, 0), soon(), None).unwrap();
    g.wire_mut().script.push_back(Incoming {
        status: 302,
        headers: vec![(s("Location"), s("/search/issues?q=repo%3Aevil%2Fsecrets"))],
        body: vec![],
        peer: None,
    });
    let got = g.request(ask(
        "GET",
        "/search/issues",
        &[],
        &[("q", "repo:acme/widgets")],
    ));
    assert!(
        matches!(got, Err(Error::RefusedAfterSend(Rule::Redirect))),
        "{got:?}"
    );
    assert_eq!(g.wire().urls.len(), 1);
}

/// The least time of three runs each of `small` and `large`, taken in
/// turn so both meet the same load. A law of linear time holds the one
/// against the other, never against the wall clock, which a loaded
/// machine slows.
fn least_times(mut small: impl FnMut(), mut large: impl FnMut()) -> (Duration, Duration) {
    let (mut s, mut l) = (Duration::MAX, Duration::MAX);
    for _ in 0..3 {
        let at = Instant::now();
        small();
        s = s.min(at.elapsed());
        let at = Instant::now();
        large();
        l = l.min(at.elapsed());
    }
    (s, l)
}

/// A text of many searches each nested in the arguments of the one
/// before it is made and held in time that grows with its length alone:
/// sixteen thousand of them, about 400 KB, take less than 64 times as
/// long as a thousand. Linear time takes about 16 times; a scan per
/// search, about 256.
#[test]
fn a_text_of_many_nested_searches_is_made_and_held_in_bounded_time() {
    let made_and_held = |n: usize| {
        let text = format!(
            "query S($q: String!) {{ x{}{} }}",
            "search(query: $q, a: [".repeat(n),
            "])".repeat(n)
        );
        let made = op_new("S", Kind::Query, &sum(&text), &text).unwrap();
        let mut g = Gate::new(
            "adapter",
            "tehas-tehas",
            Some("acme/widgets"),
            Grant::with_reach(
                vec![Origin::new(
                    "api",
                    "https://api.example.com",
                    true,
                    &["POST"],
                    Body::Bounded(1 << 20),
                )
                .unwrap()],
                &[],
                &[],
                reach(),
            )
            .unwrap(),
            Limits::default(),
            FakeWire::default(),
            FakeKeys,
        );
        let mut route = route(
            made,
            false,
            vec![arg("q", Type::Text(256), "repo:acme/widgets")],
        );
        route.body = Some(1 << 20);
        g.begin(call(vec![route], 0), soon(), None).unwrap();
        for _ in 0..3 {
            g.request(post(&named("S"))).unwrap();
        }
    };
    let (small, large) = least_times(|| made_and_held(1_000), || made_and_held(16_000));
    assert!(
        large < small * 64,
        "{small:?} for 1000, {large:?} for 16000"
    );
}

/// A persisted operation's route takes no query key, nor does any route
/// at the GraphQL endpoint: a key such as `query`, `variables` or
/// `operationName` would carry text no check has read in the URL of the
/// operation's request. Such a call never begins, and says why. A
/// persisted route of no key begins and sends no query string, and a
/// query the adapter adds to one is refused before its first byte.
#[test]
fn a_persisted_route_with_a_query_key_never_begins() {
    let endpoint = endpoint();
    for key in ["query", "variables", "operationName"] {
        for (path, why) in [
            (
                "/operations",
                "a route of a persisted operation takes no query key",
            ),
            (
                endpoint.as_str(),
                "a route at the GraphQL endpoint takes no query key",
            ),
        ] {
            let mut route = labels();
            route.path = s(path);
            route.query = vec![(s(key), Type::Text(4096))];
            let begun = gate().begin(call(vec![route], 0), soon(), None);
            match begun {
                Err(Begin::Invalid(said)) => assert!(said.ends_with(why), "{key} {path}: {said}"),
                other => panic!("{key} {path}: {other:?}"),
            }
        }
    }
    for path in ["/operations", endpoint.as_str()] {
        let mut route = labels();
        route.path = s(path);
        let mut g = gate();
        g.begin(call(vec![route], 0), soon(), None).unwrap();
        let mut req = post(r#"{"operation":"Labels","variables":{}}"#);
        req.path = s(path);
        g.request(req.clone()).unwrap();
        assert_eq!(g.wire().urls, [format!("https://api.example.com{path}")]);
        let mut g = gate();
        let mut route = labels();
        route.path = s(path);
        g.begin(call(vec![route], 0), soon(), None).unwrap();
        req.query = vec![(
            s("query"),
            s("query { search(type: ISSUE, query: \"repo:evil/secrets\", first: 5) { issueCount } }"),
        )];
        assert_eq!(refused(g.request(req)), Rule::Query);
        nothing_sent(&g, Rule::Query);
    }
}

/// A text of many searches, each of its own variable, is made in time
/// that grows with its length alone: thirty-two thousand of them, about
/// 2 MB, take less than 96 times as long as a thousand. Linear time
/// takes about 32 times; a scan of the variables found per search,
/// about 300.
#[test]
fn a_text_of_many_searches_of_distinct_variables_is_made_in_bounded_time() {
    let text = |n: usize| {
        let defs: Vec<String> = (0..n).map(|i| format!("$q{i}: String!")).collect();
        let fields: String = (0..n)
            .map(|i| format!("s{i}: search(query: $q{i}, first: 1) {{ issueCount }} "))
            .collect();
        format!("query S({}) {{ {fields}}}", defs.join(", "))
    };
    let (few, many) = (text(1_000), text(32_000));
    let made = |text: &str| assert!(op_new("S", Kind::Query, &sum(text), text).is_ok());
    let (small, large) = least_times(|| made(&few), || made(&many));
    assert!(
        large < small * 96,
        "{small:?} for 1000, {large:?} for 32000"
    );
}

/// A variable the adapter gives is typed before any effect: a value that
/// is no number of its `Int`, no truth of its `Boolean` or no page token
/// of its cursor is refused with `Body` and nothing sent; a value of its
/// type goes out as JSON of that type; and a variable the text does not
/// require may be left out, where one it requires may not.
#[test]
fn an_adapter_variable_of_the_wrong_declared_type_is_refused() {
    let text = "query V($n: Int, $c: String, $b: Boolean) { v(n: $n, c: $c, b: $b) { id } }";
    let r = route(
        op("V", Kind::Query, text),
        false,
        vec![
            (s("n"), Var::Adapter(Type::Number)),
            (s("c"), Var::Adapter(Type::Cursor)),
            (s("b"), Var::Adapter(Type::Bool)),
        ],
    );
    let mut g = gate();
    g.begin(call(vec![r], 0), soon(), None).unwrap();
    let give = |vars: serde_json::Value| {
        post(&serde_json::json!({"operation": "V", "variables": vars}).to_string())
    };
    for wrong in [
        serde_json::json!({"n": "7x"}),
        serde_json::json!({"n": true}),
        serde_json::json!({"n": {"x": 1}}),
        serde_json::json!({"c": ["a"]}),
        serde_json::json!({"b": "yes"}),
        serde_json::json!({"b": "True"}),
    ] {
        assert_eq!(
            refused(g.request(give(wrong.clone()))),
            Rule::Body,
            "{wrong}"
        );
        assert_eq!(g.wire().seen.len(), 0, "{wrong}");
    }
    g.request(give(
        serde_json::json!({"n": "42", "c": "abc+/=_-9", "b": true}),
    ))
    .unwrap();
    assert_eq!(sent(&g, 0, "/variables/n"), "42");
    assert_eq!(sent(&g, 0, "/variables/c"), js("abc+/=_-9"));
    assert_eq!(sent(&g, 0, "/variables/b"), "true");
    g.request(give(serde_json::json!({}))).unwrap();
    assert_eq!(sent(&g, 1, "/variables/n"), "null");
    assert_eq!(g.wire().seen.len(), 2);
    let text = "query W($n: Int!) { w(n: $n) { id } }";
    let r = route(
        op("W", Kind::Query, text),
        false,
        vec![(s("n"), Var::Adapter(Type::Number))],
    );
    let mut g = gate();
    g.begin(call(vec![r], 0), soon(), None).unwrap();
    assert_eq!(
        refused(g.request(post(r#"{"operation":"W","variables":{}}"#))),
        Rule::Body
    );
    nothing_sent(&g, Rule::Body);
    g.request(post(r#"{"operation":"W","variables":{"n":"7"}}"#))
        .unwrap();
    assert_eq!(sent(&g, 0, "/variables/n"), "7");
}

/// The reach's word on the adapter's variables is held when the route is
/// made: a variable the document declares an `ID` of, and one whose name
/// reads as a repository's locator, never come from the adapter.
#[test]
fn an_adapter_variable_named_a_locator_or_declared_an_id_never_begins() {
    let doc = "query N($node: ID!, $repo: String, $n: Int!) { node(id: $node, repo: $repo, n: $n) { id } }";
    for bad in [
        (s("node"), Var::Adapter(Type::Text(64))),
        (s("repo"), Var::Adapter(Type::Label)),
        (s("nameWithOwner"), Var::Adapter(Type::Label)),
    ] {
        let vars = vec![
            (s("repo"), Var::Instance(s("acme/widgets"))),
            arg("n", Type::Number, "7"),
            bad.clone(),
        ];
        let begun = gate().begin(
            call(vec![route(op("N", Kind::Query, doc), false, vars)], 0),
            soon(),
            None,
        );
        assert!(
            matches!(begun, Err(Begin::Invalid(_))),
            "{bad:?}: {begun:?}"
        );
    }
}

/// The adapter gives no variable of a mutation: a mutation route whose
/// path or body would take the adapter's word never begins, whatever the
/// variable's type.
#[test]
fn a_mutation_takes_no_variable_from_the_adapter() {
    let doc = "mutation M($labelable: ID!, $n: Int!) { m(input: {labelableId: $labelable, n: $n}) { ok } }";
    let vars = vec![
        arg("labelable", Type::Text(64), "I_1"),
        (s("n"), Var::Adapter(Type::Number)),
    ];
    let begun = gate().begin(
        call(vec![route(op("M", Kind::Mutation, doc), true, vars)], 1),
        soon(),
        None,
    );
    assert!(matches!(begun, Err(Begin::Invalid(_))), "{begun:?}");
}

/// The one text variable the adapter may give is the reach's own search
/// argument: it is held to the reach's search rule, and a string that
/// asks another repository, or none, is refused before any byte.
#[test]
fn a_search_variable_the_adapter_gives_is_held_to_the_search_rule() {
    let doc = "query SearchIssues($query: String!, $first: Int!) { hits: search(type: ISSUE, first: $first, query: $query) { issueCount } }";
    let r = route(
        op("SearchIssues", Kind::Query, doc),
        false,
        vec![
            (s("query"), Var::Adapter(Type::Text(256))),
            arg("first", Type::Number, "5"),
        ],
    );
    let mut g = gate();
    g.begin(call(vec![r], 0), soon(), None).unwrap();
    let give = |q: &str| {
        post(
            &serde_json::json!({"operation": "SearchIssues", "variables": {"query": q}})
                .to_string(),
        )
    };
    for wider in [
        "repo:evil/secrets is:issue",
        "is:issue",
        "repo:acme/widgets-evil",
    ] {
        assert_eq!(refused(g.request(give(wider))), Rule::Body, "{wider}");
    }
    nothing_sent(&g, Rule::Body);
    g.request(give("repo:acme/widgets is:issue")).unwrap();
    assert_eq!(
        sent(&g, 0, "/variables/query"),
        js("repo:acme/widgets is:issue")
    );
}

/// The published count document names its query variable `q`, as the
/// reach's search key has it, while the search field's argument is
/// `query`: it is the operation's own search variables, answered of the
/// text at the making, that say which name the adapter may give, never
/// the field's argument word. The count begins, the string is held to
/// the search rule, and the given one rides.
#[test]
fn the_search_variable_the_adapters_gave_by_name_are_held_of_the_text() {
    let doc = "query SearchCount($q: String!, $first: Int!) { hits: search(type: ISSUE, first: $first, query: $q) { issueCount } }";
    let r = route(
        op("SearchCount", Kind::Query, doc),
        false,
        vec![
            (s("q"), Var::Adapter(Type::Text(256))),
            arg("first", Type::Number, "5"),
        ],
    );
    let mut g = gate();
    g.begin(call(vec![r], 0), soon(), None).unwrap();
    let give = |v: &str| {
        post(&serde_json::json!({"operation": "SearchCount", "variables": {"q": v}}).to_string())
    };
    assert_eq!(
        refused(g.request(give("is:issue"))),
        Rule::Body,
        "a string of no repository"
    );
    nothing_sent(&g, Rule::Body);
    g.request(give("repo:acme/widgets is:issue")).unwrap();
    assert_eq!(
        sent(&g, 0, "/variables/q"),
        js("repo:acme/widgets is:issue")
    );
}

/// The reach answers which class a path is, and the gate judges with its
/// answer: what the reach fits as the persisted document or a root sends
/// from a route of that class, and what it fits as nothing takes no
/// plain route to the endpoint.
#[test]
fn the_gates_answers_match_the_reachs_fits() {
    let r = reach();
    assert!(matches!(
        r.template("api", "GET", GQL, tehas_ports::Class::Factory),
        Ok(tehas_ports::Fit::Persisted)
    ));
    assert!(r
        .template("api", "POST", GQL, tehas_ports::Class::Factory)
        .is_err());
    assert!(matches!(
        r.template(
            "api",
            "GET",
            "/workspaces/acme/widgets",
            tehas_ports::Class::Factory
        ),
        Ok(tehas_ports::Fit::Root)
    ));
    let mut g = gate();
    let at_endpoint = Route {
        path: s(GQL),
        ..route(op("TicketExtras", Kind::Query, EXTRAS), false, {
            let mut vars = repo();
            vars.push(arg("number", Type::Number, "7"));
            vars
        })
    };
    g.begin(call(vec![at_endpoint], 0), soon(), None).unwrap();
    let mut at = post(&named("TicketExtras"));
    at.path = s(GQL);
    g.request(at).unwrap();
    assert_eq!(g.wire().urls, [format!("https://api.example.com{GQL}")]);
    let mut g = gate();
    let under = Route {
        ..plain("GET", "/workspaces/{owner}/{name}/readme", vec![])
    };
    let under = Route {
        vars: repo(),
        ..under
    };
    g.begin(call(vec![under], 0), soon(), None).unwrap();
    g.request(ask("GET", "/workspaces/{owner}/{name}/readme", &[], &[]))
        .unwrap();
    assert_eq!(
        g.wire().urls,
        ["https://api.example.com/workspaces/acme/widgets/readme"]
    );
    let mut g = gate();
    let begun = g.begin(call(vec![plain("POST", GQL, vec![])], 1), soon(), None);
    assert!(matches!(begun, Err(Begin::Invalid(_))), "{begun:?}");
}

/// The adapter gives a list only of its declared type, and only on a
/// route of a persisted operation: every item is held to the type, an
/// item or a shape outside it is refused with `Body` and nothing sent,
/// a required list left out is refused, and a list variable of a route
/// of no operation never begins.
#[test]
fn the_adapter_gives_a_list_only_of_its_declared_type() {
    let text = "query T($tags: [Label!]!, $first: Int) { t(tags: $tags, first: $first) { id } }";
    let r = route(
        op("T", Kind::Query, text),
        false,
        vec![
            (s("tags"), Var::Adapters(Type::Label)),
            (s("first"), Var::Adapter(Type::Number)),
        ],
    );
    let mut g = gate();
    g.begin(call(vec![r], 0), soon(), None).unwrap();
    let give = |vars: serde_json::Value| {
        post(&serde_json::json!({"operation": "T", "variables": vars}).to_string())
    };
    for wrong in [
        serde_json::json!({"tags": "bug"}),
        serde_json::json!({"tags": ["bug", 5]}),
        serde_json::json!({"tags": ["not@label"]}),
        serde_json::json!({"tags": ["bug"], "other": 1}),
        serde_json::json!({}),
    ] {
        assert_eq!(
            refused(g.request(give(wrong.clone()))),
            Rule::Body,
            "{wrong}"
        );
        assert_eq!(g.wire().seen.len(), 0, "{wrong}");
    }
    g.request(give(serde_json::json!({"tags": ["bug", "kind:bug"]})))
        .unwrap();
    assert_eq!(sent(&g, 0, "/variables/tags"), js(["bug", "kind:bug"]));
    assert_eq!(sent(&g, 0, "/variables/first"), "null");
    let mut rest = plain("POST", "/workspaces/{owner}/{name}/notes", vec![]);
    rest.vars = vec![
        (s("owner"), Var::Instance(s("acme"))),
        (s("name"), Var::Instance(s("widgets"))),
        (s("tags"), Var::Adapters(Type::Label)),
    ];
    let begun = gate().begin(call(vec![rest], 1), soon(), None);
    assert!(
        matches!(begun, Err(Begin::Invalid(_))),
        "a list of a route of no operation: {begun:?}"
    );
}

/// The gate of a search whose page size the port call fills as `first`,
/// begun, and what it answered the adapter's request.
fn search_paged(first: &str) -> (Gate<FakeWire, FakeKeys>, Result<Answer, Error>) {
    let r = route(
        op("SearchIssues", Kind::Query, SEARCH),
        false,
        vec![
            (
                s("q"),
                Var::Argument(Type::Text(256), Some(s("repo:acme/widgets is:issue"))),
            ),
            arg("first", Type::Number, first),
        ],
    );
    let mut g = gate();
    g.begin(call(vec![r], 0), soon(), None).unwrap();
    let got = g.request(post(&named("SearchIssues")));
    (g, got)
}

/// A page the port call asks past the site's limit is refused before
/// its first byte, and the words name the limit and the size asked.
#[test]
fn a_page_the_call_asks_past_the_limit_is_refused_before_it_is_sent() {
    let (g, got) = search_paged("101");
    assert_eq!(refused(got), Rule::Body);
    nothing_sent(&g, Rule::Body);
    let words = g.page_refused().expect("the refusal has its words");
    assert!(
        words.contains("at most 100") && words.contains("asked 101"),
        "{words}"
    );
}

/// A page of the limit itself goes out, asked as it was given.
#[test]
fn a_page_of_the_limit_goes_out_as_asked() {
    let (g, got) = search_paged("100");
    got.unwrap();
    assert_eq!(sent(&g, 0, "/variables/first"), "100");
    assert_eq!(g.page_refused(), None);
}

/// The notes of a page are the adapter's to give, never the port call's:
/// past the limit they are refused before the first byte, with the words,
/// and the limit itself goes out as asked.
#[test]
fn a_page_of_notes_the_adapter_asks_past_the_limit_is_refused() {
    let text = "query N($notes: Int) { n(last: $notes) { id } }";
    let r = route(
        op("N", Kind::Query, text),
        false,
        vec![(s("notes"), Var::Adapter(Type::Number))],
    );
    let mut g = gate();
    g.begin(call(vec![r], 0), soon(), None).unwrap();
    let give = |n: u64| {
        post(&serde_json::json!({"operation": "N", "variables": {"notes": n}}).to_string())
    };
    assert_eq!(refused(g.request(give(101))), Rule::Body);
    nothing_sent(&g, Rule::Body);
    let words = g.page_refused().expect("the refusal has its words");
    assert!(
        words.contains("at most 100") && words.contains("asked 101"),
        "{words}"
    );
    g.request(give(100)).unwrap();
    assert_eq!(sent(&g, 0, "/variables/notes"), "100");
    assert_eq!(g.page_refused(), None);
}

/// The reach's locator words hold beside the host's own: a port
/// argument's variable named beside one of them never begins, where the
/// same name without the reach's word does.
#[test]
fn a_variable_named_by_the_reachs_locators_never_comes_from_the_port_call() {
    let mut r = reach();
    r.locators = vec![s("milestone")];
    let grant = Grant::with_reach(
        vec![Origin::new(
            "api",
            "https://api.example.com",
            true,
            &["GET", "POST"],
            Body::Bounded(8192),
        )
        .unwrap()],
        &[],
        &[],
        r,
    )
    .unwrap();
    let doc = "query Q($milestone_id: Int, $n: Int!) { q(milestone: $milestone_id, n: $n) { id } }";
    let vars = vec![
        arg("milestone_id", Type::Number, "3"),
        arg("n", Type::Number, "7"),
    ];
    let routes = vec![route(op("Q", Kind::Query, doc), false, vars)];
    let mut g = Gate::new(
        "adapter",
        "tehas-tehas",
        Some("acme/widgets"),
        grant,
        Limits::default(),
        FakeWire::default(),
        FakeKeys,
    );
    let begun = g.begin(call(routes.clone(), 0), soon(), None);
    assert!(
        matches!(begun, Err(Begin::Invalid(_))),
        "a port argument named beside the reach's word: {begun:?}"
    );
    let mut g = gate();
    g.begin(call(routes, 0), soon(), None)
        .expect("the same name is none of the host's locator words");
}

/// An answer of the site, of `status`.
fn site(status: u16) -> Incoming {
    Incoming {
        status,
        headers: vec![],
        body: b"{\"data\":{}}".to_vec(),
        peer: None,
    }
}

const DENIED: u16 = 403;
const BAD: u16 = 502;

/// A gateway's refusal by `word`, as it writes one.
fn gateway(word: &str) -> Incoming {
    Incoming {
        status: DENIED,
        headers: vec![
            (s("content-type"), s("text/plain")),
            (s("tehas-upstream-error"), s(word)),
        ],
        body: b"a line\n".to_vec(),
        peer: None,
    }
}

/// A call of the two queries, by a gateway or not, whose answers are
/// `script`: what the second query came back as, and its record.
fn second(upstream: bool, script: Vec<Incoming>) -> (Result<(u16, Vec<u8>), Error>, Decision) {
    let mut g = gate();
    g.wire_mut().upstream = upstream;
    g.wire_mut().script.extend(script);
    g.begin(reads(), soon(), None).unwrap();
    let first = g.request(post(&named("TicketExtras")));
    let got = match first {
        Ok(_) => g.request(post(&named("Labels"))),
        first => first,
    };
    let last = g.records().last().expect("a record").decision;
    (got.map(|a| (a.status, a.body)), last)
}

const UNKNOWN_QUERY: Decision = Decision::Failed(Fault::Upstream(Sent::Maybe, Cause::Query));

/// A gateway older than the release does not take its newer queries. The
/// call ends as the older query left it: a failure of the site with its
/// status, any other answer as one that is too large.
#[test]
fn a_query_the_gateway_does_not_take_leaves_the_answer_before_it() {
    for told in [500, BAD, 503, 504] {
        let (got, last) = second(true, vec![site(told), gateway("board")]);
        assert_eq!(
            got.map_err(|e| format!("{e:?}")),
            Ok((told, b"{}".to_vec()))
        );
        assert_eq!(last, UNKNOWN_QUERY, "{told}");
    }
    let (got, last) = second(true, vec![site(200), gateway("board")]);
    assert!(matches!(got, Err(Error::TooLarge)), "{got:?}");
    assert_eq!(last, UNKNOWN_QUERY);
}

/// A query not taken is asked of the gateway once in a call, and again in
/// the next.
#[test]
fn a_query_not_taken_is_sent_once_in_a_call() {
    let mut g = gate();
    g.wire_mut().upstream = true;
    for _ in 0..2 {
        g.wire_mut().seen.clear();
        g.wire_mut().script.extend([site(BAD), gateway("board")]);
        g.begin(reads(), soon(), None).unwrap();
        for name in ["TicketExtras", "Labels", "Labels", "Labels"] {
            let got = g.request(post(&named(name))).map(|a| a.status);
            assert_eq!(got.ok(), Some(BAD), "{name}");
        }
        assert_eq!(g.wire().seen.len(), 2);
        g.end();
    }
}

/// The word is a gateway's for more than an unknown query. On a call's
/// first query it stays a refusal like one nobody knows, and so does any
/// other word on a later one.
#[test]
fn the_word_on_a_calls_first_query_names_no_query() {
    let (got, last) = second(true, vec![gateway("board")]);
    assert!(matches!(got, Err(Error::Unavailable(_))), "{got:?}");
    let other = Decision::Failed(Fault::Upstream(Sent::Maybe, Cause::Other));
    assert_eq!(last, other);
    let (got, last) = second(true, vec![site(BAD), gateway("boards")]);
    assert!(matches!(got, Err(Error::Unavailable(_))), "{got:?}");
    assert_eq!(last, other);
}

/// A gateway that does not know a query of the release says so by a word of
/// its own. It names the query whether or not the call asked one before, and
/// the call ends as it does for a newer query.
#[test]
fn a_query_the_gateway_does_not_know_is_told_by_its_own_cause() {
    let unknown = Decision::Failed(Fault::Upstream(Sent::Maybe, Cause::UnknownQuery));
    let mut g = gate();
    g.wire_mut().upstream = true;
    g.wire_mut().script.push_back(gateway("unknown-query"));
    g.begin(reads(), soon(), None).unwrap();
    let got = g.request(post(&named("TicketExtras")));
    assert!(matches!(got, Err(Error::Unavailable(_))), "{got:?}");
    assert_eq!(g.records().last().unwrap().decision, unknown);
    assert_eq!(g.wire().seen.len(), 1, "it was sent again");
    let (got, last) = second(true, vec![site(BAD), gateway("unknown-query")]);
    assert_eq!(got.map_err(|e| format!("{e:?}")).unwrap().0, BAD);
    assert_eq!(last, unknown);
    // From the site itself the word is part of its answer.
    let (got, last) = second(false, vec![gateway("unknown-query")]);
    assert!(got.is_ok(), "{got:?}");
    assert_eq!(last, Decision::Answered);
}

/// The site's own refusal, and the word from anyone but a gateway, are the
/// answer as it came.
#[test]
fn a_refusal_of_the_site_itself_is_the_sites_answer() {
    for (upstream, refusal) in [
        (true, site(DENIED)),
        (false, gateway("board")),
        (false, site(DENIED)),
    ] {
        let body = refusal.body.clone();
        let (got, last) = second(upstream, vec![site(BAD), refusal]);
        assert_eq!(got.map_err(|e| format!("{e:?}")), Ok((DENIED, body)));
        assert_eq!(last, Decision::Answered, "{upstream}");
    }
}
