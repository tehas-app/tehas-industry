//! The laws of an answer longer than one frame of a call (10.2): the caller
//! says with each call the longest `end` it takes, the host answers up to
//! that and up to its socket's own bound, and past either the call is cut
//! while the connection stays. An end that says nothing of it, on either
//! side, keeps the frame's bound: the two ends may be of two releases.

use std::io::{Read, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tehas_adapter_api::caller::{read_end, too_long, Connection, End};
use tehas_adapter_api::frame::{self, Body, Connection as Direction, Frame, Item, Kind};
use tehas_adapter_api::lend::Desk;
use tehas_adapter_api::serve::{self, Served};
use tehas_adapter_api::site::AdapterSite;
use tehas_adapter_api::sockets::{self, Port, Serve, Socket};
use tehas_adapter_api::typed::encode;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::*;

const C: Caller = Caller::new("test.long");

/// The longest answer the wide sockets give, written here a second time.
const LONGEST: i64 = 16 << 20;

/// The three sockets whose callers read whole lists.
const WIDE: [Socket; 3] = [Socket::Dispatch, Socket::Cycle, Socket::Console];

/// A folder of a law's own, gone with it.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder() -> Folder {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "la-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
        .create(&dir)
        .expect("the laws may make a temporary directory");
    Folder(dir)
}

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

/// A world whose ticket 7 has one comment, edited `edits` times with a text
/// of 200,000 bytes, and the comment's id.
fn edited(edits: usize) -> (World, CommentId) {
    let w = World::same_item().ticket(7, |t| t.title("seven"));
    let note = w.add_comment(7, "alice", "first").expect("the ticket");
    for n in 0..edits {
        w.edit_comment_elsewhere(&note, &format!("{n}{}", "x".repeat(200_000)), "alice");
    }
    (w, note)
}

/// The fake of `w` on the five sockets, in a folder that stands as long.
fn served(w: &World) -> (Served, Folder) {
    let dir = folder();
    let served = Served::start(&dir.0, Arc::new(FakeSite::new(w))).expect("it binds");
    (served, dir)
}

fn site(dir: &std::path::Path, socket: impl Into<Serve>) -> AdapterSite {
    AdapterSite::connect(dir, socket, Ok(None)).expect("the site connects")
}

/// A caller that writes its frames itself, so that a call carries the words
/// the law gives it and no other: a caller of another release.
struct Raw {
    stream: UnixStream,
    out: Direction,
    calls: frame::Calls,
    next: u64,
}

impl Raw {
    fn over(stream: UnixStream) -> Raw {
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("a read timeout");
        Raw {
            stream,
            out: Direction::new(),
            calls: frame::Calls::new(),
            next: 0,
        }
    }

    fn to(dir: &std::path::Path, name: &str) -> Raw {
        Raw::over(UnixStream::connect(dir.join(name)).expect("the laws may connect"))
    }

    /// One call that goes out, and its id.
    fn send(&mut self, port: &str, method: &str, words: Vec<(&str, Item)>) -> u64 {
        let mut body = vec![
            ("port".to_string(), Item::Text(port.to_string())),
            ("method".to_string(), Item::Text(method.to_string())),
        ];
        body.extend(words.into_iter().map(|(k, v)| (k.to_string(), v)));
        let sent = Frame {
            v: frame::PROTOCOL_V,
            seq: self.out.next_seq(),
            call: self.next,
            kind: Kind::Call,
            body: Body::map(body),
        };
        self.next += 1;
        self.out.take(&sent, &mut self.calls).expect("the profile");
        self.calls.close(sent.call);
        self.stream
            .write_all(&frame::encode(&sent))
            .expect("the call goes out");
        sent.call
    }

    /// One call and its `end`, with the bytes of that `end`'s frame. The
    /// frame is read whatever its length, by the reader of a body.
    fn ask(&mut self, port: &str, method: &str, words: Vec<(&str, Item)>) -> (End, usize) {
        let call = self.send(port, method, words);
        let mut head = [0u8; 4];
        self.stream.read_exact(&mut head).expect("the host answers");
        let mut bytes = vec![0u8; u32::from_be_bytes(head) as usize];
        self.stream.read_exact(&mut bytes).expect("a whole frame");
        let (whole, _) = Body::read(&bytes, 0, 0).expect("one map");
        assert_eq!(whole.text("kind"), Some("end"), "a call ends with its end");
        assert_eq!(whole.int("call"), i64::try_from(call).ok());
        let end = whole.get("body").expect("a frame has a body");
        (read_end(&Body::item(end)), bytes.len())
    }

    /// A tickets handle's number.
    fn tickets(&mut self) -> i64 {
        self.open("tickets")
    }

    /// The number of a handle on `port`.
    fn open(&mut self, port: &str) -> i64 {
        let by = encode(&full()).expect("an actor crosses");
        let who = Item::Text(C.as_str().to_string());
        match self.ask(port, "open", vec![("by", by), ("caller", who)]).0 {
            End::Answer(Item::Int(n)) => n,
            other => panic!("the open answers a number: {other:?}"),
        }
    }

    /// The comment's edits, asked with `most` as the law gives it.
    fn edits(&mut self, handle: i64, note: &CommentId, most: Option<Item>) -> (End, usize) {
        let args = encode(&(note, ALL_MAX)).expect("the arguments cross");
        let mut words = vec![("handle", Item::Int(handle)), ("args", args)];
        words.extend(most.map(|n| ("most", n)));
        self.ask("tickets", "note-edits", words)
    }
}

fn cut() -> End {
    End::Outcome(Outcome::Unread(Unread::Cut), None)
}

/// An older caller at a newer host: its call names no longest answer, so an
/// answer past the frame's bound is cut, and never a line it must close.
#[test]
fn a_call_that_names_no_longest_answer_is_cut_past_one_frame() {
    let (w, note) = edited(6);
    let (served, _folder) = served(&w);
    for socket in WIDE {
        let mut raw = Raw::to(served.dir(), socket.name());
        let handle = raw.tickets();
        assert_eq!(raw.edits(handle, &note, None).0, cut(), "{}", socket.name());
        raw.tickets();
    }
}

/// A newer caller at an older host: the host passes over the word it does
/// not know and cuts, and the caller reads that cut with its connection
/// whole.
#[test]
fn a_host_that_passes_over_the_longest_answer_cuts_and_the_connection_stays() {
    let dir = folder();
    let listener = UnixListener::bind(dir.0.join(Socket::Dispatch.name())).expect("it binds");
    let host = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("the caller connects");
        let mut said = Vec::new();
        for seq in 0..2 {
            let mut head = [0u8; 4];
            stream.read_exact(&mut head).expect("a call");
            let mut bytes = head.to_vec();
            bytes.resize(4 + u32::from_be_bytes(head) as usize, 0);
            stream.read_exact(&mut bytes[4..]).expect("a whole call");
            let call = frame::decode(&bytes).expect("one frame");
            said.push(call.body.int("most"));
            let words = [("outcome", "unread"), ("why", "cut")];
            let end = Frame {
                v: frame::PROTOCOL_V,
                seq,
                call: call.call,
                kind: Kind::End,
                body: Body::map(
                    words
                        .map(|(k, v)| (k.to_string(), Item::Text(v.to_string())))
                        .to_vec(),
                ),
            };
            stream.write_all(&frame::encode(&end)).expect("the end");
        }
        said
    });
    let mut conn = Connection::connect(&dir.0, Socket::Dispatch).expect("it connects");
    for _ in 0..2 {
        let got = conn.call(Port::Tickets, "list", Vec::new(), None, None, &mut |_| None);
        assert_eq!(got, Ok(cut()));
        assert!(!conn.is_broken(), "a cut answer leaves the connection");
    }
    let said = host.join().expect("the host ends");
    assert_eq!(said, [Some(LONGEST); 2], "each call names what it takes");
}

/// Both ends of this release: an answer past one frame arrives whole on the
/// sockets whose callers read whole lists, and the connection goes on.
#[test]
fn an_answer_past_one_frame_arrives_whole_on_the_wide_sockets() {
    let (w, note) = edited(12);
    let (served, _folder) = served(&w);
    let own = FakeSite::new(&w)
        .tickets(&full(), C)
        .unwrap()
        .note_edits(&note, ALL_MAX);
    assert!(own.is_ok(), "the site itself answers");
    for socket in WIDE {
        let site = site(served.dir(), socket);
        let mut h = site.tickets(&full(), C).expect("a handle");
        for _ in 0..2 {
            assert_eq!(h.note_edits(&note, ALL_MAX), own, "{}", socket.name());
        }
    }
}

/// The host answers up to what the call names and never past it, whatever
/// its socket allows.
#[test]
fn the_host_answers_up_to_what_the_call_names() {
    let (w, note) = edited(12);
    let (served, _folder) = served(&w);
    let mut raw = Raw::to(served.dir(), Socket::Dispatch.name());
    let handle = raw.tickets();
    let (whole, long) = raw.edits(handle, &note, Some(Item::Int(LONGEST)));
    assert!(matches!(whole, End::Answer(_)), "it fits, so it is whole");
    assert!(long > frame::MAX_FRAME, "{long} bytes are past one frame");
    // The call's number and the frame's take a byte or two more later on:
    // the bound is met with room for the longest they can be.
    let near = i64::try_from(long).unwrap();
    assert_eq!(
        raw.edits(handle, &note, Some(Item::Int(near - 64))).0,
        cut()
    );
    let (whole, _) = raw.edits(handle, &note, Some(Item::Int(near + 64)));
    assert!(matches!(whole, End::Answer(_)));
}

/// Past the socket's own bound the answer is cut, whatever the call names,
/// and the call after it is answered.
#[test]
fn an_answer_past_the_longest_is_cut_and_the_connection_stays() {
    let (w, note) = edited(90);
    let (served, _folder) = served(&w);
    let mut raw = Raw::to(served.dir(), Socket::Dispatch.name());
    let handle = raw.tickets();
    let asked = Some(Item::Int(i64::MAX));
    assert_eq!(raw.edits(handle, &note, asked).0, cut());
    raw.tickets();
    let site = site(served.dir(), Socket::Dispatch);
    let mut h = site.tickets(&full(), C).expect("a handle");
    let got = h.note_edits(&note, ALL_MAX);
    assert_eq!(got, Err(Outcome::Unread(Unread::Cut)));
    // The caller can say how long it was, until its next call.
    let long = too_long().expect("the host says how long it was");
    assert_eq!(long.most, u64::try_from(LONGEST).unwrap());
    assert!(long.bytes > 90 * 200_000 && long.bytes < 90 * 201_000);
    let seven = std::num::NonZeroU64::new(7).unwrap();
    assert!(h.what_is(seven).is_ok(), "the connection stays");
    assert_eq!(too_long(), None, "a call that was not cut says nothing");
}

/// A caller that asks and never reads keeps no other from its long answer:
/// what is held back is the building alone, and its bytes stand.
#[test]
fn a_caller_that_does_not_read_holds_no_other_back() {
    let (w, note) = edited(40);
    let (served, _folder) = served(&w);
    let mut slow = Raw::to(served.dir(), Socket::Cycle.name());
    let handle = slow.tickets();
    let args = encode(&(note.clone(), ALL_MAX)).expect("the arguments cross");
    let words = vec![
        ("handle", Item::Int(handle)),
        ("args", args),
        ("most", Item::Int(LONGEST)),
    ];
    slow.send("tickets", "note-edits", words);
    // The first byte of its answer is there; it takes no more.
    slow.stream
        .read_exact(&mut [0u8; 1])
        .expect("it is answered");
    let site = site(served.dir(), Socket::Console);
    let mut h = site.tickets(&full(), C).expect("a handle");
    let got = h.note_edits(&note, ALL_MAX).expect("it is answered whole");
    assert!(got.items().len() >= 40);
    drop(slow);
}

/// The MCP server's socket, the plugin gate's and the agent's keep the
/// frame's bound, though a call on them names a longer one.
#[test]
fn the_other_sockets_keep_the_bound_of_one_frame() {
    let (w, note) = edited(6);
    let (served, _folder) = served(&w);
    let dir = folder();
    let agent = sockets::bind_agent(&dir.0).expect("the socket binds");
    let fake = FakeSite::new(&w);
    std::thread::spawn(move || {
        let (stream, _) = agent.accept().expect("the caller connects");
        serve::answer_agent(stream, &fake, &Desk::new(Duration::from_secs(5)));
    });
    let mut mcp = Raw::to(served.dir(), Socket::Mcp.name());
    let handle = mcp.tickets();
    let asked = Some(Item::Int(LONGEST));
    assert_eq!(mcp.edits(handle, &note, asked.clone()).0, cut());
    // The gate asks for accounts alone: one whose login is long, which its
    // answer names more than once.
    let login = "x".repeat(frame::MAX_FRAME * 2 / 3);
    let w = World::same_item().with_account(&login, AccountKind::Person, Standing::Write);
    let (served, _folder) = self::served(&w);
    for (name, whole) in [
        (Socket::PluginGate.name(), false),
        (Socket::Console.name(), true),
    ] {
        let mut raw = Raw::to(served.dir(), name);
        let handle = raw.open("identity");
        let args = encode(&(Login::new(&login),)).expect("the argument crosses");
        let words = vec![
            ("handle", Item::Int(handle)),
            ("args", args),
            ("most", Item::Int(LONGEST)),
        ];
        let got = raw.ask("identity", "account-by-login", words).0;
        assert_eq!(matches!(got, End::Answer(_)), whole, "{name}");
        assert_eq!(got == cut(), !whole, "{name}");
    }
    // A frame on the agent's socket carries a scope word of the agent's.
    let mut agent = Raw::to(&dir.0, Serve::Agent.name());
    let word = || ("scope", Item::Text("agent".to_string()));
    let by = encode(&Actor::Ours(Scope::Agent)).expect("an actor crosses");
    let who = Item::Text(C.as_str().to_string());
    let opened = agent.ask("tickets", "open", vec![("by", by), ("caller", who), word()]);
    let End::Answer(handle) = opened.0 else {
        panic!("the agent opens its tickets: {opened:?}");
    };
    let args = encode(&(&note, ALL_MAX)).expect("the arguments cross");
    let words = vec![
        ("handle", handle),
        ("args", args),
        word(),
        ("most", Item::Int(LONGEST)),
    ];
    assert_eq!(agent.ask("tickets", "note-edits", words).0, cut());
}

/// A longest answer that is no count of bytes refuses the call.
#[test]
fn a_longest_answer_that_does_not_read_is_refused() {
    let (w, note) = edited(1);
    let (served, _folder) = served(&w);
    let mut raw = Raw::to(served.dir(), Socket::Dispatch.name());
    let handle = raw.tickets();
    for bad in [
        Item::Int(0),
        Item::Int(-1),
        Item::Null,
        Item::Text("16".into()),
    ] {
        assert_eq!(
            raw.edits(handle, &note, Some(bad.clone())).0,
            End::Outcome(Outcome::Refused(Refusal::Invalid), None),
            "{bad:?}"
        );
    }
    assert!(matches!(raw.edits(handle, &note, None).0, End::Answer(_)));
}

/// Only an `end` may be longer than one frame, and only up to what the call
/// named: any other frame past the bound breaks the connection.
#[test]
fn no_other_frame_is_longer_than_one_frame() {
    let mib = frame::MAX_FRAME;
    let longest = usize::try_from(LONGEST).unwrap();
    for (socket, kind, text, whole) in [
        (Socket::Dispatch, Kind::End, 2 * mib, true),
        (Socket::Dispatch, Kind::End, longest, false),
        (Socket::Dispatch, Kind::Callback, 2 * mib, false),
        (Socket::Mcp, Kind::End, mib, false),
        (Socket::PluginGate, Kind::End, mib, false),
    ] {
        let dir = folder();
        let listener = UnixListener::bind(dir.0.join(socket.name())).expect("it binds");
        let long = Item::Text("x".repeat(text));
        let sent = frame::encode(&Frame {
            v: frame::PROTOCOL_V,
            seq: 0,
            call: 0,
            kind,
            body: Body::map(vec![("ok".to_string(), long.clone())]),
        });
        let host = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("the caller connects");
            let mut head = [0u8; 4];
            stream.read_exact(&mut head).expect("a call");
            let mut call = vec![0u8; u32::from_be_bytes(head) as usize];
            stream.read_exact(&mut call).expect("a whole call");
            // A caller that refuses the length closes before the end of it.
            let _ = stream.write_all(&sent);
        });
        let mut conn = Connection::connect(&dir.0, socket).expect("it connects");
        let got = conn.call(Port::Identity, "me", Vec::new(), None, None, &mut |_| None);
        let name = socket.name();
        if whole {
            assert!(got == Ok(End::Answer(long)), "{name}: the end is whole");
        } else {
            let broken = Err(Outcome::Unavailable {
                why: Passing::Broken,
                sent: Sent::Maybe,
            });
            assert!(got == broken, "{name}: the {} breaks it", kind.name());
        }
        assert_eq!(conn.is_broken(), !whole, "{name}");
        drop(conn);
        host.join().expect("the host ends");
    }
}
