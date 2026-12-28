//! The way from the workshop's container to the factories' read interface.
//! The container and the factories cannot reach each other on the bridge, so
//! the host listens there and passes each connection on, unopened.
//!
//! It takes connections of the workshop's address alone, reads the server
//! name of the TLS hello, and copies bytes to and from the factory that the
//! host's own list has under that name. It ends no TLS and holds no key. Whom
//! the reader talks to is decided by the reader's pin and by nothing here: the
//! name chooses a line of the list, and an address comes from there only.
//!
//! What it refuses is closed without a byte, and the log says each kind of
//! refusal once a minute at most, with nothing in it that a caller wrote.

mod hello;
mod list;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io;
use std::mem::{Discriminant, discriminant};
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use net::{Places, Seen};
use tokio::io::{AsyncWriteExt, Interest};
use tokio::net::tcp::{ReadHalf, WriteHalf};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::oneshot;
use tokio::time::{Instant, sleep, sleep_until, timeout};

/// The name of this in the log.
const NAME: &str = "read-forward";
/// What is read of a connection, and held of it, at a time and each way.
const BUFFER: usize = 16 * 1024;
/// What the kernel is asked to hold for one socket, sent and received each.
/// Left to itself it holds megabytes for a side that does not read, and the
/// unit pays for them. It takes twice what is asked, its bookkeeping in it.
const KERNEL_BUFFER: u32 = 64 * 1024;
/// The connections that wait to be taken.
const BACKLOG: u32 = 1024;
/// The refusals that the log tells apart by factory. Those of further
/// factories share the line of their kind.
const SAID_APART: usize = 256;

/// What one run is held to.
#[derive(Clone, Copy, Debug)]
struct Limits {
    /// The connections that have shown no name yet. One more takes the place
    /// of the oldest, so idle ones never keep a reader out.
    unnamed: usize,
    /// The connections passed on at once.
    all: usize,
    /// The most of them to one factory.
    each: usize,
    /// How long a caller has for its hello.
    hello: Duration,
    /// How long a factory has to take the connection.
    connect: Duration,
    /// How long no byte may move, in either direction.
    quiet: Duration,
    /// How long both sides have, once the factory ended its own, to take what
    /// is on its way and to close.
    last: Duration,
    /// How long a connection may last in all.
    total: Duration,
}

/// How long no byte may move. The longest honest silence is the factory's
/// before the first byte of a log: 5 s for the key, 3 for its place, and then
/// the masking, whose time is not known yet. If that is over 22 s, this is the
/// one number to raise.
const QUIET: Duration = Duration::from_secs(30);

/// The numbers beside those of the factory's read server, which sees every
/// connection of this at the host's one address. It keeps 16 places for an
/// address that has shown a good key, and makes room there by closing the
/// oldest: with 12 for one factory a flood here never fills them, and 4 are
/// left for the host's own reads. A reader gives up a log after 70 s and any
/// other answer after 20 s, and the factory has 58 s to send the largest part
/// of a log, so no time here cuts one short. What is still in the kernel when
/// the factory ended is 128 KiB at most, and the slowest reader that the
/// factory bears takes that in 11 s.
const LIMITS: Limits = Limits {
    unnamed: 32,
    all: 240,
    each: 12,
    hello: Duration::from_secs(3),
    connect: Duration::from_secs(3),
    quiet: QUIET,
    last: Duration::from_secs(12),
    total: Duration::from_secs(90),
};

/// Whom one run listens for, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Setup {
    /// The bridge's address and the port.
    listen: SocketAddrV4,
    /// The one address that is answered.
    workshop: Ipv4Addr,
    /// The host's list of factories ([`list`]).
    factories: PathBuf,
}

impl Setup {
    fn of(mut words: impl Iterator<Item = String>) -> Result<Setup, String> {
        let (mut listen, mut workshop, mut factories) = (None, None, None);
        while let Some(word) = words.next() {
            let value = words.next().ok_or("an argument has no value")?;
            let twice = match word.as_str() {
                "--listen" => listen.replace(value).is_some(),
                "--workshop" => workshop.replace(value).is_some(),
                "--factories" => factories.replace(value).is_some(),
                _ => return Err("an argument is not known".to_owned()),
            };
            if twice {
                return Err(format!("{word} is there twice"));
            }
        }
        let listen: SocketAddrV4 = listen
            .and_then(|v| v.parse().ok())
            .ok_or("--listen wants the bridge's IPv4 address and a port")?;
        let workshop = workshop
            .and_then(|v| v.parse().ok())
            .filter(|at| on_the_bridge(*listen.ip(), *at))
            .ok_or("--workshop wants the container's address on the bridge of --listen")?;
        Ok(Setup {
            listen,
            workshop,
            factories: factories
                .ok_or("--factories wants the file with the list")?
                .into(),
        })
    }
}

/// Whether `at` is a machine's address on the bridge whose own is `bridge`.
fn on_the_bridge(bridge: Ipv4Addr, at: Ipv4Addr) -> bool {
    let machines = u32::MAX >> settings::bridge::PREFIX;
    let (bridge, at) = (u32::from(bridge), u32::from(at));
    let machine = at & machines;
    at & !machines == bridge & !machines && at != bridge && machine != 0 && machine != machines
}

/// Why a connection was not passed on, or not to its own end. None holds a
/// word of the caller's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    Caller,
    GaveWay,
    Slow,
    TooLong,
    NotHello,
    NoName,
    NoList,
    Unknown,
    /// The line of the list, counted from 1.
    Damaged(usize),
    Full(SocketAddrV4),
    NotReached(SocketAddrV4),
    Late(SocketAddrV4),
}

impl Refused {
    /// What the log tells it apart by: its kind, and the factory where the
    /// host's list gave one.
    fn said_by(self) -> (Discriminant<Refused>, u32) {
        let of = match self {
            Refused::Damaged(line) => u32::try_from(line).unwrap_or(u32::MAX),
            Refused::Full(to) | Refused::NotReached(to) | Refused::Late(to) => (*to.ip()).into(),
            _ => 0,
        };
        (discriminant(&self), of)
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Caller => f.write_str("a caller is not the workshop"),
            Refused::GaveWay => f.write_str("a caller without a name yet gave way to a newer one"),
            Refused::Slow => f.write_str("a caller sent no whole TLS hello in its time"),
            Refused::TooLong => f.write_str("a TLS hello is too long"),
            Refused::NotHello => {
                f.write_str("a caller sent no TLS hello, or one without one good name")
            }
            Refused::NoName => f.write_str("a TLS hello has no server name"),
            Refused::NoList => f.write_str("the list of factories cannot be read"),
            Refused::Unknown => f.write_str("a server name is not in the list of factories"),
            Refused::Damaged(line) => {
                write!(f, "line {line} of the list of factories is damaged")
            }
            Refused::Full(to) => write!(f, "the places for {}, or all, are taken", to.ip()),
            Refused::NotReached(to) => write!(f, "{to} does not take the connection"),
            Refused::Late(to) => write!(f, "a connection to {to} was ended at its time"),
        }
    }
}

/// Why a start came to nothing.
pub enum Stopped {
    /// Its words are not right.
    Words(String),
    /// The address cannot be listened on.
    Listen(String),
}

/// `industry-gateway read-forward`, with the `words` after it. It comes back
/// only when it could not start.
pub async fn run(words: impl Iterator<Item = String>) -> Stopped {
    let setup = match Setup::of(words) {
        Ok(setup) => setup,
        Err(why) => return Stopped::Words(format!("{NAME}: {why}")),
    };
    let bound = listen(setup.listen);
    match bound.and_then(|l| l.local_addr().map(|at| (l, at))) {
        Ok((listener, at)) => {
            eprintln!("{NAME}: for {} on {at}", setup.workshop);
            Forwarder::new(setup, LIMITS, |line| eprintln!("{line}"))
                .serve(listener)
                .await
        }
        Err(e) => Stopped::Listen(format!("{NAME}: cannot listen on {}: {e}", setup.listen)),
    }
}

/// Listens at `at`. The connections have the listener's [`KERNEL_BUFFER`]s from
/// their first packet on.
fn listen(at: SocketAddrV4) -> io::Result<TcpListener> {
    let socket = small_socket()?;
    // As every listener has it: a start behind another does not wait for the
    // old connections.
    socket.set_reuseaddr(true)?;
    socket.bind(at.into())?;
    socket.listen(BACKLOG)
}

/// Connects to the factory at `to`.
async fn connect(to: SocketAddrV4) -> io::Result<TcpStream> {
    small_socket()?.connect(to.into()).await
}

fn small_socket() -> io::Result<TcpSocket> {
    let socket = TcpSocket::new_v4()?;
    socket.set_send_buffer_size(KERNEL_BUFFER)?;
    socket.set_recv_buffer_size(KERNEL_BUFFER)?;
    Ok(socket)
}

struct Forwarder {
    setup: Setup,
    limits: Limits,
    places: Arc<Places>,
    unnamed: Mutex<Unnamed>,
    said: Mutex<HashMap<(Discriminant<Refused>, u32), Seen>>,
    say: Box<dyn Fn(String) + Send + Sync>,
}

/// The connections without a name yet, the oldest first. One whose sender is
/// dropped gives way.
#[derive(Default)]
struct Unnamed {
    next: u64,
    open: VecDeque<(u64, oneshot::Sender<()>)>,
}

impl Forwarder {
    fn new(
        setup: Setup,
        limits: Limits,
        say: impl Fn(String) + Send + Sync + 'static,
    ) -> Arc<Forwarder> {
        Arc::new(Forwarder {
            setup,
            limits,
            places: Places::new(limits.all, Some(limits.each)),
            unnamed: Mutex::default(),
            said: Mutex::default(),
            say: Box::new(say),
        })
    }

    /// Passes connections on for ever.
    async fn serve(self: Arc<Self>, mut listener: TcpListener) -> ! {
        let mut failed = Seen::default();
        loop {
            let (stream, peer) =
                net::accepted(&mut listener, NAME, &mut failed, |line| (self.say)(line)).await;
            if peer.ip() != IpAddr::V4(self.setup.workshop) {
                self.refused(Refused::Caller);
                continue;
            }
            // Before its task runs: the pool is right whatever runs first.
            let (id, gives_way) = self.enter();
            let all = Arc::clone(&self);
            tokio::spawn(async move {
                if let Err(why) = all.one(stream, id, gives_way).await {
                    all.refused(why);
                }
            });
        }
    }

    /// A place among the connections without a name.
    fn enter(&self) -> (u64, oneshot::Receiver<()>) {
        let (stays, gives_way) = oneshot::channel();
        let mut unnamed = self.unnamed.lock().unwrap_or_else(PoisonError::into_inner);
        let id = unnamed.next;
        unnamed.next += 1;
        unnamed.open.push_back((id, stays));
        if unnamed.open.len() > self.limits.unnamed {
            unnamed.open.pop_front();
        }
        (id, gives_way)
    }

    /// Gives that place back.
    fn leave(&self, id: u64) {
        let mut unnamed = self.unnamed.lock().unwrap_or_else(PoisonError::into_inner);
        unnamed.open.retain(|(of, _)| *of != id);
    }

    /// One connection of the workshop's, to its end.
    async fn one(
        &self,
        mut caller: TcpStream,
        id: u64,
        gives_way: oneshot::Receiver<()>,
    ) -> Result<(), Refused> {
        let hello = tokio::select! {
            hello = timeout(self.limits.hello, hello::read(&mut caller)) => {
                hello.unwrap_or(Err(Refused::Slow))
            }
            _ = gives_way => Err(Refused::GaveWay),
        };
        self.leave(id);
        let hello = hello?;
        let to = list::find(&self.setup, &hello.name)?;
        let _place = self
            .places
            .take(IpAddr::V4(*to.ip()))
            .ok_or(Refused::Full(to))?;
        let factory = timeout(self.limits.connect, connect(to));
        let factory = factory.await.ok().and_then(Result::ok);
        let factory = factory.ok_or(Refused::NotReached(to))?;
        // Without it a small answer comes a little later, and whole.
        let _ = (caller.set_nodelay(true), factory.set_nodelay(true));
        carry(caller, factory, &hello.bytes, &self.limits)
            .await
            .map_err(|Late| Refused::Late(to))
    }

    fn refused(&self, why: Refused) {
        let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        let mut by = why.said_by();
        if said.len() >= SAID_APART && !said.contains_key(&by) {
            by.1 = 0;
        }
        let count = said.entry(by).or_default().one_more();
        drop(said);
        if let Some(n) = count {
            (self.say)(format!("{NAME}: {why} ({n} since the last line of this)"));
        }
    }
}

/// A connection that had to be ended.
struct Late;

/// The side at which a copy broke.
enum Broke {
    From,
    To,
}

/// Copies `hello` and then all that comes to `factory`, and what it says to
/// `caller`. The end of one direction is passed on when all before it is, and
/// the other direction goes on: a caller may end its side after its question
/// and still gets the answer.
///
/// It lasts until both sides have all that was said and closed, so what the
/// kernel still holds is counted by the connection's place. What is there at
/// any other end is dropped with a reset, and does not wait in the kernel for
/// a side that takes nothing.
async fn carry(
    mut caller: TcpStream,
    mut factory: TcpStream,
    hello: &[u8],
    limits: &Limits,
) -> Result<(), Late> {
    // Said before anything is sent, for every way this can end.
    if caller.set_zero_linger().is_err() || factory.set_zero_linger().is_err() {
        return Ok(());
    }
    let moved = Mutex::new(Instant::now());
    let (from_caller, mut to_caller) = caller.split();
    let (from_factory, mut to_factory) = factory.split();
    // Each ends with an error where the caller is no more.
    let up = async {
        let ended = match to_factory.write_all(hello).await {
            Ok(()) => pass(&from_caller, &mut to_factory, &moved).await,
            Err(_) => Err(Broke::To),
        };
        if matches!(ended, Err(Broke::To)) {
            // The factory takes no more. What the caller still sends is read
            // and dropped: a close with bytes unread takes back what the
            // factory said before.
            let mut dropped = vec![0; BUFFER];
            while read(&from_caller, &mut dropped).await? > 0 {}
        }
        if matches!(ended, Err(Broke::From)) {
            return Err(io::ErrorKind::ConnectionReset.into());
        }
        io::Result::Ok(())
    };
    let down = async {
        let ended = pass(&from_factory, &mut to_caller, &moved).await;
        if matches!(ended, Err(Broke::From)) {
            // A reset, as from a factory that closed with bytes unread: what
            // it said before is with the caller, and its end is passed on.
            return to_caller.shutdown().await;
        }
        ended.map_err(|_| io::ErrorKind::BrokenPipe.into())
    };
    let both = async {
        let (mut up, mut down) = (pin!(up), pin!(down));
        let speaks = tokio::select! {
            ended = &mut down => ended.map(|()| true)?,
            ended = &mut up => {
                ended?;
                down.await?;
                false
            }
        };
        let end = async {
            if speaks {
                up.await?;
            }
            closed(from_caller.as_ref()).await;
            closed(from_factory.as_ref()).await;
            io::Result::Ok(())
        };
        timeout(limits.last, end).await.unwrap_or(Ok(()))
    };
    tokio::select! {
        // A side that went is no refusal: there is nobody to tell.
        _ = both => Ok(()),
        () = gone(from_caller.as_ref()) => Ok(()),
        () = quiet(&moved, limits.quiet) => Err(Late),
        () = sleep(limits.total) => Err(Late),
    }
}

/// Ends once `stream` was reset, also while nobody reads it or its other side
/// ended before. A side that closed without a reset cannot be told from one
/// that only ended its own direction, until it is sent a byte.
async fn gone(stream: &TcpStream) {
    let error = || stream.ready(Interest::ERROR);
    while error().await.is_ok_and(|ready| !ready.is_error()) {}
}

/// Ends once both directions of `stream` ended and its other side has every
/// byte: only then the kernel has no peer for it any more. It says so to who
/// asks and to nobody else.
async fn closed(stream: &TcpStream) {
    while stream.peer_addr().is_ok() {
        sleep(Duration::from_millis(20)).await;
    }
}

async fn read(from: &ReadHalf<'_>, buffer: &mut [u8]) -> io::Result<usize> {
    loop {
        from.readable().await?;
        match from.try_read(buffer) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            read => return read,
        }
    }
}

/// Copies one direction to its end, and then ends it on the other side.
async fn pass(
    from: &ReadHalf<'_>,
    to: &mut WriteHalf<'_>,
    moved: &Mutex<Instant>,
) -> Result<(), Broke> {
    let now = || *moved.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    let mut buffer = vec![0; BUFFER];
    loop {
        let n = read(from, &mut buffer).await.map_err(|_| Broke::From)?;
        if n == 0 {
            return to.shutdown().await.map_err(|_| Broke::To);
        }
        now();
        let mut left = &buffer[..n];
        while !left.is_empty() {
            // Not `write_all`: each part that a slow reader takes counts.
            let n = to.write(left).await.map_err(|_| Broke::To)?;
            if n == 0 {
                return Err(Broke::To);
            }
            now();
            left = &left[n..];
        }
    }
}

/// Ends once nothing `moved` for `most`.
async fn quiet(moved: &Mutex<Instant>, most: Duration) {
    loop {
        let until = *moved.lock().unwrap_or_else(PoisonError::into_inner) + most;
        if until <= Instant::now() {
            return;
        }
        sleep_until(until).await;
    }
}
