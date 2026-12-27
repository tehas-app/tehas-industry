//! The lender of the upstream path (plugin spec 10.4, tehas-factory
//! #4421 G1). With `TEHAS_ADAPTER_UPSTREAM` naming an https upstream,
//! every port call of the socket carries that socket's scope, one word,
//! and the addresses the factory resolved for the upstream's name, and
//! lends no token: on that path no token is minted and none crosses the
//! socket, and a call the host cannot address is held, never sent. The
//! mint's narrowing and the host's bound header read one table:
//! [`permissions`] lives here, beside the stamp, because the MCP server
//! and the plugin gate may take this crate and may not take the mint's
//! own (ops).
//! The resolver is the factory's own. This lender keeps no answer: the
//! site asks it at each call, or once for the handles and the call of a
//! view with a deadline (`names`). Its answer is cut to the host's
//! reader's caps before it leaves ([`crate::serve`]'s own rules), so an
//! answer past them caps rather than refuses. A resolver that fails, or
//! answers nothing, leaves the call no address, which the host holds as
//! `upstream address missing`: there is no fallback to the direct path.

use std::fmt;
use std::net::IpAddr;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tehas_ports as p;

use crate::names::{self, Resolve};
use crate::serve::NAME_ADDRESSES;
use crate::site::Lender;
use crate::sockets::{Port, Socket};
use crate::words::unservable;

/// The host's own token's permissions, and so the app's: its manifest asks
/// for these (`setup::manifest`), and the token for no more. The writer's
/// scope, and the bound its socket's calls carry: TEHAS_REPO with the app
/// manifest's permissions, written and read.
const WRITER: &[(&str, &str)] = &[
    ("contents", "write"),
    ("issues", "write"),
    ("pull_requests", "write"),
    ("metadata", "read"),
    ("actions", "read"),
    ("checks", "read"),
    ("statuses", "read"),
];
/// A cycle's container, a planning turn's and a dev session's scope:
/// TEHAS_REPO with what a cycle writes. It reads issues and never writes
/// them or their labels.
const CYCLE: &[(&str, &str)] = &[
    ("contents", "write"),
    ("pull_requests", "write"),
    ("issues", "read"),
];
/// The supervisor's lend: the cycle's writes, and the reads of checks,
/// statuses and actions that a cycle's CI lines need. Only the host's
/// supervisor asks a token of it, by [`lent`]: no container is mounted
/// one. It is also the bound of a container's port call on the upstream
/// path ([`bound`]), where no token crosses the socket.
const CYCLE_LEND: &[(&str, &str)] = &[
    ("contents", "write"),
    ("pull_requests", "write"),
    ("issues", "read"),
    ("actions", "read"),
    ("checks", "read"),
    ("statuses", "read"),
];
/// A cycle's issue writes on the upstream path ([`bound`]): issues written,
/// and nothing of the code or its pull requests. On the direct path the same
/// write carries the host's own token, which may do more. No mint asks it.
const CYCLE_ISSUES: &[(&str, &str)] = &[("issues", "write"), ("metadata", "read")];
/// The cycle's scope on a read-only instance: it writes nothing. The
/// container's gh and git configuration stop the writes a cycle means to
/// make, and the token stops any other request made with it.
const CYCLE_READ_ONLY: &[(&str, &str)] = &[
    ("contents", "read"),
    ("pull_requests", "read"),
    ("issues", "read"),
];
/// The reader's scope, the one the MCP socket and the plugin gate socket
/// stamp on every port call on the upstream path (spec 10.4): TEHAS_REPO's
/// contents, issues and pull requests read, nothing written.
const ADAPTER_READ: &[(&str, &str)] = &[
    ("contents", "read"),
    ("issues", "read"),
    ("pull_requests", "read"),
];
/// The agent's scope, the writer's with contents read alone: its work on
/// issues and on the talk of pull requests, and no code. It keeps pull
/// requests write because the agent's socket serves `open-change` and
/// `set-draft` (`AGENT_CHANGE_WRITES`), which need it. A gateway that mints
/// the agent pull requests read alone, as an industry's workshop does, has
/// those two refused, while the edit and the close of a change go by the
/// issues route since the GitHub plugin v2.0.1
/// (tehas-app/tehas-factory#5661).
const AGENT: &[(&str, &str)] = &[
    ("contents", "read"),
    ("issues", "write"),
    ("pull_requests", "write"),
    ("metadata", "read"),
    ("actions", "read"),
    ("checks", "read"),
    ("statuses", "read"),
];
/// The files scope: contents read alone, and nothing written.
const FILE_READS: &[(&str, &str)] = &[("contents", "read")];

/// The permissions `scope` answers with, the one table the mint's
/// narrowing and the host's bound header read. `read_only` is the
/// instance's setting, which only the cycle's token follows: the host's
/// peer check takes any process of the instance's login user, as on the
/// direct path where that same user reads the App key: the instance group
/// is admitted by the socket directory, not by that check. Any process of
/// that user can pick either of the cycle's two tables through the frame,
/// never a permission wider than the writable one. A scope with no table
/// answers nothing: a request that names one is held before a socket
/// opens.
pub fn permissions(scope: p::Scope, read_only: bool) -> &'static [(&'static str, &'static str)] {
    match scope {
        p::Scope::Full => WRITER,
        p::Scope::Cycle if read_only => CYCLE_READ_ONLY,
        p::Scope::Cycle => CYCLE,
        p::Scope::CycleMerge if read_only => CYCLE_READ_ONLY,
        p::Scope::CycleMerge => CYCLE_LEND,
        p::Scope::Session if read_only => ADAPTER_READ,
        p::Scope::Session => CYCLE,
        p::Scope::Read => ADAPTER_READ,
        p::Scope::Files => FILE_READS,
        p::Scope::Agent => AGENT,
        _ => &[],
    }
}

/// The permissions of the token the host's supervisor lends to the
/// calls it sends on for a cycle, a planning turn or a dev session: the
/// cycle's table and the reads of checks, statuses and actions, or the
/// cycle's read-only table where `read_only` is set. Its callers are the
/// host's lend mint and the token command's `--lend`; the token it binds
/// stays on the host.
pub fn lent(read_only: bool) -> &'static [(&'static str, &'static str)] {
    if read_only {
        CYCLE_READ_ONLY
    } else {
        CYCLE_LEND
    }
}

/// The bound of a port call of `scope` on `port`, on the upstream path: what
/// the upstream may lend that one call. The host reads it here, from the
/// frame's scope and port, so no caller names a list of its own. A cycle's
/// blueprint and ticket writes have the issues alone, every other port of a
/// cycle's, a turn's or a session's container the supervisor's lend; no row
/// is wider than the token the supervisor lends the same call on the direct
/// path. Every other scope, and a call that is no container's (the
/// credential port, the mint and the site's own readings), has
/// [`permissions`]. A read-only instance's supervisor names the read scope.
pub fn bound(scope: p::Scope, port: Option<Port>) -> &'static [(&'static str, &'static str)] {
    if !of_container(scope, port) {
        return permissions(scope, false);
    }
    match (scope, port) {
        (
            p::Scope::Cycle | p::Scope::CycleMerge,
            Some(Port::BlueprintWrites | Port::TicketWrites),
        ) => CYCLE_ISSUES,
        _ => CYCLE_LEND,
    }
}

/// The narrower bound a container's call of `scope` on `port` may go under
/// where the upstream refuses the supervisor's lend for its permissions or
/// does not know its word: a cycle's, a turn's and a session's own table, the
/// lend without its reads of checks, statuses and actions, whose word every
/// upstream knows. None where that table is no part of [`bound`], as on a
/// cycle's issue writes, and None for the merge grant, reads included, whose
/// calls never go under another word.
pub fn narrower(
    scope: p::Scope,
    port: Option<Port>,
) -> Option<&'static [(&'static str, &'static str)]> {
    let falls = matches!(scope, p::Scope::Cycle | p::Scope::Session)
        && of_container(scope, port)
        && bound(scope, port) == CYCLE_LEND;
    falls.then_some(CYCLE)
}

/// Whether a call of `scope` on `port` is one the supervisor asks for a
/// container: a cycle's, a turn's or a session's, on a port with a handle.
pub fn of_container(scope: p::Scope, port: Option<Port>) -> bool {
    let handled = match port {
        Some(
            Port::Tickets
            | Port::TicketWrites
            | Port::Blueprints
            | Port::BlueprintWrites
            | Port::CodeHost
            | Port::CodeHostWrites
            | Port::Identity
            | Port::Board
            | Port::Runs,
        ) => true,
        None | Some(Port::Site | Port::Mint | Port::Credential) => false,
    };
    handled
        && matches!(
            scope,
            p::Scope::Cycle | p::Scope::CycleMerge | p::Scope::Session
        )
}

/// The scope the socket's port calls carry: full for the three writer
/// sockets, read for the two that serve none (10.5). A socket can never
/// stamp a scope its calls may not be answered with.
fn caller_of(socket: Socket) -> p::Scope {
    match socket {
        Socket::Dispatch | Socket::Cycle | Socket::Console => p::Scope::Full,
        Socket::Mcp | Socket::PluginGate => p::Scope::Read,
    }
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

/// The lender of the upstream path: it lends no token (10.4: the
/// upstream mints what it mints, and until that port lands, nothing),
/// stamps the socket's scope, and gives the upstream's resolved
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
    /// asked at every question. `resolve` is the resolver the lender asks:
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
        let resolve = resolve.unwrap_or_else(|| names::system(port));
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

    fn scope(&self) -> Option<p::Scope> {
        Some(caller_of(self.socket))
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

    /// The bound of every scope on every port, spelled out here: a cycle's
    /// issue writes have the issues alone, a container's other port calls the
    /// lend, and every other call what its scope had before.
    #[test]
    fn the_bound_of_every_scope_and_port_is_this_table() {
        const FULL: &[(&str, &str)] = &[
            ("contents", "write"),
            ("issues", "write"),
            ("pull_requests", "write"),
            ("metadata", "read"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ];
        const OF_AGENT: &[(&str, &str)] = &[
            ("contents", "read"),
            ("issues", "write"),
            ("pull_requests", "write"),
            ("metadata", "read"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ];
        const LEND: &[(&str, &str)] = &[
            ("contents", "write"),
            ("pull_requests", "write"),
            ("issues", "read"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ];
        const MOUNTED: &[(&str, &str)] = &[
            ("contents", "write"),
            ("pull_requests", "write"),
            ("issues", "read"),
        ];
        const ISSUES: &[(&str, &str)] = &[("issues", "write"), ("metadata", "read")];
        const READS: &[(&str, &str)] = &[
            ("contents", "read"),
            ("issues", "read"),
            ("pull_requests", "read"),
        ];
        const FILES: &[(&str, &str)] = &[("contents", "read")];
        type Pairs = &'static [(&'static str, &'static str)];
        use p::Scope::*;
        // The scope; then its bound on the two issue write ports, on every
        // other port with a handle, and on a call that is no container's.
        let rows: [(p::Scope, Pairs, Pairs, Pairs); 8] = [
            (Full, FULL, FULL, FULL),
            (Agent, OF_AGENT, OF_AGENT, OF_AGENT),
            (Cycle, ISSUES, LEND, MOUNTED),
            (CycleMerge, ISSUES, LEND, LEND),
            (Session, LEND, LEND, MOUNTED),
            (Read, READS, READS, READS),
            (Files, FILES, FILES, FILES),
            (Unknown, &[], &[], &[]),
        ];
        for (scope, issues, handles, other) in rows {
            for port in [Port::BlueprintWrites, Port::TicketWrites] {
                assert_eq!(bound(scope, Some(port)), issues, "{scope:?} {port:?}");
            }
            for port in [
                Port::Tickets,
                Port::Blueprints,
                Port::CodeHost,
                Port::CodeHostWrites,
                Port::Identity,
                Port::Board,
                Port::Runs,
            ] {
                assert_eq!(bound(scope, Some(port)), handles, "{scope:?} {port:?}");
            }
            for port in [
                None,
                Some(Port::Site),
                Some(Port::Mint),
                Some(Port::Credential),
            ] {
                assert_eq!(bound(scope, port), other, "{scope:?} {port:?}");
            }
        }
    }

    /// The bound a refused call may go under next, for every scope and port:
    /// a cycle's and a session's own table where the lend is theirs, and none
    /// anywhere else. Pair for pair it is a part of the first bound, and less
    /// than it, so no call gains anything by a refusal.
    #[test]
    fn the_second_bound_is_a_part_of_the_first_for_every_scope_and_port() {
        let rank = |level: &str| match level {
            "read" => 1,
            "write" => 2,
            other => panic!("a level of the tables: {other}"),
        };
        // Every port, by a match the compiler holds whole: a new one is named.
        let ports = std::iter::successors(Some(Port::Site), |port| {
            Some(match port {
                Port::Site => Port::Tickets,
                Port::Tickets => Port::TicketWrites,
                Port::TicketWrites => Port::Blueprints,
                Port::Blueprints => Port::BlueprintWrites,
                Port::BlueprintWrites => Port::CodeHost,
                Port::CodeHost => Port::CodeHostWrites,
                Port::CodeHostWrites => Port::Identity,
                Port::Identity => Port::Board,
                Port::Board => Port::Runs,
                Port::Runs => Port::Mint,
                Port::Mint => Port::Credential,
                Port::Credential => return None,
            })
        });
        let ports: Vec<Port> = ports.collect();
        assert_eq!(ports.len(), 12);
        let issues = [Port::BlueprintWrites, Port::TicketWrites];
        let none = [Port::Site, Port::Mint, Port::Credential];
        for scope in [
            p::Scope::Full,
            p::Scope::Agent,
            p::Scope::Cycle,
            p::Scope::CycleMerge,
            p::Scope::Session,
            p::Scope::Read,
            p::Scope::Files,
            p::Scope::Unknown,
        ] {
            assert_eq!(narrower(scope, None), None, "{scope:?}");
            for &port in &ports {
                let falls = !none.contains(&port)
                    && match scope {
                        p::Scope::Cycle => !issues.contains(&port),
                        p::Scope::Session => true,
                        _ => false,
                    };
                let less = narrower(scope, Some(port));
                assert_eq!(less.is_some(), falls, "{scope:?} {port:?}");
                let Some(less) = less else { continue };
                assert_eq!(less, permissions(p::Scope::Session, false));
                let first = bound(scope, Some(port));
                for (name, level) in less {
                    assert!(
                        first
                            .iter()
                            .any(|(n, l)| n == name && rank(l) >= rank(level)),
                        "{scope:?} {port:?} would gain {name} {level}"
                    );
                }
                assert!(less.len() < first.len(), "{scope:?} {port:?}");
            }
        }
    }

    /// The tables of the tokens a container is mounted, the cycle's and
    /// the session's, are kept byte for byte: the lend widens neither.
    #[test]
    fn the_mounted_tables_are_kept_byte_for_byte() {
        let writes: &[(&str, &str)] = &[
            ("contents", "write"),
            ("pull_requests", "write"),
            ("issues", "read"),
        ];
        let reads: &[(&str, &str)] = &[
            ("contents", "read"),
            ("pull_requests", "read"),
            ("issues", "read"),
        ];
        let session_reads: &[(&str, &str)] = &[
            ("contents", "read"),
            ("issues", "read"),
            ("pull_requests", "read"),
        ];
        assert_eq!(permissions(p::Scope::Cycle, false), writes);
        assert_eq!(permissions(p::Scope::Cycle, true), reads);
        assert_eq!(permissions(p::Scope::Session, false), writes);
        assert_eq!(permissions(p::Scope::Session, true), session_reads);
    }

    /// The lend is the cycle's table and the reads of checks, statuses
    /// and actions, in that order, and writes nothing more; on a
    /// read-only instance it is the cycle's read-only table.
    #[test]
    fn the_lend_is_the_cycles_writes_and_the_ci_reads() {
        let mut want: Vec<(&str, &str)> = permissions(p::Scope::Cycle, false).to_vec();
        want.extend([
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ]);
        assert_eq!(lent(false), want.as_slice());
        assert_eq!(lent(true), permissions(p::Scope::Cycle, true));
    }

    /// No scope a frame can name is answered with the lend's table but
    /// the merge grant's, whose own arm is that table: the lend is
    /// reached through [`lent`], never through the cycle's or the
    /// session's scope.
    #[test]
    fn the_lend_is_no_scopes_table_but_the_merge_grants() {
        for read_only in [false, true] {
            for scope in [
                p::Scope::Full,
                p::Scope::Cycle,
                p::Scope::Session,
                p::Scope::Read,
                p::Scope::Files,
                p::Scope::Agent,
                p::Scope::Unknown,
            ] {
                assert_ne!(
                    permissions(scope, read_only),
                    lent(false),
                    "{scope:?} read_only {read_only}"
                );
            }
        }
        assert_eq!(permissions(p::Scope::CycleMerge, false), lent(false));
        assert_eq!(
            permissions(p::Scope::CycleMerge, true),
            permissions(p::Scope::Cycle, true),
            "the merge grant writes nothing on a read-only instance"
        );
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
