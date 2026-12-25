//! The tokens core lends the adapter host with each port call (spec
//! 10.4): a handle with its expiry, carried in the call's frame as
//! `token`, live while its call is, renewed only inside that call over the
//! caller's own connection, and dropped when the call ends. A later call
//! never uses it.
//!
//! The desk is one served connection's: it holds the connection's frames
//! each way, so the renewal question rides the call's own connection and
//! no other, and the handle of the call in flight, which only the thread
//! serving that call may take. Outside a call it has no token and asks
//! nothing. A renewal is asked at most once a call, its answer must be
//! in whole before the request it serves must leave, and it is taken only
//! where the new token clears the renewal window. An answer that had not
//! begun by then is read and put aside as the call ends, within the time
//! a callback is given; any other late answer closes the connection.
//! Every doubt is no token: the gate then sends nothing that needs one
//! (10.7). The secret of every token lent on the connection is watched
//! for in answers until the token expires; where the watch is full of
//! tokens still valid, a call is lent no token rather than one forgotten.
//!
//! A board call carries the caller's links the same way (10.2, `links`):
//! same-item, or the store's rows. The desk holds them while that call is
//! in flight, for the thread serving it alone, and `Desk::links` answers
//! the adapter's `Join` from them: from the rows alone, never by number.
//! Outside such a call there are none, and a read of them is unread.
//!
//! An open carries the factory's own account id, the bot id, the same way
//! (`bot`): the desk holds it while that call is in flight, for the thread
//! serving it alone, and `Desk::bot` answers the shim from it as the
//! handle opens. Outside such a call, or in one that carried none, there is
//! none, and no account is the factory's.
//!
//! A call that serves a person carries that person's token in place of the
//! factory's handle: the desk holds it while that call is in flight, for
//! the thread serving it alone, and `Desk::person` answers the host from
//! it as the call's entry begins. It is never renewed: a renewal is the
//! factory token's alone, and one asked for a person is refused. Its
//! secret is watched for in answers like every token lent on the
//! connection; a watch with no room for it leaves the call no credential,
//! and the person's call is then refused before it runs.

use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Read, Write};
use std::num::NonZeroU64;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::ThreadId;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tehas_ports::{
    At, BlueprintNo, Got, Links, Outcome, SameItem, Secret, TicketKey, Token, Unread,
};

use crate::caller::{ANSWER_WAIT, SEND_WAIT};
use crate::frame::{self, Body, Calls, Connection as Direction, Frame, Item, Kind};
use crate::room;
use crate::typed::{decode, encode};
use crate::words::{Cause, Keys, Stamp};

/// One served connection's token desk: the gate's keys while a call of
/// the connection is in flight, and nothing outside one.
#[derive(Clone)]
pub struct Desk {
    inner: Arc<Inner>,
}

struct Inner {
    /// A token with less than this left is renewed before it is given.
    renew: Duration,
    live: Mutex<Option<Live>>,
    line: Mutex<Option<Line>>,
    /// How long one frame may take to reach the caller.
    send: Duration,
    /// The tokens lent on the connection, each until it expires: an
    /// answer that carries one is refused.
    watch: Mutex<Vec<Token>>,
    /// The links of the call in flight, where it carried any.
    links: Mutex<Option<CallLinks>>,
    /// The bot id the call in flight carried, and the thread serving it.
    bot: Mutex<Option<(ThreadId, NonZeroU64)>>,
    /// What core sent with the call in flight beside its token, and the
    /// thread serving the call: the only one it is given to.
    stamp: Mutex<Option<(ThreadId, Stamp)>>,
    /// The person's token the call in flight carries, and the thread
    /// serving it: live while that call is, asked of nobody, renewed
    /// never, and dropped when the call ends.
    person: Mutex<Option<(ThreadId, Token)>>,
    /// The last cause the call in flight failed for on the upstream path.
    cause: Mutex<Option<Cause>>,
    /// The host's rule of a person's call refused the call in flight
    /// whole: no route of it is served to a person.
    unserved: AtomicBool,
    /// The number of the call in flight and the thread serving it: the
    /// holder's questions ride its callback frames.
    current: Mutex<Option<(ThreadId, u64)>>,
}

/// The most rows of links one board call carries: past it the caller
/// sends nothing and the host refuses the call.
const MAX_LINKS: usize = 2048;

/// The most tokens the desk watches for at once. Past it a call is lent
/// no token.
const WATCHED: usize = 64;

/// The least time an owed renewal answer is read for as its call ends,
/// though it was due before: one already come in whole is read then.
const SETTLE_FLOOR: Duration = Duration::from_millis(100);

/// The most bytes of one write, and the longest it waits for room: the
/// system counts the wait anew for each part it takes, so a write of a whole
/// long frame would keep no time.
const PIECE: usize = 64 * 1024;
const STALL: Duration = Duration::from_millis(500);

/// A token with less than this left is renewed before it is sent. 10.4,
/// as the adapter host's caps say: the desk's window and the gate's caps
/// read this one constant.
pub const RENEW: Duration = Duration::from_secs(540);

/// The links a board call carries (10.2): which blueprints each ticket's
/// approval covers, as the caller's store records them. The host joins a
/// board the adapter leaves to it through these alone, for that call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Book {
    /// Ticket and blueprint are one item, the same number both ways: the
    /// host answers as `SameItem` does.
    SameItem,
    /// The store's rows, each a ticket and a blueprint linked to it. They
    /// are the only truth: a ticket with no row has no blueprint, and a
    /// blueprint with no row no ticket, whatever their numbers.
    Rows(Vec<(TicketKey, BlueprintNo)>),
}

/// The links of the call in flight, and the thread serving it: the only
/// one they answer.
struct CallLinks {
    thread: ThreadId,
    table: Table,
}

/// A book as the desk reads it: the rows indexed both ways.
enum Table {
    SameItem,
    Rows {
        blueprints: HashMap<TicketKey, Vec<BlueprintNo>>,
        tickets: HashMap<BlueprintNo, TicketKey>,
    },
}

impl Table {
    fn of(book: Book) -> Table {
        match book {
            Book::SameItem => Table::SameItem,
            Book::Rows(rows) => {
                let mut blueprints: HashMap<TicketKey, Vec<BlueprintNo>> = HashMap::new();
                let mut tickets = HashMap::new();
                for (ticket, no) in rows {
                    blueprints.entry(ticket.clone()).or_default().push(no);
                    tickets.insert(no, ticket);
                }
                for nos in blueprints.values_mut() {
                    nos.sort_unstable();
                }
                Table::Rows {
                    blueprints,
                    tickets,
                }
            }
        }
    }
}

/// The links as a board call carries them: the word `same-item`, or a
/// list of rows, each the ticket as the ports' typed item writes it and
/// the blueprint's number. Past `MAX_LINKS` rows it is too large and
/// nothing is sent.
pub(crate) fn links_item(book: &Book) -> Result<Item, Outcome> {
    let rows = match book {
        Book::SameItem => return Ok(Item::Text(SAME_ITEM.to_string())),
        Book::Rows(rows) => rows,
    };
    if rows.len() > MAX_LINKS {
        return Err(Outcome::Unread(Unread::TooLarge));
    }
    let invalid = || Outcome::Refused(tehas_ports::Refusal::Invalid);
    rows.iter()
        .map(|(ticket, no)| {
            Ok(Item::Map(vec![
                ("ticket".to_string(), encode(ticket).map_err(|_| invalid())?),
                (
                    "blueprint".to_string(),
                    Item::Int(i64::try_from(no.get()).map_err(|_| invalid())?),
                ),
            ]))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Item::List)
}

/// The book `item` carries, or None where it does not read: another
/// word or shape, a row whose ticket is no ticket key or whose blueprint
/// is no number above 0, a blueprint linked twice, which the store's
/// table never holds, or more than `MAX_LINKS` rows.
pub(crate) fn links_of(item: &Item) -> Option<Book> {
    if item.text() == Some(SAME_ITEM) {
        return Some(Book::SameItem);
    }
    let rows = item.list()?;
    if rows.len() > MAX_LINKS {
        return None;
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let ticket: TicketKey = decode(row.get("ticket")?).ok()?;
        let no = BlueprintNo::new(u64::try_from(row.get("blueprint")?.int()?).ok()?)?;
        if !seen.insert(no) {
            return None;
        }
        out.push((ticket, no));
    }
    Some(Book::Rows(out))
}

/// The word of a book whose ticket and blueprint are one item.
const SAME_ITEM: &str = "same-item";

/// The handle of the call in flight.
struct Live {
    call: u64,
    id: u64,
    token: Token,
    /// The thread serving the call: the only one the handle is given to.
    thread: ThreadId,
    /// Whether the call asked its caller for a renewal already.
    renewed: bool,
}

/// One connection's frames each way.
struct Line {
    stream: UnixStream,
    out: Direction,
    in_bound: Direction,
    calls: Calls,
    /// How long one frame may take to reach the caller.
    send: Duration,
    /// A renewal, or a frame the caller did not take whole, left the
    /// connection out of step: it is closed after the call.
    broken: bool,
    /// A renewal whose answer had not begun in its time: the call it was
    /// asked in, and when its answer is due at the latest.
    owed: Option<(u64, Instant)>,
    /// Whether the caller has been asked for the App's assertion and for
    /// its client this connection: each holder question is asked once
    /// (#5179).
    asked_app: bool,
    asked_client: bool,
}

/// Why no whole frame came in its time.
enum Missed {
    /// Not a byte of it: the connection is still in step.
    Nothing,
    /// Part of it, or one that does not read: out of step.
    Broken,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// A handle as a frame carries it: its id, the token's secret and its
/// expiry. The caller writes it with the call and in a renewal's answer.
pub fn handle_item(id: u64, token: &Token) -> Item {
    Item::Map(vec![
        ("id".to_string(), Item::Int(i64::try_from(id).unwrap_or(-1))),
        (
            "secret".to_string(),
            Item::Text(token.secret.expose().to_string()),
        ),
        ("until".to_string(), Item::Int(token.until.secs())),
    ])
}

/// The handle `item` carries, or None where any part of it does not read.
pub(crate) fn handle_of(item: &Item) -> Option<(u64, Token)> {
    let id = u64::try_from(item.get("id")?.int()?).ok()?;
    let secret = item.get("secret")?.text()?;
    let until = item.get("until")?.int()?;
    (!secret.is_empty()).then(|| (id, Token::new(Secret::new(secret), At::new(until))))
}

/// A person's credential as a call frame carries it in place of the
/// factory's handle: the id the caller gave it, the token's secret and its
/// expiry, and the account the token was proved with at the sign-in. The
/// caller writes it for a handle opened as that person's; a frame that
/// carries it carries no `token`, and a renewal is never asked for it.
pub fn person_item(id: u64, token: &Token, who: &tehas_ports::AccountId) -> Item {
    Item::Map(vec![
        ("id".to_string(), Item::Int(i64::try_from(id).unwrap_or(-1))),
        (
            "secret".to_string(),
            Item::Text(token.secret.expose().to_string()),
        ),
        ("until".to_string(), Item::Int(token.until.secs())),
        ("who".to_string(), Item::Text(who.as_str().to_string())),
    ])
}

/// The person's credential `item` carries, or None where any part of it
/// does not read: an empty secret, an empty account, or a member that is
/// no number where one is named.
pub(crate) fn person_of(item: &Item) -> Option<(u64, Token, tehas_ports::AccountId)> {
    let id = u64::try_from(item.get("id")?.int()?).ok()?;
    let secret = item.get("secret")?.text()?;
    let until = item.get("until")?.int()?;
    let who = item.get("who")?.text()?;
    (!secret.is_empty() && !who.is_empty()).then(|| {
        (
            id,
            Token::new(Secret::new(secret), At::new(until)),
            tehas_ports::AccountId::new(who),
        )
    })
}

/// The port methods a person's token serves, as the port word and the
/// method word the call frame names: these alone are answered under a
/// lent person credential, on the console socket alone. They are what an
/// industry's workshop asks as a person: the person's own identity, the
/// project's facts, what a ticket is and who filed the recent ones, the ticket writes and change writes the press makes
/// under the person's own name, the three ticket writes a person asks of
/// their own hand: a part added, a target set, a target edited, and what
/// a person's own session asks of a change as a cycle does: its diff, the
/// ways the project lets it merge, a draft made or undone, and a merge
/// that sets its subject or drops its head. The last twenty-five are what the
/// container of a person's dev session asks through its forge.sock: an
/// issue read, found, opened, edited, answered and labelled, a change
/// listed, read, opened, edited and answered, the workflow runs listed
/// and read, the names of the labels, and what the reads of an issue and of
/// a change do not tell.
/// No method of the board stands here: its records hold the fields
/// `untold` names, and a board's handle has no `untold` to say that a
/// person's reads do not tell them.
/// Any other method of a person's handle is `Forbidden` before anything
/// is sent; I-P14 checks this list. A method here is allowed to be asked,
/// not promised an answer: the adapter host's own rule of a person's call
/// refuses whole one whose routes leave the instance or send a stored
/// document.
pub const PERSON_METHODS: [(&str, &str); 41] = [
    ("identity", "me"),
    ("code-host", "facts"),
    ("tickets", "what-is"),
    ("tickets", "filed-by"),
    ("ticket-writes", "file"),
    ("ticket-writes", "edit"),
    ("ticket-writes", "apply"),
    ("ticket-writes", "add-part"),
    ("ticket-writes", "set-target"),
    ("ticket-writes", "edit-target"),
    ("code-host-writes", "propose"),
    ("code-host-writes", "merge"),
    ("code-host", "diff"),
    ("code-host", "merge-ways"),
    ("code-host-writes", "set-draft"),
    ("code-host-writes", "merge-as"),
    ("blueprints", "blueprint"),
    ("blueprints", "comments"),
    ("blueprints", "search"),
    ("tickets", "ticket"),
    ("tickets", "recent"),
    ("tickets", "marks"),
    ("blueprint-writes", "open-blueprint"),
    ("blueprint-writes", "edit"),
    ("blueprint-writes", "comment"),
    ("ticket-writes", "mark"),
    ("ticket-writes", "unmark"),
    ("ticket-writes", "ensure-mark"),
    ("code-host", "change"),
    ("code-host", "changes"),
    ("code-host", "reviews"),
    ("code-host", "conversation"),
    ("code-host", "checks"),
    ("code-host-writes", "open-change"),
    ("code-host-writes", "edit-change"),
    ("code-host-writes", "comment-change"),
    ("runs", "recent"),
    ("runs", "run"),
    ("tickets", "label-names"),
    ("blueprints", "untold"),
    ("code-host", "untold"),
];

/// The one method that is no port method's own: a handle's open, which
/// carries its handle's credential like the calls it makes. The list
/// stands behind it: a person's handle opens on a port of the list
/// alone ([`opens_person`]), and then answers the list's methods and
/// nothing else.
pub const PERSON_OPEN: &str = "open";

/// The caller name of a forge.sock's supervisor. A handle it opens as a
/// person is a dev session's own.
pub const SESSION_CALLER: &str = "forge";

/// Whether a person's handle opens on `port`: a port of the list.
pub fn opens_person(port: &str) -> bool {
    PERSON_METHODS.iter().any(|(p, _)| *p == port)
}

/// The one entry of the adapter's route table that is not named as its
/// method: a blueprint's open, `blueprint-writes.open` there. It reads
/// like a handle's open and is not one: it is served because
/// `open-blueprint` is on the list, and no longer once it is not.
const ENTRY_OPEN: (&str, &str, &str) = ("blueprint-writes", "open", "open-blueprint");

/// Whether `(port, method)` is one of the methods a person's token
/// serves. A method word is read with its underscores as hyphens too, and
/// a blueprint's open by the table's own word for it (`blueprint-writes.open`),
/// so the entry word a table names a route by and the method word a frame
/// carries are one list's two spellings, not two lists. The open of a
/// handle is no method: [`opens_person`] rules it.
pub fn serves_person(port: &str, method: &str) -> bool {
    on_list(&PERSON_METHODS, port, method)
}

fn on_list(list: &[(&str, &str)], port: &str, method: &str) -> bool {
    let method = if (port, method) == (ENTRY_OPEN.0, ENTRY_OPEN.1) {
        ENTRY_OPEN.2
    } else {
        method
    };
    let fits = |m: &str| m == method || m == method.replace('_', "-");
    list.iter().any(|(p, m)| *p == port && fits(m))
}

impl Line {
    /// One frame in, waiting no longer than `wait` for its first byte.
    fn recv(&mut self, wait: Duration) -> Option<Frame> {
        self.stream.set_read_timeout(Some(wait)).ok()?;
        let mut head = [0u8; 4];
        self.stream.read_exact(&mut head).ok()?;
        let len = u32::from_be_bytes(head) as usize;
        if len > frame::MAX_FRAME {
            return None;
        }
        let mut buffer = vec![0u8; 4 + len];
        buffer[..4].copy_from_slice(&head);
        self.stream.read_exact(&mut buffer[4..]).ok()?;
        self.take(&buffer)
    }

    /// One frame in, whole by `by`, however its bytes are spread.
    fn recv_by(&mut self, by: Instant) -> Result<Frame, Missed> {
        let mut head = [0u8; 4];
        match self.fill_by(&mut head, by) {
            Ok(()) => {}
            Err(0) => return Err(Missed::Nothing),
            Err(_) => return Err(Missed::Broken),
        }
        let len = u32::from_be_bytes(head) as usize;
        if len > frame::MAX_FRAME {
            return Err(Missed::Broken);
        }
        let mut buffer = vec![0u8; 4 + len];
        buffer[..4].copy_from_slice(&head);
        self.fill_by(&mut buffer[4..], by)
            .map_err(|_| Missed::Broken)?;
        self.take(&buffer).ok_or(Missed::Broken)
    }

    /// `buf` filled by `by`: each read waits no longer than what is left.
    /// Err holds how many bytes came.
    fn fill_by(&mut self, buf: &mut [u8], by: Instant) -> Result<(), usize> {
        let mut n = 0;
        while n < buf.len() {
            let left = by.saturating_duration_since(Instant::now());
            if left.is_zero() || self.stream.set_read_timeout(Some(left)).is_err() {
                return Err(n);
            }
            match self.stream.read(&mut buf[n..]) {
                Ok(0) => return Err(n),
                Ok(k) => n += k,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(n),
            }
        }
        Ok(())
    }

    fn take(&mut self, buffer: &[u8]) -> Option<Frame> {
        let frame = frame::decode(buffer).ok()?;
        self.in_bound.take(&frame, &mut self.calls).ok()?;
        if frame.kind == Kind::Call && frame.body.text("method") == Some("drop") {
            // A drop is answered by nothing: no `end` will ever close
            // its call, so it closes on the line with the frame. The id
            // is free again, and the line holds no call that cannot end.
            self.calls.close(frame.call);
        }
        Some(frame)
    }

    fn send(&mut self, kind: Kind, call: u64, body: Body) -> Option<()> {
        let frame = Frame {
            v: frame::PROTOCOL_V,
            seq: self.out.next_seq(),
            call,
            kind,
            body,
        };
        self.out.take(&frame, &mut self.calls).ok()?;
        let bytes = frame::encode(&frame);
        // The bytes alone are held while the caller reads them.
        drop(frame);
        room::built();
        let by = Instant::now() + self.send;
        let sent = self.give_by(&bytes, by);
        self.broken |= sent.is_none();
        sent
    }

    /// `bytes` out, whole by `by`, however slowly the caller reads: the time
    /// is the frame's and not each write's, so one that takes a little at a
    /// time holds the connection no longer than one that takes nothing.
    fn give_by(&mut self, bytes: &[u8], by: Instant) -> Option<()> {
        for piece in bytes.chunks(PIECE) {
            let mut rest = piece;
            while !rest.is_empty() {
                let left = by.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return None;
                }
                self.stream.set_write_timeout(Some(left.min(STALL))).ok()?;
                match self.stream.write(rest) {
                    Ok(0) => return None,
                    Ok(n) => rest = &rest[n..],
                    Err(e)
                        if matches!(
                            e.kind(),
                            ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                        ) => {}
                    Err(_) => return None,
                }
            }
        }
        Some(())
    }

    /// The bytes of a stream as `chunk` frames, each within the profile's
    /// bound, waiting for the caller's `ack` when the credit is spent.
    fn stream(&mut self, call: u64, bytes: &[u8]) -> Option<()> {
        for chunk in bytes.chunks(frame::MAX_CHUNK) {
            while self.out.send_chunk(chunk.len()).is_err() {
                self.acked(call)?;
            }
            self.send(Kind::Chunk, call, Body::bytes(chunk.to_vec()))?;
        }
        // The last credit is owed before the end: every chunk is acked.
        while self.out.unacked() > 0 {
            self.acked(call)?;
        }
        Some(())
    }

    fn acked(&mut self, call: u64) -> Option<()> {
        let ack = self.recv(ANSWER_WAIT)?;
        if ack.kind != Kind::Ack || ack.call != call {
            return None;
        }
        self.out.ack();
        Some(())
    }

    /// The caller's fresh handle for the handle `id` of call `call`, asked
    /// on this connection and in whole by `by`: None where the caller
    /// refuses. An answer not begun by then is owed, and put aside as the
    /// call ends. Part of one, or one that is not the call's own
    /// callback, leaves the connection out of step.
    fn renew(&mut self, call: u64, id: u64, by: Instant) -> Option<(u64, Token)> {
        let ask = Body::map(vec![
            ("why".to_string(), Item::Text("token".to_string())),
            ("id".to_string(), Item::Int(i64::try_from(id).ok()?)),
        ]);
        if self.send(Kind::Callback, call, ask).is_none() {
            self.broken = true;
            return None;
        }
        let due = Instant::now() + ANSWER_WAIT;
        match self.recv_by(by.min(due)) {
            Ok(f) if f.kind == Kind::Callback && f.call == call => handle_of(&f.body.item_of()),
            Err(Missed::Nothing) => {
                self.owed = Some((call, due));
                None
            }
            _ => {
                self.broken = true;
                None
            }
        }
    }

    /// The caller's answer to the holder question `why` of call `call`,
    /// asked on this connection and in whole by `by`: None where the
    /// caller refuses, and where this connection has asked the same
    /// question once already. Each holder question is asked once a call,
    /// inside a credential call alone (tehas-app/tehas-factory#5179);
    /// an answer not begun by its time is owed, and put aside as the
    /// call ends. Part of one, or one that is not the call's own
    /// callback, leaves the connection out of step.
    fn holder(&mut self, call: u64, why: &str, by: Instant) -> Option<Item> {
        let asked = if why == "app" {
            &mut self.asked_app
        } else {
            &mut self.asked_client
        };
        if std::mem::replace(asked, true) {
            return None;
        }
        let ask = Body::map(vec![("why".to_string(), Item::Text(why.to_string()))]);
        if self.send(Kind::Callback, call, ask).is_none() {
            self.broken = true;
            return None;
        }
        let due = Instant::now() + ANSWER_WAIT;
        match self.recv_by(by.min(due)) {
            Ok(f) if f.kind == Kind::Callback && f.call == call => {
                if crate::credential::is_refused(&f.body) {
                    return None;
                }
                Some(f.body.item_of())
            }
            Err(Missed::Nothing) => {
                self.owed = Some((call, due));
                None
            }
            _ => {
                self.broken = true;
                None
            }
        }
    }

    /// The answer of a renewal owed, read and put aside by the time it
    /// was due, or within a short floor where the call ended after that,
    /// so an answer already come is read; none by then leaves the
    /// connection out of step.
    fn settle(&mut self) {
        if let Some((call, due)) = self.owed.take() {
            let by = due.max(Instant::now() + SETTLE_FLOOR);
            let answered = self
                .recv_by(by)
                .is_ok_and(|f| f.kind == Kind::Callback && f.call == call);
            self.broken |= !answered;
        }
    }
}

impl Desk {
    /// The desk of one connection, renewing a token with less than
    /// `renew` left.
    pub fn new(renew: Duration) -> Desk {
        Desk::sending(renew, SEND_WAIT)
    }

    /// As [`Desk::new`], each frame out within `send`. A law sets a short
    /// one.
    pub(crate) fn sending(renew: Duration, send: Duration) -> Desk {
        Desk {
            inner: Arc::new(Inner {
                renew,
                send,
                live: Mutex::new(None),
                line: Mutex::new(None),
                watch: Mutex::new(Vec::new()),
                links: Mutex::new(None),
                bot: Mutex::new(None),
                stamp: Mutex::new(None),
                person: Mutex::new(None),
                cause: Mutex::new(None),
                unserved: AtomicBool::new(false),
                current: Mutex::new(None),
            }),
        }
    }

    /// The connection this desk serves, from its first frame. Part of
    /// the line's own protocol, next to `open`, `recv` and `detach`:
    /// the host attaches the accepted stream, and a law that runs a
    /// call over a real line attaches its own paired end (the rig of
    /// tehas-app/tehas-factory#5533 does that, and nothing stands
    /// aside for it).
    pub fn attach(&self, stream: UnixStream) {
        *lock(&self.inner.line) = Some(Line {
            stream,
            out: Direction::new(),
            in_bound: Direction::new(),
            calls: Calls::new(),
            send: self.inner.send,
            broken: false,
            owed: None,
            asked_app: false,
            asked_client: false,
        });
    }

    /// The connection is over: its line is closed here.
    pub(crate) fn detach(&self) {
        *lock(&self.inner.line) = None;
    }

    /// `f` over the connection's line; None where none is attached.
    fn line<R>(&self, f: impl FnOnce(&mut Line) -> Option<R>) -> Option<R> {
        lock(&self.inner.line).as_mut().and_then(f)
    }

    /// One frame in, waiting no longer than `wait` for its first byte.
    pub(crate) fn recv(&self, wait: Duration) -> Option<Frame> {
        self.line(|line| line.recv(wait))
    }

    pub(crate) fn send(&self, kind: Kind, call: u64, body: Body) -> Option<()> {
        self.line(|line| line.send(kind, call, body))
    }

    /// The bytes of a stream as `chunk` frames, each acked.
    pub(crate) fn stream(&self, call: u64, bytes: &[u8]) -> Option<()> {
        self.line(|line| line.stream(call, bytes))
    }

    /// Whether a renewal left the connection out of step.
    pub(crate) fn broken(&self) -> bool {
        lock(&self.inner.line).as_ref().is_some_and(|l| l.broken)
    }

    /// Call `call` is in flight on this thread, with the handle it lent,
    /// none where the watch has no room for its token, and what core sent
    /// with it beside the token. Its links and its bot id, where it
    /// carried them, are the call's whatever its token. Its person token,
    /// where the call carried one, is the call's too: watched like every
    /// lent token, and none where the watch has no room for it. Part of
    /// the line's own protocol beside `attach`: the host opens a call as
    /// it dispatches it, and a law that runs one opens its own.
    pub fn open(
        &self,
        call: u64,
        lent: Option<(u64, Token)>,
        links: Option<Book>,
        bot: Option<NonZeroU64>,
        stamp: Stamp,
        person: Option<Token>,
    ) {
        *lock(&self.inner.links) = links.map(|book| CallLinks {
            thread: std::thread::current().id(),
            table: Table::of(book),
        });
        *lock(&self.inner.bot) = bot.map(|id| (std::thread::current().id(), id));
        *lock(&self.inner.stamp) = Some((std::thread::current().id(), stamp));
        *lock(&self.inner.cause) = None;
        self.inner.unserved.store(false, Ordering::SeqCst);
        *lock(&self.inner.current) = Some((std::thread::current().id(), call));
        let person = person.filter(|token| self.watch(token));
        *lock(&self.inner.person) = person.map(|token| (std::thread::current().id(), token));
        let lent = lent.filter(|(_, token)| self.watch(token));
        *lock(&self.inner.live) = lent.map(|(id, token)| Live {
            call,
            id,
            token,
            thread: std::thread::current().id(),
            renewed: false,
        });
    }

    /// `token` is watched for until it expires: false, with nothing
    /// forgotten, where the watch is full of tokens still valid.
    fn watch(&self, token: &Token) -> bool {
        let now = now_secs();
        let mut watch = lock(&self.inner.watch);
        watch.retain(|t| t.until.secs() > now);
        let same = watch
            .iter_mut()
            .find(|t| t.secret.expose() == token.secret.expose());
        if let Some(t) = same {
            if token.until.secs() > t.until.secs() {
                *t = token.clone();
            }
            return true;
        }
        if watch.len() >= WATCHED {
            return false;
        }
        watch.push(token.clone());
        true
    }

    /// The call in flight ended: its handle, its person token and its
    /// stamp are dropped, and the answer of a renewal it owes is put
    /// aside. The last cause it failed for on the upstream path, if any.
    pub(crate) fn close(&self) -> Option<Cause> {
        *lock(&self.inner.live) = None;
        *lock(&self.inner.links) = None;
        *lock(&self.inner.bot) = None;
        *lock(&self.inner.stamp) = None;
        *lock(&self.inner.person) = None;
        *lock(&self.inner.current) = None;
        let cause = lock(&self.inner.cause).take();
        self.line(|line| {
            line.settle();
            Some(())
        });
        cause
    }

    /// The host's rule of a person's call refused the call in flight whole,
    /// before anything of it was sent: kept until the next call opens.
    pub fn refused_person(&self) {
        self.inner.unserved.store(true, Ordering::SeqCst);
    }

    /// Whether [`Desk::refused_person`] was said of the last call opened.
    pub fn person_refused(&self) -> bool {
        self.inner.unserved.load(Ordering::SeqCst)
    }

    /// The holder question `why` of the call in flight, asked on its own
    /// connection and in whole by `by`: None outside a call and on
    /// another thread than the call's. Each kind is asked once.
    fn holder(&self, why: &str, by: Instant) -> Option<Item> {
        let me = std::thread::current().id();
        let call = lock(&self.inner.current)
            .as_ref()
            .filter(|(thread, _)| *thread == me)
            .map(|(_, call)| *call)?;
        self.line(|line| line.holder(call, why, by))
    }

    /// Whether this thread serves the call in flight.
    fn serving(&self) -> bool {
        let me = std::thread::current().id();
        lock(&self.inner.stamp)
            .as_ref()
            .is_some_and(|(thread, _)| *thread == me)
    }

    /// The person's token of the call in flight, as the host reads it
    /// when an entry begins: what the call carried, on the thread
    /// serving it. Outside such a call, on another thread, or in a call
    /// that carried none, it is None. A person's token is never renewed:
    /// the desk asks nothing for it, ever.
    pub fn person(&self) -> Option<Token> {
        let me = std::thread::current().id();
        lock(&self.inner.person)
            .as_ref()
            .filter(|(thread, _)| *thread == me)
            .map(|(_, token)| token.clone())
    }
}

impl Desk {
    /// The links of the call in flight, as the adapter's `Join` reads
    /// them: what the call carried, on the thread serving it. Outside
    /// such a call, on another thread, or in a call that carried none,
    /// every read is `Unread(Inconsistent)`.
    pub fn links(&self) -> Arc<dyn Links> {
        Arc::new(DeskLinks(self.clone()))
    }
}

/// Where the shim reads the factory's own account id, the bot id, as a
/// handle opens: the caller's word for the call in flight. A bot whose id
/// it is reads as `Ours` on that handle, and nothing else does; None
/// makes no account ours (`cross::from::account`).
pub trait BotId: Send + Sync {
    fn bot_id(&self) -> Option<NonZeroU64>;
}

/// A bot id given outright, the same for every handle.
impl BotId for Option<NonZeroU64> {
    fn bot_id(&self) -> Option<NonZeroU64> {
        *self
    }
}

impl Desk {
    /// The bot id of the call in flight, as the shim reads it when a
    /// handle opens: what the call carried, on the thread serving it.
    /// Outside such a call, on another thread, or in a call that carried
    /// none, it is None.
    pub fn bot(&self) -> Arc<dyn BotId> {
        Arc::new(DeskBot(self.clone()))
    }
}

/// The bot id of a desk's call in flight.
struct DeskBot(Desk);

impl BotId for DeskBot {
    fn bot_id(&self) -> Option<NonZeroU64> {
        let me = std::thread::current().id();
        lock(&self.0.inner.bot)
            .as_ref()
            .filter(|(thread, _)| *thread == me)
            .map(|(_, id)| *id)
    }
}

/// The links of a desk's call in flight.
struct DeskLinks(Desk);

impl DeskLinks {
    fn read<R>(&self, f: impl FnOnce(&Table) -> Got<R>) -> Got<R> {
        let me = std::thread::current().id();
        let links = lock(&self.0.inner.links);
        match links.as_ref().filter(|l| l.thread == me) {
            Some(l) => f(&l.table),
            None => Err(Outcome::Unread(Unread::Inconsistent)),
        }
    }
}

impl Links for DeskLinks {
    fn blueprints_of(&self, ticket: &TicketKey) -> Got<Vec<BlueprintNo>> {
        self.read(|table| match table {
            Table::SameItem => SameItem.blueprints_of(ticket),
            Table::Rows { blueprints, .. } => {
                Ok(blueprints.get(ticket).cloned().unwrap_or_default())
            }
        })
    }

    fn ticket_of(&self, blueprint: BlueprintNo) -> Got<Option<TicketKey>> {
        self.read(|table| match table {
            Table::SameItem => SameItem.ticket_of(blueprint),
            Table::Rows { tickets, .. } => Ok(tickets.get(&blueprint).cloned()),
        })
    }
}

impl Keys for Desk {
    /// The token of the call in flight, renewed over its own connection
    /// first when less than the renewal time is left. None outside a call
    /// and on another thread than the call's. None too, asking nothing,
    /// where no time is left before `by`. A renewal is asked once a call
    /// and its answer must be in whole by `by`; one refused, unanswered in
    /// time, bringing a token that does not clear the renewal window, or
    /// one the watch has no room for drops the handle: the gate then
    /// sends nothing.
    fn factory(&mut self, _call: &str, by: Instant) -> Option<Token> {
        let me = std::thread::current().id();
        // The round trip is made without the handle's lock: the watch
        // and the other threads' questions are never held behind it.
        let (call, id) = {
            let mut live = lock(&self.inner.live);
            let l = live.as_ref().filter(|l| l.thread == me)?;
            if self.clears(&l.token) {
                return Some(l.token.clone());
            }
            if l.renewed {
                *live = None;
                return None;
            }
            (l.call, l.id)
        };
        let left = by.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let fresh = self.line(|line| line.renew(call, id, by));
        let mut live = lock(&self.inner.live);
        // Only this thread opens and closes the call, so it is still the
        // one in flight; the check keeps that true if it ever is not.
        let l = live.as_mut().filter(|l| l.call == call && l.thread == me)?;
        l.renewed = true;
        let fresh = fresh.filter(|(_, t)| self.clears(t) && self.watch(t));
        let Some((id, token)) = fresh else {
            *live = None;
            return None;
        };
        l.id = id;
        l.token = token.clone();
        Some(token)
    }

    /// The App's assertion, asked of the call's caller over its own
    /// connection, once a call and inside a credential call alone:
    /// None outside a call, on another thread than the call's, where
    /// the caller has no holder, and where it refuses (#5179).
    fn app(&mut self, by: Instant) -> Option<Token> {
        self.holder("app", by)
            .and_then(|item| crate::credential::of_app_answer(&item))
    }

    /// The App's client, asked of the call's caller as the assertion
    /// is: the exchange row alone reads it (#5179).
    fn client(&mut self, by: Instant) -> Option<tehas_ports::Client> {
        self.holder("client", by)
            .and_then(|item| crate::credential::of_client_answer(&item))
    }

    /// What core sent with the call in flight: nothing outside a call and
    /// on another thread than the call's.
    fn stamp(&self) -> Stamp {
        let me = std::thread::current().id();
        lock(&self.inner.stamp)
            .as_ref()
            .filter(|(thread, _)| *thread == me)
            .map(|(_, stamp)| stamp.clone())
            .unwrap_or_default()
    }

    /// Kept as the call's last cause, on the call's own thread alone.
    fn failed(&mut self, cause: Cause) {
        if self.serving() {
            *lock(&self.inner.cause) = Some(cause);
        }
    }

    fn secret_in(&self, bytes: &[u8]) -> bool {
        let now = now_secs();
        let live = lock(&self.inner.live).as_ref().map(|l| l.token.clone());
        let person = lock(&self.inner.person).as_ref().map(|(_, t)| t.clone());
        let watch = lock(&self.inner.watch);
        let secrets: Vec<&[u8]> = live
            .iter()
            .chain(person.iter())
            .chain(watch.iter().filter(|t| t.until.secs() > now))
            .map(|t| t.secret.expose().as_bytes())
            .collect();
        holds_any(bytes, &secrets)
    }

    fn longest_secret(&self) -> usize {
        let now = now_secs();
        let live = lock(&self.inner.live)
            .as_ref()
            .map(|l| l.token.secret.expose().len());
        let person = lock(&self.inner.person)
            .as_ref()
            .map(|(_, t)| t.secret.expose().len());
        let watch = lock(&self.inner.watch);
        live.into_iter()
            .chain(person)
            .chain(
                watch
                    .iter()
                    .filter(|t| t.until.secs() > now)
                    .map(|t| t.secret.expose().len()),
            )
            .max()
            .unwrap_or(0)
    }
}

/// Whether `bytes` hold any of `secrets`, empty ones aside: one pass over
/// `bytes` for each length the secrets have, a rolling hash of the window
/// looked up among the hashes of all the secrets of that length at once,
/// and a hit compared whole.
fn holds_any(bytes: &[u8], secrets: &[&[u8]]) -> bool {
    const BASE: u64 = 257;
    // A window's hash is looked up only where its low bits are of a hash
    // wanted: most windows end there.
    const SEEN: usize = 1 << 12;
    let hash = |s: &[u8]| {
        s.iter().fold(0u64, |h, b| {
            h.wrapping_mul(BASE).wrapping_add(u64::from(*b))
        })
    };
    let mut lengths: Vec<usize> = secrets
        .iter()
        .map(|s| s.len())
        .filter(|n| (1..=bytes.len()).contains(n))
        .collect();
    lengths.sort_unstable();
    lengths.dedup();
    for n in lengths {
        let mut want: Vec<(u64, &[u8])> = secrets
            .iter()
            .filter(|s| s.len() == n)
            .map(|s| (hash(s), *s))
            .collect();
        want.sort_unstable();
        let mut seen = vec![false; SEEN];
        for (h, _) in &want {
            seen[*h as usize % SEEN] = true;
        }
        let top = (1..n).fold(1u64, |p, _| p.wrapping_mul(BASE));
        let mut h = hash(&bytes[..n]);
        let mut i = 0;
        loop {
            if seen[h as usize % SEEN] {
                let from = want.partition_point(|(k, _)| *k < h);
                let hit = want[from..]
                    .iter()
                    .take_while(|(k, _)| *k == h)
                    .any(|(_, s)| &bytes[i..i + n] == *s);
                if hit {
                    return true;
                }
            }
            if i + n == bytes.len() {
                break;
            }
            h = h
                .wrapping_sub(u64::from(bytes[i]).wrapping_mul(top))
                .wrapping_mul(BASE)
                .wrapping_add(u64::from(bytes[i + n]));
            i += 1;
        }
    }
    false
}

impl Desk {
    /// Whether `token` has at least the renewal time left.
    fn clears(&self, token: &Token) -> bool {
        let renew = i64::try_from(self.inner.renew.as_secs()).unwrap_or(i64::MAX);
        token.until.secs().saturating_sub(now_secs()) >= renew
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(secret: &str) -> Token {
        Token::new(Secret::new(secret), At::new(now_secs() + 3600))
    }

    /// The watch is read in one pass over an answer, however many tokens
    /// it holds: 64 tokens against an answer of the largest size a gate
    /// takes, 16 MiB, in less than 8 times the time of one token, where
    /// a pass for each token takes 64 times. The least of three runs of
    /// each, taken in turn, so both meet the same load. A token at the
    /// answer's very end, or at its start, is found.
    #[test]
    fn a_full_watch_reads_a_large_answer_in_one_pass() {
        let desk = Desk::new(Duration::from_secs(540));
        let one = Desk::new(Duration::from_secs(540));
        let secrets: Vec<String> = (0..64).map(|n| format!("ghs_{n:036}")).collect();
        for s in &secrets {
            assert!(desk.watch(&token(s)));
        }
        assert!(one.watch(&token(&secrets[0])));
        let mut answer = vec![b'g'; 16 << 20];
        let (mut alone, mut all) = (Duration::MAX, Duration::MAX);
        for _ in 0..3 {
            let at = Instant::now();
            assert!(!one.secret_in(&answer));
            alone = alone.min(at.elapsed());
            let at = Instant::now();
            assert!(!desk.secret_in(&answer));
            all = all.min(at.elapsed());
        }
        assert!(all < alone * 8, "{alone:?} for one, {all:?} for 64");
        let last = secrets[63].as_bytes();
        let end = answer.len() - last.len();
        answer[end..].copy_from_slice(last);
        assert!(desk.secret_in(&answer));
        assert!(desk.secret_in(secrets[0].as_bytes()));
        assert!(!desk.secret_in(&last[1..]));
        assert!(!desk.secret_in(b""));
    }

    /// The links are the call's alone: outside a call, on another thread
    /// than the call's, and in a later call that carried none, a read is
    /// `Unread(Inconsistent)`, never an answer by number. In the call,
    /// rows answer from the rows alone, and same-item as `SameItem`.
    #[test]
    fn links_are_the_calls_alone() {
        use std::num::NonZeroU64;
        use tehas_ports::{KeyText, Outcome, Unread};
        let desk = Desk::new(Duration::from_secs(540));
        let links = desk.links();
        let unread = Outcome::Unread(Unread::Inconsistent);
        let seven = TicketKey::Number(NonZeroU64::new(7).unwrap());
        let key = TicketKey::Key(KeyText::new("PROJ-7").unwrap());
        let no = |n| BlueprintNo::new(n).unwrap();
        assert_eq!(links.blueprints_of(&seven), Err(unread.clone()), "outside");
        assert_eq!(links.ticket_of(no(7)), Err(unread.clone()), "outside");
        desk.open(
            1,
            None,
            Some(Book::Rows(vec![(key.clone(), no(12))])),
            None,
            Stamp::default(),
            None,
        );
        assert_eq!(links.blueprints_of(&key), Ok(vec![no(12)]));
        assert_eq!(links.blueprints_of(&seven), Ok(vec![]), "not by number");
        assert_eq!(links.ticket_of(no(12)), Ok(Some(key.clone())));
        assert_eq!(links.ticket_of(no(7)), Ok(None), "not by number");
        let other = desk.links();
        let theirs = std::thread::spawn(move || other.ticket_of(BlueprintNo::new(12).unwrap()))
            .join()
            .unwrap();
        assert_eq!(theirs, Err(unread.clone()), "another thread");
        desk.close();
        assert_eq!(
            links.ticket_of(no(12)),
            Err(unread.clone()),
            "after the call"
        );
        desk.open(2, None, None, None, Stamp::default(), None);
        assert_eq!(
            links.blueprints_of(&key),
            Err(unread.clone()),
            "a call of none"
        );
        assert_eq!(
            links.ticket_of(no(12)),
            Err(unread.clone()),
            "a call of none"
        );
        desk.close();
        desk.open(3, None, Some(Book::SameItem), None, Stamp::default(), None);
        assert_eq!(links.blueprints_of(&seven), Ok(vec![no(7)]));
        assert_eq!(links.ticket_of(no(7)), Ok(Some(seven)));
        assert_eq!(links.blueprints_of(&key), Ok(vec![]));
        desk.close();
    }

    /// The bot id is the call's alone: outside a call, on another thread
    /// than the call's, and in a later call that carried none, there is
    /// none.
    #[test]
    fn the_bot_id_is_the_calls_alone() {
        use std::num::NonZeroU64;
        let desk = Desk::new(Duration::from_secs(540));
        let bot = desk.bot();
        let id = NonZeroU64::new(42);
        assert_eq!(bot.bot_id(), None, "outside");
        desk.open(1, None, None, id, Stamp::default(), None);
        assert_eq!(bot.bot_id(), id);
        let other = desk.bot();
        let theirs = std::thread::spawn(move || other.bot_id()).join().unwrap();
        assert_eq!(theirs, None, "another thread");
        desk.close();
        assert_eq!(bot.bot_id(), None, "after the call");
        desk.open(2, None, None, None, Stamp::default(), None);
        assert_eq!(bot.bot_id(), None, "a call of none");
        desk.close();
    }

    /// What came of a long `end` to a caller that `reads`, how long it took,
    /// and whether the connection is to be closed. The caller stays connected
    /// until the host is done, or for ten seconds more.
    fn long_end(
        send: Duration,
        reads: impl FnOnce(&mut UnixStream) + Send,
    ) -> (bool, Duration, bool) {
        let (ours, mut theirs) = UnixStream::pair().expect("a pair");
        let desk = Desk::sending(RENEW, send);
        desk.attach(ours);
        let mut calls = Calls::new();
        let call = Frame {
            v: frame::PROTOCOL_V,
            seq: 0,
            call: 1,
            kind: Kind::Call,
            body: Body::map(vec![]),
        };
        Direction::new()
            .take(&call, &mut calls)
            .expect("in profile");
        theirs.write_all(&frame::encode(&call)).expect("the call");
        // The host closes nothing here: a read of a caller let go ends too.
        let some_time = Some(Duration::from_millis(200));
        theirs.set_read_timeout(some_time).expect("a time");
        desk.recv(Duration::from_secs(5)).expect("the call arrives");
        let words = Item::Text("w".repeat(8 << 20));
        let end = Body::map(vec![("answer".to_string(), words)]);
        let (done, over) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|s| {
            s.spawn(move || {
                reads(&mut theirs);
                let _ = over.recv_timeout(Duration::from_secs(10));
            });
            let began = Instant::now();
            let sent = desk.send(Kind::End, 1, end).is_some();
            let took = began.elapsed();
            drop(done);
            (sent, took, desk.broken())
        })
    }

    /// A caller that never reads its answer loses the connection when the
    /// frame's time is over.
    #[test]
    fn a_caller_that_never_reads_is_let_go() {
        let (sent, took, broken) = long_end(Duration::from_secs(1), |_| {});
        assert!(!sent && broken);
        assert!(took < Duration::from_secs(5), "{took:?}");
    }

    /// One that takes a little at a time has the same time and no more.
    #[test]
    fn a_caller_that_reads_in_drips_is_let_go_as_soon() {
        let (sent, took, broken) = long_end(Duration::from_secs(1), |theirs| {
            let mut some = vec![0; 32 * 1024];
            for _ in 0..60 {
                let _ = theirs.read(&mut some);
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        assert!(!sent && broken);
        assert!(took < Duration::from_secs(4), "{took:?}");
    }

    /// A slow caller that reads all of it has the whole frame.
    #[test]
    fn a_slow_caller_has_the_whole_answer() {
        let mut got = 0;
        let (sent, _, broken) = long_end(Duration::from_secs(20), |theirs| {
            std::thread::sleep(Duration::from_millis(1200));
            let mut some = vec![0; 1 << 20];
            while got < 8 << 20 {
                got += theirs.read(&mut some).expect("the bytes come");
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        assert!(sent && !broken);
    }

    /// Many drops on one connection leave no call in flight: a drop is
    /// answered by nothing, so its call closes on the line with its
    /// frame, and its id is free for the caller to use again.
    #[test]
    fn a_drop_closes_its_call_on_the_line() {
        let (ours, mut theirs) = UnixStream::pair().expect("a pair");
        let desk = Desk::new(Duration::from_secs(540));
        desk.attach(ours);
        let mut out = Direction::new();
        let mut calls = Calls::new();
        const N: u64 = 64;
        for n in 0..N {
            let body = Body::map(vec![
                ("port".to_string(), Item::Text("tickets".to_string())),
                ("method".to_string(), Item::Text("drop".to_string())),
                ("handle".to_string(), Item::Int(n as i64)),
            ]);
            let frame = Frame {
                v: frame::PROTOCOL_V,
                seq: out.next_seq(),
                call: n,
                kind: Kind::Call,
                body,
            };
            out.take(&frame, &mut calls).expect("in profile");
            theirs
                .write_all(&frame::encode(&frame))
                .expect("the frame goes out");
        }
        for _ in 0..N {
            let frame = desk.recv(Duration::from_secs(5)).expect("the drop arrives");
            assert_eq!(frame.kind, Kind::Call, "a drop rides the call frame");
        }
        let line = lock(&desk.inner.line);
        let line = line.as_ref().expect("the line is attached");
        for n in 0..N {
            assert!(
                !line.calls.has(n),
                "the drop's call {n} left nothing in flight"
            );
        }
    }

    /// A person's credential writes as it reads: its id, secret, end and
    /// account. One with no secret, no account, or a member that is no
    /// number where one is named reads as nothing.
    #[test]
    fn a_person_credential_reads_back_as_it_was_written() {
        use tehas_ports::AccountId;
        let token = Token::new(Secret::new("prson-tok-1"), At::new(4_000_000_000));
        let who = AccountId::new("42");
        let item = person_item(3, &token, &who);
        let (id, read, account) = person_of(&item).expect("the item reads back");
        assert_eq!((id, account), (3, who));
        assert_eq!(read.secret.expose(), "prson-tok-1");
        assert_eq!(read.until.secs(), 4_000_000_000);
        let missing = |entries: Vec<(&str, Item)>| {
            Item::Map(
                entries
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v))
                    .collect(),
            )
        };
        assert!(person_of(&missing(vec![])).is_none(), "no members");
        for entries in [
            vec![
                ("id", Item::Int(1)),
                ("secret", Item::Text(String::new())),
                ("until", Item::Int(9)),
                ("who", Item::Text("42".into())),
            ],
            vec![
                ("id", Item::Int(1)),
                ("secret", Item::Text("s".into())),
                ("until", Item::Int(9)),
                ("who", Item::Text(String::new())),
            ],
            vec![
                ("id", Item::Text("1".into())),
                ("secret", Item::Text("s".into())),
                ("until", Item::Int(9)),
                ("who", Item::Text("42".into())),
            ],
            vec![
                ("id", Item::Int(1)),
                ("secret", Item::Text("s".into())),
                ("who", Item::Text("42".into())),
            ],
        ] {
            assert!(person_of(&missing(entries)).is_none(), "a part is none");
        }
    }

    /// The methods a person's dev session joined for its forge.sock: each
    /// for one line of the container's code host command.
    const OF_A_SESSION: [(&str, &str); 25] = [
        ("blueprints", "blueprint"),
        ("blueprints", "comments"),
        ("blueprints", "search"),
        ("tickets", "ticket"),
        ("tickets", "recent"),
        ("tickets", "marks"),
        ("blueprint-writes", "open-blueprint"),
        ("blueprint-writes", "edit"),
        ("blueprint-writes", "comment"),
        ("ticket-writes", "mark"),
        ("ticket-writes", "unmark"),
        ("ticket-writes", "ensure-mark"),
        ("code-host", "change"),
        ("code-host", "changes"),
        ("code-host", "reviews"),
        ("code-host", "conversation"),
        ("code-host", "checks"),
        ("code-host-writes", "open-change"),
        ("code-host-writes", "edit-change"),
        ("code-host-writes", "comment-change"),
        ("runs", "recent"),
        ("runs", "run"),
        ("tickets", "label-names"),
        ("blueprints", "untold"),
        ("code-host", "untold"),
    ];

    /// The list is served and nothing else is: a frame's method
    /// word and a table's entry word name the same method, and no other
    /// port and method pair passes.
    #[test]
    fn the_listed_methods_are_the_only_ones_a_person_serves() {
        for (port, method) in PERSON_METHODS {
            assert!(serves_person(port, method), "{port}.{method}");
            let entry = method.replace('-', "_");
            assert!(serves_person(port, &entry), "{port}.{entry}");
        }
        for (port, method) in OF_A_SESSION {
            assert!(serves_person(port, method), "{port}.{method}");
        }
        assert_eq!(PERSON_METHODS.len(), 16 + OF_A_SESSION.len(), "no more");
        for (port, method) in [
            ("tickets", "list"),
            ("tickets", "search"),
            ("tickets", "history"),
            ("tickets", "notes"),
            ("tickets", "add-part"),
            ("tickets", "set-target"),
            ("tickets", "edit-target"),
            ("ticket-writes", "close"),
            ("ticket-writes", "note"),
            ("ticket-writes", "ticket"),
            ("blueprints", "delta"),
            ("blueprint-writes", "open"),
            ("blueprint-writes", "blueprint"),
            ("blueprint-writes", "edit-comment"),
            ("code-host", "file"),
            ("code-host", "remote"),
            ("code-host-writes", "change"),
            ("code-host-writes", "mark-change"),
            ("code-host-writes", "close-change"),
            ("code-host-writes", "tag"),
            ("identity", "standing"),
            ("board", "work-item"),
            ("board", "work_item"),
            ("board", "work-items"),
            ("board", "open-work"),
            ("board", "open"),
            ("runs", "runs"),
            ("runs", "take-reports"),
            ("site", "meter"),
            ("credential", "mint"),
            ("mint", "cycle"),
            ("identity", "me "),
            ("identity ", "me"),
            ("", "open"),
            ("site", "open"),
            ("credential", "open"),
            ("mint", "open"),
        ] {
            // The table's word for a blueprint's open, and no handle's.
            let served = (port, method) == ("blueprint-writes", "open");
            assert_eq!(serves_person(port, method), served, "{port}.{method}");
        }
        // A handle's open stands where its port does: no port off the
        // list opens at all.
        for port in ["tickets", "ticket-writes", "blueprints", "runs"] {
            assert!(opens_person(port), "a person opens {port}");
        }
        for port in ["site", "board", "mint", "credential", ""] {
            assert!(!opens_person(port), "a port of none: {port}");
        }
    }

    /// No method of the board is a person's: its records hold a text's last
    /// edit and what a change closes, which a person's reads may not tell,
    /// and its handle has no `untold` to say so.
    #[test]
    fn no_method_of_the_board_is_a_persons() {
        let board: Vec<_> = PERSON_METHODS.iter().filter(|r| r.0 == "board").collect();
        assert!(board.is_empty(), "{board:?}");
        assert!(!opens_person("board"));
    }

    /// The table's `blueprint-writes.open` is a blueprint's open by another
    /// word: served because `open-blueprint` is on the list, and not once
    /// it is off it, whatever else of the port stays.
    #[test]
    fn the_tables_open_of_a_blueprint_goes_with_the_method_it_names() {
        assert!(on_list(&PERSON_METHODS, "blueprint-writes", "open"));
        let without: Vec<(&str, &str)> = PERSON_METHODS
            .into_iter()
            .filter(|row| *row != ("blueprint-writes", "open-blueprint"))
            .collect();
        assert_eq!(without.len() + 1, PERSON_METHODS.len());
        for method in ["open", "open-blueprint", "open_blueprint"] {
            assert!(!on_list(&without, "blueprint-writes", method), "{method}");
        }
        assert!(on_list(&without, "blueprint-writes", "comment"));
    }

    /// What the host's rule refused is kept for the call it was said of
    /// and for no other.
    #[test]
    fn a_refused_person_is_kept_until_the_next_call_opens() {
        let desk = Desk::new(RENEW);
        assert!(!desk.person_refused());
        desk.refused_person();
        let _ = desk.close();
        assert!(desk.person_refused(), "read once the call has ended");
        desk.open(1, None, None, None, Stamp::default(), None);
        assert!(!desk.person_refused(), "another call's");
    }

    /// A person may now ask the three ticket writes of their own hand,
    /// by the frame's method word and the table's entry word alike, and
    /// still may not ask a method of the same port that stands off the
    /// list.
    #[test]
    fn a_person_may_ask_the_three_ticket_writes() {
        for method in ["add-part", "set-target", "edit-target"] {
            assert!(
                serves_person("ticket-writes", method),
                "a person asks {method}"
            );
            let entry = method.replace('-', "_");
            assert!(
                serves_person("ticket-writes", &entry),
                "and by the entry word {entry}"
            );
        }
        for method in ["close", "assign", "wait-on"] {
            assert!(
                !serves_person("ticket-writes", method),
                "still no {method} of their own"
            );
        }
    }

    /// A person's token is the call's alone: outside a call and on
    /// another thread than the call's there is none, the call that
    /// carried none has none, and the close drops it. It is watched like
    /// every token lent, and the factory handle is no part of it: the
    /// desk asks no renewal for a person.
    #[test]
    fn a_persons_token_is_the_call_its_alone() {
        use std::time::Duration;
        let desk = Desk::new(Duration::from_secs(540));
        let token = Token::new(Secret::new("prson-lent"), At::new(now_secs() + 60));
        assert!(desk.person().is_none(), "outside a call");
        desk.open(1, None, None, None, Stamp::default(), Some(token.clone()));
        assert_eq!(
            desk.person().map(|t| t.secret.expose().to_string()),
            Some("prson-lent".to_string())
        );
        let other = {
            let desk = desk.clone();
            std::thread::spawn(move || desk.person()).join().unwrap()
        };
        assert!(other.is_none(), "another thread");
        assert!(desk.secret_in(b"body carries prson-lent inside"), "watched");
        assert!(
            !desk.secret_in(b"body carries nothing of it"),
            "and only it"
        );
        // No factory handle stands on this call: a renewal asked of the
        // keys is refused, so the gate sends nothing that would renew.
        let mut keys = desk.clone();
        assert!(
            keys.factory("tickets.list", Instant::now() + Duration::from_secs(5))
                .is_none(),
            "no renewal is asked for a person"
        );
        desk.close();
        assert!(desk.person().is_none(), "after the call");
        desk.open(2, None, None, None, Stamp::default(), None);
        assert!(desk.person().is_none(), "a call of none");
        desk.close();
        // A watch with no room for the token leaves the call none: the
        // person's call then begins without a credential.
        let desk = Desk::new(Duration::from_secs(540));
        for n in 0..64 {
            assert!(desk.watch(&Token::new(
                Secret::new(format!("filled-{n}")),
                At::new(now_secs() + 3600)
            )));
        }
        desk.open(3, None, None, None, Stamp::default(), Some(token));
        assert!(
            desk.person().is_none(),
            "a full watch lends no person token"
        );
        desk.close();
    }

    /// Tokens of different lengths are each found where they sit, and a
    /// part of one is none.
    #[test]
    fn the_watch_finds_tokens_of_every_length() {
        let desk = Desk::new(Duration::from_secs(540));
        for s in ["a1", "tok-1", "ghs_0123456789"] {
            assert!(desk.watch(&token(s)));
        }
        for text in [
            &b"xxa1xx"[..],
            b"..tok-1",
            b"ghs_0123456789",
            b"{\"t\":\"tok-1\"}",
        ] {
            assert!(desk.secret_in(text), "{text:?}");
        }
        for text in [&b"a"[..], b"tok-", b"ghs_012345678", b"tok_1"] {
            assert!(!desk.secret_in(text), "{text:?}");
        }
    }

    /// An expired watch token is no secret to `secret_in`, so it may not
    /// rule the longest over a live one: the two counts agree.
    #[test]
    fn the_longest_secret_skips_watch_tokens_whose_time_has_passed() {
        let desk = Desk::new(Duration::from_secs(540));
        let short = "prson-shrt";
        desk.open(1, None, None, None, Stamp::default(), Some(token(short)));
        let long = "x".repeat(200);
        let stale = Token::new(Secret::new(long.as_str()), At::new(now_secs() - 10));
        assert!(desk.watch(&stale));
        assert!(!desk.secret_in(long.as_bytes()), "past is no secret");
        assert_eq!(desk.longest_secret(), short.len(), "the counts agree");
    }
}
