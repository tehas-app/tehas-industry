//! `http.request`, the host function an adapter reaches the network by
//! (docs/specs/2026-11-25-plugins-2.0.0-operator.md, 10.3 and 10.4). The
//! gate holds the credential and sends a request only to a granted origin,
//! on a route of the port call in flight, within the call's deadline, its
//! paging limit, its writes and the pass's request budget. It records every
//! request, refused ones too, while the pass's requests it answers without
//! sending keep their cap (`Limits::unsent`): past it each is answered
//! `cut`, and only the first of those is recorded, as held.
//!
//! The gate judges every call against the grant's reach: the roots and
//! exact rows the adapter may reach, the one persisted document, the
//! search rule and the authored shape it writes back to, all said once in
//! tehas's words by `tehas_ports::Reach`. A grant of no reach keeps those
//! rules inert: no reach, no rows, no endpoint, no search and no authored
//! write to hold.
//!
//! On a graphql route the adapter sends no document: its body is one JSON
//! object of an `operation`, the name of a persisted operation one of the
//! call's routes sends, and `variables`: the adapter's own typed
//! variables, each name of the operation's that the reach lets it give,
//! every other variable filled by the host. The host sends the text it
//! holds for that name with every variable filled, the repository from
//! the instance, the others from the port call's typed arguments or the
//! adapter's given values, each held to its declared type first, and
//! refuses any other body before its first byte: a batch, a document, a
//! name the call does not send, a variable the adapter may not give, a
//! value outside its type, or a search string that asks more than the
//! instance's repository. A body past the adapter's own cap, or the cap
//! of every route it may name, is refused before it is read. A route of
//! no persisted operation never sends to the GraphQL endpoint, and a
//! request or a redirect onto a REST search is held to the reach's own
//! search rule: its key names the instance's repository once. A gate of
//! no repository begins no call with a search route, and a call that
//! edits an authored document on a reach that holds no authored row never
//! begins.
//!
//! The gate holds a comment write to what GitHub answered, not to what
//! the adapter claims. During the call that edits a comment it records,
//! from the answer GitHub gives to the GET of the comment the call names,
//! that author's id and whether its type said `Bot`; a write on the
//! comment path passes only as the PATCH of that same comment, once the
//! recorded author is a bot of the factory's own id the shim gave the
//! call. The record is bound to where the read went: only the 2xx answer
//! of the origin that carries the factory's credential records, and the
//! write must name that same origin and that same plain path, so an
//! answer carried onto another origin by a redirect records nothing.
//! Every other comment write is refused before its first byte. The rule
//! holds the issue comment shape alone: no port method today edits a
//! review or a commit comment, and the rule widens with the port.
//!
//! - `grant`: the granted origins, a port call's routes and the caps.
//! - `rules`: the path, value and header rules, pure.
//! - `wire`: the gate's edges, the wire and the keys, and its records.
//!
//! Through an upstream (10.4) the gate asks core for no token. A request
//! of the factory's class leaves with the calling socket's bound in its
//! place, a person's with the person's token, and every request with the
//! call's request id and the addresses core resolved; a request that
//! lacks what the upstream needs is held before the wire. The gate holds
//! every stamp to the instance that formed it: the ids it formed it keeps
//! in `held`, per instance, bounded and expiring with the stamp's life,
//! and a stamp whose id it does not hold is held as unformed before the
//! wire, this instance's own included once the id has left. An answer that
//! names the upstream's own error is a fault, never success and never
//! followed, and a redirect keeps the rules of 10.3 and 10.4.
//!
//! What the gate leaves to its callers: the egress connection and its
//! address checks (10.5); the addresses come with the call, as core
//! resolved them (5.2), and the gate never picks one; the route table read
//! from `routes.json` and the signed entry, `dist/operations.json` among
//! them; streamed downloads; the records' store.

pub mod grant;
pub mod held;
// The fuzz bodies reach the same rules the gate calls.
#[cfg(not(any(feature = "fuzzing", test)))]
mod rules;
#[cfg(any(feature = "fuzzing", test))]
pub(crate) mod rules;
pub mod wire;

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use tehas_ports::reach::edge::{Proof, Taken, Values};
use tehas_ports::{Authored, Reach, Search, Sent, Token};
use url::Url;

use crate::bindings::tehas::adapter::http::{Answer, Error, Host, Outbound, Rule};
use crate::bindings::tehas::adapter::outcome as w;
use grant::{
    adapter_ok, names_path, writes, Body, Call, Credential, Grant, Limits, Route, Type, Var,
};
use wire::{Cause, Decision, Fault, Keys, Outgoing, Record, Stamp, Wire};

/// The request gate of one adapter instance, for one pass.
pub struct Gate<W, K> {
    plugin: String,
    instance: String,
    /// The instance's repository, as `owner/name`, that every search is
    /// held to; None holds no search, so a search route never begins.
    repository: Option<String>,
    grant: Grant,
    limits: Limits,
    wire: W,
    keys: K,
    /// What is left of the pass's request budget.
    left: u32,
    /// The request ids this host formed, shared by its gates: a stamp
    /// answers only while the instance that formed its id holds it.
    held: Arc<held::Held>,
    call: Option<InFlight>,
    records: Vec<Record>,
    /// The requests of the pass answered without being sent.
    unsent: u32,
    /// The page size the last request asked past [`PAGE_MOST`], when the
    /// gate refused it for that.
    paged: Option<u64>,
}

/// The most items a graphql read may ask a page. GitHub gives at most 100
/// and refuses the whole query of one that asks more (an answer of 200
/// whose errors say `EXCESSIVE_PAGINATION`), so the gate refuses it first.
pub const PAGE_MOST: u64 = 100;

/// The variables of a graphql read that size its pages.
const PAGE_SIZES: [&str; 2] = ["first", "notes"];

/// The words of a read refused for asking `asked` items a page.
pub fn page_words(asked: u64) -> String {
    format!("the site gives at most {PAGE_MOST} items a page; the read asked {asked}")
}

/// The port call in flight, and what it has spent.
struct InFlight {
    call: Call,
    deadline: Instant,
    person: Option<Token>,
    made: u32,
    writes: u32,
    /// The routes, by index, of every write that is not idempotent whose
    /// request ended after a hop of it left, or may have, by anything but
    /// its answer: a `Sent::Maybe`, a refusal after the send, a fault or
    /// a cap (5.4).
    maybe: BTreeSet<usize>,
    /// What core sent with the call beside its token, as the keys gave
    /// it when the call began.
    stamp: Stamp,
    /// What the comment-edit rule holds for this call: set once, as the
    /// call begins, and dropped with it. None outside an edit call, so
    /// every comment write of one is refused.
    edit: Option<Edit>,
    /// The credential call in flight, armed once as the credential
    /// export is entered: the call's values, and what its answers have
    /// taken. None outside a credential call (tehas-app/tehas-factory#5179).
    credential: Option<CredentialCall>,
    /// An answer of the credential call in flight would not take: the
    /// whole call reads `Unread(Inconsistent)` to its caller, and the
    /// component has been refused the answer.
    unread: bool,
    /// The code host refused the credential call at its own edge: a
    /// 200 of the exchange that answers an error word and no token.
    /// The call reads `Forbidden` to its caller, not unread
    /// (tehas-app/tehas-factory#5533).
    refused: bool,
    /// Whether a request of this call has left the gate: since one left,
    /// no end of the call says that nothing was sent
    /// (tehas-app/tehas-factory#5533).
    out: bool,
    /// Whether the upstream may have taken a request of this call: one left
    /// and was not refused for the call's scope word.
    taken: bool,
    /// Whether the upstream refused a request of this call for its scope
    /// word.
    unknown: bool,
    /// The holder's assertion of the credential call in flight: asked
    /// of the holder once a call and held for the rows that follow it,
    /// the way the armed call itself is held. Outside a credential
    /// call no assertion is asked and none is kept
    /// (tehas-app/tehas-factory#5533).
    app: Option<Token>,
    /// Whether the assertion of the call has been asked already: the
    /// holder answers its assertion once a call.
    app_asked: bool,
    /// What the site last said to a stored query of this call: its status,
    /// or [`PAST`] for an answer past the bound.
    site_said: Option<u16>,
    /// The stored queries the upstream did not take in this call. None is
    /// sent a second time.
    not_taken: Vec<String>,
}

impl InFlight {
    /// The cause to keep of a request that `left` or not and failed for
    /// `cause`, if it did. [`Cause::ScopeNotServed`] says that nothing of
    /// the call was done, so it is kept only while the upstream refused
    /// every request of the call for its word: with one it may have taken,
    /// before or after, the cause is [`Cause::ScopeCut`].
    fn kept(&mut self, left: bool, cause: Option<Cause>) -> Option<Cause> {
        if cause == Some(Cause::ScopeNotServed) {
            self.unknown = true;
        } else {
            self.taken |= left;
        }
        match cause {
            Some(Cause::ScopeNotServed) if self.taken => Some(Cause::ScopeCut),
            None if left && self.unknown => Some(Cause::ScopeCut),
            cause => cause,
        }
    }
}

/// The credential call in flight: the values of one project's call,
/// from its caller and its holder, and what its answers have given.
/// The rows of the credential ports are rendered from these alone: the
/// component names the row and never holds a code, a secret or an
/// assertion (#5179).
struct CredentialCall {
    values: Values,
    taken: Taken,
}

/// What the comment-edit rule holds for the call in flight: the comment
/// id the shim's entry names (None where it names none, which no write
/// passes), the factory's own account id the handle was opened with
/// (None refuses every comment write), and what the read of that id
/// came back with. The record lives in the call alone: `end` drops it
/// and the next `begin` replaces it, so no read of one call ever serves
/// a write of another.
#[derive(Clone)]
struct Edit {
    named: Option<u64>,
    bot: Option<NonZeroU64>,
    read: Option<Read>,
}

/// The read of the comment the call names, as the gate saw it: the
/// origin that answered it with the factory's credential, the plain
/// segments of its path, the id it named, and the author that answer
/// gave. A write passes only on the same origin and the same path the
/// read went to: the answer of another origin, or of another path of
/// this one, holds no write.
#[derive(Clone)]
struct Read {
    origin: String,
    segs: Vec<String>,
    id: u64,
    author: Author,
}

/// The author of a comment as GitHub's answer named it: its id, and
/// whether its type said `Bot` exactly.
#[derive(Clone)]
struct Author {
    id: u64,
    bot: bool,
}

/// Every route of the call in flight that names one request's filled
/// path, by index, and the class they share: the class the request is
/// charged as, whichever route the adapter asked by name. `begin` refuses
/// routes of one origin and method that can name one path and differ in
/// class, so they agree.
struct Hit {
    routes: Vec<usize>,
    write: bool,
    idempotent: bool,
}

impl Hit {
    /// The routes of `routes` on `origin` with `method` that name `path`,
    /// or None where none does or two of them differ in class. A file
    /// tail is named by its whole path, folders and all: the charging
    /// asks [`grant::names_path`], which stretches the overlap over a
    /// tail and otherwise stays the overlap itself.
    fn of(routes: &[Route], origin: &str, method: &str, path: &str) -> Option<Hit> {
        let named: Vec<(usize, &Route)> = routes
            .iter()
            .enumerate()
            .filter(|(_, r)| r.origin == origin && r.method == method && names_path(r, path))
            .collect();
        let (_, one) = named.first()?;
        let (write, idempotent) = (one.write, one.idempotent);
        named
            .iter()
            .all(|(_, r)| r.write == write && r.idempotent == idempotent)
            .then(|| Hit {
                routes: named.iter().map(|(i, _)| *i).collect(),
                write,
                idempotent,
            })
    }

    /// Whether a write on these routes is past the call's writes, or
    /// follows a write on any of them that may have gone out while
    /// sending twice is not sending once.
    fn held(&self, f: &InFlight) -> bool {
        self.write
            && (f.writes >= f.call.writes
                || (!self.idempotent && self.routes.iter().any(|r| f.maybe.contains(r))))
    }
}

/// Why a port call could not begin.
#[derive(Debug, PartialEq, Eq)]
pub enum Begin {
    /// Another is in flight.
    InFlight,
    /// The call breaks a rule of its routes, or a person's call came with
    /// no token.
    Invalid(String),
    /// The pass's budget cannot hold the call's writes.
    Spent,
    /// The call's deadline, less the margin each hop keeps, has come: no
    /// request of it may leave.
    Late,
}

/// A request the gate let through, built.
struct Built {
    hit: Hit,
    url: Url,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    /// The name of the release's stored query the body is, which the host
    /// wrote and asks of its own project.
    stored: Option<String>,
}

/// [`InFlight::site_said`] of an answer that was too large to be read.
const PAST: u16 = 0;

const REDIRECTS: [u16; 5] = [301, 302, 303, 307, 308];

/// The port method whose comment write the gate holds to the author the
/// supplier's answer named. The name is the shim's own entry, which the
/// host hands the gate as the call begins, never a word of the plugin.
const EDIT_COMMENT: &str = "blueprint-writes.edit_comment";

/// The most bytes of the adapter's body on a graphql route: an
/// operation's name and its typed variables, read before any route's cap.
const ADAPTER_BODY: usize = 4096;

/// The status of the plain denial the gate answers for a refusal of the
/// site: the standing denial word of the route's own status reading.
const DENIED: u16 = 403;

/// The most one sink call takes: it stands in place of a request's own
/// bound. The call's deadline still holds: a sink runs to the earlier of
/// the two, and a hop that sees no byte for a while ends by the wire's
/// silence rule.
pub use crate::caller::SINK_CALL_CAP;

/// The most bytes of the encoded query a hop carries on keys its route
/// does not list, of the store's signed address (tehas-app/tehas-factory#5526).
pub const SIGNED_QUERY: usize = 8 << 10;

/// The stream one sink hop's 200 answer is cut into, with the port's own
/// bound on its bytes. The bytes are the caller's: what reached `into`
/// stays written, and a hop cut short is the answer's end, not a undoing.
struct Sink<'a> {
    limit: u64,
    into: &'a mut dyn std::io::Write,
}

/// The writer a sink hop's bytes are passed through: a rolling window
/// that holds back, at the tail of what it was given, the length of the
/// longest secret minus one, so no byte of a secret is passed on before
/// the bytes that follow it have been read with it. Each round of bytes
/// is tested, tail first, against every secret the call may carry and
/// against the keys' own `secret_in`. A hit stops the stream and says
/// so; the caller of this writer then ends the call and says the file is
/// not to be used.
struct HeldBack<'a, K: Keys> {
    into: &'a mut dyn std::io::Write,
    secrets: Vec<Vec<u8>>,
    longest: usize,
    keys: &'a K,
    /// The bytes read but not passed on: the tail a following round is
    /// read with, so a secret begun in what is passed on and ended in
    /// what follows is read whole before a byte of it leaves.
    tail: Vec<u8>,
    hit: bool,
    broke: bool,
    count: u64,
}

impl<'a, K: Keys> HeldBack<'a, K> {
    fn new(into: &'a mut dyn std::io::Write, keys: &'a K, secrets: Vec<Vec<u8>>) -> Self {
        let longest = secrets
            .iter()
            .map(|s| s.len())
            .max()
            .unwrap_or(0)
            .max(keys.longest_secret())
            .max(1);
        HeldBack {
            into,
            secrets,
            longest,
            keys,
            tail: Vec::new(),
            hit: false,
            broke: false,
            count: 0,
        }
    }

    /// The bytes a round may pass on: all but the hold-back tail. Every
    /// window of bytes read so far is tested each round, the held-back
    /// tail among them: a secret begun in bytes that may pass on cannot
    /// end before the tail, so it is read whole, in the round where its
    /// last byte arrives, before a byte of it leaves.
    fn check(&mut self, data: &[u8]) {
        if self.hit || self.broke {
            return;
        }
        let mut buf = std::mem::take(&mut self.tail);
        buf.extend_from_slice(data);
        let hold = (self.longest - 1).min(buf.len());
        let cut = buf.len() - hold;
        if self.found(&buf) {
            self.hit = true;
            self.tail = Vec::new();
            return;
        }
        if self.into.write_all(&buf[..cut]).is_err() {
            self.broke = true;
            self.tail = Vec::new();
            return;
        }
        self.count += cut as u64;
        self.tail = buf[cut..].to_vec();
    }

    /// Whether `round` carries any secret: one of the call's tokens, or
    /// one the keys know of.
    fn found(&self, round: &[u8]) -> bool {
        self.keys.secret_in(round)
            || self
                .secrets
                .iter()
                .any(|s| round.windows(s.len()).any(|w| w == s))
    }

    /// The hop's stream ended: every window of what was read has been
    /// tested with the round that completed it, and what still stands
    /// held back carries no secret. The caller writes it only for an
    /// answer the gate keeps whole.
    fn finish(self) -> Left {
        Left {
            hit: self.hit,
            broke: self.broke,
            passed: self.count,
            tail: self.tail,
        }
    }
}

impl<K: Keys> std::io::Write for HeldBack<'_, K> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.hit || self.broke {
            // The stream is over: the wire stops reading and the gate
            // says why from what this writer left behind.
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "held back",
            ));
        }
        self.check(data);
        if self.hit || self.broke {
            return Err(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe,
                "held back",
            ));
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.into.flush()
    }
}

/// The graphql route of `routes` a request's `body` names, and the body
/// the host sends for it: the route's operation, its text and name, and
/// every variable the route fills. The adapter's body is one JSON object
/// of `operation`, a string, and `variables`: its own typed variables,
/// each name the reach lets the adapter give of `op` and `reach`, each
/// value of the declared type before any effect. `Body` for any other:
/// none, an array (a batch), a document, a field besides those two,
/// `variables` left out, a name that is no variable the adapter may give
/// (which the reach's own rule [`adapter_ok`] holds, the rule the route
/// table read by `persisted_ok`); a required variable left out; an
/// argument not of its type; or for a search string (the reach's search
/// rule `search`) that is not one of its `one_repository` of
/// `repository`, or with no repository. `Route` for a name no route of
/// `routes` sends. A page asked past [`PAGE_MOST`], whoever filled it,
/// is `Body` too, with the size it asked.
fn operation_body<'a>(
    routes: impl Iterator<Item = &'a Route>,
    body: Option<&[u8]>,
    repository: Option<&str>,
    reach: Option<&Reach>,
) -> Result<(&'a Route, Vec<u8>), Unfit> {
    let (r, sent, asked) =
        operation_request(routes, body, repository, reach).map_err(Unfit::Rule)?;
    if let Some(asked) = asked.filter(|n| *n > PAGE_MOST) {
        return Err(Unfit::Page(asked));
    }
    Ok((r, sent))
}

/// Why the gate refuses a graphql body: a rule, or the page size it
/// asked past [`PAGE_MOST`], which the adapter is told as `Body`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unfit {
    Rule(Rule),
    Page(u64),
}

impl Unfit {
    fn rule(self) -> Rule {
        match self {
            Unfit::Rule(r) => r,
            Unfit::Page(_) => Rule::Body,
        }
    }
}

/// The graphql route of `routes` a request's `body` names, the body the
/// host sends for it, and the largest page size it asks, as
/// [`operation_body`] reads them.
fn operation_request<'a>(
    mut routes: impl Iterator<Item = &'a Route>,
    body: Option<&[u8]>,
    repository: Option<&str>,
    reach: Option<&Reach>,
) -> Result<(&'a Route, Vec<u8>, Option<u64>), Rule> {
    use serde_json::Value;
    let Some(Value::Object(mut top)) = body.and_then(|b| serde_json::from_slice(b).ok()) else {
        return Err(Rule::Body);
    };
    let Some(Value::String(name)) = top.remove("operation") else {
        return Err(Rule::Body);
    };
    // The host fills every variable the adapter may not give: its object
    // holds its own alone, and is never left out.
    let Some(Value::Object(given)) = top.remove("variables") else {
        return Err(Rule::Body);
    };
    if !top.is_empty() {
        return Err(Rule::Body);
    }
    let Some((r, op)) = routes.find_map(|r| {
        r.persisted
            .as_ref()
            .filter(|o| o.name == name)
            .map(|o| (r, o))
    }) else {
        return Err(Rule::Route);
    };
    let Some(searches) = &op.searches else {
        return Err(Rule::Body);
    };
    // Every given name is a variable of the operation the reach lets the
    // adapter give, judged by the same rule the grant's half holds.
    for k in given.keys() {
        let adapter = match r.vars.iter().find(|(n, _)| n == k).map(|(_, v)| v) {
            Some(Var::Adapter(ty)) | Some(Var::Adapters(ty)) => adapter_ok(op, reach, k, *ty),
            _ => false,
        };
        if !adapter {
            return Err(Rule::Body);
        }
    }
    let typed = |v: &str, ty: Type| {
        if !rules::typed(v, ty) {
            return Err(Rule::Body);
        }
        Ok(match ty {
            Type::Number => Value::from(v.parse::<u64>().map_err(|_| Rule::Body)?),
            Type::Bool => Value::Bool(v == "true"),
            _ => Value::String(v.to_string()),
        })
    };
    // A value the adapter gives, of the type the route holds: a number, a
    // truth or text, each of its type before it is filled into the body.
    let given_of = |v: &Value, ty: Type| -> Result<Value, Rule> {
        let text = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) if ty == Type::Number => n.to_string(),
            Value::Bool(b) if ty == Type::Bool => b.to_string(),
            _ => return Err(Rule::Body),
        };
        typed(&text, ty)
    };
    let mut vars = serde_json::Map::new();
    for (k, v) in &r.vars {
        let value = match v {
            Var::Instance(v) => Value::String(v.clone()),
            Var::Argument(ty, Some(v)) => typed(v, *ty)?,
            // An optional argument the call gives no value is left out,
            // never null: the code host reads a null milestone as "no milestone"
            // (tehas-app/tehas-factory#5729).
            Var::Argument(_, None) => continue,
            Var::Arguments(ty, items) => Value::Array(
                items
                    .iter()
                    .map(|v| typed(v, *ty))
                    .collect::<Result<_, _>>()?,
            ),
            Var::Intent(..) => return Err(Rule::Body),
            Var::Adapter(ty) | Var::Adapters(ty) => {
                let list = matches!(v, Var::Adapters(_));
                match given.get(k.as_str()) {
                    Some(x) if list => {
                        let items = x.as_array().ok_or(Rule::Body)?;
                        Value::Array(
                            items
                                .iter()
                                .map(|x| given_of(x, *ty))
                                .collect::<Result<_, _>>()?,
                        )
                    }
                    Some(x) => given_of(x, *ty)?,
                    None => {
                        let required = op.variables.iter().any(|(n, t)| n == k && t.ends_with('!'));
                        if required {
                            return Err(Rule::Body);
                        }
                        Value::Null
                    }
                }
            }
        };
        vars.insert(k.clone(), value);
    }
    let asked = PAGE_SIZES
        .iter()
        .filter_map(|k| vars.get(*k).and_then(Value::as_u64))
        .max();
    let search = reach.and_then(|r| r.search.as_ref());
    for k in searches {
        match (vars.get(k), repository) {
            (Some(Value::String(q)), Some(repo))
                if search.is_some_and(|s| s.one_repository(q, repo)) => {}
            _ => return Err(Rule::Body),
        }
    }
    let sent = serde_json::json!({
        "query": op.text,
        "operationName": op.name,
        "variables": vars,
    });
    serde_json::to_vec(&sent)
        .map(|b| (r, b, asked))
        .map_err(|_| Rule::Body)
}

// The fuzz bodies (#3352) drive the two readers of a graphql route as the
// gate calls them: the body reader and the search rule, on the reach's
// own words. Under the default build both stay private to this module,
// as they were.
#[cfg(any(feature = "fuzzing", test))]
pub(crate) fn fuzz_operation_body<'a>(
    routes: impl Iterator<Item = &'a Route>,
    body: Option<&[u8]>,
    repository: Option<&str>,
    reach: Option<&Reach>,
) -> Result<(&'a Route, Vec<u8>), Rule> {
    operation_body(routes, body, repository, reach).map_err(Unfit::rule)
}

#[cfg(any(feature = "fuzzing", test))]
pub(crate) fn fuzz_one_repository(search: &Search, q: &str, repo: &str) -> bool {
    search.one_repository(q, repo)
}

/// The segments of `path`, each percent-decoded, lossily, in lowercase.
fn plain_segments(path: &str) -> Vec<String> {
    path.split('/')
        .map(|s| {
            let b = s.as_bytes();
            let mut out = Vec::with_capacity(b.len());
            let mut i = 0;
            while let Some(&c) = b.get(i) {
                let hex = b
                    .get(i + 1..i + 3)
                    .and_then(|h| std::str::from_utf8(h).ok())
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(h) if c == b'%' => {
                        out.push(h);
                        i += 3;
                    }
                    _ => {
                        out.push(c);
                        i += 1;
                    }
                }
            }
            String::from_utf8_lossy(&out).to_ascii_lowercase()
        })
        .collect()
}

/// Whether a path segment, decoded, is `word` in any case, or starts so
/// before a character no name holds: `search;x` is a search's segment.
fn names(s: &str, word: &str) -> bool {
    s.get(..word.len())
        .is_some_and(|h| h.eq_ignore_ascii_case(word))
        && !s[word.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
}

/// The word of the GraphQL endpoint, as the reach's persisted document
/// spells its path's last segment. None where the reach names no
/// document, which leaves the endpoint unnamed.
fn endpoint_word(reach: Option<&Reach>) -> Option<String> {
    Some(
        reach?
            .persisted
            .as_ref()?
            .path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|w| !w.is_empty())?
            .to_string(),
    )
}

/// Whether `path` is the GraphQL endpoint: its last segment, decoded,
/// names the reach's persisted document. Only a persisted operation's
/// route sends there, and a gate of no reach names no endpoint.
fn documents(reach: Option<&Reach>, path: &str) -> bool {
    let Some(word) = endpoint_word(reach) else {
        return false;
    };
    plain_segments(path.trim_end_matches('/'))
        .last()
        .is_some_and(|s| names(s, &word))
}

/// The comment id of a filled `path` of the authored shape `authored`
/// holds: Some(Ok(n)) where its segments end in the two words before the
/// authored path's id variable and a canonical decimal id, Some(Err(()))
/// where they end in the words and a segment that is no such id, and
/// None where the shape is another's, or the reach holds no authored
/// row. A trailing slash reads as absent, and a segment reads
/// percent-decoded and in any case, as the supplier may serve either
/// spelling: a write cannot reach the comment by a verb, a case or an
/// escape the rule does not see.
fn comment_of(authored: Option<&Authored>, path: &str) -> Option<Result<u64, ()>> {
    let a = authored?;
    let words: Vec<&str> = a
        .path
        .trim_end_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if words.len() < 3 || !words.last()?.starts_with('{') {
        return None;
    }
    let segs = plain_segments(path.trim_end_matches('/'));
    let n = segs.len();
    if n < 3
        || !names(&segs[n - 3], words[words.len() - 3])
        || !names(&segs[n - 2], words[words.len() - 2])
    {
        return None;
    }
    let id = segs.last()?;
    Some(
        id.parse::<u64>()
            .ok()
            .filter(|v| v.to_string() == *id)
            .ok_or(()),
    )
}

/// Why a write on a comment path is refused, None where the rule holds
/// it: only the PATCH of the comment the edit call names, on the same
/// origin and the same plain path the call's read went to, once that
/// answer named its author a bot of the factory's own id. The shim has
/// held the author already, believing the component's read; this is the
/// second, independent word, on what the supplier answered. A write of
/// any other verb, of another comment, of another origin or path than
/// the read's, of a call that is no edit, of a call given no bot id, or
/// of one that read no author, is refused. The read's last segment is
/// the id, compared as a number; the write's own spelling is held
/// canonical by [`comment_of`] alone.
fn author_rule(
    f: &InFlight,
    authored: Option<&Authored>,
    method: &str,
    origin: &str,
    path: &str,
) -> Option<Rule> {
    let written = comment_of(authored, path)?;
    if method == "GET" || method == "HEAD" {
        return None;
    }
    let segs = plain_segments(path.trim_end_matches('/'));
    let held = f.call.method == EDIT_COMMENT
        && authored.is_some_and(|a| method == a.write)
        && written.is_ok_and(|n| {
            f.edit.as_ref().is_some_and(|e| {
                e.bot.is_some_and(|bot| {
                    e.named == Some(n)
                        && e.read.as_ref().is_some_and(|r| {
                            r.origin == origin
                                && r.id == n
                                && r.segs[..r.segs.len() - 1] == segs[..segs.len() - 1]
                                && r.author.bot
                                && r.author.id == bot.get()
                        })
                })
            })
        });
    (!held).then_some(Rule::Route)
}

/// Whether a route of `call` searches: its path reaches a search of the
/// reach's, or its operation's text has one.
fn searches(call: &Call, reach: Option<&Reach>) -> bool {
    let search = reach.and_then(|r| r.search.as_ref());
    call.routes.iter().any(|r| {
        searching(search, &r.path)
            || r.persisted
                .as_ref()
                .is_some_and(|o| o.searches.as_ref().is_some_and(|s| !s.is_empty()))
    })
}

/// Whether `path` reaches a search: a segment, decoded, names the
/// reach's search field. A reach with no search names none.
fn searching(search: Option<&Search>, path: &str) -> bool {
    let Some(field) = search.and_then(|s| s.field.as_deref()) else {
        return false;
    };
    plain_segments(path).iter().any(|s| names(s, field))
}

/// Whether a search of `search` may take query key `key` of type `ty`:
/// the search's own key, which the search rule holds, one of the words
/// of a search's order, of a text the request rule holds to the order's
/// own words, or a key of no free text that is no other form of the
/// search key, such as `Q` or `q[]`.
fn search_key(search: &Search, key: &str, ty: grant::Type) -> bool {
    search.key.as_deref() == Some(key)
        || (search
            .order
            .as_ref()
            .is_some_and(|o| o.keys().any(|k| k == key))
            && matches!(ty, grant::Type::Text(_)))
        || !(matches!(ty, grant::Type::Text(_))
            || search
                .key
                .as_deref()
                .is_some_and(|q| key.eq_ignore_ascii_case(q))
            || key.contains(['[', ']']))
}

/// Whether the value `v` of a search's order word `key` is one of that
/// word's own words, as the reach's search holds them.
fn order_holds(search: &Search, key: &str, v: &str) -> bool {
    search
        .order
        .as_ref()
        .is_some_and(|o| o.get(key).is_some_and(|w| w.iter().any(|x| x == v)))
}

/// Whether the variables of a route and of the entry's row are the
/// same: the same names, each of the same source, and, where the route
/// types a variable, the kind word the row wears is that type's own
/// word, the pairing the gate's kind law keeps
/// (`the_gate_and_the_fill_take_the_same_values_by_kind`). The vetted
/// arm reads the two templates as equal; this asks the braces that
/// fill them, and closes a door nobody uses
/// (tehas-app/tehas-factory#5515).
fn route_vars_are_the_rows(route: &Route, row: &tehas_ports::Exact) -> bool {
    let source = |v: &Var| match v {
        Var::Instance(_) => tehas_ports::Source::Instance,
        Var::Intent(..) => tehas_ports::Source::Intent,
        Var::Adapter(_) | Var::Adapters(_) => tehas_ports::Source::Adapter,
        Var::Argument(..) | Var::Arguments(..) => tehas_ports::Source::Argument,
    };
    let kind = |v: &Var| {
        let ty = match v {
            Var::Adapter(t) | Var::Adapters(t) | Var::Argument(t, _) | Var::Arguments(t, _) => *t,
            Var::Instance(_) | Var::Intent(..) => return None,
        };
        Some(match ty {
            Type::Number => "number".to_string(),
            Type::BigId => "bigid".to_string(),
            Type::Sha => "sha".to_string(),
            Type::Ref => "ref".to_string(),
            Type::Tag => "tag".to_string(),
            Type::Filename => "filename".to_string(),
            Type::Label => "label".to_string(),
            Type::Login => "login".to_string(),
            Type::Datetime => "datetime".to_string(),
            Type::Bool => "bool".to_string(),
            Type::Cursor => "cursor".to_string(),
            Type::Text(n) => format!("text({n})"),
        })
    };
    route.vars.len() == row.vars.len()
        && route.vars.iter().all(|(name, v)| {
            row.vars
                .get(name)
                .is_some_and(|rv| rv.source == source(v) && kind(v).is_none_or(|k| k == rv.ty))
        })
}

/// Why a request on `route`, at its filled `path` with `query`, would
/// carry a document or a search past the search rule: `Route` for the
/// GraphQL endpoint on a route of no persisted operation; `Query` for a
/// search on a gate of no `repository`, that asks no `q`, whose `q` is
/// not one of its `one_repository`, whose order word is none of its words,
/// or that takes another key [`search_key`] refuses. A search always
/// names a repository: its `q` must be present and hold the instance's
/// name alone, so the search of the world, which names none, is refused
/// as surely as one of another. Its callers refuse a key given twice
/// before it.
fn unheld(
    repository: Option<&str>,
    reach: Option<&Reach>,
    route: &Route,
    path: &str,
    query: &[(String, String)],
) -> Option<Rule> {
    if route.persisted.is_none() && documents(reach, path) {
        return Some(Rule::Route);
    }
    let search = reach.and_then(|r| r.search.as_ref());
    if !searching(search, path) {
        return None;
    }
    // `searching` held, so the reach names this search.
    let s = search?;
    let Some(repo) = repository else {
        return Some(Rule::Query);
    };
    let asked = query
        .iter()
        .any(|(k, v)| s.key.as_deref() == Some(k.as_str()) && s.one_repository(v, repo));
    let held = asked
        && query.iter().all(|(k, v)| {
            let ty = route.query.iter().find(|(q, _)| q == k).map(|(_, t)| *t);
            match ty {
                _ if s.key.as_deref() == Some(k.as_str()) => s.one_repository(v, repo),
                Some(ty) if s.order.as_ref().is_some_and(|o| o.contains_key(k)) => {
                    search_key(s, k, ty) && order_holds(s, k, v)
                }
                Some(ty) => search_key(s, k, ty),
                None => false,
            }
        });
    (!held).then_some(Rule::Query)
}

/// Whether a variable is named like a repository's locator, case and `_`
/// aside: `owner`, `name`, `nameWithOwner`, or a name that starts `repo`,
/// beside the words the reach names beside them.
fn locator(reach: Option<&Reach>, key: &str) -> bool {
    let fold = |s: &str| -> String {
        s.chars()
            .filter(|c| *c != '_')
            .flat_map(char::to_lowercase)
            .collect()
    };
    let key = fold(key);
    if matches!(key.as_str(), "owner" | "name" | "namewithowner") || key.starts_with("repo") {
        return true;
    }
    reach.is_some_and(|r| {
        r.locators.iter().any(|w| {
            let w = fold(w);
            !w.is_empty() && (key == w || key.starts_with(&w))
        })
    })
}

impl<W: Wire, K: Keys> Gate<W, K> {
    /// The gate of `plugin`'s adapter in `instance`, whose repository,
    /// `owner/name`, is `repository`.
    pub fn new(
        plugin: &str,
        instance: &str,
        repository: Option<&str>,
        grant: Grant,
        limits: Limits,
        wire: W,
        keys: K,
    ) -> Gate<W, K> {
        Gate {
            plugin: plugin.to_string(),
            instance: instance.to_string(),
            repository: repository.map(str::to_string),
            grant,
            left: limits.pass,
            limits,
            wire,
            keys,
            held: held::Held::shared(),
            call: None,
            records: Vec::new(),
            unsent: 0,
            paged: None,
        }
    }

    /// The words of the last request, where the gate refused it for
    /// asking more than [`PAGE_MOST`] items a page.
    pub fn page_refused(&self) -> Option<String> {
        self.paged.map(page_words)
    }

    /// The gate's set of formed ids: the one the process shares by
    /// default, another where a law keeps its calls apart from the rest
    /// or runs the bound out.
    pub fn holding(mut self, held: Arc<held::Held>) -> Gate<W, K> {
        self.held = held;
        self
    }

    /// Opens `call`, to end by `deadline`. A call begun with no more than
    /// the margin left is refused before anything of it is reserved or
    /// sent (10.9, #4493). A write call reserves its writes from the
    /// pass's budget here, or is refused whole. `person` is the token of
    /// the person a `Credential::Person` call serves, valid until the call
    /// ends.
    pub fn begin(
        &mut self,
        call: Call,
        deadline: Instant,
        person: Option<Token>,
    ) -> Result<(), Begin> {
        self.open(call, deadline, person, false)
    }

    /// Opens one credential call of the credential ports, planned by the
    /// host from the rows of the vetted entry
    /// (`Table::credential_call`): the same opening as [`Gate::begin`],
    /// save that the gate holds such a route by the row itself
    /// ([`Call::check_entry`], tehas-app/tehas-factory#5533). The rows
    /// are of the entry's own grammar, held at the acceptance of the
    /// entry, and are never sent through the rules that judge a template
    /// the adapter speaks; a person never rides a credential call, so
    /// this opening has no token to pair.
    pub fn begin_entry(&mut self, call: Call, deadline: Instant) -> Result<(), Begin> {
        self.open(call, deadline, None, true)
    }

    /// The one opening: the last call's place clear, the deadline whole,
    /// the call held to its rules — the rules of a spoken template for a
    /// call of the table, the rules of the row itself for a call planned
    /// from the entry — the writes reserved from the pass's budget, and
    /// the stamp formed as the call begins.
    fn open(
        &mut self,
        call: Call,
        deadline: Instant,
        person: Option<Token>,
        entry: bool,
    ) -> Result<(), Begin> {
        if self.call.is_some() {
            return Err(Begin::InFlight);
        }
        let last = deadline.checked_sub(self.limits.margin);
        if last.is_none_or(|last| last <= Instant::now()) {
            return Err(Begin::Late);
        }
        if entry {
            call.check_entry(&self.grant).map_err(Begin::Invalid)?;
        } else {
            call.check(&self.grant).map_err(Begin::Invalid)?;
            let reach = self.grant.reach();
            if self.repository.is_none() && searches(&call, reach) {
                return Err(Begin::Invalid(format!(
                    "{}: a search route on a gate of no repository",
                    call.method
                )));
            }
            if reach.is_some()
                && call.method == EDIT_COMMENT
                && !reach.is_some_and(|r| r.authored.is_some())
            {
                return Err(Begin::Invalid(format!(
                    "{}: no authored row to hold the edit to",
                    call.method
                )));
            }
        }
        if (call.credential == Credential::Person) != person.is_some() {
            return Err(Begin::Invalid(format!(
                "{}: a person's token goes with a person's call alone",
                call.method
            )));
        }
        if call.writes > self.left {
            return Err(Begin::Spent);
        }
        self.left -= call.writes;
        let stamp = self.keys.stamp();
        // The stamp of a call on the upstream path is formed as the call
        // begins: its id is held to this instance for the life of the
        // call, and a request goes out under it only while it is held.
        if self.wire.upstream() {
            if let Some(id) = stamp.request {
                self.held.form(&self.instance, id, deadline);
            }
        }
        self.call = Some(InFlight {
            call,
            deadline,
            person,
            made: 0,
            writes: 0,
            maybe: BTreeSet::new(),
            stamp,
            edit: None,
            credential: None,
            unread: false,
            refused: false,
            out: false,
            taken: false,
            unknown: false,
            app: None,
            app_asked: false,
            site_said: None,
            not_taken: Vec::new(),
        });
        Ok(())
    }

    /// Arms the call in flight as a credential call of one project:
    /// its values, from its caller and its holder, answer the rows of
    /// the credential ports alone. The gate renders every such row from
    /// these; the component never holds a code, a secret or the
    /// App's assertion. Nothing to arm outside a call, and one call
    /// arms once (#5179).
    pub fn arm_credential(&mut self, values: Values) {
        if let Some(f) = self.call.as_mut() {
            if f.credential.is_none() {
                // The opening seeds the closed list of the two words
                // the call itself brings: code and back stand taken
                // from the first row, so a row whose variable has the
                // taken source fills from what the call gave and not
                // from nothing (tehas-app/tehas-factory#5533). No
                // other word is seeded: the taken table still holds
                // only what a proof read, beside these two.
                let mut taken = Taken::default();
                if let Some(code) = values.code.as_ref() {
                    taken.seed("code", code.expose());
                }
                if let Some(back) = values.back.as_ref() {
                    taken.seed("back", back);
                }
                f.credential = Some(CredentialCall { values, taken });
            }
        }
    }

    /// Whether an answer of the credential call in flight would not
    /// take: the call reads unread to its caller whatever the export
    /// answered.
    pub fn credential_unread(&self) -> bool {
        self.call.as_ref().is_some_and(|f| f.unread)
    }

    /// Whether the code host refused the credential call at its own
    /// edge: a 200 of the exchange that answered an error word and no
    /// token. The call reads Forbidden to its caller, not unread
    /// (tehas-app/tehas-factory#5533).
    pub fn credential_refused(&self) -> bool {
        self.call.as_ref().is_some_and(|f| f.refused)
    }

    /// What the credential call in flight has taken out of its answers,
    /// for the host to read into the end's items. None outside a
    /// credential call.
    pub fn credential_taken(&self) -> Option<&Taken> {
        self.call
            .as_ref()
            .and_then(|f| f.credential.as_ref())
            .map(|c| &c.taken)
    }

    /// The comment-edit rule of the call in flight, when its method is
    /// the edit: the comment id the shim's entry names, held to a
    /// canonical decimal or to none, and the factory's own account id the
    /// handle was opened with. A call of another method, and no call at
    /// all, take nothing: its comment writes meet no record to pass.
    pub fn edits(&mut self, named: Option<&str>, bot: Option<NonZeroU64>) {
        let Some(f) = self.call.as_mut() else {
            return;
        };
        if f.call.method != EDIT_COMMENT {
            return;
        }
        f.edit = Some(Edit {
            named: named.and_then(|s| s.parse::<u64>().ok().filter(|v| v.to_string() == s)),
            bot,
            read: None,
        });
    }

    /// Ends the call in flight: its tokens are dropped, and the writes it
    /// reserved and did not make go back to the pass. Neither count can
    /// pass its bounds.
    pub fn end(&mut self) {
        if let Some(f) = self.call.take() {
            let unmade = f.call.writes.saturating_sub(f.writes);
            self.left = self.left.saturating_add(unmade);
        }
    }

    /// What is left of the pass's request budget.
    pub fn left(&self) -> u32 {
        self.left
    }

    /// Every request so far, oldest first.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    pub fn wire(&self) -> &W {
        &self.wire
    }

    pub fn wire_mut(&mut self) -> &mut W {
        &mut self.wire
    }

    pub fn keys(&self) -> &K {
        &self.keys
    }

    /// `req` held to the grant and the call in flight, and built.
    fn check(&mut self, req: &Outbound) -> Result<Built, Error> {
        let refused = |r| Err(Error::Refused(r));
        let Some(f) = &self.call else {
            return refused(Rule::NoCall);
        };
        let Some(origin) = self.grant.origin(&req.origin) else {
            return refused(Rule::Origin);
        };
        if !origin.methods.contains(&req.method) {
            return refused(Rule::Method);
        }
        let named =
            |r: &&Route| r.origin == req.origin && r.method == req.method && r.path == req.path;
        let Some(route) = f.call.routes.iter().find(named) else {
            return refused(Rule::Route);
        };
        let origin_cap = match origin.body {
            Body::None => 0,
            Body::Bounded(n) => n,
        };
        // The bound of the proposal call alone: the table armed its two
        // body rows from the files the caller gave the host, so for
        // THIS call the armed figure is the bound and the origin's
        // standing cap does not cut it; every other call, and every
        // other row, is cut as before (tehas-app/tehas-factory#5609).
        let armed = f.call.method == "code-host-writes.propose";
        let cap = |r: &Route| {
            r.body.map(|n| {
                n.min(if armed { origin_cap.max(n) } else { origin_cap })
                    .min(self.limits.body)
            })
        };
        // A graphql path is named by the call's graphql routes alone
        // (`Call::check`): the operation the body names picks the route.
        let (route, body) = match &route.persisted {
            None => (route, req.body.clone()),
            Some(_) => {
                // No body is read past the adapter's own cap, or the cap of
                // every route it may name.
                let most = f.call.routes.iter().filter(named).filter_map(cap).max();
                let len = req.body.as_ref().map_or(0, Vec::len);
                if len > ADAPTER_BODY || !most.is_some_and(|c| len <= c as usize) {
                    return refused(Rule::Body);
                }
                let routes = f.call.routes.iter().filter(named);
                let repository = self.repository.as_deref();
                match operation_body(routes, req.body.as_deref(), repository, self.grant.reach()) {
                    Ok((route, body)) => (route, Some(body)),
                    Err(unfit) => {
                        if let Unfit::Page(asked) = unfit {
                            self.paged = Some(asked);
                        }
                        return refused(unfit.rule());
                    }
                }
            }
        };
        // A credential call names its rows by their template: the
        // component writes the row's own method, path and origin and
        // sends no body, and the gate renders the row from the call's
        // values alone (tehas-app/tehas-factory#5179). Nothing of a
        // code, a secret or an assertion crosses to the component.
        if f.credential.is_some() {
            if req.body.is_some() || !req.query.is_empty() || !req.headers.is_empty() {
                return refused(Rule::Body);
            }
            let named = self
                .grant
                .reach()
                .is_some_and(|reach| {
                    reach.exact.iter().any(|row| {
                        row.origin == req.origin
                            && row.method == req.method
                            && row.path == req.path
                            && row.is_credential()
                    })
                })
                .then_some(())
                .is_some();
            if !named {
                return refused(Rule::Route);
            }
            let mut url = origin.url().clone();
            url.set_path(&req.path);
            url.set_query(None);
            let Some(hit) = Hit::of(&f.call.routes, &req.origin, &req.method, &req.path) else {
                return refused(Rule::Route);
            };
            return Ok(Built {
                hit,
                url,
                headers: Vec::new(),
                body: None,
                stored: None,
            });
        }
        let Ok(path) = rules::fill(&route.path, &route.vars, &req.args) else {
            return refused(Rule::Path);
        };
        // The mark of a proposal carries the slash of a project's own
        // name encoded inside its one segment: the label's encoder held
        // every part to the segment rules before it wrote the percent
        // form, so the wall of the encoded slash stands for every other
        // byte of the path and for every route without a mark of that
        // kind (tehas-app/tehas-factory#5609).
        let marks = route
            .vars
            .iter()
            .any(|(_, v)| matches!(v, Var::Adapter(Type::Label)));
        let wall = if marks {
            path.replace("%2F", "").replace("%2f", "")
        } else {
            path.clone()
        };
        if !rules::path_ok(&wall) {
            return refused(Rule::Path);
        }
        // The reach's exact rows: a write row holds its body whole, and
        // no byte of one comes from the adapter.
        if req.body.is_some()
            && self.grant.reach().is_some_and(|reach| {
                reach.exact.iter().any(|row| {
                    row.origin == req.origin
                        && row.method == req.method
                        && writes(&row.method)
                        && rules::overlap(&row.path, &path)
                })
            })
        {
            return refused(Rule::Body);
        }
        for (n, (k, v)) in req.query.iter().enumerate() {
            let ty = route.query.iter().find(|(q, _)| q == k).map(|(_, t)| *t);
            let twice = req.query[..n].iter().any(|(j, _)| j == k);
            if twice || !ty.is_some_and(|t| rules::typed(v, t)) {
                return refused(Rule::Query);
            }
        }
        if let Some(rule) = unheld(
            self.repository.as_deref(),
            self.grant.reach(),
            route,
            &path,
            &req.query,
        ) {
            return refused(rule);
        }
        for (n, (k, v)) in req.headers.iter().enumerate() {
            let twice = req.headers[..n]
                .iter()
                .any(|(j, _)| j.eq_ignore_ascii_case(k));
            if twice || !rules::sent(k, v, self.grant.sent()) {
                return refused(Rule::Header);
            }
        }
        if let Some(b) = &body {
            if !cap(route).is_some_and(|c| b.len() <= c as usize) {
                return refused(Rule::Body);
            }
        }
        // The request is charged to every route its filled path names, not
        // to the one the adapter asked by name.
        let Some(hit) = Hit::of(&f.call.routes, &req.origin, &req.method, &path) else {
            return refused(Rule::Route);
        };
        // A comment write is the gate's own rule, held before the call's
        // writes are spent: nothing of a refused one leaves the host.
        if let Some(rule) = author_rule(
            f,
            self.grant.reach().and_then(|r| r.authored.as_ref()),
            &req.method,
            &req.origin,
            &path,
        ) {
            return refused(rule);
        }
        if hit.held(f) {
            return refused(Rule::Writes);
        }
        let mut url = origin.url().clone();
        url.set_path(&path);
        if req.query.is_empty() {
            url.set_query(None);
        } else {
            url.query_pairs_mut().clear().extend_pairs(&req.query);
        }
        let again = Url::parse(url.as_str()).ok();
        if !again.is_some_and(|u| origin.holds(&u) && u.path() == path) {
            return refused(Rule::Path);
        }
        Ok(Built {
            hit,
            url,
            headers: req.headers.clone(),
            body,
            stored: route.persisted.as_ref().map(|o| o.name.clone()),
        })
    }

    /// Records one request of the call in flight.
    fn note(&mut self, req: &Outbound, path: &str, decision: Decision, started: Instant) {
        self.records.push(Record {
            at: SystemTime::now(),
            plugin: self.plugin.clone(),
            instance: self.instance.clone(),
            call: self
                .call
                .as_ref()
                .map(|f| f.call.method.clone())
                .unwrap_or_default(),
            origin: req.origin.clone(),
            method: req.method.clone(),
            path: path.to_string(),
            peer: None,
            decision,
            request: self.call.as_ref().and_then(|f| f.stamp.request),
            status: None,
            sent: 0,
            got: 0,
            took: started.elapsed(),
        });
    }

    /// Sends `b` and follows its redirects. Each hop is a request of its
    /// own: it counts against the call and the pass, and is recorded.
    /// Every hop, the first included, is charged to the routes its path
    /// names, a write to the call's writes and a read to the pass's budget;
    /// a redirect never changes that class. Once a hop went out, no exit
    /// says that nothing was sent. The answer is refused where it carries
    /// the factory's token of any hop of the request.
    ///
    /// A write that is not idempotent may have been made once a hop of it
    /// left, or may have: every end of it but its answer, a refusal after
    /// the send or a fault, holds the routes of each such hop, so the same
    /// write is never made again in the call (5.4).
    fn send(
        &mut self,
        req: &Outbound,
        b: Built,
        started: Instant,
        sink: Option<&mut Sink<'_>>,
    ) -> Result<Answer, Error> {
        let mut gone = Vec::new();
        let got = self.hops(req, b, started, &mut gone, sink);
        if got.is_err() {
            if let Some(f) = self.call.as_mut() {
                f.maybe.extend(gone);
            }
        }
        got
    }

    /// The hops of `send`, each route of a write that is not idempotent
    /// and left, or may have, put in `gone` as its hop is sent. A `sink`
    /// streams each hop's 200 answer through the secret check into the
    /// caller's writer instead of reading it whole.
    fn hops(
        &mut self,
        req: &Outbound,
        b: Built,
        started: Instant,
        gone: &mut Vec<usize>,
        mut sink: Option<&mut Sink<'_>>,
    ) -> Result<Answer, Error> {
        let refused = self.call.as_ref().map_or(&[][..], |f| &f.not_taken);
        if b.stored.as_ref().is_some_and(|q| refused.contains(q)) {
            return self.not_taken();
        }
        let first = req.origin.clone();
        let mut url = b.url;
        let mut method = req.method.clone();
        let mut body = b.body;
        let write = b.hit.write;
        let mut hit = b.hit;
        let mut hops = 0;
        // The factory's tokens this request's hops carried, held until it
        // is answered and dropped with it.
        let mut carried: Vec<Token> = Vec::new();
        loop {
            let path = url.path().to_string();
            let Some(f) = self.call.as_mut() else {
                return Err(self.refusal(req, &path, hops, Rule::NoCall, started));
            };
            let held = if f.made >= self.limits.call {
                Some((Error::Cut, Rule::Paging))
            } else if !write && self.left == 0 {
                Some((Error::Spent, Rule::Budget))
            } else {
                None
            };
            if let Some((e, rule)) = held {
                // Past the first hop a request already left: the limit
                // refuses what came back, it does not say nothing went.
                if hops > 0 {
                    return Err(self.refusal(req, &path, hops, rule, started));
                }
                return Err(self.unsent(req, &path, Decision::Held, started, e));
            }
            // The first hop was held to the call's writes before it left;
            // each redirect hop onto a write route is held to them again,
            // to the maybe of the call's earlier requests on every route
            // its path names, and, a write that is not idempotent, to each
            // route an earlier hop of this request left on: one so held is
            // refused and not sent.
            let repeat = write && !hit.idempotent && hit.routes.iter().any(|r| gone.contains(r));
            if hops > 0 && (hit.held(f) || repeat) {
                return Err(self.refusal(req, &path, hops, Rule::Writes, started));
            }
            let now = Instant::now();
            // A sink stands the longer time in place of the request's
            // bound: the port's own `limit` bounds its bytes, and this
            // bounds its seconds. The call's deadline still holds.
            let cap = if sink.is_some() {
                SINK_CALL_CAP
            } else {
                self.limits.request
            };
            let end = f
                .deadline
                .checked_sub(self.limits.margin)
                .unwrap_or(f.deadline)
                .min(started + cap);
            if end <= now {
                let e = Error::Timeout(after(
                    if f.credential.is_some() && f.out {
                        Sent::Maybe
                    } else {
                        Sent::No
                    },
                    hops,
                ));
                return Err(self.held(req, &path, hops, started, Decision::Held, e));
            }
            let Some(origin) = self.grant.origin_of(&url) else {
                return Err(self.refusal(req, &path, hops, Rule::Redirect, started));
            };
            let origin_id = origin.id.clone();
            let attach = origin.credential && origin_id == first;
            // The token rides an origin of no credential on the first
            // hop alone, on the exact row of the entry that names this
            // origin and the calling method and says factory
            // (tehas-app/tehas-factory#5515). It answers one question
            // and takes nothing from the credential call: a call of its
            // own stands above this arm and its rows are decided there.
            // A redirect never rides it: the arm is of the first hop,
            // not of the first origin.
            let vetted = !origin.credential
                && hops == 0
                && f.credential.is_none()
                // The call itself signs for its class: the host bares a
                // stranger's call to none before the gate sees it, and
                // a person's call rides their own token alone. The
                // factory's token answers the factory's call only.
                && f.call.credential == Credential::Factory
                && method == "GET"
                && req.query.is_empty()
                && req.body.is_none()
                && self.grant.reach().is_some_and(|reach| {
                    reach.exact.iter().any(|r| {
                        r.origin == origin_id
                            && r.method == method
                            && r.path == req.path
                            && r.keys.is_empty()
                            && r.body.is_none()
                            && r.credential == tehas_ports::Class::Factory
                            && r.methods.iter().any(|m| m == &f.call.method)
                            && hit.routes.iter().all(|i| {
                                route_vars_are_the_rows(&f.call.routes[*i], r)
                            })
                    })
                });
            // The exact row of the credential call in flight, named by
            // its template: the row's class signs, not the call's, the
            // row is recorded by its template, and the row is rendered
            // from the call's values alone (#5179).
            let row: Option<tehas_ports::Exact> = f.credential.as_ref().and_then(|_| {
                // The first hop carries the path as the component spoke
                // it, the template: `Url` encodes a brace, so the row is
                // named from the request, never from the built URL.
                let named = if hops == 0 {
                    req.path.as_str()
                } else {
                    path.as_str()
                };
                // Two rows of one place stand apart by a variable, as
                // the reach laws allow; the call's own method says which
                // row this call is, so the choice is by the method of the
                // credential call, never by the path alone. A place with
                // one row answers as ever.
                let rows: Vec<&tehas_ports::Exact> = self
                    .grant
                    .reach()?
                    .exact
                    .iter()
                    .filter(|r| r.origin == origin_id && r.method == method && r.path == named)
                    .collect();
                // No fallback: a call whose method stands in no row of
                // the place has no row, and no row means refused.
                rows.iter()
                    .find(|r| r.methods.iter().any(|m| m == &f.call.method))
                    .cloned()
                    .cloned()
            });
            if f.credential.is_some() && row.is_none() {
                // The place holds no row that names the method of the
                // call: nothing is sent, as for a place of no row at all.
                let e = Error::Refused(Rule::Route);
                return Err(if hops > 0 {
                    self.refusal(req, &path, hops, Rule::Route, started)
                } else {
                    self.unsent(req, &path, Decision::Held, started, e)
                });
            }
            let path = row.as_ref().map_or_else(|| path.clone(), |r| r.record());
            let kind = if attach {
                match row.as_ref().map(|r| r.credential) {
                    Some(tehas_ports::Class::App) => Credential::App,
                    Some(tehas_ports::Class::Taken) => Credential::Taken,
                    Some(tehas_ports::Class::None) => Credential::None,
                    Some(tehas_ports::Class::Factory) => Credential::Factory,
                    _ => f.call.credential,
                }
            } else if vetted {
                Credential::Factory
            } else {
                Credential::None
            };
            // A row of the standing pair of the armed call goes under
            // the factory's token or not at all: an origin of no
            // credential shuts the attach arm, and the vetted arm
            // stands over the call that arms rows of its own, so the
            // pair's row would leave bare. It is refused with nothing
            // sent. Other factory rows of an armed call go bare as they
            // always did: the call decides them above
            // (tehas-app/tehas-factory#5243).
            if kind == Credential::None
                && f.credential.is_some()
                && row.as_ref().is_some_and(|r| r.is_standing())
            {
                let e = Error::Refused(Rule::Route);
                return Err(if hops > 0 {
                    self.refusal(req, &path, hops, Rule::Route, started)
                } else {
                    self.unsent(req, &path, Decision::Held, started, e)
                });
            }
            // The factory's token is the keys' to keep: the gate asks
            // for it at each hop, sends it with that hop alone, and keeps
            // it only to check the request's answer. Through an upstream
            // the upstream mints it, and no token is asked.
            let upstream = self.wire.upstream();
            let lent = (kind == Credential::Factory && !upstream)
                .then(|| self.keys.factory(&f.call.method, end))
                .flatten();
            // The row of the credential ports that asks for the App's
            // own credential is answered by the holder's assertion,
            // asked over the caller's own connection inside this call
            // alone: a holder with no key leaves the row unsent. Of a
            // credential call the holder answers its assertion once,
            // and the rows that follow ride the one assertion held
            // with the armed call; outside a credential call every
            // ask goes to the keys, and none is kept.
            let app_token = (kind == Credential::App && !upstream)
                .then(|| {
                    if f.credential.is_some() {
                        if !f.app_asked {
                            f.app = self.keys.app(end);
                            f.app_asked = true;
                        }
                        f.app.clone()
                    } else {
                        self.keys.app(end)
                    }
                })
                .flatten();
            // The keys may have waited on the caller for a renewal: the
            // request leaves only while its time is still left.
            if end <= Instant::now() {
                let e = Error::Timeout(after(
                    if f.credential.is_some() && f.out {
                        Sent::Maybe
                    } else {
                        Sent::No
                    },
                    hops,
                ));
                return Err(self.held(req, &path, hops, started, Decision::Held, e));
            }
            // A row of class `taken` goes under the token an earlier
            // row of the same call took out of its answer: the token
            // and its end, never the raw answer.
            let taken_token: Option<Token> = (kind == Credential::Taken)
                .then(|| {
                    let c = f.credential.as_ref()?;
                    let secret = c.taken.secret(crate::credential::row::TOKEN)?;
                    Some(Token::new(
                        secret.clone(),
                        crate::credential::row::until(&c.taken)?,
                    ))
                })
                .flatten();
            let credential = match kind {
                Credential::None => None,
                Credential::Person => f.person.as_ref(),
                Credential::Factory => lent.as_ref(),
                Credential::App => app_token.as_ref(),
                Credential::Taken => taken_token.as_ref(),
            }
            .filter(|t| t.until.secs() > secs());
            let needs = match kind {
                Credential::None => false,
                Credential::Person => true,
                Credential::Factory => !upstream,
                Credential::App => !upstream,
                Credential::Taken => true,
            };
            if needs && credential.is_none() {
                let e = Error::Unavailable(after(
                    if f.credential.is_some() && f.out {
                        Sent::Maybe
                    } else {
                        Sent::No
                    },
                    hops,
                ));
                return Err(self.held(req, &path, hops, started, Decision::Held, e));
            }
            // Through an upstream a request leaves only with an address
            // core resolved, the call's request id and, in the factory's
            // class, the calling socket's scope. The id is the instance's
            // own: the gate sends under an id only while it holds the one
            // it formed for this instance, and none it formed for another,
            // never formed, past its lifetime or past the bound.
            let missing = if !upstream {
                None
            } else if f.stamp.resolved.is_empty() {
                Some(Cause::NoAddress)
            } else if f.stamp.request.is_none()
                || (kind == Credential::Factory && f.stamp.scope.is_none())
                || !f
                    .stamp
                    .request
                    .is_some_and(|id| self.held.holds(&self.instance, id))
            {
                Some(Cause::Unformed)
            } else {
                None
            };
            if let Some(c) = missing {
                let e = Error::Unavailable(after(
                    if f.credential.is_some() && f.out {
                        Sent::Maybe
                    } else {
                        Sent::No
                    },
                    hops,
                ));
                let decision = Decision::Failed(Fault::Upstream(Sent::No, c));
                let e = self.held(req, &path, hops, started, decision, e);
                // Core is told the cause only where the record says it:
                // past the unsent count the request is cut and held.
                if !matches!(e, Error::Cut) {
                    self.keys.failed(c);
                }
                return Err(e);
            }
            // The scope word is the frame's; the list the header carries
            // is the one table beside the stamp, read here by the scope and
            // the call's port, so the wire never makes a header from frame
            // text.
            let scope = f.stamp.scope.filter(|_| kind == Credential::Factory);
            let bound = scope.map(|scope| owned(crate::stamp::bound(scope, f.stamp.port)));
            let narrower = scope
                .filter(|_| upstream)
                .and_then(|scope| crate::stamp::narrower(scope, f.stamp.port))
                .map(owned);
            // The row of the credential ports is rendered from the
            // call's values and what its answers have taken: path and
            // body are the gate's, filled from the row's template. A
            // row that will not render is refused with nothing sent.
            let rendered = match (&row, f.credential.as_ref()) {
                (Some(r), Some(c)) => match self
                    .grant
                    .reach()
                    .map(|reach| r.render(reach, &c.values, &c.taken))
                {
                    Some(Ok(rendered)) => Some(rendered),
                    _ => {
                        let e = Error::Refused(Rule::Body);
                        return Err(if hops > 0 {
                            self.refusal(req, &path, hops, Rule::Body, started)
                        } else {
                            self.unsent(req, &path, Decision::Held, started, e)
                        });
                    }
                },
                _ => None,
            };
            if let Some(rd) = &rendered {
                let mut next = origin.url().clone();
                next.set_path(&rd.path);
                next.set_query(None);
                url = next;
                body = rd.body.clone();
            }
            // Each row of the credential call leaves once: the row is
            // marked as its request goes out, not when its answer is
            // read, and a second ask of the same row, a read as well as
            // a write, and a redirect onto a row of the call all meet
            // the refusal before the first byte of the second request
            // (tehas-app/tehas-factory#5533).
            if f.credential.is_some() {
                if let Some(r) = &row {
                    let again = f.credential.as_ref().is_some_and(|c| c.taken.row_left(r));
                    if again {
                        let e = Error::Refused(Rule::Route);
                        return Err(if hops > 0 {
                            self.refusal(req, &path, hops, Rule::Route, started)
                        } else {
                            self.unsent(req, &path, Decision::Held, started, e)
                        });
                    }
                    if let Some(c) = f.credential.as_mut() {
                        c.taken.mark_left(r);
                    }
                }
            }
            // The gate's own words for the rows of the credential
            // calls: the exchange answers json only to a request that
            // asks with an accept header, and a row that sends a body
            // sends json. These two headers ride the rows of the
            // credential calls and nothing else, and they are the
            // gate's words, never words of a provider
            // (tehas-app/tehas-factory#5533).
            let entry_headers: Vec<(String, String)> = match &row {
                Some(r) => {
                    let mut h = vec![("accept".to_string(), "application/json".to_string())];
                    if r.body.is_some() {
                        h.push(("content-type".to_string(), "application/json".to_string()));
                    }
                    h
                }
                None => Vec::new(),
            };
            let headers: &[(String, String)] = if row.is_some() {
                &entry_headers
            } else {
                &b.headers
            };
            let out = Outgoing {
                origin: &origin_id,
                method: &method,
                url: &url,
                headers,
                credential,
                body: body.as_deref(),
                deadline: end,
                answer: self.limits.answer,
                class: kind,
                call: &f.call.method,
                until: SystemTime::now() + end.saturating_duration_since(Instant::now()),
                request: f.stamp.request.as_ref(),
                bound: bound.as_deref(),
                narrower: narrower.as_deref(),
                resolved: &f.stamp.resolved,
            };
            let sent = body.as_ref().map_or(0, |b| b.len() as u64);
            if let Some(t) = credential.filter(|_| kind == Credential::Factory) {
                carried.push(t.clone());
            }
            // A sink hop streams its 200 answer through the held-back
            // secret check into the caller's writer; a hop of a call that
            // is no sink is read whole, as ever.
            let mut check = None;
            let got = match &mut sink {
                Some(s) => {
                    let secrets = sink_secrets(f.person.as_ref(), &carried);
                    let (got, held) =
                        stream_hop(&mut self.wire, &self.keys, &out, s.limit, s.into, secrets);
                    check = Some(held);
                    got
                }
                None => self.wire.send(&out),
            };
            let got = match got {
                Err(Fault::Upstream(Sent::No, c)) if answered(c) => {
                    Err(Fault::Upstream(Sent::Maybe, c))
                }
                got => got,
            };
            // The hop left, or may have, unless the wire says it did not:
            // an answer past its cap came after it left.
            let left = !matches!(
                got,
                Err(Fault::Timeout(Sent::No)
                    | Fault::Unavailable(Sent::No)
                    | Fault::Upstream(Sent::No, _))
            );
            if left && write && !hit.idempotent {
                gone.extend(hit.routes.iter().copied());
            }
            if left {
                f.out = true;
            } else if let (Some(c), Some(r)) = (f.credential.as_mut(), row.as_ref()) {
                // The wire says this row never left: the mark of its
                // going goes back, and the row may yet go out in the call.
                c.taken.unmark_left(r);
            }
            f.made += 1;
            if write {
                f.writes += 1;
            } else {
                self.left -= 1;
            }
            let mut incoming = match got {
                Err(fault) => {
                    let hit = check.as_ref().is_some_and(|check| check.hit);
                    let cause = match fault {
                        Fault::Upstream(_, c) if !hit => Some(c),
                        _ => None,
                    };
                    if let Some(c) = f.kept(left, cause) {
                        self.keys.failed(c);
                    }
                    // A stream the checker stopped is a secret, whatever
                    // the wire says the write's end was: the file is not
                    // to be used.
                    if hit {
                        self.note(req, &path, Decision::Answered, started);
                        self.refuse_last(Rule::Secret);
                        return Err(Error::RefusedAfterSend(Rule::Secret));
                    }
                    if let Some(f) = self.call.as_mut().filter(|_| b.stored.is_some()) {
                        if fault == Fault::TooLarge {
                            f.site_said = Some(PAST);
                        }
                    }
                    self.note(req, &path, Decision::Failed(fault), started);
                    return Err(match fault {
                        Fault::Timeout(s) => Error::Timeout(after(s, hops)),
                        Fault::Unavailable(s) => Error::Unavailable(after(s, hops)),
                        Fault::TooLarge => Error::TooLarge,
                        Fault::Upstream(s, _) => Error::Unavailable(after(s, hops)),
                    });
                }
                Ok(i) => i,
            };
            // An answer that names the upstream's own error is a fault,
            // whatever its status: the request reached the upstream, so
            // it may have gone on. It is never followed, and never read as
            // the supplier's. On the direct path the header means nothing.
            let stored = b.stored.is_some();
            let newer = stored && f.site_said.is_some();
            let told = upstream
                .then(|| upstream_fault(&incoming.headers, &f.stamp, stored, newer))
                .flatten();
            let cause = match told {
                Some(Fault::Upstream(_, c)) => Some(c),
                _ => None,
            };
            if let Some(c) = f.kept(left, cause) {
                self.keys.failed(c);
            }
            let decision = told.map_or(Decision::Answered, Decision::Failed);
            self.note(req, &path, decision, started);
            // A sink hop's body has left the wire already, into the
            // checker: what was passed on counts beside what stayed.
            let passed = check.as_ref().map_or(0, |check| check.passed);
            if let Some(r) = self.records.last_mut() {
                r.peer = incoming.peer;
                r.status = Some(incoming.status);
                r.sent = sent;
                r.got = incoming.body.len() as u64 + passed;
            }
            match told {
                None => {
                    if let Some(f) = self.call.as_mut().filter(|_| b.stored.is_some()) {
                        f.site_said = Some(incoming.status);
                    }
                }
                // A query of the release that nothing was asked before is
                // the call's own: it fails as any other, under its cause.
                Some(Fault::Upstream(_, c)) if newer && c.of_a_query() => {
                    if let Some(f) = self.call.as_mut() {
                        f.not_taken.extend(b.stored);
                    }
                    return self.not_taken();
                }
                Some(Fault::Upstream(s, c)) => {
                    // The site's two refusals are refusals, not
                    // failures of the way out: the record above keeps
                    // which it was, its bytes are the wire's own, and
                    // the call is answered with a plain denial, an
                    // empty json object under no headers, so the
                    // route's own status reading ends it as the
                    // standing denial, in the word an older caller
                    // already knows. A denial carries no limit word and
                    // no budget header, the sink road alike: what
                    // streamed stays written, and the plugin never
                    // waits on a denial.
                    if c.refuses() {
                        incoming = wire::Incoming {
                            status: DENIED,
                            headers: Vec::new(),
                            body: b"{}".to_vec(),
                            peer: incoming.peer,
                        };
                    } else {
                        return Err(Error::Unavailable(after(s, hops)));
                    }
                }
                Some(Fault::Timeout(s)) => return Err(Error::Timeout(after(s, hops))),
                Some(Fault::Unavailable(s)) => return Err(Error::Unavailable(after(s, hops))),
                Some(Fault::TooLarge) => return Err(Error::TooLarge),
            }
            if REDIRECTS.contains(&incoming.status) {
                hops += 1;
                let next = (hops <= self.limits.redirects
                    && matches!(method.as_str(), "GET" | "HEAD"))
                .then(|| self.redirect(&url, &method, &incoming.headers, write, sink.is_some()))
                .flatten();
                let Some((next, to)) = next else {
                    self.refuse_last(Rule::Redirect);
                    return Err(Error::RefusedAfterSend(Rule::Redirect));
                };
                hit = to;
                url = next;
                method = if method == "HEAD" {
                    method
                } else {
                    "GET".to_string()
                };
                body = None;
                continue;
            }
            if incoming.body.len() > self.limits.answer as usize {
                if let Some(r) = self.records.last_mut() {
                    r.decision = Decision::Failed(Fault::TooLarge);
                }
                return Err(Error::TooLarge);
            }
            if self.holds_secret(&incoming, &carried) {
                self.refuse_last(Rule::Secret);
                return Err(Error::RefusedAfterSend(Rule::Secret));
            }
            // The row's answer is proved and taken after the cap and
            // the secret check, never before: what the row reads joins
            // the call's taken values, and only the members the row
            // shows stay visible to the component. An answer the row
            // would not take leaves the whole call unread, and the
            // component is refused what it must not read (#5179).
            if let Some(r) = &row {
                let taken = match (
                    &rendered,
                    self.call.as_mut().and_then(|f| f.credential.as_mut()),
                    self.grant.reach(),
                ) {
                    (Some(rd), Some(c), Some(reach)) => {
                        let CredentialCall { values, taken } = c;
                        Some(r.take(
                            reach,
                            values,
                            taken,
                            secs(),
                            &Proof::of(rd, incoming.status, &incoming.body),
                        ))
                    }
                    _ => None,
                };
                match taken {
                    Some(Ok(shown)) => incoming.body = shown,
                    Some(Err(tehas_ports::reach::edge::Unproved::Refused)) => {
                        // The code host answered the exchange with an
                        // error word and no token: the sign-in is
                        // refused at the site, and the call ends as a
                        // refusal. The component is refused this
                        // answer as with any other fault of it; only
                        // the end differs. The call keeps unread as
                        // the fail-closed first: an answer the row
                        // would not take stands unread whatever the
                        // callers end, and the refusal rides above it
                        // only where the site itself said no
                        // (tehas-app/tehas-factory#5533).
                        if let Some(f) = self.call.as_mut() {
                            f.refused = true;
                            f.unread = true;
                        }
                        self.refuse_last(Rule::Body);
                        return Err(Error::RefusedAfterSend(Rule::Body));
                    }
                    _ => {
                        if let Some(f) = self.call.as_mut() {
                            f.unread = true;
                        }
                        self.refuse_last(Rule::Body);
                        return Err(Error::RefusedAfterSend(Rule::Body));
                    }
                }
            }
            // Every answer the call shows the component is checked
            // against the words of the call itself: the holder's
            // assertion, the App's client secret, the code the call
            // gave, and every token the call has taken so far, beside
            // the keys' own bytes. An answer that echoes one is the
            // code host handing a secret back: the call reads unread and
            // the answer never reaches the component
            // (tehas-app/tehas-factory#5533).
            {
                let words = call_secret_words(
                    self.call.as_ref().and_then(|f| f.person.as_ref()),
                    &carried,
                    app_token.as_ref(),
                    self.call.as_ref().and_then(|f| f.app.as_ref()),
                    taken_token.as_ref(),
                    self.call.as_ref().and_then(|f| f.credential.as_ref()),
                );
                if !words.is_empty() && self.shown_holds_secret(&incoming, &words) {
                    if let Some(f) = self.call.as_mut() {
                        f.unread = true;
                    }
                    self.refuse_last(Rule::Secret);
                    return Err(Error::RefusedAfterSend(Rule::Secret));
                }
            }
            // The answer the gate keeps is a 200: the checker's held-back
            // tail was read with the round before it and is safe, and
            // joins what the caller already holds. Any other answer
            // streamed nothing: its tail is dropped, the file is not the
            // caller's.
            if let Some(Left {
                broke, tail: rest, ..
            }) = check.take()
            {
                if !broke && incoming.status == 200 {
                    if let Some(s) = sink.as_mut() {
                        if s.into.write_all(&rest).is_err() {
                            return Err(Error::Unavailable(after(Sent::Maybe, hops)));
                        }
                        if let Some(r) = self.records.last_mut() {
                            r.got += rest.len() as u64;
                        }
                    }
                }
            }
            let credentialed = (attach || vetted).then_some(origin_id.as_str());
            self.note_author(&url, &method, incoming.status, &incoming.body, credentialed);
            let headers = incoming
                .headers
                .into_iter()
                .filter(|(k, _)| rules::read(k, self.grant.read()))
                .collect();
            return Ok(Answer {
                status: incoming.status,
                headers,
                body: incoming.body,
            });
        }
    }

    /// The end of a stored query the upstream did not take. The plugin asks
    /// its newer queries where the site gave no answer to an older one, so
    /// the call is left with that first failure: the site's own status, or
    /// an answer that is too large.
    fn not_taken(&self) -> Result<Answer, Error> {
        let said = self.call.as_ref().and_then(|f| f.site_said);
        let status = said.filter(|s| *s >= 500).ok_or(Error::TooLarge)?;
        Ok(Answer {
            status,
            headers: Vec::new(),
            body: b"{}".to_vec(),
        })
    }

    /// One segment of a carried path, percent decoded as the fill rules
    /// below decode the very same hop: an escape that is no escape stays
    /// as it stands, so the carry check and the fill rules read one path
    /// off the redirect.
    fn carry_segment(s: &str) -> String {
        rules::decode(s).unwrap_or_else(|| s.to_string())
    }

    /// Where a redirect from `url` goes, and the routes its path names, if
    /// it may: `https`, a granted origin, the path rules, and a path named
    /// by routes of the call in flight for `method` whose class is `write`.
    /// A path that a route of the other class also names is refused: a
    /// redirect never changes what a request is charged to. One of those
    /// routes must also hold the target as it holds a request: its path
    /// filled by the fill rules (the host's values equal, the adapter's
    /// typed) and its query on the route's keys, typed, each once, save
    /// the one case of [`SIGNED_QUERY`] (tehas-app/tehas-factory#5526).
    /// The hop goes out with the query rebuilt from the pairs checked,
    /// encoded as the host encodes a request's, never as the server
    /// wrote it: text the decoded check does not see, such as a raw
    /// `;`, never reaches the wire. A redirect that arrives at a further
    /// redirect is judged by this law again upon its own hop: every
    /// hop re-meets these holds from the top, and a carry earned at
    /// one hop never stands for the next.
    fn redirect(
        &self,
        url: &Url,
        method: &str,
        headers: &[(String, String)],
        write: bool,
        sink: bool,
    ) -> Option<(Url, Hit)> {
        let to = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("location"))?;
        let mut next = url.join(&to.1).ok()?;
        let origin = self.grant.origin_of(&next)?;
        let f = self.call.as_ref()?;
        let hit = Hit::of(&f.call.routes, &origin.id, method, next.path())?;
        let query: Vec<(String, String)> = next.query_pairs().into_owned().collect();
        // The one case a hop may carry keys its route does not list: a
        // store's signed download address, followed onward from the
        // supplier (tehas-app/tehas-factory#5526). The hop itself
        // carries no credential of its own: the download call begins
        // with the factory token, but the target origin gives none, so
        // no attach stands, and the token row arm above is of the
        // first hop alone. A row of another word than none, of this
        // origin and method, whose template fits the path, refuses the
        // carry outright: a signed address never rides where a person,
        // an App or a taken credential has a row. The holds are of
        // every hop alike, and the first request of an unlisted key
        // stays refused by the Query rule.
        let carried = sink
            && !origin.credential
            && !write
            && f.credential.is_none()
            && self.grant.reach().is_none_or(|reach| {
                // Compared decoded, as the fill rules below compare the
                // very same hop: a redirect written `/user%2Dattachments/`
                // is the attachment row's path once decoded, and the
                // carry of a signed query is refused there as surely as
                // where the server wrote the dash plain
                // (tehas-app/tehas-factory#5526).
                let given: Vec<String> = next
                    .path()
                    .split('/')
                    .filter(|s| !s.is_empty())
                    .map(Self::carry_segment)
                    .collect();
                reach.exact.iter().all(|r| {
                    if r.origin != origin.id || r.method != method {
                        return true;
                    }
                    r.credential == tehas_ports::Class::None || {
                        let t: Vec<String> = r
                            .path
                            .split('/')
                            .filter(|s| !s.is_empty())
                            .map(Self::carry_segment)
                            .collect();
                        t.len() != given.len()
                            || t.iter()
                                .zip(&given)
                                .any(|(t, g)| !t.starts_with('{') && t != g)
                    }
                })
            });
        if query.is_empty() {
            next.set_query(None);
        } else {
            next.query_pairs_mut().clear().extend_pairs(&query);
        }
        let filled = hit.routes.iter().map(|i| &f.call.routes[*i]).any(|r| {
            let unlisted = carried
                && query
                    .iter()
                    .any(|(k, _)| !r.query.iter().any(|(q, _)| q == k));
            let holds = unlisted
                && !r.write
                && rules::query_listed(&r.query, &query)
                && rules::query_once(&query)
                && next.query().is_some_and(|q| q.len() <= SIGNED_QUERY);
            rules::fits(&r.path, &r.vars, next.path())
                && (holds || rules::query_ok(&r.query, &query))
                && unheld(
                    self.repository.as_deref(),
                    self.grant.reach(),
                    r,
                    next.path(),
                    &query,
                )
                .is_none()
        });
        let ok = next.scheme() == "https"
            && next.username().is_empty()
            && next.password().is_none()
            && rules::path_ok(next.path())
            && hit.write == write
            && filled;
        ok.then_some((next, hit))
    }

    /// A request answered `e` without being sent, at its hop `hops`: one
    /// of the pass's unsent while nothing has left the host, and recorded
    /// as `decision` either way while that count keeps its cap.
    fn held(
        &mut self,
        req: &Outbound,
        path: &str,
        hops: u32,
        started: Instant,
        decision: Decision,
        e: Error,
    ) -> Error {
        if hops == 0 {
            return self.unsent(req, path, decision, started, e);
        }
        self.note(req, path, decision, started);
        e
    }

    /// A request the gate answers without sending it, refused or held
    /// before its first byte. Each costs one from the pass's count of
    /// those, `Limits::unsent`: within it the request is recorded as
    /// `decision` and answered `e`; past it, every one is answered `cut`,
    /// and only the first is recorded, as held, so the records never grow
    /// without bound.
    fn unsent(
        &mut self,
        req: &Outbound,
        path: &str,
        decision: Decision,
        started: Instant,
        e: Error,
    ) -> Error {
        self.unsent = self.unsent.saturating_add(1);
        if self.unsent <= self.limits.unsent {
            self.note(req, path, decision, started);
            return e;
        }
        if self.unsent - 1 == self.limits.unsent {
            self.note(req, path, Decision::Held, started);
        }
        Error::Cut
    }

    /// Marks the last record, a request that went out, as refused after
    /// it was sent.
    fn refuse_last(&mut self, rule: Rule) {
        if let Some(r) = self.records.last_mut() {
            r.decision = Decision::RefusedAfterSend(rule);
        }
    }

    /// Marks the record of the request the gate answered as refused
    /// after it was sent, under the host's `rule`: the host that holds
    /// back an answer of its own hands the adapter a refusal, and the
    /// record says refused as the adapter was told.
    pub fn hold_answer(&mut self, rule: Rule) {
        self.refuse_last(rule);
    }

    /// The refusal of a request at its hop `hops`: `refused` while nothing
    /// has left the host, `refused-after-send` once a hop went out.
    fn refusal(
        &mut self,
        req: &Outbound,
        path: &str,
        hops: u32,
        rule: Rule,
        started: Instant,
    ) -> Error {
        if hops == 0 {
            self.unsent(
                req,
                path,
                Decision::Refused(rule),
                started,
                Error::Refused(rule),
            )
        } else {
            self.refuse_last(rule);
            Error::RefusedAfterSend(rule)
        }
    }

    /// Records the author GitHub's answer named for the comment the edit
    /// call names, so the call's write can be held to it: only the 2xx
    /// answer of the GET of that id, at its final hop on the origin that
    /// carried the factory's credential (`from`, None wherever the hop
    /// went out bare: off that origin, or onto another by a redirect),
    /// whose body names the same id and reads as a comment with an
    /// author. The record keeps that origin and the read's plain path:
    /// a write passes only on the same origin and path. A later read of
    /// the same id overwrites what came before: the settle read of a
    /// call whose one write is spent is harmless. Anything else records
    /// nothing: a fault, a redirect onto another origin, a redirect
    /// refused, a body that does not read, a null author, and an answer
    /// for any other comment.
    fn note_author(
        &mut self,
        url: &Url,
        method: &str,
        status: u16,
        body: &[u8],
        from: Option<&str>,
    ) {
        let Some(f) = self.call.as_mut() else {
            return;
        };
        let Some(edit) = f.edit.as_mut() else {
            return;
        };
        let Some(from) = from.filter(|_| method == "GET" && matches!(status, 200..=299)) else {
            return;
        };
        let Some(named) = edit.named else {
            return;
        };
        let path = url.path();
        let authored = self.grant.reach().and_then(|r| r.authored.as_ref());
        let Some(Ok(n)) = comment_of(authored, path) else {
            return;
        };
        if n != named {
            return;
        }
        let (Some(a), Ok(answer)) = (authored, serde_json::from_slice::<serde_json::Value>(body))
        else {
            return;
        };
        // The answer, read at the fields the authored row names: the id
        // of the document, and the id and kind of its author. The gate
        // reads no other field.
        let at = |path: &[String]| -> Option<&serde_json::Value> {
            let mut cur = &answer;
            for w in path {
                cur = cur.get(w)?;
            }
            Some(cur)
        };
        let own = at(&a.id).and_then(|v| v.as_u64()).is_some_and(|v| v == n);
        let bot = match (a.kind.as_deref(), a.own.as_deref()) {
            (Some(k), Some(word)) => at(k).and_then(|v| v.as_str()) == Some(word),
            _ => false,
        };
        let Some(id) = at(&a.author).and_then(|v| v.as_u64()).filter(|_| own) else {
            return;
        };
        edit.read = Some(Read {
            origin: from.to_string(),
            segs: plain_segments(path.trim_end_matches('/')),
            id: n,
            author: Author { id, bot },
        });
    }

    /// Whether an answer holds the person's token, the factory's token
    /// `carried` by the request's hops, or a secret the keys know of.
    fn holds_secret(&self, a: &wire::Incoming, carried: &[Token]) -> bool {
        let person = self.call.as_ref().and_then(|f| f.person.as_ref());
        let tokens = person.into_iter().chain(carried);
        let mut texts: Vec<&[u8]> = vec![&a.body];
        texts.extend(a.headers.iter().map(|(_, v)| v.as_bytes()));
        tokens
            .map(|t| t.secret.expose().as_bytes())
            .filter(|s| !s.is_empty())
            .any(|s| texts.iter().any(|t| t.windows(s.len()).any(|w| w == s)))
            || texts.iter().any(|t| self.keys.secret_in(t))
    }

    /// Whether an answer shown to the component carries one of `words`,
    /// the words of the call itself gathered by [`call_secret_words`],
    /// beside the keys' own bytes (tehas-app/tehas-factory#5533).
    fn shown_holds_secret(&self, a: &wire::Incoming, words: &[Vec<u8>]) -> bool {
        let mut texts: Vec<&[u8]> = vec![&a.body];
        texts.extend(a.headers.iter().map(|(_, v)| v.as_bytes()));
        words
            .iter()
            .filter(|s| !s.is_empty())
            .any(|s| texts.iter().any(|t| t.windows(s.len()).any(|w| w == s)))
            || texts.iter().any(|t| self.keys.secret_in(t))
    }
}

/// The words of the call itself that no answer shown to the component
/// may carry: the person's token, the factory's tokens the hops carried,
/// the holder's assertion of this hop and the assertion the call has
/// kept, the token of a taken row, the App's client secret, the code the
/// call gave, and every token the call has taken so far. The whole-hop
/// [`Gate::holds_secret`] reads the tokens carried at the send; this is
/// the reading of the shown answer, where the words of the call alone
/// must not come back (tehas-app/tehas-factory#5533).
fn call_secret_words(
    person: Option<&Token>,
    carried: &[Token],
    app: Option<&Token>,
    kept: Option<&Token>,
    taken: Option<&Token>,
    cred: Option<&CredentialCall>,
) -> Vec<Vec<u8>> {
    let mut words: Vec<Vec<u8>> = person
        .into_iter()
        .chain(carried)
        .chain(app)
        .chain(kept)
        .chain(taken)
        .map(|t| t.secret.expose().as_bytes().to_vec())
        .collect();
    if let Some(c) = cred {
        if let Some(code) = c.values.code.as_ref() {
            words.push(code.expose().as_bytes().to_vec());
        }
        if let Some(client) = c.values.client.as_ref() {
            words.push(client.secret.expose().as_bytes().to_vec());
        }
        words.extend(c.taken.secret_words());
    }
    words.retain(|w| !w.is_empty());
    words
}

/// The secret bytes a sink hop's stream is checked against: the call's
/// person token and the factory's tokens its hops carried, as the
/// whole-answer `holds_secret` reads them.
fn sink_secrets(person: Option<&Token>, carried: &[Token]) -> Vec<Vec<u8>> {
    person
        .into_iter()
        .chain(carried.iter())
        .map(|t| t.secret.expose().as_bytes().to_vec())
        .filter(|s| !s.is_empty())
        .collect()
}

/// What the checker left behind when a sink's stream ended: whether it
/// found a secret, whether the caller's writer refused, the bytes it
/// passed on, and its held-back tail.
struct Left {
    hit: bool,
    broke: bool,
    passed: u64,
    tail: Vec<u8>,
}

/// One sink hop out on the wire: the answer's 200 body is written
/// through `HeldBack`, which tests every round against the call's token
/// bytes and the keys' own `secret_in` before passing a byte on. The
/// wire's end of the stream and what the checker left behind.
fn stream_hop<W: Wire, K: Keys>(
    wire: &mut W,
    keys: &K,
    out: &Outgoing<'_>,
    limit: u64,
    into: &mut dyn std::io::Write,
    secrets: Vec<Vec<u8>>,
) -> (Result<wire::Incoming, Fault>, Left) {
    let mut held = HeldBack::new(into, keys, secrets);
    let got = wire.send_into(out, limit, &mut held);
    (got, held.finish())
}

/// A table of the stamp's as a request carries it.
fn owned(table: &[(&str, &str)]) -> Vec<(String, String)> {
    table
        .iter()
        .map(|(name, level)| (name.to_string(), level.to_string()))
        .collect()
}

fn secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Whether the upstream path's `cause` can only have come from an answer
/// of the upstream: the request reached it, so it is never `Sent::No`.
fn answered(cause: Cause) -> bool {
    match cause {
        Cause::Destination
        | Cause::NotInstalled
        | Cause::NotAllowed
        | Cause::ScopeNotServed
        | Cause::ScopeCut
        | Cause::NotServed
        | Cause::Query
        | Cause::UnknownQuery
        | Cause::Busy
        | Cause::Supplier
        | Cause::Other => true,
        Cause::KeyMismatch
        | Cause::CertificateMissing
        | Cause::CertificateExpired
        | Cause::CertificateRefused
        | Cause::Down
        | Cause::NoAddress
        | Cause::Unformed
        | Cause::MintFailed => false,
    }
}

/// The fault an upstream's answer names in its error header, always
/// `Sent::Maybe`: the word `deadline` is the deadline passing, any other
/// word the cause it names. None where the answer names no error. `board`,
/// the word of a request the upstream does not take, names the query of a
/// `newer` one alone: a stored query asked after the site has answered
/// another of the call. Of any other request, a call's first query with it,
/// it is a word like one nobody knows: that may be another project's gateway.
/// `unknown-query` is said of a `stored` query alone and names it, first or not.
fn upstream_fault(
    headers: &[(String, String)],
    stamp: &Stamp,
    stored: bool,
    newer: bool,
) -> Option<Fault> {
    let cause = Cause::named_for(headers, stamp)?;
    let word = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("tehas-upstream-error"))
        .map_or("", |(_, v)| v.trim());
    Some(if word.eq_ignore_ascii_case("deadline") {
        Fault::Timeout(Sent::Maybe)
    } else if newer && word.eq_ignore_ascii_case("board") {
        Fault::Upstream(Sent::Maybe, Cause::Query)
    } else if stored && word.eq_ignore_ascii_case("unknown-query") {
        Fault::Upstream(Sent::Maybe, Cause::UnknownQuery)
    } else {
        Fault::Upstream(Sent::Maybe, cause)
    })
}

/// What the adapter is told of a request's sending, at its hop `hops`:
/// once a hop went out, never that nothing did.
fn after(s: Sent, hops: u32) -> w::Sent {
    match s {
        Sent::No if hops == 0 => w::Sent::No,
        _ => w::Sent::Maybe,
    }
}

impl<W: Wire, K: Keys> Gate<W, K> {
    /// The gate's answer to a sink's request: as `Host::request`, save
    /// that the last hop's 200 answer streams. Its bytes go into `into`
    /// as they come from the wire, at most `limit` of them, none of them
    /// before the secret check has read it with the bytes that follow.
    /// The call keeps the sink's bounds alone: the port's `limit` on its
    /// bytes, the seconds to the earlier of the call's deadline and
    /// [`SINK_CALL_CAP`], and every other call keeps its own numbers.
    /// The answer of a 200 comes back with an empty body: its bytes are
    /// the ones that reached `into`, and where the stream was cut short,
    /// by the limit or by a secret, what reached `into` stays written.
    pub fn request_sink(
        &mut self,
        req: Outbound,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Result<Answer, Error> {
        let mut sink = Sink { limit, into };
        self.request_to(req, Some(&mut sink))
    }

    /// `Host::request`, with the sink's stream when there is one.
    fn request_to(&mut self, req: Outbound, sink: Option<&mut Sink<'_>>) -> Result<Answer, Error> {
        let started = Instant::now();
        self.paged = None;
        match self.check(&req) {
            Ok(b) => self.send(&req, b, started, sink),
            Err(e) => {
                let rule = match e {
                    Error::Refused(r) => r,
                    _ => Rule::Unknown,
                };
                let path = req.path.clone();
                Err(self.unsent(&req, &path, Decision::Refused(rule), started, e))
            }
        }
    }
}

impl<W: Wire, K: Keys> Host for Gate<W, K> {
    fn request(&mut self, req: Outbound) -> Result<Answer, Error> {
        self.request_to(req, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoWire;

    impl Wire for NoWire {
        fn send(&mut self, _: &Outgoing<'_>) -> Result<wire::Incoming, Fault> {
            Err(Fault::Unavailable(Sent::No))
        }
        fn upstream(&self) -> bool {
            false
        }
    }

    struct NoKeys;

    impl Keys for NoKeys {
        fn factory(&mut self, _: &str, _: Instant) -> Option<Token> {
            None
        }
        fn secret_in(&self, _: &[u8]) -> bool {
            false
        }
        fn longest_secret(&self) -> usize {
            0
        }
    }

    struct AnswerWire {
        body: Vec<u8>,
    }

    impl Wire for AnswerWire {
        fn send(&mut self, _: &Outgoing<'_>) -> Result<wire::Incoming, Fault> {
            Ok(wire::Incoming {
                status: 200,
                headers: Vec::new(),
                body: self.body.clone(),
                peer: Some("192.0.2.10".parse().unwrap()),
            })
        }

        fn upstream(&self) -> bool {
            false
        }
    }

    fn answer_gate(body: Vec<u8>, cap: u32) -> Gate<AnswerWire, NoKeys> {
        let origin = grant::Origin::new(
            "api",
            "https://api.example.com",
            false,
            &["GET"],
            Body::None,
        )
        .unwrap();
        let route = Route {
            origin: "api".to_string(),
            method: "GET".to_string(),
            path: "/answer".to_string(),
            vars: vec![],
            query: vec![],
            body: None,
            write: false,
            idempotent: true,
            persisted: None,
        };
        let grant = Grant::new(vec![origin], &[], &[]).unwrap();
        let limits = Limits {
            answer: cap,
            ..Limits::default()
        };
        let mut gate = Gate::new("p", "i", None, grant, limits, AnswerWire { body }, NoKeys);
        gate.begin(
            Call {
                method: "m".to_string(),
                credential: Credential::None,
                routes: vec![route],
                writes: 0,
            },
            Instant::now() + std::time::Duration::from_secs(30),
            None,
        )
        .unwrap();
        gate
    }

    fn answer_request() -> Outbound {
        Outbound {
            origin: "api".to_string(),
            method: "GET".to_string(),
            path: "/answer".to_string(),
            args: vec![],
            query: vec![],
            headers: vec![],
            body: None,
        }
    }

    /// A file tail under the fixture root: a GET read whose last segment
    /// the adapter fills with text, `write` held by the route.
    fn tail_route(write: bool) -> Route {
        Route {
            origin: "api".to_string(),
            method: "GET".to_string(),
            path: "/workspaces/{owner}/{name}/files/{path}".to_string(),
            vars: vec![
                ("owner".to_string(), Var::Instance("acme".to_string())),
                ("name".to_string(), Var::Instance("kit".to_string())),
                ("path".to_string(), Var::Adapter(Type::Text(1024))),
            ],
            query: vec![],
            body: None,
            write,
            idempotent: true,
            persisted: None,
        }
    }

    #[test]
    fn the_charging_knows_the_file_tail() {
        let routes = [tail_route(false)];
        let long = Hit::of(
            &routes,
            "api",
            "GET",
            "/workspaces/acme/kit/files/src/a/b.txt",
        );
        assert!(
            long.is_some_and(|h| h.routes == vec![0]),
            "the whole tail path is charged to the tail route"
        );
        assert!(
            Hit::of(&routes, "api", "GET", "/workspaces/acme/kit/files").is_none(),
            "one segment short of the template names nothing"
        );
        let post = [Route {
            method: "POST".to_string(),
            ..tail_route(false)
        }];
        assert!(
            Hit::of(
                &post,
                "api",
                "POST",
                "/workspaces/acme/kit/files/src/a/b.txt"
            )
            .is_none(),
            "a write route never becomes a tail"
        );
        let write = [tail_route(true)];
        assert!(
            Hit::of(
                &write,
                "api",
                "GET",
                "/workspaces/acme/kit/files/src/a/b.txt"
            )
            .is_none(),
            "a write never becomes a tail"
        );
    }

    /// The reach these tests read: the search words and the authored
    /// shape, as a vetted entry holds them.
    fn reach() -> tehas_ports::Reach {
        tehas_ports::Reach {
            roots: vec![tehas_ports::Root {
                origin: "api".to_string(),
                path: "/workspaces/{owner}/{name}".to_string(),
                barred: vec![],
            }],
            locators: vec![],
            exact: vec![],
            chosen: vec![tehas_ports::Chosen {
                method: "PATCH".to_string(),
                path: "/x/y/issues/comments/{id}".to_string(),
                carried: None,
            }],
            persisted: Some(tehas_ports::Persisted {
                origin: "api".to_string(),
                path: "/gql".to_string(),
            }),
            search: Some(tehas_ports::Search {
                scope: "repo".to_string(),
                plain: vec!["is".to_string(), "label".to_string()],
                dated: vec![],
                refused: vec![],
                field: Some("search".to_string()),
                argument: Some("query".to_string()),
                key: Some("q".to_string()),
                order: None,
            }),
            authored: Some(tehas_ports::Authored {
                path: "/x/y/issues/comments/{id}".to_string(),
                write: "PATCH".to_string(),
                id: vec!["id".to_string()],
                author: vec!["user".to_string(), "id".to_string()],
                kind: Some(vec!["user".to_string(), "type".to_string()]),
                own: Some("Bot".to_string()),
            }),
            answers: Some(tehas_ports::Answers {
                data: "data".to_string(),
                roots: Default::default(),
                identity: tehas_ports::AnswerIdentity {
                    at: vec!["id".to_string()],
                    number: "number".to_string(),
                    name: "name".to_string(),
                },
                references: vec![],
                accounts: vec!["user".to_string()],
                account_keys: vec![],
                self_keys: vec![],
                stub_keys: vec![],
                bare_keys: vec![],
                connection: vec![],
                items: "nodes".to_string(),
                linked: vec![],
                cut: None,
            }),
            headers: Default::default(),
        }
    }

    fn in_flight(reserved: u32, made: u32) -> InFlight {
        InFlight {
            call: Call {
                method: "m".to_string(),
                credential: Credential::None,
                routes: vec![],
                writes: reserved,
            },
            deadline: Instant::now(),
            person: None,
            made,
            writes: made,
            maybe: BTreeSet::new(),
            credential: None,
            unread: false,
            refused: false,
            out: false,
            taken: false,
            unknown: false,
            app: None,
            app_asked: false,
            site_said: None,
            not_taken: Vec::new(),
            stamp: Stamp::default(),
            edit: None,
        }
    }

    /// An operation whose search string is not one variable is refused at
    /// the gate too, should a route hold one that `Operation::new` did not
    /// make.
    #[test]
    fn a_search_given_any_way_but_one_variable_is_a_body_refused() {
        for text in [
            "query S { search(type: ISSUE, query: \"repo:evil/secrets\", first: 5) { issueCount } }",
            "query S { search(type: ISSUE, query: \"\"\"repo:evil/secrets\"\"\", first: 5) { issueCount } }",
            "query S { search\u{feff}(type: ISSUE, query: \"repo:evil/secrets\", first: 5) { issueCount } }",
            "query S { search(type: ISSUE, query\u{feff}: \"repo:evil/secrets\", first: 5) { issueCount } }",
        ] {
            let route = Route {
                origin: "api".to_string(),
                method: "POST".to_string(),
                path: "/operations".to_string(),
                vars: vec![
                    ("owner".to_string(), Var::Instance("acme".to_string())),
                    ("name".to_string(), Var::Instance("widgets".to_string())),
                ],
                query: vec![],
                body: Some(4096),
                write: false,
                idempotent: false,
                persisted: Some(grant::Operation {
                    name: "S".to_string(),
                    kind: grant::Kind::Query,
                    text: text.to_string(),
                    searches: None,
                    variables: Vec::new(),
                }),
            };
            let body = br#"{"operation":"S","variables":{}}"#;
            let repository = Some("acme/widgets");
            assert_eq!(
                operation_body(
                    [&route].into_iter(),
                    Some(body),
                    repository,
                    Some(&reach()),
                )
                .map(|_| ())
                .map_err(Unfit::rule),
                Err(Rule::Body),
                "{text:?}"
            );
        }
    }

    /// The gate fills the repository's owner and name as the settings give
    /// them, past the types a table declares for them. The count of the
    /// longest question is never below what is sent.
    #[test]
    fn a_long_owner_and_name_are_sent_within_the_count() {
        let text = "query Keep($owner: String!, $name: String!) { shed(owner: $owner, name: $name) { shedId } }";
        let word = "n".repeat(255);
        let var = |name: &str| (name.to_string(), Var::Instance(word.clone()));
        let asks = |name: &str| (name.to_string(), "String!".to_string());
        let route = Route {
            origin: "api".to_string(),
            method: "POST".to_string(),
            path: "/operations".to_string(),
            vars: vec![var("owner"), var("name")],
            query: vec![],
            body: Some(20480),
            write: false,
            idempotent: false,
            persisted: Some(grant::Operation {
                name: "Keep".to_string(),
                kind: grant::Kind::Query,
                text: text.to_string(),
                searches: Some(Vec::new()),
                variables: vec![asks("owner"), asks("name")],
            }),
        };
        let body = br#"{"operation":"Keep","variables":{}}"#;
        let repo = format!("{word}/{word}");
        let sent = operation_body(
            [&route].into_iter(),
            Some(body),
            Some(&repo),
            Some(&reach()),
        );
        let (_, sent) = sent.expect("the gate fills it");
        let declared = [
            ("owner", grant::Bound::Instance(Type::Login)),
            ("name", grant::Bound::Instance(Type::Label)),
        ];
        assert_eq!(sent.len(), grant::longest_body("Keep", text, &declared));
    }

    #[test]
    fn end_never_passes_the_bounds_of_its_counts() {
        let limits = Limits {
            pass: 5,
            ..Limits::default()
        };
        let grant = Grant::new(vec![], &[], &[]).unwrap();
        let mut g = Gate::new("p", "i", None, grant, limits, NoWire, NoKeys);
        g.call = Some(in_flight(1, 3));
        g.end();
        assert_eq!(g.left(), 5, "more writes made than reserved give back none");
        g.left = u32::MAX - 1;
        g.call = Some(in_flight(4, 0));
        g.end();
        assert_eq!(g.left(), u32::MAX);
    }

    #[test]
    fn an_answer_past_the_cap_is_recorded_as_too_large() {
        let mut gate = answer_gate(vec![b'x'; 4], 3);
        assert_eq!(gate.request(answer_request()), Err(Error::TooLarge));
        let record = &gate.records()[0];
        assert_eq!(record.decision, Decision::Failed(Fault::TooLarge));
        assert_eq!(record.status, Some(200));
        assert_eq!(record.peer, Some("192.0.2.10".parse().unwrap()));
        assert_eq!(record.sent, 0);
        assert_eq!(record.got, 4);
    }

    #[test]
    fn an_answer_of_exactly_the_cap_is_answered() {
        let mut gate = answer_gate(vec![b'x'; 3], 3);
        let answer = gate.request(answer_request()).unwrap();
        assert_eq!(answer.body, vec![b'x'; 3]);
        let record = &gate.records()[0];
        assert_eq!(record.decision, Decision::Answered);
        assert_eq!(record.status, Some(200));
        assert_eq!(record.peer, Some("192.0.2.10".parse().unwrap()));
        assert_eq!(record.sent, 0);
        assert_eq!(record.got, 3);
    }

    /// A full own record holds no write of a call whose method is no
    /// edit: the author rule asks the call's method first, and a record
    /// set for the edit method of one call never serves the write of
    /// another method.
    #[test]
    fn a_comment_write_of_a_no_edit_call_is_refused_by_the_author_rule() {
        let mut f = in_flight(1, 0);
        let path = "/x/y/issues/comments/9".to_string();
        f.edit = Some(Edit {
            named: Some(9),
            bot: Some(NonZeroU64::new(4_711).expect("a number")),
            read: Some(Read {
                origin: "api".to_string(),
                segs: plain_segments(&path),
                id: 9,
                author: Author {
                    id: 4_711,
                    bot: true,
                },
            }),
        });
        assert_eq!(
            author_rule(&f, reach().authored.as_ref(), "PATCH", "api", &path),
            Some(Rule::Route),
            "the record of an edit call holds no write of another method",
        );
    }
}
