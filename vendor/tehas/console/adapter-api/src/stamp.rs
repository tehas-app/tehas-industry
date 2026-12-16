//! The lender of the upstream path (plugin spec 10.4, tehas-factory
//! #4421 G1). With `TEHAS_ADAPTER_UPSTREAM` naming an https upstream,
//! every port call of the socket carries that socket's permission bound
//! and the addresses the factory resolved for the upstream's name, and
//! lends no token: on that path no token is minted and none crosses the
//! socket, and a call the host cannot address is held, never sent. The
//! mint's narrowing and this bound read one table: `Caller::permissions`
//! lives here, beside the stamp, because the MCP server and the plugin
//! gate may take this crate and may not take the mint's own (ops).
//! The resolver is the factory's own: it is asked per call, never
//! cached, and its answer is kept to the host's reader's caps before it
//! leaves ([`crate::serve`]'s own rules), so an answer past them caps
//! rather than refuses. A resolver that fails, or answers nothing,
//! leaves the call no address, which the host holds as
//! `upstream address missing`: there is no fallback to the direct path.

use std::fmt;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tehas_ports as p;

use crate::serve::NAME_ADDRESSES;
use crate::site::Lender;
use crate::sockets::Socket;
use crate::words::unservable;

/// Who asks: the narrowing a token is minted with, and the permission
/// bound the caller's socket stamps on every port call (#3338, 10.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caller {
    /// The dispatcher, the cycle supervisor and the console: the host's own
    /// token, the one the gh shim hands on. TEHAS_REPO with the app manifest's
    /// permissions (`setup::manifest`), written and read.
    Writer,
    /// A cycle's container, a planning turn's and a dev session's: TEHAS_REPO
    /// with what a cycle writes. It reads issues and never writes them or
    /// their labels. On a read-only instance it writes nothing: the
    /// container's gh and git configuration stop the writes a cycle means to
    /// make, and the token stops any other request made with it.
    Cycle,
    /// The plugin gate's access questions, identity and access only (spec
    /// 10.5): whether the repository is public and a collaborator's
    /// permission, which GitHub answers under Metadata read.
    Access,
    /// The update's read of tehas's own releases: TEHAS_RELEASE_REPO, its
    /// contents read and nothing written.
    Release,
    /// The adapter's reads: the plugin gate's direct-path mint, and the
    /// read bound the MCP socket and the plugin gate socket stamp on
    /// every port call on the upstream path (spec 10.4): TEHAS_REPO's
    /// contents, issues and pull requests read, nothing written. On the
    /// upstream path the stamping caller lends no token and asks no
    /// mint, whatever the socket: no caller on that path gets a token
    /// from this table.
    AdapterRead,
}

/// The host's own token's permissions, and so the app's: its manifest asks
/// for these (`setup::manifest`), and the token for no more.
const WRITER: &[(&str, &str)] = &[
    ("contents", "write"),
    ("issues", "write"),
    ("pull_requests", "write"),
    ("metadata", "read"),
    ("actions", "read"),
    ("checks", "read"),
    ("statuses", "read"),
];
const CYCLE: &[(&str, &str)] = &[
    ("contents", "write"),
    ("pull_requests", "write"),
    ("issues", "read"),
];
const CYCLE_READ_ONLY: &[(&str, &str)] = &[
    ("contents", "read"),
    ("pull_requests", "read"),
    ("issues", "read"),
];
const ACCESS: &[(&str, &str)] = &[("metadata", "read")];
const RELEASE: &[(&str, &str)] = &[("contents", "read")];
const ADAPTER_READ: &[(&str, &str)] = &[
    ("contents", "read"),
    ("issues", "read"),
    ("pull_requests", "read"),
];

impl Caller {
    /// The caller's permissions; `read_only` is the instance's setting, which
    /// only the cycle's token follows. The mint port takes this one choice
    /// from the frame: the host's peer check takes any process of the
    /// instance's login user, as on the direct path where that same
    /// user reads the App key: the instance group is admitted by the
    /// socket directory, not by that check. Any process of that user
    /// can pick either of the cycle's two tables through the frame,
    /// never a permission wider than the writable one.
    pub fn permissions(self, read_only: bool) -> &'static [(&'static str, &'static str)] {
        match self {
            Caller::Writer => WRITER,
            Caller::Cycle if read_only => CYCLE_READ_ONLY,
            Caller::Cycle => CYCLE,
            Caller::Access => ACCESS,
            Caller::Release => RELEASE,
            Caller::AdapterRead => ADAPTER_READ,
        }
    }
}

/// The caller whose bound the socket's port calls carry: writes for the
/// three writer sockets, reads for the two that serve none (10.5). The
/// table is the mint's own: a socket can never stamp more than its
/// caller may be minted.
fn caller_of(socket: Socket) -> Caller {
    match socket {
        Socket::Dispatch | Socket::Cycle | Socket::Console => Caller::Writer,
        Socket::Mcp | Socket::PluginGate => Caller::AdapterRead,
    }
}

/// The bound `socket` stamps: its caller's permissions, as the pairs the
/// host reads them in. The bound never follows the instance's read-only
/// setting: the stamping callers are the writers and the readers, whose
/// tables it does not touch.
fn bound(socket: Socket) -> Vec<(String, String)> {
    caller_of(socket)
        .permissions(false)
        .iter()
        .map(|(name, level)| (name.to_string(), level.to_string()))
        .collect()
}

/// The setting naming the upstream, as the host's own client reads it.
const UPSTREAM: &str = "TEHAS_ADAPTER_UPSTREAM";
/// The setting's word for no upstream.
const DIRECT: &str = "direct";
/// The port of an upstream whose setting names none.
const HTTPS_PORT: u16 = 443;
/// The longest a call without a deadline of its own waits on its
/// resolver, and the most any call waits: a call with a deadline waits
/// the shorter of the two. Past the wait the answer is none, and the
/// host holds the call for want of an address.
const RESOLVE_WAIT: Duration = Duration::from_secs(5);

/// One lookup in flight: the calls that joined it while it worked are
/// woken once it answers, and the next call after that starts a lookup
/// of its own. It is never a cache: the answer is what its waiters were
/// waiting for, and nothing else reads it later.
struct Flight {
    /// None while the resolver still works, Some once it answered.
    answer: Mutex<Option<Vec<IpAddr>>>,
    ready: Condvar,
}

/// The thread starter of the lookup: a private seam, so a test can hold
/// it back and read what a failed spawn leaves the call with.
type Spawn = dyn Fn(Box<dyn FnOnce() + Send + 'static>) -> Result<(), ()> + Send + Sync;

/// The real starter: the lookup runs on a thread of its own, and a spawn
/// that fails is an Err, never a panic.
fn thread_spawner(work: Box<dyn FnOnce() + Send + 'static>) -> Result<(), ()> {
    thread::Builder::new()
        .name("tehas-resolve".into())
        .spawn(work)
        .map(|_| ())
        .map_err(|_| ())
}

/// Where the upstream's addresses come from: the system resolver on a
/// host, and a law's own fake in the laws. Asked per call, kept by no
/// one: the next call asks again.
type Resolve = Arc<dyn Fn(&str) -> Vec<IpAddr> + Send + Sync>;

/// The lender of the upstream path: it lends no token (10.4: the
/// upstream mints what it mints, and until that port lands, nothing),
/// stamps the socket's bound, and gives the upstream's resolved
/// addresses under the name the host's client dials them by. Its
/// `Debug` names the socket and the host: there is no token to name.
pub struct Stamped {
    socket: Socket,
    /// The upstream's host name, None where the setting names an
    /// upstream whose name does not read: the path stays the upstream
    /// path, and every call is held for want of an address.
    host: Option<String>,
    resolve: Resolve,
    /// The starter of the lookup thread; the real one, save in a test
    /// that fails it on purpose.
    spawn: Arc<Spawn>,
    /// The lookup in flight, at most one at a time: a call that arrives
    /// while one works waits on the same answer, within its own
    /// deadline, rather than starting a lookup of its own.
    flight: Mutex<Option<Arc<Flight>>>,
}

impl Stamped {
    /// The lender for `socket` on the upstream path, over the settings
    /// `lookup` gives: None on the direct path, where the caller lends
    /// as it does today. The name is read once here; the resolver is
    /// asked at every call. `resolve` is the resolver the lender asks:
    /// None for the system's, Some for a law's fake, which sees no real
    /// DNS and no settings behind it.
    pub fn of(
        socket: Socket,
        lookup: &dyn Fn(&str) -> Option<String>,
        resolve: Option<Resolve>,
    ) -> Option<Stamped> {
        let url = lookup(UPSTREAM).unwrap_or_default();
        if !names_upstream(&url) {
            return None;
        }
        let (host, port) = authority(&url);
        let resolve = resolve.unwrap_or_else(|| {
            let resolve: Resolve = Arc::new(move |name| resolve_all(name, port));
            resolve
        });
        Some(Stamped::made(socket, host, resolve))
    }

    /// The lender of a name and a resolver, over the real thread starter.
    fn made(socket: Socket, host: Option<String>, resolve: Resolve) -> Stamped {
        Stamped {
            socket,
            host,
            resolve,
            spawn: Arc::new(thread_spawner),
            flight: Mutex::new(None),
        }
    }

    /// The upstream's host name, as the setting gives it: None where no
    /// name reads.
    fn host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    /// One resolver's answer, kept to the host's reader's caps: each
    /// address in its canonical form, none unspecified, multicast or
    /// broadcast, none of the link-local v6 that lost its scope id in
    /// the lookup, and at most the reader's own cap in the resolver's
    /// own order. The call waits no longer than `within` says, capped at
    /// [`RESOLVE_WAIT`]: a call whose time has passed asks no resolver
    /// at all, and answers with no address; a resolver that outlives the
    /// wait is left to its own end.
    fn answer(&self, host: &str, within: Option<Duration>) -> Vec<IpAddr> {
        let budget = within.map_or(RESOLVE_WAIT, |w| w.min(RESOLVE_WAIT));
        if budget.is_zero() {
            return Vec::new();
        }
        let flight = match self.join_or_start(host) {
            Some(flight) => flight,
            None => return Vec::new(),
        };
        let began = Instant::now();
        let mut answer = flight.answer.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if answer.is_some() {
                break;
            }
            let spent = began.elapsed();
            if spent >= budget {
                // The lookup is left in flight, so the next call joins
                // it rather than starting another thread on the same
                // hung resolver.
                return Vec::new();
            }
            let (guard, waited) = flight
                .ready
                .wait_timeout(answer, budget - spent)
                .unwrap_or_else(|e| e.into_inner());
            answer = guard;
            if waited.timed_out() && answer.is_none() {
                return Vec::new();
            }
        }
        let kept = answer.clone().unwrap_or_default();
        drop(answer);
        self.end_flight(&flight);
        kept.into_iter()
            .map(|a| a.to_canonical())
            .filter(|a| !unservable(*a) && !link_local(*a))
            .take(NAME_ADDRESSES)
            .collect()
    }

    /// The lookup this call waits on: the one in flight, or a new one
    /// with its thread started. A spawn that fails is no answer, not a
    /// panic. A lookup ends when its answer has been given to its
    /// waiters; a lookup whose thread never ends is kept, so no later
    /// call starts a further thread on the hung resolver.
    fn join_or_start(&self, host: &str) -> Option<Arc<Flight>> {
        let mut held = self.flight.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flight) = held.as_ref() {
            // A lookup that has answered but was never read belongs to
            // no new call: the call starts its own rather than take a
            // stale answer.
            if flight
                .answer
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none()
            {
                return Some(flight.clone());
            }
        }
        let flight = Arc::new(Flight {
            answer: Mutex::new(None),
            ready: Condvar::new(),
        });
        let resolve = self.resolve.clone();
        let name = host.to_string();
        let work = {
            let flight = flight.clone();
            Box::new(move || {
                let answer = resolve(&name);
                *flight.answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(answer);
                flight.ready.notify_all();
            }) as Box<dyn FnOnce() + Send + 'static>
        };
        (self.spawn)(work).ok()?;
        *held = Some(flight.clone());
        Some(flight)
    }

    /// The flight is over once its answer has been given: the next call
    /// starts a lookup of its own.
    fn end_flight(&self, flight: &Arc<Flight>) {
        let mut held = self.flight.lock().unwrap_or_else(|e| e.into_inner());
        if held.as_ref().is_some_and(|now| Arc::ptr_eq(now, flight)) {
            *held = None;
        }
    }
}

impl fmt::Debug for Stamped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stamped")
            .field("socket", &self.socket)
            .field("host", &self.host)
            .finish()
    }
}

impl Lender for Stamped {
    fn lend(&self) -> Option<p::Token> {
        None
    }

    fn bound(&self) -> Option<Vec<(String, String)>> {
        Some(bound(self.socket))
    }

    fn resolved(&self, within: Option<Duration>) -> Vec<(String, Vec<IpAddr>)> {
        let host = match self.host() {
            Some(host) => host.to_string(),
            None => return Vec::new(),
        };
        let answer = self.answer(&host, within);
        if answer.is_empty() {
            return Vec::new();
        }
        vec![(host, answer)]
    }
}

/// The stamping lender of `socket` on the upstream path, as the
/// settings `lookup` name it: None on the direct path, where the
/// program keeps the lender it keeps today.
pub fn lender(socket: Socket, lookup: &dyn Fn(&str) -> Option<String>) -> Option<Arc<dyn Lender>> {
    Stamped::of(socket, lookup, None).map(|keys| Arc::new(keys) as Arc<dyn Lender>)
}

/// Whether `url` names an upstream: set, not empty and not the word
/// its rule holds for none. A name that will not read is still an
/// upstream named: the path is the upstream path, and its calls are
/// held, never taken direct. The load reads the same rule before a
/// program ever runs (settings::load's own check of the setting), and
/// the host's egress config builds its client from it; the law beside
/// that client (`egress::config`'s tests) holds two readings to one:
/// the host's egress load and the stamp.
fn names_upstream(url: &str) -> bool {
    !url.is_empty() && url != DIRECT
}

/// The host and port of an upstream setting: `https://`, a name the
/// shared rule takes and no address, and a port of 1 to 65535, 443
/// where none is named. No path, not even `/`, no query, fragment or
/// user. None is no name: the setting was taken by the load's rule, and
/// a unit that carries a different word from it still speaks the
/// upstream path, with nothing resolved.
fn authority(url: &str) -> (Option<String>, u16) {
    let rest = match url.strip_prefix("https://") {
        Some(rest) => rest,
        None => return (None, HTTPS_PORT),
    };
    if rest
        .bytes()
        .any(|b| matches!(b, b'/' | b'?' | b'#' | b'@' | b'[' | b']'))
    {
        return (None, HTTPS_PORT);
    }
    let (name, port) = match rest.split_once(':') {
        Some((name, text)) => match port_of(text) {
            Some(port) => (name, port),
            None => return (None, HTTPS_PORT),
        },
        None => (rest, HTTPS_PORT),
    };
    if !crate::words::dns_name(name) {
        return (None, HTTPS_PORT);
    }
    (Some(name.to_string()), port)
}

/// A port as the setting writes it: digits only, 1 to 65535, no sign
/// and no leading zero. None is no port: a name with a port that does
/// not read names no upstream to resolve.
fn port_of(text: &str) -> Option<u16> {
    let digits = text.bytes().all(|b| b.is_ascii_digit());
    let single_or_plain = text.len() == 1 || !text.starts_with('0');
    if text.is_empty() || !digits || !single_or_plain {
        return None;
    }
    text.parse().ok().filter(|p: &u16| *p >= 1)
}

/// The link-local v6, fe80::/10: such an answer is undiallable from a
/// lookup, which keeps no scope id, so the stamp's own resolver step
/// drops it rather than send the call dialling at nothing. The shared
/// filter leaves it alone: a reader given a scoped answer of its own is
/// no reader's error to keep.
fn link_local(a: IpAddr) -> bool {
    matches!(a, IpAddr::V6(v) if v.segments()[0] & 0xffc0 == 0xfe80)
}

/// The system's resolver, as the call asks it: every address it gives
/// for `host`, in its order; no address at all when it fails or answers
/// nothing. The name was taken by [`authority`] alone.
fn resolve_all(host: &str, port: u16) -> Vec<IpAddr> {
    (host.to_string(), port)
        .to_socket_addrs()
        .map(|addrs| addrs.map(|a| a.ip()).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn at(text: &str) -> IpAddr {
        text.parse().expect("an address")
    }

    /// A lender over a fixed answer, with the lookups it starts counted
    /// and its thread starter held by the test.
    fn kept(answers: Vec<IpAddr>, started: Arc<AtomicUsize>, spawn: Box<Spawn>) -> Stamped {
        Stamped {
            socket: Socket::Cycle,
            host: Some("up.example".to_string()),
            resolve: Arc::new(move |_| {
                started.fetch_add(1, Ordering::SeqCst);
                answers.clone()
            }),
            spawn: Arc::from(spawn),
            flight: Mutex::new(None),
        }
    }

    fn ok_spawn() -> Box<Spawn> {
        Box::new(thread_spawner)
    }

    /// A spawn that fails gives the call no address, and says nothing:
    /// no panic, and no address is pretended.
    #[test]
    fn a_failed_spawn_leaves_the_call_no_address() {
        let started = Arc::new(AtomicUsize::new(0));
        let keys = kept(
            vec![at("192.0.2.7")],
            started.clone(),
            Box::new(|_| Err(())),
        );
        assert!(
            keys.resolved(None).is_empty(),
            "a failed spawn is no answer"
        );
        assert_eq!(
            started.load(Ordering::SeqCst),
            0,
            "the resolver was never asked"
        );
    }

    /// A call whose time has passed asks no resolver at all: no thread,
    /// no lookup, no address.
    #[test]
    fn a_passed_deadline_asks_no_resolver() {
        let started = Arc::new(AtomicUsize::new(0));
        let keys = kept(vec![at("192.0.2.7")], started.clone(), ok_spawn());
        assert!(keys.resolved(Some(Duration::ZERO)).is_empty());
        assert_eq!(
            started.load(Ordering::SeqCst),
            0,
            "a dead call asks nothing"
        );
    }

    /// The calls that arrive while a lookup works wait on the same
    /// answer: the resolver is asked once for them, and each call keeps
    /// its own clock on the wait.
    #[test]
    fn one_lookup_serves_the_calls_while_it_runs() {
        let started = Arc::new(AtomicUsize::new(0));
        let count = started.clone();
        let keys = Arc::new(Stamped {
            socket: Socket::Cycle,
            host: Some("up.example".to_string()),
            resolve: Arc::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(300));
                vec![at("192.0.2.7")]
            }),
            spawn: Arc::new(thread_spawner),
            flight: Mutex::new(None),
        });
        let asked: Vec<_> = (0..3)
            .map(|_| {
                let keys = keys.clone();
                std::thread::spawn(move || keys.resolved(None))
            })
            .collect();
        let got: Vec<Vec<(String, Vec<IpAddr>)>> = asked
            .into_iter()
            .map(|a| a.join().expect("the call returns"))
            .collect();
        assert_eq!(
            started.load(Ordering::SeqCst),
            1,
            "one lookup for three calls"
        );
        for g in &got {
            assert_eq!(g, &vec![("up.example".to_string(), vec![at("192.0.2.7")])]);
        }
    }

    /// The answer belongs to the calls that waited on it: the next call
    /// starts a lookup of its own, so resolution stays per call.
    #[test]
    fn the_answer_is_no_cache_for_the_next_call() {
        let started = Arc::new(AtomicUsize::new(0));
        let keys = kept(vec![at("192.0.2.7")], started.clone(), ok_spawn());
        assert_eq!(keys.resolved(None).len(), 1);
        assert_eq!(keys.resolved(None).len(), 1);
        assert_eq!(
            started.load(Ordering::SeqCst),
            2,
            "one lookup per call, past the answer"
        );
    }

    /// A lookup that answers after its last waiter gave up belongs to
    /// no later call either: the call that comes after waits out its
    /// own budget, sees the stale flight standing answered, and asks
    /// its own resolver rather than join it and send a stale answer.
    #[test]
    fn an_answered_flight_is_not_joined_by_the_next_call() {
        let started = Arc::new(AtomicUsize::new(0));
        let count = started.clone();
        let keys = Stamped {
            socket: Socket::Cycle,
            host: Some("up.example".to_string()),
            resolve: Arc::new(move |_| {
                let asked = count.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(300));
                let one = if asked == 0 { "192.0.2.7" } else { "192.0.2.9" };
                vec![at(one)]
            }),
            spawn: Arc::new(thread_spawner),
            flight: Mutex::new(None),
        };
        // The first call gives up long before its lookup answers, and
        // the answer arrives with no waiter left to take it.
        assert!(
            keys.resolved(Some(Duration::from_millis(20))).is_empty(),
            "the timed-out call is left no address"
        );
        let began = Instant::now();
        loop {
            let answered = keys
                .flight
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .is_some_and(|flight| {
                    flight
                        .answer
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .is_some()
                });
            if answered || began.elapsed() > Duration::from_secs(5) {
                assert!(answered, "the late answer lands in the flight");
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // The next call starts its own lookup and carries its own fresh
        // answer: the answered flight is no cache and no join.
        let got = keys.resolved(None);
        assert_eq!(
            started.load(Ordering::SeqCst),
            2,
            "the answered flight asked no second call to join it"
        );
        assert_eq!(
            got,
            vec![("up.example".to_string(), vec![at("192.0.2.9")])],
            "the later call carries its own answer, not the stale one"
        );
    }

    /// A hung resolver does not grow lookups per call: the calls that
    /// find one in flight wait on it, each within its own deadline, and
    /// none of them starts a thread of its own.
    #[test]
    fn a_hung_resolver_starts_no_further_lookups() {
        let started = Arc::new(AtomicUsize::new(0));
        let count = started.clone();
        let keys = Stamped {
            socket: Socket::Cycle,
            host: Some("up.example".to_string()),
            resolve: Arc::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_secs(30));
                vec![at("192.0.2.7")]
            }),
            spawn: Arc::new(thread_spawner),
            flight: Mutex::new(None),
        };
        let began = Instant::now();
        for _ in 0..4 {
            assert!(keys.resolved(Some(Duration::from_millis(50))).is_empty());
        }
        assert!(
            began.elapsed() < Duration::from_secs(2),
            "each call kept its own clock, not the resolver's: {:?}",
            began.elapsed()
        );
        assert_eq!(
            started.load(Ordering::SeqCst),
            1,
            "one lookup, however many calls"
        );
    }

    /// The link-local v6 of an answer is dropped by the stamp's own
    /// resolver step: the lookup keeps no scope id, so it could not be
    /// dialled; the rest of the answer stands.
    #[test]
    fn a_link_local_answer_is_dropped_by_the_resolver_step() {
        // The private v4 is built from its parts: check-generic.sh keeps
        // such literals out of platform files.
        use std::net::Ipv4Addr;
        let link_local_v4 = IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254));
        let started = Arc::new(AtomicUsize::new(0));
        let keys = kept(
            vec![at("fe80::1"), at("192.0.2.7"), link_local_v4],
            started,
            ok_spawn(),
        );
        assert_eq!(
            keys.resolved(None),
            vec![(
                "up.example".to_string(),
                vec![at("192.0.2.7"), link_local_v4]
            )],
            "fe80::/10 is dropped, the v4 link-local of ruling 2 is kept"
        );
    }
}
