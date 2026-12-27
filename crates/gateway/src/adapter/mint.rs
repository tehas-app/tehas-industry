//! The installation tokens the adapter listener mints (#1773 part c, and
//! the mint of version 2), as "What an upstream must do" (tehas-factory's
//! operator spec, revision 14, part 10.4) asks: for the `adapter` class,
//! "narrowed to the certificate's one repository", and for the cycle's
//! push credential, `POST /v1/mint/cycle`, "a token for the certificate's
//! repository, or refuses".
//!
//! # The fixed table
//!
//! This is the one place in the gateway that holds permission words. The
//! bound of a `mint/cycle`, and every token this listener mints, comes
//! from one table of eight fixed lists: [`FULL`], [`SESSION`], [`READ`] and
//! [`ADAPTER_READ`], the four that version 1's protocol names, [`AGENT`],
//! [`FILES`], [`CYCLE_LEND`] and [`CYCLE_ISSUES`]. A bound is one of the
//! four, pair for pair, in any order, and answers with the scope word the
//! list stands for: `full`, `session` or `read`. Any other list is refused
//! with `403` and `permissions`, and nothing is minted. A version 2 raw
//! mint, `POST /v2/mint/<scope>`, asks a word directly: a factory's
//! certificate asks `session` or `read`; the `adapter` class may also ask
//! `full`, and for a row of the workshop `agent`, and for a factory
//! `cycle-lend` and `cycle-issues`, none of which a raw mint hands out;
//! `files` is a raw mint's alone, for
//! the rows of the settings repository, for the host's row of a repository
//! whose files the settings have the host read, and for no other certificate;
//! any other word is refused with `403` and `scope`, and nothing is minted.
//!
//! # The one under way
//!
//! One mint of one certificate is under way at a time: a second mint of
//! the same certificate waits for the first, within the request's
//! deadline, and takes no place of its own while it waits. And a raw mint
//! comes at most one a minute for each certificate and scope, so no
//! factory's mint holds back another's: past that the listener answers
//! `503` and `busy`, and nothing goes to GitHub.
//!
//! # The answers
//!
//! A mint is two requests of the gateway's own to GitHub's API, as
//! industry's App: the App's installation on the factory's repository
//! ([`app::installation_path`]), then a token of it
//! ([`app::access_tokens_path`]) whose body names the one repository and
//! exactly the list the scope stands for. The installation's own grant, in
//! the first answer, is read before the mint: a name it lacks, or a level
//! above its own, is refused with `403` and `Tehas-Upstream-Error:
//! permissions`, and nothing is minted, never a narrower token minted in
//! its place. A token GitHub answers wider than asked, beside the
//! `metadata: read` it always adds, or for another repository, is not
//! used, and nor is one whose answer does not read, says no permissions,
//! no repositories and a selection of `selected`, or holds a key twice.
//! An answer of two repositories, none, one with no id, no name or no full
//! name, an id of zero, or a full name of another owner, is refused as
//! every other failure is, with nothing answered in its place.
//!
//! Every failure of a mint is the gateway's own and named: GitHub's
//! refusal or failure of either request (any status but success, an answer
//! in a content coding other than `identity`, or an answer that does not
//! read) is a `502` with `mint`, with GitHub's request id of that answer
//! on the request's record; the deadline and the call's bound are the
//! forward's (`deadline`, `timeout`), and so is a failure to reach GitHub
//! at all. Nothing goes upstream without a token.
//!
//! An `adapter` token is kept, in memory alone, per factory, its
//! repository and its exact bound, the order sent aside, until
//! [`KEPT_LEFT`] before its expiry, the spec's ten minutes: a token of one
//! factory or bound never serves another, and none is kept past its
//! expiry. One that GitHub answers with `401` is forgotten as soon as the
//! head of that answer is read, and the next request mints anew; the
//! request itself goes back as GitHub answered it and is not sent again.
//! That one token alone goes ([`Lent::turned_away`]), at most one a minute
//! for each scope of a factory ([`FORGET_EVERY`]). A cycle's credential is
//! handed to the factory, so it is minted for each request and never kept. No token, JSON web token or key is
//! ever written to an answer but the cycle's or mint's own, a record or a
//! log line; none of the types that hold one prints it. The App's token
//! is signed by the holder ([`super::holder`]) once per call.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::app::{self, InstallationToken, Scope};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use http_body_util::Full;
use hyper::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue, USER_AGENT};
use hyper::{Method, Request, StatusCode};
use serde::de::{Error, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use super::forward::{self, Failure, Supplier};
use super::gate::{Level, Permissions};
use super::holder::Holder;
use super::public_text;
use super::shown::{Kind, Shown};
use super::tls::Bound;

/// One JSON object read whole, values and all: GitHub's answers pass the
/// mint as objects of this shape, and the functions that read them name
/// the shape in their signatures.
pub(crate) type JsonObject = serde_json::Map<String, serde_json::Value>;

/// A kept token serves no request with fewer seconds than this left: the
/// spec's ten minutes, after which the factory's own host mints anew.
pub(crate) const KEPT_LEFT: u64 = 600;
/// The most tokens kept at once; past it the keep starts over.
const KEPT_MAX: usize = 256;
/// The least between two tokens of one scope of a factory that are
/// forgotten because GitHub turned them away. A supplier that takes no
/// token at all then costs one mint more a minute, not one for each
/// request: until the minute is over the newest token is kept and sent.
const FORGET_EVERY: Duration = Duration::from_secs(60);
/// How long the gateway goes by what the code host said of a repository,
/// public or private: as long as a token of an hour is kept.
const SEEN_FOR: Duration = Duration::from_secs(3600 - KEPT_LEFT);
/// The least between two raw mints of one certificate and scope.
const RAW_EVERY: Duration = Duration::from_secs(60);

/// The full list: what the App's own manifest holds, written and read.
pub(crate) const FULL: [(&str, Level); 7] = [
    ("contents", Level::Write),
    ("issues", Level::Write),
    ("pull_requests", Level::Write),
    ("metadata", Level::Read),
    ("actions", Level::Read),
    ("checks", Level::Read),
    ("statuses", Level::Read),
];
/// The cycle's list: contents and pull requests written, issues read.
pub(crate) const SESSION: [(&str, Level); 3] = [
    ("contents", Level::Write),
    ("pull_requests", Level::Write),
    ("issues", Level::Read),
];
/// The read-only cycle's list: all three read.
pub(crate) const READ: [(&str, Level); 3] = [
    ("contents", Level::Read),
    ("pull_requests", Level::Read),
    ("issues", Level::Read),
];
/// The adapter's reads, named as the upstream's table names them: the
/// same three, in their own order.
pub(crate) const ADAPTER_READ: [(&str, Level); 3] = [
    ("contents", Level::Read),
    ("issues", Level::Read),
    ("pull_requests", Level::Read),
];

/// The list of the workshop's agent: the full one with the code and the
/// pull requests read and not written, so what goes out under it pushes,
/// merges and tags nothing, and opens, retargets, reviews or approves no pull
/// request. The issues' routes take a pull request's number too, and the
/// issues' write allows them: on a pull request it comments, labels, edits
/// the title and the body, closes and reopens.
pub(crate) const AGENT: [(&str, Level); 7] = [
    ("contents", Level::Read),
    ("issues", Level::Write),
    ("pull_requests", Level::Read),
    ("metadata", Level::Read),
    ("actions", Level::Read),
    ("checks", Level::Read),
    ("statuses", Level::Read),
];

/// The list of who reads the files of one repository: the settings pull, and
/// the host's commands that fetch skills or a release.
pub(crate) const FILES: [(&str, Level); 1] = [("contents", Level::Read)];

/// The list a factory's supervisor asks for the calls of its containers: the
/// session's, and the runs, the checks and the statuses read.
pub(crate) const CYCLE_LEND: [(&str, Level); 6] = [
    ("contents", Level::Write),
    ("pull_requests", Level::Write),
    ("issues", Level::Read),
    ("actions", Level::Read),
    ("checks", Level::Read),
    ("statuses", Level::Read),
];

/// The list a factory's supervisor asks for the issue writes of its
/// containers: the issues written. The issues' routes take a pull request's
/// number too, as [`AGENT`] says: on a pull request it comments, labels, edits
/// the title and the body, closes and reopens. It pushes, merges, opens and
/// approves nothing.
pub(crate) const CYCLE_ISSUES: [(&str, Level); 2] =
    [("issues", Level::Write), ("metadata", Level::Read)];

/// The fixed table: each list and the scope word it stands for. A bound
/// is one of these lists whole, compared pair for pair and in any order.
pub(crate) const SCOPES: [(&str, &[(&str, Level)]); 8] = [
    ("full", &FULL),
    ("session", &SESSION),
    ("read", &READ),
    ("read", &ADAPTER_READ),
    (AGENT_SCOPE, &AGENT),
    (FILES_SCOPE, &FILES),
    (CYCLE_LEND_SCOPE, &CYCLE_LEND),
    (CYCLE_ISSUES_SCOPE, &CYCLE_ISSUES),
];
/// The words every certificate may ask raw.
pub(crate) const RAW_SCOPES: [&str; 2] = ["session", "read"];
/// The word a row alone may ask raw beside them ([`Minter::may_raw`]).
pub(crate) const FILES_SCOPE: &str = "files";
/// The word a row of the workshop alone may ask beside [`ADAPTER_SCOPES`]
/// ([`Minter::may_ask`]), and nobody raw.
pub(crate) const AGENT_SCOPE: &str = "agent";
/// The words a row of the workshop may ask on a repository that the chat's
/// verbs alone act on ([`RowScope::Agent`]): the agent's for the writes,
/// and `read` for the reads.
pub(crate) const AGENT_ALONE_SCOPES: [&str; 2] = [AGENT_SCOPE, "read"];
/// The word a factory's supervisor asks its containers' calls by, and the one
/// it asks their issue writes by.
const CYCLE_LEND_SCOPE: &str = "cycle-lend";
const CYCLE_ISSUES_SCOPE: &str = "cycle-issues";
/// The words a factory's own certificate alone may ask beside
/// [`ADAPTER_SCOPES`] ([`Minter::may_ask`]), and nobody raw. Version 1 does
/// not know them: their lists are none of its bounds.
pub(crate) const FACTORY_SCOPES: [&str; 2] = [CYCLE_LEND_SCOPE, CYCLE_ISSUES_SCOPE];
/// The words the `adapter` class may ask, whatever its certificate. Version
/// 1's bounds are read by them too ([`scope_word`]).
pub(crate) const ADAPTER_SCOPES: [&str; 3] = ["full", "session", "read"];

/// The scope word of a bound: the word of the table's list it equals,
/// pair for pair and in any order. None for a bound that is none of version
/// 1's four: the files list, the agent's and those of [`FACTORY_SCOPES`] are
/// asked by their words alone, so they are none here.
pub(crate) fn scope_word(permissions: &Permissions) -> Option<&'static str> {
    let mut got: Vec<(&str, Level)> = permissions
        .pairs()
        .iter()
        .map(|(n, l)| (n.as_str(), *l))
        .collect();
    got.sort();
    let bounds = SCOPES
        .iter()
        .filter(|(word, _)| ADAPTER_SCOPES.contains(word));
    for (word, list) in bounds {
        let mut want: Vec<(&str, Level)> = list.to_vec();
        want.sort();
        if got == want {
            return Some(*word);
        }
    }
    None
}

/// The list a scope word stands for: the table's own, never a spelling
/// of the request's.
pub(crate) fn list_of(word: &str) -> Option<&'static [(&'static str, Level)]> {
    SCOPES
        .iter()
        .find(|(w, _)| *w == word)
        .map(|(_, list)| *list)
}

/// The permission names `Tehas-Permissions` may hold on `adapter` and
/// `mint/cycle`: GitHub's repository permissions alone, so no token the
/// gateway mints reaches past the factory's one repository. The list is
/// the names the body of GitHub's installation token mint takes
/// (docs.github.com, REST, "Create an installation access token for an
/// app", `permissions`) that GitHub's "Permissions required for GitHub
/// Apps" also files under "Repository permissions for ...". An organisation
/// or account name (`members`, `organization_administration` and the
/// rest) is refused with `403` and `permissions` before GitHub is asked,
/// and so is a name GitHub files in neither place.
pub(crate) const REPOSITORY_PERMISSIONS: [&str; 23] = [
    "actions",
    "administration",
    "artifact_metadata",
    "attestations",
    "checks",
    "code_quality",
    "codespaces",
    "contents",
    "dependabot_secrets",
    "deployments",
    "environments",
    "issues",
    "metadata",
    "pages",
    "pull_requests",
    "repository_custom_properties",
    "repository_hooks",
    "secret_scanning_alerts",
    "secrets",
    "security_events",
    "statuses",
    "vulnerability_alerts",
    "workflows",
];
/// The `User-Agent` of the gateway's own requests, which GitHub needs.
pub(crate) const PROGRAM: &str = "tehas-industry-gateway";

const MINT: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "mint",
    "the code host refused or failed the installation token's mint",
);
const PERMISSIONS: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "permissions",
    "Tehas-Permissions asks more than the installation of the adapter's app grants",
);
const TABLE: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "permissions",
    "the bound is not one of the table's four lists, and nothing is minted",
);
const NOT_REPOSITORY: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "permissions",
    "Tehas-Permissions names a permission that is not a repository's",
);
pub(crate) const SCOPE: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "scope",
    "the scope is not one this listener may mint, and nothing is minted",
);
/// What the workshop's row of the settings repository hears to all but the
/// one ask it has ([`RowScope::Files`]).
pub(crate) const FILES_ALONE: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "scope",
    "this row is given a token that reads the files of the settings repository, and nothing else",
);
/// What the host's row of a repository that is a plugin's alone, or nobody's
/// any more, hears to all but the files reads and the App question.
pub(crate) const PLUGIN_ALONE: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "scope",
    "this row is given a token that reads the files of a plugin that is on, and nothing else",
);
/// What the workshop's row of a repository that the chat's verbs alone act on
/// hears to all but the asks it has ([`RowScope::Agent`]).
pub(crate) const AGENT_ALONE: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "scope",
    "this row is given the scopes agent and read on its repository, and nothing else",
);
const BUSY_RAW: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    "busy",
    "a raw mint of that scope was made for this certificate less than a minute ago",
);
/// GitHub refused the App question beyond the kinds the factory knows:
/// its own record, the bot account, or the installation's answer, read
/// wrong.
const APP: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "app",
    "the code host refused or failed the adapter's app's own look up",
);
/// GitHub sent the App's own token away: the question cannot be told.
/// A `401` on one of the two signed asks alone says this. The bot's ask
/// sends no credential, so it is never the sign-in kind.
const SIGNIN: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    "signin",
    "the code host sent the adapter's app's own token away",
);
/// GitHub spent the App's requests for a while: a `429` always, a `403`
/// when the remaining is zero or a `Retry-After` names a number. The
/// refusal keeps the moment to come back, from the answer's
/// `x-ratelimit-reset` or `Retry-After`, an hour when neither names one.
const SPENT: Failure = Failure::of(
    StatusCode::TOO_MANY_REQUESTS,
    "spent",
    "the code host spent the adapter's app's requests for a while",
);
/// The bound row holds no `owner/name`: the question is refused before
/// the App key signs anything and before any request leaves.
const ROW: Failure = Failure::of(
    StatusCode::FORBIDDEN,
    "row",
    "the bound row names no repository the adapter's app can be looked up by",
);
/// The word GitHub gives a suspended installation, the one cause the App
/// answer records beside a not-installed state.
pub(crate) const SUSPENDED: &str = "suspended";
/// The seconds the spent refusal holds out when GitHub's answer named no
/// time at all: the hour.
const SPENT_LEFT: u64 = 3600;

/// A mint or an App look up that failed or was refused, with GitHub's
/// request id of the last answer it had, when it had one, for the
/// request's record, and, for a spent refusal, the moment to come back.
pub(crate) struct Refused {
    pub(crate) failure: Failure,
    pub(crate) supplier_request_id: Option<String>,
    /// The moment to come back, RFC 3339 to the second, when the failure
    /// is a spent one: the refusal's one body then holds this alone.
    pub(crate) spent: Option<String>,
}

impl From<Failure> for Refused {
    fn from(failure: Failure) -> Refused {
        Refused {
            failure,
            supplier_request_id: None,
            spent: None,
        }
    }
}

/// `failure`, with GitHub's request id `id`.
fn refused(failure: Failure, id: Option<String>) -> Refused {
    Refused {
        failure,
        supplier_request_id: id,
        spent: None,
    }
}

/// Whether this answer of the App question says GitHub's budget is
/// spent. GitHub limits two ways. A `429` is spent whatever it names: it
/// is the rate's own refusal. A `403` is spent when the budget reads
/// spent, or when a `Retry-After` names a number: the second kind comes
/// that way while `x-ratelimit-remaining` is not zero. A `403` that
/// names neither is no spent budget: it says something else, a blocked
/// address, a policy.
fn spent_said(found: &forward::Own) -> bool {
    if found.status == StatusCode::TOO_MANY_REQUESTS {
        return true;
    }
    found.status == StatusCode::FORBIDDEN && (found.budget_spent || found.retry_after.is_some())
}

/// The spent refusal, with the moment to come back. Where the budget
/// reads spent: the epoch second of GitHub's `x-ratelimit-reset` when it
/// named one, the seconds of its `Retry-After` beside that. Where it
/// does not: the `Retry-After` alone, the reset then belonging to
/// another budget. An hour when nothing names a time.
fn refused_spent(id: Option<String>, found: &forward::Own) -> Refused {
    let now = epoch() as i64;
    let after = || {
        found
            .retry_after
            .map(|after| i64::try_from(after).unwrap_or(SPENT_LEFT as i64))
    };
    let seconds = if found.budget_spent {
        found
            .rate_reset
            .map(|reset| reset.saturating_sub(now))
            .or_else(after)
            .unwrap_or(SPENT_LEFT as i64)
    } else {
        after().unwrap_or(SPENT_LEFT as i64)
    };
    let until = DateTime::from_timestamp(now.saturating_add(seconds), 0)
        .unwrap_or_else(Utc::now)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    Refused {
        failure: SPENT,
        supplier_request_id: id,
        spent: Some(until),
    }
}

/// What the App question answers with, read from GitHub's own two
/// answers: the App's account of itself, the row's grants at the levels
/// GitHub named, and whether the row stands installed and unsuspended.
/// No `Debug`: no byte of GitHub's answers rides a fault line.
pub(crate) struct Facts {
    pub(crate) account_id: String,
    pub(crate) account_login: String,
    /// Every permission the installation holds at a level GitHub names,
    /// as GitHub wrote it; a permission whose level GitHub wrote unknown
    /// is gone, alone. Empty when nothing stands installed.
    pub(crate) grants: JsonObject,
    /// Whether the row holds an installed, unsuspended installation.
    pub(crate) installed: bool,
    /// Whether the refusal of that state is GitHub's suspension of the
    /// installation: the cause the record line carries beside a
    /// not-installed answer.
    pub(crate) suspended: bool,
    pub(crate) supplier_request_id: Option<String>,
}

/// Whether each name of `permissions` is a repository's
/// ([`REPOSITORY_PERMISSIONS`]).
fn repository_level(permissions: &Permissions) -> bool {
    permissions
        .pairs()
        .iter()
        .all(|(name, _)| REPOSITORY_PERMISSIONS.contains(&name.as_str()))
}

/// The key of a kept token: the factory, its repository and its exact
/// bound, the order sent aside. Both versions key on the scope word: a
/// version 1 `adapter` bound on the word whose list the sorted permission
/// pairs make, a version 2 one on the word asked, which can be no
/// permission's spelling.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    factory: String,
    repo: String,
    asked: String,
}

/// A kept token: the `Authorization` it goes in, marked sensitive, and
/// its expiry in seconds since the epoch. No `Debug`: nothing prints it.
struct Kept {
    credential: HeaderValue,
    until: u64,
}

/// The `adapter` tokens kept, and when one of them was last turned away.
#[derive(Default)]
struct Keep(Mutex<Held>);

#[derive(Default)]
struct Held {
    tokens: HashMap<Key, Kept>,
    /// The keys whose token was forgotten within the last
    /// [`FORGET_EVERY`].
    forgotten: HashMap<Key, Instant>,
}

impl Keep {
    /// A kept token of `key` with more than [`KEPT_LEFT`] left at `now`.
    fn get(&self, key: &Key, now: u64) -> Option<HeaderValue> {
        let held = self.0.lock().ok()?;
        held.tokens
            .get(key)
            .filter(|k| k.until > now.saturating_add(KEPT_LEFT))
            .map(|k| k.credential.clone())
    }

    /// Keep `credential` under `key` until `until`, at `now`, dropping what
    /// has too little left first; a token too close to its expiry is not
    /// kept.
    fn put(&self, key: Key, credential: &HeaderValue, until: u64, now: u64) {
        let fresh = now.saturating_add(KEPT_LEFT);
        if until <= fresh {
            return;
        }
        let Ok(mut held) = self.0.lock() else {
            return;
        };
        held.tokens.retain(|_, k| k.until > fresh);
        if held.tokens.len() >= KEPT_MAX {
            held.tokens.clear();
        }
        held.tokens.insert(
            key,
            Kept {
                credential: credential.clone(),
                until,
            },
        );
    }

    /// Forget the token of `key`, when it is `sent` and none of `key` was
    /// forgotten within [`FORGET_EVERY`] before `now`. A late answer to an
    /// older token leaves its successor where it is.
    fn forget(&self, key: &Key, sent: &HeaderValue, now: Instant) {
        let Ok(mut held) = self.0.lock() else {
            return;
        };
        if held.tokens.get(key).is_none_or(|k| k.credential != *sent) {
            return;
        }
        held.forgotten
            .retain(|_, then| now.duration_since(*then) < FORGET_EVERY);
        if held.forgotten.contains_key(key) {
            return;
        }
        held.tokens.remove(key);
        held.forgotten.insert(key.clone(), now);
    }
}

/// A minted token on its way out with one forwarded request, and the keep
/// it was taken from. No `Debug`: nothing prints it.
pub(crate) struct Lent {
    credential: HeaderValue,
    key: Key,
    keep: Arc<Keep>,
}

impl Lent {
    /// The `Authorization` the request goes with, marked sensitive.
    pub(crate) fn credential(&self) -> &HeaderValue {
        &self.credential
    }

    /// GitHub answered `401` to the request that carried this token: it is
    /// forgotten, so the next request mints anew.
    pub(crate) fn turned_away(&self) {
        self.keep
            .forget(&self.key, &self.credential, Instant::now());
    }
}

/// A token minted, with the request id of GitHub's answer to the mint
/// and, for the cycle's and the raw mint's answer, what GitHub's answer
/// says of the token: its permissions and the factory's one repository.
/// An `adapter` mint reads none of that and answers the token alone.
pub(crate) struct Minted {
    pub(crate) token: InstallationToken,
    pub(crate) until: u64,
    pub(crate) supplier_request_id: Option<String>,
    /// GitHub's `permissions` object of the token, exactly as GitHub
    /// answered it: what was asked, no wider, and GitHub's `metadata` at
    /// `read` beside it. The cycle's answer hands it on as GitHub wrote
    /// it. Empty for an `adapter` mint, whose answer names the token
    /// alone.
    pub(crate) permissions: serde_json::Map<String, serde_json::Value>,
    /// The factory's repository, as GitHub named it in its answer to the
    /// mint. Read for a cycle's and a raw mint alone, empty for an
    /// `adapter` one, which answers none of it.
    repository: Repository,
}

impl Minted {
    /// The factory's repository as the answers carry it: the id GitHub
    /// gives it, its name, and its full name of owner and name, all as
    /// GitHub wrote them.
    pub(crate) fn repository(&self) -> (u64, &str, &str) {
        (
            self.repository.id,
            self.repository.name.as_str(),
            self.repository.full_name.as_str(),
        )
    }
}

/// The one repository of GitHub's answer to a mint, as GitHub named it:
/// the id GitHub gives it beside its name and its full name of owner and
/// name.
#[derive(Default)]
struct Repository {
    id: u64,
    name: String,
    full_name: String,
}

/// What [`answered`] reads from GitHub's answer to a mint: the token's
/// permissions as GitHub answered them, and the one repository. The pair
/// travels under this name so the value of a permission appears in no
/// function's signature; the type stays the module's.
struct Answered {
    permissions: serde_json::Map<String, serde_json::Value>,
    repository: Repository,
}

/// What mints: the holder, when it holds an App, and the host of GitHub's
/// API; and the `adapter` tokens kept, the mints under way, the raw mints
/// of the last minute by factory and scope, and the bot ids held by slug.
pub(crate) struct Minter {
    holder: Arc<Holder>,
    api: String,
    /// The settings repository, `owner/name`, as the settings' own checkout
    /// names it. With none named its row is like any other.
    settings_repo: Option<String>,
    /// The projects a row of the workshop may be of beside it, and the
    /// repositories whose files a row of the host may read beside it.
    shown: Shown,
    keep: Arc<Keep>,
    under_way: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    raw: Mutex<HashMap<(String, String), Instant>>,
    bots: Mutex<HashMap<String, u64>>,
    /// Whether each repository is private, with where it was said
    /// ([`public_text::MINT`], [`public_text::ASKED`]) and when.
    seen: Mutex<HashMap<String, (bool, &'static str, Instant)>>,
}

/// How far a certificate is held ([`Minter::held`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowScope {
    /// The files reads ([`FILES_SCOPE`]) and no other thing.
    Files,
    /// The agent's word and the reads ([`AGENT_ALONE_SCOPES`]) and no other
    /// thing.
    Agent,
    /// Neither: the roads judge it.
    Open,
}

/// Seconds since the epoch, now.
fn epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Minter {
    /// The minter of `holder` at GitHub's API host `api`. With no App in
    /// the holder it mints nothing, and the routes that need a mint are
    /// not served.
    pub(crate) fn new(holder: Arc<Holder>, api: &str) -> Minter {
        Minter {
            holder,
            api: api.to_owned(),
            settings_repo: None,
            shown: Shown::of(None),
            keep: Arc::default(),
            under_way: Mutex::new(HashMap::new()),
            raw: Mutex::new(HashMap::new()),
            bots: Mutex::new(HashMap::new()),
            seen: Mutex::default(),
        }
    }

    /// The same minter, with the settings repository it mints the files
    /// reads for, and what the settings give the rows beside it.
    pub(crate) fn with_settings(self, settings_repo: Option<String>, shown: Shown) -> Minter {
        Minter {
            settings_repo,
            shown,
            ..self
        }
    }

    /// How far the certificate of `bound` is held, by one reading of the
    /// settings for the request it asks.
    ///
    /// [`RowScope::Files`]: the workshop's row of the settings repository,
    /// which root on the host loads, while the key of the row is in a
    /// container. A row of the workshop that is of no project the settings
    /// show now, and that no factory of the workshop names for the chat's
    /// verbs, is held so too, and where the settings repository has no name
    /// every row of the workshop is. That name is read when the gateway starts.
    ///
    /// [`RowScope::Agent`]: the workshop's row of a repository that is no
    /// project, and that a factory the workshop shows names in `MW_BACKLOG` or
    /// `MW_COMPONENTS` now. The chat's verbs act there and need no more: they
    /// read, and write issues, comments and labels. Nothing of the workshop
    /// pushes, merges or tags there, so no row of it may.
    ///
    /// A row of the host is held to the files reads where its repository is
    /// only a plugin's, or nobody's any more: the row stands until the next
    /// `init`, and its key is worth no more than that until then. The settings
    /// repository's is never held so, where its checkout names it.
    ///
    /// The settings are read once ([`Shown::kind`]), so a pull that lands
    /// while the request is judged never leaves the row between the two.
    pub(crate) fn held(&self, bound: &Bound) -> RowScope {
        if !bound.workshop {
            let open = !bound.row || self.is_settings(bound) || self.shown.host_works(&bound.repo);
            return if open {
                RowScope::Open
            } else {
                RowScope::Files
            };
        }
        if self.settings_repo.is_none() || self.is_settings(bound) {
            return RowScope::Files;
        }
        match self.shown.kind(&bound.repo) {
            Kind::Project => RowScope::Open,
            Kind::Named => RowScope::Agent,
            Kind::Neither => RowScope::Files,
        }
    }

    /// Whether the settings repository is `bound`'s. One without a name is
    /// nobody's.
    fn is_settings(&self, bound: &Bound) -> bool {
        let is = |repo: &String| repo.eq_ignore_ascii_case(&bound.repo);
        self.settings_repo.as_ref().is_some_and(is)
    }

    /// Whether the certificate of `bound` may ask a raw mint of `scope`: a
    /// factory `session` and `read`; a row of the host `read`, which the
    /// creation of a factory asks; a row of the workshop nothing, since what
    /// it is handed can be carried off with its key. The files reads are the
    /// settings repository's rows', wherever their key is kept, and the host's
    /// row's of a repository whose files the settings have the host read now.
    /// They are of the row's own repository alone, as every mint is.
    pub(crate) fn may_raw(&self, bound: &Bound, scope: &str) -> bool {
        if scope == FILES_SCOPE {
            return bound.row
                && (self.is_settings(bound)
                    || (!bound.workshop && self.shown.on_host(&bound.repo)));
        }
        RAW_SCOPES.contains(&scope) && (!bound.row || (scope == "read" && !bound.workshop))
    }

    /// Whether the `adapter` class of the certificate of `bound` may name
    /// `scope`: the agent's word is a row of the workshop's alone, and the
    /// words of a factory's supervisor are a factory's alone, no row's. Any
    /// other word is judged against the table, where it is minted.
    pub(crate) fn may_ask(&self, bound: &Bound, scope: &str) -> bool {
        if FACTORY_SCOPES.contains(&scope) {
            return !bound.row && !bound.workshop;
        }
        scope != AGENT_SCOPE || bound.workshop
    }

    /// Whether it mints: the holder holds an App.
    pub(crate) fn mints(&self) -> bool {
        self.holder.mints()
    }

    /// The host of GitHub's API, the one host `adapter` attaches a token
    /// for.
    pub(crate) fn api(&self) -> &str {
        &self.api
    }

    /// The `Authorization` of a version 1 `adapter` request of `factory`
    /// on `repo`: the bound must be one of the fixed table's four lists
    /// whole, pair for pair and in any order, or it is `403` with
    /// [`PERMISSIONS`] and nothing is minted. The list it is stands for
    /// the scope that is minted: a kept token of that scope, of this
    /// factory and repository, is handed on, as the version 2 request of
    /// the same scope hands on the very same token.
    pub(crate) async fn adapter(
        &self,
        supplier: &Supplier,
        (factory, repo): (&str, &str),
        permissions: &Permissions,
        deadline: DateTime<Utc>,
    ) -> Result<Lent, Refused> {
        if !repository_level(permissions) {
            return Err(NOT_REPOSITORY.into());
        }
        let Some(word) = scope_word(permissions) else {
            return Err(TABLE.into());
        };
        let list = list_of(word).ok_or(TABLE)?;
        self.lent(supplier, (factory, repo), (word, list), deadline)
            .await
    }

    /// The `Authorization` of a version 2 `adapter` request of `factory`
    /// on `repo`, asking the scope word `scope`: kept until
    /// [`KEPT_LEFT`] before its expiry, as the version 1 one is. Only the
    /// words of [`ADAPTER_SCOPES`] and [`FACTORY_SCOPES`] and the agent's are
    /// minted; any other is refused with `403` and `scope`, and nothing is
    /// minted. Who may ask the agent's and the factory's is settled before
    /// this ([`Self::may_ask`]).
    pub(crate) async fn adapter_scope(
        &self,
        supplier: &Supplier,
        (factory, repo): (&str, &str),
        scope: &str,
        deadline: DateTime<Utc>,
    ) -> Result<Lent, Refused> {
        let known = ADAPTER_SCOPES.contains(&scope) || FACTORY_SCOPES.contains(&scope);
        if !known && scope != AGENT_SCOPE {
            return Err(SCOPE.into());
        }
        let list = list_of(scope).ok_or(SCOPE)?;
        self.lent(supplier, (factory, repo), (scope, list), deadline)
            .await
    }

    /// The token of the scope `word`, whose list is `list`, for `factory` on
    /// `repo`: the one kept, else a new one, which is kept. A request that
    /// waited for another's mint looks again before it mints, so requests
    /// that come together after a token went make one mint, not one each.
    async fn lent(
        &self,
        supplier: &Supplier,
        (factory, repo): (&str, &str),
        (word, list): (&str, &[(&str, Level)]),
        deadline: DateTime<Utc>,
    ) -> Result<Lent, Refused> {
        let key = Key {
            factory: factory.to_owned(),
            repo: repo.to_owned(),
            asked: word.to_owned(),
        };
        let credential = match self.keep.get(&key, epoch()) {
            Some(credential) => credential,
            None => {
                let work = async {
                    if let Some(credential) = self.keep.get(&key, epoch()) {
                        return Ok(credential);
                    }
                    let minted = self.mint(supplier, repo, list, false).await?;
                    let Some(credential) = bearer(&minted.token.value) else {
                        return Err(refused(MINT, minted.supplier_request_id));
                    };
                    self.keep
                        .put(key.clone(), &credential, minted.until, epoch());
                    Ok(credential)
                };
                self.one_under_way(factory, deadline, work).await?
            }
        };
        Ok(Lent {
            credential,
            key,
            keep: Arc::clone(&self.keep),
        })
    }

    /// The cycle's credential of `repo`: the bound `permissions` must be
    /// one of the table's four lists whole, or `403` and `permissions`
    /// with nothing minted, and the cycle takes `session` and `read`
    /// alone: a `full` bound is no cycle's bound and is refused the same
    /// way. The list it is stands for the scope that is minted, and the
    /// answer reads its permissions and its one repository out of the same
    /// answer [`narrow`] checked. Never kept.
    pub(crate) async fn cycle(
        &self,
        supplier: &Supplier,
        repo: &str,
        permissions: &Permissions,
        deadline: DateTime<Utc>,
    ) -> Result<Minted, Refused> {
        if !repository_level(permissions) {
            return Err(NOT_REPOSITORY.into());
        }
        let Some(word) = scope_word(permissions) else {
            return Err(TABLE.into());
        };
        if !RAW_SCOPES.contains(&word) {
            return Err(TABLE.into());
        }
        let list = list_of(word).ok_or(TABLE)?;
        let factory = repo.to_owned();
        let pairs = list.to_vec();
        self.one_under_way(&factory, deadline, self.mint(supplier, repo, &pairs, true))
            .await
    }

    /// The raw mint of `repo` under the scope word `scope`, asked at most
    /// one a minute for each factory and scope: past that `503` and `busy`,
    /// with nothing asked of GitHub. A word the certificate of `bound` may
    /// not ask ([`Self::may_raw`]) is `403` and `scope`.
    pub(crate) async fn raw(
        &self,
        supplier: &Supplier,
        bound: &Bound,
        scope: &str,
        deadline: DateTime<Utc>,
    ) -> Result<Minted, Refused> {
        if !self.may_raw(bound, scope) {
            return Err(SCOPE.into());
        }
        let (factory, repo) = (bound.factory.as_str(), bound.repo.as_str());
        let list = list_of(scope).ok_or(SCOPE)?;
        if !self.raw_allowed(factory, scope) {
            return Err(BUSY_RAW.into());
        }
        let pairs = list.to_vec();
        self.one_under_way(factory, deadline, self.mint(supplier, repo, &pairs, true))
            .await
    }

    /// Whether a raw mint of `scope` for `factory` may go now, stamping the
    /// minute it takes. A minute that is over is dropped first, so what is
    /// held is the last minute's mints and never more.
    fn raw_allowed(&self, factory: &str, scope: &str) -> bool {
        let Ok(mut last) = self.raw.lock() else {
            return false;
        };
        let now = Instant::now();
        last.retain(|_, then| now.duration_since(*then) < RAW_EVERY);
        let key = (factory.to_owned(), scope.to_owned());
        if last.contains_key(&key) {
            return false;
        }
        last.insert(key, now);
        true
    }

    /// One mint under way for `factory`: the second mint of one
    /// certificate waits for the first, within `deadline`, and takes no
    /// place of its own while it waits.
    async fn one_under_way<T>(
        &self,
        factory: &str,
        deadline: DateTime<Utc>,
        work: impl Future<Output = Result<T, Refused>>,
    ) -> Result<T, Refused> {
        let sem = {
            let mut under_way = self.under_way.lock().unwrap();
            Arc::clone(
                under_way
                    .entry(factory.to_owned())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(()))),
            )
        };
        let lock = sem.lock();
        let _held = forward::bounded(deadline, Utc::now(), async { Ok::<_, Failure>(lock.await) })
            .await
            .map_err(|failure| refused(failure, None))?;
        bounded(deadline, work).await
    }

    /// The two requests of a mint: the installation of `repo` and its
    /// grant, then a token of exactly `pairs` over `repo` alone. With
    /// `cycle` the answer is read stricter still, as the cycle's and the
    /// raw mint's answers need it ([`answered`]): an answer whose
    /// repositories are not the one repository with its id, name and
    /// full_name is refused as every other failure of a mint is, `502`
    /// with `mint`. Without it the `adapter` class keeps what `narrow`
    /// alone says, and answers the token alone. The App's token is signed
    /// by the holder once, for both requests of this call.
    async fn mint(
        &self,
        supplier: &Supplier,
        repo: &str,
        pairs: &[(&str, Level)],
        cycle: bool,
    ) -> Result<Minted, Refused> {
        if self.holder.app().is_none() {
            return Err(MINT.into());
        }
        let (_, name) = app::split_repo(repo).map_err(|_| MINT)?;
        let jwt = self.holder.app_jwt(epoch()).map_err(|_| MINT)?;
        let jwt = bearer(&jwt).ok_or(MINT)?;
        let path = app::installation_path(repo).map_err(|_| MINT)?;
        let found = forward::own(
            supplier,
            &self.api,
            ask(Method::GET, &path, Some(&jwt), None, MINT)?,
        )
        .await?;
        let id = found.supplier_request_id.clone();
        if !found.identity || !found.status.is_success() {
            return Err(refused(MINT, id));
        }
        let Ok(installation) = app::installation_answer(&found.body) else {
            return Err(refused(MINT, id));
        };
        let Some(grant) = strict_object(&found.body) else {
            return Err(refused(MINT, id));
        };
        if !granted(&grant, pairs) {
            return Err(refused(PERMISSIONS, id));
        }
        let scope = Scope {
            repositories: vec![name.to_owned()],
            permissions: pairs
                .iter()
                .map(|(n, l)| (n.to_string(), l.word().to_owned()))
                .collect(),
        };
        let path = app::access_tokens_path(installation);
        let body = scope.json();
        let answer = forward::own(
            supplier,
            &self.api,
            ask(Method::POST, &path, Some(&jwt), Some(body), MINT)?,
        )
        .await?;
        let id = answer.supplier_request_id;
        let Some(body) = strict_object(&answer.body) else {
            return Err(refused(MINT, id));
        };
        if !answer.identity || !answer.status.is_success() || !narrow(&body, pairs, name) {
            return Err(refused(MINT, id));
        }
        let only = body.get("repositories").and_then(|r| r.get(0));
        let private = only.and_then(|r| r.get("private")?.as_bool());
        self.see(repo, private, public_text::MINT);
        let Ok((token, until)) = read_token(&answer.body) else {
            return Err(refused(MINT, id.clone()));
        };
        let (permissions, repository) = if cycle {
            let read = answered(&body, repo).ok_or_else(|| refused(MINT, id.clone()))?;
            (read.permissions, read.repository)
        } else {
            (serde_json::Map::new(), Repository::default())
        };
        Ok(Minted {
            token,
            until,
            supplier_request_id: id,
            permissions,
            repository,
        })
    }

    /// Keeps what the code host said of `repo` at `source`, None where it
    /// said neither.
    fn see(&self, repo: &str, private: Option<bool>, source: &'static str) {
        let mut seen = self.seen.lock().unwrap();
        match private {
            Some(private) => seen.insert(repo.to_lowercase(), (private, source, Instant::now())),
            None => seen.remove(&repo.to_lowercase()),
        };
    }

    /// What [`Minter::see`] kept of `repo`, where at `now` it is not older
    /// than [`SEEN_FOR`].
    fn seen_at(&self, repo: &str, now: Instant) -> Option<(bool, &'static str)> {
        let seen = self.seen.lock().unwrap().get(&repo.to_lowercase()).copied();
        let seen = seen.filter(|(.., at)| now.saturating_duration_since(*at) < SEEN_FOR);
        seen.map(|(private, source, _)| (private, source))
    }

    /// Whether `repo` is private, as the code host said within
    /// [`SEEN_FOR`]: in its answer to a mint, or asked with the token `lent`.
    /// That token is of one repository, so another that is private is not
    /// shown to it. With where it was said; None where it is not.
    async fn private(
        &self,
        supplier: &Supplier,
        repo: &str,
        lent: &Lent,
        deadline: DateTime<Utc>,
    ) -> Option<(bool, &'static str)> {
        let seen = self.seen_at(repo, Instant::now());
        if seen.is_some() {
            return seen;
        }
        let path = app::repository_path(repo).ok()?;
        let request = ask(Method::GET, &path, Some(&lent.credential), None, MINT).ok()?;
        let asked = forward::own(supplier, &self.api, request);
        let found = forward::bounded(deadline, Utc::now(), asked).await.ok()?;
        if !found.identity || found.status != StatusCode::OK {
            return None;
        }
        let private = strict_object(&found.body)?.get("private")?.as_bool()?;
        self.see(repo, Some(private), public_text::ASKED);
        Some((private, public_text::ASKED))
    }

    /// Whether the chat's text stays off `repo`: it is public, or the code
    /// host does not say, and another project, backlog or component of the
    /// workshop is private, or the code host does not say, or the settings do
    /// not name them all. The answer is then the components whose marks still
    /// go. None where text goes, as it does with `[workshop] public_text`.
    /// With it comes where the visibility of `repo` was said.
    pub(crate) async fn shut(
        &self,
        supplier: &Supplier,
        repo: &str,
        lent: &Lent,
        deadline: DateTime<Utc>,
    ) -> (Option<Vec<String>>, &'static str) {
        let said = self.private(supplier, repo, lent, deadline).await;
        let source = said.map_or(public_text::UNKNOWN, |(_, source)| source);
        if said.is_some_and(|(private, _)| private) {
            return (None, source);
        }
        let Ok((repos, components, public_text)) = self.shown.chat() else {
            return (Some(Vec::new()), source);
        };
        if public_text {
            return (None, source);
        }
        for other in repos.iter().filter(|r| !r.eq_ignore_ascii_case(repo)) {
            let said = self.private(supplier, other, lent, deadline).await;
            if said.is_none_or(|(private, _)| private) {
                return (Some(components), source);
            }
        }
        (None, source)
    }

    /// The facts of the App question: GitHub's own record of the App, the
    /// bot account of its slug, and its installation of the row's
    /// repository, the record and the installation signed for as the mint
    /// signs, the bot account asked with no credential. The row's project settles before the App key signs
    /// anything: a row that holds no `owner/name` is refused with nothing
    /// asked, and no repository but the row's own is ever named or dialed.
    pub(crate) async fn app_facts(
        &self,
        supplier: &Supplier,
        factory: &str,
        repo: &str,
        deadline: DateTime<Utc>,
    ) -> Result<Facts, Refused> {
        if self.holder.app().is_none() {
            return Err(APP.into());
        }
        app::split_repo(repo).map_err(|_| Refused::from(ROW))?;
        let jwt = self
            .holder
            .app_jwt(epoch())
            .map_err(|_| Refused::from(APP))?;
        let jwt = bearer(&jwt).ok_or_else(|| Refused::from(APP))?;
        self.one_under_way(factory, deadline, self.app_ask(supplier, &jwt, repo))
            .await
    }

    /// The three look ups of the App question: the App's own record, for
    /// its slug, the bot account of that slug, for the App's id, then the
    /// installation of the row's repository, for its presence, its
    /// suspension and its grants. The two the App signs go as the mint
    /// signs, the token signed by the holder once for the call; the bot
    /// account is asked without any credential, as the site's own route
    /// answers it. The refusals stand apart as kinds: a `401` on either
    /// signed ask is the token sent away, `signin`; the rate spent is
    /// `spent` with its `until`, a `429` always and a `403` when it
    /// names a spent budget or a `Retry-After`; and what cannot be told
    /// fails closed as `app`, a `403` that names neither among it and
    /// every refusal of the unsigned bot ask with it, that ask carrying
    /// no credential to be sent away.
    async fn app_ask(
        &self,
        supplier: &Supplier,
        jwt: &HeaderValue,
        repo: &str,
    ) -> Result<Facts, Refused> {
        let found = forward::own(
            supplier,
            &self.api,
            ask(Method::GET, &app::app_path(), Some(jwt), None, APP)?,
        )
        .await?;
        let id = found.supplier_request_id.clone();
        if spent_said(&found) {
            return Err(refused_spent(id, &found));
        }
        if found.status == StatusCode::UNAUTHORIZED {
            return Err(refused(SIGNIN, id));
        }
        if !found.identity || !found.status.is_success() {
            return Err(refused(APP, id));
        }
        let Some(record) = strict_object(&found.body) else {
            return Err(refused(APP, id));
        };
        // The account is the App's own, named by its slug: the published
        // description makes the slug no required field, so an answer
        // without it is no account, refused here with the bot never asked.
        let Some(slug) = record
            .get("slug")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            return Err(refused(APP, id));
        };
        let bot = match self.held_bot(slug) {
            Some(bot) => bot,
            None => self.ask_bot(supplier, slug).await?,
        };
        let account_id = bot.to_string();
        let account_login = format!("{slug}[bot]");
        let path = app::installation_path(repo).map_err(|_| Refused::from(APP))?;
        let found = forward::own(
            supplier,
            &self.api,
            ask(Method::GET, &path, Some(jwt), None, APP)?,
        )
        .await?;
        let id = found.supplier_request_id.clone();
        if spent_said(&found) {
            return Err(refused_spent(id, &found));
        }
        if found.status == StatusCode::UNAUTHORIZED {
            return Err(refused(SIGNIN, id));
        }
        if found.status == StatusCode::NOT_FOUND {
            // The App stands, the repository holds no installation of it:
            // a state word, never a refusal, and nothing granted.
            return Ok(Facts {
                account_id,
                account_login,
                grants: JsonObject::new(),
                installed: false,
                suspended: false,
                supplier_request_id: id,
            });
        }
        if !found.identity || !found.status.is_success() {
            return Err(refused(APP, id));
        }
        if app::installation_answer(&found.body).is_err() {
            return Err(refused(APP, id));
        }
        let Some(body) = strict_object(&found.body) else {
            return Err(refused(APP, id));
        };
        // GitHub's field is `suspended_at`, null or a date-time. Null is
        // standing, a date-time is suspended, and a field that is missing
        // or of another shape tells neither state: it fails closed.
        let standing = match body.get("suspended_at") {
            Some(serde_json::Value::Null) => true,
            Some(serde_json::Value::String(at)) if queue::epoch_of(at).is_some() => {
                return Ok(Facts {
                    account_id,
                    account_login,
                    grants: JsonObject::new(),
                    installed: false,
                    suspended: true,
                    supplier_request_id: id,
                });
            }
            _ => false,
        };
        if !standing {
            return Err(refused(APP, id));
        }
        let Some(serde_json::Value::Object(permissions)) = body.get("permissions") else {
            return Err(refused(APP, id));
        };
        // Every permission the installation holds at a level GitHub names
        // is handed on, not a fixed few: the setup call names what the
        // answer leaves out. An unknown level drops its permission alone.
        let mut grants = JsonObject::new();
        for (name, level) in permissions {
            if let Some(word) = level.as_str().filter(|w| rank(w).is_some()) {
                grants.insert(name.clone(), serde_json::json!(word));
            }
        }
        Ok(Facts {
            account_id,
            account_login,
            grants,
            installed: true,
            suspended: false,
            supplier_request_id: id,
        })
    }

    /// The bot account of the App whose slug is `slug`, asked without any
    /// credential as the site's own route answers it: the login is the
    /// slug with `[bot]`, and only an account whose type is `Bot` names
    /// the App's own id. That id never changes, so it is held for the
    /// life of the process, keyed by slug: the ask goes once, and the
    /// site's small budget for asks without a credential is not spent by
    /// each setup.
    async fn ask_bot(&self, supplier: &Supplier, slug: &str) -> Result<u64, Refused> {
        let found = forward::own(
            supplier,
            &self.api,
            ask(Method::GET, &app::bot_path(slug), None, None, APP)?,
        )
        .await?;
        let id = found.supplier_request_id.clone();
        if spent_said(&found) {
            return Err(refused_spent(id, &found));
        }
        if !found.identity || !found.status.is_success() {
            return Err(refused(APP, id));
        }
        let Some(user) = strict_object(&found.body) else {
            return Err(refused(APP, id));
        };
        // An answer of another account type names no bot: the refusal
        // ends there, with the row never asked.
        if user.get("type").and_then(serde_json::Value::as_str) != Some("Bot") {
            return Err(refused(APP, id));
        }
        let Some(bot) = user.get("id").and_then(serde_json::Value::as_u64) else {
            return Err(refused(APP, id));
        };
        if let Ok(mut bots) = self.bots.lock() {
            bots.insert(slug.to_owned(), bot);
        }
        Ok(bot)
    }

    /// The bot id held for `slug`, when one stands: the ask then leaves
    /// nowhere.
    fn held_bot(&self, slug: &str) -> Option<u64> {
        self.bots.lock().ok()?.get(slug).copied()
    }
}

/// `work`, by `deadline` from now, as [`forward::bounded`] bounds it.
async fn bounded<T>(
    deadline: DateTime<Utc>,
    work: impl Future<Output = Result<T, Refused>>,
) -> Result<T, Refused> {
    let mut id = None;
    let mut spent = None;
    let held = async {
        let answer = work.await;
        match answer {
            Ok(v) => Ok(v),
            Err(r) => {
                id = r.supplier_request_id;
                spent = r.spent;
                Err(r.failure)
            }
        }
    };
    forward::bounded(deadline, Utc::now(), held)
        .await
        .map_err(|failure| Refused {
            failure,
            supplier_request_id: id,
            spent,
        })
}

/// `Bearer <token>` as a header value marked sensitive, or None for a
/// token no header can hold.
fn bearer(token: &str) -> Option<HeaderValue> {
    let mut v = HeaderValue::from_str(&format!("Bearer {token}")).ok()?;
    v.set_sensitive(true);
    Some(v)
}

/// One of the gateway's own requests to GitHub's API, as the App, or
/// with no credential at all when `jwt` is None: as the site's own route
/// answers for the bot account. A request that no header can hold is
/// refused as the caller's own kind fails, `mint` for the mints and
/// `app` for the App question.
fn ask(
    method: Method,
    path: &str,
    jwt: Option<&HeaderValue>,
    body: Option<String>,
    failure: Failure,
) -> Result<Request<Full<Bytes>>, Failure> {
    let json = body.is_some();
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|_| failure)?;
    let headers = request.headers_mut();
    if let Some(jwt) = jwt {
        headers.insert(AUTHORIZATION, jwt.clone());
    }
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/vnd.github+json"),
    );
    headers.insert(USER_AGENT, HeaderValue::from_static(PROGRAM));
    if json {
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    }
    Ok(request)
}

/// The rank of a level as GitHub writes it, `admin` above `write` above
/// `read`; None for a level it does not name.
fn rank(level: &str) -> Option<u8> {
    match level {
        "read" => Some(1),
        "write" => Some(2),
        "admin" => Some(3),
        _ => None,
    }
}

fn rank_of(level: Level) -> u8 {
    match level {
        Level::Read => 1,
        Level::Write => 2,
    }
}

/// A JSON object read whole, or None for an answer that is no object,
/// does not read, holds one of its keys twice, or holds more than the
/// object before its trailing bytes.
pub(crate) fn strict_object(answer: &[u8]) -> Option<JsonObject> {
    struct Strict(JsonObject);

    impl<'de> Deserialize<'de> for Strict {
        fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Strict, D::Error> {
            struct V;
            impl<'de> Visitor<'de> for V {
                type Value = Strict;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("one JSON object with each key once")
                }
                fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Strict, A::Error> {
                    let mut held = serde_json::Map::new();
                    while let Some((k, v)) = map.next_entry::<String, serde_json::Value>()? {
                        if held.insert(k.clone(), v).is_some() {
                            return Err(A::Error::custom("a key comes twice"));
                        }
                    }
                    Ok(Strict(held))
                }
            }
            d.deserialize_any(V)
        }
    }

    let mut de = serde_json::Deserializer::from_slice(answer);
    let Strict(held) = Strict::deserialize(&mut de).ok()?;
    de.end().ok()?;
    Some(held)
}

/// The token of GitHub's answer to the mint, read through the strict
/// object so an answer that names `token` or `expires_at` twice gives no
/// token.
fn read_token(answer: &[u8]) -> Result<(InstallationToken, u64), ()> {
    let body = strict_object(answer).ok_or(())?;
    let token = body
        .get("token")
        .and_then(serde_json::Value::as_str)
        .ok_or(())?;
    let expires_at = body.get("expires_at").and_then(serde_json::Value::as_str);
    let installation = app::installation_token(answer).map_err(|_| ())?;
    if installation.value != token {
        return Err(());
    }
    if installation.expires_at.as_deref() != expires_at {
        return Err(());
    }
    let until = installation.expires().map_err(|_| ())?;
    Ok((installation, until))
}

/// Whether the installation of `grant` (GitHub's answer to its look up,
/// read whole) grants each of `asked` at its level or above. An answer
/// with no grant grants nothing.
fn granted(grant: &JsonObject, asked: &[(&str, Level)]) -> bool {
    let Some(serde_json::Value::Object(p)) = grant.get("permissions") else {
        return false;
    };
    let held: HashMap<&str, u8> = p
        .iter()
        .filter_map(|(n, l)| Some((n.as_str(), rank(l.as_str()?)?)))
        .collect();
    asked
        .iter()
        .all(|(name, level)| held.get(*name).is_some_and(|h| *h >= rank_of(*level)))
}

/// Whether the token of `answer`, GitHub's answer to the mint read whole,
/// says it reaches no more than `asked` (beside the `metadata: read`
/// GitHub always adds) and no repository but `name`: its `permissions`,
/// its `repositories`, at least one, and a `repository_selection` of
/// `selected`. An answer that does not say all three is not narrow.
fn narrow(answer: &JsonObject, asked: &[(&str, Level)], name: &str) -> bool {
    let selected = answer
        .get("repository_selection")
        .and_then(serde_json::Value::as_str)
        == Some("selected");
    let permissions_ok = match answer.get("permissions") {
        Some(serde_json::Value::Object(p)) => p.iter().all(|(n, l)| {
            let Some(got) = l.as_str().and_then(rank) else {
                return false;
            };
            // The table's full list names `issues` at both levels: a
            // name answered at either of its asked levels is asked.
            let asked = asked
                .iter()
                .filter(|(a, _)| *a == n)
                .map(|(_, level)| rank_of(*level))
                .max()
                .unwrap_or(0);
            got <= asked || (n == "metadata" && got == 1)
        }),
        _ => false,
    };
    let repositories_ok = match answer.get("repositories") {
        Some(serde_json::Value::Array(r)) if !r.is_empty() => r.iter().all(|r| {
            r.get("name")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|n| n.eq_ignore_ascii_case(name))
        }),
        _ => false,
    };
    selected && permissions_ok && repositories_ok
}

/// The permissions and the one repository of GitHub's answer to a mint,
/// for the cycle's and the raw mint's answers, read after [`narrow`] has
/// said the answer narrow: the `permissions` object as GitHub wrote it
/// (its `metadata: read` among it, every level one GitHub names, `narrow`
/// having read each), and the `repositories` as exactly one entry, whose
/// `id` is a positive integer that fits `u64`, whose `name` and
/// `full_name` are strings, and whose `full_name` names `repo`
/// (`owner/name`) compared in any case, as [`narrow`] compares `name`.
/// GitHub's values go on as GitHub wrote them, never the factory's
/// spelling. None for an answer that gives anything else: two
/// repositories, none, one with no id, no name or no full name, an id of
/// zero or a shape it cannot name, or a full name of another owner. The
/// mint refuses such an answer as every other failure, with nothing
/// answered in its place; the `adapter` class never asks this.
fn answered(answer: &JsonObject, repo: &str) -> Option<Answered> {
    let serde_json::Value::Object(permissions) = answer.get("permissions")? else {
        return None;
    };
    let serde_json::Value::Array(repositories) = answer.get("repositories")? else {
        return None;
    };
    let [only] = repositories.as_slice() else {
        return None;
    };
    let id = only
        .get("id")
        .and_then(serde_json::Value::as_u64)
        .filter(|id| *id > 0)?;
    let name = only.get("name").and_then(serde_json::Value::as_str)?;
    let full_name = only.get("full_name").and_then(serde_json::Value::as_str)?;
    if !full_name.eq_ignore_ascii_case(repo) {
        return None;
    }
    Some(Answered {
        permissions: permissions.clone(),
        repository: Repository {
            id,
            name: name.to_owned(),
            full_name: full_name.to_owned(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(pairs: &[(&str, Level)]) -> Permissions {
        let text: Vec<String> = pairs
            .iter()
            .map(|(n, l)| format!("{n}:{}", l.word()))
            .collect();
        Permissions::parse(text.join(" ").as_bytes()).unwrap()
    }

    #[test]
    fn a_grant_covers_its_level_and_below_alone() {
        let answer =
            br#"{"id":7,"permissions":{"contents":"write","issues":"read","admin_x":"admin"}}"#;
        let grant = strict_object(answer).unwrap();
        assert!(granted(
            &grant,
            &[("contents", Level::Read), ("issues", Level::Read)]
        ));
        assert!(granted(&grant, &[("admin_x", Level::Write)]));
        assert!(!granted(&grant, &[("issues", Level::Write)]));
        assert!(!granted(&grant, &[("checks", Level::Read)]));
        assert!(strict_object(br#"{"id":7}"#).is_some());
        assert!(
            !granted(
                &strict_object(br#"{"id":7}"#).unwrap(),
                &[("issues", Level::Read)]
            ),
            "no grant answers no ask"
        );
        assert!(strict_object(b"not json").is_none());
    }

    #[test]
    fn a_token_answered_wider_than_asked_is_not_narrow() {
        let set: &[(&str, Level)] = &[("issues", Level::Read)];
        let ok = br#"{"token":"t","permissions":{"issues":"read","metadata":"read"},"repository_selection":"selected","repositories":[{"name":"Web"}]}"#;
        assert!(narrow(&strict_object(ok).unwrap(), set, "web"));
        for wide in [
            // An answer that does not say it is narrow is not.
            br#"{"token":"t"}"#.as_slice(),
            br#"{"permissions":{"issues":"read"},"repository_selection":"selected"}"#,
            br#"{"permissions":{"issues":"read"},"repository_selection":"selected","repositories":[]}"#,
            br#"{"repository_selection":"selected","repositories":[{"name":"web"}]}"#,
            br#"{"permissions":{"issues":"read"},"repositories":[{"name":"web"}]}"#,
            br#"{"permissions":{"issues":"read"},"repository_selection":"all","repositories":[{"name":"web"}]}"#,
            br#"{"permissions":{"issues":"write"}}"#,
            br#"{"permissions":{"issues":"read","contents":"read"}}"#,
            br#"{"permissions":{"metadata":"write"}}"#,
            br#"{"permissions":{"issues":"maybe"}}"#,
            br#"{"permissions":"all"}"#,
            br#"{"repositories":[{"name":"other"}]}"#,
            br#"{"repositories":[{"id":1}]}"#,
            br#"{"repositories":"all"}"#,
            b"[]",
        ] {
            assert!(
                !strict_object(wide).is_some_and(|a| narrow(&a, set, "web")),
                "{}",
                String::from_utf8_lossy(wide)
            );
        }
    }

    #[test]
    fn an_answer_with_a_key_twice_reads_as_no_answer() {
        assert!(
            strict_object(br#"{"token":"a","token":"b","expires_at":"x"}"#).is_none(),
            "a key once each, or nothing"
        );
        assert!(strict_object(br#"{"token":"a","expires_at":"x"}"#).is_some());
        assert!(
            strict_object(br#"{"token":"a"} {"tail":1}"#).is_none(),
            "one object whole"
        );
    }

    #[test]
    fn the_table_words_the_four_lists_alone() {
        // Each list, in its own order and in any other order.
        assert_eq!(scope_word(&asked(FULL.as_ref())), Some("full"));
        assert_eq!(scope_word(&asked(SESSION.as_ref())), Some("session"));
        assert_eq!(scope_word(&asked(READ.as_ref())), Some("read"));
        assert_eq!(scope_word(&asked(ADAPTER_READ.as_ref())), Some("read"));
        let mut turned: Vec<(&str, Level)> = FULL.to_vec();
        turned.reverse();
        assert_eq!(scope_word(&asked(&turned)), Some("full"), "in any order");
        // Anything else is none of the table's.
        assert_eq!(
            scope_word(&asked(&[
                ("contents", Level::Read),
                ("issues", Level::Read)
            ])),
            None
        );
        assert_eq!(
            scope_word(&asked(&[
                ("contents", Level::Read),
                ("pull_requests", Level::Read),
                ("issues", Level::Read),
                ("metadata", Level::Read),
            ])),
            None,
            "a list beside the four is refused, not narrowed"
        );
        assert_eq!(
            scope_word(&asked(&[
                ("contents", Level::Write),
                ("pull_requests", Level::Write),
                ("issues", Level::Write),
            ])),
            None,
            "a level above the list is another list"
        );
        assert_eq!(
            scope_word(&asked(&[("contents", Level::Read)])),
            None,
            "the files list is no bound: it is asked by its word alone"
        );
        assert_eq!(list_of("files"), Some(&FILES[..]));
        assert_eq!(
            scope_word(&asked(AGENT.as_ref())),
            None,
            "nor is the agent's list"
        );
        assert_eq!(list_of("agent"), Some(&AGENT[..]));
        assert_eq!(list_of("full"), Some(&FULL[..]));
        assert_eq!(list_of("session"), Some(&SESSION[..]));
        assert_eq!(list_of("contents"), None);
    }

    /// Each word of the table with its list, spelled whole: a word, a name or
    /// a level that changes here changes what a caller may do. The factory
    /// holds the lists of `cycle-lend` and `cycle-issues` in a test of its own.
    #[test]
    fn each_word_of_the_table_stands_for_this_list() {
        let table = SCOPES.map(|(word, list)| {
            let pairs: Vec<String> = list
                .iter()
                .map(|(name, level)| format!("{name}:{}", level.word()))
                .collect();
            (word, pairs.join(" "))
        });
        let want = [
            (
                "full",
                "contents:write issues:write pull_requests:write metadata:read actions:read checks:read statuses:read",
            ),
            ("session", "contents:write pull_requests:write issues:read"),
            ("read", "contents:read pull_requests:read issues:read"),
            ("read", "contents:read issues:read pull_requests:read"),
            (
                "agent",
                "contents:read issues:write pull_requests:read metadata:read actions:read checks:read statuses:read",
            ),
            ("files", "contents:read"),
            (
                "cycle-lend",
                "contents:write pull_requests:write issues:read actions:read checks:read statuses:read",
            ),
            ("cycle-issues", "issues:write metadata:read"),
        ];
        let table: Vec<(&str, &str)> = table.iter().map(|(w, l)| (*w, l.as_str())).collect();
        assert_eq!(table, want);
    }

    #[test]
    fn a_token_is_kept_by_its_whole_key_and_not_near_its_expiry() {
        let keep = Keep::default();
        let key = |factory: &str, asked: &str| Key {
            factory: factory.to_owned(),
            repo: "acme/web".to_owned(),
            asked: asked.to_owned(),
        };
        let now = 1_000_000;
        let value = bearer("kept-1").unwrap();
        keep.put(key("acme", "issues:read"), &value, now + 3600, now);
        assert!(keep.get(&key("acme", "issues:read"), now).is_some());
        assert!(keep.get(&key("beta", "issues:read"), now).is_none());
        assert!(keep.get(&key("acme", "issues:write"), now).is_none());
        assert!(
            keep.get(&key("acme", "session"), now).is_none(),
            "a scope word is its own keep"
        );
        // Within the margin before its expiry it serves nothing.
        assert!(keep.get(&key("acme", "issues:read"), now + 3000).is_none());
        // A token with too little left is never kept.
        keep.put(key("acme", "session"), &value, now + KEPT_LEFT, now);
        assert!(keep.get(&key("acme", "session"), now).is_none());
    }

    /// A `401` forgets the token it answers: an older one's, which comes
    /// late, leaves the successor, and within [`FORGET_EVERY`] of one
    /// forgotten the next one stays.
    #[test]
    fn a_kept_token_is_forgotten_by_its_own_401_and_once_a_minute() {
        let keep = Keep::default();
        let key = |factory: &str| Key {
            factory: factory.to_owned(),
            repo: "acme/web".to_owned(),
            asked: "read".to_owned(),
        };
        let tokens = ["kept-1", "kept-2", "kept-3"].map(|t| bearer(t).unwrap());
        let [first, second, third] = &tokens;
        let (now, then) = (1_000_000, Instant::now());
        let put = |factory: &str, t: &HeaderValue| keep.put(key(factory), t, now + 3600, now);
        put("acme", first);
        put("beta", first);
        keep.forget(&key("acme"), first, then);
        assert!(keep.get(&key("acme"), now).is_none());
        assert!(keep.get(&key("beta"), now).is_some(), "another factory's");
        // Its late twin, long after: the successor is not its to drop.
        put("acme", second);
        keep.forget(&key("acme"), first, then + 2 * FORGET_EVERY);
        assert_eq!(keep.get(&key("acme"), now).as_ref(), Some(second));
        // Turned away within the minute it stays, and after it goes.
        let within = then + FORGET_EVERY - Duration::from_millis(1);
        keep.forget(&key("acme"), second, within);
        assert_eq!(keep.get(&key("acme"), now).as_ref(), Some(second));
        keep.forget(&key("acme"), second, then + FORGET_EVERY);
        assert!(keep.get(&key("acme"), now).is_none());
        // The minute of one factory is not another's.
        put("acme", third);
        keep.forget(&key("beta"), first, then + FORGET_EVERY);
        assert!(keep.get(&key("beta"), now).is_none());
        assert_eq!(keep.get(&key("acme"), now).as_ref(), Some(third));
    }

    #[test]
    fn the_files_word_is_the_settings_rows_alone() {
        let bound = |row: bool, repo: &str| Bound {
            factory: "law".to_owned(),
            repo: repo.to_owned(),
            origins: None,
            own_app: false,
            row,
            workshop: false,
        };
        let named = |name: Option<&str>| {
            Minter::new(Arc::new(Holder::new(None, None)), "api.test")
                .with_settings(name.map(str::to_owned), Shown::of(None))
        };
        let minter = named(Some("Acme/Settings"));
        for (row, repo, may) in [
            (true, "acme/settings", true),
            (true, "acme/web", false),
            (true, "other/settings", false),
            (true, "acme/settings-two", false),
            (false, "acme/settings", false),
            (false, "acme/web", false),
        ] {
            let bound = bound(row, repo);
            assert_eq!(minter.may_raw(&bound, "files"), may, "{bound:?}");
            assert!(minter.may_raw(&bound, "read"), "{bound:?}");
            assert_eq!(minter.may_raw(&bound, "session"), !row, "{bound:?}");
            // A row whose key is kept in the workshop is given the files
            // reads of the settings repository, and no other word.
            let kept = Bound {
                workshop: true,
                ..bound.clone()
            };
            assert_eq!(minter.may_raw(&kept, "files"), may, "{kept:?}");
            if row {
                for word in ["session", "read"] {
                    assert!(!minter.may_raw(&kept, word), "{word}: {kept:?}");
                }
            }
            for word in ["full", "agent", "Files", "file", ""] {
                assert!(!minter.may_raw(&bound, word), "{word}: {bound:?}");
            }
        }
        let nameless = named(None);
        assert!(!nameless.may_raw(&bound(true, "acme/settings"), "files"));
        assert!(!nameless.may_raw(&bound(true, ""), "files"));
    }

    /// The files reads of a repository whose files the settings have the host
    /// read are the host's row's of it: no factory's, though it works there, no
    /// row's of the workshop, and no row's of another repository.
    #[test]
    fn the_files_word_is_also_the_hosts_rows_of_what_the_settings_have_it_read() {
        let minter = Minter::new(Arc::new(Holder::new(None, None)), "api.test").with_settings(
            Some("acme/settings".to_owned()),
            Shown::fixed(&["acme/web"], &["Acme/Skills", "acme/web"]),
        );
        for (repo, named) in [
            ("acme/skills", true),
            ("acme/web", true),
            ("acme/skills-two", false),
            ("other/skills", false),
            ("", false),
        ] {
            for (row, workshop) in [(true, false), (true, true), (false, false)] {
                let bound = Bound {
                    factory: "law".to_owned(),
                    repo: repo.to_owned(),
                    origins: None,
                    own_app: false,
                    row,
                    workshop,
                };
                let may = named && row && !workshop;
                assert_eq!(minter.may_raw(&bound, "files"), may, "{bound:?}");
                for word in ["session", "full", "agent"] {
                    assert!(!row || !minter.may_raw(&bound, word), "{word}: {bound:?}");
                }
            }
        }
    }

    /// A row of the workshop of a repository that a factory of the workshop
    /// names for the chat's verbs, and that is no project, is held to the
    /// agent's word and the reads. The settings repository's row stays held to
    /// the files reads though a factory names it, a repository nothing names
    /// is held as the settings repository's, and a row of the host is held to
    /// neither.
    #[test]
    fn a_row_of_what_the_millwright_names_is_held_to_the_verbs_words() {
        for (repo, agent, files) in [
            ("acme/backlog", true, false),
            ("Acme/Backlog", true, false),
            ("acme/web", false, false),
            ("acme/settings", false, true),
            ("acme/other", false, true),
        ] {
            // The host works on each, so only the workshop's rows are held.
            let shown = Shown::fixed(&["acme/web"], &[])
                .with_named(&["acme/backlog", "acme/settings", "acme/web"])
                .with_works(Some(repo));
            let minter = Minter::new(Arc::new(Holder::new(None, None)), "api.test")
                .with_settings(Some("Acme/Settings".to_owned()), shown);
            for workshop in [true, false] {
                let bound = Bound {
                    factory: "law".to_owned(),
                    repo: repo.to_owned(),
                    origins: None,
                    own_app: false,
                    row: true,
                    workshop,
                };
                let held = match (agent && workshop, files && workshop) {
                    (true, _) => RowScope::Agent,
                    (_, true) => RowScope::Files,
                    _ => RowScope::Open,
                };
                assert_eq!(minter.held(&bound), held, "{bound:?}");
            }
        }
    }

    /// The host's row of a repository that is a plugin's alone, or nobody's
    /// any more, is held to the files reads. The settings repository's is not,
    /// nor is one the host works on, nor a factory's certificate. Where
    /// nothing says what the host works on, each other row is held.
    #[test]
    fn a_row_of_the_host_is_held_to_the_files_where_nothing_works_there() {
        for (works, repo, row, files) in [
            (Some("acme/web"), "acme/notes", true, true),
            (Some("acme/web"), "Acme/Web", true, false),
            (Some("acme/web"), "acme/settings", true, false),
            (Some("acme/web"), "acme/notes", false, false),
            (None, "acme/notes", true, true),
            (None, "Acme/Web", true, true),
            (None, "acme/settings", true, false),
            (None, "acme/notes", false, false),
        ] {
            let shown = Shown::fixed(&[], &["acme/notes"]).with_works(works);
            let minter = Minter::new(Arc::new(Holder::new(None, None)), "api.test")
                .with_settings(Some("Acme/Settings".to_owned()), shown);
            let bound = Bound {
                factory: "law".to_owned(),
                repo: repo.to_owned(),
                origins: None,
                own_app: false,
                row,
                workshop: false,
            };
            let held = minter.held(&bound) == RowScope::Files;
            assert_eq!(held, files, "{works:?} {bound:?}");
            // The code of a plugin goes to the host's row, never to a
            // factory, though its own repository be the plugin's.
            let may = row && repo != "Acme/Web";
            assert_eq!(minter.may_raw(&bound, "files"), may, "{bound:?}");
        }
    }

    /// A row of the workshop that is of none of the projects the settings
    /// show is held as the settings repository's.
    #[test]
    fn a_row_of_the_workshop_is_held_unless_it_is_known_to_be_a_projects() {
        let held = |named: Option<&str>, workshop: bool, repo: &str| {
            let shown = Shown::fixed(&["acme/web", "acme/settings"], &[]).with_works(Some(repo));
            let minter = Minter::new(Arc::new(Holder::new(None, None)), "api.test")
                .with_settings(named.map(str::to_owned), shown);
            let bound = Bound {
                factory: "law".to_owned(),
                repo: repo.to_owned(),
                origins: None,
                own_app: false,
                row: true,
                workshop,
            };
            minter.held(&bound) == RowScope::Files
        };
        let named = Some("Acme/Settings");
        for (named, repo, alone) in [
            (named, "acme/web", false),
            (named, "Acme/Web", false),
            // Held though a factory works on it too.
            (named, "acme/settings", true),
            // The checkout's origin moved after the gateway started.
            (named, "acme/settings-two", true),
            (None, "acme/web", true),
            (None, "acme/settings", true),
        ] {
            assert_eq!(held(named, true, repo), alone, "{named:?}: {repo}");
            assert!(!held(named, false, repo), "a row of the host: {repo}");
        }
    }

    #[test]
    fn a_raw_scope_comes_once_a_minute() {
        let holder = Arc::new(Holder::new(None, None));
        let minter = Minter::new(holder, "api.test");
        assert!(
            minter.raw_allowed("acme-web", "session"),
            "the first of the minute goes"
        );
        assert!(
            !minter.raw_allowed("acme-web", "session"),
            "the second waits out the minute"
        );
        assert!(
            minter.raw_allowed("acme-web", "read"),
            "a scope of its own minute"
        );
        assert!(
            minter.raw_allowed("beta-web", "session"),
            "a factory of its own minute"
        );
    }

    #[test]
    fn the_raw_mints_held_are_the_last_minutes_alone() {
        let minter = Minter::new(Arc::new(Holder::new(None, None)), "api.test");
        let over = Instant::now()
            .checked_sub(RAW_EVERY)
            .expect("a clock older than a minute");
        for n in 0..100 {
            let key = (format!("gone-{n}"), "read".to_owned());
            minter.raw.lock().unwrap().insert(key, over);
        }
        assert!(minter.raw_allowed("acme-web", "read"));
        assert_eq!(
            minter.raw.lock().unwrap().len(),
            1,
            "a minute that is over is dropped with the next mint, whoever asks"
        );
    }

    /// What was said of a repository holds for [`SEEN_FOR`] and no longer,
    /// and what is said later takes its place.
    #[test]
    fn a_visibility_ends_with_its_time() {
        let minter = Minter::new(Arc::new(Holder::new(None, None)), "api.test");
        let before = Instant::now();
        minter.see("Acme/Web", Some(true), public_text::MINT);
        let after = Instant::now();
        let kept = Some((true, public_text::MINT));
        let minute = Duration::from_secs(60);
        assert_eq!(minter.seen_at("acme/web", before + SEEN_FOR - minute), kept);
        assert_eq!(minter.seen_at("acme/web", after + SEEN_FOR), None);
        minter.see("acme/web", Some(false), public_text::ASKED);
        let now = minter.seen_at("acme/web", Instant::now());
        assert_eq!(now, Some((false, public_text::ASKED)));
        minter.see("acme/web", None, public_text::MINT);
        assert_eq!(minter.seen_at("acme/web", Instant::now()), None);
    }

    #[test]
    fn a_minted_token_prints_nothing() {
        let value = bearer("secret-token").unwrap();
        assert!(value.is_sensitive());
        assert!(!format!("{value:?}").contains("secret-token"));
    }
}
