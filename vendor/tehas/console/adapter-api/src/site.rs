//! The caller's `tehas_ports::Site` over the adapter host's local socket
//! (10.6): the dispatcher, the cycle supervisor, the console, the MCP
//! server and the plugin gate take their ports here, from the operator's
//! adapter, and from nowhere else (tehas-factory #3325). The site opens its
//! handles with `open` calls on the caller's own socket, and every handle
//! method is one `call` frame naming its port and method: the socket's
//! table decides the port set, never the frame text (10.2, 10.5). The
//! method's arguments and its answer cross whole, in the ports' own shapes
//! (`typed`); a host that is down, silent or unreadable answers as the
//! ports' own outcomes, never as a fall-through to any other source (hard
//! rule 2), and a view made by `Site::until` stops its handles unsent at or
//! past its time, as the ports' deadline law says every handle of the view
//! answers. The caller holds the pin (#3437): the adapter host pins nothing
//! of its own, so the site holds each write, and each push remote, to the
//! id on record the program gave `connect`, as the shim and the native
//! site hold theirs.
//!
//! The caller names the factory's own account too: every open carries
//! the bot id on record the program gave `connect_as`, and the host reads
//! a bot of that id as `Ours` on that handle, and nothing else, never an
//! adapter's word for it. Only a process that can open the caller's
//! socket can name it, the login user's instance group, the same principal
//! that writes the state store the id is read from. A program that names
//! none sees no account of the factory's own.

use std::io::Read as _;
use std::net::IpAddr;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::Serialize;
use tehas_ports as p;

use crate::caller::{Connection, Down, End, StreamBound, CALL_WAIT, QUIET};
use crate::frame::Item as Wire;
use crate::lend::{handle_item, links_item, person_item, Book};
use crate::names::{For, Names, Resolved};
use crate::sockets::{Port, Serve};
use crate::typed::{decode, encode};

/// What `Tickets::new_ticket_link` answers where the adapter's call traps
/// or its link does not keep `WebLink`'s rule: the method has no failure,
/// so it answers a link that opens nothing (`.invalid`, RFC 6761).
pub const NO_LINK: &str = "https://adapter.invalid/";

/// The shared half of one site: the connection the calls ride, the socket
/// whose table this caller is held to and the directory it is found in,
/// and the realms the host gave at the start. The site keeps no meter of
/// its own: what crossed is the host's word alone, and `meter` asks it
/// (10.5, the pin laws read it over the socket).
struct Inner {
    socket: Serve,
    sock_dir: PathBuf,
    link: Mutex<Link>,
    realms: Vec<p::Realm>,
    /// The project's id on record the caller's writes are held to
    /// (#3437), as `connect` was given it.
    pin: Result<Option<p::ProjectId>, String>,
    /// Where the tokens this caller lends come from; None lends none.
    keys: Option<Arc<dyn Lender>>,
    /// Where the links each board call carries come from; None sends
    /// same-item.
    book: Option<Arc<dyn LinkBook>>,
    /// The factory's own account id on record, which every open carries;
    /// None carries none.
    bot: Option<NonZeroU64>,
    /// The id of the next handle lent.
    lent: AtomicU64,
    /// Handles let go of while another call held the link: their drops
    /// go when the link is next taken, if it is still theirs (#4447).
    later: Mutex<Vec<Gone>>,
}

impl Inner {
    /// A fresh handle of a token from the lender, or None.
    fn lend(&self) -> Option<(u64, p::Token)> {
        let token = self.keys.as_ref()?.lend()?;
        Some((self.lent.fetch_add(1, Ordering::Relaxed), token))
    }

    /// A fresh handle of the token of the person `key` names, or None.
    /// Asked at each call of a handle opened as that person, never for a
    /// renewal.
    fn person_lend(&self, key: &p::PersonKey) -> Option<(u64, p::PersonToken)> {
        let token = self.keys.as_ref()?.person(key)?;
        Some((self.lent.fetch_add(1, Ordering::Relaxed), token))
    }
}

/// A handle let go of: its port, and its number on its connection.
type Gone = (Port, Opened);

/// The connection the calls ride, and which one it is. A call that leaves
/// the connection out of step drops it; the next call connects anew, and
/// a handle opened on an earlier connection is opened again on this one
/// before it is used, so no late answer of the old one is ever read and
/// no handle number of the old one is ever sent on the new. A connection
/// idle past the host's own quiet limit is given up before the next call
/// too: the host closes a silent connection then, and the site never
/// lets a live call meet that close first.
struct Link {
    conn: Option<Connection>,
    generation: u64,
    last: Instant,
}

/// The number the host gave a handle, and the connection it was given on.
struct Opened {
    generation: u64,
    number: u64,
}

/// What a handle knows of the pin (#3437): the code host handle it asks
/// the project's id through, and the connection on which a write last
/// found that id the recorded one. The host makes a new instance for each
/// connection, so both are of one connection, and a new one asks again.
#[derive(Default)]
struct Confirmed {
    ask: Option<Opened>,
    on: Option<u64>,
}

/// One view: the shared connection, the deadline `Site::until` set, and
/// the lender's addresses for the calls that end by it.
struct SiteView {
    inner: Arc<Inner>,
    until: Option<p::At>,
    names: Names,
}

/// What the caller brings to one `over`: the addresses the lender
/// resolved for the call, and the key of the person the handle was
/// opened as, None wherever no person's name rides the call.
struct Pass<'a> {
    resolved: Vec<(String, Vec<IpAddr>)>,
    person: Option<&'a p::PersonKey>,
}

impl SiteView {
    /// One `call` frame out and its `end` back, with the bytes of any
    /// stream that came before the end.
    fn exchange(
        &self,
        port: Port,
        method: &str,
        args: Vec<(String, Wire)>,
    ) -> p::Got<(Wire, Vec<u8>)> {
        // The lender's slow work goes first, as the links do: a resolver
        // that keeps a call waiting holds no other call, and ages no
        // connection, from behind the connection's lock.
        let resolved = self.stamp_resolved(For::Call);
        let mut link = self.link();
        self.over(
            &mut link,
            port,
            method,
            args,
            None,
            Pass {
                resolved,
                person: None,
            },
        )
    }

    /// The lender's addresses for one call, asked before the call takes
    /// the connection's lock, with the time the call's deadline leaves. A
    /// view with a deadline asks once for its handles and its call, since
    /// the asking takes the call's own time (`names`); a view with none
    /// lives as long as the program, and asks at each call.
    fn stamp_resolved(&self, what: For) -> Resolved {
        match (&self.inner.keys, self.until) {
            (None, _) => Vec::new(),
            (Some(keys), None) => keys.resolved(None),
            (Some(keys), Some(_)) => self.names.of(keys.as_ref(), what, || self.stamp_wait()),
        }
    }

    /// The time left before this view's deadline, None where it names
    /// none; zero once the time has passed. The clock is read to the
    /// microsecond: a call that asks its resolver asks no longer than
    /// what its own deadline leaves, whole seconds and fraction.
    fn stamp_wait(&self) -> Option<Duration> {
        self.until.map(|at| {
            let left = Duration::from_secs(at.secs().max(0) as u64);
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(Duration::ZERO, |now| {
                    left.checked_sub(now).unwrap_or_default()
                })
        })
    }

    /// The links entry of a call on `port`: a board call's alone, read
    /// from the book before the call takes the link, so a slow read holds
    /// no other call and ages no connection. With no book it is
    /// same-item. A book that cannot be read answers as a server that
    /// failed, and links past the bound as too large: either way nothing
    /// is sent, and the connection stays in step.
    fn links_for(&self, port: Port) -> p::Got<Option<Wire>> {
        if port != Port::Board {
            return Ok(None);
        }
        let book = match &self.inner.book {
            None => Book::SameItem,
            Some(book) => book.book().map_err(|_| p::Outcome::Unavailable {
                why: p::Passing::Server,
                sent: p::Sent::No,
            })?,
        };
        links_item(&book).map(Some)
    }

    fn link(&self) -> std::sync::MutexGuard<'_, Link> {
        let mut link = self
            .inner
            .link
            .lock()
            .expect("one lock per connection, never held across a wait it outlives");
        self.send_drops(&mut link, Vec::new());
        link
    }

    /// Let go of the handles `gone`: on the link now if it is free,
    /// else queued for when it is next taken. The wait for the queue is
    /// for an append alone, so no drop is lost and no call is held up.
    fn let_go(&self, gone: Vec<Gone>) {
        match self.inner.link.try_lock() {
            Ok(mut link) => self.send_drops(&mut link, gone),
            Err(TryLockError::WouldBlock) => {
                // The link is another call's for now, and its hold on
                // `later` lasts an append alone, never across a wait:
                // waiting on that lock queues the drop instead of
                // letting it go lost.
                let mut later = self
                    .inner
                    .later
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                later.extend(gone);
            }
            Err(TryLockError::Poisoned(_)) => {}
        }
    }

    /// The drops of `gone` and of those let go of later, each sent only
    /// on the connection its handle was opened on, while that connection
    /// is up: a handle of a connection given up names nothing, so a drop
    /// never opens a connection, and never reaches a handle of a later
    /// one that holds the same number. A drop the socket would not take
    /// leaves the connection to be made anew before the next call.
    fn send_drops(&self, link: &mut Link, mut gone: Vec<Gone>) {
        if let Ok(mut later) = self.inner.later.try_lock() {
            gone.append(&mut later);
        }
        if gone.is_empty() || link.last.elapsed() > CALL_WAIT - QUIET {
            return;
        }
        let generation = link.generation;
        let Some(conn) = link.conn.as_mut() else {
            return;
        };
        for (port, opened) in gone {
            if opened.generation == generation {
                conn.let_go(port, opened.number);
            }
        }
        if conn.is_broken() {
            link.conn = None;
        }
    }

    /// One call on the link, connecting anew when an earlier call dropped
    /// the connection, and dropping it when this call leaves it out of
    /// step. A host that does not answer the new connection is
    /// unreachable, and the call was never sent. `max_bytes` is the
    /// stream limit of a streaming method, held by the caller as well as
    /// asked of the host; `into`, where given, is the stream's own
    /// writer: its bytes pass on as they come, not gathered here.
    /// `pass` carries what the caller brought to the call: the addresses
    /// the lender resolved, asked before it took the lock (`over` never
    /// asks the lender, so no slow answer holds the connection), and the
    /// person a handle was opened as, if it was opened as one: the call
    /// then carries that person's own credential in place of the
    /// factory's token, and no token at all.
    fn over(
        &self,
        link: &mut Link,
        port: Port,
        method: &str,
        args: Vec<(String, Wire)>,
        bound: Option<StreamBound<'_>>,
        pass: Pass<'_>,
    ) -> p::Got<(Wire, Vec<u8>)> {
        let Pass { resolved, person } = pass;
        // A call made as a person carries that person's credential and
        // the factory's token never rides with it (10.4). The lender is
        // asked at each call, never for a renewal: with nothing of
        // theirs to lend, or with a token past its end, the call answers
        // `signed-out` here, before anything is sent. A token with its
        // end close is still good: nine minutes or nine seconds, it is
        // lent as it stands.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_secs()).ok())
            .unwrap_or(i64::MAX);
        let held = match person {
            Some(key) => match self.inner.person_lend(key) {
                Some(carried) if carried.1.token.until.secs() > now => Some(carried),
                _ => return Err(p::Outcome::SignedOut),
            },
            None => None,
        };
        self.ready(link)?;
        let Some(conn) = link.conn.as_mut() else {
            return Err(p::Outcome::Unavailable {
                why: p::Passing::Unreachable,
                sent: p::Sent::No,
            });
        };
        // A port call lends a token handle with it (10.4), and the host's
        // renewal is answered for that handle alone, while the call is in
        // flight; any other handle is refused. The site's own questions
        // reach no port and lend nothing.
        let mut args = args;
        // Every call carries a request id of its own (5.4), and the
        // addresses core resolved; a port call carries the calling
        // socket's scope too (10.4).
        args.extend(stamp_args(resolved));
        let keys = self.inner.keys.as_ref();
        // A scope of no word says nothing: it is not sent. The agent's
        // socket answers no call without its word, so there the site's
        // own questions carry it too.
        let scope = keys
            .filter(|_| port != Port::Site || self.inner.socket == Serve::Agent)
            .and_then(|k| k.scope())
            .and_then(crate::words::scope_word);
        if let Some(word) = scope {
            args.push(("scope".to_string(), Wire::Text(word.to_string())));
        }
        let lent = match &held {
            Some(_) => None,
            None => (port != Port::Site).then(|| self.inner.lend()).flatten(),
        };
        let mut current = lent.as_ref().map(|(id, _)| *id);
        if let Some((id, token)) = &lent {
            args.push(("token".to_string(), handle_item(*id, token)));
        }
        if let Some((id, carried)) = &held {
            args.push((
                "person".to_string(),
                person_item(*id, &carried.token, &carried.who),
            ));
        }
        let mut renew = |asked: u64| {
            // A person's credential is lent whole for its call alone:
            // the host's renewal is never asked for one.
            if held.is_some() {
                return None;
            }
            if current != Some(asked) {
                return None;
            }
            let (id, token) = self.inner.lend()?;
            current = Some(id);
            Some(handle_item(id, &token))
        };
        let got = conn.stream(
            port,
            method,
            args,
            (self.until, self.until),
            &mut renew,
            bound,
        );
        // Stamped when the answer ends, not before the call: a long call
        // must not leave the link looking idle to the call after it.
        link.last = Instant::now();
        if conn.is_broken() {
            link.conn = None;
        }
        match got {
            Ok((End::Answer(item), bytes)) => Ok((item, bytes)),
            Ok((End::Outcome(outcome, _cause), _)) => Err(outcome),
            Err(outcome) => Err(outcome),
        }
    }

    /// A live connection on the link: the one there, or a new one. A
    /// connection idle past the host's own quiet limit is given up here,
    /// before any check of the generation, so a handle that survives the
    /// gap is opened again on the fresh connection instead of refused for
    /// the number the old one knew.
    fn ready(&self, link: &mut Link) -> p::Got<()> {
        if link.conn.is_some() && link.last.elapsed() > CALL_WAIT - QUIET {
            // Idle past the limit the host itself closes on: give the
            // connection up before the host does, so no live call ever
            // meets that close mid-frame.
            link.conn = None;
        }
        if link.conn.is_some() {
            return Ok(());
        }
        let conn = Connection::connect(&self.inner.sock_dir, self.inner.socket).map_err(|_| {
            p::Outcome::Unavailable {
                why: p::Passing::Unreachable,
                sent: p::Sent::No,
            }
        })?;
        link.conn = Some(conn);
        link.generation += 1;
        link.last = Instant::now();
        Ok(())
    }

    /// One `open` on the link, with the `links` of a board's: the
    /// handle's number and the connection it belongs to. An open of a
    /// person's handle carries that person's credential like their calls
    /// do, so the `pass` travels with it.
    fn open_on(
        &self,
        link: &mut Link,
        port: Port,
        by: &Wire,
        caller: p::Caller,
        links: Option<Wire>,
        pass: Pass<'_>,
    ) -> p::Got<Opened> {
        let mut args = vec![
            ("by".to_string(), by.clone()),
            (
                "caller".to_string(),
                Wire::Text(caller.as_str().to_string()),
            ),
        ];
        args.extend(links.map(|l| ("links".to_string(), l)));
        args.extend(self.bot_item().map(|b| ("bot".to_string(), b)));
        match self.over(link, port, "open", args, None, pass)? {
            (Wire::Int(n), _) if n >= 0 => Ok(Opened {
                generation: link.generation,
                number: n as u64,
            }),
            // The host answers an open with a handle number; any other
            // typed answer is no handle (10.2), read as unread.
            _ => Err(p::Outcome::Unread(p::Unread::Inconsistent)),
        }
    }

    /// The bot id an open carries; none where it is not on record or does
    /// not fit the wire's number.
    fn bot_item(&self) -> Option<Wire> {
        let id = i64::try_from(self.inner.bot?.get()).ok()?;
        Some(Wire::Int(id))
    }

    /// One call whose answer is the end's item alone.
    fn call(&self, port: Port, method: &str, args: Vec<(String, Wire)>) -> p::Got<Wire> {
        self.exchange(port, method, args).map(|(item, _)| item)
    }
}

/// The realm's word on the wire, the one `realm_word` reads back.
pub fn realm_name(realm: p::Realm) -> &'static str {
    match realm {
        p::Realm::CodeHost => "code-host",
        p::Realm::Issues => "issues",
        p::Realm::Tickets => "tickets",
    }
}

/// The realm of the host's word, or nothing for a word that is no realm.
fn realm_word(word: &str) -> Option<p::Realm> {
    Some(match word {
        "code-host" => p::Realm::CodeHost,
        "issues" => p::Realm::Issues,
        "tickets" => p::Realm::Tickets,
        _ => return None,
    })
}

/// The meter's word of a port: the reads and their writes share the
/// ports' one name. `meter_words` writes it and `read_meter_rows` reads
/// it back, one table for both ends of the socket.
fn meter_port_word(port: p::PortName) -> &'static str {
    match port {
        p::PortName::Tickets => "tickets",
        p::PortName::Blueprints => "blueprints",
        p::PortName::CodeHost => "code-host",
        p::PortName::Identity => "identity",
        p::PortName::Board => "board",
        p::PortName::Runs => "runs",
        _ => "unknown",
    }
}

/// The port of the meter's word, or nothing for a word that is no port.
fn meter_port_of(word: &str) -> Option<p::PortName> {
    Some(match word {
        "tickets" => p::PortName::Tickets,
        "blueprints" => p::PortName::Blueprints,
        "code-host" => p::PortName::CodeHost,
        "identity" => p::PortName::Identity,
        "board" => p::PortName::Board,
        "runs" => p::PortName::Runs,
        "unknown" => p::PortName::Unknown,
        _ => return None,
    })
}

/// The meter's word of a pool. `meter_words` writes it and
/// `read_meter_rows` reads it back.
fn meter_pool_word(pool: p::Pool) -> &'static str {
    match pool {
        p::Pool::Calls => "calls",
        p::Pool::Priced => "priced",
        p::Pool::Search => "search",
        p::Pool::Writes => "writes",
        _ => "unknown",
    }
}

/// The pool of the meter's word, or nothing for a word that is no pool.
fn meter_pool_of(word: &str) -> Option<p::Pool> {
    Some(match word {
        "calls" => p::Pool::Calls,
        "priced" => p::Pool::Priced,
        "search" => p::Pool::Search,
        "writes" => p::Pool::Writes,
        "unknown" => p::Pool::Unknown,
        _ => return None,
    })
}

/// The host's meter as the end's item: one entry per caller, port and
/// pool, the words above and two counts (10.5). The host is the truth of
/// what crossed, so `serve` answers with this and the caller only reads
/// it back.
pub(crate) fn meter_rows(rows: &[p::MeterRow]) -> Wire {
    Wire::List(
        rows.iter()
            .map(|r| {
                Wire::Map(vec![
                    (
                        "caller".to_string(),
                        Wire::Text(r.caller.as_str().to_string()),
                    ),
                    (
                        "port".to_string(),
                        Wire::Text(meter_port_word(r.port).to_string()),
                    ),
                    (
                        "pool".to_string(),
                        Wire::Text(meter_pool_word(r.pool).to_string()),
                    ),
                    ("calls".to_string(), Wire::Int(i64::from(r.calls))),
                    ("points".to_string(), Wire::Int(i64::from(r.points))),
                ])
            })
            .collect(),
    )
}

/// The rows back from the end's item, or nothing when a row does not
/// read: an unreadable meter is no meter, never a row invented.
pub(crate) fn read_meter_rows(item: &Wire) -> Option<Vec<p::MeterRow>> {
    let mut rows = Vec::new();
    for row in item.list()? {
        let caller = crate::typed::caller(row.get("caller")?.text()?);
        let port = meter_port_of(row.get("port")?.text()?)?;
        let pool = meter_pool_of(row.get("pool")?.text()?)?;
        let calls = u32::try_from(row.get("calls")?.int()?).ok()?;
        let points = u32::try_from(row.get("points")?.int()?).ok()?;
        let mut out = p::MeterRow::new(caller, port, pool);
        out.calls = calls;
        out.points = points;
        rows.push(out);
    }
    Some(rows)
}

/// A fresh request id, 16 bytes of the system's random source; None
/// where it cannot be read, and the call then carries none.
fn request_id() -> Option<[u8; 16]> {
    let mut id = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut id))
        .ok()?;
    Some(id)
}

/// The stamp entries a call carries beside its arguments: a fresh
/// request id of its own (5.4), and the addresses its lender resolved
/// (10.3, 10.4): a call with no id carries none, a name of no address
/// says nothing, and neither entry is then sent. The one function both
/// callers use: the site's port path, and the credential port's client.
/// On an upstream row a call without them asks of the upstream
/// unformed, and nothing is sent (tehas-app/tehas-industry#3100).
pub fn stamp_args(resolved: Vec<(String, Vec<IpAddr>)>) -> Vec<(String, Wire)> {
    let mut entries = Vec::new();
    if let Some(id) = request_id() {
        entries.push(("request".to_string(), Wire::Bytes(id.to_vec())));
    }
    let mut resolved = resolved;
    resolved.retain(|(_, addresses)| !addresses.is_empty());
    if !resolved.is_empty() {
        let names = resolved.into_iter().map(|(name, addresses)| {
            let texts = addresses.iter().map(|a| Wire::Text(a.to_string()));
            (name, Wire::List(texts.collect()))
        });
        entries.push(("resolved".to_string(), Wire::Map(names.collect())));
    }
    entries
}

/// What a caller sends the host with each port call: the token it lends,
/// and the fresh one the host's renewal asks for (10.4), the calling
/// socket's scope, one word, and the addresses core resolved (10.3,
/// 10.4). A program that connects with none lends nothing, and the host
/// then sends nothing that needs the factory's token.
pub trait Lender: Send + Sync {
    /// A token for one port call, with its expiry; None when core has none
    /// to give, and the call carries none.
    fn lend(&self) -> Option<p::Token>;
    /// The token of the person `key` names, and the account it belongs
    /// to; None when core has none of theirs to give. A handle opened as
    /// that person asks here at every call, never for a renewal: with no
    /// token to lend the call answers `signed-out` with nothing sent.
    fn person(&self, _key: &p::PersonKey) -> Option<p::PersonToken> {
        None
    }
    /// The calling socket's scope, carried with each port call; None
    /// carries none.
    fn scope(&self) -> Option<p::Scope> {
        None
    }
    /// The addresses core resolved, by name, carried with every call;
    /// none carries none. `within` is the time left before the call's
    /// deadline: a lender that spends time getting an answer waits no
    /// longer than that, and answers with nothing past it. None names no
    /// deadline of the call, and the lender's own wait bounds it.
    fn resolved(&self, _within: Option<Duration>) -> Vec<(String, Vec<IpAddr>)> {
        Vec::new()
    }
    /// The addresses of the names that `got`, an earlier answer of this
    /// lender, has none of, asked as `resolved` asks; nothing is asked
    /// where it has them all. A lender of one name asks where it has none.
    fn missing(&self, got: &Resolved, within: Option<Duration>) -> Resolved {
        if got.is_empty() {
            self.resolved(within)
        } else {
            Vec::new()
        }
    }
}

/// Where a caller takes the links each board call carries (10.2): the
/// store's book of which blueprints each ticket's approval covers. A
/// program that connects with none sends same-item, which is right on
/// every setup where ticket and blueprint are one item.
pub trait LinkBook: Send + Sync {
    /// The links as the store holds them now; Err where they cannot be
    /// read, and the board call is then not sent.
    fn book(&self) -> Result<Book, String>;
}

/// One caller's site over the adapter host's socket: what the programs
/// take their ports from.
pub struct AdapterSite {
    view: Arc<SiteView>,
}

impl AdapterSite {
    /// As [`AdapterSite::connect`], lending a token from `keys` with each
    /// port call, and answering the host's renewal of that call's token
    /// from it too.
    pub fn connect_lending(
        sock_dir: &Path,
        socket: impl Into<Serve>,
        pin: Result<Option<p::ProjectId>, String>,
        keys: Arc<dyn Lender>,
    ) -> Result<AdapterSite, Down> {
        AdapterSite::connect_with(sock_dir, socket, pin, Some(keys))
    }

    /// Connect to `socket` in `sock_dir` and ask the site its realms
    /// (10.6): no listener, a silent host or a realm answer that does not
    /// read is the `Down` a caller answers with before any write (hard
    /// rule 2). The realm question is the only call before the command's
    /// own work begins.
    ///
    /// `pin` is the project's id on record, as the caller read it
    /// (#3437): Ok(Some(id)) holds every write of the site's write
    /// handles, and every push remote, to a project whose id is `id`;
    /// Ok(None) pins nothing; Err, a record that could not be read,
    /// refuses them all before anything is sent.
    pub fn connect(
        sock_dir: &Path,
        socket: impl Into<Serve>,
        pin: Result<Option<p::ProjectId>, String>,
    ) -> Result<AdapterSite, Down> {
        AdapterSite::connect_with(sock_dir, socket, pin, None)
    }

    /// As [`AdapterSite::connect`], lending a token from `keys` where it
    /// gives one, and sending with each board call the links `book`
    /// holds at that call. A book that cannot be read sends nothing. It
    /// names no bot id, so nothing it reads is the factory's own.
    pub fn connect_linked(
        sock_dir: &Path,
        socket: impl Into<Serve>,
        pin: Result<Option<p::ProjectId>, String>,
        keys: Option<Arc<dyn Lender>>,
        book: Arc<dyn LinkBook>,
    ) -> Result<AdapterSite, Down> {
        AdapterSite::connect_all(sock_dir, socket, pin, keys, Some(book), None)
    }

    /// As [`AdapterSite::connect`], lending a token from `keys` where it
    /// gives one, and naming `bot` as the factory's own account id with
    /// every open: the host reads a bot of that id as the factory's own,
    /// and no other account. `bot` is the id on record, as the caller read
    /// it (`state/account-ids`); None, or 0, names none.
    pub fn connect_as(
        sock_dir: &Path,
        socket: impl Into<Serve>,
        pin: Result<Option<p::ProjectId>, String>,
        bot: Option<u64>,
        keys: Option<Arc<dyn Lender>>,
    ) -> Result<AdapterSite, Down> {
        let bot = bot.and_then(NonZeroU64::new);
        AdapterSite::connect_all(sock_dir, socket, pin, keys, None, bot)
    }

    fn connect_with(
        sock_dir: &Path,
        socket: impl Into<Serve>,
        pin: Result<Option<p::ProjectId>, String>,
        keys: Option<Arc<dyn Lender>>,
    ) -> Result<AdapterSite, Down> {
        AdapterSite::connect_all(sock_dir, socket, pin, keys, None, None)
    }

    fn connect_all(
        sock_dir: &Path,
        socket: impl Into<Serve>,
        pin: Result<Option<p::ProjectId>, String>,
        keys: Option<Arc<dyn Lender>>,
        book: Option<Arc<dyn LinkBook>>,
        bot: Option<NonZeroU64>,
    ) -> Result<AdapterSite, Down> {
        // The realm question is the preflight, asked on the bare
        // connection before any handle opens and before the command
        // writes: a host that is down, silent or unreadable stops the
        // command (hard rule 2), and never leaves a half-built site over a
        // broken socket.
        let socket = socket.into();
        let mut conn = Connection::connect(sock_dir, socket)?;
        let mut refused = |_id: u64| None;
        let realms = match conn.call(Port::Site, "realms", Vec::new(), None, None, &mut refused) {
            Ok(End::Answer(Wire::List(items))) => {
                let mut realms = Vec::new();
                for item in items {
                    let word = item.text().ok_or_else(|| Down {
                        why: "the adapter host's realm answer does not read".to_string(),
                        turned_away: false,
                    })?;
                    realms.push(realm_word(word).ok_or_else(|| Down {
                        why: format!(
                            "the adapter host named the realm {word:?}, which is no realm"
                        ),
                        turned_away: false,
                    })?);
                }
                if realms.is_empty() {
                    return Err(Down {
                        why: "the adapter host serves no realm".to_string(),
                        turned_away: false,
                    });
                }
                realms
            }
            Ok(End::Answer(_)) => {
                return Err(Down {
                    why: "the adapter host's realm answer does not read".to_string(),
                    turned_away: false,
                })
            }
            // The host took the connection and closed it before a byte
            // of an answer: its refusal past a bound (10.9), or of a
            // caller it does not admit, which read nothing and which this
            // end cannot tell apart. Said in the words a caller tells
            // apart, for nothing of its own work went out.
            Err(p::Outcome::Unavailable { why, .. })
                if why != p::Passing::Timeout && !conn.heard() =>
            {
                return Err(Down {
                    why: format!(
                        "the adapter host refused the realm question: {} ({})",
                        crate::caller::CLOSED_UNREAD,
                        socket.name()
                    ),
                    turned_away: true,
                })
            }
            Ok(End::Outcome(outcome, _)) | Err(outcome) => {
                return Err(Down {
                    why: format!(
                        "the adapter host refused the realm question: {}",
                        outcome.line()
                    ),
                    turned_away: false,
                })
            }
        };
        Ok(AdapterSite {
            view: Arc::new(SiteView {
                inner: Arc::new(Inner {
                    socket,
                    sock_dir: sock_dir.to_path_buf(),
                    link: Mutex::new(Link {
                        conn: Some(conn),
                        generation: 0,
                        last: Instant::now(),
                    }),
                    realms,
                    pin,
                    keys,
                    book,
                    bot,
                    lent: AtomicU64::new(0),
                    later: Mutex::new(Vec::new()),
                }),
                until: None,
                names: Names::default(),
            }),
        })
    }

    /// Let go of the host link the calls ride, where one stands: the
    /// connection closes now and the host's place comes back, and the next
    /// call connects anew and opens its handles again on the new link, as
    /// after a link given up idle. A caller that starts a run of its own
    /// on the same host lets go first, so it holds no place while the run
    /// goes.
    pub fn let_go_of_link(&self) {
        self.view.link().conn = None;
    }

    /// One `open` call for a handle: the table of 10.5 is mirrored here
    /// so a caller is never made to ask with another caller's ports, and
    /// the host decides it a second time from the socket alone. The actor
    /// crosses whole, as the ports name it; it never carries a token. The
    /// handle's calls are metered by the host alone, under this caller's
    /// name as the open carries it.
    fn open(&self, port: Port, by: &p::Actor, caller: p::Caller) -> p::Got<Box<Remote>> {
        if !self.view.inner.socket.serves(port) {
            // The port exists and this socket does not serve it: the
            // honest word, with no request (10.5).
            return Err(p::Outcome::Forbidden);
        }
        // A handle opened as a person keeps that person's key: each of
        // its calls asks the lender for their credential afresh, in
        // place of the factory's token.
        let person = match by {
            p::Actor::Person(key) => Some(key.clone()),
            _ => None,
        };
        let by = encode(by).map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))?;
        let links = self.view.links_for(port)?;
        let resolved = self.view.stamp_resolved(For::Handle);
        let opened = {
            let mut link = self.view.link();
            self.view.open_on(
                &mut link,
                port,
                &by,
                caller,
                links,
                Pass {
                    resolved,
                    person: person.as_ref(),
                },
            )?
        };
        Ok(Box::new(Remote {
            view: self.view.clone(),
            port,
            caller,
            by,
            person,
            handle: Mutex::new(opened),
            confirmed: Mutex::new(Confirmed::default()),
        }))
    }

    /// The cycle's token, minted by the host through the upstream
    /// (#4421 G2a): the one port a cycle asks of its host alone, served
    /// on the two sockets a cycle works on and nowhere else. The host
    /// makes the request of its upstream and hands back the token and
    /// its expiry, the same two items a minted handle carries; a host
    /// with no upstream answers the port with the refusal its wire gives
    /// with none.
    pub fn mint_cycle(&self, read_only: bool) -> p::Got<p::Token> {
        if !self.view.inner.socket.serves(Port::Mint) {
            // The port exists and this socket does not serve it: the
            // honest word, with no request (10.5).
            return Err(p::Outcome::Forbidden);
        }
        let Ok(args) = encode(&(read_only,)) else {
            return Err(p::Outcome::Refused(p::Refusal::Invalid));
        };
        let item = self
            .view
            .call(Port::Mint, "cycle", vec![("args".to_string(), args)])?;
        crate::credential::of(&item).ok_or(p::Outcome::Unread(p::Unread::Inconsistent))
    }

    /// One question of the site itself, its arguments crossing whole.
    fn site_text(&self, method: &str, args: Result<Wire, String>) -> String {
        let Ok(args) = args else {
            return String::new();
        };
        match self
            .view
            .call(Port::Site, method, vec![("args".to_string(), args)])
        {
            Ok(Wire::Text(word)) => word,
            // A name the host does not give names as "", and is never
            // written (10.2).
            _ => String::new(),
        }
    }
}

impl p::Site for AdapterSite {
    fn realms(&self) -> &[p::Realm] {
        &self.view.inner.realms
    }

    fn tickets(&self, by: &p::Actor, caller: p::Caller) -> p::Got<Box<dyn p::Tickets + Send>> {
        Ok(self.open(Port::Tickets, by, caller)?)
    }

    fn ticket_writes(
        &self,
        by: &p::Actor,
        caller: p::Caller,
    ) -> p::Got<Box<dyn p::TicketWrites + Send>> {
        Ok(self.open(Port::TicketWrites, by, caller)?)
    }

    fn blueprints(
        &self,
        by: &p::Actor,
        caller: p::Caller,
    ) -> p::Got<Box<dyn p::Blueprints + Send>> {
        Ok(self.open(Port::Blueprints, by, caller)?)
    }

    fn blueprint_writes(
        &self,
        by: &p::Actor,
        caller: p::Caller,
    ) -> p::Got<Box<dyn p::BlueprintWrites + Send>> {
        Ok(self.open(Port::BlueprintWrites, by, caller)?)
    }

    fn code_host(&self, by: &p::Actor, caller: p::Caller) -> p::Got<Box<dyn p::CodeHost + Send>> {
        Ok(self.open(Port::CodeHost, by, caller)?)
    }

    fn code_host_writes(
        &self,
        by: &p::Actor,
        caller: p::Caller,
    ) -> p::Got<Box<dyn p::CodeHostWrites + Send>> {
        Ok(self.open(Port::CodeHostWrites, by, caller)?)
    }

    fn identity(&self, by: &p::Actor, caller: p::Caller) -> p::Got<Box<dyn p::Identity + Send>> {
        Ok(self.open(Port::Identity, by, caller)?)
    }

    fn board(&self, by: &p::Actor, caller: p::Caller) -> p::Got<Box<dyn p::Board + Send>> {
        Ok(self.open(Port::Board, by, caller)?)
    }

    fn runs(&self, by: &p::Actor, caller: p::Caller) -> p::Got<Box<dyn p::Runs + Send>> {
        Ok(self.open(Port::Runs, by, caller)?)
    }

    fn meter(&self) -> Vec<p::MeterRow> {
        // The host's own meter, asked over the socket: it is the truth of
        // what crossed, so a read that never reached a port and a write
        // the host refused before sending never move it (10.5). An
        // answer that does not read is no rows: never invented ones.
        match self.view.call(Port::Site, "meter", Vec::new()) {
            Ok(item) => read_meter_rows(&item).unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    }

    fn mark_name(&self, mark: &p::Mark) -> String {
        self.site_text("mark-name", encode(&(mark,)))
    }

    fn marker_text(&self, marker: &p::Marker) -> String {
        self.site_text("marker-text", encode(&(marker,)))
    }

    /// The host's names are held to the text they were read from, as the
    /// shim holds an adapter's: one name past the rule is the reading's
    /// own fault, as is an answer that does not read. The refusal of a
    /// host too old to know the request, `refused` of `unsupported`, is a
    /// failure of the reading and comes back as it came: the caller waits,
    /// and the host is restarted by the same upgrade that knows the
    /// request. The refusal is never turned into the site's own empty
    /// answer, which would end a turn on nothing and lose what was filed.
    fn read_names(&self, text: &str) -> p::Got<Vec<p::Named>> {
        let args = encode(&(text,)).map_err(|_| p::Outcome::Unread(p::Unread::Malformed))?;
        self.view
            .call(Port::Site, "read-names", vec![("args".to_string(), args)])
            .and_then(|item| {
                decode::<Vec<p::Named>>(&item)
                    .map_err(|_| p::Outcome::Unread(p::Unread::Malformed))
                    .and_then(|names| crate::kept(names, text))
            })
    }

    fn project_of(&self, remote: &p::GitRemote) -> Option<p::ProjectName> {
        let Ok(args) = encode(&(remote,)) else {
            return None;
        };
        match self
            .view
            .call(Port::Site, "project-of", vec![("args".to_string(), args)])
        {
            Ok(item) => decode::<Option<p::ProjectName>>(&item).ok().flatten(),
            Err(_) => None,
        }
    }

    /// A link that breaks the ports' rule is the reading's own fault, as
    /// is an answer that does not read. The refusal of a host too old to
    /// know the request comes back as it came, as in `read_names`.
    fn read_page(&self, page: &p::SitePage) -> p::Got<Option<p::WebLink>> {
        let args = encode(&(page,)).map_err(|_| p::Outcome::Unread(p::Unread::Malformed))?;
        self.view
            .call(Port::Site, "read-page", vec![("args".to_string(), args)])
            .and_then(|item| {
                decode::<Option<p::WebLink>>(&item)
                    .map_err(|_| p::Outcome::Unread(p::Unread::Malformed))
            })
    }

    /// A call that answered nothing is true: the safe side of the rule.
    fn holds_marker(&self, text: &str) -> bool {
        let Ok(args) = encode(&(text,)) else {
            return true;
        };
        match self
            .view
            .call(Port::Site, "holds-marker", vec![("args".to_string(), args)])
        {
            Ok(item) => decode::<bool>(&item).unwrap_or(true),
            Err(_) => true,
        }
    }

    fn commit_email(&self, who: &p::Account) -> Option<String> {
        let Ok(args) = encode(&(who,)) else {
            return None;
        };
        match self
            .view
            .call(Port::Site, "commit-email", vec![("args".to_string(), args)])
        {
            Ok(item) => decode::<Option<String>>(&item).ok().flatten(),
            Err(_) => None,
        }
    }

    fn until(&self, until: p::At) -> Arc<dyn p::Site> {
        // A view of a view keeps the earlier of the two deadlines, and the
        // names the first asked.
        let (until, names) = match self.view.until {
            Some(prev) if prev.secs() <= until.secs() => (prev, self.view.names.kept()),
            Some(_) => (until, self.view.names.kept()),
            None => (until, Names::default()),
        };
        Arc::new(AdapterSite {
            view: Arc::new(SiteView {
                inner: self.view.inner.clone(),
                until: Some(until),
                names,
            }),
        })
    }
}

/// One handle the host opened: its port, the caller it is metered under,
/// and the number the host gave it. Every method is one `call` frame
/// naming the port, the method and the handle, its arguments as one typed
/// item; the answer is the method's own return, whole. Only the traits of
/// its port are ever reached through it: the site boxes it as that port's
/// handle and no other. A handle keeps the actor it was opened for, so a
/// new connection opens it again, for the same actor and caller, before
/// its next call.
pub struct Remote {
    view: Arc<SiteView>,
    port: Port,
    caller: p::Caller,
    by: Wire,
    /// The person this handle was opened as, if it was opened as one:
    /// each call asks the lender for their credential at its own time.
    person: Option<p::PersonKey>,
    handle: Mutex<Opened>,
    confirmed: Mutex<Confirmed>,
}

impl Remote {
    /// One call with its entries, the handle named, and the end's item and
    /// stream back. A handle of an earlier connection is opened again on
    /// the live one first: its old number names nothing there.
    /// `max_bytes` is the stream limit of the streaming methods alone. A
    /// write, or a push remote, is `held` to the pin first, on the
    /// connection it is then sent on (`confirm`).
    fn raw(
        &self,
        held: bool,
        method: &str,
        mut entries: Vec<(String, Wire)>,
        bound: Option<StreamBound<'_>>,
    ) -> p::Got<(Wire, Vec<u8>)> {
        let links = self.view.links_for(self.port)?;
        let resolved = self.view.stamp_resolved(For::Call);
        let mut link = self.view.link();
        let on = if held {
            self.confirm(&mut link, &resolved)?
        } else {
            None
        };
        self.view.ready(&mut link)?;
        if on.is_some_and(|on| on != link.generation) {
            // The connection the id was confirmed on broke after its
            // answer: this one was not asked, and the write is not sent.
            return Err(p::Outcome::Unavailable {
                why: p::Passing::Broken,
                sent: p::Sent::No,
            });
        }
        let number = {
            let mut handle = self.handle.lock().expect("one lock, never across a wait");
            if handle.generation != link.generation {
                *handle = self.view.open_on(
                    &mut link,
                    self.port,
                    &self.by,
                    self.caller,
                    links.clone(),
                    Pass {
                        resolved: resolved.clone(),
                        person: self.person.as_ref(),
                    },
                )?;
            }
            handle.number
        };
        entries.push(("handle".to_string(), Wire::Int(number as i64)));
        entries.extend(links.map(|l| ("links".to_string(), l)));
        self.view.over(
            &mut link,
            self.port,
            method,
            entries,
            bound,
            Pass {
                resolved,
                person: self.person.as_ref(),
            },
        )
    }

    /// The pin before a write or a push remote, as the shim and the native
    /// site hold it (`laws::pin`): the first of a handle on a connection
    /// asks the project's id, one read of the code host through a handle
    /// of the same actor and caller, and goes on only where it is the
    /// recorded one; another id is refused, nothing sent, and the next
    /// asks again. The connection it was found on is the answer, None
    /// where nothing is on record. A record that could not be read
    /// refuses before anything is asked or sent.
    fn confirm(&self, link: &mut Link, resolved: &[(String, Vec<IpAddr>)]) -> p::Got<Option<u64>> {
        let id = match &self.view.inner.pin {
            Ok(None) => return Ok(None),
            Ok(Some(id)) => id,
            Err(_) => return Err(crate::PIN_REFUSED),
        };
        self.view.ready(link)?;
        let mut confirmed = self
            .confirmed
            .lock()
            .expect("one lock, never across a wait");
        if confirmed.on == Some(link.generation) {
            return Ok(confirmed.on);
        }
        let number = match &confirmed.ask {
            Some(ask) if ask.generation == link.generation => ask.number,
            _ => {
                let ask = self.view.open_on(
                    link,
                    Port::CodeHost,
                    &self.by,
                    self.caller,
                    None,
                    Pass {
                        resolved: resolved.to_vec(),
                        person: self.person.as_ref(),
                    },
                )?;
                let number = ask.number;
                confirmed.ask = Some(ask);
                number
            }
        };
        let args = encode(&()).map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))?;
        let entries = vec![
            ("args".to_string(), args),
            ("handle".to_string(), Wire::Int(number as i64)),
        ];
        let (item, _) = self.view.over(
            link,
            Port::CodeHost,
            "facts",
            entries,
            None,
            Pass {
                resolved: resolved.to_vec(),
                person: self.person.as_ref(),
            },
        )?;
        let facts: p::Got<p::Facts> =
            decode(&item).map_err(|_| p::Outcome::Unread(p::Unread::Malformed))?;
        crate::pin_holds(id, &facts?)?;
        confirmed.on = Some(link.generation);
        Ok(confirmed.on)
    }

    /// One call whose arguments are `args` and whose answer is `R`: an
    /// argument the profile cannot carry is refused before any request, and
    /// an answer that does not read as `R` is unread, never a value. A
    /// `held` call is held to the pin.
    fn asked<A: Serialize, R: DeserializeOwned>(
        &self,
        held: bool,
        method: &str,
        args: &A,
    ) -> p::Got<R> {
        let args = encode(args).map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))?;
        let (item, _) = self.raw(held, method, vec![("args".to_string(), args)], None)?;
        decode(&item).map_err(|_| p::Outcome::Unread(p::Unread::Malformed))
    }

    /// A read: `asked`, held to nothing.
    fn ask<A: Serialize, R: DeserializeOwned>(&self, method: &str, args: &A) -> p::Got<R> {
        self.asked(false, method, args)
    }

    /// A read that answers `Got<T>`: the host's outcome and the method's
    /// own are one.
    fn got<A: Serialize, T: DeserializeOwned>(&self, method: &str, args: &A) -> p::Got<T> {
        self.ask::<A, p::Got<T>>(method, args)?
    }

    /// A write that answers `Got<T>`, held to the pin.
    fn put<A: Serialize, T: DeserializeOwned>(&self, method: &str, args: &A) -> p::Got<T> {
        self.asked::<A, p::Got<T>>(true, method, args)?
    }

    /// What the handle's reads do not tell. A host that gave no answer did
    /// not say, so all counts as untold.
    fn untold_said(&self) -> Vec<p::Untold> {
        self.ask("untold", &())
            .unwrap_or_else(|_| p::Untold::unsaid())
    }

    /// A method that answers each of `keys`: a call that failed whole
    /// fails each key with its outcome.
    fn each<A: Serialize, K: Clone + DeserializeOwned, T: DeserializeOwned>(
        &self,
        method: &str,
        args: &A,
        keys: &[K],
    ) -> Vec<(K, p::Got<T>)> {
        match self.ask(method, args) {
            Ok(answer) => answer,
            Err(outcome) => keys
                .iter()
                .map(|k| (k.clone(), Err(outcome.clone())))
                .collect(),
        }
    }

    /// A method that writes a stream into `into`: the bytes of each
    /// `chunk` frame go through `into` as the frame is read (10.2,
    /// tehas-app/tehas-factory#5174), and the end carries the method's
    /// own answer. Nothing of the file stands here between the two: a
    /// read cut short, by the limit or by a fault, leaves its bytes
    /// written and answers so. `limit` is the method's own bound on the
    /// stream: the caller holds the written bytes to it as well, so a
    /// host that streams past the call's limit is cut there, never
    /// written on without end.
    fn sink<A: Serialize>(
        &self,
        method: &str,
        args: &A,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> p::Did {
        let args = encode(args).map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))?;
        let bound = StreamBound {
            max_bytes: limit,
            into: Some(into),
        };
        let (item, _) = self.raw(false, method, vec![("args".to_string(), args)], Some(bound))?;
        let did: p::Did = decode(&item).map_err(|_| p::Outcome::Unread(p::Unread::Malformed))?;
        did
    }

    /// A write that sends files: the bytes of each sum the caller holds go
    /// with the call, by sum, and the host hands them to the adapter as its
    /// `Blobs`. A sum the caller does not hold is left out, and the adapter
    /// refuses it as the ports say. It is held to the pin, and a refused
    /// one reads no file.
    fn with_files<A: Serialize, R: DeserializeOwned>(
        &self,
        method: &str,
        args: &A,
        sums: &[&p::Sum],
        files: &dyn p::Blobs,
    ) -> p::Got<R> {
        let args = encode(args).map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))?;
        {
            let resolved = self.view.stamp_resolved(For::Call);
            let mut link = self.view.link();
            self.confirm(&mut link, &resolved)?;
        }
        let mut held = Vec::new();
        for sum in sums {
            let Some(mut reader) = files.open(sum) else {
                continue;
            };
            let mut bytes = Vec::new();
            if reader.read_to_end(&mut bytes).is_err() {
                continue;
            }
            let sum = encode(sum).map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))?;
            held.push(Wire::Map(vec![
                ("sum".to_string(), sum),
                ("bytes".to_string(), Wire::Bytes(bytes)),
            ]));
        }
        let entries = vec![
            ("args".to_string(), args),
            ("blobs".to_string(), Wire::List(held)),
        ];
        let (item, _) = self.raw(true, method, entries, None)?;
        decode(&item).map_err(|_| p::Outcome::Unread(p::Unread::Malformed))
    }
}

/// A handle let go of is let go of on the host too (#4447): its number,
/// and the number of the code host handle it asked the pin through, are
/// dropped there, so the host's bound counts the handles held now. A drop
/// is no write: it asks no pin and spends nothing, and a confirmation of
/// the pin goes with its handle.
impl Drop for Remote {
    fn drop(&mut self) {
        let mut gone = Vec::new();
        if let Ok(handle) = self.handle.get_mut() {
            gone.push((
                self.port,
                Opened {
                    generation: handle.generation,
                    number: handle.number,
                },
            ));
        }
        if let Ok(Confirmed { ask: Some(ask), .. }) = self.confirmed.get_mut() {
            gone.push((
                Port::CodeHost,
                Opened {
                    generation: ask.generation,
                    number: ask.number,
                },
            ));
        }
        self.view.let_go(gone);
    }
}

/// The parts a step names, in the order the ports apply them: what a step
/// that never reached the host reports as stopped at its first part.
fn first_part(step: &p::Step) -> Option<p::StepPart> {
    if step.note.is_some() || !step.markers.is_empty() {
        return Some(p::StepPart::Note);
    }
    if let Some(mark) = step.unmark.first() {
        return Some(p::StepPart::Unmark(mark.clone()));
    }
    if let Some(mark) = step.mark.first() {
        return Some(p::StepPart::Mark(mark.clone()));
    }
    step.close.as_ref().map(|_| p::StepPart::Close)
}

impl p::Reports for Remote {
    fn take_reports(&mut self) -> p::Got<Vec<p::Report>> {
        self.got("take-reports", &())
    }
}

impl p::Cites for Remote {
    /// The site's own words of the cite; a call that gave no answer reads
    /// empty, and an empty cite names nothing.
    fn cite(&self, what: &p::Cite) -> String {
        self.ask("cite", &(what,)).unwrap_or_default()
    }

    fn link(&self, what: &p::Cite) -> Option<p::WebLink> {
        self.ask::<_, Option<p::WebLink>>("link", &(what,))
            .ok()
            .flatten()
    }
}

impl p::Tickets for Remote {
    fn ticket(
        &mut self,
        key: &p::TicketKey,
        depth: p::Depth,
        history: Option<p::Window>,
    ) -> p::Got<p::Ticket> {
        self.got("ticket", &(key, depth, history))
    }
    fn what_is(&mut self, number: NonZeroU64) -> p::Got<p::Item> {
        self.got("what-is", &(number,))
    }
    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, p::Got<p::Item>)> {
        self.each("what-are", &(numbers,), numbers)
    }
    fn list(&mut self, filter: &p::Filter, bound: p::Bound) -> p::Got<p::Whole<p::TicketDigest>> {
        self.got("list", &(filter, bound))
    }
    fn recent(
        &mut self,
        filter: &p::Filter,
        first: NonZeroU32,
    ) -> p::Got<p::Took<p::TicketDigest>> {
        self.got("recent", &(filter, first))
    }
    fn count(&mut self, filter: &p::Filter) -> p::Got<u64> {
        self.got("count", &(filter,))
    }
    fn several(&mut self, keys: &[p::TicketKey]) -> Vec<(p::TicketKey, p::Got<p::TicketDigest>)> {
        self.each("several", &(keys,), keys)
    }
    fn several_with_closers(
        &mut self,
        keys: &[p::TicketKey],
    ) -> Vec<(p::TicketKey, p::Got<p::WithCloser>)> {
        self.each("several-with-closers", &(keys,), keys)
    }
    fn history(
        &mut self,
        key: &p::TicketKey,
        window: p::Window,
        only: Option<&[p::HappenedKind]>,
    ) -> p::Got<p::Took<p::TicketEvent>> {
        self.got("history", &(key, window, only))
    }
    fn notes(&mut self, key: &p::TicketKey, window: p::Window) -> p::Got<p::Took<p::Comment>> {
        self.got("notes", &(key, window))
    }
    fn note_edits(&mut self, id: &p::CommentId, bound: p::Bound) -> p::Got<p::Whole<p::Edit>> {
        self.got("note-edits", &(id, bound))
    }
    fn blockers(&mut self, key: &p::TicketKey) -> p::Got<p::Whole<p::Blocker>> {
        self.got("blockers", &(key,))
    }
    fn parts(&mut self, key: &p::TicketKey) -> p::Got<p::Whole<p::Part>> {
        self.got("parts", &(key,))
    }
    fn closed_since(
        &mut self,
        filter: &p::Filter,
        since: p::At,
        bound: p::Bound,
    ) -> p::Got<p::Whole<p::ClosedTicket>> {
        self.got("closed-since", &(filter, since, bound))
    }
    fn search(
        &mut self,
        words: &str,
        within: p::Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> p::Got<p::Took<p::TicketDigest>> {
        self.got("search", &(words, within, open, first))
    }
    fn filed_by(
        &mut self,
        by: &p::AccountId,
        since: p::At,
        bound: p::Bound,
    ) -> p::Got<p::Whole<p::Filed>> {
        self.got("filed-by", &(by, since, bound))
    }
    fn find_marked(
        &mut self,
        mark: &p::Mark,
        kind: &p::MarkerKind,
        key: &p::MarkerKey,
        open: Option<bool>,
    ) -> p::Got<p::Whole<p::TicketKey>> {
        self.got("find-marked", &(mark, kind, key, open))
    }
    fn kinds(&mut self) -> p::Got<p::Whole<p::Kind>> {
        self.got("kinds", &())
    }
    fn parts_since(&mut self, keys: &[p::TicketKey]) -> Vec<(p::TicketKey, p::Got<p::PartSince>)> {
        self.each("parts-since", &(keys,), keys)
    }
    fn label_names(&mut self, bound: p::Bound) -> p::Got<p::LabelNames> {
        self.got("label-names", &(bound,))
    }
    fn marks(&mut self, bound: p::Bound) -> p::Got<p::Whole<p::MarkHeld>> {
        self.got("marks", &(bound,))
    }
    fn targets(&mut self, bound: p::Bound) -> p::Got<p::Whole<p::Target>> {
        self.got("targets", &(bound,))
    }
    fn delta(&mut self, from: Option<&p::Cursor>, bound: p::Bound) -> p::Got<p::TicketDelta> {
        self.got("delta", &(from, bound))
    }
    fn new_ticket_link(&self, title: &str, text: &str) -> p::WebLink {
        self.ask("new-ticket-link", &(title, text))
            .unwrap_or_else(|_| p::WebLink::new(NO_LINK).expect("NO_LINK keeps the rule"))
    }
}

impl p::TicketWrites for Remote {
    fn apply(
        &mut self,
        key: &p::TicketKey,
        step: &p::Step,
    ) -> (p::Applied<p::StepPart>, Option<p::Posted<p::CommentId>>) {
        match self.asked(true, "apply", &(key, step)) {
            Ok(answer) => answer,
            Err(outcome) => {
                // The step never reached the host whole: it stopped at its
                // first part, with the call's outcome, and nothing is
                // reported done.
                let mut applied = p::Applied::default();
                applied.stopped = first_part(step).map(|part| (part, outcome));
                (applied, None)
            }
        }
    }
    fn prepare(&mut self) -> Result<(), p::Unprepared> {
        match self.asked::<_, Result<(), (Option<p::MarkName>, p::Outcome)>>(true, "prepare", &()) {
            Ok(Ok(())) => Ok(()),
            Ok(Err((mark, why))) => {
                let mut unprepared = p::Unprepared::from(why);
                unprepared.mark = mark;
                Err(unprepared)
            }
            Err(outcome) => Err(p::Unprepared::from(outcome)),
        }
    }
    fn prepare_one(&mut self, mark: &p::Mark) -> p::Did {
        self.put("prepare-one", &(mark,))
    }
    fn ensure_mark(&mut self, spec: &p::MarkSpec) -> p::Did {
        self.put("ensure-mark", &(spec,))
    }
    fn mark(&mut self, key: &p::TicketKey, mark: &p::Mark) -> p::Did {
        self.put("mark", &(key, mark))
    }
    fn unmark(&mut self, key: &p::TicketKey, mark: &p::Mark) -> p::Did {
        self.put("unmark", &(key, mark))
    }
    fn close(&mut self, key: &p::TicketKey, reason: &p::CloseReason) -> p::Did {
        self.put("close", &(key, reason))
    }
    fn close_at(&mut self, key: &p::TicketKey, reason: &p::CloseReason) -> p::Closed {
        self.put("close-at", &(key, reason))
    }
    fn note(
        &mut self,
        key: &p::TicketKey,
        body: &str,
        markers: &[p::Marker],
    ) -> p::Got<p::Posted<p::CommentId>> {
        self.put("note", &(key, body, markers))
    }
    fn file(&mut self, new: &p::NewTicket) -> p::Got<p::Posted<p::TicketKey>> {
        self.put("file", &(new,))
    }
    fn edit(
        &mut self,
        key: &p::TicketKey,
        title: Option<&str>,
        text: Option<&str>,
        markers: &p::MarkerEdit,
        since: &p::Revision,
    ) -> p::Got<p::WebLink> {
        self.put("edit", &(key, title, text, markers, since))
    }
    fn set_kind(&mut self, key: &p::TicketKey, kind: Option<&p::Kind>) -> p::Did {
        self.put("set-kind", &(key, kind))
    }
    fn wait_on(&mut self, key: &p::TicketKey, on: &p::Item) -> p::Did {
        self.put("wait-on", &(key, on))
    }
    fn stop_waiting(&mut self, key: &p::TicketKey, on: &p::Item) -> p::Did {
        self.put("stop-waiting", &(key, on))
    }
    fn assign(&mut self, key: &p::TicketKey, who: &p::AccountId) -> p::Did {
        self.put("assign", &(key, who))
    }
    fn add_part(&mut self, parent: &p::TicketKey, child: &p::TicketKey) -> p::Did {
        self.put("add-part", &(parent, child))
    }
    fn new_target(&mut self, title: &str, due: Option<p::At>) -> p::Got<p::TargetId> {
        self.put("new-target", &(title, due))
    }
    fn edit_target(&mut self, id: &p::TargetId, edit: &p::TargetEdit) -> p::Did {
        self.put("edit-target", &(id, edit))
    }
    fn set_target(&mut self, key: &p::TicketKey, target: Option<&p::TargetId>) -> p::Did {
        self.put("set-target", &(key, target))
    }
}

impl p::Blueprints for Remote {
    fn untold(&self) -> Vec<p::Untold> {
        self.untold_said()
    }
    fn blueprint(&mut self, no: p::BlueprintNo, depth: p::Depth) -> p::Got<p::Blueprint> {
        self.got("blueprint", &(no, depth))
    }
    fn several(
        &mut self,
        nos: &[p::BlueprintNo],
        depth: p::Depth,
    ) -> Vec<(p::BlueprintNo, p::Got<p::Blueprint>)> {
        self.each("several", &(nos, depth), nos)
    }
    fn comments(&mut self, no: p::BlueprintNo, bound: p::Bound) -> p::Got<p::Whole<p::Comment>> {
        self.got("comments", &(no, bound))
    }
    fn comments_by_id(&mut self, ids: &[p::CommentId]) -> Vec<(p::CommentId, p::Got<p::Comment>)> {
        self.each("comments-by-id", &(ids,), ids)
    }
    fn body_edits(&mut self, no: p::BlueprintNo, bound: p::Bound) -> p::Got<p::Whole<p::Edit>> {
        self.got("body-edits", &(no, bound))
    }
    fn body_edits_of(
        &mut self,
        nos: &[p::BlueprintNo],
        bound: p::Bound,
    ) -> Vec<(p::BlueprintNo, p::Got<p::Whole<p::Edit>>)> {
        self.each("body-edits-of", &(nos, bound), nos)
    }
    fn body_edits_together(
        &mut self,
        nos: &[p::BlueprintNo],
        bound: p::Bound,
    ) -> p::Got<Vec<(p::BlueprintNo, p::Got<p::Whole<p::Edit>>)>> {
        self.got("body-edits-together", &(nos, bound))
    }
    fn search(
        &mut self,
        words: &str,
        within: p::Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> p::Got<p::Took<p::BlueprintHit>> {
        self.got("search", &(words, within, open, first))
    }
    fn attachments(&mut self, no: p::BlueprintNo) -> p::Got<p::Whole<p::Attachment>> {
        self.got("attachments", &(no,))
    }
    fn attachments_in(&self, text: &str) -> p::Got<Vec<p::Attachment>> {
        self.got("attachments-in", &(text,))
    }
    fn fetch(&mut self, a: &p::AttachmentId, limit: u64, into: &mut dyn std::io::Write) -> p::Did {
        self.sink("fetch", &(a, crossed(limit)), limit, into)
    }
    fn delta(&mut self, from: Option<&p::Cursor>, bound: p::Bound) -> p::Got<p::BlueprintDelta> {
        self.got("delta", &(from, bound))
    }
}

impl p::BlueprintWrites for Remote {
    fn open(&mut self, new: &p::NewBlueprint) -> p::Got<p::Posted<p::BlueprintNo>> {
        // `open-blueprint`, as the WIT contract writes it: a bare `open`
        // on the wire is the handle-open the host answers before any
        // port's methods.
        self.put("open-blueprint", &(new,))
    }
    fn edit(
        &mut self,
        no: p::BlueprintNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &p::MarkerEdit,
        since: &p::Revision,
    ) -> p::Got<p::WebLink> {
        self.put("edit", &(no, title, body, markers, since))
    }
    fn comment(
        &mut self,
        no: p::BlueprintNo,
        body: &str,
        markers: &[p::Marker],
    ) -> p::Got<p::Posted<p::CommentId>> {
        self.put("comment", &(no, body, markers))
    }
    fn edit_comment(
        &mut self,
        id: &p::CommentId,
        body: &str,
        markers: &p::MarkerEdit,
        since: &p::Revision,
    ) -> p::Got<p::WebLink> {
        self.put("edit-comment", &(id, body, markers, since))
    }
}

/// A byte limit as the socket carries it: a frame's numbers end at the
/// largest signed one, and no stream is as long as that, so a wider limit
/// crosses as that number and bounds the same bytes.
fn crossed(limit: u64) -> u64 {
    limit.min(i64::MAX as u64)
}

impl p::CodeHost for Remote {
    fn untold(&self) -> Vec<p::Untold> {
        self.untold_said()
    }
    fn facts(&mut self) -> p::Got<p::Facts> {
        self.got("facts", &())
    }
    fn branch(&mut self, name: &p::Branch) -> p::Got<Option<p::CommitId>> {
        self.got("branch", &(name,))
    }
    fn file(&mut self, path: &p::RepoPath, at: &p::Rev, limit: u64) -> p::Got<Vec<u8>> {
        // The file is the ports' own value, not a sink's stream: it is
        // gathered, and a host that streams past the limit is answered
        // the ports' too large with nothing taken.
        let args = encode(&(path, at, crossed(limit)))
            .map_err(|_| p::Outcome::Refused(p::Refusal::Invalid))?;
        let bound = StreamBound {
            max_bytes: limit,
            into: None,
        };
        let (item, bytes) =
            self.raw(false, "file", vec![("args".to_string(), args)], Some(bound))?;
        let did: p::Did = decode(&item).map_err(|_| p::Outcome::Unread(p::Unread::Malformed))?;
        did?;
        Ok(bytes)
    }
    fn changes(
        &mut self,
        filter: &p::ChangeFilter,
        bound: p::Bound,
    ) -> p::Got<p::Whole<p::ChangeDigest>> {
        self.got("changes", &(filter, bound))
    }
    fn change(&mut self, no: p::ChangeNo, bound: p::Bound) -> p::Got<p::Change> {
        self.got("change", &(no, bound))
    }
    fn changed_files(
        &mut self,
        no: p::ChangeNo,
        bound: p::Bound,
    ) -> p::Got<p::Whole<p::ChangedFile>> {
        self.got("changed-files", &(no, bound))
    }
    fn activity(&mut self, no: p::ChangeNo, window: p::Window) -> p::Got<p::Took<p::ChangeEvent>> {
        self.got("activity", &(no, window))
    }
    fn reviews(&mut self, no: p::ChangeNo, bound: p::Bound) -> p::Got<p::Whole<p::ChangeReview>> {
        self.got("reviews", &(no, bound))
    }
    fn review_comments(
        &mut self,
        no: p::ChangeNo,
        bound: p::Bound,
    ) -> p::Got<p::Whole<p::ReviewComment>> {
        self.got("review-comments", &(no, bound))
    }
    fn conversation(&mut self, no: p::ChangeNo, bound: p::Bound) -> p::Got<p::Whole<p::Comment>> {
        self.got("conversation", &(no, bound))
    }
    fn may_write(&mut self, who: &p::Login) -> p::Got<bool> {
        self.got("may-write", &(who,))
    }
    fn checks(&mut self, at: &p::CommitId, name: Option<&str>) -> p::Got<p::Checks> {
        self.got("checks", &(at, name))
    }
    fn branch_checks(
        &mut self,
        branch: &p::Branch,
        name: Option<&str>,
    ) -> p::Got<Option<(p::CommitId, p::Checks)>> {
        self.got("branch-checks", &(branch, name))
    }
    fn tags(&mut self, bound: p::Bound) -> p::Got<p::Whole<p::Tag>> {
        self.got("tags", &(bound,))
    }
    fn recent_tags(&mut self, first: NonZeroU32) -> p::Got<p::Took<p::Tag>> {
        self.got("recent-tags", &(first,))
    }
    fn resolve_tag(&mut self, name: &p::TagName) -> p::Got<p::CommitId> {
        self.got("resolve-tag", &(name,))
    }
    fn releases(&mut self, bound: p::Bound) -> p::Got<p::Whole<p::Release>> {
        self.got("releases", &(bound,))
    }
    fn recent_releases(&mut self, first: NonZeroU32) -> p::Got<p::Took<p::Release>> {
        self.got("recent-releases", &(first,))
    }
    fn latest_release(&mut self) -> p::Got<Option<p::Release>> {
        self.got("latest-release", &())
    }
    fn release(&mut self, tag: &p::TagName) -> p::Got<p::Release> {
        self.got("release", &(tag,))
    }
    fn download(
        &mut self,
        tag: &p::TagName,
        file: &p::FileName,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> p::Did {
        self.sink("download", &(tag, file, crossed(limit)), limit, into)
    }
    fn archive(&mut self, at: &p::CommitId, limit: u64, into: &mut dyn std::io::Write) -> p::Did {
        self.sink("archive", &(at, crossed(limit)), limit, into)
    }
    fn delta(&mut self, from: Option<&p::Cursor>, bound: p::Bound) -> p::Got<p::ChangeDelta> {
        self.got("delta", &(from, bound))
    }
    fn remote(&mut self, access: p::Access) -> p::Got<p::Remote> {
        // The URL alone crosses: the credential is core's to fill in
        // (10.2), and no secret crosses the socket. A push remote is a
        // write: git sends a branch with it, so it is held to the pin.
        let push = access == p::Access::Push;
        self.asked::<_, p::Got<p::GitRemote>>(push, "remote", &(access,))?
            .map(p::Remote::new)
    }
    fn diff(&mut self, no: p::ChangeNo, limit: u64, into: &mut dyn std::io::Write) -> p::Did {
        self.sink("diff", &(no, crossed(limit)), limit, into)
    }
    fn merge_ways(&mut self) -> p::Got<p::MergeWays> {
        self.got("merge-ways", &())
    }
}

impl p::CodeHostWrites for Remote {
    fn open_change(&mut self, new: &p::NewChange) -> p::Got<p::Posted<p::ChangeNo>> {
        self.put("open-change", &(new,))
    }
    fn edit_change(
        &mut self,
        no: p::ChangeNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &p::MarkerEdit,
    ) -> p::Got<p::WebLink> {
        self.put("edit-change", &(no, title, body, markers))
    }
    fn mark_change(&mut self, no: p::ChangeNo, mark: &p::Mark) -> p::Did {
        self.put("mark-change", &(no, mark))
    }
    fn unmark_change(&mut self, no: p::ChangeNo, mark: &p::Mark) -> p::Did {
        self.put("unmark-change", &(no, mark))
    }
    fn comment_change(
        &mut self,
        no: p::ChangeNo,
        body: &str,
        markers: &[p::Marker],
    ) -> p::Got<p::Posted<p::CommentId>> {
        self.put("comment-change", &(no, body, markers))
    }
    fn close_change(&mut self, no: p::ChangeNo) -> p::Did {
        self.put("close-change", &(no,))
    }
    fn merge(&mut self, no: p::ChangeNo, head: &p::CommitId, how: p::MergeHow) -> p::Did {
        self.put("merge", &(no, head, how))
    }
    fn propose(
        &mut self,
        proposal: &p::Proposal,
        files: &dyn p::Blobs,
    ) -> Result<p::Proposed, p::Applied<p::ProposalPart>> {
        let sums: Vec<&p::Sum> = proposal.files.iter().map(|(_, sum)| sum).collect();
        match self.with_files("propose", &(proposal,), &sums, files) {
            Ok(answer) => answer,
            Err(outcome) => {
                // The proposal never reached the host whole: it stopped at
                // its first part, the branch, and nothing is reported done.
                let mut applied = p::Applied::default();
                applied.stopped = Some((p::ProposalPart::Branch, outcome));
                Err(applied)
            }
        }
    }
    fn tag(&mut self, name: &p::TagName, at: &p::CommitId) -> p::Did {
        self.put("tag", &(name, at))
    }
    fn set_draft(&mut self, no: p::ChangeNo, draft: bool) -> p::Did {
        self.put("set-draft", &(no, draft))
    }
    fn merge_as(
        &mut self,
        no: p::ChangeNo,
        head: &p::CommitId,
        base: &p::Branch,
        how: p::MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> p::Got<Option<p::Branch>> {
        self.put("merge-as", &(no, head, base, how, subject, drop_head))
    }
}

impl p::Identity for Remote {
    fn me(&mut self) -> p::Got<p::Account> {
        self.got("me", &())
    }
    fn standing(&mut self, who: &p::AccountId) -> p::Got<p::Standing> {
        self.got("standing", &(who,))
    }
    fn account_by_login(&mut self, login: &p::Login) -> p::Got<p::Account> {
        self.got("account-by-login", &(login,))
    }
    fn assignable(&mut self, who: &p::AccountId) -> p::Got<bool> {
        self.got("assignable", &(who,))
    }
    fn public(&mut self) -> p::Got<bool> {
        self.got("public", &())
    }
}

impl p::Runs for Remote {
    fn recent(&mut self, filter: &p::RunFilter, first: NonZeroU32) -> p::Got<p::Took<p::Run>> {
        self.got("recent", &(filter, first))
    }
    fn run(&mut self, id: p::RunId) -> p::Got<p::Run> {
        self.got("run", &(id,))
    }
}

impl p::Board for Remote {
    fn open_work(&mut self, ask: &p::BoardAsk, bound: p::Bound) -> p::Got<p::OpenWork> {
        self.got("open-work", &(ask, bound))
    }
    fn work_item(&mut self, key: &p::TicketKey, ask: &p::BoardAsk) -> p::Got<p::WorkItem> {
        self.got("work-item", &(key, ask))
    }
    fn work_items(
        &mut self,
        keys: &[p::TicketKey],
        ask: &p::BoardAsk,
    ) -> Vec<(p::TicketKey, p::Got<p::WorkItem>)> {
        self.each("work-items", &(keys, ask), keys)
    }
    fn closed_work(
        &mut self,
        ask: &p::BoardAsk,
        since: p::At,
        bound: p::Bound,
    ) -> p::Got<p::Whole<(p::TicketKey, p::Got<p::WorkItem>)>> {
        self.got("closed-work", &(ask, since, bound))
    }
    fn target_work(
        &mut self,
        ask: &p::BoardAsk,
        target: &p::TargetId,
        bound: p::Bound,
    ) -> p::Got<p::Whole<(p::TicketKey, p::Got<p::WorkItem>)>> {
        self.got("target-work", &(ask, target, bound))
    }
    fn open_changes(
        &mut self,
        ask: &p::ChangeAsk,
        bound: p::Bound,
    ) -> p::Got<p::Whole<p::ChangeItem>> {
        self.got("open-changes", &(ask, bound))
    }
    fn as_blockers(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, p::Got<p::Blocker>)> {
        self.each("as-blockers", &(numbers,), numbers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sockets::Socket;

    #[test]
    fn each_port_of_the_meter_reads_back_the_runs_port_among_them() {
        let ports = [
            p::PortName::Tickets,
            p::PortName::Blueprints,
            p::PortName::CodeHost,
            p::PortName::Identity,
            p::PortName::Board,
            p::PortName::Runs,
            p::PortName::Unknown,
        ];
        let rows: Vec<p::MeterRow> = ports
            .iter()
            .map(|port| p::MeterRow::new(p::Caller::new("test.meter"), *port, p::Pool::Calls))
            .collect();
        let back = read_meter_rows(&meter_rows(&rows)).expect("the rows read back");
        let read: Vec<p::PortName> = back.iter().map(|r| r.port).collect();
        assert_eq!(read, ports);
        assert_eq!(meter_port_word(p::PortName::Runs), "runs");
    }

    /// A view with no connection: enough for a drop, which sends nothing
    /// where there is no connection.
    fn bare_view() -> SiteView {
        SiteView {
            inner: Arc::new(Inner {
                socket: Socket::Dispatch.into(),
                sock_dir: PathBuf::from("."),
                link: Mutex::new(Link {
                    conn: None,
                    generation: 0,
                    last: Instant::now(),
                }),
                realms: Vec::new(),
                pin: Ok(None),
                keys: None,
                book: None,
                bot: None,
                lent: AtomicU64::new(0),
                later: Mutex::new(Vec::new()),
            }),
            until: None,
            names: Names::default(),
        }
    }

    /// A drop made while another thread holds the link is not lost: it
    /// waits for `later`, which `send_drops` holds only for an append
    /// and never across a wait, and is queued. The law is deterministic
    /// because the test thread holds the two locks in the order one
    /// call in flight holds them, link first and `later` with it: a
    /// `try_lock` on a lock another thread holds answers at once, so
    /// the dropping thread either waits on the lock or passes it up on
    /// the spot, and the moment below only lets it reach the lock
    /// before the test frees it.
    #[test]
    fn a_drop_made_under_a_held_link_is_queued_not_lost() {
        let view = bare_view();
        let inner = view.inner.clone();
        let gone = vec![(
            Port::Tickets,
            Opened {
                generation: 0,
                number: 7,
            },
        )];
        let link = inner.link.lock().expect("the test holds the link");
        let later = inner.later.lock().expect("and the queue with it");
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let dropper = std::thread::spawn(move || {
            started_tx.send(()).expect("the dropper starts");
            view.let_go(gone);
        });
        started_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the dropper is on its way");
        std::thread::sleep(Duration::from_millis(100));
        drop(later);
        dropper.join().expect("the drop is made");
        drop(link);
        let queued = inner.later.lock().expect("the queue reads");
        assert_eq!(
            queued.len(),
            1,
            "the drop waits in the queue, it is not thrown away"
        );
        assert_eq!(queued[0].1.number, 7, "the queued drop names its handle");
    }

    use crate::serve::Served;
    use std::sync::atomic::AtomicUsize;
    use tehas_ports::fake::{FakeSite, World};
    use tehas_ports::Site as _;

    /// The lender of the person laws: it lends a person's token when it
    /// holds one, and counts every ask, so a law can say what a call
    /// asked of the keyring and what it never asks again.
    struct StubLender {
        held: Mutex<Option<p::PersonToken>>,
        people: Mutex<Vec<String>>,
        factories: AtomicUsize,
    }

    impl StubLender {
        fn with(token: Option<p::PersonToken>) -> Arc<StubLender> {
            Arc::new(StubLender {
                held: Mutex::new(token),
                people: Mutex::new(Vec::new()),
                factories: AtomicUsize::new(0),
            })
        }
        fn set(&self, token: Option<p::PersonToken>) {
            *self.held.lock().expect("one lock") = token;
        }
        fn asked(&self) -> Vec<String> {
            self.people.lock().expect("one lock").clone()
        }
    }

    impl Lender for StubLender {
        fn lend(&self) -> Option<p::Token> {
            self.factories.fetch_add(1, Ordering::Relaxed);
            None
        }
        fn person(&self, key: &p::PersonKey) -> Option<p::PersonToken> {
            self.people
                .lock()
                .expect("one lock")
                .push(key.as_str().to_string());
            self.held.lock().expect("one lock").clone()
        }
    }

    /// A person's token of the laws: no shape of a live one, an end
    /// `left` seconds on, and an account of its own.
    fn person_token(left: i64) -> p::PersonToken {
        let until = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("a clock")
            .as_secs() as i64
            + left;
        p::PersonToken {
            token: p::Token::new(p::Secret::new("law-person-token"), p::At::new(until)),
            who: p::AccountId::new("law-account"),
        }
    }

    /// The person of the laws, on the world and in the keys alike.
    const LAW_PERSON: &str = "law-person";

    /// One console connection over a FakeSite of a world that holds the
    /// law's person, and a site that lends through `keys`.
    fn served_person_site(keys: Arc<StubLender>) -> (Served, Arc<FakeSite>, AdapterSite) {
        let world = World::same_item().person(LAW_PERSON, "law-person");
        let site = Arc::new(FakeSite::new(&world));
        let served = Served::temp(site.clone() as Arc<dyn p::Site>).expect("the host is up");
        let caller = AdapterSite::connect_lending(served.env().1, Socket::Console, Ok(None), keys)
            .expect("the site connects");
        (served, site, caller)
    }

    /// A handle of the law's person on the identity port, asked of a
    /// site whose lender holds `token` at the open.
    fn open_person(caller: &AdapterSite, keys: &StubLender) -> Box<dyn p::Identity + Send> {
        keys.set(Some(person_token(3600)));
        caller
            .identity(
                &p::Actor::Person(p::PersonKey::new(LAW_PERSON)),
                p::Caller::new("test.person"),
            )
            .expect("the host opens the person's handle")
    }

    /// A call made as a person asks the lender at its own time and
    /// carries their credential: the factory's lender is never asked for
    /// such a call, and their own is asked once for the open and once
    /// for the call.
    #[test]
    fn a_persons_call_asks_their_token_at_each_call() {
        let keys = StubLender::with(None);
        let (_served, _site, caller) = served_person_site(keys.clone());
        let mut handle = open_person(&caller, &keys);
        let before = keys.asked().len();
        let got = handle.me();
        assert!(got.is_ok(), "the call rides their own credential: {got:?}");
        let asked = keys.asked();
        assert_eq!(
            asked.len(),
            before + 1,
            "the call asked the lender for the person's token"
        );
        assert!(
            asked.iter().all(|w| w == LAW_PERSON),
            "and asked for that person alone"
        );
    }

    /// With nothing of theirs to lend, a call of a person's handle
    /// answers `signed-out` and reaches the site no further than the
    /// open did.
    #[test]
    fn a_person_call_with_nothing_to_lend_answers_signed_out() {
        let keys = StubLender::with(None);
        let (_served, site, caller) = served_person_site(keys.clone());
        let mut handle = open_person(&caller, &keys);
        let before = site.meter().len();
        keys.set(None);
        let got = handle.me();
        assert!(
            matches!(got, Err(p::Outcome::SignedOut)),
            "no token to lend is the ports' own answer: {got:?}"
        );
        assert_eq!(site.meter().len(), before, "nothing of the call was sent");
    }

    /// A person's token past its end is not lent: the call answers
    /// `signed-out` with nothing sent, even though the lender holds it.
    #[test]
    fn a_person_token_past_its_end_is_not_lent() {
        let keys = StubLender::with(None);
        let (_served, site, caller) = served_person_site(keys.clone());
        let mut handle = open_person(&caller, &keys);
        let before = site.meter().len();
        keys.set(Some(person_token(-1)));
        let got = handle.me();
        assert!(
            matches!(got, Err(p::Outcome::SignedOut)),
            "a token past its end is no credential: {got:?}"
        );
        assert_eq!(site.meter().len(), before, "nothing of the call was sent");
    }

    /// A token with its end close is still good: less than the renewal
    /// margin of nine minutes left, and the call is made, lent as it
    /// stands and never renewed.
    #[test]
    fn a_person_token_near_its_end_is_still_lent() {
        let keys = StubLender::with(None);
        let (_served, site, caller) = served_person_site(keys.clone());
        let mut handle = open_person(&caller, &keys);
        // Six minutes: past no end, and far inside the renewal margin.
        keys.set(Some(person_token(360)));
        let got = handle.me();
        assert!(got.is_ok(), "close is not past: {got:?}");
        assert!(
            !site.meter().is_empty(),
            "the call was made under their token"
        );
    }

    /// A handle opened as the factory asks the lender for its token as
    /// ever, and never for a person's: the person question belongs to a
    /// person's handle alone.
    #[test]
    fn a_factory_handle_asks_no_person() {
        let keys = StubLender::with(Some(person_token(3600)));
        let (_served, _site, caller) = served_person_site(keys.clone());
        let mut handle = caller
            .identity(
                &p::Actor::Ours(p::Scope::Full),
                p::Caller::new("test.factory"),
            )
            .expect("the host opens the handle");
        let _ = handle.me();
        assert!(
            keys.asked().is_empty(),
            "a factory call never asks for a person's token"
        );
    }
}
