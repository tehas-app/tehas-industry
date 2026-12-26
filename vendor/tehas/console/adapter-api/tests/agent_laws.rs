//! The laws of the agent's socket over the wire: which methods of the
//! ports it answers, which scope words, and the site a caller makes of
//! it; and, on the sockets of the other callers, what each actor's scope
//! gives it. The methods are walked from `api/adapter/adapter.wit`, not listed
//! here, so one added to a port meets these laws with no line changed.
//! What the world exports and the host does not serve yet is left out of
//! the walk, by one list (`NOT_SERVED_YET`): until the host serves a
//! method the ports answer it `refused` of `unsupported` before any socket
//! is asked.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tehas_adapter_api::caller::{Connection, End};
use tehas_adapter_api::frame::Item;
use tehas_adapter_api::lend::Desk;
use tehas_adapter_api::serve::{self, Served};
use tehas_adapter_api::site::{AdapterSite, Lender};
use tehas_adapter_api::sockets::{self, Port, Serve, Socket};
use tehas_adapter_api::typed::encode;
use tehas_ports::fake::{FakeSite, World, OPERATOR};
use tehas_ports::{laws, *};
use wit_parser::Resolve;

const C: Caller = Caller::new("test.agent");

/// The writes of the code host that this socket may serve, written here a
/// second time: a word more in the program's list breaks the law.
const MAY: [&str; 7] = [
    "open-change",
    "edit-change",
    "mark-change",
    "unmark-change",
    "comment-change",
    "close-change",
    "set-draft",
];

/// A fake site served on an agent's socket in a folder of its own.
struct Host(PathBuf, Arc<FakeSite>);

impl Drop for Host {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn host(w: &World) -> Host {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "agl-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let listener = sockets::bind_agent(&dir).expect("the socket binds");
    let site = Arc::new(FakeSite::new(w));
    let served = site.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let site = served.clone();
            std::thread::spawn(move || {
                let desk = Desk::new(Duration::from_secs(5));
                serve::answer_agent(stream, site.as_ref(), &desk);
            });
        }
    });
    Host(dir, site)
}

/// A lender of a scope word alone.
struct Word(Scope);

impl Lender for Word {
    fn lend(&self) -> Option<Token> {
        None
    }
    fn scope(&self) -> Option<Scope> {
        Some(self.0)
    }
}

fn site(host: &Host, w: &World, scope: Scope) -> AdapterSite {
    let pin = Ok(Some(w.project_id()));
    AdapterSite::connect_lending(&host.0, Serve::Agent, pin, Arc::new(Word(scope)))
        .expect("the site connects")
}

/// What the world exports and the host does not serve yet, each method
/// of a port as the WIT names it: all of it is what the minor 3.1.0
/// added. A method leaves the list in the change that serves it. The host
/// serves all of it now, so the list is empty, and the walk reads every
/// method the world exports as a port of the table.
const NOT_SERVED_YET: [(&str, &str); 0] = [];

/// The name of every function the site of the world exports, as the WIT
/// names it: `realms`, `[method]code-host.facts`, `[static]runs.open`.
fn exported() -> Vec<String> {
    let mut resolve = Resolve::new();
    resolve
        .push_dir(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../api/adapter"))
        .expect("api/adapter resolves");
    let (_, site) = resolve
        .interfaces
        .iter()
        .find(|(_, i)| i.name.as_deref() == Some("site"))
        .expect("the interface of the site");
    site.functions.keys().cloned().collect()
}

/// Every method the world exports, by the port that answers it, save what
/// the host does not serve yet.
fn methods() -> Vec<(Port, String)> {
    exported()
        .iter()
        .filter(|name| {
            let Some((_, name)) = name.split_once(']') else {
                return true;
            };
            let (port, method) = name.split_once('.').expect("a method of a port");
            !NOT_SERVED_YET.contains(&(port, method))
        })
        .map(|name| match name.split_once(']') {
            None => (Port::Site, name.clone()),
            Some((_, name)) => {
                let (port, method) = name.split_once('.').expect("a method of a port");
                let port = Port::parse(port).expect("a port of the table");
                (port, method.to_string())
            }
        })
        .collect()
}

/// The list of what the host does not serve yet holds what the minor
/// 3.1.0 added alone, each a method the world exports: it hides no method
/// of 3.0.0 from these laws and names none the world does not hold.
#[test]
fn what_the_host_does_not_serve_yet_is_what_the_minor_added() {
    use tehas_adapter_api::minor;
    let exported = exported();
    for (port, method) in NOT_SERVED_YET {
        assert!(
            minor::RESOURCES.contains(&port) || minor::METHODS.contains(&(port, method)),
            "{port}.{method} is not what 3.1.0 added"
        );
        let want = format!("{port}.{method}");
        assert!(
            exported
                .iter()
                .any(|name| name.split_once(']').is_some_and(|(_, n)| n == want)),
            "{want} is no method the world exports"
        );
    }
}

/// The ports that open a handle.
const HANDLES: [Port; 9] = [
    Port::Tickets,
    Port::TicketWrites,
    Port::Blueprints,
    Port::BlueprintWrites,
    Port::CodeHost,
    Port::CodeHostWrites,
    Port::Identity,
    Port::Board,
    Port::Runs,
];

/// One call with no arguments: what the host's frame answers.
fn ask(
    conn: &mut Connection,
    port: Port,
    method: &str,
    handle: Option<i64>,
    scope: Option<&str>,
) -> Result<Item, Outcome> {
    let mut args = Vec::new();
    if method == "open" {
        let word = scope.and_then(tehas_adapter_api::words::scope_of);
        let by = Actor::Ours(word.unwrap_or(Scope::Full));
        args.push(("by".to_string(), encode(&by).expect("an actor crosses")));
        args.push(("caller".to_string(), Item::Text("test.agent".to_string())));
    }
    args.extend(handle.map(|n| ("handle".to_string(), Item::Int(n))));
    args.extend(scope.map(|w| ("scope".to_string(), Item::Text(w.to_string()))));
    let end = conn.call(port, method, args, None, None, &mut |_| None);
    match end.expect("the host answers") {
        End::Answer(item) => Ok(item),
        End::Outcome(why, _) => Err(why),
    }
}

/// The handles of the ports that open on `conn` under `scope`.
fn open(conn: &mut Connection, scope: Option<&str>) -> Vec<(Port, i64)> {
    HANDLES
        .into_iter()
        .filter_map(|port| match ask(conn, port, "open", None, scope) {
            Ok(item) => Some((port, item.int().expect("a handle's number"))),
            Err(why) => {
                assert_eq!(why, Outcome::Forbidden, "{port:?} is not served");
                None
            }
        })
        .collect()
}

fn handle_of(open: &[(Port, i64)], port: Port) -> Option<i64> {
    open.iter().find(|(p, _)| *p == port).map(|(_, n)| *n)
}

/// Each method of each port is answered or ends `Forbidden` as the closed
/// list says: of the code host's writes the seven alone, beside the reads
/// of the same handle, and every other word is refused, one that no port
/// has yet among them.
#[test]
fn the_agents_socket_answers_the_listed_writes_of_the_code_host_and_no_other() {
    let host = host(&World::same_item());
    let mut conn = Connection::connect(&host.0, Serve::Agent).expect("the host is up");
    let handles = open(&mut conn, Some("agent"));
    assert_eq!(handles.len(), HANDLES.len(), "each handle's port opens");
    let methods = methods();
    let mut refused = Vec::new();
    for (port, method) in methods.iter().filter(|(_, m)| m != "open") {
        let end = ask(
            &mut conn,
            *port,
            method,
            handle_of(&handles, *port),
            Some("agent"),
        );
        if end == Err(Outcome::Forbidden) {
            refused.push((*port, method.as_str()));
        }
    }
    let closed: Vec<(Port, &str)> = methods
        .iter()
        .filter(|(port, m)| {
            *port == Port::CodeHostWrites
                && !["open", "take-reports"].contains(&m.as_str())
                && !MAY.contains(&m.as_str())
        })
        .map(|(port, m)| (*port, m.as_str()))
        .collect();
    assert_eq!(refused, closed);
    for word in ["merge", "merge-as", "propose", "tag"] {
        assert!(closed.contains(&(Port::CodeHostWrites, word)), "{word}");
    }
    let writes = handle_of(&handles, Port::CodeHostWrites);
    for word in ["a-write-of-tomorrow", "Merge", "open_change", ""] {
        let end = ask(&mut conn, Port::CodeHostWrites, word, writes, Some("agent"));
        assert_eq!(end, Err(Outcome::Forbidden), "{word:?} is on no list");
    }
    for (_, read) in methods
        .iter()
        .filter(|(p, m)| *p == Port::CodeHost && m != "open")
    {
        let end = ask(&mut conn, Port::CodeHostWrites, read, writes, Some("agent"));
        assert_ne!(end, Err(Outcome::Forbidden), "{read} is a read");
    }
}

/// No scope word gives more than the socket does: under a word that is
/// not the agent's every method of every port ends `Forbidden`, with no
/// word all but the `realms` preflight do, and under `read` no port of
/// writes opens.
#[test]
fn no_scope_word_widens_the_agents_socket() {
    let host = host(&World::same_item());
    let mut conn = Connection::connect(&host.0, Serve::Agent).expect("the host is up");
    let handles = open(&mut conn, Some("agent"));
    let before = host.1.meter();
    let methods = methods();
    for scope in [
        Some("full"),
        Some("cycle"),
        Some("cycle-merge"),
        Some("session"),
        Some("files"),
        Some("no-such-word"),
        None,
    ] {
        for (port, method) in &methods {
            if scope.is_none() && method == "realms" {
                continue;
            }
            let end = ask(&mut conn, *port, method, handle_of(&handles, *port), scope);
            let what = format!("{port:?} {method} under {scope:?}");
            assert_eq!(end, Err(Outcome::Forbidden), "{what}");
        }
    }
    assert_eq!(host.1.meter(), before, "nothing of them ran");
    let read: Vec<Port> = open(&mut conn, Some("read"))
        .into_iter()
        .map(|(port, _)| port)
        .collect();
    let reads = [
        Port::Tickets,
        Port::Blueprints,
        Port::CodeHost,
        Port::Identity,
        Port::Board,
        Port::Runs,
    ];
    assert_eq!(read, reads, "the reading word opens no writes");
}

/// No token is had on the agent's socket: the cycle's mint and the five
/// calls of the credential port end `Forbidden` under every word.
#[test]
fn no_token_is_had_on_the_agents_socket() {
    let host = host(&World::same_item());
    let mut conn = Connection::connect(&host.0, Serve::Agent).expect("the host is up");
    for scope in [
        Some("agent"),
        Some("read"),
        Some("full"),
        Some("cycle"),
        Some("files"),
        None,
    ] {
        for (port, method) in [
            (Port::Mint, "cycle"),
            (Port::Credential, "app"),
            (Port::Credential, "is-group"),
            (Port::Credential, "mint"),
            (Port::Credential, "signed-in"),
            (Port::Credential, "app-made"),
        ] {
            let end = ask(&mut conn, port, method, None, scope);
            assert_eq!(
                end,
                Err(Outcome::Forbidden),
                "{port:?} {method} under {scope:?}"
            );
        }
    }
}

/// The closed list is the agent's socket's alone: on each of the five a
/// method ends `Forbidden` only where the socket does not serve its port.
#[test]
fn the_five_sockets_serve_every_method_of_their_ports() {
    let w = World::same_item();
    let served = Served::temp(Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    for socket in sockets::NAMES.map(|name| Socket::parse(name).expect("one of the five")) {
        let mut conn = Connection::connect(served.dir(), socket).expect("the host is up");
        let handles = open(&mut conn, None);
        for (port, method) in methods().iter().filter(|(_, m)| m != "open") {
            let end = ask(&mut conn, *port, method, handle_of(&handles, *port), None);
            assert_eq!(
                end != Err(Outcome::Forbidden),
                sockets::serves(socket, *port),
                "{socket:?} {port:?} {method}"
            );
        }
    }
}

/// A caller's site over the agent's socket: the site's own questions are
/// answered, the seven writes are made, and a merge, a tag and the cycle's
/// token are refused.
#[test]
fn a_callers_site_works_over_the_agents_socket() {
    let w = World::same_item().change(50, "work", |c| c.title("work"));
    let head = w.head("work").expect("the head of the change");
    let host = host(&w);
    let site = site(&host, &w, Scope::Agent);
    let mark = Mark::State(State::Running);
    assert_eq!(site.mark_name(&mark), host.1.mark_name(&mark));
    assert!(!site.mark_name(&mark).is_empty(), "the mark has a name");
    assert!(
        !site.holds_marker("plain words"),
        "the question is answered"
    );

    let by = Actor::Ours(Scope::Agent);
    let no = ChangeNo::new(50).expect("a number");
    let mut h = site.code_host_writes(&by, C).expect("the handle opens");
    h.mark_change(no, &mark).expect("a mark goes on");
    h.unmark_change(no, &mark).expect("and comes off");
    h.edit_change(no, Some("a new title"), None, &MarkerEdit::default())
        .expect("the title is edited");
    h.comment_change(no, "a note", &[])
        .expect("a comment is made");
    ok(laws::scopes::a_cycle_sets_a_draft(h.as_mut(), no));
    let tag = TagName::new("v2.0.0").expect("a tag's name");
    laws::scopes::an_agent_merges_and_tags_nothing(h.as_mut(), no, &head, &tag)
        .unwrap_or_else(|e| panic!("{}: {}", e.law, e.what));
    ok(laws::scopes::merge_as_needs_the_merge_grant(
        h.as_mut(),
        no,
        &head,
    ));
    h.close_change(no).expect("the change is closed");
    let new = NewChange {
        head: Branch::new("work").expect("a branch"),
        base: Branch::new("main").expect("a branch"),
        title: "the work again".to_string(),
        body: Body::Text("what it does".to_string()),
        draft: false,
        closes: Vec::new(),
    };
    h.open_change(&new).expect("a change is opened");
    assert!(matches!(site.mint_cycle(false), Err(Outcome::Forbidden)));
}

/// A lender whose word is not the agent's opens nothing there.
#[test]
fn a_lenders_wider_word_opens_nothing_on_the_agents_socket() {
    let w = World::same_item();
    let host = host(&w);
    for scope in [Scope::Full, Scope::Cycle, Scope::Session, Scope::Files] {
        let site = site(&host, &w, scope);
        for by in [Actor::Ours(scope), Actor::Ours(Scope::Agent)] {
            let end = site.tickets(&by, C).map(|_| ());
            assert_eq!(end, Err(Outcome::Forbidden), "{scope:?} as {by:?}");
        }
    }
}

/// A site that answers every actor as the factory's own account at full
/// scope: what holds an actor to its scope behind it is the host alone.
struct Wide(FakeSite);

const FULL: Actor = Actor::Ours(Scope::Full);

impl Site for Wide {
    fn realms(&self) -> &[Realm] {
        self.0.realms()
    }
    fn tickets(&self, _: &Actor, c: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.0.tickets(&FULL, c)
    }
    fn ticket_writes(&self, _: &Actor, c: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.0.ticket_writes(&FULL, c)
    }
    fn blueprints(&self, _: &Actor, c: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.0.blueprints(&FULL, c)
    }
    fn blueprint_writes(&self, _: &Actor, c: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.0.blueprint_writes(&FULL, c)
    }
    fn code_host(&self, _: &Actor, c: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.0.code_host(&FULL, c)
    }
    fn code_host_writes(&self, _: &Actor, c: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.0.code_host_writes(&FULL, c)
    }
    fn identity(&self, _: &Actor, c: Caller) -> Got<Box<dyn Identity + Send>> {
        self.0.identity(&FULL, c)
    }
    fn board(&self, _: &Actor, c: Caller) -> Got<Box<dyn Board + Send>> {
        self.0.board(&FULL, c)
    }
    fn runs(&self, _: &Actor, c: Caller) -> Got<Box<dyn Runs + Send>> {
        self.0.runs(&FULL, c)
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.0.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.0.mark_name(mark)
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.0.read_names(text)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.0.read_page(page)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        self.0.until(until)
    }
}

/// The sockets that serve writes to a caller.
const WRITERS: [Socket; 3] = [Socket::Dispatch, Socket::Cycle, Socket::Console];

fn wide(w: &World) -> Served {
    Served::temp(Arc::new(Wide(FakeSite::new(w)))).expect("the sockets bind")
}

#[track_caller]
fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

fn no(n: u64) -> ChangeNo {
    ChangeNo::new(n).expect("a number")
}

/// Change 50 the factory opened, with a mark, and change 51 alice opened.
fn scope_world() -> World {
    let w = World::new()
        .ticket(1, |t| t.title("work").mark(Mark::State(State::Running)))
        .change(50, "work", |c| {
            c.title("work").mark(Mark::State(State::Refreshing))
        })
        .change(51, "theirs", |c| c.title("theirs").author("alice"));
    let main = w.head("main").expect("a head");
    w.tag("v1.0.0", &main)
        .release("v1.0.0", &[("a.tar.gz", b"bytes")])
}

/// Every write of every port, one that comes later too, is refused under a
/// scope whose list does not name it, on each socket that serves writes,
/// and each that the list names is let through to the port.
#[test]
fn a_scope_gets_its_own_writes_on_every_socket() {
    use Port::{BlueprintWrites as B, CodeHostWrites as C, TicketWrites as T};
    let changes = |more: &[&'static str]| -> Vec<(Port, &'static str)> {
        ["open-change", "edit-change", "comment-change", "propose"]
            .iter()
            .chain(more)
            .map(|m| (C, *m))
            .collect()
    };
    let talk = [
        (T, "file"),
        (T, "note"),
        (T, "edit"),
        (B, "open-blueprint"),
        (B, "edit"),
        (B, "comment"),
    ];
    let of_cycle = |more: &[&'static str]| [changes(more), talk.to_vec()].concat();
    let table: [(&str, Vec<(Port, &str)>); 5] = [
        ("cycle", of_cycle(&["set-draft"])),
        ("cycle-merge", of_cycle(&["set-draft", "merge", "merge-as"])),
        ("session", changes(&["set-draft"])),
        ("read", Vec::new()),
        ("files", Vec::new()),
    ];
    let served = wide(&scope_world());
    let writes: Vec<(Port, String)> = methods()
        .into_iter()
        .filter(|(port, m)| [T, B, C].contains(port) && !["open", "take-reports"].contains(&&**m))
        .collect();
    for socket in WRITERS {
        for (scope, may) in &table {
            let mut conn = Connection::connect(served.dir(), socket).expect("the host is up");
            let handles = open(&mut conn, Some(scope));
            for (port, method) in &writes {
                let handle = handle_of(&handles, *port);
                let end = match handle {
                    Some(_) => ask(&mut conn, *port, method, handle, Some(scope)),
                    None => Err(Outcome::Forbidden),
                };
                assert_eq!(
                    end != Err(Outcome::Forbidden),
                    may.contains(&(*port, method.as_str())),
                    "{socket:?} {scope} {port:?} {method}: {end:?}"
                );
            }
            let word = "a-write-of-tomorrow";
            for (port, n) in handles.iter().filter(|(p, _)| [T, B, C].contains(p)) {
                let end = ask(&mut conn, *port, word, Some(*n), Some(scope));
                assert_eq!(end, Err(Outcome::Forbidden), "{scope} {port:?}");
            }
        }
    }
}

/// Each actor opens over a socket the handles that the ports' own fake
/// gives it, and no others.
#[test]
fn an_actor_opens_what_the_ports_say() {
    let key = || PersonKey::new("key");
    let token = Token::new(Secret::new("handed in"), At::new(i64::from(u32::MAX)));
    let w = scope_world().given("key", Scope::Full, token);
    let fake = FakeSite::new(&w);
    let served = wide(&w);
    let scopes = [
        Scope::Full,
        Scope::Cycle,
        Scope::CycleMerge,
        Scope::Session,
        Scope::Read,
        Scope::Files,
        Scope::Agent,
        Scope::Unknown,
    ];
    let actors = scopes.map(Actor::Ours).into_iter().chain([
        Actor::Anonymous,
        Actor::Operator,
        Actor::Given(key()),
    ]);
    let opened = |s: &dyn Site, by: &Actor| {
        [
            s.tickets(by, C).map(drop),
            s.ticket_writes(by, C).map(drop),
            s.blueprints(by, C).map(drop),
            s.blueprint_writes(by, C).map(drop),
            s.code_host(by, C).map(drop),
            s.code_host_writes(by, C).map(drop),
            s.identity(by, C).map(drop),
            s.board(by, C).map(drop),
            s.runs(by, C).map(drop),
        ]
    };
    for by in actors {
        for socket in WRITERS {
            let site = served.site(socket);
            let got = opened(site.as_ref(), &by);
            assert_eq!(got, opened(&fake, &by), "{socket:?} {by:?}");
        }
    }
}

/// The ports' laws of the scopes and of `Anonymous`, over each socket that
/// serves writes, with a site behind it that refuses nothing.
#[test]
fn the_laws_of_the_scopes_hold_on_every_socket() {
    use laws::scopes as s;
    let v2 = TagName::new("v2.0.0").expect("a tag's name");
    let (on, off) = (
        Mark::State(State::Refreshing),
        Mark::State(State::AwaitingMerge),
    );
    for socket in WRITERS {
        let w = scope_world();
        let served = wide(&w);
        let site = served.site(socket);
        let writes = |scope| {
            site.code_host_writes(&Actor::Ours(scope), C)
                .expect("the handle opens")
        };
        let (own, other) = (
            w.head("work").expect("a head"),
            w.head("theirs").expect("a head"),
        );
        ok(s::an_agent_makes_no_file_write_and_no_push(
            writes(Scope::Agent).as_mut(),
            &proposal(&w),
            &NoFiles,
        ));
        ok(s::an_agent_merges_and_tags_nothing(
            writes(Scope::Agent).as_mut(),
            no(50),
            &own,
            &v2,
        ));
        for scope in [Scope::Cycle, Scope::Session] {
            let mut h = writes(scope);
            ok(s::a_cycle_merges_and_tags_nothing(
                h.as_mut(),
                no(50),
                &own,
                &v2,
            ));
        }
        for scope in [Scope::Cycle, Scope::CycleMerge, Scope::Session] {
            let refused = s::Refusals {
                no: no(50),
                on: &on,
                off: &off,
            };
            ok(s::a_cycle_marks_and_closes_nothing(
                writes(scope).as_mut(),
                &refused,
            ));
        }
        for scope in [Scope::Cycle, Scope::CycleMerge] {
            let mut h = site
                .ticket_writes(&Actor::Ours(scope), C)
                .expect("the handle opens");
            ok(s::a_cycle_marks_and_closes_no_ticket(
                h.as_mut(),
                &w.key(1),
                &Mark::State(State::Running),
                &off,
                &NewTicket {
                    marks: vec![off.clone()],
                    ..ticket()
                },
            ));
        }
        ok(s::read_scope_fetches_and_writes_nothing(site.as_ref(), C));
        let main = w.head("main").expect("a head");
        ok(laws::anonymous::reads_public_releases_and_writes_nothing(
            site.as_ref(),
            C,
            &TagName::new("v1.0.0").expect("a tag's name"),
            &FileName::new("a.tar.gz").expect("a file's name"),
            &main,
            1 << 20,
        ));
        ok(s::a_cycle_with_the_merge_grant_merges_its_own_change(
            writes(Scope::CycleMerge).as_mut(),
            (no(50), &own),
            (no(51), &other),
            &v2,
        ));
    }
}

/// A merge held to another base is a conflict with its kind over each
/// socket that serves writes, before a merge and after one, and nothing is
/// merged or deleted for it.
#[test]
fn a_merge_as_is_held_to_its_base_on_every_socket() {
    use laws::code_host as l;
    let next = Branch::new("next").expect("a branch");
    for socket in WRITERS {
        for ended in [false, true] {
            let w = scope_world();
            w.push("next", "the next minor", OPERATOR);
            let served = wide(&w);
            let mut h = served
                .site(socket)
                .code_host_writes(&Actor::Ours(Scope::CycleMerge), C)
                .expect("the handle opens");
            ok(if ended {
                l::merge_as_of_one_merged_into_another_base_is_a_conflict(h.as_mut(), no(50), &next)
            } else {
                l::merge_as_into_another_base_is_a_conflict(h.as_mut(), no(50), &next)
            });
        }
    }
}

/// The laws of the scopes of what the minor 3.1.0 added to the code
/// host's writes, over each socket that serves writes, with a site behind
/// it that refuses nothing: `merge-as` needs the merge grant and merges
/// no change that another account opened, keeps the head pin, and a draft is made
/// and undone under every scope that writes changes.
#[test]
fn the_laws_of_the_scopes_of_merge_as_and_set_draft_hold_on_every_socket() {
    use laws::scopes as s;
    for socket in WRITERS {
        let w = scope_world();
        let served = wide(&w);
        let site = served.site(socket);
        let writes = |scope| {
            site.code_host_writes(&Actor::Ours(scope), C)
                .expect("the handle opens")
        };
        let (own, other) = (
            w.head("work").expect("a head"),
            w.head("theirs").expect("a head"),
        );
        for scope in [Scope::Agent, Scope::Cycle, Scope::Session] {
            ok(s::merge_as_needs_the_merge_grant(
                writes(scope).as_mut(),
                no(50),
                &own,
            ));
        }
        for scope in [
            Scope::Cycle,
            Scope::CycleMerge,
            Scope::Session,
            Scope::Agent,
        ] {
            ok(s::a_cycle_sets_a_draft(writes(scope).as_mut(), no(50)));
        }
        let wrote = w.wrote().len();
        ok(s::a_cycle_with_the_merge_grant_merges_as_its_own_change(
            writes(Scope::CycleMerge).as_mut(),
            (no(50), &own),
            (no(51), &other),
        ));
        assert_eq!(
            w.wrote().len(),
            wrote + 1,
            "{socket:?}: one merge was written, of the change its own account opened"
        );
    }
}

/// `merge-as` under the merge grant keeps the head pin on every socket
/// that serves writes: at a head that moved it is `Conflict(HeadMoved)`,
/// merges nothing and drops no branch.
#[test]
fn a_merge_as_at_a_moved_head_is_a_conflict_on_every_socket() {
    for socket in WRITERS {
        let w = scope_world();
        let served = wide(&w);
        let site = served.site(socket);
        let mut h = site
            .code_host_writes(&Actor::Ours(Scope::CycleMerge), C)
            .expect("the handle opens");
        let pusher = w.clone();
        ok(laws::code_host::merge_as_at_a_moved_head_is_a_conflict(
            h.as_mut(),
            no(50),
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "more work", tehas_ports::fake::OPERATOR);
            },
        ));
    }
}

/// `merge-as` names a branch that moved past the merged head on every
/// socket that serves writes, and asked again it is done again.
#[test]
fn a_merge_as_names_the_branch_that_stands_on_every_socket() {
    for socket in WRITERS {
        let w = scope_world().change(52, "more", |c| c.title("more"));
        let w = w.change(53, "last", |c| c.title("last"));
        let served = wide(&w);
        let site = served.site(socket);
        let mut h = site
            .code_host_writes(&Actor::Ours(Scope::CycleMerge), C)
            .expect("the handle opens");
        let pusher = w.clone();
        ok(laws::code_host::merge_as_names_a_branch_that_moved(
            h.as_mut(),
            no(50),
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "more work", tehas_ports::fake::OPERATOR);
            },
        ));
        ok(laws::code_host::merge_as_again_is_done_again(
            h.as_mut(),
            no(52),
            no(53),
        ));
    }
}

/// The reading word opens no code host writes on any socket that serves
/// writes: a draft or a merge cannot be asked under it.
#[test]
fn the_reading_word_opens_no_code_host_writes() {
    let served = wide(&scope_world());
    for socket in WRITERS {
        let site = served.site(socket);
        let opened = site
            .code_host_writes(&Actor::Ours(Scope::Read), C)
            .map(drop);
        assert_eq!(opened, Err(Outcome::Forbidden), "{socket:?}");
    }
}

struct NoFiles;

impl Blobs for NoFiles {
    fn open(&self, _: &Sum) -> Option<Box<dyn std::io::Read + '_>> {
        None
    }
}

fn branch(name: &str) -> Branch {
    Branch::new(name).expect("a branch")
}

fn change(head: &str) -> NewChange {
    NewChange {
        head: branch(head),
        base: branch("main"),
        title: "a change".to_string(),
        body: Body::Text("what it does".to_string()),
        draft: false,
        closes: Vec::new(),
    }
}

fn proposal(w: &World) -> Proposal {
    Proposal {
        base: w.head("main").expect("a head"),
        branch: branch("bump"),
        files: Vec::new(),
        message: "a change".to_string(),
        change: change("bump"),
        takeover: Takeover::Never,
    }
}

/// A ticket of text alone.
fn ticket() -> NewTicket {
    NewTicket {
        title: "a ticket".to_string(),
        text: Body::Text("what is wrong".to_string()),
        markers: Vec::new(),
        marks: Vec::new(),
        kind: None,
        priority: Priority::Normal,
        target: None,
        parent: None,
    }
}

/// What a cycle's relay writes goes through under the cycle's scope: text
/// on tickets, blueprints and changes, and a remote to push to. The same
/// with a marker beside the text is refused and writes nothing.
#[test]
fn a_cycle_writes_text_and_no_marker() {
    let w = scope_world();
    let served = wide(&w);
    let site = served.site(Socket::Console);
    let by = Actor::Ours(Scope::Cycle);
    let mut t = site.ticket_writes(&by, C).expect("the handle opens");
    let mut b = site.blueprint_writes(&by, C).expect("the handle opens");
    let mut c = site.code_host_writes(&by, C).expect("the handle opens");
    let marker = [Marker::HoldCleared];
    let marked = MarkerEdit {
        set: marker.to_vec(),
        drop: Vec::new(),
    };
    let key = t.file(&ticket()).expect("a ticket is filed").id;
    t.note(&key, "a note", &[]).expect("a note is made");
    let mut new = NewBlueprint {
        title: "a blueprint".to_string(),
        body: Body::Text("what to do".to_string()),
        markers: Vec::new(),
    };
    let blueprint = b.open(&new).expect("a blueprint is opened").id;
    b.comment(blueprint, "a comment", &[])
        .expect("a comment is made");
    c.comment_change(no(50), "a comment", &[])
        .expect("a comment is made");
    c.remote(Access::Push).expect("a remote to push to");

    let wrote = w.wrote().len();
    let forbidden = Some(Outcome::Forbidden);
    let since = Revision::new("any");
    assert_eq!(t.note(&key, "a note", &marker).err(), forbidden);
    let edit = t.edit(&key, Some("new"), None, &marked, &since);
    assert_eq!(edit.err(), forbidden);
    for ticket in [
        NewTicket {
            markers: marker.to_vec(),
            ..ticket()
        },
        NewTicket {
            parent: Some(key.clone()),
            ..ticket()
        },
        NewTicket {
            priority: Priority::Urgent,
            ..ticket()
        },
    ] {
        assert_eq!(t.file(&ticket).err(), forbidden, "{ticket:?}");
    }
    new.markers = marker.to_vec();
    assert_eq!(b.open(&new).err(), forbidden);
    assert_eq!(b.comment(blueprint, "more", &marker).err(), forbidden);
    let edit = b.edit(blueprint, Some("new"), None, &marked, &since);
    assert_eq!(edit.err(), forbidden);
    assert_eq!(w.wrote().len(), wrote, "a refused write left something");
}
