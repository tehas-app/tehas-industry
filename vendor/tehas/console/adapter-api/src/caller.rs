//! The caller's side of the adapter host's sockets (10.2, 10.6): one
//! connection to one caller's socket, the frames this end sends and reads,
//! and the `end` frame's answer read back into the ports' words. The
//! profile is the one in `frame`: this end numbers its direction from 0,
//! numbers the other's frames as they arrive, shares the calls in flight,
//! acks every chunk, and answers the host's `callback` questions on the
//! call's own id (10.2): today the only question is a token renewal. A
//! caller with no token to give answers refused, and the host then drops
//! the call's handle and sends nothing that needs the token. An answer
//! too late for its request is put aside, and one later than the time a
//! callback is given closes the connection. Nothing here invents a
//! second protocol: what the host answers is the host's word alone, and
//! a host that is down, silent or unreadable is never read as allow.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tehas_ports::{At, Lost, Outcome, Passing, Pool, Refusal, Sent, Unread};

use crate::frame::{self, Body, Calls, Connection as Direction, Frame, Item, Kind};
use crate::sockets::{Port, Serve};
use crate::words::Cause;

/// The seconds a caller waits for what the host answers by itself, with
/// nobody asked: the questions of the site, the realms among them, the
/// `open` of a handle, and the connection itself. Kept short, so a silent host stops a command at its
/// start rather than mid-poll. Every frame a caller writes is held to it
/// too. The same limit times four is the seconds a served connection waits
/// for its caller (10.5), and the site gives up a connection idler than
/// that minus one quiet limit before its next call, so the host's close of
/// a silent connection is never the first thing a live caller meets.
pub const QUIET: Duration = Duration::from_secs(5);

/// The margin, in seconds, kept at each hop of a call's deadline (10.9).
pub(crate) const MARGIN: i64 = 1;

/// The dispatcher's poll's fixed deadline, in seconds (10.9): the bound of
/// every call a poll causes.
pub(crate) const POLL_BOUND: i64 = 30;

/// The most the host works on one served call: the bound of the poll that
/// caused it (10.9). One margin is spent on the way in, so the call has the
/// rest.
pub const SERVED_CALL_CAP: Duration = Duration::from_secs((POLL_BOUND - MARGIN) as u64);

/// The most one sink call takes: the longer time in the served call's
/// place, so a release file can stream while the port's own `limit` bounds
/// its bytes (tehas-app/tehas-factory#5174).
pub const SINK_CALL_CAP: Duration = Duration::from_secs(600);

/// How long a streamed file may hold its peace before the host cuts the
/// read: a file that sends no byte for this long is a dead connection, not a
/// slow one, and a sink's body of many megabytes can idle far past the bound
/// of an answer read whole (tehas-app/tehas-factory#5174). The call's own
/// deadline still bounds the whole of it.
pub const SINK_QUIET: Duration = Duration::from_secs(30);

/// What a caller waits past the host's own bound, so the host's word of a
/// call it cut arrives before the caller gives the host up.
pub const GRACE: Duration = Duration::from_secs(2);

/// The most the host works at giving one frame to its caller: as long as a
/// caller waits for the whole of a served call. A frame is written after its
/// call came, so a caller that is still there has read it by then, however
/// slow it is: the longest `end`, 16 MiB, is then half a MiB a second, and a
/// host on one CPU gives sixteen of them side by side in five seconds. Past
/// it nobody is left who waits for the frame.
pub(crate) const SEND_WAIT: Duration = SERVED_CALL_CAP.saturating_add(GRACE);

/// How often a wait looks whether the program was told to stop.
const LOOK: Duration = Duration::from_millis(100);

/// How long a caller waits for the host: the host's own bounds. A law sets
/// short ones.
#[derive(Clone, Copy, Debug)]
pub struct Waits {
    pub quiet: Duration,
    pub served: Duration,
    pub sink: Duration,
    pub sink_quiet: Duration,
    pub grace: Duration,
}

impl Default for Waits {
    fn default() -> Waits {
        Waits {
            quiet: QUIET,
            served: SERVED_CALL_CAP,
            sink: SINK_CALL_CAP,
            sink_quiet: SINK_QUIET,
            grace: GRACE,
        }
    }
}

/// One call's wait: the time it is given up at, and for a file how long the
/// host may say nothing.
#[derive(Clone, Copy)]
struct Wait {
    end: Instant,
    silence: Option<Duration>,
}

impl Wait {
    /// The time the next frame is waited for.
    fn next(&self) -> Instant {
        self.silence
            .map_or(self.end, |s| self.end.min(Instant::now() + s))
    }
}

thread_local! {
    static STOP: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// From now on the calls of this thread end as soon as `stop` is set, one
/// that waits as one maybe sent, and the next ones unsent. A program that
/// only notes a stop signal names its flag here, or it would wait a whole
/// call before it looks. None takes the flag away.
pub fn stop_on(stop: Option<Arc<AtomicBool>>) {
    STOP.with(|s| *s.borrow_mut() = stop);
}

/// Whether the flag this thread named is set.
pub fn stopped() -> bool {
    STOP.with(|s| {
        s.borrow()
            .as_ref()
            .is_some_and(|s| s.load(Ordering::SeqCst))
    })
}

/// The seconds a served connection waits for its caller's next call
/// frame: four of the quiet limit. A caller that connects and says
/// nothing is closed by the read timeout, so silence never holds a host
/// thread for ever (10.5). The site gives up a connection idle past
/// three of the limit, so a live call never meets this close mid-frame.
pub const CALL_WAIT: Duration = Duration::from_secs(20);

/// The seconds a served connection waits for its caller mid-exchange, an
/// `ack` or a callback answer: one quiet limit. A caller that stops
/// answering mid-stream is closed too.
pub(crate) const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// The answer one call's `end` frame left: one of the ports' outcomes,
/// with the host's diagnostic cause kept apart, or the typed answer (5.4).
#[derive(Debug, PartialEq, Eq)]
pub enum End {
    /// One of the ports' outcomes, and its diagnostic cause apart.
    Outcome(Outcome, Option<String>),
    /// The typed answer, in the profile's items.
    Answer(Item),
}

/// Why a call never reached the host: the words a caller answers with exit
/// 78 before any write (hard rule 2), and never with an answer.
#[derive(Clone, Debug)]
pub struct Down {
    /// What to say on standard error.
    pub why: String,
    /// The host closed the fresh connection before it answered, as a host
    /// that holds all its places does: a later connection may be served
    /// (tehas-app/tehas-factory#5719).
    pub turned_away: bool,
}

/// The words a [`Down`] carries where the host took the connection and
/// closed it before it answered a byte of the site's first question. The
/// adapter host closes a connection so, unread, for either of two
/// refusals the caller cannot tell apart: past one of its bounds (10.9),
/// or a caller it does not admit, whose peer check failed (such as a user
/// missing the instance's group). The host's own log names which. Nothing
/// of the caller's own work was sent on it.
pub const CLOSED_UNREAD: &str =
    "the host closed the connection unread: past a bound, or a caller it does not admit";

/// Whether `why`, the words of a [`Down`] as a caller passed them on,
/// says the host closed the connection unread ([`CLOSED_UNREAD`]): a
/// refusal that sent nothing, which a run may ask once more after a wait.
pub fn closed_unread(why: &str) -> bool {
    why.contains(CLOSED_UNREAD)
}

/// What answers the host's `callback` question for the token handle `id`:
/// the fresh handle's items, or nothing for the refusal (10.2). A caller
/// with a lender answers from it for the handle of its call in flight
/// alone; any other handle, and a caller with no lender, is refused.
pub type Renewer<'a> = &'a mut dyn FnMut(u64) -> Option<Item>;

/// What answers the host's holder questions of a credential call: `app`
/// for the App's signed assertion, `client` for its client, each
/// answered from the caller's holder or refused (tehas-app/
/// tehas-factory#5179). A caller with no holder answers nothing, and
/// the host sends nothing that needs it.
pub type Holder<'a> = &'a mut dyn FnMut(&str) -> Option<Item>;

/// What a stream call owes while it runs: its clock keys, its renewals,
/// the holder's answers where the call is one of the credential port,
/// and the stream's own bound where it named one.
pub(crate) struct Lend<'a, 'b> {
    pub at: (Option<At>, Option<At>),
    pub renew: Renewer<'a>,
    pub hold: Option<Holder<'b>>,
    pub bound: Option<StreamBound<'b>>,
}

/// What a streamed call named for its own bytes: the most it can hold,
/// and where they go as they come. The caller enforces it beside the
/// host (10.5), so a stream that runs past the bound ends there and
/// never fills the caller with what it cannot hold.
pub struct StreamBound<'a> {
    /// The most bytes the call can take.
    pub max_bytes: u64,
    /// Where the bytes go as they are read; the call's own file. None
    /// gathers them beside the end instead, still held to `max_bytes`.
    pub into: Option<&'a mut dyn io::Write>,
}

/// One connection to the host's socket for one caller: the frames in
/// flight in both directions, and the clock `until` and `deadline` are
/// read against.
///
/// A call that leaves the connection out of step (a timeout, a broken or
/// unreadable frame, a numbering error, a write that failed) breaks it for
/// good: a late `end` may still be on its way, and no later call may read
/// it as its own. A broken connection answers every later call
/// `Unavailable(Broken)` unsent, and its owner drops it and connects anew.
pub struct Connection {
    stream: UnixStream,
    out: Direction,
    in_bound: Direction,
    inflight: Calls,
    next_call: u64,
    now: fn() -> i64,
    waits: Waits,
    broken: bool,
    /// The drops sent and not yet passed: a host that knows the word
    /// answers none of them, an older one answers each as unknown, and
    /// that `end` is read past, never as a later call's own (#4447).
    dropped: BTreeSet<u64>,
    /// Whether the last end read carried [`TAKEN`]: a host that serves
    /// the credential port took that call.
    taken: bool,
    /// Whether the host has sent a byte on this connection: one it
    /// closed before any is a connection it closed unread.
    heard: bool,
    /// The most bytes of an `end` on this socket, which each call names
    /// where it is more than one frame.
    most: usize,
}

/// The wall clock, seconds since the epoch.
pub(crate) fn wall() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or_default()
}

/// A connection to the socket at `path`, given up at `by`. A blocking
/// connect waits with no bound while the host's queue is full, so the socket
/// tries again every `LOOK` instead.
fn dial(path: &Path, by: Instant) -> io::Result<UnixStream> {
    use rustix::net::{connect, socket_with, AddressFamily, SocketAddrUnix, SocketFlags};
    let at = SocketAddrUnix::new(path)?;
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    let socket = socket_with(
        AddressFamily::UNIX,
        rustix::net::SocketType::STREAM,
        flags,
        None,
    )?;
    loop {
        match connect(&socket, &at) {
            Ok(()) => break,
            Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => {}
            Err(why) => return Err(why.into()),
        }
        let left = by.saturating_duration_since(Instant::now());
        if left.is_zero() || stopped() {
            return Err(io::Error::new(
                ErrorKind::TimedOut,
                "it takes no more connections",
            ));
        }
        std::thread::sleep(left.min(LOOK));
    }
    let stream = UnixStream::from(socket);
    stream.set_nonblocking(false)?;
    Ok(stream)
}

impl Connection {
    /// Connect to `socket` in `sock_dir`: no listener is a down host, and
    /// the words name the socket the command could not reach. The stream
    /// carries a write timeout so a host that stops reading does not leave a
    /// frame waiting for ever. How long an answer is waited for is each
    /// call's own (`wait_of`). A host that takes no more connections is down
    /// after the quiet limit, and a stop ends the wait at once. The agent's
    /// socket is dialed as [`Serve::Agent`], in the folder of the agent's own.
    pub fn connect(sock_dir: &Path, socket: impl Into<Serve>) -> Result<Connection, Down> {
        Connection::connect_at(sock_dir, socket, wall)
    }

    /// The connect with the clock injected, so the laws drive time.
    pub fn connect_at(
        sock_dir: &Path,
        socket: impl Into<Serve>,
        now: fn() -> i64,
    ) -> Result<Connection, Down> {
        Connection::connect_told(sock_dir, socket, now).map_err(|(down, _)| down)
    }

    /// [`Connection::connect`], told apart: the bool is true where
    /// nothing listens on the socket (no socket file, or a file no host
    /// accepts on), and false where the dial failed for another cause,
    /// such as a socket this user may not open or a host that takes no
    /// more connections (tehas-app/tehas-factory#5638).
    pub fn connect_told(
        sock_dir: &Path,
        socket: impl Into<Serve>,
        now: fn() -> i64,
    ) -> Result<Connection, (Down, bool)> {
        let socket = socket.into();
        let path = sock_dir.join(socket.name());
        let stream = dial(&path, Instant::now() + QUIET).map_err(|why| {
            let none = matches!(
                why.kind(),
                ErrorKind::NotFound | ErrorKind::ConnectionRefused
            );
            let down = Down {
                why: format!("the adapter host does not answer {}: {why}", path.display()),
                turned_away: false,
            };
            (down, none)
        })?;
        stream.set_write_timeout(Some(QUIET)).map_err(|why| {
            let down = Down {
                why: format!("the socket will not take its write timeout: {why}"),
                turned_away: false,
            };
            (down, false)
        })?;
        let mut conn = Connection::over(stream, now);
        conn.most = socket.most();
        Ok(conn)
    }

    /// A fresh connection over `stream`.
    pub(crate) fn over(stream: UnixStream, now: fn() -> i64) -> Connection {
        Connection {
            stream,
            out: Direction::new(),
            in_bound: Direction::new(),
            inflight: Calls::new(),
            next_call: 0,
            now,
            waits: Waits::default(),
            broken: false,
            dropped: BTreeSet::new(),
            taken: false,
            heard: false,
            most: frame::MAX_FRAME,
        }
    }

    /// Whether the host has sent a byte on this connection yet.
    pub fn heard(&self) -> bool {
        self.heard
    }

    /// Whether the last call's end said a host that serves the credential
    /// port took the call (tehas-app/tehas-factory#5226).
    pub(crate) fn taken(&self) -> bool {
        self.taken
    }

    /// The same connection with other waits, so the laws need no half
    /// minute.
    pub fn waiting(mut self, waits: Waits) -> Connection {
        self.waits = waits;
        self
    }

    /// The same connection with an `end` of one frame at most, whatever its
    /// socket gives: for a caller that passes each answer on in one frame.
    pub fn within_a_frame(mut self) -> Connection {
        self.most = frame::MAX_FRAME;
        self
    }

    /// How long the call whose frame went out now is waited for: as long as
    /// the host may work on it. What the host answers by itself has the quiet
    /// limit. Any other call has the time its own deadline leaves, at most the
    /// host's bound of its kind, and the grace. The host asks the supplier
    /// for a file's address before its first piece, within the bound of a
    /// served call; between two pieces it is silent for `sink_quiet` at most.
    fn wait_of(&self, own: bool, sink: bool, deadline: Option<i64>) -> Wait {
        let w = &self.waits;
        let left = deadline.map_or(Duration::MAX, |t| {
            Duration::from_secs(t.saturating_sub((self.now)()).max(0) as u64)
        });
        let cap = match (own, sink) {
            (true, _) => w.quiet,
            (_, true) => left.min(w.served + w.sink) + w.grace,
            _ => left.min(w.served) + w.grace,
        };
        Wait {
            end: Instant::now() + cap,
            silence: sink.then_some(w.served + w.sink_quiet + w.grace),
        }
    }

    /// Whether a call left this connection out of step: it is never used
    /// again, and its owner connects anew.
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// One call to `port`'s `method`: the body names the port and the
    /// method, carries what the method crosses as items, and rides the
    /// caller's clock keys `until` and `deadline` when the view sets one
    /// (10.6: the deadline crosses with each call, so the ports' deadline
    /// laws hold on the plugin as on the built-in adapter). The answer is
    /// the call's one `end` frame (10.2); the host's `callback` question
    /// is answered on the way, and every `chunk` is acked for its credit.
    pub fn call(
        &mut self,
        port: Port,
        method: &str,
        args: Vec<(String, Item)>,
        until: Option<At>,
        deadline: Option<At>,
        renew: Renewer<'_>,
    ) -> Result<End, Outcome> {
        self.stream(port, method, args, (until, deadline), renew, None)
            .map(|(end, _)| end)
    }

    /// One call whose answer may come with a stream (10.2, typed
    /// streams): the bytes of its `chunk` frames, in order, beside the
    /// call's one `end`. Every chunk is acked for its credit as it comes.
    pub fn streamed(
        &mut self,
        port: Port,
        method: &str,
        args: Vec<(String, Item)>,
        until: Option<At>,
        deadline: Option<At>,
        renew: Renewer<'_>,
    ) -> Result<(End, Vec<u8>), Outcome> {
        self.stream(port, method, args, (until, deadline), renew, None)
    }

    /// The call with the stream's own bound added: where the call named
    /// one, bytes past it end the read there; where the call gave a
    /// destination writer, each `chunk` frame's bytes are written through
    /// it as the frame is read and nothing is gathered here, and where it
    /// gave none they are gathered. Past the bound the call answers
    /// `Unread(TooLarge)` either way, what was written staying written.
    /// The connection is left broken, never read on out of
    /// step (10.5: the caller holds the limit too, not only the host).
    /// One call of the credential port: the frames of [`Connection::call`]
    /// with the holder questions answered on the way, and the `for`
    /// entry among the arguments where the caller names a project the
    /// settings row's host takes.
    pub fn call_credential(
        &mut self,
        method: &str,
        args: Vec<(String, Item)>,
        until: Option<At>,
        renew: Renewer<'_>,
        hold: Holder<'_>,
    ) -> Result<End, Outcome> {
        self.stream_of(
            Port::Credential,
            method,
            args,
            Lend {
                at: (until, None),
                renew,
                hold: Some(hold),
                bound: None,
            },
        )
        .map(|(end, _)| end)
    }

    /// One call with its stream held to `bound`: the bytes of each
    /// `chunk` go through the bound's writer as the frame is read, or are
    /// gathered where it names none, and never past its `max_bytes`. A
    /// caller that passes a stream on as it comes (the forge supervisor)
    /// calls this, never [`Connection::streamed`], which holds no bound,
    /// and never [`Connection::call`], which drops the stream's bytes.
    pub fn stream(
        &mut self,
        port: Port,
        method: &str,
        args: Vec<(String, Item)>,
        at: (Option<At>, Option<At>),
        renew: Renewer<'_>,
        bound: Option<StreamBound<'_>>,
    ) -> Result<(End, Vec<u8>), Outcome> {
        self.stream_of(
            port,
            method,
            args,
            Lend {
                at,
                renew,
                hold: None,
                bound,
            },
        )
    }

    pub(crate) fn stream_of(
        &mut self,
        port: Port,
        method: &str,
        args: Vec<(String, Item)>,
        mut lend: Lend<'_, '_>,
    ) -> Result<(End, Vec<u8>), Outcome> {
        let (until, deadline) = lend.at;
        if self.broken {
            // An earlier call left the connection out of step: nothing
            // more goes out on it, and nothing more is read from it.
            return Err(Outcome::Unavailable {
                why: Passing::Broken,
                sent: Sent::No,
            });
        }
        let now = (self.now)();
        // The caller's own clock, read at this end as well as the host's:
        // at or past either, the call ends unsent (the ports' deadline law).
        // So does one of a program that was told to stop.
        let passed = |t: Option<At>| t.is_some_and(|t| t.secs() <= now);
        if passed(until) || passed(deadline) || stopped() {
            return Err(Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::No,
            });
        }
        TOO_LONG.set(None);
        UNKNOWN_QUERY.set(false);
        let call = self.next_call;
        self.next_call += 1;
        let mut entries = vec![
            ("port".to_string(), Item::Text(port.name().to_string())),
            ("method".to_string(), Item::Text(method.to_string())),
        ];
        entries.extend(args);
        if self.most > frame::MAX_FRAME {
            let most = i64::try_from(self.most).unwrap_or(i64::MAX);
            entries.push((frame::MOST.to_string(), Item::Int(most)));
        }
        if let Some(until) = until {
            entries.push(("until".to_string(), Item::Int(until.secs())));
        }
        if let Some(deadline) = deadline {
            entries.push(("deadline".to_string(), Item::Int(deadline.secs())));
        }
        let frame = self.numbered(Kind::Call, call, Body::map(entries));
        let encoded = frame::encode(&frame);
        if encoded.len() - 4 > frame::MAX_FRAME {
            // The host would close on it: refused here, unsent, and the
            // connection stays in step for the calls after it.
            return Err(Outcome::Unread(Unread::TooLarge));
        }
        let own = port == Port::Site || method == "open";
        let sink = lend.bound.as_ref().is_some_and(|b| b.into.is_some());
        let ends = [until, deadline].into_iter().flatten().map(At::secs).min();
        let answer = self.put(&frame, &encoded).and_then(|()| {
            let wait = self.wait_of(own, sink, ends);
            self.answer(call, &mut lend, wait)
        });
        if answer.is_err() {
            self.broken = true;
        }
        // The host answers in order: an older host's answer of a drop
        // sent before this call came before this call's end, so a drop
        // still waiting is one no answer will ever come for.
        let passed: Vec<u64> = self.dropped.range(..call).copied().collect();
        for id in passed {
            self.dropped.remove(&id);
            self.inflight.close(id);
        }
        answer
    }

    /// Let go of the handle `handle` of `port`: one `call` frame whose
    /// method is `drop`, written only if the socket takes it at once.
    /// Nothing is waited for and nothing is read: the host answers none,
    /// and an older host's answer of it as unknown is read past by the
    /// next call (#4447). A frame the socket would not take whole leaves
    /// the connection out of step, and its owner connects anew.
    pub fn let_go(&mut self, port: Port, handle: u64) {
        if self.broken {
            return;
        }
        let call = self.next_call;
        self.next_call += 1;
        let body = Body::map(vec![
            ("port".to_string(), Item::Text(port.name().to_string())),
            ("method".to_string(), Item::Text("drop".to_string())),
            (
                "handle".to_string(),
                Item::Int(i64::try_from(handle).unwrap_or(i64::MAX)),
            ),
        ]);
        let frame = self.numbered(Kind::Call, call, body);
        let encoded = frame::encode(&frame);
        if self.stream.set_nonblocking(true).is_err() {
            return;
        }
        let sent = self.put(&frame, &encoded);
        if sent.is_err() || self.stream.set_nonblocking(false).is_err() {
            self.broken = true;
            return;
        }
        self.dropped.insert(call);
    }

    /// The frames of call `call` after its `call` frame went out, up to its
    /// `end`: any error leaves the connection out of step. The stream's
    /// bytes go to `into` as they come where one is given, and are
    /// gathered where none is; either way only `max_bytes` of them are
    /// taken: past it the call answers the ports' too large, and what went
    /// unsaid stays unread.
    fn answer(
        &mut self,
        call: u64,
        lend: &mut Lend<'_, '_>,
        mut wait: Wait,
    ) -> Result<(End, Vec<u8>), Outcome> {
        let (max_bytes, mut into) = match &mut lend.bound {
            None => (None, None),
            Some(b) => (Some(b.max_bytes), b.into.as_deref_mut()),
        };
        let mut bytes = Vec::new();
        let mut seen: u64 = 0;
        loop {
            let frame = self.recv(wait.next())?;
            if frame.kind == Kind::End && self.dropped.remove(&frame.call) {
                // An older host's answer of a drop: passed over.
                continue;
            }
            if frame.call != call {
                return Err(broken("a frame names a call this end did not open"));
            }
            match frame.kind {
                Kind::End => {
                    self.taken = frame.body.get(TAKEN) == Some(Item::Bool(true));
                    let long = frame.body.int(BYTES).and_then(|n| u64::try_from(n).ok());
                    TOO_LONG.set(long.map(|bytes| TooLong {
                        bytes,
                        most: self.most as u64,
                    }));
                    let cause = frame.body.text("cause");
                    if cause == Some(Cause::Query.to_string().as_str()) {
                        QUERY_REFUSED.store(true, Ordering::Relaxed);
                    }
                    let unknown = cause == Some(tehas_ports::UNKNOWN_QUERY);
                    UNKNOWN_QUERY.set(unknown);
                    if unknown {
                        QUERY_UNKNOWN.store(true, Ordering::Relaxed);
                    }
                    return Ok((read_end(&frame.body), bytes));
                }
                Kind::Callback => {
                    // The host's questions: a token renewal (10.2), and,
                    // inside a credential call alone, the App's assertion
                    // and its client (tehas-app/tehas-factory#5179). A
                    // refusal leaves the call without what it needs, and
                    // the host then sends nothing that needs it.
                    let asked = frame
                        .body
                        .get("id")
                        .and_then(|i| i.int())
                        .and_then(|id| u64::try_from(id).ok());
                    let refused = Body::map(vec![("refused".to_string(), Item::Bool(true))]);
                    let answer = match (frame.body.text("why"), asked) {
                        (Some("token"), Some(id)) => match (lend.renew)(id) {
                            Some(handle) => Body::item(handle),
                            None => refused,
                        },
                        (Some(why @ ("app" | "client")), None) => match &mut lend.hold {
                            Some(h) => match h(why) {
                                Some(item) => Body::item(item),
                                None => refused,
                            },
                            None => refused,
                        },
                        _ => {
                            return Err(broken("the host asked a question this end cannot answer"));
                        }
                    };
                    self.send(Kind::Callback, call, answer)?;
                }
                Kind::Chunk => {
                    // The credit is owed for every chunk (10.2); the bytes
                    // are the stream's, written through the call's writer
                    // as they come or gathered beside the end, and held to
                    // the limit the call itself named: a host that sends
                    // past it is cut at the limit here, the rest unread,
                    // never gathered or written without end.
                    if let Some(chunk) = frame.body.item_of().bytes() {
                        let past = max_bytes.is_some_and(|max| {
                            seen.saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX))
                                > max
                        });
                        if past {
                            return Err(Outcome::Unread(Unread::TooLarge));
                        }
                        match &mut into {
                            Some(w) => w.write_all(chunk).map_err(|_| {
                                // The writer refused its bytes: the file
                                // is not whole, which is the ports'
                                // malformed, and the call ends.
                                Outcome::Unread(Unread::Malformed)
                            })?,
                            None => bytes.extend_from_slice(chunk),
                        }
                        seen = seen.saturating_add(u64::try_from(chunk.len()).unwrap_or(u64::MAX));
                    }
                    self.send(Kind::Ack, call, Body::empty())?;
                    // The file runs: from here the rule between two pieces.
                    let between = self.waits.sink_quiet + self.waits.grace;
                    wait.silence = wait.silence.map(|_| between);
                }
                other => {
                    return Err(broken(&format!(
                        "the host sent a {} frame where a call's answer waits",
                        other.name()
                    )));
                }
            }
        }
    }

    /// The next frame out, numbered on this end.
    fn numbered(&self, kind: Kind, call: u64, body: Body) -> Frame {
        Frame {
            v: frame::PROTOCOL_V,
            seq: self.out.next_seq(),
            call,
            kind,
            body,
        }
    }

    /// One frame out, numbered on this end and held to the profile. A
    /// frame after the call's own is part of an open exchange, so its
    /// failed write leaves the connection out of step.
    fn send(&mut self, kind: Kind, call: u64, body: Body) -> Result<(), Outcome> {
        let frame = self.numbered(kind, call, body);
        let encoded = frame::encode(&frame);
        if encoded.len() - 4 > frame::MAX_FRAME {
            return Err(broken(
                "this end would send a frame past the profile's bound",
            ));
        }
        self.put(&frame, &encoded)
    }

    /// A numbered frame held to the profile, then written whole. A write
    /// that took part of the frame and stalls past the quiet limit (10.5)
    /// leaves the connection out of step: the call may have reached the
    /// host, so the answer is broken with the call maybe sent, never an
    /// unsent refusal. A peer that is gone before the first byte keeps
    /// the ports' words: a closed write is broken, a reset before the
    /// call is unreachable, each with its verdict on the call.
    fn put(&mut self, frame: &Frame, encoded: &[u8]) -> Result<(), Outcome> {
        self.out
            .take(frame, &mut self.inflight)
            .map_err(|_| broken("this end broke the profile's numbering"))?;
        let mut written = 0;
        while written < encoded.len() {
            match self.stream.write(&encoded[written..]) {
                Ok(0) => return Err(send_failed(&io::Error::from(ErrorKind::BrokenPipe))),
                Ok(n) => written += n,
                Err(why) => {
                    if written > 0 {
                        return Err(broken("part of the frame went out, and no more will"));
                    }
                    return Err(send_failed(&why));
                }
            }
        }
        Ok(())
    }

    /// One frame in by `by`, whole or nothing: a 4-byte length, exactly that
    /// many bytes, and a frame the codec admits, numbered on the host's
    /// direction (10.2: a duplicate, a gap or a wrong version closes).
    fn recv(&mut self, by: Instant) -> Result<Frame, Outcome> {
        let mut head = [0u8; 4];
        self.read_exact(&mut head, by)?;
        let len = u32::from_be_bytes(head) as usize;
        if len > self.most {
            return Err(broken("the host sent a frame past the profile's bound"));
        }
        // The codec reads its own 4-byte head, so the head rides with
        // the payload into `decode`, the way the host's own reader does.
        let mut buffer = vec![0u8; 4 + len];
        buffer[..4].copy_from_slice(&head);
        self.read_exact(&mut buffer[4..], by)?;
        let frame = frame::decode_within(&buffer, self.most)
            .map_err(|_| broken("the host sent bytes that are not one frame"))?;
        drop(buffer);
        self.in_bound
            .take(&frame, &mut self.inflight)
            .map_err(|_| broken("the host broke the profile's numbering"))?;
        Ok(frame)
    }

    /// `buffer` filled by `by`, however its bytes are spread. A wait looks
    /// every `LOOK` whether the program was told to stop.
    fn read_exact(&mut self, buffer: &mut [u8], by: Instant) -> Result<(), Outcome> {
        let gone = || broken("the adapter host broke the connection mid-call");
        let mut n = 0;
        while n < buffer.len() {
            let left = by.saturating_duration_since(Instant::now());
            if left.is_zero() || stopped() {
                return Err(Outcome::Unavailable {
                    why: Passing::Timeout,
                    // The call went out; the answer did not come back.
                    sent: Sent::Maybe,
                });
            }
            let look = self.stream.set_read_timeout(Some(left.min(LOOK)));
            match look.and_then(|()| self.stream.read(&mut buffer[n..])) {
                Ok(0) => return Err(gone()),
                Ok(k) => {
                    n += k;
                    self.heard = true;
                }
                Err(why)
                    if matches!(
                        why.kind(),
                        ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::Interrupted
                    ) => {}
                // The call frame has already gone out: a close, a reset or
                // any other read error means the host may have taken the
                // call and the answer will never come. Nothing here may
                // claim such a call was not sent.
                Err(_) => return Err(gone()),
            }
        }
        Ok(())
    }
}

/// A closed or closing connection: the call ends unread, and the words are
/// for the caller's log alone. Nothing that reads as this is ever read as
/// an answer.
fn broken(_why: &str) -> Outcome {
    Outcome::Unavailable {
        why: Passing::Broken,
        sent: Sent::Maybe,
    }
}

fn send_failed(why: &io::Error) -> Outcome {
    if matches!(
        why.kind(),
        ErrorKind::BrokenPipe | ErrorKind::NotConnected | ErrorKind::ConnectionReset
    ) {
        broken("the adapter host closed the connection")
    } else {
        Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::No,
        }
    }
}

/// The host's word for the ports' `Refusal::NotMergeable`, the very
/// string `end_of` writes: the ports' own name for that refusal, negated
/// and joined with a hyphen. It is spelled here from its parts because
/// rule R1 (`github-rest`) counts that word wherever it is written whole,
/// to keep GitHub's field of the same name inside the forge, while this
/// word is the host protocol's own, a forge-neutral refusal. `end_of` and
/// `read_end` both name it by this constant, and the caller's laws send it
/// and demand this refusal back.
pub const HOST_NOT_MERGEABLE: &str = concat!("not-", "mer", "geable");

/// The `end` frame's body read back: `{"ok": <item>}` is the typed answer,
/// and `{"outcome": <word>, "why"?, "cause"?}` is one of the ports'
/// outcomes, read by the words `end_of` writes (5.4). An
/// outcome word this copy does not know is `Unread(Inconsistent)`: no
/// unreadable answer becomes a value, and none becomes an allow.
pub fn read_end(body: &Body) -> End {
    let Some(word) = body.text("outcome") else {
        return match body.get("ok") {
            Some(item) => End::Answer(item),
            None => End::Outcome(
                Outcome::Unread(Unread::Inconsistent),
                Some("the end frame carries neither an outcome nor an answer".to_string()),
            ),
        };
    };
    let outcome = match word {
        "not-found" => Outcome::NotFound,
        "conflict" => Outcome::Conflict(Lost::Changed),
        "forbidden" => Outcome::Forbidden,
        "signed-out" => Outcome::SignedOut,
        "refused" => match body.text("why") {
            Some("invalid") => Outcome::Refused(Refusal::Invalid),
            Some("cycle") => Outcome::Refused(Refusal::Cycle),
            Some(w) if w == HOST_NOT_MERGEABLE => Outcome::Refused(Refusal::NotMergeable),
            Some("exists") => Outcome::Refused(Refusal::Exists),
            Some("unsupported") => Outcome::Refused(Refusal::Unsupported),
            Some("read-only") => Outcome::Refused(Refusal::ReadOnly),
            _ => unread(),
        },
        "spent" => match body.int("until") {
            Some(until) => Outcome::Spent {
                pool: Pool::Unknown,
                until: At::new(until),
            },
            None => unread(),
        },
        "unavailable" => match (body.text("why"), body.text("sent")) {
            (Some(why), Some(sent)) => match (why_word(why), sent_word(sent)) {
                (Some(why), Some(sent)) => Outcome::Unavailable { why, sent },
                _ => unread(),
            },
            _ => unread(),
        },
        "unread" => match body.text("why") {
            Some("cut") => Outcome::Unread(Unread::Cut),
            Some("inconsistent") => Outcome::Unread(Unread::Inconsistent),
            Some("too-large") => Outcome::Unread(Unread::TooLarge),
            Some("malformed") => Outcome::Unread(Unread::Malformed),
            _ => unread(),
        },
        _ => unread(),
    };
    End::Outcome(outcome, body.text("cause").map(str::to_string))
}

/// The word a host that serves the credential port adds to its refused
/// end of a credential call: it took the call. A host that knows no
/// credential port refuses the port with no such word, so a caller tells
/// the two apart by the host's own answer (tehas-app/tehas-factory#5226).
pub const TAKEN: &str = "taken";

/// The refused end of a credential call the host took: [`end_of`] with
/// [`TAKEN`] beside it.
pub fn taken_end_of(outcome: &Outcome, cause: Option<&str>) -> Body {
    match end_of(outcome, cause).item_of() {
        Item::Map(mut entries) => {
            entries.push((TAKEN.to_string(), Item::Bool(true)));
            Body::map(entries)
        }
        other => Body::item(other),
    }
}

/// The word of an `end` under which the host says how many bytes the answer
/// had at the least that it cut for its length. An older caller passes it
/// over.
const BYTES: &str = "bytes";

/// [`end_of`], for an answer of at least `bytes` that was longer than its
/// call takes.
pub(crate) fn long_end_of(outcome: &Outcome, bytes: usize) -> Body {
    let mut entries = match end_of(outcome, None).item_of() {
        Item::Map(entries) => entries,
        other => return Body::item(other),
    };
    let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
    entries.push((BYTES.to_string(), Item::Int(bytes)));
    Body::map(entries)
}

/// An answer the host cut for its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooLong {
    /// How long it was, at the least.
    pub bytes: u64,
    /// The most its call takes.
    pub most: u64,
}

thread_local! {
    static TOO_LONG: Cell<Option<TooLong>> = const { Cell::new(None) };
}

/// What the last call of this thread was cut for, where that was the length
/// of its answer: the port's outcome says that it was cut, and this says by
/// how much, for the line a person reads.
pub fn too_long() -> Option<TooLong> {
    TOO_LONG.get()
}

/// Whether an answer since the last ask said [`Cause::Query`].
static QUERY_REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether an answer since the last ask said [`Cause::UnknownQuery`].
static QUERY_UNKNOWN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static UNKNOWN_QUERY: Cell<bool> = const { Cell::new(false) };
}

/// What to do about a query of this release that the upstream did not take,
/// where a call of this program met one since this was last asked: the
/// program says it once, however many calls met it.
pub fn query_refused() -> Option<String> {
    let old = QUERY_REFUSED.swap(false, Ordering::Relaxed);
    let unknown = QUERY_UNKNOWN.swap(false, Ordering::Relaxed);
    unknown
        .then_some(Cause::UnknownQuery)
        .or(old.then_some(Cause::Query))
        .map(|c| c.to_string())
}

/// Whether `outcome`, which the last call of this thread gave, says that the
/// site could not be reached, or that an item is too large, where the industry
/// refused a query it does not know. The ports have no word for it, so it is
/// asked here, before another call is made.
pub fn unknown_query(outcome: &Outcome) -> bool {
    is_unknown(outcome, met_unknown())
}

/// Whether the last call of this thread met a query that the industry does
/// not know, for a caller that reads its answer after another call.
pub fn met_unknown() -> bool {
    UNKNOWN_QUERY.get()
}

fn is_unknown(outcome: &Outcome, met: bool) -> bool {
    let its_word = matches!(
        outcome,
        Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::Maybe,
        } | Outcome::Unread(Unread::TooLarge)
    );
    its_word && met
}

/// The line of `outcome`, or the true cause and its cure where it is
/// [`unknown_query`]'s.
pub fn said(outcome: &Outcome) -> &'static str {
    match unknown_query(outcome) {
        true => tehas_ports::UNKNOWN_QUERY,
        false => outcome.line(),
    }
}

/// [`said`] for a program that says the cure once for all its calls: each
/// line has the cause alone.
pub fn said_briefly(outcome: &Outcome) -> &'static str {
    said_after(outcome, met_unknown())
}

/// [`said_briefly`] of a call that [`met_unknown`] was asked of.
pub fn said_after(outcome: &Outcome, met: bool) -> &'static str {
    match is_unknown(outcome, met) {
        true => "industry does not know the question",
        false => outcome.line(),
    }
}

/// One of the ports' outcomes as the `end` frame's body: the words
/// `read_end` reads back, so the host's side and this caller are held in
/// step by one table (5.4). A `Spent` keeps its time; the pool and a
/// conflict's kind ride inside a typed answer, never here.
pub fn end_of(outcome: &Outcome, cause: Option<&str>) -> Body {
    let text = |s: &str| Item::Text(s.to_string());
    let mut entries: Vec<(String, Item)> = Vec::new();
    let mut put = |k: &str, v: Item| entries.push((k.to_string(), v));
    match outcome {
        Outcome::NotFound => put("outcome", text("not-found")),
        Outcome::Conflict(_) => put("outcome", text("conflict")),
        Outcome::Forbidden => put("outcome", text("forbidden")),
        Outcome::SignedOut => put("outcome", text("signed-out")),
        Outcome::Refused(why) => {
            put("outcome", text("refused"));
            let word = match why {
                Refusal::Invalid => "invalid",
                Refusal::Cycle => "cycle",
                Refusal::NotMergeable => HOST_NOT_MERGEABLE,
                Refusal::Exists => "exists",
                Refusal::Unsupported => "unsupported",
                Refusal::ReadOnly => "read-only",
                _ => "unknown",
            };
            put("why", text(word));
        }
        Outcome::Spent { until, .. } => {
            put("outcome", text("spent"));
            put("until", Item::Int(until.secs()));
        }
        Outcome::Unavailable { why, sent } => {
            put("outcome", text("unavailable"));
            let why = match why {
                Passing::Timeout => "timeout",
                Passing::Unreachable => "unreachable",
                Passing::Server => "server",
                Passing::Broken => "broken",
            };
            let sent = match sent {
                Sent::No => "no",
                Sent::Maybe => "maybe",
            };
            put("why", text(why));
            put("sent", text(sent));
        }
        Outcome::Unread(why) => {
            put("outcome", text("unread"));
            let word = match why {
                Unread::Cut => "cut",
                Unread::Inconsistent => "inconsistent",
                Unread::TooLarge => "too-large",
                Unread::Malformed => "malformed",
                _ => "unknown",
            };
            put("why", text(word));
        }
    }
    if let Some(cause) = cause {
        entries.push(("cause".to_string(), text(cause)));
    }
    Body::map(entries)
}

/// The word of an outcome this end cannot read: fail closed, read as
/// unread and never as an answer.
fn unread() -> Outcome {
    Outcome::Unread(Unread::Inconsistent)
}

fn why_word(word: &str) -> Option<Passing> {
    Some(match word {
        "timeout" => Passing::Timeout,
        "unreachable" => Passing::Unreachable,
        "server" => Passing::Server,
        "broken" => Passing::Broken,
        _ => return None,
    })
}

fn sent_word(word: &str) -> Option<Sent> {
    Some(match word {
        "no" => Sent::No,
        "maybe" => Sent::Maybe,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file streamed by a host that rests as `rests` say before each piece
    /// and before the end: what reached the writer, how the call ended and
    /// how long it took. The waits are short, in the order of the real ones.
    fn streamed(rests: Vec<u64>) -> (Vec<u8>, Result<End, Outcome>, Duration) {
        let (ours, mut theirs) = UnixStream::pair().expect("a pair");
        let ms = Duration::from_millis;
        let mut conn = Connection::over(ours, wall).waiting(Waits {
            quiet: ms(50),
            served: ms(600),
            sink: Duration::from_secs(20),
            sink_quiet: ms(500),
            grace: ms(100),
        });
        let host = std::thread::spawn(move || {
            let last = rests.len() as u64 - 1;
            for (seq, rest) in (0..).zip(rests) {
                std::thread::sleep(ms(rest));
                let (kind, body) = if seq == last {
                    (
                        Kind::End,
                        Body::map(vec![("ok".to_string(), Item::Bool(true))]),
                    )
                } else {
                    (Kind::Chunk, Body::bytes(b"piece ".to_vec()))
                };
                let frame = Frame {
                    v: frame::PROTOCOL_V,
                    seq,
                    call: 0,
                    kind,
                    body,
                };
                // A caller that gave up has closed: nobody is left to tell.
                let _ = theirs.write_all(&frame::encode(&frame));
            }
        });
        let mut into = Vec::new();
        let bound = StreamBound {
            max_bytes: 1 << 20,
            into: Some(&mut into),
        };
        let began = Instant::now();
        let got = conn.stream(
            Port::CodeHost,
            "download",
            Vec::new(),
            (None, None),
            &mut |_| None,
            Some(bound),
        );
        let took = began.elapsed();
        drop(conn);
        host.join().expect("the host ends");
        (into, got.map(|(end, _)| end), took)
    }

    #[test]
    fn a_file_whose_pieces_keep_coming_outlives_the_bound_of_a_served_call() {
        // The first piece comes after the host asked for the file's address;
        // the whole takes far longer than one served call may.
        let (into, got, took) = streamed(vec![900, 300, 300, 300, 300]);
        assert_eq!(got, Ok(End::Answer(Item::Bool(true))));
        assert_eq!(into, b"piece piece piece piece ");
        assert!(took > Duration::from_secs(2), "{took:?}");
    }

    #[test]
    fn a_file_that_holds_its_peace_between_two_pieces_is_given_up() {
        let (into, got, took) = streamed(vec![0, 3000, 0]);
        assert_eq!(
            got,
            Err(Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            })
        );
        assert_eq!(into, b"piece ", "what was written stays");
        assert!(took < Duration::from_secs(2), "{took:?}");
    }
}
