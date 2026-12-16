//! `http.request`, the host function an adapter reaches the network by
//! (docs/specs/2026-11-25-plugins-2.0.0-operator.md, 10.3 and 10.4). The
//! gate holds the credential and sends a request only to a granted origin,
//! on a route of the port call in flight, within the call's deadline, its
//! paging limit, its writes and the pass's request budget. It records every
//! request, refused ones too, while the pass's requests it answers without
//! sending keep their cap (`Limits::unsent`): past it each is answered
//! `cut`, and only the first of those is recorded, as held.
//!
//! On a graphql route the adapter sends no document and no variable: its
//! body is one JSON object of an `operation`, the name of a persisted
//! operation one of the call's routes sends, and `variables`, an empty
//! object. The host sends the text it holds for that name with every
//! variable filled, the repository from the instance and the others from
//! the port call's typed arguments, each held to its type first, and
//! refuses any other body before its first byte: a batch, a document, a
//! name the call does not send, a variable of any name, or a search
//! string that asks more than the instance's repository. A body past the
//! adapter's own cap, or the cap of every route it may name, is refused
//! before it is read. A route of no persisted operation never sends to
//! the GraphQL endpoint, and a request or a redirect onto a REST search
//! is held to the same search rule: its `q` names the instance's
//! repository once. A gate of no repository begins no call with a
//! search route.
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

use tehas_ports::{Sent, Token};
use url::Url;

use crate::bindings::tehas::adapter::http::{Answer, Error, Host, Outbound, Rule};
use crate::bindings::tehas::adapter::outcome as w;
use grant::{Body, Call, Credential, Grant, Limits, Route, Type, Var};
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

/// A comment answer, read as the typed shape it is: the comment's own id
/// and, where GitHub names an author, that account's id and type (a
/// ghost account names none). The gate reads no other field, and makes
/// no untyped value of the body.
#[derive(serde::Deserialize)]
struct CommentBody {
    id: u64,
    user: Option<CommentAuthor>,
}

#[derive(serde::Deserialize)]
struct CommentAuthor {
    id: u64,
    #[serde(rename = "type")]
    kind: String,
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
    /// or None where none does or two of them differ in class.
    fn of(routes: &[Route], origin: &str, method: &str, path: &str) -> Option<Hit> {
        let named: Vec<(usize, &Route)> = routes
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.origin == origin && r.method == method && rules::overlap(&r.path, path)
            })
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
}

const REDIRECTS: [u16; 5] = [301, 302, 303, 307, 308];

/// The two plain segments that say a filled path is a comment's: the
/// shape ends in these words and a canonical id. The gate's own knowledge
/// of the supplier, as the search rule's and the endpoint's are, and the
/// one place the shape is written.
const COMMENT_WORDS: [&str; 2] = ["issues", "comments"];

/// The port method whose comment write the gate holds to the author
/// GitHub's answer named. The name is the shim's own entry, which the
/// host hands the gate as the call begins, never a word of the plugin.
const EDIT_COMMENT: &str = "blueprint-writes.edit_comment";

/// The most bytes of the adapter's body on a graphql route: an
/// operation's name and an empty object, read before any route's cap.
const ADAPTER_BODY: usize = 256;

/// The graphql route of `routes` a request's `body` names, and the body
/// the host sends for it: the route's operation, its text and name, and
/// every variable the route fills. The adapter's body is one JSON object
/// of `operation`, a string, and `variables`, an empty object. `Body` for
/// any other: none, an array (a batch), a document, a field besides those
/// two, `variables` left out or holding any variable; for an argument not
/// of its type; or for a search string ([`searched`]) that is not
/// [`one_repository`] of `repository`, or with no repository. `Route` for
/// a name no route of `routes` sends.
fn operation_body<'a>(
    mut routes: impl Iterator<Item = &'a Route>,
    body: Option<&[u8]>,
    repository: Option<&str>,
) -> Result<(&'a Route, Vec<u8>), Rule> {
    use serde_json::Value;
    let Some(Value::Object(mut top)) = body.and_then(|b| serde_json::from_slice(b).ok()) else {
        return Err(Rule::Body);
    };
    let Some(Value::String(name)) = top.remove("operation") else {
        return Err(Rule::Body);
    };
    // The host fills every variable: the adapter's object is empty, and
    // never left out.
    let Some(Value::Object(given)) = top.remove("variables") else {
        return Err(Rule::Body);
    };
    if !given.is_empty() || !top.is_empty() {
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
    let mut vars = serde_json::Map::new();
    for (k, v) in &r.vars {
        let value = match v {
            Var::Instance(v) => Value::String(v.clone()),
            Var::Argument(ty, Some(v)) => typed(v, *ty)?,
            Var::Argument(_, None) => Value::Null,
            Var::Arguments(ty, items) => Value::Array(
                items
                    .iter()
                    .map(|v| typed(v, *ty))
                    .collect::<Result<_, _>>()?,
            ),
            Var::Intent(_) | Var::Adapter(_) => return Err(Rule::Body),
        };
        vars.insert(k.clone(), value);
    }
    for k in searches {
        match (vars.get(k), repository) {
            (Some(Value::String(q)), Some(repo)) if one_repository(q, repo) => {}
            _ => return Err(Rule::Body),
        }
    }
    let sent = serde_json::json!({
        "query": op.text,
        "operationName": op.name,
        "variables": vars,
    });
    serde_json::to_vec(&sent)
        .map(|b| (r, b))
        .map_err(|_| Rule::Body)
}

include!("http/search_rule.rs");

// The fuzz bodies (#3352) drive the two readers of a graphql route as the
// gate calls them: the body reader and the search rule. Under the default
// build both stay private to this module, as they were.
#[cfg(any(feature = "fuzzing", test))]
pub(crate) fn fuzz_operation_body<'a>(
    routes: impl Iterator<Item = &'a Route>,
    body: Option<&[u8]>,
    repository: Option<&str>,
) -> Result<(&'a Route, Vec<u8>), Rule> {
    operation_body(routes, body, repository)
}

#[cfg(any(feature = "fuzzing", test))]
pub(crate) fn fuzz_one_repository(q: &str, repo: &str) -> bool {
    one_repository(q, repo)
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

/// Whether `path` is the GraphQL endpoint: its last segment, decoded,
/// names it. Only a persisted operation's route sends there.
fn documents(path: &str) -> bool {
    plain_segments(path.trim_end_matches('/'))
        .last()
        .is_some_and(|s| names(s, "graphql"))
}

/// The comment id of a filled `path` of the comment shape: Some(Ok(n))
/// where its segments end in the two comment words and a canonical
/// decimal id, Some(Err(())) where they end in the words and a segment
/// that is no such id, and None where the shape is another's. A trailing
/// slash reads as absent, and a segment reads percent-decoded and in any
/// case, as the supplier may serve either spelling: a write cannot reach
/// the comment by a verb, a case or an escape the rule does not see.
fn comment_of(path: &str) -> Option<Result<u64, ()>> {
    let segs = plain_segments(path.trim_end_matches('/'));
    let n = segs.len();
    if n < 3
        || !segs[n - 3..n - 1]
            .iter()
            .map(String::as_str)
            .eq(COMMENT_WORDS)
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
fn author_rule(f: &InFlight, method: &str, origin: &str, path: &str) -> Option<Rule> {
    let written = comment_of(path)?;
    if method == "GET" || method == "HEAD" {
        return None;
    }
    let segs = plain_segments(path.trim_end_matches('/'));
    let held = f.call.method == EDIT_COMMENT
        && method == "PATCH"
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

/// Whether a route of `call` searches: its path reaches a search, or its
/// operation's text has one.
fn searches(call: &Call) -> bool {
    call.routes.iter().any(|r| {
        searching(&r.path)
            || r.persisted
                .as_ref()
                .is_some_and(|o| o.searches.as_ref().is_none_or(|s| !s.is_empty()))
    })
}

/// Whether `path` reaches a search: a segment, decoded, names `search`.
fn searching(path: &str) -> bool {
    plain_segments(path).iter().any(|s| names(s, "search"))
}

/// Whether a search may take query key `key` of type `ty`: `q`, which
/// the search rule holds, one of the two words of a search's order,
/// `sort` and `order`, of a text the request rule holds to the order's
/// own words, or a key of no free text that is no other form of `q`,
/// such as `Q` or `q[]`.
fn search_key(key: &str, ty: grant::Type) -> bool {
    key == "q"
        || ((key == "sort" || key == "order") && matches!(ty, grant::Type::Text(_)))
        || !(matches!(ty, grant::Type::Text(_))
            || key.eq_ignore_ascii_case("q")
            || key.contains(['[', ']']))
}

/// Whether the value `v` of a search's order word `key` is one of that
/// word's own words: the search may order by the time it was made or
/// last changed, and up or down.
fn order_holds(key: &str, v: &str) -> bool {
    match key {
        "sort" => v == "created" || v == "updated",
        _ => v == "asc" || v == "desc",
    }
}

/// Why a request on `route`, at its filled `path` with `query`, would
/// carry a document or a search past the search rule: `Route` for the
/// GraphQL endpoint on a route of no persisted operation; `Query` for a
/// search on a gate of no `repository`, that asks no `q`, whose `q` is
/// not [`one_repository`] of it, whose order word is none of its words,
/// or that takes another key [`search_key`] refuses. A search always
/// names a repository: its `q` must be present and hold the instance's
/// name alone, so the search of the world, which names none, is refused
/// as surely as one of another. Its callers refuse a key given twice
/// before it.
fn unheld(
    repository: Option<&str>,
    route: &Route,
    path: &str,
    query: &[(String, String)],
) -> Option<Rule> {
    if route.persisted.is_none() && documents(path) {
        return Some(Rule::Route);
    }
    if !searching(path) {
        return None;
    }
    let Some(repo) = repository else {
        return Some(Rule::Query);
    };
    let asked = query
        .iter()
        .any(|(k, v)| k == "q" && one_repository(v, repo));
    let held = asked
        && query.iter().all(|(k, v)| {
            let ty = route.query.iter().find(|(q, _)| q == k).map(|(_, t)| *t);
            match ty {
                _ if k == "q" => one_repository(v, repo),
                Some(ty) if k == "sort" || k == "order" => search_key(k, ty) && order_holds(k, v),
                Some(ty) => search_key(k, ty),
                None => false,
            }
        });
    (!held).then_some(Rule::Query)
}

/// Whether a variable is named like a repository's locator, case and `_`
/// aside: `owner`, `name`, `nameWithOwner`, or a name that starts `repo`.
fn locator(key: &str) -> bool {
    let key: String = key
        .chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect();
    matches!(key.as_str(), "owner" | "name" | "namewithowner") || key.starts_with("repo")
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
        }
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
        if self.call.is_some() {
            return Err(Begin::InFlight);
        }
        let last = deadline.checked_sub(self.limits.margin);
        if last.is_none_or(|last| last <= Instant::now()) {
            return Err(Begin::Late);
        }
        call.check(&self.grant).map_err(Begin::Invalid)?;
        if self.repository.is_none() && searches(&call) {
            return Err(Begin::Invalid(format!(
                "{}: a search route on a gate of no repository",
                call.method
            )));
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
        });
        Ok(())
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
    fn check(&self, req: &Outbound) -> Result<Built, Error> {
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
        let cap = |r: &Route| r.body.map(|n| n.min(origin_cap).min(self.limits.body));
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
                match operation_body(routes, req.body.as_deref(), repository) {
                    Ok((route, body)) => (route, Some(body)),
                    Err(rule) => return refused(rule),
                }
            }
        };
        let Ok(path) = rules::fill(&route.path, &route.vars, &req.args) else {
            return refused(Rule::Path);
        };
        if !rules::path_ok(&path) {
            return refused(Rule::Path);
        }
        for (n, (k, v)) in req.query.iter().enumerate() {
            let ty = route.query.iter().find(|(q, _)| q == k).map(|(_, t)| *t);
            let twice = req.query[..n].iter().any(|(j, _)| j == k);
            if twice || !ty.is_some_and(|t| rules::typed(v, t)) {
                return refused(Rule::Query);
            }
        }
        if let Some(rule) = unheld(self.repository.as_deref(), route, &path, &req.query) {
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
        if let Some(rule) = author_rule(f, &req.method, &req.origin, &path) {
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
    fn send(&mut self, req: &Outbound, b: Built, started: Instant) -> Result<Answer, Error> {
        let mut gone = Vec::new();
        let got = self.hops(req, b, started, &mut gone);
        if got.is_err() {
            if let Some(f) = self.call.as_mut() {
                f.maybe.extend(gone);
            }
        }
        got
    }

    /// The hops of `send`, each route of a write that is not idempotent
    /// and left, or may have, put in `gone` as its hop is sent.
    fn hops(
        &mut self,
        req: &Outbound,
        b: Built,
        started: Instant,
        gone: &mut Vec<usize>,
    ) -> Result<Answer, Error> {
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
            let end = f
                .deadline
                .checked_sub(self.limits.margin)
                .unwrap_or(f.deadline)
                .min(started + self.limits.request);
            if end <= now {
                let e = Error::Timeout(after(Sent::No, hops));
                return Err(self.held(req, &path, hops, started, Decision::Held, e));
            }
            let Some(origin) = self.grant.origin_of(&url) else {
                return Err(self.refusal(req, &path, hops, Rule::Redirect, started));
            };
            let origin_id = origin.id.clone();
            let attach = origin.credential && origin_id == first;
            let kind = if attach {
                f.call.credential
            } else {
                Credential::None
            };
            // The factory's token is the keys' to keep: the gate asks
            // for it at each hop, sends it with that hop alone, and keeps
            // it only to check the request's answer. Through an upstream
            // the upstream mints it, and no token is asked.
            let upstream = self.wire.upstream();
            let lent = (kind == Credential::Factory && !upstream)
                .then(|| self.keys.factory(&f.call.method, end))
                .flatten();
            // The keys may have waited on the caller for a renewal: the
            // request leaves only while its time is still left.
            if end <= Instant::now() {
                let e = Error::Timeout(after(Sent::No, hops));
                return Err(self.held(req, &path, hops, started, Decision::Held, e));
            }
            let credential = match kind {
                Credential::None => None,
                Credential::Person => f.person.as_ref(),
                Credential::Factory => lent.as_ref(),
            }
            .filter(|t| t.until.secs() > secs());
            let needs = match kind {
                Credential::None => false,
                Credential::Person => true,
                Credential::Factory => !upstream,
            };
            if needs && credential.is_none() {
                let e = Error::Unavailable(after(Sent::No, hops));
                return Err(self.held(req, &path, hops, started, Decision::Held, e));
            }
            // Through an upstream a request leaves only with an address
            // core resolved, the call's request id and, in the factory's
            // class, the calling socket's bound. The id is the instance's
            // own: the gate sends under an id only while it holds the one
            // it formed for this instance, and none it formed for another,
            // never formed, past its lifetime or past the bound.
            let missing = if !upstream {
                None
            } else if f.stamp.resolved.is_empty() {
                Some(Cause::NoAddress)
            } else if f.stamp.request.is_none()
                || (kind == Credential::Factory && f.stamp.bound.is_none())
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
                let e = Error::Unavailable(after(Sent::No, hops));
                let decision = Decision::Failed(Fault::Upstream(Sent::No, c));
                let e = self.held(req, &path, hops, started, decision, e);
                // Core is told the cause only where the record says it:
                // past the unsent count the request is cut and held.
                if !matches!(e, Error::Cut) {
                    self.keys.failed(c);
                }
                return Err(e);
            }
            let out = Outgoing {
                origin: &origin_id,
                method: &method,
                url: &url,
                headers: &b.headers,
                credential,
                body: body.as_deref(),
                deadline: end,
                answer: self.limits.answer,
                class: kind,
                call: &f.call.method,
                until: SystemTime::now() + end.saturating_duration_since(Instant::now()),
                request: f.stamp.request.as_ref(),
                bound: f
                    .stamp
                    .bound
                    .as_deref()
                    .filter(|_| kind == Credential::Factory),
                resolved: &f.stamp.resolved,
            };
            let sent = body.as_ref().map_or(0, |b| b.len() as u64);
            if let Some(t) = credential.filter(|_| kind == Credential::Factory) {
                carried.push(t.clone());
            }
            let got = match self.wire.send(&out) {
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
            f.made += 1;
            if write {
                f.writes += 1;
            } else {
                self.left -= 1;
            }
            let incoming = match got {
                Err(fault) => {
                    if let Fault::Upstream(_, c) = fault {
                        self.keys.failed(c);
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
            let told = upstream
                .then(|| upstream_fault(&incoming.headers))
                .flatten();
            let decision = told.map_or(Decision::Answered, Decision::Failed);
            self.note(req, &path, decision, started);
            if let Some(r) = self.records.last_mut() {
                r.peer = incoming.peer;
                r.status = Some(incoming.status);
                r.sent = sent;
                r.got = incoming.body.len() as u64;
            }
            match told {
                None => {}
                Some(Fault::Upstream(s, c)) => {
                    self.keys.failed(c);
                    return Err(Error::Unavailable(after(s, hops)));
                }
                Some(Fault::Timeout(s)) => return Err(Error::Timeout(after(s, hops))),
                Some(Fault::Unavailable(s)) => return Err(Error::Unavailable(after(s, hops))),
                Some(Fault::TooLarge) => return Err(Error::TooLarge),
            }
            if REDIRECTS.contains(&incoming.status) {
                hops += 1;
                let next = (hops <= self.limits.redirects
                    && matches!(method.as_str(), "GET" | "HEAD"))
                .then(|| self.redirect(&url, &method, &incoming.headers, write))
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
                return Err(Error::TooLarge);
            }
            if self.holds_secret(&incoming, &carried) {
                self.refuse_last(Rule::Secret);
                return Err(Error::RefusedAfterSend(Rule::Secret));
            }
            let credentialed = attach.then_some(origin_id.as_str());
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

    /// Where a redirect from `url` goes, and the routes its path names, if
    /// it may: `https`, a granted origin, the path rules, and a path named
    /// by routes of the call in flight for `method` whose class is `write`.
    /// A path that a route of the other class also names is refused: a
    /// redirect never changes what a request is charged to. One of those
    /// routes must also hold the target as it holds a request: its path
    /// filled by the fill rules (the host's values equal, the adapter's
    /// typed) and its query on the route's keys, typed, each once. The hop
    /// goes out with the query rebuilt from the pairs checked, encoded as
    /// the host encodes a request's, never as the server wrote it: text the
    /// decoded check does not see, such as a raw `;`, never reaches the
    /// wire.
    fn redirect(
        &self,
        url: &Url,
        method: &str,
        headers: &[(String, String)],
        write: bool,
    ) -> Option<(Url, Hit)> {
        let to = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("location"))?;
        let mut next = url.join(&to.1).ok()?;
        let origin = self.grant.origin_of(&next)?;
        let f = self.call.as_ref()?;
        let hit = Hit::of(&f.call.routes, &origin.id, method, next.path())?;
        let query: Vec<(String, String)> = next.query_pairs().into_owned().collect();
        let filled = hit.routes.iter().map(|i| &f.call.routes[*i]).any(|r| {
            rules::fits(&r.path, &r.vars, next.path())
                && rules::query_ok(&r.query, &query)
                && unheld(self.repository.as_deref(), r, next.path(), &query).is_none()
        });
        let ok = next.scheme() == "https"
            && next.username().is_empty()
            && next.password().is_none()
            && rules::path_ok(next.path())
            && hit.write == write
            && filled;
        if query.is_empty() {
            next.set_query(None);
        } else {
            next.query_pairs_mut().clear().extend_pairs(&query);
        }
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
        let Some(Ok(n)) = comment_of(path) else {
            return;
        };
        if n != named {
            return;
        }
        let Ok(answer) = serde_json::from_slice::<CommentBody>(body) else {
            return;
        };
        let Some(user) = answer.user.filter(|_| answer.id == n) else {
            return;
        };
        edit.read = Some(Read {
            origin: from.to_string(),
            segs: plain_segments(path.trim_end_matches('/')),
            id: n,
            author: Author {
                id: user.id,
                bot: user.kind == "Bot",
            },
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
        Cause::Destination | Cause::NotServed | Cause::Busy | Cause::Supplier | Cause::Other => {
            true
        }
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
/// word the cause it names. None where the answer names no error.
fn upstream_fault(headers: &[(String, String)]) -> Option<Fault> {
    let cause = Cause::named(headers)?;
    let late = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("tehas-upstream-error"))
        .is_some_and(|(_, v)| v.trim().eq_ignore_ascii_case("deadline"));
    Some(if late {
        Fault::Timeout(Sent::Maybe)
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

impl<W: Wire, K: Keys> Host for Gate<W, K> {
    fn request(&mut self, req: Outbound) -> Result<Answer, Error> {
        let started = Instant::now();
        match self.check(&req) {
            Ok(b) => self.send(&req, b, started),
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
                    searches: searched(text),
                    variables: Vec::new(),
                }),
            };
            let body = br#"{"operation":"S","variables":{}}"#;
            let repository = Some("acme/widgets");
            assert_eq!(
                operation_body([&route].into_iter(), Some(body), repository).map(|_| ()),
                Err(Rule::Body),
                "{text:?}"
            );
        }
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

    /// A full own record holds no write of a call whose method is no
    /// edit: the author rule asks the call's method first, and a record
    /// set for the edit method of one call never serves the write of
    /// another method.
    #[test]
    fn a_comment_write_of_a_no_edit_call_is_refused_by_the_author_rule() {
        let mut f = in_flight(1, 0);
        let path = format!("/x/y/{}/{}/9", COMMENT_WORDS[0], COMMENT_WORDS[1]);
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
            author_rule(&f, "PATCH", "api", &path),
            Some(Rule::Route),
            "the record of an edit call holds no write of another method",
        );
    }
}
