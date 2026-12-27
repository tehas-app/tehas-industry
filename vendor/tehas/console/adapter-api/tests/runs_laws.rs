//! The runs handle over the sockets: which actors and which sockets open
//! it, the page and the run the host answers through it as the ports'
//! fake answers them directly, the words it refuses, and the wrappers of
//! a site that hand it on. Nothing through it writes.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tehas_adapter_api::caller::{Connection, End};
use tehas_adapter_api::frame::Item;
use tehas_adapter_api::lend::Desk;
use tehas_adapter_api::operator::Unreached;
use tehas_adapter_api::serve::{self, Served};
use tehas_adapter_api::sockets::{self, Port, Serve, Socket};
use tehas_adapter_api::typed::encode;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::*;

const C: Caller = Caller::new("test.runs");

#[track_caller]
fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

fn id(n: u64) -> RunId {
    RunId::new(n).unwrap()
}

fn first(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn commit(c: char) -> CommitId {
    CommitId::new(c.to_string().repeat(40)).unwrap()
}

fn run(n: u64, workflow: &str, branch: Option<&str>, at: char) -> Run {
    let mut r = Run::new(id(n), CheckStatus::Done(Conclusion::Passed), commit(at));
    r.branch = branch.map(|b| Branch::new(b).unwrap());
    r.workflow = workflow.to_string();
    r.link = Some(WebLink::new(format!("https://example.test/runs/{n}")).unwrap());
    r
}

/// Four runs, oldest first: two of `main`, one of a feature, one of no
/// branch.
fn world() -> World {
    World::new()
        .workflow_run(run(11, "ci", Some("main"), 'a'))
        .workflow_run(run(12, "release", None, 'a'))
        .workflow_run(run(13, "ci", Some("feature"), 'b'))
        .workflow_run(run(14, "ci", Some("main"), 'c'))
}

fn on_main() -> RunFilter {
    RunFilter {
        branch: Some(Branch::new("main").unwrap()),
        ..RunFilter::default()
    }
}

/// The scopes that read: each opens the runs handle.
const READERS: [Scope; 6] = [
    Scope::Full,
    Scope::Cycle,
    Scope::CycleMerge,
    Scope::Session,
    Scope::Agent,
    Scope::Read,
];

/// Each scope that reads opens the runs over every socket that serves
/// them, `files` opens them nowhere, and the plugin gate serves them to
/// no one.
#[test]
fn the_runs_open_for_each_reading_scope_on_the_sockets_that_serve_them() {
    let w = world();
    let served = Served::temp(Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    for socket in sockets::NAMES.map(|n| Socket::parse(n).expect("one of the five")) {
        let site = served.site(socket);
        for scope in READERS {
            let opened = site.runs(&Actor::Ours(scope), C).map(drop);
            if socket == Socket::PluginGate {
                assert_eq!(opened, Err(Outcome::Forbidden), "{socket:?} {scope:?}");
            } else {
                assert_eq!(opened, Ok(()), "{socket:?} {scope:?}");
            }
        }
        let files = site.runs(&Actor::Ours(Scope::Files), C).map(drop);
        assert_eq!(files, Err(Outcome::Forbidden), "{socket:?} files");
    }
    assert!(w.wrote().is_empty(), "nothing was written");
}

/// The ports' laws of the runs hold over the socket, and the socket
/// answers the very page and the very refusal the fake gives directly.
#[test]
fn the_runs_over_the_socket_are_the_fakes_own() {
    let w = world();
    let served = Served::temp(Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let fake = FakeSite::new(&w);
    for (socket, scope) in [
        (Socket::Cycle, Scope::Cycle),
        (Socket::Mcp, Scope::Read),
        (Socket::Dispatch, Scope::Full),
        (Socket::Console, Scope::Session),
    ] {
        let by = Actor::Ours(scope);
        let site = served.site(socket);
        let mut over = site.runs(&by, C).expect("the runs open");
        let mut direct = fake.runs(&by, C).expect("the runs open");
        let newest = [id(14), id(11)];
        ok(laws::runs::a_list_keeps_its_filter(
            over.as_mut(),
            &on_main(),
            &newest,
        ));
        ok(laws::runs::a_listed_run_reads_back_the_same(
            over.as_mut(),
            &RunFilter::default(),
        ));
        ok(laws::runs::an_unknown_run_is_not_found(
            over.as_mut(),
            id(99),
        ));
        for n in 1..=5 {
            assert_eq!(
                over.recent(&RunFilter::default(), first(n)),
                direct.recent(&RunFilter::default(), first(n)),
                "{socket:?} a page of {n}"
            );
        }
        assert_eq!(over.run(id(13)), direct.run(id(13)));
        assert_eq!(over.run(id(99)), Err(Outcome::NotFound));
        assert!(over.take_reports().is_ok(), "{socket:?} reports");
    }
    assert!(w.wrote().is_empty(), "nothing was written");
}

/// One raw call on `conn`: its end, the answer's item or the outcome.
fn call(conn: &mut Connection, method: &str, args: Vec<(String, Item)>) -> Result<Item, Outcome> {
    match conn
        .call(Port::Runs, method, args, None, None, &mut |_| None)
        .expect("the host answers")
    {
        End::Answer(item) => Ok(item),
        End::Outcome(why, _) => Err(why),
    }
}

/// The runs handle opened as `scope` on `conn`, its number.
fn open(conn: &mut Connection, scope: Scope, word: Option<&str>) -> Result<i64, Outcome> {
    let mut args = vec![
        (
            "by".to_string(),
            encode(&Actor::Ours(scope)).expect("an actor crosses"),
        ),
        ("caller".to_string(), Item::Text(C.as_str().to_string())),
    ];
    args.extend(word.map(|w| ("scope".to_string(), Item::Text(w.to_string()))));
    call(conn, "open", args).map(|item| item.int().expect("a handle's number"))
}

fn on(handle: i64, args: Item) -> Vec<(String, Item)> {
    vec![
        ("handle".to_string(), Item::Int(handle)),
        ("args".to_string(), args),
    ]
}

/// A page of none is refused before the handle is asked, a word that is
/// no method of the runs is unsupported, and a number that is no run's
/// is refused as one that does not read.
#[test]
fn the_runs_refuse_a_page_of_none_and_a_word_they_do_not_have() {
    let w = world();
    let served = Served::temp(Arc::new(FakeSite::new(&w))).expect("the sockets bind");
    let mut conn = Connection::connect(served.dir(), Socket::Cycle).expect("the host is up");
    let h = open(&mut conn, Scope::Cycle, None).expect("the runs open");
    let sent = w.sent();
    let none = encode(&(RunFilter::default(), 0u32)).expect("the arguments cross");
    assert_eq!(
        call(&mut conn, "recent", on(h, none)),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    let zero = encode(&(0u64,)).expect("the arguments cross");
    assert_eq!(
        call(&mut conn, "run", on(h, zero)),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    assert_eq!(w.sent(), sent, "nothing of them was asked");
    for word in ["runs", "recent_runs", "cancel", "rerun", ""] {
        let args = encode(&()).expect("the arguments cross");
        assert_eq!(
            call(&mut conn, word, on(h, args)),
            Err(Outcome::Refused(Refusal::Unsupported)),
            "{word:?}"
        );
    }
    assert!(w.wrote().is_empty(), "nothing was written");
}

/// A fake site served on an agent's socket in a folder of its own.
struct AgentHost(PathBuf);

impl Drop for AgentHost {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn agent_host(w: &World) -> AgentHost {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "rnl-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let listener = sockets::bind_agent(&dir).expect("the socket binds");
    let site = Arc::new(FakeSite::new(w));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let site = site.clone();
            std::thread::spawn(move || {
                let desk = Desk::new(Duration::from_secs(5));
                serve::answer_agent(stream, site.as_ref(), &desk);
            });
        }
    });
    AgentHost(dir)
}

/// On the agent's socket the runs open for the agent's word and the
/// reading word alone, each as itself, and read the page there.
#[test]
fn the_agents_socket_opens_the_runs_for_its_two_words_alone() {
    let w = world();
    let host = agent_host(&w);
    for scope in [Scope::Agent, Scope::Read] {
        let word = if scope == Scope::Agent {
            "agent"
        } else {
            "read"
        };
        let mut conn = Connection::connect(&host.0, Serve::Agent).expect("the host is up");
        let h = open(&mut conn, scope, Some(word)).expect("the runs open");
        let args = encode(&(on_main(), first(1))).expect("the arguments cross");
        let mut args = on(h, args);
        args.push(("scope".to_string(), Item::Text(word.to_string())));
        let page = call(&mut conn, "recent", args).expect("the page is answered");
        let page: Got<Took<Run>> = tehas_adapter_api::typed::decode(&page).expect("a page");
        let page = page.expect("the page reads");
        assert_eq!(
            page.items.iter().map(|r| r.id).collect::<Vec<_>>(),
            [id(14)]
        );
        assert!(page.more, "{scope:?}");
    }
    for (scope, word) in [
        (Scope::Full, "full"),
        (Scope::Cycle, "cycle"),
        (Scope::Session, "session"),
        (Scope::Files, "files"),
        (Scope::Agent, "read"),
    ] {
        let mut conn = Connection::connect(&host.0, Serve::Agent).expect("the host is up");
        assert_eq!(
            open(&mut conn, scope, Some(word)),
            Err(Outcome::Forbidden),
            "{scope:?} as {word}"
        );
    }
    assert!(w.wrote().is_empty(), "nothing was written");
}

/// A site that could not be reached answers the runs as it answers every
/// other handle, and a served site in a caller's hands hands them on.
#[test]
fn the_wrappers_of_a_site_hand_the_runs_on() {
    let down = Unreached {
        why: "down".to_string(),
    };
    assert_eq!(
        down.runs(&Actor::Ours(Scope::Full), C).map(drop),
        Err(Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::No,
        })
    );
    let w = world();
    let site = Served::temp(Arc::new(FakeSite::new(&w)))
        .expect("the sockets bind")
        .into_site(Socket::Cycle);
    let mut h = site
        .runs(&Actor::Ours(Scope::Cycle), C)
        .expect("the runs open");
    let page = h.recent(&on_main(), first(5)).expect("the page reads");
    assert_eq!(
        page.items.iter().map(|r| r.id).collect::<Vec<_>>(),
        [id(14), id(11)]
    );
    assert!(!page.more);
}
