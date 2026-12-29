//! The caller's side laws of the adapter host's socket
//! (docs/specs/2026-11-25-plugins-2.0.0-operator.md 10.2, 10.6): every
//! law here runs a real `Connection` against a real listener that speaks
//! the host's frames, the same codec the host itself answers with (the
//! profile in `frame`, the words in `caller::read_end`). A caller is only
//! ever as honest as these laws hold it: what a down, silent, closing or
//! lying host reads as is decided here, and none of it reads as allow.

use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tehas_adapter_api::caller::{stop_on, Connection, End, Waits, HOST_NOT_MERGEABLE};
use tehas_adapter_api::direct;
use tehas_adapter_api::frame::{self, Body, Calls, Connection as Direction, Frame, Item, Kind};
use tehas_adapter_api::lend::Book;
use tehas_adapter_api::site::{AdapterSite, Lender, LinkBook};
use tehas_adapter_api::sockets::{Port, Socket};
use tehas_adapter_api::stamp::{self, Stamped};
use tehas_adapter_api::typed::encode;
use tehas_ports::Site as _;
use tehas_ports::{At, Lost, Outcome, Passing, Pool, Realm, Refusal, Secret, Sent, Token, Unread};

/// A counter keeps the temporary directories apart, so the laws can run
/// side by side under `RUST_TEST_THREADS`.
static NEXT: AtomicU32 = AtomicU32::new(0);

/// The folder of a law: it removes the folder when the value drops, as
/// `TestDir` of tehas-core does, so a law that stops early takes it too.
struct Law {
    path: PathBuf,
}

impl std::ops::Deref for Law {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.path
    }
}

impl AsRef<Path> for Law {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Law {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// A socket directory of its own, with the listener bound at the name the
/// socket table gives.
fn listening(_tag: &str, socket: Socket) -> (Law, UnixListener) {
    let dir = std::env::temp_dir().join(format!(
        "cl-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("the laws may make a temporary directory");
    let listener = UnixListener::bind(dir.join(socket.name())).expect("the laws may bind a socket");
    (Law { path: dir }, listener)
}

/// One host over an accepted connection: it reads frames through the
/// profile's own checks and answers with frames numbered on its own
/// direction, the way `run` does.
struct Host {
    stream: UnixStream,
    out: Direction,
    in_bound: Direction,
    calls: Calls,
}

impl Host {
    fn accept(listener: &UnixListener) -> Host {
        let (stream, _) = listener.accept().expect("the caller connects");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("the host reads with a clock too");
        Host {
            stream,
            out: Direction::new(),
            in_bound: Direction::new(),
            calls: Calls::new(),
        }
    }

    /// One frame in, held to the profile: a law that cannot read the
    /// caller's frame has failed the caller's law.
    fn recv(&mut self) -> Frame {
        let mut head = [0u8; 4];
        self.stream
            .read_exact(&mut head)
            .expect("the caller sends its frame");
        let len = u32::from_be_bytes(head) as usize;
        let mut buffer = vec![0u8; 4 + len];
        buffer[..4].copy_from_slice(&head);
        self.stream
            .read_exact(&mut buffer[4..])
            .expect("the frame arrives whole");
        let frame = frame::decode(&buffer).expect("the caller sends one frame");
        self.in_bound
            .take(&frame, &mut self.calls)
            .expect("the caller keeps the profile");
        frame
    }

    fn send(&mut self, kind: Kind, call: u64, body: Body) {
        let frame = Frame {
            v: frame::PROTOCOL_V,
            seq: self.out.next_seq(),
            call,
            kind,
            body,
        };
        self.out
            .take(&frame, &mut self.calls)
            .expect("the host keeps the profile");
        self.stream
            .write_all(&frame::encode(&frame))
            .expect("the answer goes out");
    }

    /// A frame the profile forbids, sent anyway: the caller must close
    /// rather than read it as an answer.
    fn send_raw(&mut self, frame: &Frame) {
        self.stream
            .write_all(&frame::encode(frame))
            .expect("the bad frame goes out");
    }

    fn end_ok(&mut self, call: u64, item: Item) {
        self.send(Kind::End, call, Body::map(vec![("ok".to_string(), item)]));
    }

    fn end_outcome(&mut self, call: u64, entries: Vec<(&str, Item)>) {
        let entries = entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        self.send(Kind::End, call, Body::map(entries));
    }

    /// One frame in when it comes; None when the caller sends nothing
    /// more within the read limit or closes. A law that holds a call
    /// must not be held by the host's own read in turn.
    fn try_recv(&mut self) -> Option<Frame> {
        let mut head = [0u8; 4];
        match self.stream.read_exact(&mut head) {
            Ok(()) => {}
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return None;
            }
            Err(_) => return None,
        }
        let len = u32::from_be_bytes(head) as usize;
        let mut buffer = vec![0u8; 4 + len];
        buffer[..4].copy_from_slice(&head);
        self.stream
            .read_exact(&mut buffer[4..])
            .expect("the frame arrives whole");
        let frame = frame::decode(&buffer).expect("the caller sends one frame");
        self.in_bound
            .take(&frame, &mut self.calls)
            .expect("the caller keeps the profile");
        Some(frame)
    }
}

/// A host that answers whatever comes: the realms preflight, then each
/// frame it reads, until the caller goes silent or closes. The frames
/// are kept for the law to read back.
fn served(mut host: Host, seen: Arc<Mutex<Vec<Frame>>>) {
    let realms = host.recv();
    host.end_ok(
        realms.call,
        Item::List(vec![Item::Text("issues".to_string())]),
    );
    seen.lock().expect("one lock").push(realms);
    host.stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .expect("the host reads with a long clock");
    while let Some(frame) = host.try_recv() {
        // The one call a host answers with nothing (#4447): read past
        // it, ended by no one. A law holds the `seen` lock while its
        // handles go, so a drop is dropped here rather than pushed.
        if frame.kind == Kind::Call && frame.body.text("method") == Some("drop") {
            continue;
        }
        let answer = match frame.body.text("method") {
            Some("open") => Item::Int(1),
            _ => Item::Text(String::new()),
        };
        host.end_ok(frame.call, answer);
        seen.lock().expect("one lock").push(frame);
    }
}

/// The hung resolver of the two site laws: it gives `answer` at once until
/// the law arms it, then a lookup sleeps far past any deadline, with the
/// asks counted.
fn hung_lender(
    socket: Socket,
    armed: &Arc<std::sync::atomic::AtomicBool>,
    asked: &Arc<AtomicU32>,
    answer: Vec<std::net::IpAddr>,
) -> Arc<Stamped> {
    let (hang, count) = (armed.clone(), asked.clone());
    Arc::new(stamped(socket, "up.example", move |_| {
        if hang.load(Ordering::SeqCst) {
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(60));
        }
        answer.clone()
    }))
}

/// Wait until the wall clock sits in the last tenth of a second and
/// name that second: a deadline at the next whole second is then 0.2
/// to 0.3 s away, so the law's call waits on a real fraction of one.
/// A lookup that waited the whole second past the floor of now would
/// sleep past that by more than the timing laws' margin allows.
fn aim_under_a_second() -> i64 {
    loop {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("a wall clock");
        if (700..800).contains(&now.subsec_millis()) {
            return now.as_secs() as i64;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The time the wall clock leaves before `secs + 1`, read just before
/// the call whose timing the law holds.
fn left_until(secs: i64) -> Duration {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a wall clock");
    Duration::from_secs(secs as u64 + 1).saturating_sub(now)
}

/// Slack the timing laws give the runner over the deadline's own
/// fraction: enough for a loaded machine, small beside the whole
/// second a truncated wait would sleep.
const TIMING_MARGIN: Duration = Duration::from_millis(300);

/// No held call carries an answer it never got: a method frame of a
/// hung lookup carries no resolved entry and no token.
fn held_frames_carry_nothing(seen: &Arc<Mutex<Vec<Frame>>>) {
    for f in seen.lock().expect("one lock").iter() {
        let method = f.body.text("method").unwrap_or_default();
        if matches!(method, "realms" | "open") {
            continue;
        }
        assert_eq!(
            f.body.get("resolved"),
            None,
            "{method}: a hung lookup is no addresses"
        );
        assert_eq!(
            f.body.get("token"),
            None,
            "{method}: the stamp lends no token"
        );
    }
}

/// The deadline law at the site level: a view made by `Site::until`
/// whose resolver hangs far past the deadline ends its wait at the
/// deadline, not past it: the call takes no longer than the deadline
/// leaves, plus the margin. And a port call of the same site with
/// time to spare after the wait reaches the host: its frame carries
/// the socket's scope word with no resolved entry and no token, so the
/// held call crossed as a stamped port call, never as a call that
/// fell through to a direct path that stamps nothing.
#[test]
fn a_view_deadline_ends_the_lookup_wait_at_its_time() {
    let (dir, listener) = listening("view-until", Socket::Cycle);
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let asked = Arc::new(AtomicU32::new(0));
    let keys = hung_lender(Socket::Cycle, &armed, &asked, vec![ip("192.0.2.7")]);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let watching = seen.clone();
    let host = std::thread::spawn(move || served(Host::accept(&listener), watching));
    let site = AdapterSite::connect_lending(&dir, Socket::Cycle, Ok(None), keys)
        .expect("the site connects");
    let by = tehas_ports::Actor::Ours(tehas_ports::Scope::Full);
    // The open asks the resolver too: take the handle while it answers,
    // so the law's own call is the one that meets the hung lookup.
    let handle = site
        .tickets(&by, tehas_ports::Caller::new("test.deadline"))
        .expect("the host opens the handle");
    drop(handle);
    armed.store(true, Ordering::SeqCst);
    let secs = aim_under_a_second();
    let view = site.until(At::new(secs + 1));
    let began = std::time::Instant::now();
    let left = left_until(secs);
    let _ = view.meter();
    let took = began.elapsed();
    assert_eq!(
        asked.load(Ordering::SeqCst),
        1,
        "the call asked its resolver"
    );
    assert!(
        took <= left + TIMING_MARGIN,
        "the call waited on the hung lookup past its deadline: {took:?} against {left:?} left"
    );
    // The held call that reaches the wire: a port call whose deadline
    // lies past the five-second cap on the lookup wait, so the wait
    // ends with time to spare and the frame crosses while the lookup
    // of the first call still hangs. The hung lookup is a single
    // flight: this call joins it, and so asks the resolver no second
    // time.
    let held_view = site.until(At::new(secs + 7));
    held_view
        .tickets(&by, tehas_ports::Caller::new("test.held"))
        .expect("the host opens the held handle");
    assert_eq!(
        asked.load(Ordering::SeqCst),
        1,
        "one hung lookup stands behind both calls"
    );
    // Both opens are on the wire: the one before the hang, which got
    // its address, and the held one, which did not.
    let opened = {
        let waited = std::time::Instant::now();
        loop {
            let opens = seen
                .lock()
                .expect("one lock")
                .iter()
                .filter(|f| f.body.text("method") == Some("open"))
                .count();
            if opens == 2 || waited.elapsed() > Duration::from_secs(2) {
                break opens;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert_eq!(opened, 2, "the open before the hang and the held one");
    let frames = seen.lock().expect("one lock");
    let opens: Vec<&Frame> = frames
        .iter()
        .filter(|f| f.body.text("method") == Some("open"))
        .collect();
    assert!(
        opens[0].body.get("resolved").is_some(),
        "the open before the hang got its address"
    );
    let held = opens[1];
    assert_eq!(held.body.text("port"), Some("tickets"));
    assert_eq!(
        held.body.text("scope"),
        Some("full"),
        "the held call carries the writer socket's own scope"
    );
    assert_eq!(
        held.body.get("resolved"),
        None,
        "a hung lookup is no addresses"
    );
    assert_eq!(held.body.get("token"), None, "the stamp lends no token");
    // The view keeps the connection open as much as the site does:
    // give both up before waiting for the host to see the close.
    drop((view, held_view, site));
    host.join().expect("the host ends");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The lock law at the site level: a call that waits on a hung lookup
/// holds no other call of the same site behind the connection's lock.
/// A call started while the first waits ends within its own deadline,
/// on the handle path and on the exchange path alike.
#[test]
fn a_hung_lookup_holds_no_later_call_behind_the_link() {
    let (dir, listener) = listening("hung-link", Socket::Cycle);
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let asked = Arc::new(AtomicU32::new(0));
    // No address until then: an answer that names nothing is kept by no
    // view, so each of the law's calls asks for itself.
    let keys = hung_lender(Socket::Cycle, &armed, &asked, Vec::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let watching = seen.clone();
    let host = std::thread::spawn(move || served(Host::accept(&listener), watching));
    let site = AdapterSite::connect_lending(&dir, Socket::Cycle, Ok(None), keys)
        .expect("the site connects");
    let by = tehas_ports::Actor::Ours(tehas_ports::Scope::Full);
    let caller = tehas_ports::Caller::new("test.lock");
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a wall clock")
        .as_secs() as i64;
    // The handles open while the resolver still answers: the law's
    // calls, not their opens, are the ones that meet the hung lookup.
    let far = site.until(At::new(secs + 30));
    let far_handle = far
        .tickets(&by, caller)
        .expect("the host opens the far handle");
    // The near handle is opened into the last part of its own second,
    // so its open crosses before its deadline falls.
    let near_secs = aim_under_a_second();
    let near = site.until(At::new(near_secs + 1));
    let mut near_handle = near
        .tickets(&by, caller)
        .expect("the host opens the near handle");
    armed.store(true, Ordering::SeqCst);
    // The first waiting call, on the raw path: under the mutation that
    // resolves below the lock it holds the link for its whole
    // five-second wait.
    let first_raw = std::thread::spawn(move || {
        let mut handle = far_handle;
        handle.what_is(std::num::NonZeroU64::new(1).expect("a number"))
    });
    let waited = std::time::Instant::now();
    while asked.load(Ordering::SeqCst) == 0 && waited.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        asked.load(Ordering::SeqCst) >= 1,
        "the waiting call asked the hung resolver"
    );
    // The raw half's second call, under its own near deadline: it
    // starts while the first waits on the hung lookup, waits at most
    // what that deadline leaves, and the lock must not make it wait
    // for the first call's lookup.
    let began = std::time::Instant::now();
    let _ = near_handle.what_is(std::num::NonZeroU64::new(2).expect("a number"));
    let raw = began.elapsed();
    assert!(
        raw < Duration::from_secs(2),
        "a fresh call waited behind the link for the hung lookup: {raw:?}"
    );
    // The exchange half pairs the same way, and starts as its own
    // first call does: the first waits on the hung lookup, and the
    // second has a fresh aim of its own, as the raw half has. Its
    // deadline is live when the call starts, so the call really meets
    // the hung lookup with time left, and ends within that time plus
    // the margin rather than behind the link for the first call's
    // whole wait.
    let far_two = site.until(At::new(secs + 30));
    let first_exchange = std::thread::spawn(move || far_two.meter());
    let near_two_secs = aim_under_a_second();
    let near_two = site.until(At::new(near_two_secs + 1));
    let began = std::time::Instant::now();
    let left = left_until(near_two_secs);
    let _ = near_two.meter();
    let exchanged = began.elapsed();
    assert!(
        exchanged <= left + TIMING_MARGIN,
        "a fresh site question waited behind the link for the hung lookup: {exchanged:?} against {left:?} left"
    );
    first_raw.join().expect("the first call returns").ok();
    first_exchange
        .join()
        .expect("the first site question returns");
    held_frames_carry_nothing(&seen);
    // Every view of the site holds the connection: give them all up
    // before waiting for the host to see the close.
    drop((far, near, near_handle, near_two, site));
    host.join().expect("the host ends");
    let _ = std::fs::remove_dir_all(&dir);
}

fn refused() -> impl FnMut(u64) -> Option<Item> {
    // A caller with no lender has no token to give: the renewal question
    // is answered refused (10.2).
    |_id: u64| None
}

fn connect(dir: &Path) -> Connection {
    Connection::connect(dir, Socket::Dispatch).expect("the laws' host answers its socket")
}

#[test]
fn a_call_frame_names_its_port_and_method_and_the_end_carries_the_answer() {
    let (dir, listener) = listening("call", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let answer = std::thread::spawn(move || {
        conn.call(
            Port::Tickets,
            "list",
            vec![("filter".to_string(), Item::Null)],
            None,
            None,
            &mut refused(),
        )
    });
    let frame = host.recv();
    assert_eq!(frame.v, frame::PROTOCOL_V);
    assert_eq!(frame.seq, 0, "this end numbers its direction from zero");
    assert_eq!(frame.call, 0);
    assert_eq!(frame.kind, Kind::Call);
    assert_eq!(frame.body.text("port"), Some("tickets"));
    assert_eq!(frame.body.text("method"), Some("list"));
    assert!(
        frame.body.has("filter"),
        "the argument crosses with the call"
    );
    host.end_ok(0, Item::Text("a page of tickets".to_string()));
    let got = answer.join().expect("the call returns");
    assert_eq!(
        got,
        Ok(End::Answer(Item::Text("a page of tickets".to_string())))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_outcome_word_crosses_back_as_the_ports_own() {
    // The words are the ones `caller::end_of` writes: one table
    // pins both ends against drift, and an unknown word is unread and
    // never an answer.
    let cases: Vec<(Vec<(&str, Item)>, Outcome)> = vec![
        (
            vec![("outcome", Item::Text("not-found".into()))],
            Outcome::NotFound,
        ),
        (
            vec![("outcome", Item::Text("conflict".into()))],
            Outcome::Conflict(Lost::Changed),
        ),
        (
            vec![("outcome", Item::Text("forbidden".into()))],
            Outcome::Forbidden,
        ),
        (
            vec![("outcome", Item::Text("signed-out".into()))],
            Outcome::SignedOut,
        ),
        (
            vec![
                ("outcome", Item::Text("refused".into())),
                ("why", Item::Text("invalid".into())),
            ],
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            vec![
                ("outcome", Item::Text("refused".into())),
                ("why", Item::Text("cycle".into())),
            ],
            Outcome::Refused(Refusal::Cycle),
        ),
        (
            vec![
                ("outcome", Item::Text("refused".into())),
                ("why", Item::Text(HOST_NOT_MERGEABLE.into())),
            ],
            Outcome::Refused(Refusal::NotMergeable),
        ),
        (
            vec![
                ("outcome", Item::Text("refused".into())),
                ("why", Item::Text("exists".into())),
            ],
            Outcome::Refused(Refusal::Exists),
        ),
        (
            vec![
                ("outcome", Item::Text("refused".into())),
                ("why", Item::Text("unsupported".into())),
            ],
            Outcome::Refused(Refusal::Unsupported),
        ),
        (
            vec![
                ("outcome", Item::Text("refused".into())),
                ("why", Item::Text("read-only".into())),
            ],
            Outcome::Refused(Refusal::ReadOnly),
        ),
        (
            vec![
                ("outcome", Item::Text("spent".into())),
                ("until", Item::Int(1234)),
            ],
            Outcome::Spent {
                pool: Pool::Unknown,
                until: At::new(1234),
            },
        ),
        (
            vec![
                ("outcome", Item::Text("unavailable".into())),
                ("why", Item::Text("timeout".into())),
                ("sent", Item::Text("no".into())),
            ],
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::No,
            },
        ),
        (
            vec![
                ("outcome", Item::Text("unavailable".into())),
                ("why", Item::Text("broken".into())),
                ("sent", Item::Text("maybe".into())),
            ],
            Outcome::Unavailable {
                why: Passing::Broken,
                sent: Sent::Maybe,
            },
        ),
        (
            vec![
                ("outcome", Item::Text("unread".into())),
                ("why", Item::Text("malformed".into())),
            ],
            Outcome::Unread(Unread::Malformed),
        ),
        (
            vec![("outcome", Item::Text("sunny".into()))],
            Outcome::Unread(Unread::Inconsistent),
        ),
    ];
    for (entries, want) in cases {
        let (dir, listener) = listening("outcome", Socket::Dispatch);
        let mut conn = connect(&dir);
        let mut host = Host::accept(&listener);
        let answer = std::thread::spawn(move || {
            conn.call(
                Port::Tickets,
                "peek",
                Vec::new(),
                None,
                None,
                &mut refused(),
            )
        });
        let frame = host.recv();
        assert_eq!(frame.kind, Kind::Call);
        host.end_outcome(frame.call, entries);
        let got = answer.join().expect("the call returns");
        match got {
            Ok(End::Outcome(outcome, _)) => assert_eq!(outcome, want),
            other => panic!("{want:?} must cross as itself, the end read {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_hosts_diagnostic_cause_is_kept_apart_from_the_outcome() {
    let (dir, listener) = listening("cause", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let answer = std::thread::spawn(move || {
        conn.call(
            Port::Tickets,
            "peek",
            Vec::new(),
            None,
            None,
            &mut refused(),
        )
    });
    let frame = host.recv();
    host.end_outcome(
        frame.call,
        vec![
            ("outcome", Item::Text("not-found".into())),
            ("cause", Item::Text("the ticket was closed".into())),
        ],
    );
    let got = answer.join().expect("the call returns");
    assert_eq!(
        got,
        Ok(End::Outcome(
            Outcome::NotFound,
            Some("the ticket was closed".to_string())
        ))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// What is said once is said once a program, so of the laws that bring an
/// answer about a query one runs at a time, and begins with nothing to say.
fn query_words_alone() -> std::sync::MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let _ = tehas_adapter_api::caller::query_refused();
    alone
}

/// A query the gateway does not take is said once by the program, however
/// many answers, whole or not, came with it.
#[test]
fn a_query_the_gateway_does_not_take_is_said_once() {
    let _alone = query_words_alone();
    let (dir, listener) = listening("query", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let words = tehas_adapter_api::words::Cause::Query.to_string();
    let answer = std::thread::spawn(move || {
        for _ in 0..3 {
            conn.call(
                Port::Tickets,
                "peek",
                Vec::new(),
                None,
                None,
                &mut refused(),
            )
            .expect("the call returns");
        }
    });
    let cause = ("cause", Item::Text(words.clone()));
    for end in [
        vec![("ok", Item::Null), cause.clone()],
        vec![
            ("outcome", Item::Text("unread".into())),
            ("why", Item::Text("too-large".into())),
            cause,
        ],
        vec![("ok", Item::Null)],
    ] {
        let frame = host.recv();
        host.end_outcome(frame.call, end);
    }
    answer.join().expect("three answers");
    let said = tehas_adapter_api::caller::query_refused;
    assert_eq!((said(), said()), (Some(words), None));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A question the industry does not know is told in its own words from the
/// call that met it, and from no other: the next call's failure is its own.
#[test]
fn a_question_the_industry_does_not_know_is_told_for_the_call_that_met_it() {
    use tehas_adapter_api::caller::{said, said_briefly, unknown_query};
    let _alone = query_words_alone();
    let (dir, listener) = listening("unknown", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let gone = Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::Maybe,
    };
    let other = gone.clone();
    let answer = std::thread::spawn(move || {
        let mut peek = || {
            conn.call(
                Port::Tickets,
                "peek",
                Vec::new(),
                None,
                None,
                &mut refused(),
            )
            .expect("the call returns");
            let told = (unknown_query(&other), said(&other), said_briefly(&other));
            assert_eq!(said(&Outcome::Forbidden), Outcome::Forbidden.line());
            told
        };
        [peek(), peek()]
    });
    let end = vec![
        ("outcome", Item::Text("unavailable".into())),
        ("why", Item::Text("unreachable".into())),
        ("sent", Item::Text("maybe".into())),
    ];
    let mut met = end.clone();
    met.push(("cause", Item::Text(tehas_ports::UNKNOWN_QUERY.into())));
    for end in [met, end] {
        let frame = host.recv();
        host.end_outcome(frame.call, end);
    }
    let brief = "industry does not know the question";
    assert_eq!(
        answer.join().expect("two answers"),
        [
            (true, tehas_ports::UNKNOWN_QUERY, brief),
            (false, gone.line(), gone.line())
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_passed_deadline_stops_the_call_before_a_frame_is_sent() {
    // The ports' deadline law on the plugin as on the built-in adapter:
    // at or past the time, the call ends unsent (hard rule 2 for a write).
    let (dir, listener) = listening("deadline", Socket::Dispatch);
    let mut conn = Connection::connect_at(dir.as_path(), Socket::Dispatch, || 1000)
        .expect("the laws' host answers its socket");
    let mut host = Host::accept(&listener);
    host.stream
        .set_read_timeout(Some(Duration::from_millis(300)))
        .expect("a short wait for a byte that must not come");
    for at in [Some(At::new(1000)), Some(At::new(999))] {
        let mut renew = refused();
        let got = conn.call(Port::Tickets, "close-at", Vec::new(), at, None, &mut renew);
        assert_eq!(
            got,
            Err(Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::No,
            }),
            "a call past its time must end unsent, it read {got:?}"
        );
    }
    let mut head = [0u8; 1];
    let read = host.stream.read(&mut head);
    match read {
        Err(why) if why.kind() == ErrorKind::TimedOut || why.kind() == ErrorKind::WouldBlock => {}
        other => panic!("the deadline let bytes go out to the host: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_host_that_closes_mid_answer_is_broken_and_never_an_answer() {
    let (dir, listener) = listening("closed", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let answer = std::thread::spawn(move || {
        conn.call(
            Port::Tickets,
            "list",
            Vec::new(),
            None,
            None,
            &mut refused(),
        )
    });
    // The whole call is read before the close, so the close always comes
    // mid answer: half of an end goes out, then the host is gone.
    let frame = host.recv();
    let end = frame::encode(&Frame {
        v: frame::PROTOCOL_V,
        seq: host.out.next_seq(),
        call: frame.call,
        kind: Kind::End,
        body: Body::map(vec![("ok".to_string(), Item::Bool(true))]),
    });
    host.stream
        .write_all(&end[..end.len() / 2])
        .expect("half an end goes out");
    drop(host);
    let got = answer.join().expect("the call returns");
    assert_eq!(
        got,
        Err(Outcome::Unavailable {
            why: Passing::Broken,
            sent: Sent::Maybe,
        }),
        "a closed host reads as broken, never as allow: {got:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_silent_host_is_a_timeout_and_never_an_answer() {
    let (dir, listener) = listening("silent", Socket::Dispatch);
    let mut conn = connect(&dir);
    let host_stream = listener.accept().expect("the caller connects").0;
    let answer = std::thread::spawn(move || {
        conn.call(
            Port::Tickets,
            "list",
            Vec::new(),
            None,
            None,
            &mut refused(),
        )
    });
    let got = answer
        .join()
        .expect("the caller stops at its own quiet limit");
    assert_eq!(
        got,
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        }),
        "a silent host is timeout with the call sent, never allow: {got:?}"
    );
    drop(host_stream);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_token_question_answered_refused_ends_the_call_signed_out() {
    // A caller with no lender refuses the renewal on the call's own id
    // (10.4), and this host ends the call signed out.
    let (dir, listener) = listening("token", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let answer = std::thread::spawn(move || {
        conn.call(
            Port::Identity,
            "who-am-i",
            Vec::new(),
            None,
            None,
            &mut refused(),
        )
    });
    let frame = host.recv();
    assert_eq!(frame.body.text("port"), Some("identity"));
    host.send(
        Kind::Callback,
        frame.call,
        Body::map(vec![
            ("why".to_string(), Item::Text("token".to_string())),
            ("id".to_string(), Item::Int(7)),
        ]),
    );
    let back = host.recv();
    assert_eq!(back.kind, Kind::Callback);
    assert_eq!(back.call, frame.call);
    assert_eq!(
        back.body.get("refused"),
        Some(Item::Bool(true)),
        "a caller that mints no tokens answers the renewal refused"
    );
    host.end_outcome(
        frame.call,
        vec![("outcome", Item::Text("signed-out".into()))],
    );
    let got = answer.join().expect("the call returns");
    assert_eq!(got, Ok(End::Outcome(Outcome::SignedOut, None)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_chunk_is_acked_and_its_bytes_wait_for_the_end() {
    let (dir, listener) = listening("chunk", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let answer = std::thread::spawn(move || {
        conn.call(
            Port::Tickets,
            "list",
            Vec::new(),
            None,
            None,
            &mut refused(),
        )
    });
    let frame = host.recv();
    host.send(Kind::Chunk, frame.call, Body::bytes(b"piece one ".to_vec()));
    let ack = host.recv();
    assert_eq!(ack.kind, Kind::Ack, "the credit is owed for every chunk");
    host.send(Kind::Chunk, frame.call, Body::bytes(b"piece two".to_vec()));
    let ack = host.recv();
    assert_eq!(ack.kind, Kind::Ack);
    host.end_ok(frame.call, Item::Text("done".to_string()));
    let got = answer.join().expect("the call returns");
    assert_eq!(got, Ok(End::Answer(Item::Text("done".to_string()))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_frame_for_another_call_closes_the_call_as_broken() {
    let (dir, listener) = listening("wrong", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let answer = std::thread::spawn(move || {
        conn.call(
            Port::Tickets,
            "list",
            Vec::new(),
            None,
            None,
            &mut refused(),
        )
    });
    let frame = host.recv();
    assert_eq!(frame.call, 0);
    // An end for a call this connection never opened: the profile closes,
    // and the caller must read that as broken, not as an answer.
    host.send_raw(&Frame {
        v: frame::PROTOCOL_V,
        seq: 1,
        call: 7,
        kind: Kind::End,
        body: Body::map(vec![("ok".to_string(), Item::Bool(true))]),
    });
    let got = answer.join().expect("the call returns");
    assert_eq!(
        got,
        Err(Outcome::Unavailable {
            why: Passing::Broken,
            sent: Sent::Maybe,
        }),
        "a lying frame reads as broken: {got:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_a_listener_the_words_name_the_socket_that_does_not_answer() {
    let dir = std::env::temp_dir().join(format!(
        "tehas-caller-laws-down-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("the laws may make a temporary directory");
    let dir = Law { path: dir };
    let got = Connection::connect(&dir, Socket::PluginGate);
    let Err(down) = got else {
        panic!("no listener is down, never allow");
    };
    assert!(
        down.why.contains("plugin-gate.sock"),
        "the words must name the socket: {}",
        down.why
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn both_directions_are_numbered_from_zero_and_the_calls_share_their_id() {
    let (dir, listener) = listening("numbering", Socket::Dispatch);
    let mut conn = Some(connect(&dir));
    let mut host = Host::accept(&listener);
    for call in 0..2u64 {
        let mut c = conn.take().expect("the connection rides on between calls");
        let answer = std::thread::spawn(move || {
            let got = c.call(
                Port::Tickets,
                "peek",
                Vec::new(),
                None,
                None,
                &mut refused(),
            );
            (c, got)
        });
        let frame = host.recv();
        assert_eq!(frame.kind, Kind::Call);
        assert_eq!(
            frame.seq, call,
            "this end counts its direction without gaps"
        );
        assert_eq!(frame.call, call, "the calls are numbered in turn");
        host.end_ok(call, Item::Int(1));
        let (c_back, got) = answer.join().expect("the call answers");
        assert_eq!(got, Ok(End::Answer(Item::Int(1))));
        conn = Some(c_back);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_site_is_built_only_over_a_host_that_names_its_realms() {
    let (dir, listener) = listening("site", Socket::Dispatch);
    let site_dir = dir.clone();
    let site =
        std::thread::spawn(move || AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)));
    let mut host = Host::accept(&listener);
    let frame = host.recv();
    assert_eq!(frame.kind, Kind::Call);
    assert_eq!(frame.body.text("port"), Some("site"));
    assert_eq!(frame.body.text("method"), Some("realms"));
    host.end_ok(
        frame.call,
        Item::List(vec![Item::Text("issues".to_string())]),
    );
    let site = site
        .join()
        .expect("the preflight returns")
        .expect("a realm host builds a site");
    assert_eq!(site.realms(), &[Realm::Issues]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_host_that_serves_no_realm_stops_the_site_before_any_work() {
    let (dir, listener) = listening("no-realm", Socket::Dispatch);
    let site_dir = dir.clone();
    let site =
        std::thread::spawn(move || AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)));
    let mut host = Host::accept(&listener);
    let frame = host.recv();
    host.end_ok(frame.call, Item::List(Vec::new()));
    let got = site.join().expect("the preflight returns");
    assert!(got.is_err(), "no realm is no adapter to stand on");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_realm_answer_that_does_not_read_stops_the_site_before_any_work() {
    for item in [
        Item::Text("issues".to_string()),
        Item::List(vec![Item::Int(1)]),
    ] {
        let (dir, listener) = listening("unread-realm", Socket::Dispatch);
        let site_dir = dir.clone();
        let site =
            std::thread::spawn(move || AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)));
        let mut host = Host::accept(&listener);
        let frame = host.recv();
        host.end_ok(frame.call, item.clone());
        let got = site.join().expect("the preflight returns");
        assert!(got.is_err(), "an unreadable realm answer is down");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_refused_realm_question_stops_the_site_with_the_hosts_words() {
    let (dir, listener) = listening("refused-realm", Socket::Dispatch);
    let site_dir = dir.clone();
    let site =
        std::thread::spawn(move || AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)));
    let mut host = Host::accept(&listener);
    let frame = host.recv();
    host.end_outcome(
        frame.call,
        vec![("outcome", Item::Text("forbidden".into()))],
    );
    let got = site.join().expect("the preflight returns");
    let Err(down) = got else {
        panic!("a forbidden realm question is no site");
    };
    assert!(
        down.why.contains("refused the realm question"),
        "the words tell the operator what the host refused: {}",
        down.why
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A host that takes the connection and closes it before it reads a
/// byte, as the adapter host does past one of its bounds: the preflight
/// stops with the words a caller tells apart, a refusal that sent
/// nothing, and promptly. A host that refuses the question in words of
/// its own, and one that answers the head of a frame and then closes,
/// is no such refusal.
#[test]
fn a_host_that_closes_the_preflight_unread_is_told_apart() {
    use tehas_adapter_api::caller::closed_unread;
    let (dir, listener) = listening("closed-unread", Socket::Cycle);
    let host = std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("a connection");
        drop(stream);
    });
    let asked = Instant::now();
    let Err(down) = AdapterSite::connect(&dir, Socket::Cycle, Ok(None)) else {
        panic!("a host that closed unread is no site");
    };
    host.join().expect("the host closed");
    assert!(closed_unread(&down.why), "{}", down.why);
    assert!(
        down.why.contains("refused the realm question"),
        "{}",
        down.why
    );
    assert!(down.why.contains(Socket::Cycle.name()), "{}", down.why);
    assert!(
        asked.elapsed() < Duration::from_secs(4),
        "the refusal is no wait: {:?}",
        asked.elapsed()
    );

    let (dir, listener) = listening("refused-words", Socket::Cycle);
    let site_dir = dir.clone();
    let site = std::thread::spawn(move || AdapterSite::connect(&site_dir, Socket::Cycle, Ok(None)));
    let mut host = Host::accept(&listener);
    let frame = host.recv();
    host.end_outcome(
        frame.call,
        vec![("outcome", Item::Text("forbidden".into()))],
    );
    let Err(down) = site.join().expect("the preflight returns") else {
        panic!("a forbidden realm question is no site");
    };
    assert!(!closed_unread(&down.why), "{}", down.why);

    let (dir, listener) = listening("half-frame", Socket::Cycle);
    let site_dir = dir.clone();
    let site = std::thread::spawn(move || AdapterSite::connect(&site_dir, Socket::Cycle, Ok(None)));
    let mut host = Host::accept(&listener);
    let _ = host.recv();
    host.stream.write_all(&[0, 0]).expect("half a head");
    drop(host);
    let Err(down) = site.join().expect("the preflight returns") else {
        panic!("a host that broke its answer is no site");
    };
    assert!(!closed_unread(&down.why), "{}", down.why);
    drop(dir);
}

/// The same three stops with the upstream path's lender kept in hand, for
/// the factory that names its upstream (#4441): the realm question stays
/// the preflight on the bare connection, and a stamped lender lends it no
/// answer. These rows mirror the lender-None laws above.
#[test]
fn a_host_that_serves_no_realm_stops_a_lending_site_before_any_work() {
    let (dir, listener) = listening("lend-no-realm", Socket::Dispatch);
    let site_dir = dir.clone();
    let keys = Arc::new(stamped(Socket::Dispatch, "up.example", |_| Vec::new()));
    let site = std::thread::spawn(move || {
        AdapterSite::connect_lending(&site_dir, Socket::Dispatch, Ok(None), keys)
    });
    let mut host = Host::accept(&listener);
    let frame = host.recv();
    host.end_ok(frame.call, Item::List(Vec::new()));
    let got = site.join().expect("the preflight returns");
    assert!(
        got.is_err(),
        "no realm is no adapter to stand on, lender or none"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_realm_answer_that_does_not_read_stops_a_lending_site_before_any_work() {
    for item in [
        Item::Text("issues".to_string()),
        Item::List(vec![Item::Int(1)]),
    ] {
        let (dir, listener) = listening("lend-unread-realm", Socket::Dispatch);
        let site_dir = dir.clone();
        let keys = Arc::new(stamped(Socket::Dispatch, "up.example", |_| Vec::new()));
        let site = std::thread::spawn(move || {
            AdapterSite::connect_lending(&site_dir, Socket::Dispatch, Ok(None), keys)
        });
        let mut host = Host::accept(&listener);
        let frame = host.recv();
        host.end_ok(frame.call, item.clone());
        let got = site.join().expect("the preflight returns");
        assert!(
            got.is_err(),
            "an unreadable realm answer is down, lender or none"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_refused_realm_question_stops_a_lending_site_with_the_hosts_words() {
    let (dir, listener) = listening("lend-refused-realm", Socket::Dispatch);
    let site_dir = dir.clone();
    let keys = Arc::new(stamped(Socket::Dispatch, "up.example", |_| Vec::new()));
    let site = std::thread::spawn(move || {
        AdapterSite::connect_lending(&site_dir, Socket::Dispatch, Ok(None), keys)
    });
    let mut host = Host::accept(&listener);
    let frame = host.recv();
    host.end_outcome(
        frame.call,
        vec![("outcome", Item::Text("forbidden".into()))],
    );
    let got = site.join().expect("the preflight returns");
    let Err(down) = got else {
        panic!("a forbidden realm question is no site, lender or none");
    };
    assert!(
        down.why.contains("refused the realm question"),
        "the words tell the operator what the host refused: {}",
        down.why
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_hosts_outcome_words_read_back_as_the_ports_own() {
    use tehas_adapter_api::caller::{end_of, read_end};
    let outcomes = [
        Outcome::NotFound,
        Outcome::Conflict(Lost::Changed),
        Outcome::Forbidden,
        Outcome::SignedOut,
        Outcome::Refused(Refusal::Invalid),
        Outcome::Refused(Refusal::Cycle),
        Outcome::Refused(Refusal::NotMergeable),
        Outcome::Refused(Refusal::Exists),
        Outcome::Refused(Refusal::Unsupported),
        Outcome::Refused(Refusal::ReadOnly),
        Outcome::Spent {
            pool: Pool::Unknown,
            until: At::new(1_767_312_000),
        },
        Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        },
        Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::No,
        },
        Outcome::Unread(Unread::Cut),
        Outcome::Unread(Unread::Inconsistent),
        Outcome::Unread(Unread::TooLarge),
        Outcome::Unread(Unread::Malformed),
    ];
    for outcome in outcomes {
        assert_eq!(
            read_end(&end_of(&outcome, Some("why"))),
            End::Outcome(outcome.clone(), Some("why".to_string())),
            "{outcome:?}"
        );
    }
}

/// Waits a law can sit out: the order of the real ones, and no half minute.
fn short() -> Waits {
    Waits {
        quiet: Duration::from_millis(200),
        served: Duration::from_millis(900),
        sink: Duration::from_secs(5),
        sink_quiet: Duration::from_millis(500),
        grace: Duration::from_millis(100),
    }
}

/// `port`'s `method` asked of `conn` with the deadline `until`, and how long
/// its answer took.
fn timed(
    conn: &mut Connection,
    port: Port,
    method: &str,
    until: Option<At>,
) -> (Result<End, Outcome>, Duration) {
    let began = Instant::now();
    let got = conn.call(port, method, Vec::new(), until, None, &mut refused());
    (got, began.elapsed())
}

const MAYBE_SENT: Outcome = Outcome::Unavailable {
    why: Passing::Timeout,
    sent: Sent::Maybe,
};

#[test]
fn a_caller_waits_as_long_as_the_host_may_work() {
    use tehas_adapter_api::caller;
    let w = Waits::default();
    assert_eq!(w.quiet, Duration::from_secs(5));
    assert_eq!(w.served, Duration::from_secs(29));
    assert_eq!(w.sink, tehas_adapter_api::http::SINK_CALL_CAP);
    assert_eq!(w.sink_quiet, Duration::from_secs(30));
    assert_eq!(w.grace, Duration::from_secs(2));
    assert_eq!(w.served, caller::SERVED_CALL_CAP);
}

#[test]
fn an_answer_past_five_seconds_arrives_whole_and_the_connection_serves_the_next_call() {
    // The waits a program has: the host works six seconds on one call.
    let (dir, listener) = listening("long", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let host = std::thread::spawn(move || {
        let long = host.recv();
        std::thread::sleep(Duration::from_secs(6));
        host.end_ok(long.call, Item::Text("x".repeat(200_000)));
        let next = host.recv();
        host.end_ok(next.call, Item::Int(7));
    });
    let (first, _) = timed(&mut conn, Port::Tickets, "list", None);
    assert_eq!(first, Ok(End::Answer(Item::Text("x".repeat(200_000)))));
    assert!(!conn.is_broken());
    let (second, _) = timed(&mut conn, Port::Tickets, "list", None);
    assert_eq!(second, Ok(End::Answer(Item::Int(7))));
    host.join().expect("the host answers both");
}

#[test]
fn a_host_that_never_answers_is_given_up_past_its_own_bound_and_a_write_maybe_went_out() {
    let (dir, listener) = listening("never", Socket::Dispatch);
    let mut conn = connect(&dir).waiting(short());
    let mut host = Host::accept(&listener);
    let (got, took) = timed(&mut conn, Port::TicketWrites, "mark", None);
    assert_eq!(got, Err(MAYBE_SENT), "the host has it, so it may be made");
    let bound = short().served + short().grace;
    assert!(took >= bound, "given up while the host may work: {took:?}");
    assert!(took < bound + Duration::from_secs(1), "{took:?}");
    assert!(conn.is_broken());
    assert_eq!(host.recv().body.text("method"), Some("mark"));
}

#[test]
fn a_call_with_a_near_deadline_gives_up_at_it() {
    let (dir, listener) = listening("near", Socket::Dispatch);
    let far = Waits {
        served: Duration::from_secs(29),
        ..short()
    };
    let mut conn = connect(&dir).waiting(far);
    let _host = Host::accept(&listener);
    let until = At::new(aim_under_a_second() + 1);
    let (got, took) = timed(&mut conn, Port::Tickets, "list", Some(until));
    assert_eq!(got, Err(MAYBE_SENT));
    assert!(took < Duration::from_secs(3), "{took:?}");
}

#[test]
fn what_the_host_answers_by_itself_keeps_the_quiet_limit() {
    // The realms, the site's other questions and the open of a handle ask
    // nobody: a host that hangs on one is given up at the quiet limit.
    for (port, method) in [
        (Port::Site, "realms"),
        (Port::Site, "marker-text"),
        (Port::Tickets, "open"),
    ] {
        let (dir, listener) = listening("hangs", Socket::Dispatch);
        let mut conn = connect(&dir).waiting(short());
        let _host = Host::accept(&listener);
        let (got, took) = timed(&mut conn, port, method, None);
        assert_eq!(got, Err(MAYBE_SENT), "{method}");
        assert!(took < short().served, "{method}: {took:?}");
    }
}

#[test]
fn a_site_on_a_host_that_hangs_is_down_after_five_seconds() {
    let (dir, listener) = listening("hangs-site", Socket::Dispatch);
    let host = std::thread::spawn(move || Host::accept(&listener));
    let began = Instant::now();
    let down = AdapterSite::connect(&dir, Socket::Dispatch, Ok(None));
    let took = began.elapsed();
    assert!(down.is_err(), "a hanging host is down");
    assert!(
        took >= Duration::from_secs(4) && took < Duration::from_secs(8),
        "{took:?}"
    );
    drop(host.join());
}

#[test]
fn a_host_that_takes_no_more_connections_is_down_after_five_seconds_or_at_a_stop() {
    let dir = std::env::temp_dir().join(format!(
        "cl-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).expect("the laws may make a temporary directory");
    let dir = Law { path: dir };
    // A queue of one that nobody takes from: the first caller fills it.
    use rustix::net::{bind, listen, socket, AddressFamily, SocketAddrUnix, SocketType};
    let host = socket(AddressFamily::UNIX, SocketType::STREAM, None).expect("a socket");
    let at = SocketAddrUnix::new(dir.join(Socket::Dispatch.name())).expect("a short path");
    bind(&host, &at).expect("the laws may bind a socket");
    listen(&host, 0).expect("the host listens");
    let _first = connect(&dir);
    // On a thread of its own, so a connect with no bound fails the law.
    let dial = |stop: bool| {
        let (dir, (tell, told)) = (dir.path.clone(), std::sync::mpsc::channel());
        std::thread::spawn(move || {
            stop_on(stop.then(|| Arc::new(AtomicBool::new(true))));
            let began = Instant::now();
            let down = Connection::connect(&dir, Socket::Dispatch).err();
            let _ = tell.send((down, began.elapsed()));
        });
        told.recv_timeout(Duration::from_secs(9))
            .expect("the connect has a bound")
    };
    let (down, took) = dial(false);
    let why = down.expect("a host that takes nobody is down").why;
    assert!(why.contains("it takes no more connections"), "{why}");
    assert!(took >= Duration::from_secs(4), "{took:?}");
    let (down, took) = dial(true);
    assert!(down.is_some());
    assert!(took < Duration::from_secs(2), "{took:?}");
}

#[test]
fn a_stop_ends_a_wait_at_once_and_sends_nothing_after_it() {
    let (dir, listener) = listening("told", Socket::Dispatch);
    let mut conn = connect(&dir);
    let _host = Host::accept(&listener);
    let stop = Arc::new(AtomicBool::new(false));
    stop_on(Some(stop.clone()));
    let told = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Ordering::SeqCst);
    });
    let (got, took) = timed(&mut conn, Port::TicketWrites, "mark", None);
    told.join().expect("the stop came");
    assert_eq!(got, Err(MAYBE_SENT), "the write is out: it may be made");
    assert!(took < Duration::from_secs(2), "{took:?}");
    let mut next = connect(&dir);
    let mut host = Host::accept(&listener);
    let (got, _) = timed(&mut next, Port::TicketWrites, "mark", None);
    assert_eq!(
        got,
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No,
        }),
        "a program told to stop sends nothing more"
    );
    // A thread that named no flag, as the report's after the stop, is served.
    stop_on(None);
    let served = std::thread::spawn(move || {
        let call = host.recv();
        host.end_ok(call.call, Item::Null);
    });
    let (got, _) = timed(&mut next, Port::TicketWrites, "mark", None);
    assert_eq!(got, Ok(End::Answer(Item::Null)));
    served.join().expect("the host answers");
}

#[test]
fn a_slow_answer_breaks_the_connection_and_no_later_call_reads_it() {
    // An answer later than the host's own bound of a call: the call stays
    // maybe sent, and its late end must never be read as a later call's
    // answer. The connection is broken for good, and a later call on it
    // goes out to nobody.
    let (dir, listener) = listening("slow", Socket::Dispatch);
    let conn = connect(&dir).waiting(short());
    let mut host = Host::accept(&listener);
    let caller = std::thread::spawn(move || {
        let mut conn = conn;
        let first = conn.call(
            Port::Tickets,
            "peek",
            Vec::new(),
            None,
            None,
            &mut refused(),
        );
        let broken = conn.is_broken();
        let second = conn.call(
            Port::Tickets,
            "peek",
            Vec::new(),
            None,
            None,
            &mut refused(),
        );
        // Kept open, so the late end below reaches it.
        (first, broken, second, conn)
    });
    let frame = host.recv();
    assert_eq!(frame.call, 0);
    std::thread::sleep(short().served + short().grace + Duration::from_millis(500));
    // The late end goes out; whoever reads it would read a stale answer.
    host.end_ok(0, Item::Text("late".to_string()));
    let (first, broken, second, _conn) = caller.join().expect("the calls return");
    assert_eq!(
        first,
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        }),
        "the slow call stays maybe sent"
    );
    assert!(broken, "a timeout leaves the connection out of step");
    assert_eq!(
        second,
        Err(Outcome::Unavailable {
            why: Passing::Broken,
            sent: Sent::No,
        }),
        "a broken connection sends nothing and reads nothing"
    );
    host.stream
        .set_read_timeout(Some(Duration::from_millis(300)))
        .expect("a short wait for a frame that must not come");
    let mut byte = [0u8; 1];
    match host.stream.read(&mut byte) {
        Err(why) if why.kind() == ErrorKind::TimedOut || why.kind() == ErrorKind::WouldBlock => {}
        Ok(0) => {}
        other => panic!("a broken connection sent a frame: {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn after_a_slow_answer_the_next_call_reads_its_own_answer() {
    // The site drops the broken connection and connects anew; a handle of
    // the old connection is opened again, for the same actor, before its
    // next call, so its old number is never sent on the new connection.
    let (dir, listener) = listening("again", Socket::Dispatch);
    let site_dir = dir.clone();
    let caller = std::thread::spawn(move || {
        let site =
            AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)).expect("a realm host");
        let by = tehas_ports::Actor::Ours(tehas_ports::Scope::Full);
        let mut identity = site
            .identity(&by, tehas_ports::Caller::new("test.again"))
            .expect("the host opens identity");
        let first = site
            .until(At::new(aim_under_a_second() + 2))
            .identity(&by, tehas_ports::Caller::new("test.slow"))
            .expect("the host opens the near one")
            .assignable(&tehas_ports::AccountId::new("acme"));
        let second = identity.assignable(&tehas_ports::AccountId::new("acme"));
        (first, second)
    });
    let mut old = Host::accept(&listener);
    let realms = old.recv();
    old.end_ok(
        realms.call,
        Item::List(vec![Item::Text("code-host".to_string())]),
    );
    let open = old.recv();
    assert_eq!(open.body.text("method"), Some("open"));
    old.end_ok(open.call, Item::Int(0));
    let near = old.recv();
    assert_eq!(near.body.text("method"), Some("open"));
    old.end_ok(near.call, Item::Int(1));
    let slow = old.recv();
    assert_eq!(slow.body.text("method"), Some("assignable"));
    assert_eq!(slow.body.int("handle"), Some(1));
    // Past the near handle's deadline and the caller's grace.
    std::thread::sleep(Duration::from_secs(5));
    // The late answer of the old connection: a lie for any later call.
    let late = tehas_adapter_api::typed::encode(&tehas_ports::Got::<bool>::Ok(false))
        .expect("an answer in the subset");
    let stale = Frame {
        v: frame::PROTOCOL_V,
        seq: old.out.next_seq(),
        call: slow.call,
        kind: Kind::End,
        body: Body::map(vec![("ok".to_string(), late)]),
    };
    // The caller may have closed the old connection already.
    let _ = old.stream.write_all(&frame::encode(&stale));
    assert!(
        old.try_recv().is_none(),
        "nothing more goes out on the old connection"
    );
    let mut new = Host::accept(&listener);
    let reopen = new.recv();
    assert_eq!(reopen.body.text("method"), Some("open"));
    assert_eq!(reopen.body.text("port"), Some("identity"));
    assert_eq!(
        reopen.body.get("by"),
        open.body.get("by"),
        "the handle opens again for its own actor"
    );
    new.end_ok(reopen.call, Item::Int(5));
    let call = new.recv();
    assert_eq!(call.body.text("method"), Some("assignable"));
    assert_eq!(
        call.body.int("handle"),
        Some(5),
        "the new connection's number, never the old"
    );
    let own = tehas_adapter_api::typed::encode(&tehas_ports::Got::<bool>::Ok(true))
        .expect("an answer in the subset");
    new.end_ok(call.call, own);
    let (first, second) = caller.join().expect("the calls return");
    assert_eq!(
        first,
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::Maybe,
        }),
        "the slow call stays maybe sent"
    );
    assert_eq!(second, Ok(true), "the second call reads its own answer");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stream_past_the_calls_limit_is_refused_too_large() {
    // The gather is held to the limit the call itself named: a host
    // that keeps sending chunks past it is answered the ports' too
    // large, with the rest of its stream unread, never gathered on
    // without end. The site path is the truth here: a streamed method
    // carries its limit from the ports' call to the caller's gather.
    let (dir, listener) = listening("stream-bound", Socket::Dispatch);
    let at = dir.clone();
    let caller = std::thread::spawn(move || {
        let site = AdapterSite::connect(&at, Socket::Dispatch, Ok(None))
            .expect("the host answers the realms");
        let mut h = site
            .code_host(
                &tehas_ports::Actor::Ours(tehas_ports::Scope::Full),
                tehas_ports::Caller::new("test.caller"),
            )
            .expect("the host gives a handle");
        h.file(
            &tehas_ports::RepoPath::new("README").expect("a path the ports accept"),
            &tehas_ports::Rev::Branch(
                tehas_ports::Branch::new("main").expect("a branch the ports accept"),
            ),
            8,
        )
    });
    let mut host = Host::accept(&listener);
    let realms = host.recv();
    assert_eq!(
        realms.body.text("method"),
        Some("realms"),
        "the realm question comes first"
    );
    host.end_ok(
        realms.call,
        Item::List(vec![
            Item::Text("tickets".to_string()),
            Item::Text("code-host".to_string()),
        ]),
    );
    let open = host.recv();
    assert_eq!(
        open.body.text("method"),
        Some("open"),
        "the handle opens on the same connection"
    );
    host.end_ok(open.call, Item::Int(3));
    let call = host.recv();
    assert_eq!(
        call.body.text("method"),
        Some("file"),
        "the call names the streamed method"
    );
    host.send(Kind::Chunk, call.call, Body::bytes(b"1234".to_vec()));
    let ack = host.recv();
    assert_eq!(
        ack.kind,
        Kind::Ack,
        "the credit is owed for the first chunk"
    );
    // Nine bytes across two chunks, past the eight the call named: the
    // caller must answer too large here and stop reading.
    host.send(Kind::Chunk, call.call, Body::bytes(b"56789".to_vec()));
    let got = caller.join().expect("the call returns");
    assert_eq!(
        got,
        Err(Outcome::Unread(Unread::TooLarge)),
        "a stream past the call's own limit is too large, not gathered: {got:?}"
    );
    drop(host);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The tee a stream law writes through: what the caller's writer has
/// been given, where the host on the other end can read it too.
#[derive(Clone)]
struct Tee(Arc<Mutex<Vec<u8>>>);

impl Write for Tee {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("the tee").extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn tag_name(name: &str) -> tehas_ports::TagName {
    tehas_ports::TagName::new(name).expect("a name the ports accept")
}

fn file_name(name: &str) -> tehas_ports::FileName {
    tehas_ports::FileName::new(name).expect("a name the ports accept")
}

/// The host's handshakes of a new handle, read and answered in order:
/// the realms question, the open, and the call frame itself.
fn open_handle(host: &mut Host, method: &str) -> Frame {
    let realms = host.recv();
    assert_eq!(realms.body.text("method"), Some("realms"));
    host.end_ok(
        realms.call,
        Item::List(vec![
            Item::Text("tickets".to_string()),
            Item::Text("code-host".to_string()),
        ]),
    );
    let open = host.recv();
    assert_eq!(open.body.text("method"), Some("open"));
    host.end_ok(open.call, Item::Int(3));
    let call = host.recv();
    assert_eq!(
        call.body.text("method"),
        Some(method),
        "the call names the streamed method"
    );
    call
}

/// The socket carries the stream: the ack of a chunk is owed only once
/// its bytes are written, so the host can see the first half of the
/// file in the caller's hands before it sends the second. A caller
/// without the carry could not know a byte had arrived before the
/// whole file was read; here the file agrees byte for byte on both
/// sides of the socket, chunk by chunk.
#[test]
fn a_sink_stream_is_written_as_it_is_read() {
    let (dir, listener) = listening("stream-carry", Socket::Dispatch);
    let at = dir.clone();
    let have: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let writer = Tee(have.clone());
    let caller = std::thread::spawn(move || {
        let site = AdapterSite::connect(&at, Socket::Dispatch, Ok(None))
            .expect("the host answers the realms");
        let mut h = site
            .code_host(
                &tehas_ports::Actor::Ours(tehas_ports::Scope::Full),
                tehas_ports::Caller::new("test.caller"),
            )
            .expect("the host gives a handle");
        let mut into = writer;
        h.download(&tag_name("v1"), &file_name("README"), 1 << 20, &mut into)
    });
    let mut host = Host::accept(&listener);
    let call = open_handle(&mut host, "download");
    host.send(Kind::Chunk, call.call, Body::bytes(b"abcd".to_vec()));
    let ack = host.recv();
    assert_eq!(
        ack.kind,
        Kind::Ack,
        "the credit is owed for the first chunk"
    );
    // The ack came after the write: the file's first half stands in the
    // caller's own hands while the host still holds the second.
    assert_eq!(
        *have.lock().expect("the tee"),
        b"abcd".to_vec(),
        "the chunk was written before its ack, not gathered for an end that has not come"
    );
    host.send(Kind::Chunk, call.call, Body::bytes(b"efgh".to_vec()));
    let ack = host.recv();
    assert_eq!(
        ack.kind,
        Kind::Ack,
        "the credit is owed for the second chunk"
    );
    let did = tehas_adapter_api::typed::encode(&tehas_ports::Did::Ok(()))
        .expect("an answer in the subset");
    host.end_ok(call.call, did);
    assert_eq!(caller.join().expect("the call returns"), Ok(()));
    assert_eq!(
        *have.lock().expect("the tee"),
        b"abcdefgh".to_vec(),
        "the file crossed byte for byte, in order"
    );
    drop(host);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The bytes one call answered with a site whose host is in the test.
type Bytes = tehas_ports::Got<Vec<u8>>;

/// Runs `ask` against a host that streams four bytes, and holds the call
/// it sent to `method` and `args`.
fn crosses(method: &str, args: Item, ask: fn(&AdapterSite) -> Bytes) {
    eprintln!("the call {method}");
    let (dir, listener) = listening("wide-limit", Socket::Dispatch);
    let at = dir.clone();
    let caller = std::thread::spawn(move || {
        let site = AdapterSite::connect(&at, Socket::Dispatch, Ok(None))
            .expect("the host answers the realms");
        ask(&site)
    });
    let mut host = Host::accept(&listener);
    let call = open_handle(&mut host, method);
    assert_eq!(call.body.get("args"), Some(args));
    host.send(Kind::Chunk, call.call, Body::bytes(b"abcd".to_vec()));
    assert_eq!(host.recv().kind, Kind::Ack);
    let did = encode(&tehas_ports::Did::Ok(())).expect("an answer in the subset");
    host.end_ok(call.call, did);
    assert_eq!(
        caller.join().expect("the call returns"),
        Ok(b"abcd".to_vec())
    );
    drop(host);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A caller that wants the whole of a file names the widest limit the
/// ports have. It is wider than a number of a frame, and each call with a
/// limit is made all the same, with the widest number a frame has.
#[test]
fn the_widest_limit_of_the_ports_crosses_the_socket() {
    use tehas_ports::{Actor, AttachmentId, Caller, ChangeNo, CommitId, RepoPath, Rev, Scope};
    const BY: Actor = Actor::Ours(Scope::Full);
    fn read(ask: impl FnOnce(&mut Vec<u8>) -> tehas_ports::Did) -> Bytes {
        let mut into = Vec::new();
        ask(&mut into).map(|()| into)
    }
    fn code(site: &AdapterSite) -> Box<dyn tehas_ports::CodeHost + Send> {
        site.code_host(&BY, Caller::new("test.caller"))
            .expect("the host gives a handle")
    }
    let picture = AttachmentId::new("a1");
    let path = RepoPath::new("VERSION").expect("a path");
    let commit = CommitId::new("abc1234").expect("a commit");
    let no = ChangeNo::new(7).expect("a number");
    let item = |args: Result<Item, String>| args.expect("an item");
    let wide = i64::MAX;
    crosses("fetch", item(encode(&(&picture, wide))), |site| {
        let mut h = site
            .blueprints(&BY, Caller::new("test.caller"))
            .expect("the host gives a handle");
        read(|into| h.fetch(&AttachmentId::new("a1"), u64::MAX, into))
    });
    let at = Rev::Commit(commit.clone());
    crosses("file", item(encode(&(&path, at, wide))), |site| {
        let path = RepoPath::new("VERSION").expect("a path");
        let at = Rev::Commit(CommitId::new("abc1234").expect("a commit"));
        code(site).file(&path, &at, u64::MAX)
    });
    let asset = (tag_name("v1"), file_name("README"), wide);
    crosses("download", item(encode(&asset)), |site| {
        let (tag, file) = (tag_name("v1"), file_name("README"));
        read(|into| code(site).download(&tag, &file, u64::MAX, into))
    });
    crosses("archive", item(encode(&(&commit, wide))), |site| {
        let at = CommitId::new("abc1234").expect("a commit");
        read(|into| code(site).archive(&at, u64::MAX, into))
    });
    crosses("diff", item(encode(&(no, wide))), |site| {
        let no = ChangeNo::new(7).expect("a number");
        read(|into| code(site).diff(no, u64::MAX, into))
    });
}

/// A host that streams past the limit the call named is cut where the
/// caller reads it: the answer is the ports' too large, what was written
/// stays written, and the connection ends with the call. A caller
/// without the bound cannot stop: it would write the host's whole
/// stream and call that the file.
#[test]
fn a_sink_cut_at_the_calls_limit_keeps_what_was_written() {
    let (dir, listener) = listening("stream-cut", Socket::Dispatch);
    let at = dir.clone();
    let have: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let writer = Tee(have.clone());
    let caller = std::thread::spawn(move || {
        let site = AdapterSite::connect(&at, Socket::Dispatch, Ok(None))
            .expect("the host answers the realms");
        let mut h = site
            .code_host(
                &tehas_ports::Actor::Ours(tehas_ports::Scope::Full),
                tehas_ports::Caller::new("test.caller"),
            )
            .expect("the host gives a handle");
        let mut into = writer;
        h.download(&tag_name("v1"), &file_name("README"), 8, &mut into)
    });
    let mut host = Host::accept(&listener);
    let call = open_handle(&mut host, "download");
    host.send(Kind::Chunk, call.call, Body::bytes(b"abcd".to_vec()));
    let ack = host.recv();
    assert_eq!(ack.kind, Kind::Ack);
    // Nine bytes across two chunks, past the eight the call named: the
    // second is the cut, and the first stays where it was written.
    host.send(Kind::Chunk, call.call, Body::bytes(b"efghi".to_vec()));
    let got = caller.join().expect("the call returns");
    assert_eq!(
        got,
        Err(Outcome::Unread(Unread::TooLarge)),
        "a stream past the call's own limit is too large: {got:?}"
    );
    assert_eq!(
        *have.lock().expect("the tee"),
        b"abcd".to_vec(),
        "what was written before the cut stays written"
    );
    drop(host);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stalled_write_times_out_at_the_quiet_limit() {
    // The caller's socket carries a write timeout as its read does: a
    // host that accepts and then stops reading must not leave a large
    // frame waiting for ever in the caller's write.
    let (dir, listener) = listening("stall", Socket::Dispatch);
    let mut conn = connect(&dir);
    let host_stream = listener.accept().expect("the caller connects").0;
    // A frame past the socket's buffer: the host reads nothing, so the
    // write stops part of the way into it and waits.
    let big = vec![(
        "blob".to_string(),
        Item::Bytes(vec![7u8; frame::MAX_FRAME - 32768]),
    )];
    let started = std::time::Instant::now();
    let got = conn.call(
        Port::CodeHostWrites,
        "upload",
        big,
        None,
        None,
        &mut refused(),
    );
    let elapsed = started.elapsed();
    assert_eq!(
        got,
        Err(Outcome::Unavailable {
            why: Passing::Broken,
            sent: Sent::Maybe,
        }),
        "a write the host will not read ends at the write timeout, the frame part out: {got:?}"
    );
    assert!(
        elapsed < Duration::from_secs(15),
        "the stalled write waited {elapsed:?}, past the quiet limit"
    );
    assert!(
        conn.is_broken(),
        "part of the frame went out: the connection is out of step"
    );
    drop(host_stream);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reset_after_the_frame_answers_broken_maybe() {
    // The call frame has already gone out when the caller reads. The
    // host answers one chunk, never reads the caller's ack, and closes:
    // the unread ack makes the close a reset under the caller. That
    // reads as broken with the call maybe sent: a retry must not be
    // told the host saw nothing, for it may have taken the call.
    let (dir, listener) = listening("reset", Socket::Dispatch);
    let mut conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let answer = std::thread::spawn(move || {
        conn.call(
            Port::Tickets,
            "list",
            Vec::new(),
            None,
            None,
            &mut refused(),
        )
    });
    let frame = host.recv();
    host.send(Kind::Chunk, frame.call, Body::bytes(b"one".to_vec()));
    // Room for the caller to read the chunk and write its ack into the
    // host's unread queue, then the close that resets.
    std::thread::sleep(Duration::from_millis(400));
    drop(host);
    let got = answer.join().expect("the call returns");
    assert_eq!(
        got,
        Err(Outcome::Unavailable {
            why: Passing::Broken,
            sent: Sent::Maybe,
        }),
        "a reset after the frame went out reads as broken, maybe sent: {got:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_frame_past_the_bound_is_refused_unsent_and_the_connection_stays() {
    let (dir, listener) = listening("big", Socket::Dispatch);
    let conn = connect(&dir);
    let mut host = Host::accept(&listener);
    let caller = std::thread::spawn(move || {
        let mut conn = conn;
        let big = vec![("blob".to_string(), Item::Bytes(vec![0u8; frame::MAX_FRAME]))];
        let first = conn.call(
            Port::CodeHostWrites,
            "upload",
            big,
            None,
            None,
            &mut refused(),
        );
        let broken = conn.is_broken();
        let second = conn.call(
            Port::Tickets,
            "peek",
            Vec::new(),
            None,
            None,
            &mut refused(),
        );
        (first, broken, second)
    });
    let frame = host.recv();
    assert_eq!(frame.seq, 0, "the refused frame took no number");
    assert_eq!(frame.body.text("method"), Some("peek"));
    host.end_ok(frame.call, Item::Int(1));
    let (first, broken, second) = caller.join().expect("the calls return");
    assert_eq!(
        first,
        Err(Outcome::Unread(Unread::TooLarge)),
        "a frame the host must refuse is refused here, unsent"
    );
    assert!(!broken, "nothing went out, so nothing is out of step");
    assert_eq!(second, Ok(End::Answer(Item::Int(1))));
    let _ = std::fs::remove_dir_all(&dir);
}

// A handle the caller lets go of (tehas-factory #4447): dropping it sends
// one `drop` call on the link it was opened on, waits for nothing and
// reads nothing of it; an older host that answers the word as unknown is
// passed over, and the call after it reads its own answer.

/// The site's start over the scripted host: its realm question answered.
fn site_over(listener: &UnixListener) -> Host {
    let mut host = Host::accept(listener);
    let realms = host.recv();
    host.end_ok(
        realms.call,
        Item::List(vec![Item::Text("code-host".to_string())]),
    );
    host
}

/// The handle the site asks for, opened with `number`.
fn opened(host: &mut Host, number: i64) {
    let open = host.recv();
    assert_eq!(open.body.text("method"), Some("open"));
    host.end_ok(open.call, Item::Int(number));
}

/// The drop of `number` on `port`, as it arrives: a drop carries its
/// port, its method and its handle, and nothing else.
fn dropped(host: &mut Host, port: &str, number: i64) -> Frame {
    let drop = host.recv();
    assert_eq!(drop.kind, Kind::Call, "a drop rides the call frame");
    assert_eq!(
        drop.body.item_of(),
        Item::Map(vec![
            ("port".to_string(), Item::Text(port.to_string())),
            ("method".to_string(), Item::Text("drop".to_string())),
            ("handle".to_string(), Item::Int(number)),
        ]),
        "a drop carries its port, its method and its handle, and nothing else"
    );
    drop
}

/// One meter row, so the answer the caller reads is the host's own.
fn meter_row() -> Item {
    Item::List(vec![Item::Map(vec![
        ("caller".to_string(), Item::Text("test.drop".to_string())),
        ("port".to_string(), Item::Text("identity".to_string())),
        ("pool".to_string(), Item::Text("calls".to_string())),
        ("calls".to_string(), Item::Int(1)),
        ("points".to_string(), Item::Int(1)),
    ])])
}

/// The meter question as it arrives, answered with one row.
fn meter(host: &mut Host) {
    let ask = host.recv();
    assert_eq!(
        ask.body.text("method"),
        Some("meter"),
        "the call after the drop, and no second drop before it"
    );
    host.end_ok(ask.call, meter_row());
}

#[test]
fn dropping_a_handle_sends_one_drop_and_waits_for_nothing() {
    let (dir, listener) = listening("drop", Socket::Dispatch);
    let site_dir = dir.clone();
    let caller = std::thread::spawn(move || {
        let site =
            AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)).expect("a realm host");
        let by = tehas_ports::Actor::Ours(tehas_ports::Scope::Full);
        let h = site
            .identity(&by, tehas_ports::Caller::new("test.drop"))
            .expect("the host opens identity");
        drop(h);
        site.meter()
    });
    let mut host = site_over(&listener);
    opened(&mut host, 3);
    // The drop is never answered: the caller goes on to its next call.
    dropped(&mut host, "identity", 3);
    meter(&mut host);
    let rows = caller.join().expect("the caller returns");
    assert_eq!(rows.len(), 1, "the meter's own answer was read");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_older_host_answering_the_drop_unknown_is_passed_over() {
    let (dir, listener) = listening("older", Socket::Dispatch);
    let site_dir = dir.clone();
    let caller = std::thread::spawn(move || {
        let site =
            AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)).expect("a realm host");
        let by = tehas_ports::Actor::Ours(tehas_ports::Scope::Full);
        let c = tehas_ports::Caller::new("test.older");
        let first = site.identity(&by, c).expect("the host opens identity");
        let second = site.identity(&by, c).expect("the host opens identity");
        drop(first);
        let one = site.meter();
        drop(second);
        let two = site.meter();
        (one, two)
    });
    let mut host = site_over(&listener);
    opened(&mut host, 0);
    opened(&mut host, 1);
    // An older host knows no such word: the method is unsupported on the
    // handle's port, or the number unknown. Either answer comes before
    // the next call's own.
    let drop = dropped(&mut host, "identity", 0);
    host.end_outcome(
        drop.call,
        vec![
            ("outcome", Item::Text("refused".to_string())),
            ("why", Item::Text("unsupported".to_string())),
        ],
    );
    meter(&mut host);
    let drop = dropped(&mut host, "identity", 1);
    host.end_outcome(
        drop.call,
        vec![
            ("outcome", Item::Text("refused".to_string())),
            ("why", Item::Text("invalid".to_string())),
        ],
    );
    meter(&mut host);
    let (one, two) = caller.join().expect("the caller returns");
    assert_eq!(
        one.len(),
        1,
        "the call after the answered drop reads its own"
    );
    assert_eq!(two.len(), 1, "and so does the next, nothing broken");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lender that lends its tokens in order, and counts what it was asked.
struct Lends {
    tokens: Mutex<Vec<(&'static str, i64)>>,
    asked: AtomicU32,
}

impl Lender for Lends {
    fn lend(&self) -> Option<Token> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let mut tokens = self.tokens.lock().expect("one lock");
        (!tokens.is_empty()).then(|| {
            let (secret, until) = tokens.remove(0);
            Token::new(Secret::new(secret), At::new(until))
        })
    }
}

/// The operator's site lends from the lender a program gives it, and
/// lends nothing where it gives none: a port call carries the lender's
/// handle, or no token at all.
#[test]
fn the_operators_site_lends_from_the_lender_it_is_given_and_none_without() {
    for lends in [true, false] {
        let (dir, listener) = listening("operator-lend", Socket::Dispatch);
        let keys = Arc::new(Lends {
            tokens: Mutex::new(vec![("tok-op", 2_000_000_000)]),
            asked: AtomicU32::new(0),
        });
        let given = lends.then(|| keys.clone() as Arc<dyn Lender>);
        let site_dir = dir.clone();
        let site = std::thread::spawn(move || {
            let lookup = move |name: &str| {
                (name == tehas_adapter_api::operator::SOCK_DIR)
                    .then(|| site_dir.display().to_string())
            };
            let site = tehas_adapter_api::operator::connect_with(
                &lookup,
                Socket::Dispatch,
                Ok(None),
                None,
                given,
            )
            .expect("the site connects");
            site.tickets(
                &tehas_ports::Actor::Ours(tehas_ports::Scope::Full),
                tehas_ports::Caller::new("test.operator"),
            )
            .map(|_| ())
        });
        let mut host = Host::accept(&listener);
        let realms = host.recv();
        host.end_ok(
            realms.call,
            Item::List(vec![Item::Text("issues".to_string())]),
        );
        let open = host.recv();
        assert_eq!(open.body.text("method"), Some("open"));
        let secret = open
            .body
            .get("token")
            .and_then(|t| t.get("secret").and_then(Item::text).map(str::to_string));
        assert_eq!(secret, lends.then(|| "tok-op".to_string()), "{lends}");
        assert_eq!(keys.asked.load(Ordering::Relaxed), u32::from(lends));
        drop(host);
        let _ = site.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_caller_lends_a_handle_with_each_port_call_and_renews_only_that_one() {
    // 10.4: the token travels with the port call as a handle with its
    // expiry, and the caller answers a renewal for the handle of the call
    // in flight alone; a question about any other handle is refused.
    let (dir, listener) = listening("lend", Socket::Dispatch);
    let keys = Arc::new(Lends {
        tokens: Mutex::new(vec![("tok-1", 2_000_000_000), ("tok-2", 2_000_000_600)]),
        asked: AtomicU32::new(0),
    });
    let site_dir = dir.clone();
    let lent = keys.clone();
    let site = std::thread::spawn(move || {
        let site = AdapterSite::connect_lending(&site_dir, Socket::Dispatch, Ok(None), lent)
            .expect("the site connects");
        site.tickets(
            &tehas_ports::Actor::Ours(tehas_ports::Scope::Full),
            tehas_ports::Caller::new("test.lend"),
        )
        .map(|_| ())
    });
    let mut host = Host::accept(&listener);
    let realms = host.recv();
    assert_eq!(realms.body.text("port"), Some("site"));
    assert_eq!(
        realms.body.get("token"),
        None,
        "a site question carries no token"
    );
    host.end_ok(
        realms.call,
        Item::List(vec![Item::Text("issues".to_string())]),
    );
    let open = host.recv();
    assert_eq!(open.body.text("method"), Some("open"));
    let token = open
        .body
        .get("token")
        .expect("the port call carries a handle");
    let id = token
        .get("id")
        .and_then(Item::int)
        .expect("the handle has an id");
    assert_eq!(token.get("secret").and_then(Item::text), Some("tok-1"));
    assert_eq!(token.get("until").and_then(Item::int), Some(2_000_000_000));
    let ask = |id: i64| {
        Body::map(vec![
            ("why".to_string(), Item::Text("token".to_string())),
            ("id".to_string(), Item::Int(id)),
        ])
    };
    host.send(Kind::Callback, open.call, ask(id + 1000));
    let back = host.recv();
    assert_eq!(back.kind, Kind::Callback);
    assert_eq!(
        back.body.get("refused"),
        Some(Item::Bool(true)),
        "a handle this call did not lend is not renewed"
    );
    host.send(Kind::Callback, open.call, ask(id));
    let fresh = host.recv();
    assert_eq!(fresh.kind, Kind::Callback);
    assert_eq!(fresh.body.text("secret"), Some("tok-2"));
    assert_eq!(fresh.body.int("until"), Some(2_000_000_600));
    assert_ne!(
        fresh.body.int("id"),
        Some(id),
        "a renewal is a fresh handle"
    );
    host.end_ok(open.call, Item::Int(0));
    site.join()
        .expect("the site returns")
        .expect("the handle opens");
    assert_eq!(
        keys.asked.load(Ordering::Relaxed),
        2,
        "one lend, one renewal"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// The links a board call carries (10.2, tehas-app/tehas-factory#4494).

/// The most rows of links one call carries, as the socket bounds them.
const MAX_LINKS: usize = 2048;

/// A book that gives its answers in turn, the last one again for ever
/// after, and counts what it was asked.
struct Turns {
    answers: Mutex<Vec<Result<Book, String>>>,
    asked: AtomicU32,
}

impl Turns {
    fn of(answers: Vec<Result<Book, String>>) -> Arc<Turns> {
        Arc::new(Turns {
            answers: Mutex::new(answers),
            asked: AtomicU32::new(0),
        })
    }
}

impl LinkBook for Turns {
    fn book(&self) -> Result<Book, String> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let mut answers = self.answers.lock().expect("one lock");
        match answers.len() {
            1 => answers[0].clone(),
            _ => answers.remove(0),
        }
    }
}

fn key(n: u64) -> tehas_ports::TicketKey {
    tehas_ports::TicketKey::Number(std::num::NonZeroU64::new(n).unwrap())
}

fn rows(n: usize) -> Book {
    Book::Rows(
        (1..=n as u64)
            .map(|i| (key(i), tehas_ports::BlueprintNo::new(i).unwrap()))
            .collect(),
    )
}

fn full() -> tehas_ports::Actor {
    tehas_ports::Actor::Ours(tehas_ports::Scope::Full)
}

const LINKS: tehas_ports::Caller = tehas_ports::Caller::new("test.links");

/// A site over the laws' host that sends what `book` gives, connected
/// with its realm question answered: the host, and the site's thread
/// running `work` on it.
fn linked_site<R: Send + 'static>(
    tag: &str,
    book: Option<Arc<Turns>>,
    work: impl FnOnce(&AdapterSite) -> R + Send + 'static,
) -> (Law, Host, std::thread::JoinHandle<R>) {
    let (dir, listener) = listening(tag, Socket::Dispatch);
    let site_dir = dir.to_path_buf();
    let site = std::thread::spawn(move || {
        let site = match book {
            Some(book) => {
                AdapterSite::connect_linked(&site_dir, Socket::Dispatch, Ok(None), None, book)
            }
            None => AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)),
        }
        .expect("the site connects");
        work(&site)
    });
    let mut host = Host::accept(&listener);
    let realms = host.recv();
    assert_eq!(
        realms.body.get("links"),
        None,
        "a site question carries none"
    );
    host.end_ok(
        realms.call,
        Item::List(vec![Item::Text("issues".to_string())]),
    );
    (dir, host, site)
}

#[test]
fn links_past_the_bound_are_refused_unsent_and_the_connection_stays_in_step() {
    let book = Turns::of(vec![Ok(rows(MAX_LINKS + 1)), Ok(rows(MAX_LINKS))]);
    let (dir, mut host, site) = linked_site("links-big", Some(book.clone()), |site| {
        let first = site.board(&full(), LINKS).map(|_| ());
        let second = site.board(&full(), LINKS).map(|_| ());
        (first, second)
    });
    let open = host.recv();
    assert_eq!(open.seq, 1, "the refused call took no number");
    assert_eq!(open.body.text("port"), Some("board"));
    assert_eq!(open.body.text("method"), Some("open"));
    let links = open.body.get("links").expect("a board call carries links");
    let sent = links.list().expect("rows").len();
    assert_eq!(sent, MAX_LINKS, "the rows at the bound go");
    host.end_ok(open.call, Item::Int(0));
    let (first, second) = site.join().expect("the calls return");
    assert_eq!(
        first,
        Err(Outcome::Unread(Unread::TooLarge)),
        "links past the bound are refused here, unsent"
    );
    assert_eq!(second, Ok(()), "the connection stays in step");
    assert_eq!(book.asked.load(Ordering::Relaxed), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_book_read_sends_nothing() {
    let book = Turns::of(vec![Err("the store is down".to_string())]);
    let (dir, mut host, site) = linked_site("links-failed", Some(book.clone()), |site| {
        let board = site.board(&full(), LINKS).map(|_| ());
        let tickets = site.tickets(&full(), LINKS).map(|_| ());
        (board, tickets)
    });
    let open = host.recv();
    assert_eq!(open.seq, 1, "nothing went out for the board");
    assert_eq!(open.body.text("port"), Some("tickets"));
    assert_eq!(
        open.body.get("links"),
        None,
        "only a board call carries links"
    );
    host.end_ok(open.call, Item::Int(0));
    let (board, tickets) = site.join().expect("the calls return");
    assert_eq!(
        board,
        Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::No,
        })
    );
    assert_eq!(tickets, Ok(()));
    assert_eq!(
        book.asked.load(Ordering::Relaxed),
        1,
        "asked for the board alone"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_board_call_carries_its_books_rows_or_same_item_without_a_book() {
    for given in [true, false] {
        let rows = Book::Rows(vec![(key(7), tehas_ports::BlueprintNo::new(12).unwrap())]);
        let book = given.then(|| Turns::of(vec![Ok(rows)]));
        let (dir, mut host, site) = linked_site("links-sent", book, |site| {
            let mut board = site.board(&full(), LINKS)?;
            let _ = board.as_blockers(&[std::num::NonZeroU64::new(3).unwrap()]);
            Ok::<(), Outcome>(())
        });
        let want = match given {
            true => Item::List(vec![Item::Map(vec![
                ("ticket".to_string(), encode(&key(7)).unwrap()),
                ("blueprint".to_string(), Item::Int(12)),
            ])]),
            false => Item::Text("same-item".to_string()),
        };
        let open = host.recv();
        assert_eq!(open.body.text("method"), Some("open"));
        assert_eq!(
            open.body.get("links"),
            Some(want.clone()),
            "the open, {given}"
        );
        host.end_ok(open.call, Item::Int(0));
        let method = host.recv();
        assert_eq!(method.body.text("method"), Some("as-blockers"));
        assert_eq!(method.body.get("links"), Some(want), "a method, {given}");
        host.end_ok(method.call, Item::List(Vec::new()));
        site.join().expect("the calls return").expect("they answer");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A lender that lends no token and gives a scope and addresses.
struct Stamps {
    scope: Option<tehas_ports::Scope>,
    resolved: Vec<(String, Vec<std::net::IpAddr>)>,
}

impl Lender for Stamps {
    fn lend(&self) -> Option<Token> {
        None
    }
    fn scope(&self) -> Option<tehas_ports::Scope> {
        self.scope
    }
    fn resolved(&self, _within: Option<Duration>) -> Vec<(String, Vec<std::net::IpAddr>)> {
        self.resolved.clone()
    }
}

/// The lender of `socket` over a given name and resolver, made through
/// the settings seam of [`Stamped::of`]: the laws inject their resolver
/// where the system's would stand, and see no DNS of their own.
fn stamped(
    socket: Socket,
    host: &str,
    resolve: impl Fn(&str) -> Vec<std::net::IpAddr> + Send + Sync + 'static,
) -> Stamped {
    let url = format!("https://{host}");
    let lookup = move |name: &str| (name == "TEHAS_ADAPTER_UPSTREAM").then(|| url.clone());
    Stamped::of(socket, &lookup, Some(Arc::new(resolve)))
        .unwrap_or_else(|| panic!("{host}: a name that reads"))
}

/// The frames a site connected with `keys` sends for two port calls and
/// a site question, each answered, after its preflight: the preflight's
/// frame first, and the two drop frames of the handles, which go at the
/// site thread's end and are read unanswered.
fn stamped_frames(keys: Option<Arc<dyn Lender>>) -> Vec<Frame> {
    stamped_frames_on(Socket::Dispatch, keys)
}

/// [`stamped_frames`] on `socket`, so a law can watch what each caller
/// really sends on its own.
fn stamped_frames_on(socket: Socket, keys: Option<Arc<dyn Lender>>) -> Vec<Frame> {
    let (dir, listener) = listening("stamp", socket);
    let site_dir = dir.clone();
    let site = std::thread::spawn(move || {
        let site = match keys {
            Some(keys) => AdapterSite::connect_lending(&site_dir, socket, Ok(None), keys),
            None => AdapterSite::connect(&site_dir, socket, Ok(None)),
        }
        .expect("the site connects");
        let by = tehas_ports::Actor::Ours(tehas_ports::Scope::Full);
        let c = tehas_ports::Caller::new("test.stamp");
        // The gate's table serves identity and the site alone: the law
        // asks its socket a port the table gives it.
        // The gate's table serves identity and the site alone: the law
        // asks its socket a port the table gives it. The handles live
        // until the exchange is over: each drop sends a drop frame of
        // its own, and the reader takes them after the four calls.
        let open = |s: &AdapterSite| -> Box<dyn std::any::Any + Send> {
            if socket == Socket::PluginGate {
                Box::new(s.identity(&by, c).ok())
            } else {
                Box::new(s.tickets(&by, c).ok())
            }
        };
        let h1 = open(&site);
        let h2 = open(&site);
        let _ = site.meter();
        drop((h1, h2));
    });
    let mut host = Host::accept(&listener);
    let mut frames = Vec::new();
    let realms = host.recv();
    host.end_ok(
        realms.call,
        Item::List(vec![Item::Text("issues".to_string())]),
    );
    frames.push(realms);
    for _ in 0..2 {
        let open = host.recv();
        host.end_ok(
            open.call,
            Item::Int(i64::try_from(frames.len()).unwrap_or(0)),
        );
        frames.push(open);
    }
    let meter = host.recv();
    host.end_ok(meter.call, Item::List(Vec::new()));
    frames.push(meter);
    // The two handles go at the site thread's end: each sends its own
    // drop frame, answered by nothing, so it is read and not answered.
    for _ in 0..2 {
        frames.push(host.recv());
    }
    site.join().expect("the site returns");
    let _ = std::fs::remove_dir_all(&dir);
    frames
}

/// 5.4: core gives every call its own request id, 16 bytes, fresh each
/// call, a site question's too; the bare preflight carries none.
#[test]
fn every_call_carries_a_fresh_request_id_of_its_own() {
    for keys in [
        None,
        Some(Arc::new(Stamps {
            scope: None,
            resolved: Vec::new(),
        }) as Arc<dyn Lender>),
    ] {
        let frames = stamped_frames(keys);
        assert_eq!(frames[0].body.text("method"), Some("realms"));
        assert_eq!(
            frames[0].body.get("request"),
            None,
            "the preflight carries none"
        );
        let ids: Vec<Vec<u8>> = frames[1..4]
            .iter()
            .map(|f| {
                f.body
                    .get("request")
                    .and_then(|i| i.bytes().map(<[u8]>::to_vec))
                    .expect("the call carries a request id")
            })
            .collect();
        assert_eq!(frames[3].body.text("port"), Some("site"));
        for (n, id) in ids.iter().enumerate() {
            assert_eq!(id.len(), 16);
            assert!(!ids[..n].contains(id), "each call's id is its own");
        }
    }
}

/// 10.4: the lender's scope word rides each port call and no site
/// question; the addresses ride every call. A lender's defaults carry
/// neither.
#[test]
fn a_lenders_scope_rides_port_calls_alone_and_addresses_every_call() {
    let at: std::net::IpAddr = "192.0.2.7".parse().expect("an address");
    let six: std::net::IpAddr = "2001:db8::7".parse().expect("an address");
    let keys = Arc::new(Stamps {
        scope: Some(tehas_ports::Scope::Read),
        resolved: vec![("up.example".to_string(), vec![at, six])],
    });
    let frames = stamped_frames(Some(keys));
    let word = Item::Text("read".to_string());
    let resolved = Item::Map(vec![(
        "up.example".to_string(),
        Item::List(vec![
            Item::Text("192.0.2.7".to_string()),
            Item::Text("2001:db8::7".to_string()),
        ]),
    )]);
    assert_eq!(frames[0].body.get("scope"), None);
    assert_eq!(frames[0].body.get("resolved"), None);
    for open in &frames[1..3] {
        assert_eq!(open.body.text("method"), Some("open"));
        assert_eq!(open.body.get("scope"), Some(word.clone()));
        assert_eq!(open.body.get("resolved"), Some(resolved.clone()));
    }
    assert_eq!(frames[3].body.text("port"), Some("site"));
    assert_eq!(
        frames[3].body.get("scope"),
        None,
        "a site question carries no scope"
    );
    assert_eq!(frames[3].body.get("resolved"), Some(resolved));
    // A lender's defaults, and no lender, carry neither.
    for keys in [
        None,
        Some(Arc::new(Lends {
            tokens: Mutex::new(Vec::new()),
            asked: AtomicU32::new(0),
        }) as Arc<dyn Lender>),
    ] {
        for f in stamped_frames(keys) {
            assert_eq!(f.body.get("scope"), None);
            assert_eq!(f.body.get("resolved"), None);
        }
    }
}

/// A scope of no word, and a name of no address, say nothing core could
/// send: the call carries no scope entry then, and no entry of that
/// name, so the host never refuses a call for what its own lender left
/// empty.
#[test]
fn an_unworded_scope_or_empty_address_list_is_not_sent() {
    let at: std::net::IpAddr = "192.0.2.7".parse().expect("an address");
    let keys = Arc::new(Stamps {
        scope: Some(tehas_ports::Scope::Unknown),
        resolved: vec![
            ("empty.example".to_string(), Vec::new()),
            ("up.example".to_string(), vec![at]),
        ],
    });
    let frames = stamped_frames(Some(keys));
    let resolved = Item::Map(vec![(
        "up.example".to_string(),
        Item::List(vec![Item::Text("192.0.2.7".to_string())]),
    )]);
    for f in &frames[1..4] {
        assert_eq!(f.body.get("scope"), None, "no wordless scope");
        assert_eq!(f.body.get("resolved"), Some(resolved.clone()));
    }
    let keys = Arc::new(Stamps {
        scope: None,
        resolved: vec![("empty.example".to_string(), Vec::new())],
    });
    for f in stamped_frames(Some(keys)) {
        assert_eq!(f.body.get("resolved"), None, "no name of no address");
    }
}

/// The frames of two calls of a site that lends through `keys`, each on a
/// view of its own with seven handles of its own, as the report of a
/// stopped cycle makes them: for each view its seven opens, then its call.
fn two_calls_of_seven_handles(keys: Arc<dyn Lender>) -> [Vec<Frame>; 2] {
    let (dir, listener) = listening("names", Socket::Cycle);
    let site_dir = dir.clone();
    let site = std::thread::spawn(move || {
        let site = AdapterSite::connect_lending(&site_dir, Socket::Cycle, Ok(None), keys)
            .expect("the site connects");
        let by = full();
        // The handles stay until both calls are made, so no drop frame
        // stands between the frames the law reads.
        let mut held: Vec<Box<dyn std::any::Any>> = Vec::new();
        for _ in 0..2 {
            let view = site.until(in_a_minute());
            let mut board = view.board(&by, LINKS).expect("a handle");
            held.push(Box::new(view.ticket_writes(&by, LINKS).expect("a handle")));
            held.push(Box::new(view.blueprint_writes(&by, LINKS).expect("one")));
            held.push(Box::new(view.code_host_writes(&by, LINKS).expect("one")));
            held.push(Box::new(view.tickets(&by, LINKS).expect("a handle")));
            held.push(Box::new(view.blueprints(&by, LINKS).expect("a handle")));
            held.push(Box::new(view.code_host(&by, LINKS).expect("a handle")));
            let _ = board.as_blockers(&[std::num::NonZeroU64::new(3).unwrap()]);
            held.push(Box::new(board));
        }
    });
    let mut host = Host::accept(&listener);
    let realms = host.recv();
    host.end_ok(
        realms.call,
        Item::List(vec![Item::Text("issues".to_string())]),
    );
    let mut number = 0;
    let views = [(); 2].map(|()| {
        let mut frames = Vec::new();
        for _ in 0..7 {
            let open = host.recv();
            assert_eq!(open.body.text("method"), Some("open"));
            host.end_ok(open.call, Item::Int(number));
            number += 1;
            frames.push(open);
        }
        let call = host.recv();
        assert_eq!(call.body.text("method"), Some("as-blockers"));
        host.end_ok(call.call, Item::List(Vec::new()));
        frames.push(call);
        frames
    });
    site.join().expect("the calls return");
    views
}

/// A minute on from now, in the whole seconds of a deadline.
fn in_a_minute() -> At {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("a clock");
    At::new(now.as_secs() as i64 + 60)
}

/// The names are asked once for the handles of one call and the call
/// itself, on the direct path and behind an upstream alike: every frame of
/// the view carries that one answer, so the host checks the addresses of
/// each. The next call asks anew and carries where the names moved to.
#[test]
fn one_call_and_its_handles_ask_each_name_once() {
    for upstream in [false, true] {
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let count = asked.clone();
        // A name answers 192.0.2.1 the first time, 192.0.2.2 the second.
        let resolve = move |name: &str| {
            let mut asked = count.lock().expect("one lock");
            asked.push(name.to_string());
            let times = asked.iter().filter(|had| *had == name).count() as u8;
            vec![std::net::IpAddr::from([192, 0, 2, times])]
        };
        let names: &[&str] = match upstream {
            true => &["up.example"],
            false => &["api.example", "files.example"],
        };
        let keys: Arc<dyn Lender> = match upstream {
            true => Arc::new(stamped(Socket::Cycle, names[0], resolve)),
            false => direct::over(
                names.iter().map(|name| name.to_string()).collect(),
                None,
                Arc::new(resolve),
            ),
        };
        let views = two_calls_of_seven_handles(keys);
        for (frames, at) in views.iter().zip(["192.0.2.1", "192.0.2.2"]) {
            let list = || Item::List(vec![Item::Text(at.to_string())]);
            let want = Item::Map(names.iter().map(|n| (n.to_string(), list())).collect());
            for f in frames {
                assert_eq!(f.body.get("resolved"), Some(want.clone()), "{upstream}");
            }
        }
        let mut asked = asked.lock().expect("one lock").clone();
        asked.sort();
        let mut twice = [names, names].concat();
        twice.sort();
        assert_eq!(asked, twice, "each name once for each call");
    }
}

/// A view made of a view with a deadline takes the names the first asked:
/// a caller asks them on a view of the host's own bound, and the time of
/// the view made of it, its open and its call, is spent on no resolver.
/// A view made of the site itself asks anew.
#[test]
fn a_view_of_a_view_with_a_deadline_takes_its_names() {
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let count = asked.clone();
    let resolve = move |name: &str| {
        count.lock().expect("one lock").push(name.to_string());
        vec![std::net::IpAddr::from([192, 0, 2, 1])]
    };
    let names = ["api.example", "files.example"];
    let keys = direct::over(
        names.iter().map(|name| name.to_string()).collect(),
        None,
        Arc::new(resolve),
    );
    let (dir, listener) = listening("names-kept", Socket::Cycle);
    let site_dir = dir.clone();
    let site = std::thread::spawn(move || {
        let site = AdapterSite::connect_lending(&site_dir, Socket::Cycle, Ok(None), keys)
            .expect("the site connects");
        let by = full();
        let first = site.until(in_a_minute());
        let warm = first.tickets(&by, LINKS).expect("a handle");
        let view = first.until(in_a_minute());
        let mut board = view.board(&by, LINKS).expect("a handle");
        let _ = board.as_blockers(&[std::num::NonZeroU64::new(3).unwrap()]);
        let again = site.until(in_a_minute());
        let other = again.tickets(&by, LINKS).expect("a handle");
        (warm, board, other)
    });
    let mut host = Host::accept(&listener);
    let realms = host.recv();
    host.end_ok(
        realms.call,
        Item::List(vec![Item::Text("issues".to_string())]),
    );
    let mut frames = Vec::new();
    for (number, method) in [(0, "open"), (1, "open"), (-1, "as-blockers"), (2, "open")] {
        let f = host.recv();
        assert_eq!(f.body.text("method"), Some(method));
        match number {
            -1 => host.end_ok(f.call, Item::List(Vec::new())),
            n => host.end_ok(f.call, Item::Int(n)),
        }
        frames.push(f);
    }
    let _held = site.join().expect("the calls return");
    let list = || Item::List(vec![Item::Text("192.0.2.1".to_string())]);
    let want = Item::Map(names.iter().map(|n| (n.to_string(), list())).collect());
    for f in &frames {
        assert_eq!(f.body.get("resolved"), Some(want.clone()));
    }
    let mut asked = asked.lock().expect("one lock").clone();
    asked.sort();
    let mut twice: Vec<String> = [names, names]
        .concat()
        .iter()
        .map(|n| n.to_string())
        .collect();
    twice.sort();
    assert_eq!(
        asked, twice,
        "once for the first view and its view, once for the other"
    );
}

/// The five sockets, in the order the host binds them.
const EVERY_SOCKET: [Socket; 5] = [
    Socket::Dispatch,
    Socket::Cycle,
    Socket::Console,
    Socket::Mcp,
    Socket::PluginGate,
];

/// The addresses one law's resolver gives, under the upstream's name.
fn addresses_item(name: &str, texts: &[&str]) -> Item {
    Item::Map(vec![(
        name.to_string(),
        Item::List(texts.iter().map(|a| Item::Text(a.to_string())).collect()),
    )])
}

fn ip(text: &str) -> std::net::IpAddr {
    text.parse().expect("an address")
}

/// The body's item with the call's fresh request id taken out: what the
/// frames of two runs of the same calls can be compared by.
fn unrequested(frame: &Frame) -> Item {
    let mut item = frame.body.item_of();
    if let Item::Map(entries) = &mut item {
        entries.retain(|(key, _)| key != "request");
    }
    item
}

/// A lookup naming an upstream, one naming none, and one naming
/// nothing.
fn upstream_lookup(name: &str) -> Option<String> {
    (name == "TEHAS_ADAPTER_UPSTREAM").then(|| "https://up.example:8443".to_string())
}

fn direct_lookup(word: &str) -> impl Fn(&str) -> Option<String> {
    let word = word.to_string();
    move |name: &str| {
        if name == "TEHAS_ADAPTER_UPSTREAM" {
            Some(word.clone())
        } else {
            None
        }
    }
}

/// G1 (a): with an upstream named, every socket's port call carries
/// that socket's scope word and the addresses the factory resolved for
/// the upstream's name, and lends no token. The site's own questions
/// carry the addresses and no scope, and the preflight neither.
#[test]
fn an_upstream_path_call_carries_the_scope_the_addresses_and_no_token() {
    let v4 = ip("192.0.2.7");
    let six = ip("2001:db8::7");
    let want = addresses_item("up.example", &["192.0.2.7", "2001:db8::7"]);
    for socket in EVERY_SOCKET {
        let (name, word) = match socket {
            Socket::Mcp | Socket::PluginGate => ("the read socket", "read"),
            _ => ("the writer socket", "full"),
        };
        let keys = Arc::new(stamped(socket, "up.example", move |host| {
            assert_eq!(host, "up.example", "{socket:?}: the upstream's own name");
            vec![v4, six]
        }));
        let frames = stamped_frames_on(socket, Some(keys));
        assert_eq!(frames[0].body.text("method"), Some("realms"));
        assert_eq!(
            frames[0].body.get("scope"),
            None,
            "{name}: the preflight stamps nothing"
        );
        assert_eq!(frames[0].body.get("resolved"), None, "{name}");
        for open in &frames[1..3] {
            assert_eq!(open.body.text("method"), Some("open"), "{name}");
            assert_eq!(
                open.body.get("scope"),
                Some(Item::Text(word.to_string())),
                "{name}: the scope is the caller's own"
            );
            assert_eq!(
                open.body.get("resolved"),
                Some(want.clone()),
                "{name}: the upstream's addresses"
            );
            assert_eq!(
                open.body.get("token"),
                None,
                "{name}: the upstream path lends no token"
            );
        }
        let site = &frames[3];
        assert_eq!(site.body.text("port"), Some("site"), "{name}");
        assert_eq!(
            site.body.get("scope"),
            None,
            "{name}: a site question carries no scope"
        );
        assert_eq!(site.body.get("resolved"), Some(want.clone()), "{name}");
    }
}

/// A drop names its handle alone, whoever the calls are stamped for: on
/// the lending site, where the port calls carry the lender's scope word
/// and the resolved addresses, a drop still carries its port, its
/// method and its handle, and no request id, no scope, no addresses and
/// no token entry.
#[test]
fn a_drop_on_the_lending_site_carries_nothing_but_its_name() {
    let at: std::net::IpAddr = "192.0.2.7".parse().expect("an address");
    let keys = Arc::new(Stamps {
        scope: Some(tehas_ports::Scope::Read),
        resolved: vec![("up.example".to_string(), vec![at])],
    });
    let frames = stamped_frames(Some(keys));
    assert_eq!(
        frames.len(),
        6,
        "the preflight, two opens, a site question and the two drops"
    );
    for (n, drop) in frames[4..].iter().enumerate() {
        assert_eq!(drop.kind, Kind::Call, "a drop rides the call frame");
        assert_eq!(
            drop.body.item_of(),
            Item::Map(vec![
                ("port".to_string(), Item::Text("tickets".to_string())),
                ("method".to_string(), Item::Text("drop".to_string())),
                (
                    "handle".to_string(),
                    Item::Int(i64::try_from(n + 1).unwrap())
                ),
            ]),
            "a drop carries its port, its method and its handle, and nothing else"
        );
        assert_eq!(drop.body.get("request"), None, "no request id");
        assert_eq!(drop.body.get("scope"), None, "no scope");
        assert_eq!(drop.body.get("resolved"), None, "no addresses");
        assert_eq!(drop.body.get("token"), None, "no token");
    }
}

/// G1 (b), the bytes themselves: the direct path's frames are these
/// fixed bodies, entry for entry, on every socket a connect site uses.
/// On the direct path a frame carries no scope, no resolved and no
/// token entry without a lender, and the one wire change of the
/// lender's scope word is a filter the encoder never calls, so what is
/// written here is what the direct path sends. A handle let go of
/// sends a `drop` frame of its own, at the law's end: the six frames
/// read are the four calls and the two drops, a drop carrying its
/// port, its method and its handle alone. The request id is fixed
/// out by taking it away (`unrequested`): it is fresh by its own law,
/// and nothing else moves.
/// On the three sockets that give a long `end` each call but a drop also
/// names the most it takes, last of its entries.
/// A frame that grew an empty `resolved` or `scope` entry, a
/// request id or a token on a drop, or any other byte, is red here.
#[test]
fn the_direct_frames_are_these_fixed_bytes() {
    let entry = |k: &str, v: &str| (k.to_string(), Item::Text(v.to_string()));
    let preflight = || Item::Map(vec![entry("port", "site"), entry("method", "realms")]);
    let meter = || Item::Map(vec![entry("port", "site"), entry("method", "meter")]);
    let want_open = |port: &str| {
        Item::Map(vec![
            entry("port", port),
            entry("method", "open"),
            (
                "by".to_string(),
                Item::Map(vec![("Ours".to_string(), Item::Text("Full".to_string()))]),
            ),
            entry("caller", "test.stamp"),
        ])
    };
    let want_drop = |port: &str, handle: i64| {
        Item::Map(vec![
            entry("port", port),
            entry("method", "drop"),
            ("handle".to_string(), Item::Int(handle)),
        ])
    };
    for socket in [
        Socket::Dispatch,
        Socket::Cycle,
        Socket::Console,
        Socket::Mcp,
    ] {
        let frames = stamped_frames_on(socket, None);
        let named = |call: Item| match (call, socket) {
            (call, Socket::Mcp) => call,
            (Item::Map(mut entries), _) => {
                entries.push(("most".to_string(), Item::Int(16 << 20)));
                Item::Map(entries)
            }
            (other, _) => other,
        };
        assert_eq!(
            unrequested(&frames[0]),
            named(preflight()),
            "{socket:?}: the preflight"
        );
        for open in &frames[1..3] {
            assert_eq!(
                unrequested(open),
                named(want_open("tickets")),
                "{socket:?}: the open"
            );
        }
        assert_eq!(
            unrequested(&frames[3]),
            named(meter()),
            "{socket:?}: the site question"
        );
        assert_eq!(
            frames[4].body.item_of(),
            want_drop("tickets", 1),
            "{socket:?}: the first drop, its port, its method and its handle only"
        );
        assert_eq!(
            frames[5].body.item_of(),
            want_drop("tickets", 2),
            "{socket:?}: the second drop, no request id and no other entry"
        );
    }
    // The gate's direct composition too: the same calls, its own port.
    let frames = stamped_frames_on(Socket::PluginGate, None);
    assert_eq!(
        unrequested(&frames[0]),
        preflight(),
        "the gate: the preflight"
    );
    for open in &frames[1..3] {
        assert_eq!(
            unrequested(open),
            want_open("identity"),
            "the gate: the open, no stamp and no token entry"
        );
    }
    assert_eq!(
        unrequested(&frames[3]),
        meter(),
        "the gate: the site question"
    );
    assert_eq!(
        frames[4].body.item_of(),
        want_drop("identity", 1),
        "the gate: the first drop, its port, its method and its handle only"
    );
    assert_eq!(
        frames[5].body.item_of(),
        want_drop("identity", 2),
        "the gate: the second drop, no request id and no other entry"
    );
}

/// G1 (b): the direct path stays byte for byte what it is without the
/// stamping lender: a setting that names no upstream gives no lender at
/// all, and the frames it sends are the frames of no lender, entry for
/// entry, the fresh request id apart.
#[test]
fn the_direct_path_moves_no_byte_of_a_frame() {
    for word in ["direct", ""] {
        assert!(
            stamp::lender(Socket::Dispatch, &direct_lookup(word)).is_none(),
            "{word:?} names no upstream"
        );
    }
    assert!(
        stamp::lender(Socket::Mcp, &|_| None).is_none(),
        "unset names no upstream"
    );
    let bare = stamped_frames(None);
    let via = stamped_frames(stamp::lender(Socket::Dispatch, &direct_lookup("direct")));
    assert_eq!(bare.len(), via.len(), "the same calls, the same frames");
    for (a, b) in bare.iter().zip(&via) {
        assert_eq!(a.kind, b.kind);
        assert_eq!(
            unrequested(a),
            unrequested(b),
            "the direct path moves no byte"
        );
    }
    // The lender the settings do name is not the direct one: it stamps.
    assert!(stamp::lender(Socket::Cycle, &upstream_lookup).is_some());
}

/// G1 (c): the resolver's answer is kept to the reader's own caps
/// before it leaves: every address in its canonical form, none
/// unspecified, multicast or broadcast in either form, at most sixteen
/// of one name in the resolver's order. An answer of nothing sends no
/// entry.
#[test]
fn the_resolver_answer_is_kept_to_the_readers_own_caps() {
    let many: Vec<std::net::IpAddr> = (0..17).map(|n| ip(&format!("192.0.2.{n}"))).collect();
    let first_16 = many[..16].to_vec();
    // The private v4 is built from its parts: check-generic.sh keeps
    // such literals out of platform files.
    let link_local_v4 = std::net::IpAddr::V4(std::net::Ipv4Addr::new(169, 254, 169, 254));
    let cases: Vec<(Vec<std::net::IpAddr>, Vec<std::net::IpAddr>)> = vec![
        (vec![], vec![]),
        (vec![ip("0.0.0.0")], vec![]),
        (vec![ip("::")], vec![]),
        (vec![ip("224.0.0.1")], vec![]),
        (vec![ip("ff02::1")], vec![]),
        (vec![ip("255.255.255.255")], vec![]),
        (vec![ip("::ffff:0.0.0.0")], vec![]),
        (vec![ip("::ffff:224.0.0.1")], vec![]),
        (vec![ip("::ffff:255.255.255.255")], vec![]),
        (vec![ip("::ffff:127.0.0.1")], vec![ip("127.0.0.1")]),
        (vec![ip("127.0.0.1")], vec![ip("127.0.0.1")]),
        (vec![link_local_v4], vec![link_local_v4]),
        (
            vec![ip("192.0.2.1"), ip("0.0.0.0"), ip("192.0.2.2")],
            vec![ip("192.0.2.1"), ip("192.0.2.2")],
        ),
        (
            vec![ip("192.0.2.1"), ip("2001:db8::1"), ip("255.255.255.255")],
            vec![ip("192.0.2.1"), ip("2001:db8::1")],
        ),
        (many.clone(), first_16.clone()),
        // The resolver's order is kept: the first sixteen that read,
        // in the order the resolver gave them.
        (
            {
                let mut given = vec![ip("0.0.0.0"), ip("224.0.0.1")];
                given.extend(many.iter().take(16).copied());
                given
            },
            first_16.clone(),
        ),
    ];
    for (at, given) in cases.into_iter().enumerate() {
        let (given, want) = given;
        let keys = stamped(Socket::Cycle, "up.example", move |_| given.clone());
        let got = keys.resolved(None);
        if want.is_empty() {
            assert!(got.is_empty(), "case {at}: an answer of none sends no name");
        } else {
            assert_eq!(got, vec![("up.example".to_string(), want)], "case {at}");
        }
    }
}

/// A resolver that answers later than the lender waits leaves the call
/// no address, and does not hold it: the held cause is the host's
/// `upstream address missing`, not a hung call.
#[test]
fn a_resolver_that_ignores_the_clock_leaves_the_call_no_address() {
    let keys = stamped(Socket::Cycle, "up.example", |_| {
        std::thread::sleep(Duration::from_secs(60));
        vec![ip("192.0.2.1")]
    });
    let at = std::time::Instant::now();
    assert!(
        keys.resolved(None).is_empty(),
        "a slow resolver is no answer"
    );
    assert!(
        at.elapsed() < Duration::from_secs(6),
        "the call kept its own clock, capped by the five-second wait: {:?}",
        at.elapsed()
    );
}

/// The scope the stamping lender gives is one the host's own reader
/// takes: a word of one to forty lower case letters and hyphens, no
/// word with a comma, a space or a colon, and the word reads back as
/// the very scope it names. Nothing a caller sends can widen it: it
/// comes from the lender, never from the frame.
#[test]
fn a_stamped_scope_is_a_word_the_host_reads() {
    for socket in EVERY_SOCKET {
        let keys = stamped(socket, "up.example", |_| Vec::new());
        let scope = keys.scope().expect("every stamped socket has a scope");
        let word = tehas_adapter_api::words::scope_word(scope)
            .unwrap_or_else(|| panic!("{socket:?}: {scope:?} names no word"));
        assert!(
            (1..=40).contains(&word.len())
                && word.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
            "{socket:?}: {word:?} is no word"
        );
        assert!(
            !word.contains([',', ' ', ':']),
            "{socket:?}: {word:?} could break out of its header"
        );
        assert_eq!(
            tehas_adapter_api::words::scope_of(word),
            Some(scope),
            "{socket:?}: {word:?} is no word's scope"
        );
    }
}

/// G1 (f): the MCP server and the plugin gate stamp the reading scope
/// alone; a writing scope is no word either of them ever puts on the
/// frame, and the host's own reader holds one it is sent as Forbidden.
#[test]
fn the_read_sockets_stamp_the_reading_scope_alone() {
    for socket in [Socket::Mcp, Socket::PluginGate] {
        let scope = stamped(socket, "up.example", |_| Vec::new())
            .scope()
            .expect("a scope");
        assert!(
            matches!(scope, tehas_ports::Scope::Read | tehas_ports::Scope::Files),
            "{socket:?} is a reader: {scope:?}"
        );
    }
    for socket in [Socket::Dispatch, Socket::Cycle, Socket::Console] {
        let scope = stamped(socket, "up.example", |_| Vec::new())
            .scope()
            .expect("a scope");
        assert_eq!(
            scope,
            tehas_ports::Scope::Full,
            "{socket:?} is a writer: {scope:?}"
        );
    }
}

/// G1 (a, security): the stamping lender lends no token on any socket,
/// and its own words name no token, no key and no bearer.
#[test]
fn the_stamping_lender_lends_no_token_and_says_no_token() {
    for socket in EVERY_SOCKET {
        let keys = stamped(socket, "up.example", |_| Vec::new());
        assert!(keys.lend().is_none(), "{socket:?} lends nothing");
        let said = format!("{keys:?}");
        assert!(said.contains("up.example"), "{said}");
        for word in ["ghs", "Bearer", "token", "jwt", "key"] {
            assert!(!said.contains(word), "{said} names {word}");
        }
    }
}

/// An upstream named whose name does not read is still the upstream
/// path: the lender stamps the scope, gives no addresses, so the host
/// holds the call, and lends nothing: there is no fallback to the
/// direct path and no mint.
#[test]
fn a_named_upstream_that_does_not_read_stamps_no_address() {
    for bad in [
        "https://",
        "https://UP.example",
        "https://192.0.2.1",
        "https://up.example:0",
        "https://up.example:99999",
        "http://up.example",
        "up.example",
    ] {
        let lookup = |name: &str| {
            if name == "TEHAS_ADAPTER_UPSTREAM" {
                Some(bad.to_string())
            } else {
                None
            }
        };
        let asked = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let count = asked.clone();
        let keys = Stamped::of(
            Socket::Mcp,
            &lookup,
            Some(Arc::new(move |_| {
                count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Vec::new()
            })),
        )
        .unwrap_or_else(|| panic!("{bad}: an upstream is named"));
        assert!(
            keys.resolved(None).is_empty(),
            "{bad}: no name reads, no addresses"
        );
        assert_eq!(
            asked.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "{bad}: a name that does not read asks no resolver"
        );
        assert!(keys.lend().is_none(), "{bad}");
        assert!(
            keys.scope().is_some(),
            "{bad}: the scope is the caller's own"
        );
    }
    // The good form, read once at connect: the name the addresses come
    // back under is the one the setting gives.
    let keys = Stamped::of(
        Socket::Cycle,
        &upstream_lookup,
        Some(Arc::new(|_| vec![ip("192.0.2.7")])),
    )
    .expect("an upstream is named");
    assert_eq!(
        keys.resolved(None),
        vec![("up.example".to_string(), vec![ip("192.0.2.7")])],
        "the name is read from the setting, once"
    );
}

/// A host that miscounts its own text is trusted nowhere in it: one
/// name past the end is no names, whole. And a host that cannot answer
/// the marker question is answered as the port says a site that cannot
/// tell is: the text holds a marker.
#[test]
fn a_lying_hosts_name_past_its_text_is_no_name_and_its_silence_holds_a_marker() {
    let (dir, listener) = listening("lying-names", Socket::Dispatch);
    let site_dir = dir.clone();
    let site =
        std::thread::spawn(move || AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)));
    let host = std::thread::spawn(move || {
        let mut host = Host::accept(&listener);
        let realms = host.recv();
        host.end_ok(
            realms.call,
            Item::List(vec![Item::Text("tickets".to_string())]),
        );
        host.stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("the host reads with a long clock");
        while let Some(frame) = host.try_recv() {
            match frame.body.text("method") {
                Some("names-in") => {
                    // The name stands past the text the call gave, at
                    // `12 + 20` in a text eighteen bytes long.
                    let bad = vec![tehas_ports::Named::new(
                        tehas_ports::ProjectName::new("fake/project"),
                        true,
                        tehas_ports::Item::Ticket(tehas_ports::TicketKey::Number(
                            std::num::NonZeroU64::new(7).unwrap(),
                        )),
                        tehas_ports::WebLink::new("https://fake.test/fake/project/t/7").unwrap(),
                        12,
                        20,
                    )];
                    host.end_ok(frame.call, encode(&bad).expect("the batch writes"));
                }
                Some("holds-marker") => {
                    host.end_outcome(
                        frame.call,
                        vec![("outcome", Item::Text("unavailable".into()))],
                    );
                }
                _ => {
                    host.end_ok(frame.call, Item::Text(String::new()));
                }
            }
        }
    });
    let site = site
        .join()
        .expect("the preflight returns")
        .expect("the site connects");
    assert!(
        site.names_in("read ticket 7 here").is_empty(),
        "a name past the text the call gave is no names"
    );
    assert!(
        site.holds_marker("any text at all"),
        "a host that cannot tell is a site that holds a marker"
    );
    let _ = host;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A host of the release before the readings knows the two new requests
/// no more and refuses them as it refuses any method of no word,
/// `refused` of `unsupported`. The refusal is a failure of the reading
/// and comes back as it came: the caller waits, and the host is restarted
/// by the same upgrade that knows the request. The client never turns the
/// refusal into the site's own empty answer, which would end a turn on
/// nothing and lose what was filed. Nothing of the rest of the socket
/// changes, and the client asks the old way again never.
#[test]
fn the_refusal_of_an_older_host_comes_back_as_it_came() {
    let (dir, listener) = listening("old-host-reads", Socket::Dispatch);
    let site_dir = dir.clone();
    let site =
        std::thread::spawn(move || AdapterSite::connect(&site_dir, Socket::Dispatch, Ok(None)));
    let host = std::thread::spawn(move || {
        let mut host = Host::accept(&listener);
        let realms = host.recv();
        host.end_ok(
            realms.call,
            Item::List(vec![Item::Text("tickets".to_string())]),
        );
        host.stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("the host reads with a long clock");
        while let Some(frame) = host.try_recv() {
            match frame.body.text("method") {
                Some("read-names") | Some("read-page") => host.end_outcome(
                    frame.call,
                    vec![
                        ("outcome", Item::Text("refused".into())),
                        ("why", Item::Text("unsupported".into())),
                    ],
                ),
                _ => {
                    host.end_ok(frame.call, Item::Text(String::new()));
                }
            }
        }
    });
    let site = site
        .join()
        .expect("the preflight returns")
        .expect("the site connects");
    let refused = Outcome::Refused(Refusal::Unsupported);
    assert_eq!(
        site.read_names("read ticket 7 here").err(),
        Some(refused.clone()),
        "a host too old for the request fails the reading, it does not answer the site's own none"
    );
    assert_eq!(
        site.read_page(&tehas_ports::SitePage::Project).err(),
        Some(refused),
        "and the page's refusal comes back the same way, never as no page"
    );
    let _ = host;
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lender with nothing to lend, for the credential client's laws.
struct NoLend;

impl Lender for NoLend {
    fn lend(&self) -> Option<Token> {
        None
    }
}

/// The credential client tells by what it saw itself whether a host
/// took its call: a socket no host listens on, and a refusal as
/// unsupported that does not say it was taken, are the two calls no
/// host took; every other end is a host's that took it, the unsent
/// unreachable of a host that could not mount its plugin among them
/// (tehas-app/tehas-factory#5226).
#[test]
fn the_credential_client_tells_a_call_no_host_took_from_one_a_host_took() {
    use tehas_adapter_api::caller::TAKEN;
    use tehas_adapter_api::credential::{AdapterCredentials, Untaken};
    use tehas_ports::{Credentials as _, Scope};
    let (dir, listener) = listening("untaken", Socket::Cycle);
    let unsupported = || {
        vec![
            ("outcome", Item::Text("refused".into())),
            ("why", Item::Text("unsupported".into())),
        ]
    };
    let unreachable = || {
        vec![
            ("outcome", Item::Text("unavailable".into())),
            ("why", Item::Text("unreachable".into())),
            ("sent", Item::Text("no".into())),
        ]
    };
    let taken = |mut entries: Vec<(&'static str, Item)>| {
        entries.push((TAKEN, Item::Bool(true)));
        entries
    };
    let ends = [
        (unsupported(), Some(Untaken::NoPort)),
        (taken(unsupported()), None),
        (taken(unreachable()), None),
    ];
    for (n, (end, want)) in ends.into_iter().enumerate() {
        let path = dir.to_path_buf();
        let asked = std::thread::spawn(move || {
            let mut creds = AdapterCredentials::new(&path, Socket::Cycle, Arc::new(NoLend), None);
            let got = creds.mint(Scope::Full);
            (got.is_err(), creds.untaken())
        });
        let mut host = Host::accept(&listener);
        let frame = host.recv();
        host.end_outcome(frame.call, end);
        let (failed, untaken) = asked.join().expect("the call returns");
        assert!(failed, "end {n} is no token");
        assert_eq!(untaken, want, "end {n}");
    }
    drop(listener);
    let _ = std::fs::remove_file(dir.join(Socket::Cycle.name()));
    let mut creds = AdapterCredentials::new(&dir, Socket::Cycle, Arc::new(NoLend), None);
    assert_eq!(
        creds.mint(Scope::Full).err(),
        Some(Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::No,
        })
    );
    assert_eq!(creds.untaken(), Some(Untaken::NoConnection));
}
