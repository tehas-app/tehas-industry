//! The last trusted hop, as one piece of code for both roads: the
//! gateway where there is one, the adapter host where there is none.
//! Four steps at that hop, on one row at a time: [`Exact::render`]
//! fills the row's path and body from the call's values and what the
//! call has taken, [`Exact::take`] reads a 2xx answer with the ports'
//! strict reader, proves it, adds it to the call's [`Taken`] and gives
//! the component what it may see. Only a 2xx answer takes anything;
//! any other status is shown by `show` alone and takes nothing.
//!
//! Nothing here reaches the component that was not shown, and nothing
//! the component said is trusted as a credential: the token is proved
//! against the list that was **sent**, the project against the call's
//! own, the grant against this call's answer about our repository's
//! installation, never the component's `app` and never a kept one. The
//! `Debug` of every type here prints names alone, secrets are the
//! ports' [`Secret`], and no returned text ever holds a value.
//!
//! To the caller an [`Unproved`] answer is `Unread(Inconsistent)`; to
//! the component it is `refused-after-send(secret)`. The mapping is the
//! gate's, not this module's.

use super::{is_client_value, level_rank, Exact, Member, Reach, StandingLevel};
use crate::json::{self, Number, Word};
use crate::{Scope, Secret};
use std::collections::BTreeMap;
use std::fmt;

/// The long-lived value of the App's client, as its holder gives it:
/// the id in the clear, the secret a [`Secret`]. The plugin never holds
/// either; the hop fills them into the row's body.
#[derive(Clone)]
pub struct Client {
    /// The client's id.
    pub id: String,
    /// The client's secret.
    pub secret: Secret,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Client { id, secret }")
    }
}

/// The values of one credential call, from its caller and its holder.
/// One call, one project, one connection: nothing here is kept between
/// two. `Debug` prints names alone.
pub struct Values {
    /// The call's project, `owner/name`: the only repository a token
    /// of this call may name, in any case.
    pub project: String,
    /// The scope asked, on a mint alone. Every scope but `full` is
    /// asked whole or refused; `full` is fitted to the grant (3.8).
    pub scope: Option<Scope>,
    /// The code, a sign-in's or a setup's, from the caller. Never the
    /// component's, and never in a record.
    pub code: Option<Secret>,
    /// The caller's own callback, checked by the caller before it dials.
    pub back: Option<String>,
    /// An account's name, for the row that reads one.
    pub name: Option<String>,
    /// The App's client, from the holder, for an exchange alone.
    pub client: Option<Client>,
}

impl fmt::Debug for Values {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Values { project, scope, code, back, name, client }")
    }
}

/// One value the call took out of an answer. `Debug` prints the shape
/// alone: a secret is a secret is a secret.
#[derive(Clone)]
pub enum Val {
    /// Text.
    Text(String),
    /// A positive whole number.
    Number(u64),
    /// A secret: a token, a key, the client's secret.
    Secret(Secret),
    /// Names to words: `granted`, `permissions`.
    Map(BTreeMap<String, String>),
}

impl fmt::Debug for Val {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Val::Text(_) => f.write_str("Text(..)"),
            Val::Number(_) => f.write_str("Number(..)"),
            Val::Secret(_) => f.write_str("Secret(..)"),
            Val::Map(_) => f.write_str("Map(..)"),
        }
    }
}

/// What one row's proof gave, told apart from the faults: whether the
/// row answered at all, and whether its equal held where the row held
/// one. The end of a call asks these three answers of a row and no
/// word of the answer itself: a name the row asked about is a group
/// where its equal held, not a group where the equal refused, and not
/// there at all where the row answered nothing (tehas-app/tehas-factory#5533).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowProof {
    /// Whether the row answered: a 2xx came back.
    pub answered: bool,
    /// Whether every equal member held. None where the row holds no
    /// equal at all, so a held equal is told from a row that never
    /// asked one.
    pub equal: Option<bool>,
}

/// What the call's answers gave so far, and which rows were sent. The
/// component holds no `Taken` and can make no value: only [`Exact::take`]
/// puts one here, from an answer the hop read itself, and the opening
/// of a credential call seeds the closed list of its own two words.
/// `Debug` prints names alone.
#[derive(Default)]
pub struct Taken {
    vals: BTreeMap<String, Val>,
    rows: Vec<String>,
    /// The rows whose request left the gate, by origin, method and
    /// template path: the gate marks a row as its request goes out, and
    /// refuses a second ask of it before a byte of the second leaves
    /// (tehas-app/tehas-factory#5533).
    lefts: Vec<String>,
    proofs: BTreeMap<String, RowProof>,
}

impl Taken {
    /// The text the call took under `name`.
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.vals.get(name) {
            Some(Val::Text(t)) => Some(t),
            _ => None,
        }
    }

    /// The number the call took under `name`, as text or number.
    pub fn number(&self, name: &str) -> Option<u64> {
        match self.vals.get(name) {
            Some(Val::Number(n)) => Some(*n),
            _ => None,
        }
    }

    /// The secret the call took under `name`, for the caller alone.
    pub fn secret(&self, name: &str) -> Option<&Secret> {
        match self.vals.get(name) {
            Some(Val::Secret(s)) => Some(s),
            _ => None,
        }
    }

    /// The map the call took under `name`: the grant, the permissions.
    pub fn map(&self, name: &str) -> Option<&BTreeMap<String, String>> {
        match self.vals.get(name) {
            Some(Val::Map(m)) => Some(m),
            _ => None,
        }
    }

    /// Whether the call took `name` at all.
    pub fn has(&self, name: &str) -> bool {
        self.vals.contains_key(name)
    }

    /// What the call's proof of the row `method` `path` gave: None
    /// where the call never walked that row.
    pub fn proof(&self, method: &str, path: &str) -> Option<RowProof> {
        self.proofs.get(&format!("{method} {path}")).copied()
    }

    /// Seed one word of the call itself into the taken table, at the
    /// opening of a credential call and nowhere else: the call's own
    /// code and callback stand taken from the first row, so a row of
    /// source taken fills from what the call brought (the opening seeds
    /// a closed list of two words alone, and the component still makes
    /// no value here — H18 and [`Exact::take`] keep that).
    pub fn seed(&mut self, name: &str, text: &str) {
        self.set(name, Val::Text(text.to_string()));
    }

    /// Mark the row sent, answering whether it was sent before (H18).
    fn sent(&mut self, row: &Exact) -> bool {
        let key = format!("{} {}", row.method, row.path);
        if self.rows.iter().any(|k| k == &key) {
            return true;
        }
        self.rows.push(key);
        false
    }

    /// The key a row leaves under: its place, its method and its
    /// template path, so two rows of one place stand apart by the words
    /// the reach laws let them differ in.
    fn left_key(row: &Exact) -> String {
        format!("{} {} {}", row.origin, row.method, row.path)
    }

    /// Whether a request of this row already left the gate: the gate
    /// asks this before it sends, and refuses the second ask of a row of
    /// the call, a read as well as a write, and a redirect onto it
    /// (tehas-app/tehas-factory#5533).
    pub fn row_left(&self, row: &Exact) -> bool {
        let key = Self::left_key(row);
        self.lefts.iter().any(|k| k == &key)
    }

    /// Mark the row gone out with its request. The mark stands with the
    /// leaving, not with the reading of the answer; the gate takes it
    /// back only where the wire says nothing left.
    pub fn mark_left(&mut self, row: &Exact) {
        let key = Self::left_key(row);
        if !self.lefts.iter().any(|k| k == &key) {
            self.lefts.push(key);
        }
    }

    /// Take the mark of leaving back for a row the wire says never left.
    pub fn unmark_left(&mut self, row: &Exact) {
        let key = Self::left_key(row);
        self.lefts.retain(|k| k != &key);
    }

    /// The bytes of every secret this call took: the words an answer
    /// shown to the component is checked against, beside the assertion,
    /// the client secret and the code of the call
    /// (tehas-app/tehas-factory#5533).
    pub fn secret_words(&self) -> Vec<Vec<u8>> {
        self.vals
            .values()
            .filter_map(|v| match v {
                Val::Secret(s) => Some(s.expose().as_bytes().to_vec()),
                _ => None,
            })
            .collect()
    }

    fn set(&mut self, name: &str, val: Val) {
        self.vals.insert(name.to_string(), val);
    }

    /// Whether the call may take `name` with this value at all: the
    /// word is free, or it already stands taken with exactly this
    /// value. One word taken twice in one call may stand as the very
    /// word it took, never as another one: the rows of a call agree or
    /// the call is refused, for a write over a taken word lets the
    /// later answer of a second row replace what the first proved
    /// (tehas-app/tehas-factory#5533).
    fn agrees(&self, name: &str, val: &Val) -> bool {
        match self.vals.get(name) {
            None => true,
            Some(Val::Text(have)) => matches!(val, Val::Text(want) if have == want),
            Some(Val::Number(have)) => matches!(val, Val::Number(want) if have == want),
            Some(Val::Secret(have)) => {
                matches!(val, Val::Secret(want) if have.expose() == want.expose())
            }
            Some(Val::Map(have)) => matches!(val, Val::Map(want) if have == want),
        }
    }
}

impl fmt::Debug for Taken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self.vals.keys().map(|k| k.as_str()).collect();
        write!(f, "Taken {names:?}")
    }
}

/// A row rendered for sending: the filled path, and the body the host
/// fills, or none. The path of a row whose path holds a code is held
/// by no record: a row of `credentials.*` is recorded by its template,
/// [`Exact::record`], never by this path. `Debug` prints names alone.
#[derive(Clone)]
pub struct Rendered {
    /// The path as it will go out.
    pub path: String,
    /// The body as it will go out, or none.
    pub body: Option<Vec<u8>>,
    /// The permissions list that went into the body with the scope
    /// marker, the very bytes the answer is proved against. Empty when
    /// the body carried no marker: a row that sent no list proves
    /// nothing wide.
    pub perms: Vec<(String, String)>,
}

impl fmt::Debug for Rendered {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Rendered { path, body, perms }")
    }
}

/// The answer to be proved and taken, in one context: the status it
/// came with, its bytes, and the permissions list that went out with
/// the body. [`Exact::take`] reads the three together, never apart.
pub struct Proof<'a> {
    /// The answer's status, as received.
    pub status: u16,
    /// The answer's bytes, as received.
    pub body: &'a [u8],
    /// The very list [`Exact::render`] put into the body:
    /// [`Rendered::perms`] of the render that sent this row, never a
    /// list recomputed from the tables. Empty when the body carried no
    /// list: a row that sent no list proves nothing wide.
    pub sent: &'a [(String, String)],
}

impl<'a> Proof<'a> {
    /// The proof of an answer of `status` and `body` to the row that
    /// sent `rendered`: the context carries that render's own list.
    pub fn of(rendered: &'a Rendered, status: u16, body: &'a [u8]) -> Self {
        Self {
            status,
            body,
            sent: &rendered.perms,
        }
    }
}

/// An answer the hop would not take, named by what failed. The words
/// are the host's, never the answer's: no variant's text holds a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unproved {
    /// The answer is not the shape the row reads.
    Shape,
    /// The answer names another project, or not one alone.
    Project,
    /// The answer is wider than the list that was sent.
    Wider,
    /// The answer's end is past, or more than a day ahead, or its
    /// count of seconds is zero or more than a day ahead.
    Expired,
    /// A secret of the answer is not a secret's shape.
    Secret,
    /// The code host refused the call at its own edge: a 200 that
    /// answers an `error` word where the row's token should stand is
    /// the site saying no to the sign-in, not an answer the row cannot
    /// read. The call ends as a refusal, never as an unread (tehas-app/tehas-factory#5533).
    Refused,
}

/// The scope as the entry words it, or None for one this copy does not
/// know: a scope with no word, and no row, is refused.
fn scope_word(scope: Scope) -> Option<&'static str> {
    match scope {
        Scope::Full => Some("full"),
        Scope::Cycle => Some("cycle"),
        // The mint of this scope is the lend of the host's supervisor:
        // the cycle's permissions with the reads of actions, checks and
        // statuses, for the calls the host makes for a container. No
        // product lets a cycle merge, so the port's word stands free for
        // it, and the row it takes is named for the lend. The merge stays
        // refused where it is asked, by who asks. A merge that is ever
        // served takes the row `cycle-merge` and a word of its own.
        Scope::CycleMerge => Some("cycle-lend"),
        Scope::Session => Some("session"),
        Scope::Read => Some("read"),
        Scope::Files => Some("files"),
        Scope::Agent => Some("agent"),
        Scope::Unknown => None,
    }
}

/// A token's text: not empty, and every byte printable ASCII beside
/// it, so no space, no CR, no LF and no non-ASCII byte crosses.
fn is_token(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

/// A key's text: one of ours opens as a private key and closes as the
/// same, and none is held past sixteen kibibytes. A certificate, a
/// public key or a stray BEGIN word is no key: only the private labels
/// stand, each with its own closing marker.
fn is_key(text: &str) -> bool {
    const LABELS: [&str; 5] = [
        "PRIVATE KEY",
        "RSA PRIVATE KEY",
        "EC PRIVATE KEY",
        "DSA PRIVATE KEY",
        "ENCRYPTED PRIVATE KEY",
    ];
    text.len() < 16 * 1024
        && LABELS.iter().any(|label| {
            text.starts_with(&format!("-----BEGIN {label}-----\n"))
                && text.trim_end().ends_with(&format!("-----END {label}-----"))
        })
}

/// The seconds of a `YYYY-MM-DDTHH:MM:SSZ`, its parts read as the
/// calendar takes them; None for any other text.
fn expiry(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 20 {
        return None;
    }
    let shape = b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'Z';
    let digits = (0..19)
        .filter(|i| !matches!(i, 4 | 7 | 10 | 13 | 16))
        .all(|i| b[i].is_ascii_digit());
    if !shape || !digits {
        return None;
    }
    let part = |a: usize, z: usize| text[a..z].parse::<u32>().ok();
    let (year, month, day, hour, minute, second) = (
        part(0, 4)?,
        part(5, 7)?,
        part(8, 10)?,
        part(11, 13)?,
        part(14, 16)?,
        part(17, 19)?,
    );
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if (1..=days).contains(&day) && hour < 24 && minute < 60 && second < 60 {
        Some(
            days_from_civil(year, month, day) * 86400 + (hour * 3600 + minute * 60 + second) as i64,
        )
    } else {
        None
    }
}

/// Days since the epoch of a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: u32, month: u32, day: u32) -> i64 {
    let year = if month <= 2 {
        year as i64 - 1
    } else {
        year as i64
    };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = (year - era * 400) as u32;
    let month_of_era = (month + 9) % 12;
    let day_of_year = (153 * month_of_era + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era as i64 - 719468
}

/// Most names in a `granted`, and the longest shown scalar.
const GRANTED_MAX: usize = 64;
const SHOWN_MAX: usize = 200;
/// A year of seconds: the farthest a row's count of seconds may carry
/// a token's end from the hour it was taken.
const DAY_SECONDS: u64 = 86_400;

impl Exact {
    /// The row's name for the record: `METHOD path`, the template, never
    /// the filled path. A row of `credentials.*` is recorded by this
    /// alone, in the host and in the gateway, so a setup code that rode
    /// a path lands in no record (3.6).
    pub fn record(&self) -> String {
        format!("{} {}", self.method, self.path)
    }

    /// Whether this is one of the credential rows (H15): the gate uses
    /// the row's own class, and records by the template, for these.
    pub fn is_credential(&self) -> bool {
        super::is_credential_row(self)
    }

    /// Whether this is one of the rows of the standing read (DS7 3.4,
    /// H15's one exception): the gate holds such a row by the row itself
    /// at the entry opening, as it holds the credential rows, for the
    /// host reads their answers by them alone.
    pub fn is_standing(&self) -> bool {
        super::is_standing_row(self)
    }

    /// Render the row for sending: fill the path's segments and the
    /// body's markers from the call's values and what the call has
    /// taken. For the scope `full` alone the permission list is fitted
    /// to the grant this call read (3.8), so an App that was given less
    /// still mints; every other scope is asked whole. A body of a token
    /// row always names the repository: there is no empty mint body.
    /// A refusal is one of the host's words, never a value's.
    pub fn render(&self, reach: &Reach, v: &Values, t: &Taken) -> Result<Rendered, String> {
        let _ = reach;
        let mut path = String::new();
        for seg in super::segments(&self.path) {
            path.push('/');
            match seg.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                Some(name) => path.push_str(&self.fill(name, v, t, true)?),
                None => path.push_str(seg),
            }
        }
        let mut sent: Vec<(String, String)> = Vec::new();
        let name = v
            .project
            .split_once('/')
            .filter(|(owner, name)| !owner.is_empty() && !name.is_empty())
            .map(|(_, name)| name);
        let mut named = false;
        let body = match &self.body {
            None => None,
            Some(shape) => {
                let word = self.fill_body(shape, v, t, &mut sent)?;
                let bytes = json::write(&word);
                named = names_a_repository(&word, name);
                Some(bytes)
            }
        };
        // The last thing before a wide token: the mint names the call's
        // own repository through a list of one. A row of grants that
        // takes a token without naming one would mint it over every
        // repository the installation holds, and a body of none names
        // none at all.
        if self.grants.is_some() && self.takes_token() && !named {
            return Err("a mint would name no repository".to_string());
        }
        Ok(Rendered {
            path,
            body,
            perms: sent,
        })
    }

    /// Read a 2xx answer, prove it, add it to `t`, and give what the
    /// component may see. Any other status is shown by `show` alone and
    /// takes nothing. A row sent before takes nothing again (H18). The
    /// permissions an answer carries are proved against the list the
    /// [`Proof`] carries, the very list [`Exact::render`] put into the
    /// body: build the context from the [`Rendered`] of the render that
    /// sent this row, never a list recomputed from the tables. A row
    /// that sent no list proves no permission beyond the entry's beside.
    pub fn take(
        &self,
        reach: &Reach,
        v: &Values,
        t: &mut Taken,
        now: i64,
        proof: &Proof<'_>,
    ) -> Result<Vec<u8>, Unproved> {
        let _ = reach;
        let answer = json::read(proof.body).ok_or(Unproved::Shape)?;
        if !no_name_twice(&answer) {
            return Err(Unproved::Shape);
        }
        if t.sent(self) {
            return Err(Unproved::Shape);
        }
        let shown = |answer: &Word| self.shown(answer, proof.body);
        // The row's proof is recorded whole for the call's reader: it
        // tells an answer that came, one that did not, and an equal
        // that held from the faults below, so the end of a call can
        // ask whether the row's equal held and read false where it
        // refused, not there where the row answered nothing, and
        // unread for every other fault (tehas-app/tehas-factory#5533).
        let record = |t: &mut Taken, answered: bool, equal: Option<bool>| {
            t.proofs.insert(
                format!("{} {}", self.method, self.path),
                RowProof { answered, equal },
            );
        };
        if !(200..=299).contains(&proof.status) {
            record(t, false, None);
            return Ok(shown(&answer));
        }
        let Some(answer_def) = &self.answer else {
            // A row with nothing to take shows its answer whole, a
            // list or an object alike: what the row reads of the
            // answer is nothing, so no shape is asked of it. The
            // shipped row of the installed list stands here, answered
            // by a list as its code host answers it
            // (tehas-app/tehas-factory#5533).
            record(t, true, None);
            return Ok(shown(&answer));
        };
        // Only a row that takes words asks its answer for an object:
        // the walk of its words below reads members, and a list names
        // none of them.
        let entries = match &answer {
            Word::Object(entries) => entries,
            _ => return Err(Unproved::Shape),
        };
        let mut held = true;
        for (member, want) in &answer_def.equal {
            match entries.iter().find(|(k, _)| k == member) {
                Some((_, Word::Text(have))) if have == want => {}
                _ => {
                    held = false;
                    break;
                }
            }
        }
        record(t, true, (!answer_def.equal.is_empty()).then_some(held));
        if !held {
            // An equal that refused takes the answer whole: the row
            // answered, but not with the answer its row proves, so
            // nothing is taken and the answer is refused as a fault of
            // the proof, the way the fence of the minting row refuses
            // a token that might ride every project. The proof stands
            // recorded: the call's reader tells the equal that refused
            // from the answers that never came and the faults that
            // never recorded one (tehas-app/tehas-factory#5533).
            return Err(Unproved::Shape);
        }
        // Whether the token the row takes is simply not in the answer:
        // read of the row as a whole, before the walk of the several
        // words runs, since the closed list of a row reaches its words
        // in the order of its names and the token need not be the first
        // that falls (tehas-app/tehas-factory#5533).
        let no_token = answer_def
            .take
            .get("token")
            .is_some_and(|path| walk(entries, path).is_err());
        let mut got: Vec<(String, Val)> = Vec::new();
        for (word, path) in &answer_def.take {
            let value = match walk(entries, path) {
                Ok(value) => value,
                Err(why) => {
                    // The code host's own refusal of a sign-in: a 200
                    // of the exchange that answers an `error` word and
                    // no token is the site saying no to the code, not
                    // an answer the row cannot read. It ends the call
                    // as a refusal, the way the design has a refused
                    // code end (tehas-app/tehas-factory#5533).
                    if no_token
                        && entries
                            .iter()
                            .any(|(k, v)| k == "error" && matches!(v, Word::Text(_)))
                    {
                        return Err(Unproved::Refused);
                    }
                    return Err(why);
                }
            };
            let val = self.prove(word, value, v, proof.sent, now)?;
            got.push((word.clone(), val));
        }
        // The row takes nothing yet that the call has not agreed to:
        // a word the call already took must stand taken with this very
        // value, or the row contradicts the call and takes nothing at
        // all. Nothing is written before the whole row is agreed, so a
        // refusal leaves the table as the earlier rows proved it
        // (tehas-app/tehas-factory#5533).
        for (word, val) in &got {
            if !t.agrees(word, val) {
                return Err(Unproved::Shape);
            }
        }
        for (word, val) in got {
            t.set(&word, val);
        }
        Ok(shown(&answer))
    }

    /// The bytes the component may see: for a row that takes a secret,
    /// a new object of the shown members alone, scalars of at most 200
    /// bytes and a longer one left out; another row shows its answer
    /// whole.
    fn shown(&self, answer: &Word, raw: &[u8]) -> Vec<u8> {
        let Some(show) = self.answer.as_ref().and_then(|a| a.show.as_ref()) else {
            return raw.to_vec();
        };
        let Word::Object(entries) = answer else {
            return json::write(&Word::Object(Vec::new()));
        };
        let mut members: Vec<(String, Word)> = Vec::new();
        for name in show {
            if let Some((_, value)) = entries.iter().find(|(k, _)| k == name) {
                if is_shown_scalar(value) {
                    members.push((name.clone(), value.clone()));
                }
            }
        }
        json::write(&Word::Object(members))
    }

    /// The standing this row's answer gave: the word taken under
    /// `level`, turned by this row's closed table alone (DS7 3.4). A
    /// row that holds no table turns nothing; a call whose row answered
    /// nothing, or held no level word, took nothing and reads none. The
    /// word `none` is none, and a word the table does not name is a
    /// role of the project's own: it reads at the most, never admin,
    /// write, maintain or triage. The reading rides this call's own
    /// taken values, so no level of a former call can stand where a
    /// silence is, and no claim beside the level decides what an
    /// account may do.
    pub fn standing(&self, t: &Taken) -> StandingLevel {
        let Some(answer) = self.answer.as_ref().filter(|a| !a.standings.is_empty()) else {
            return StandingLevel::None;
        };
        match t.text("level") {
            Some("none") => StandingLevel::None,
            Some(word) => answer
                .standings
                .get(word)
                .copied()
                .unwrap_or(StandingLevel::Read),
            None => StandingLevel::None,
        }
    }

    /// Whether the account this row read is the one asked: the number
    /// this row takes under `account-id` equals `asked`. A row that
    /// takes no id answers for no account, and a call whose row did not
    /// answer proved none, never the last known one.
    pub fn account_is_the_asked(&self, t: &Taken, asked: u64) -> bool {
        self.answer
            .as_ref()
            .filter(|a| a.take.contains_key("account-id"))
            .is_some_and(|_| t.number("account-id") == Some(asked))
    }

    /// Whether the row takes a token: the row that mints.
    fn takes_token(&self) -> bool {
        self.answer
            .as_ref()
            .is_some_and(|a| a.take.contains_key("token"))
    }

    /// One variable's value for this row, from the call alone. The
    /// kind is taken at its word: a `code` is a code, a `link` an
    /// https address, a `client` a client value (3.2's defs).
    fn fill(
        &self,
        name: &str,
        v: &Values,
        t: &Taken,
        in_path: bool,
    ) -> Result<String, &'static str> {
        let var = self.vars.get(name).ok_or("no variable names this part")?;
        let raw = match var.source {
            super::Source::Instance => match name {
                "repo" => v.project.clone(),
                "owner" => v
                    .project
                    .split_once('/')
                    .filter(|(o, n)| !o.is_empty() && !n.is_empty())
                    .map(|(o, _)| o.to_string())
                    .ok_or("the call names no project of owner and name")?,
                "name" => v
                    .project
                    .split_once('/')
                    .filter(|(o, n)| !o.is_empty() && !n.is_empty())
                    .map(|(_, n)| n.to_string())
                    .ok_or("the call names no project of owner and name")?,
                _ => return Err("no instance word but the owner and the name"),
            },
            super::Source::Argument => match name {
                "code" => v
                    .code
                    .as_ref()
                    .map(|c| c.expose().to_string())
                    .ok_or("the call gave no code")?,
                "back" => v.back.clone().ok_or("the call gave no callback")?,
                // The account the call asks by: the standing read fills
                // this part from the host's own word, never from a word
                // of the component, and the figure is an account id
                // alone (DS7 3.4). The id is canonical decimal: a padded
                // one is refused here, before any request of the pair
                // goes out (tehas-app/tehas-factory#5243).
                "id" if var.ty == "bigid" => {
                    let id = v.name.clone().ok_or("the call gave no name")?;
                    if id.len() > 1 && id.starts_with('0') {
                        return Err("an account id is canonical decimal, not a padded one");
                    }
                    // Twenty digits overflow the figure the host holds
                    // and compares the answers by, and zero names no
                    // account: the host holds the id to a positive
                    // figure before the first request of the pair goes
                    // out (tehas-app/tehas-factory#5243).
                    if id.parse::<u64>().ok().is_none_or(|n| n == 0) {
                        return Err("an account id overflows the host, or names no account");
                    }
                    id
                }
                "group" => v.name.clone().ok_or("the call gave no name")?,
                _ => {
                    if var.ty == "scope" {
                        return Err("a scope becomes the object of permissions, never a string");
                    }
                    return Err("the call gave no argument for this part");
                }
            },
            super::Source::Taken => {
                // The bots variable reads the login the row before it
                // took: the pair asks the site for the App account by
                // its slug, and the same word under the bot literal
                // names the bots user (tehas-app/tehas-factory#5533).
                let word = if name == "bot" { "login" } else { name };
                match t.text(word) {
                    Some(x) => x.to_string(),
                    None => match t.number(word) {
                        Some(n) => n.to_string(),
                        None => return Err("the call has taken no value for this part"),
                    },
                }
            }
            super::Source::Holder => match v.client.as_ref() {
                None => return Err("the holder gave no client, and the row is not sent"),
                Some(c) if matches!(name, "client-id" | "client_id") => c.id.clone(),
                Some(c) if matches!(name, "client-secret" | "client_secret") => {
                    c.secret.expose().to_string()
                }
                Some(_) => return Err("the holder gives the client alone"),
            },
            super::Source::Intent | super::Source::Adapter => {
                return Err("the host fills no intent and no adapter's word here");
            }
        };
        // One rule, the same one the gateway's hold calls beside the
        // row: the nullable's mark off, the scope refused, the four
        // credential words by their own checks, every other kind by the
        // gate's list, which says false for a kind outside it
        // (tehas-app/tehas-factory#5533 and #5570). The caller's own
        // callback answers before that call: the one link on http (3.13).
        let holds = if name == "back" && var.ty.strip_suffix('?').unwrap_or(&var.ty) == "link" {
            super::pages::is_callback(&raw)
        } else {
            super::kind_holds_value(&var.ty, &raw)
        };
        if !holds {
            return Err("a filled value is not of the kind its row declared");
        }
        let part = match &var.after {
            Some(a) => format!("{raw}{a}"),
            None => raw,
        };
        if in_path && var.ty.strip_suffix('?').unwrap_or(&var.ty) == "label" {
            // The mark of a proposal goes encoded INSIDE ONE SEGMENT, in
            // the one spelling the reach takes. The old refusals of a
            // path part hold for the label too, the slash alone taken
            // out, over the whole part: a value or a literal of the row
            // behind it holding a question mark, a hash or a backslash
            // is refused here; a percent, a control byte or a dot folder
            // by the encoder.
            let bare = !part.contains(['?', '#', '\\']);
            return bare
                .then(|| super::label_segment(&part))
                .flatten()
                .ok_or("a label part holds a separator, a percent, a control or a dot folder");
        }
        if in_path
            && (part.contains(['/', '?', '#', '%', '\\'])
                || matches!(part.as_str(), "." | "..")
                || part.chars().any(char::is_control))
        {
            // A value that goes into a path holds no slash to make a
            // second part, no question mark or hash to end the path, no
            // percent to speak an encoded byte, no backslash to speak
            // another house's separator and no control character, the
            // literal behind it included; and the part is never exactly
            // the folder itself or the one above it, whatever its kind —
            // the widest kind takes the two dots as ordinary bytes, and
            // no row of the house puts a dot folder into a path. The
            // route check sees the very bytes that are sent, and nothing
            // is encoded on the way.
            return Err("a path part holds a separator, a percent, a dot folder or a control");
        }
        Ok(part)
    }

    /// Fill the body template: text that is one whole `{word}` becomes
    /// that variable's value, and one of kind `scope` the object of the
    /// scope's permissions; every other value goes as it came.
    fn fill_body(
        &self,
        shape: &super::Shape,
        v: &Values,
        t: &Taken,
        sent: &mut Vec<(String, String)>,
    ) -> Result<Word, String> {
        use super::Shape;
        match shape {
            Shape::Bool(b) => {
                if !b {
                    return Err("a body the host fills holds no untruth".to_string());
                }
                Ok(Word::Bool)
            }
            Shape::Number(n) => Ok(Word::Number(if *n > 0 {
                Number::Pos(*n)
            } else {
                Number::Other
            })),
            Shape::Text(t_) => {
                if t_.starts_with('{') && t_.ends_with('}') && t_.len() > 2 {
                    let name = &t_[1..t_.len() - 1];
                    let is_var = self.vars.contains_key(name);
                    if !is_var && !super::is_scope(t_) {
                        return Err("a body holds a brace it does not close".to_string());
                    }
                    // A variable of kind `scope`, or a marker the row
                    // declares no variable for, becomes the object of
                    // the asked scope's permissions (3.2's def).
                    let is_scope = if is_var {
                        self.vars[name].ty == "scope"
                    } else {
                        super::is_scope(t_)
                    };
                    if is_scope {
                        let (word, list) = self.scope_object(v, t)?;
                        sent.extend(list);
                        return Ok(word);
                    }
                    return Ok(Word::Text(self.fill(name, v, t, false)?));
                }
                Ok(Word::Text(t_.clone()))
            }
            Shape::List(list) => {
                let mut out = Vec::with_capacity(list.len());
                for x in list {
                    out.push(self.fill_body(x, v, t, sent)?);
                }
                Ok(Word::Array(out))
            }
            Shape::Map(map) => {
                let mut out = Vec::with_capacity(map.len());
                for (k, x) in map {
                    out.push((k.clone(), self.fill_body(x, v, t, sent)?));
                }
                Ok(Word::Object(out))
            }
        }
    }

    /// The object of the asked scope's permissions: for `full` alone
    /// fitted to the grant this call read, for every other scope whole.
    fn scope_object(&self, v: &Values, t: &Taken) -> Result<(Word, Vec<(String, String)>), String> {
        let grants = self
            .grants
            .as_ref()
            .ok_or("a mint is unsupported without grants".to_string())?;
        let app = self
            .app
            .as_ref()
            .ok_or("a mint is unsupported without the app".to_string())?;
        let word = scope_word(v.scope.ok_or("no scope was asked".to_string())?)
            .ok_or("this copy has no word for the scope".to_string())?;
        let perms = grants
            .get(word)
            .ok_or("the scope has no row here, and is refused".to_string())?;
        let sent: Vec<(String, String)> = if word == "full" {
            let granted = t
                .map("granted")
                .ok_or("the grant of this call was never read".to_string())?;
            let mut sent = Vec::new();
            for (name, level) in perms {
                let asked = match level_rank(&app.levels, level) {
                    Some(r) => r,
                    None => return Err("full names no level of the app".to_string()),
                };
                // The lower of full's level and the level in granted;
                // a name not granted is left out.
                if let Some(g) = granted.get(name).and_then(|g| level_rank(&app.levels, g)) {
                    sent.push((name.clone(), app.levels[asked.min(g)].clone()));
                }
            }
            sent
        } else {
            perms.clone().into_iter().collect()
        };
        // A name of needs below its level: the token row is not sent.
        // The refusal names the write it misses: it is entry data,
        // never a secret, and a silent refusal leaves the reader of
        // what it guards guessing (3.8). Needs is demanded of full
        // alone: full is the scope that mixes the call's own granted
        // list with the row's word, and every other scope stands held
        // by its own row of the table alone, so a scope never asks
        // more than its table holds (tehas-app/tehas-factory#5533).
        if word == "full" {
            if let Some(needs) = &self.needs {
                for (name, level) in needs {
                    let want = match level_rank(&app.levels, level) {
                        Some(r) => r,
                        None => return Err("needs names no level of the app".to_string()),
                    };
                    let below = !sent.iter().any(|(n, l)| {
                        n == name && level_rank(&app.levels, l).is_some_and(|r| r >= want)
                    });
                    if below {
                        return Err(format!("a write that needs holds is not granted: {name}"));
                    }
                }
            }
        }
        let list = sent.clone();
        Ok((
            Word::Object(sent.into_iter().map(|(n, l)| (n, Word::Text(l))).collect()),
            list,
        ))
    }

    /// Prove one taken word and give its value, or why the answer is
    /// no answer. The words of the proofs are this module's alone.
    fn prove(
        &self,
        word: &str,
        value: &Word,
        v: &Values,
        sent: &[(String, String)],
        now: i64,
    ) -> Result<Val, Unproved> {
        match word {
            "token" => match value {
                Word::Text(text) if is_token(text) => Ok(Val::Secret(Secret::new(text.clone()))),
                Word::Text(_) => Err(Unproved::Secret),
                _ => Err(Unproved::Shape),
            },
            "key" => match value {
                Word::Text(text) if is_key(text) => Ok(Val::Secret(Secret::new(text.clone()))),
                Word::Text(_) => Err(Unproved::Secret),
                _ => Err(Unproved::Shape),
            },
            "client-secret" => match value {
                Word::Text(text) if is_client_value(text) => {
                    Ok(Val::Secret(Secret::new(text.clone())))
                }
                Word::Text(_) => Err(Unproved::Secret),
                _ => Err(Unproved::Shape),
            },
            "client-id" => match value {
                Word::Text(text) if is_client_value(text) => Ok(Val::Text(text.clone())),
                _ => Err(Unproved::Shape),
            },
            "until" => match value {
                // Of the calendar form, and between now and a day ahead.
                Word::Text(text) => match expiry(text) {
                    Some(secs) if secs > now && secs <= now + 86_400 => Ok(Val::Text(text.clone())),
                    Some(_) => Err(Unproved::Expired),
                    None => Err(Unproved::Shape),
                },
                _ => Err(Unproved::Shape),
            },
            // A count of seconds the row keeps in place of a calendar
            // end: refused at none, at zero, and past a day, so the
            // token of the exchange never outlives the life the answer
            // claimed. The code host gives the exchange token eight
            // hours; the design holds a day as the longest life a row
            // may take
            // (tehas-app/tehas-factory#5533).
            "lasts" => match value {
                Word::Number(Number::Pos(n)) if *n > 0 && *n <= DAY_SECONDS => Ok(Val::Number(*n)),
                Word::Number(Number::Pos(n)) if *n > DAY_SECONDS => Err(Unproved::Expired),
                _ => Err(Unproved::Shape),
            },
            "project" => match value {
                Word::Text(text) if text.eq_ignore_ascii_case(&v.project) => {
                    Ok(Val::Text(text.clone()))
                }
                Word::Text(_) => Err(Unproved::Project),
                _ => Err(Unproved::Shape),
            },
            "project-id" => match value {
                Word::Number(Number::Pos(id)) => Ok(Val::Number(*id)),
                _ => Err(Unproved::Shape),
            },
            "grant" | "account-id" => match value {
                Word::Number(Number::Pos(n)) => Ok(Val::Number(*n)),
                _ => Err(Unproved::Shape),
            },
            "permissions" => {
                let perms = object_of_text(value)?;
                let app = self.app.as_ref().ok_or(Unproved::Shape)?;
                // Every permission is one that was asked at its level
                // or lower, or one of beside exactly. The list it is
                // proved against is the very one render put into the
                // body: a row that sent no list proves no permission
                // beyond the entry's beside.
                for (name, level) in &perms {
                    let asked = level_rank(&app.levels, level).ok_or(Unproved::Wider)?;
                    match sent.iter().find(|(n, _)| n == name) {
                        Some((_, sent_level)) => {
                            let top = level_rank(&app.levels, sent_level).ok_or(Unproved::Wider)?;
                            if asked > top {
                                return Err(Unproved::Wider);
                            }
                        }
                        None if app.beside.get(name).map(String::as_str)
                            == Some(level.as_str()) => {}
                        None => return Err(Unproved::Wider),
                    }
                }
                Ok(Val::Map(perms))
            }
            "granted" => {
                let granted = object_of_text(value)?;
                if granted.len() > GRANTED_MAX {
                    return Err(Unproved::Shape);
                }
                let levels = self
                    .app
                    .as_ref()
                    .map(|a| a.levels.as_slice())
                    .unwrap_or_default();
                // A level that is not a word of levels counts as not
                // granted: it is left out, and names alone remain.
                let kept: BTreeMap<String, String> = granted
                    .iter()
                    .filter(|(_, level)| level_rank(levels, level).is_some())
                    .map(|(n, l)| (n.clone(), l.clone()))
                    .collect();
                Ok(Val::Map(kept))
            }
            "level" => match value {
                // The site's own word for the level, kept as it wrote
                // it: this row's closed table turns it alone, and a
                // named word outside the table reads at the most. What
                // is no text speaks no level, an empty word names none,
                // and an answer that carries neither is refused whole
                // rather than read as none (DS7 3.4).
                Word::Text(text) if !text.is_empty() => Ok(Val::Text(text.clone())),
                _ => Err(Unproved::Shape),
            },
            _ => match value {
                Word::Text(text) => Ok(Val::Text(text.clone())),
                Word::Number(Number::Pos(n)) => Ok(Val::Number(*n)),
                _ => Err(Unproved::Shape),
            },
        }
    }
}

/// Walk a take path through an answer: a word into an object, `0` into
/// the only element of a list of one. The reader has already refused a
/// name that came twice, so a member found is found once.
fn walk<'a>(entries: &'a [(String, Word)], path: &[Member]) -> Result<&'a Word, Unproved> {
    let mut current: Option<&'a Word> = None;
    for step in path {
        match (step, current) {
            (Member::Word(w), None) => {
                let (_, value) = entries
                    .iter()
                    .find(|(k, _)| k == w)
                    .ok_or(Unproved::Shape)?;
                current = Some(value);
            }
            (Member::Word(w), Some(Word::Object(members))) => {
                let (_, value) = members
                    .iter()
                    .find(|(k, _)| k == w)
                    .ok_or(Unproved::Shape)?;
                current = Some(value);
            }
            (Member::Zero(0), Some(Word::Array(list))) if list.len() == 1 => {
                current = Some(&list[0]);
            }
            _ => return Err(Unproved::Shape),
        }
    }
    current.ok_or(Unproved::Shape)
}

/// An object of names to text, or Shape: the shape `granted` and
/// `permissions` must have.
fn object_of_text(value: &Word) -> Result<BTreeMap<String, String>, Unproved> {
    match value {
        Word::Object(entries) => {
            let mut out = BTreeMap::new();
            for (k, v) in entries {
                match v {
                    Word::Text(t) => {
                        out.insert(k.clone(), t.clone());
                    }
                    _ => return Err(Unproved::Shape),
                }
            }
            Ok(out)
        }
        _ => Err(Unproved::Shape),
    }
}

/// Whether every object of the answer names each member once. The
/// strict reader keeps duplicate keys in order rather than dropping
/// one, so the edge is what refuses an answer with a name twice: the
/// second reading of a word could disagree with the first, and a
/// secret is never proved against an answer that says it twice.
fn no_name_twice(word: &Word) -> bool {
    match word {
        Word::Object(entries) => {
            for (i, (name, value)) in entries.iter().enumerate() {
                if entries[..i].iter().any(|(other, _)| other == name) {
                    return false;
                }
                if !no_name_twice(value) {
                    return false;
                }
            }
            true
        }
        Word::Array(list) => list.iter().all(no_name_twice),
        _ => true,
    }
}

/// Whether a value is a shown scalar: text of 200 bytes at most, a
/// number, a truth. An object or a list is no scalar and is left out.
fn is_shown_scalar(value: &Word) -> bool {
    match value {
        Word::Text(t) => t.len() <= SHOWN_MAX,
        Word::Number(_) | Word::Bool => true,
        _ => false,
    }
}

/// Whether a rendered mint body names exactly the call's own project:
/// a `repositories` list of exactly one name, and that name the
/// repository name of this very call, or a `repository_ids` list of
/// exactly one number, never both keys at once. A singular `repository`
/// is no word of the address: the site ignores it and would mint over
/// every project of the installation, so it names none. The mint is
/// never sent on a body that names none, more than one, or another
/// project: a token wider than the one project this call is about.
fn names_a_repository(word: &Word, name: Option<&str>) -> bool {
    let Word::Object(entries) = word else {
        return false;
    };
    let names = entries.iter().find(|(key, _)| key == "repositories");
    let ids = entries.iter().find(|(key, _)| key == "repository_ids");
    match (names, ids) {
        (Some((_, Word::Array(list))), None) => matches!(
            (list.as_slice(), name),
            ([Word::Text(one)], Some(want)) if one == want
        ),
        (None, Some((_, Word::Array(list)))) => {
            matches!(list.as_slice(), [Word::Number(_)])
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    //! The edge on the DS1 3.2 provider table: the mint pair, the
    //! conversion row, the person's row and the sign-in's exchange.
    //! The proofs are the point: a token against the list that was
    //! sent, a project against the call's own, and nothing the
    //! component says taken until the hop has read it.

    use super::super::laws::{
        conversion_row, exchange_row, installation_row, listings_row, mint_grants, person_row,
        reach, shape_map, standing_account_row, standing_permission_row, takes, text, token_row,
        var, word_member, words,
    };
    use super::*;

    /// The hour of a call, and the token's end beside it: half a day.
    const NOW: &str = "2027-01-01T00:00:00Z";
    const UNTIL: &str = "2027-01-01T12:00:00Z";

    fn now() -> i64 {
        expiry(NOW).expect("the fixture hour")
    }

    fn values() -> Values {
        Values {
            project: "acme/widgets".to_string(),
            scope: Some(Scope::Full),
            code: Some(Secret::new("CODE-9_x".to_string())),
            back: Some("https://host.test/cb".to_string()),
            name: None,
            client: Some(Client {
                id: "Iv1.abc".to_string(),
                secret: Secret::new("secRET123".to_string()),
            }),
        }
    }

    fn full_grant() -> Vec<(&'static str, &'static str)> {
        vec![
            ("contents", "write"),
            ("issues", "write"),
            ("pull_requests", "write"),
            ("packages", "write"),
            ("metadata", "read"),
            ("actions", "read"),
            ("checks", "read"),
            ("statuses", "read"),
        ]
    }

    fn obj(entries: Vec<(&str, Word)>) -> Word {
        Word::Object(
            entries
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
        )
    }

    fn perms(pairs: &[(&str, &str)]) -> Word {
        obj(pairs
            .iter()
            .map(|(n, l)| (*n, Word::Text(l.to_string())))
            .collect())
    }

    fn installation_body(granted: &[(&str, &str)]) -> Vec<u8> {
        installation_body_of(granted, Some("selected"))
    }

    /// The installation answer with the selection the site words: all
    /// for a setup that took the whole lot, none for an answer that
    /// says nothing of it.
    fn installation_body_of(granted: &[(&str, &str)], selection: Option<&str>) -> Vec<u8> {
        let mut members = Vec::new();
        if let Some(word) = selection {
            members.push(("repository_selection", Word::Text(word.to_string())));
        }
        members.extend(vec![
            ("permissions", perms(granted)),
            ("id", Word::Number(Number::Pos(12345))),
            (
                "account",
                obj(vec![
                    ("id", Word::Number(Number::Pos(7))),
                    ("login", Word::Text("acme".to_string())),
                ]),
            ),
        ]);
        json::write(&obj(members))
    }

    fn token_body(sent: &[(&str, &str)]) -> Vec<u8> {
        token_body_of(sent, Some("selected"), 1)
    }

    /// The token answer in the shape the site gives it: the token, its
    /// end, the permissions it holds, the selection word when the
    /// answer says one, and the projects as the elements of the
    /// repositories list, each with its name and its id.
    fn token_body_of(sent: &[(&str, &str)], selection: Option<&str>, projects: usize) -> Vec<u8> {
        let mut members = vec![
            ("token", Word::Text("ghs_ABCdef123".to_string())),
            ("expires_at", Word::Text(UNTIL.to_string())),
            ("permissions", perms(sent)),
        ];
        if let Some(word) = selection {
            members.push(("repository_selection", Word::Text(word.to_string())));
        }
        let list = (0..projects)
            .map(|i| {
                let name = if i == 0 {
                    "acme/widgets".to_string()
                } else {
                    format!("acme/widgets{i}")
                };
                obj(vec![
                    ("full_name", Word::Text(name)),
                    ("id", Word::Number(Number::Pos(99 + i as u64))),
                ])
            })
            .collect();
        members.push(("repositories", Word::Array(list)));
        json::write(&obj(members))
    }

    /// Read the grant with the installation row, as the call must.
    fn read_grant(v: &Values, t: &mut Taken) {
        let r = reach();
        installation_row()
            .take(
                &r,
                v,
                t,
                now(),
                &Proof {
                    status: 200,
                    body: &installation_body(&full_grant()),
                    sent: &[],
                },
            )
            .expect("the grant is read");
    }

    /// A call that has read its grant, ready for one token answer. A
    /// row is taken once, so each proof of the token row rides a call
    /// of its own (H18).
    fn minted() -> (Values, Taken) {
        let v = values();
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        (v, t)
    }

    #[test]
    fn the_mint_pair_reads_the_grant_then_mints() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        assert_eq!(t.number("grant"), Some(12345));
        assert_eq!(t.text("account-login"), Some("acme"));
        assert!(t.map("granted").unwrap().contains_key("contents"));
        let tok = token_row();
        let rendered = tok.render(&r, &v, &t).expect("the mint renders");
        assert_eq!(rendered.path, "/v9/installations/12345/access_tokens");
        let body = String::from_utf8(rendered.body.clone().unwrap()).unwrap();
        assert!(
            body.contains("\"widgets\""),
            "the mint names the project by its name: {body}"
        );
        assert!(
            !body.contains("acme"),
            "the owner rides no mint body: {body}"
        );
        assert!(body.contains("\"contents\":\"write\""));
        // The record is the template, never the filled path.
        assert_eq!(tok.record(), "POST /v9/installations/{grant}/access_tokens");
        let shown = tok
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof::of(&rendered, 200, &token_body(&full_grant())),
            )
            .expect("the token is proved");
        assert!(t.secret("token").is_some(), "the call holds the token");
        assert_eq!(t.number("project-id"), Some(99));
        assert_eq!(
            t.text("project"),
            Some("acme/widgets"),
            "the taken project is the call's own"
        );
        let shown = String::from_utf8(shown).unwrap();
        assert!(
            shown.contains("expires_at"),
            "the component sees its end: {shown}"
        );
        assert!(
            !shown.contains("ghs_ABCdef123"),
            "the component never sees the token"
        );
        assert!(
            !shown.contains("contents"),
            "the permissions object is no shown scalar: {shown}"
        );
    }

    #[test]
    fn an_app_with_less_still_mints() {
        // The App was given packages at read, one below full's word.
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        let mut granted = full_grant();
        granted[3] = ("packages", "read");
        installation_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &installation_body(&granted),
                    sent: &[],
                },
            )
            .expect("the lesser grant is read");
        let rendered = token_row().render(&r, &v, &t).expect("the lesser mints");
        let body = String::from_utf8(rendered.body.unwrap()).unwrap();
        assert!(
            body.contains("\"packages\":\"read\""),
            "the lower of full and granted is sent: {body}"
        );
        assert!(
            body.contains("\"contents\":\"write\""),
            "the rest goes at full's word"
        );
    }

    #[test]
    fn a_missing_write_is_refused_by_name() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        // A needs-word the grant does not hold: the token row is not sent.
        let granted: Vec<(&str, &str)> = full_grant()
            .into_iter()
            .filter(|(n, _)| *n != "contents")
            .collect();
        installation_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &installation_body(&granted),
                    sent: &[],
                },
            )
            .expect("the grant is read");
        let err = token_row().render(&r, &v, &t).unwrap_err();
        assert!(err.contains("needs"), "{err}");
        assert!(
            err.contains("contents"),
            "the refusal names the write it misses: {err}"
        );
        // And a needs-word below its level names that word too.
        let mut t = Taken::default();
        let mut granted = full_grant();
        granted[0] = ("contents", "read");
        installation_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &installation_body(&granted),
                    sent: &[],
                },
            )
            .expect("the grant is read");
        let err = token_row().render(&r, &v, &t).unwrap_err();
        assert!(
            err.contains("contents"),
            "no body is rendered, and the refusal names the word: {err}"
        );
    }

    #[test]
    fn a_lowered_scope_is_never_wider() {
        // Every level of every name of full: the provider answers one
        // step wider than the list that was sent, and the whole answer
        // is refused.
        let r = reach();
        let v = values();
        let full = mint_grants();
        let table = full.get("full").expect("full").clone();
        let levels = ["read", "write", "admin"];
        for (name, level) in &table {
            let at = levels.iter().position(|l| l == level).expect("level");
            if at + 1 >= levels.len() {
                continue; // No wider than the top word.
            }
            let mut t = Taken::default();
            read_grant(&v, &mut t);
            let mut answer: Vec<(&str, &str)> = table
                .iter()
                .map(|(n, l)| (n.as_str(), l.as_str()))
                .collect();
            let wider = (name.as_str(), levels[at + 1]);
            let entry = answer.iter_mut().find(|(n, _)| *n == name).expect("name");
            *entry = wider;
            let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
            let err = token_row()
                .take(
                    &r,
                    &v,
                    &mut t,
                    now(),
                    &Proof::of(&rendered, 200, &token_body(&answer)),
                )
                .expect_err("a wider answer is refused");
            assert_eq!(err, Unproved::Wider, "{name} at {} answered wide", wider.1);
            assert!(!t.has("token"), "nothing is taken from a refused answer");
        }
    }

    #[test]
    fn the_grant_is_never_the_components_word() {
        // The fit is against the grant this call read, alone: no taken,
        // no fit, and the row is not sent. The row here names no taken
        // path member, so the body's scope is what asks for the grant.
        let r = reach();
        let v = values();
        let t = Taken::default();
        let mut tok = token_row();
        tok.path = "/v9/installation_token".to_string();
        tok.vars.remove("grant");
        let err = tok.render(&r, &v, &t).unwrap_err();
        assert!(err.contains("grant"), "{err}");
        assert!(err.contains("never read"), "{err}");
    }

    #[test]
    fn no_mint_is_without_a_repository() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        let mut tok = token_row();
        tok.body = Some(shape_map(&[("permissions", "{scope}")]));
        let err = tok.render(&r, &v, &t).unwrap_err();
        assert!(err.contains("repository"), "{err}");
        assert!(err.contains("no repository"), "the mint body must name one");
    }

    /// The guard stands outside the body too: a row of grants that
    /// takes a token and carries no body at all names no project and
    /// would mint over the whole installation, so render refuses it.
    #[test]
    fn a_mint_row_of_no_body_at_all_is_never_sent() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        let mut tok = token_row();
        tok.body = None;
        let err = tok.render(&r, &v, &t).unwrap_err();
        assert!(
            err.contains("no repository"),
            "a body of none names none: {err}"
        );
    }

    /// The site reads two words of the mint body only: a list of one
    /// name and a list of one id. The guard is the last thing before a
    /// wide token, so it stands only for the call's own single project:
    /// a singular `repository` is no word of the address, two names,
    /// another project's name and both keys at once name more than the
    /// call asked, and a list with nothing in it names none.
    #[test]
    fn the_guard_names_lists_and_refuses_the_ignored_key() {
        let text = |w: &str| Word::Text(w.to_string());
        let number = |n: u64| Word::Number(Number::Pos(n));
        let names = |list: Vec<Word>| obj(vec![("repositories", Word::Array(list))]);
        let ids = |list: Vec<Word>| obj(vec![("repository_ids", Word::Array(list))]);
        assert!(
            names_a_repository(&names(vec![text("widgets")]), Some("widgets")),
            "the call's own one name stands"
        );
        assert!(
            names_a_repository(&ids(vec![number(99)]), Some("widgets")),
            "one id names the project"
        );
        let both = obj(vec![
            ("repositories", Word::Array(vec![text("widgets")])),
            ("repository_ids", Word::Array(vec![number(99)])),
        ]);
        for (why, body) in [
            (
                "two names are more than one project",
                names(vec![text("widgets"), text("gadgets")]),
            ),
            (
                "another project's name is not this call's",
                names(vec![text("gadgets")]),
            ),
            (
                "the site reads no singular repository",
                obj(vec![("repository", text("widgets"))]),
            ),
            ("the two keys at once are no single list", both),
            (
                "two ids are more than one project",
                ids(vec![number(99), number(100)]),
            ),
            ("a list with nothing in it names none", names(Vec::new())),
            ("an empty name names nothing", names(vec![text("")])),
            ("no id names nothing", ids(Vec::new())),
        ] {
            assert!(!names_a_repository(&body, Some("widgets")), "{why}");
        }
    }

    #[test]
    fn a_mint_body_of_the_ignored_singular_key_is_never_sent() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        let mut tok = token_row();
        tok.body = Some(shape_map(&[
            ("repository", "widgets"),
            ("permissions", "{scope}"),
        ]));
        let err = tok.render(&r, &v, &t).unwrap_err();
        assert!(
            err.contains("no repository"),
            "the ignored key names none: {err}"
        );
    }

    /// The setup offers All repositories: the grant read over an
    /// installation that took the whole lot must stand, and the mint of
    /// the call's one project go on behind it.
    #[test]
    fn an_installation_of_all_repositories_still_mints_the_one_project() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        installation_row()
            .render(&r, &v, &t)
            .expect("the grant read renders");
        installation_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &installation_body_of(&full_grant(), Some("all")),
                    sent: &[],
                },
            )
            .expect("an installation of all is a grant as any other");
        let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
        token_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof::of(&rendered, 200, &token_body(&full_grant())),
            )
            .expect("the token of the one project is proved");
        assert_eq!(
            t.text("project"),
            Some("acme/widgets"),
            "the taken project is the call's own"
        );
    }

    /// The fence on the answer: the token of a narrowed mint says so
    /// with its selection word. An answer that does not say selected
    /// may ride every project of the installation and is refused whole,
    /// whether it says all or says nothing.
    #[test]
    fn a_token_that_might_reach_every_project_is_refused_whole() {
        for answer in [
            token_body_of(&full_grant(), Some("all"), 1),
            token_body_of(&full_grant(), None, 1),
        ] {
            let r = reach();
            let v = values();
            let mut t = Taken::default();
            read_grant(&v, &mut t);
            let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
            let err = token_row()
                .take(&r, &v, &mut t, now(), &Proof::of(&rendered, 200, &answer))
                .expect_err("an answer that may ride every project is refused");
            assert_eq!(err, Unproved::Shape);
            assert!(!t.has("token"), "nothing is taken from a refused answer");
        }
    }

    /// One project is one element: a token answer naming two projects
    /// is no token of the call's own and is refused whole.
    #[test]
    fn a_token_of_two_projects_is_no_token_of_one() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
        let err = token_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof::of(
                    &rendered,
                    200,
                    &token_body_of(&full_grant(), Some("selected"), 2),
                ),
            )
            .expect_err("two projects are no one project");
        assert_eq!(err, Unproved::Shape);
    }

    #[test]
    fn only_a_2xx_answer_takes_anything() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        let shown = installation_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 404,
                    body: b"{\"message\":\"gone\"}",
                    sent: &[],
                },
            )
            .expect("an error answer is shown, not taken");
        assert!(!t.has("granted"), "an error takes nothing");
        assert!(String::from_utf8_lossy(&shown).contains("gone"));
        // The row was sent once, whatever its answer was: a second
        // sending is refused even with a good answer behind it.
        let again = installation_row().take(
            &r,
            &v,
            &mut t,
            now(),
            &Proof {
                status: 200,
                body: &installation_body(&full_grant()),
                sent: &[],
            },
        );
        assert_eq!(again.unwrap_err(), Unproved::Shape, "no row is sent twice");
    }

    #[test]
    fn a_row_is_sent_at_most_once() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        installation_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &installation_body(&full_grant()),
                    sent: &[],
                },
            )
            .expect("once");
        let again = installation_row().take(
            &r,
            &v,
            &mut t,
            now(),
            &Proof {
                status: 200,
                body: &installation_body(&full_grant()),
                sent: &[],
            },
        );
        assert_eq!(
            again.unwrap_err(),
            Unproved::Shape,
            "a row sent is never taken again"
        );
    }

    #[test]
    fn a_word_taken_twice_in_one_call_is_the_very_word_or_the_call_refuses() {
        // Two rows of one call take the one word `token` out of their
        // own answers. The same word may stand taken as the very word
        // the call took; another value under it is refused whole, and
        // the refusal writes nothing over what the earlier row proved
        // (tehas-app/tehas-factory#5533).
        let r = reach();
        let v = values();
        let row = |path: &str| {
            let mut row = token_row();
            row.path = path.to_string();
            row.answer = Some(super::super::Answer {
                take: takes(&[("token", &["token"])]),
                equal: BTreeMap::new(),
                standings: BTreeMap::new(),
                show: None,
            });
            row
        };
        let body = |token: &str| json::write(&obj(vec![("token", Word::Text(token.to_string()))]));
        // The same word, the very value: the call stands.
        let mut t = Taken::default();
        row("/app/installations/{grant}/first_tokens")
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &body("ghs_SAMEword1"),
                    sent: &[],
                },
            )
            .expect("the first row takes its word");
        row("/app/installations/{grant}/second_tokens")
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &body("ghs_SAMEword1"),
                    sent: &[],
                },
            )
            .expect("the same word taken twice stands as the very word");
        // Another value under the same word: refused, and the taken
        // word of the first row stands whole.
        let err = row("/app/installations/{grant}/third_tokens")
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &body("ghs_OTHERword"),
                    sent: &[],
                },
            )
            .unwrap_err();
        assert_eq!(
            err,
            Unproved::Shape,
            "a word the call took is never written over by another value"
        );
        assert_eq!(
            t.secret("token").map(|s| s.expose()),
            Some("ghs_SAMEword1"),
            "the refusal leaves the word the first row took standing whole"
        );
    }

    #[test]
    fn a_key_twice_refuses_the_answer() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        let err = token_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: b"{\"token\":\"a\",\"token\":\"b\"}",
                    sent: &[],
                },
            )
            .expect_err("a name twice is no answer");
        assert_eq!(err, Unproved::Shape);
    }

    #[test]
    fn a_granted_of_no_names_with_text_is_shape() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        let body = json::write(&obj(vec![
            ("repository_selection", Word::Text("selected".to_string())),
            ("permissions", Word::Number(Number::Pos(3))),
            ("id", Word::Number(Number::Pos(1))),
        ]));
        let err = installation_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &body,
                    sent: &[],
                },
            )
            .expect_err("granted is an object of names with text");
        assert_eq!(err, Unproved::Shape);
        // And a level no word of the app's counts as not granted.
        let mut t = Taken::default();
        let mut granted = full_grant();
        granted[4] = ("metadata", "root");
        installation_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &installation_body(&granted),
                    sent: &[],
                },
            )
            .expect("an unknown level is left out, not refused");
        assert!(!t.map("granted").unwrap().contains_key("metadata"));
    }

    /// A token answer whole, save the end it names: the answer in the
    /// shape the site gives it, the project as the one element of the
    /// repositories list and the selection word saying selected.
    fn token_body_with(end: (&str, Word)) -> Vec<u8> {
        json::write(&obj(vec![
            ("token", Word::Text("ghs_ABCdef123".to_string())),
            ("repository_selection", Word::Text("selected".to_string())),
            (
                "repositories",
                Word::Array(vec![obj(vec![
                    ("full_name", Word::Text("acme/widgets".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ])]),
            ),
            ("permissions", perms(&full_grant())),
            (end.0, end.1),
        ]))
    }

    #[test]
    fn an_end_past_a_day_ahead_is_expired() {
        let r = reach();
        // Past the hour.
        let (v, mut t) = minted();
        let body = token_body_with(("expires_at", Word::Text("2026-12-31T23:59:59Z".to_string())));
        let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
        let err = token_row()
            .take(&r, &v, &mut t, now(), &Proof::of(&rendered, 200, &body))
            .expect_err("past is expired");
        assert_eq!(err, Unproved::Expired);
        // More than a day ahead.
        let (v, mut t) = minted();
        let body = token_body_with(("expires_at", Word::Text("2027-01-03T00:00:00Z".to_string())));
        let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
        let err = token_row()
            .take(&r, &v, &mut t, now(), &Proof::of(&rendered, 200, &body))
            .expect_err("a week is no hour");
        assert_eq!(err, Unproved::Expired);
        // A number of seconds, the same rule.
        let mut tok = token_row();
        tok.answer.as_mut().unwrap().take.remove("until");
        tok.answer
            .as_mut()
            .unwrap()
            .take
            .insert("lasts".to_string(), word_member(&["expires_in"]));
        let (v, mut t) = minted();
        let body = token_body_with(("expires_in", Word::Number(Number::Pos(90_000))));
        let rendered = tok.render(&r, &v, &t).expect("the mint renders");
        let err = tok
            .take(&r, &v, &mut t, now(), &Proof::of(&rendered, 200, &body))
            .expect_err("above a day is expired");
        assert_eq!(err, Unproved::Expired);
        let (v, mut t) = minted();
        let body = token_body_with(("expires_in", Word::Number(Number::Pos(3_600))));
        let rendered = tok.render(&r, &v, &t).expect("the mint renders");
        tok.take(&r, &v, &mut t, now(), &Proof::of(&rendered, 200, &body))
            .expect("an hour is held");
        assert_eq!(t.number("lasts"), Some(3_600));
    }

    #[test]
    fn a_secret_of_the_wrong_shape_is_unproved() {
        let r = reach();
        // A space is no token.
        let (v, mut t) = minted();
        let body = json::write(&obj(vec![
            ("token", Word::Text("ghs ABC def".to_string())),
            ("repository_selection", Word::Text("selected".to_string())),
            (
                "repositories",
                Word::Array(vec![obj(vec![
                    ("full_name", Word::Text("acme/widgets".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ])]),
            ),
            ("permissions", perms(&full_grant())),
            ("expires_at", Word::Text(UNTIL.to_string())),
        ]));
        let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
        let err = token_row()
            .take(&r, &v, &mut t, now(), &Proof::of(&rendered, 200, &body))
            .expect_err("a space is no token");
        assert_eq!(err, Unproved::Secret);
        // A key that is no key.
        let mut tok = token_row();
        tok.answer.as_mut().unwrap().take = takes(&[("key", &["pem"])]);
        tok.answer.as_mut().unwrap().show = Some(vec![]);
        let (v, mut t) = minted();
        let body = json::write(&obj(vec![
            ("pem", Word::Text("not-a-key".to_string())),
            ("repository_selection", Word::Text("selected".to_string())),
        ]));
        let err = tok
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &body,
                    sent: &[],
                },
            )
            .expect_err("no BEGIN is no key");
        assert_eq!(err, Unproved::Secret);
    }

    #[test]
    fn a_key_must_open_and_close_as_a_private_key() {
        let r = reach();
        let mut tok = token_row();
        tok.answer.as_mut().unwrap().take = takes(&[("key", &["pem"])]);
        tok.answer.as_mut().unwrap().show = Some(vec![]);
        let pem = |header: &str, footer: &str| {
            format!("-----BEGIN {header}-----\nQUJDRA==\n-----END {footer}-----\n")
        };
        // A true private key stands.
        let (v, mut t) = minted();
        let body = json::write(&obj(vec![
            ("pem", Word::Text(pem("RSA PRIVATE KEY", "RSA PRIVATE KEY"))),
            ("repository_selection", Word::Text("selected".to_string())),
        ]));
        tok.take(
            &r,
            &v,
            &mut t,
            now(),
            &Proof {
                status: 200,
                body: &body,
                sent: &[],
            },
        )
        .expect("a private key is a key");
        // A certificate, a public key and a stray BEGIN word are none.
        for (header, footer) in [
            ("CERTIFICATE", "CERTIFICATE"),
            ("PUBLIC KEY", "PUBLIC KEY"),
            ("XXX", "XXX"),
        ] {
            let (v, mut t) = minted();
            let body = json::write(&obj(vec![
                ("pem", Word::Text(pem(header, footer))),
                ("repository_selection", Word::Text("selected".to_string())),
            ]));
            let err = tok
                .take(
                    &r,
                    &v,
                    &mut t,
                    now(),
                    &Proof {
                        status: 200,
                        body: &body,
                        sent: &[],
                    },
                )
                .expect_err("no private header, no key");
            assert_eq!(err, Unproved::Secret, "{header} is no key");
        }
        // An opening private header without its own closing marker is none.
        let (v, mut t) = minted();
        let body = json::write(&obj(vec![
            (
                "pem",
                Word::Text("-----BEGIN PRIVATE KEY-----\nQUJDRA==\n".to_string()),
            ),
            ("repository_selection", Word::Text("selected".to_string())),
        ]));
        let err = tok
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &body,
                    sent: &[],
                },
            )
            .expect_err("no closing marker, no key");
        assert_eq!(err, Unproved::Secret);
    }

    #[test]
    fn a_mint_row_whose_body_carries_no_scope_marker_proves_no_wide_answer() {
        // The proof rides the very list render put into the body, never
        // a list read from the tables again: a row that sent no list
        // proves no permission back, however wide the answer is.
        let r = reach();
        let (v, mut t) = minted();
        let mut tok = token_row();
        tok.body = Some(super::super::Shape::Map(
            [(
                "repositories".to_string(),
                super::super::Shape::List(vec![super::super::Shape::Text("{name}".to_string())]),
            )]
            .into_iter()
            .collect(),
        ));
        let rendered = tok
            .render(&r, &v, &t)
            .expect("the row renders without a list");
        assert!(rendered.perms.is_empty(), "the body sent no list");
        let err = tok
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof::of(&rendered, 200, &token_body(&full_grant())),
            )
            .expect_err("an answer is never wider than a body that sent none");
        assert_eq!(err, Unproved::Wider);
    }

    #[test]
    fn a_project_of_another_repository_is_unproved() {
        let r = reach();
        let (v, mut t) = minted();
        let body = json::write(&obj(vec![
            ("token", Word::Text("ghs_ABCdef123".to_string())),
            ("repository_selection", Word::Text("selected".to_string())),
            (
                "repositories",
                Word::Array(vec![obj(vec![
                    ("full_name", Word::Text("other/thing".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ])]),
            ),
            ("permissions", perms(&full_grant())),
            ("expires_at", Word::Text(UNTIL.to_string())),
        ]));
        let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
        let err = token_row()
            .take(&r, &v, &mut t, now(), &Proof::of(&rendered, 200, &body))
            .expect_err("another repository");
        assert_eq!(err, Unproved::Project);
        // In any case it is the call's own.
        let (v, mut t) = minted();
        let body = json::write(&obj(vec![
            ("token", Word::Text("ghs_ABCdef123".to_string())),
            ("repository_selection", Word::Text("selected".to_string())),
            (
                "repositories",
                Word::Array(vec![obj(vec![
                    ("full_name", Word::Text("ACME/WIDGETS".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ])]),
            ),
            ("permissions", perms(&full_grant())),
            ("expires_at", Word::Text(UNTIL.to_string())),
        ]));
        let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
        token_row()
            .take(&r, &v, &mut t, now(), &Proof::of(&rendered, 200, &body))
            .expect("the case is none of the proof");
    }

    #[test]
    fn the_conversion_row_records_the_template_not_the_code() {
        let r = reach();
        let v = values();
        let row = conversion_row();
        let rendered = row
            .render(&r, &v, &Taken::default())
            .expect("the code fills its path");
        assert!(
            rendered.path.contains("CODE-9_x"),
            "the path holds the code"
        );
        assert_eq!(row.record(), "POST /v9/setups/{code}/conversion");
        assert!(
            !row.record().contains("CODE"),
            "the record is the template (3.6)"
        );
        let mut t = Taken::default();
        let body = json::write(&obj(vec![
            ("token", Word::Text("ghp_person123".to_string())),
            (
                "account",
                obj(vec![
                    ("id", Word::Number(Number::Pos(4))),
                    ("login", Word::Text("acme-dev".to_string())),
                ]),
            ),
        ]));
        row.take(
            &r,
            &v,
            &mut t,
            now(),
            &Proof {
                status: 200,
                body: &body,
                sent: &[],
            },
        )
        .expect("the person's token is taken");
        assert!(t.secret("token").is_some());
        assert_eq!(t.text("account-login"), Some("acme-dev"));
    }

    #[test]
    fn the_person_row_takes_the_account_whole() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        let body = b"{\"login\":\"acme-dev\",\"id\":7,\"site_admin\":false}";
        let shown = person_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body,
                    sent: &[],
                },
            )
            .expect("the account is read");
        assert_eq!(t.text("login"), Some("acme-dev"));
        assert_eq!(t.number("account-id"), Some(7));
        assert_eq!(t.text("account-login"), Some("acme-dev"));
        // No show named: the answer goes to the component whole.
        assert!(String::from_utf8_lossy(&shown).contains("site_admin"));
    }

    /// The sign-in's own account id, the one the host asks with (3.4).
    const ASKED: &str = "7";

    /// The account of the asked id, as the host's record of the sign-in
    /// wears it: the login, its id, and the claims beside them that no
    /// standing reads (F-STAND, DS7 3.4).
    fn account_answer_of(login: &str, id: u64) -> Vec<u8> {
        json::write(&obj(vec![
            ("login", Word::Text(login.to_string())),
            ("id", Word::Number(Number::Pos(id))),
            ("site_admin", Word::Bool),
        ]))
    }

    /// The permission of a login on the call's project: the site's word
    /// for the level, if it answers one, and the account that login now
    /// wears: its id and its login, which the account row read before.
    fn permission_answer_of(role: Option<&str>, id: u64) -> Vec<u8> {
        let mut members = vec![(
            "user",
            obj(vec![
                ("login", Word::Text("acme-dev".to_string())),
                ("id", Word::Number(Number::Pos(id))),
            ]),
        )];
        if let Some(word) = role {
            members.insert(0, ("role", Word::Text(word.to_string())));
        }
        json::write(&obj(members))
    }

    /// The standing pair read in one call, as the host reads it: the
    /// account by the id the host asked, then the permission of the
    /// login that reading gave. `ASKED` is the sign-in's own account.
    fn standing_pair(role: Option<&str>, id: u64, status: u16) -> Result<Taken, Unproved> {
        let r = reach();
        let mut v = values();
        v.name = Some(ASKED.to_string());
        let mut t = Taken::default();
        standing_account_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &account_answer_of("acme-dev", id),
                    sent: &[],
                },
            )
            .expect("the account of the asked id is read");
        standing_permission_row().take(
            &r,
            &v,
            &mut t,
            now(),
            &Proof {
                status,
                body: &permission_answer_of(role, id),
                sent: &[],
            },
        )?;
        Ok(t)
    }

    /// The pair read in one call while the two answers may speak
    /// different accounts: the account row wears `account_id`, the
    /// permission row `permission_id`. A login renamed and taken between
    /// the two readings shows here: where the ids are apart the rows
    /// refuse the call whole, for the rows of one call agree or nothing
    /// is taken.
    fn standing_split(
        account_id: u64,
        role: Option<&str>,
        permission_id: u64,
    ) -> Result<Taken, Unproved> {
        let r = reach();
        let mut v = values();
        v.name = Some(ASKED.to_string());
        let mut t = Taken::default();
        standing_account_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &account_answer_of("acme-dev", account_id),
                    sent: &[],
                },
            )
            .expect("the account of the asked id is read");
        standing_permission_row().take(
            &r,
            &v,
            &mut t,
            now(),
            &Proof {
                status: 200,
                body: &permission_answer_of(role, permission_id),
                sent: &[],
            },
        )?;
        Ok(t)
    }

    #[test]
    fn a_standing_is_the_hosts_reading() {
        // Two rows of the entry, read by the host: the login the account
        // row took fills the permission row whole, the table's word
        // turns alone, and the claims beside the level decide nothing.
        let r = reach();
        let mut v = values();
        v.name = Some(ASKED.to_string());
        let row = standing_permission_row();
        let mut t = Taken::default();
        t.set("account-login", Val::Text("acme-dev".to_string()));
        let rendered = row
            .render(&r, &v, &t)
            .expect("the login the host read fills its place");
        assert_eq!(
            rendered.path, "/v9/yards/acme/sheds/widgets/permissions/acme-dev",
            "the path holds the login the host read, named by nothing else"
        );
        let t = standing_pair(Some("admin"), 7, 200).expect("the admin answer is read");
        assert_eq!(
            row.standing(&t),
            StandingLevel::Admin,
            "the table's word turns"
        );
        let t = standing_pair(Some("member"), 7, 200).expect("the member answer is read");
        assert_eq!(
            row.standing(&t),
            StandingLevel::Read,
            "the account's own claim beside the level is no level: the table alone turns"
        );
    }

    #[test]
    fn a_level_named_outside_the_rows_table_is_read_and_never_more() {
        // The table is closed: a named word it does not hold is a role
        // of the project's own, and it reads at the most, never the
        // level its own shape might speak (F-STAND, DS7 3.4).
        let row = standing_permission_row();
        let t = standing_pair(Some("owner"), 7, 200).expect("a foreign word is read whole");
        assert_eq!(
            row.standing(&t),
            StandingLevel::Read,
            "a word outside the table reads, though it names a keeper of the house"
        );
        let t = standing_pair(Some("maintain"), 7, 200).expect("an unmapped word is read whole");
        assert_eq!(
            row.standing(&t),
            StandingLevel::Read,
            "a level of the port beside the table is no level of the row: it reads"
        );
    }

    #[test]
    fn no_word_outside_the_table_opens_the_admin_page() {
        // Whatever a word is called, a named word the row's table does
        // not hold reads at the most: none of the keepers' words opens
        // the admin page, the write page or the triage page
        // (F-STAND, DS7 3.4).
        let row = standing_permission_row();
        for word in [
            "owner",
            "write",
            "maintain",
            "triage",
            "site-admin",
            "repo-admin",
            "administrator",
        ] {
            let t = standing_pair(Some(word), 7, 200).expect("a named word is read whole");
            assert_eq!(
                row.standing(&t),
                StandingLevel::Read,
                "the word {word} reads at the most: no level beside the table stands"
            );
        }
    }

    #[test]
    fn the_word_none_is_none() {
        // The site's own word for no standing turns to none, though the
        // table names no such word (DS7 3.4).
        let row = standing_permission_row();
        let t = standing_pair(Some("none"), 7, 200).expect("the word none is read whole");
        assert_eq!(row.standing(&t), StandingLevel::None, "none is none");
    }

    #[test]
    fn an_empty_level_refuses() {
        // A 200 answer whose level word is empty names no role: the
        // whole read is refused, not read as none (DS7 3.4).
        assert!(
            standing_pair(Some(""), 7, 200).is_err(),
            "an empty level is refused whole"
        );
    }

    #[test]
    fn an_ok_without_a_level_refuses() {
        // A 200 answer that carries no level member is no answer: the
        // whole read is refused, not read as none (DS7 3.4).
        assert!(
            standing_pair(None, 7, 200).is_err(),
            "an answer of no level is refused whole"
        );
    }

    #[test]
    fn an_id_not_the_asked_one_refuses() {
        let row = standing_permission_row();
        let t = standing_pair(Some("member"), 7, 200).expect("the asked account is read");
        assert!(
            row.account_is_the_asked(&t, 7),
            "the id the answer carries is the one asked"
        );
        let t = standing_pair(Some("member"), 8, 200).expect("a foreign account is read whole");
        assert!(
            !row.account_is_the_asked(&t, 7),
            "the login now wears another account: the standing is refused"
        );
        let fresh = Taken::default();
        assert!(
            !row.account_is_the_asked(&fresh, 7),
            "a call that read no id proved no account"
        );
    }

    #[test]
    fn both_answered_ids_are_the_callers_argument_or_nothing_stands() {
        // An adapter that names another id than the caller's argument
        // gets no row: the host compares the id the account row answered
        // AND the id the permission row answered with the argument, both
        // equal or nothing stands (F-STAND, DS7 3.4).
        let account = standing_account_row();
        let row = standing_permission_row();
        let t = standing_pair(Some("admin"), 8, 200).expect("one account in both answers");
        assert!(
            !account.account_is_the_asked(&t, 7),
            "the account row answered another account than the caller gave"
        );
        assert!(
            !row.account_is_the_asked(&t, 7),
            "the permission row answered the same stranger: the reading is refused"
        );
        assert_eq!(
            row.standing(&t),
            StandingLevel::Admin,
            "the level itself reads of the table; it is the ids that refuse it"
        );
        let t = standing_pair(Some("member"), 7, 200).expect("the asked account in both answers");
        assert!(
            account.account_is_the_asked(&t, 7) && row.account_is_the_asked(&t, 7),
            "both rows answered for the caller's own account"
        );
    }

    #[test]
    fn the_two_rows_answer_one_account_or_the_call_refuses() {
        // A login may be renamed and taken by another between the two
        // readings of one standing: the account row still wears the
        // asked id, while the permission row answers for a different
        // account. The rows of one call agree or the call is refused:
        // the foreign answer takes nothing and stands for nothing
        // (F-STAND, DS7 3.4).
        assert!(
            standing_split(7, Some("admin"), 8).is_err(),
            "the rows answer apart on the account: the call takes nothing"
        );
        assert!(
            standing_split(8, Some("member"), 8).is_ok(),
            "one account in both answers reads whole, though it is not the asked one"
        );
    }

    #[test]
    fn the_asked_id_is_the_signins_alone() {
        // The asked id enters the call by the host's own word, in the
        // place the row named, never by any answer: the request went for
        // the account of the record while the answer spoke another, and
        // that foreign id is proved by the refusal that follows.
        let r = reach();
        let mut v = values();
        v.name = Some(ASKED.to_string());
        let rendered = standing_account_row()
            .render(&r, &v, &Taken::default())
            .expect("the asked id fills its place");
        assert_eq!(
            rendered.path, "/v9/users/7",
            "the call went for the sign-in's own account"
        );
        let row = standing_permission_row();
        let t = standing_pair(Some("admin"), 8, 200).expect("a foreign account is read whole");
        assert!(
            !row.account_is_the_asked(&t, 7),
            "an admin of another account stands for nothing"
        );
    }

    #[test]
    fn the_standing_id_is_canonical_decimal_before_any_request() {
        // The standing read asks by a figure the host holds: a padded
        // one is the component playing at the caller's word, so the fill
        // refuses it where no request of the pair has gone out yet.
        let r = reach();
        let mut v = values();
        v.name = Some("007".to_string());
        assert!(
            standing_account_row()
                .render(&r, &v, &Taken::default())
                .is_err(),
            "a padded id is refused at the fill, not answered around"
        );
        v.name = Some("7".to_string());
        let rendered = standing_account_row()
            .render(&r, &v, &Taken::default())
            .expect("the canonical figure fills its place");
        assert_eq!(rendered.path, "/v9/users/7", "the asked id goes whole");
    }

    #[test]
    fn the_standing_id_is_a_positive_figure_the_host_can_hold() {
        // Twenty digits are a decimal the host holds no figure for, and
        // zero names no account: the fill refuses both where no request
        // of the pair has gone out, and the greatest figure that stands
        // fills its place whole.
        let r = reach();
        let mut v = values();
        v.name = Some("99999999999999999999".to_string());
        assert!(
            standing_account_row()
                .render(&r, &v, &Taken::default())
                .is_err(),
            "an id that overflows the host is refused at the fill"
        );
        v.name = Some("0".to_string());
        assert!(
            standing_account_row()
                .render(&r, &v, &Taken::default())
                .is_err(),
            "an id naming no account is refused at the fill"
        );
        v.name = Some("18446744073709551615".to_string());
        assert!(
            standing_account_row()
                .render(&r, &v, &Taken::default())
                .is_ok(),
            "the greatest figure the host holds fills its place"
        );
    }

    #[test]
    fn a_row_that_does_not_answer_is_none_and_never_the_last_level() {
        // A 404 on the permission is no access and not a fault: the row
        // answered nothing, its own silence is recorded, and no level of
        // a former call stands where a silence is (F-STAND, DS7 3.4).
        let row = standing_permission_row();
        let before = standing_pair(Some("admin"), 7, 200).expect("an admin is read once");
        assert_eq!(row.standing(&before), StandingLevel::Admin);
        let after = standing_pair(None, 7, 404).expect("a silence is read, taking nothing");
        assert_eq!(
            row.standing(&after),
            StandingLevel::None,
            "the row that did not answer is none"
        );
        assert_eq!(after.text("level"), None, "the silence took no level");
        let proof = after
            .proof("GET", &row.path)
            .expect("the permission row's proof stands recorded");
        assert!(
            !proof.answered,
            "the silence stands recorded as no answer: no access, and not a fault"
        );
    }

    #[test]
    fn the_exchange_fills_the_holder_values_alone() {
        let r = reach();
        let v = values();
        let row = exchange_row();
        let rendered = row
            .render(&r, &v, &Taken::default())
            .expect("the exchange renders");
        let body = String::from_utf8(rendered.body.unwrap()).unwrap();
        assert!(body.contains("\"client_id\":\"Iv1.abc\""));
        assert!(
            body.contains("\"client_secret\":\"secRET123\""),
            "the holder fills the secret, not the component"
        );
        assert!(body.contains("CODE-9_x"));
        assert!(!row.record().contains("CODE"), "no code in the record");
        assert_eq!(row.record(), "POST /v9/login/oauth/access_token");
        // Without the holder's client the row is not sent at all.
        let mut bare = values();
        bare.client = None;
        assert!(
            row.render(&r, &bare, &Taken::default()).is_err(),
            "no client, no exchange"
        );
        // A code of no code's shape refuses the render whole.
        let mut wild = values();
        wild.code = Some(Secret::new("has space".to_string()));
        assert!(
            row.render(&r, &wild, &Taken::default()).is_err(),
            "a code with a space is no code"
        );
    }

    #[test]
    fn the_exchange_takes_the_callers_own_callback_over_http() {
        // The entry names the callback of kind `link` (tehas-app/
        // tehas-factory#5583): it is the one link that stands on http,
        // filled whole from the argument or from the opening's seed, and
        // no address of host and scheme passes where a link never did.
        let r = reach();
        let row = exchange_row();
        for back in [
            "http://host.test/cb",
            "http://127.0.0.1:34567/callback",
            "https://host.test/cb",
        ] {
            let mut v = values();
            v.back = Some(back.to_string());
            let rendered = row
                .render(&r, &v, &Taken::default())
                .expect("the exchange renders");
            let body = String::from_utf8(rendered.body.unwrap()).unwrap();
            assert!(body.contains(back), "the callback crosses whole: {body}");
        }
        // The live row reads the callback taken from the opening: the
        // same http standing holds when the row reads it taken.
        let mut taken_row = exchange_row();
        taken_row.vars.get_mut("back").unwrap().source = super::super::Source::Taken;
        let mut t = Taken::default();
        t.seed("back", "http://127.0.0.1:34567/cb");
        let rendered = taken_row
            .render(&r, &values(), &t)
            .expect("the taken callback renders over http");
        let body = String::from_utf8(rendered.body.unwrap()).unwrap();
        assert!(
            body.contains("http://127.0.0.1:34567/cb"),
            "the taken callback crosses whole: {body}"
        );
        for back in [
            "http://",
            "http://user@host.test/cb",
            "http://host.test?a=b/c",
            "http://host.test#frag",
            "ftp://host.test/cb",
            "host.test/cb",
            "http://host.test/c b",
        ] {
            let mut v = values();
            v.back = Some(back.to_string());
            assert!(
                row.render(&r, &v, &Taken::default()).is_err(),
                "{back:?} is no callback"
            );
        }
        // Every other link stays https alone: a variable of kind
        // `link` that is not the callback refuses http where the
        // callback stands.
        let mut other = exchange_row();
        other.body = Some(shape_map(&[("url", "{url}")]));
        other
            .vars
            .insert("url".to_string(), var("link", super::super::Source::Taken));
        let mut t = Taken::default();
        t.seed("url", "http://host.test/thing");
        assert!(
            other.render(&r, &values(), &t).is_err(),
            "only the callback gained http: a plain link stays https"
        );
        t.seed("url", "https://host.test/thing");
        other
            .render(&r, &values(), &t)
            .expect("https still fills a plain link");
    }

    #[test]
    fn no_debug_shows_a_secret() {
        let v = values();
        let said = format!("{v:?}");
        assert!(
            !said.contains("secRET123"),
            "the client secret is no debug word"
        );
        assert!(!said.contains("CODE-9_x"), "the code is no debug word");
        assert!(said.contains("project"), "the debug names the members");
        let r = reach();
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        let rendered = token_row().render(&r, &v, &t).expect("the mint renders");
        token_row()
            .take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof::of(&rendered, 200, &token_body(&full_grant())),
            )
            .expect("the token is taken");
        let said = format!("{t:?}");
        assert!(!said.contains("ghs_ABCdef123"), "a token is no debug word");
        assert!(said.contains("token"), "the debug names what was taken");
    }

    // The laws of the fill: a value the host puts into a row must pass
    // the check of the kind the row declared, an unknown kind is
    // refused, and a value that goes into a path holds no slash, no
    // question mark, no hash sign, no percent sign, no backslash and no
    // control character, is never exactly the folder itself or the one
    // above it, and carries the literal behind it included. The reason
    // is the last trusted hop: nothing is encoded on the way, so the
    // route check must see the very bytes that are sent, and what it
    // held is what the provider is given. Each check is the gate's own,
    // called where it stands in the ports; the law beside
    // `each_type_refuses_what_is_outside_it` in `adapter-api` pairs the
    // kind word with the gate's type and says both sides take the same
    // values.

    /// One row with one taken variable of kind `ty` in its one path
    /// part, for the laws of the fill.
    fn typed_row_with(name: &str, ty: &str, after: Option<&str>) -> Exact {
        let mut v = var(ty, super::super::Source::Taken);
        v.after = after.map(|a| a.to_string());
        let mut vars = BTreeMap::new();
        vars.insert(name.to_string(), v);
        Exact {
            origin: "depot".to_string(),
            method: "GET".to_string(),
            path: format!("/v9/things/{{{name}}}"),
            vars,
            keys: text(&[]),
            body: None,
            credential: super::super::Class::None,
            search: None,
            methods: words(&["identity.me"]),
            at: None,
            answer: None,
            app: None,
            grants: None,
            needs: None,
            pages: None,
            form: None,
        }
    }

    fn typed_row(name: &str, ty: &str) -> Exact {
        typed_row_with(name, ty, None)
    }

    /// The same row with the variable filling the body alone: the
    /// separators of the path rule do not reach it, the kind check does.
    fn typed_body_row(name: &str, ty: &str) -> Exact {
        Exact {
            path: "/v9/things/steady".to_string(),
            body: Some(super::super::Shape::Text(format!("{{{name}}}"))),
            ..typed_row(name, ty)
        }
    }

    fn taken(word: &str, value: &str) -> Taken {
        let mut t = Taken::default();
        t.set(word, Val::Text(value.to_string()));
        t
    }

    fn filled_ok(ty: &str, value: &str) {
        let r = reach();
        let v = values();
        typed_row("x", ty)
            .render(&r, &v, &taken("x", value))
            .expect("a value of the kind its row declared fills its part");
    }

    fn filled_refused(ty: &str, value: &str) {
        let r = reach();
        let v = values();
        assert!(
            typed_row("x", ty)
                .render(&r, &v, &taken("x", value))
                .is_err(),
            "a {ty} of {value:?} is refused, not sent"
        );
    }

    fn filled_in_body_ok(ty: &str, value: &str) {
        let r = reach();
        let v = values();
        typed_body_row("x", ty)
            .render(&r, &v, &taken("x", value))
            .expect("a value of the kind its row declared fills its body");
    }

    fn filled_in_body_refused(ty: &str, value: &str) {
        let r = reach();
        let v = values();
        assert!(
            typed_body_row("x", ty)
                .render(&r, &v, &taken("x", value))
                .is_err(),
            "a {ty} of {value:?} is refused, not sent"
        );
    }

    // The bot row and its App row before it: the App row takes the
    // login word alone, and the bot row asks the sites own user for
    // that login under the bot literal the code host words the Apps
    // bot by. The variable `bot` never fills from a word of its own
    // name; the check of the reach admits it as the design words it
    // and nowhere else, behind a row of the same method that took the
    // login (tehas-app/tehas-factory#5533).

    /// The App row of the pair: it reads the App and takes the login
    /// its slug words.
    fn pair_app_row() -> Exact {
        Exact {
            origin: "depot".to_string(),
            method: "GET".to_string(),
            path: "/v9/app".to_string(),
            vars: BTreeMap::new(),
            keys: text(&[]),
            body: None,
            credential: super::super::Class::App,
            search: None,
            methods: words(&["credentials.app"]),
            at: None,
            answer: Some(super::super::Answer {
                take: takes(&[("login", &["slug"])]),
                equal: text(&[]),
                standings: BTreeMap::new(),
                show: None,
            }),
            app: None,
            grants: None,
            needs: None,
            pages: None,
            form: None,
        }
    }

    /// The bots row of the pair, as the design words it.
    fn pair_bot_row() -> Exact {
        let mut v = var("login", super::super::Source::Taken);
        v.after = Some("[bot]".to_string());
        let mut vars = BTreeMap::new();
        vars.insert("bot".to_string(), v);
        Exact {
            origin: "depot".to_string(),
            method: "GET".to_string(),
            path: "/v9/users/{bot}".to_string(),
            vars,
            keys: text(&[]),
            body: None,
            credential: super::super::Class::None,
            search: None,
            methods: words(&["credentials.app"]),
            at: None,
            answer: Some(super::super::Answer {
                take: takes(&[("account-id", &["id"]), ("account-login", &["login"])]),
                equal: text(&[]),
                standings: BTreeMap::new(),
                show: None,
            }),
            app: None,
            grants: None,
            needs: None,
            pages: None,
            form: None,
        }
    }

    #[test]
    fn the_app_pair_fills_the_bots_place_under_the_literal() {
        // The pair stands, and the bots place is the taken login with
        // the literal behind it: the row fills from the word the App
        // row took, never from a word named bot.
        let mut r = reach();
        r.exact.push(pair_app_row());
        r.exact.push(pair_bot_row());
        r.check().expect("the app pair stands");
        let v = values();
        let out = pair_bot_row()
            .render(&r, &v, &taken("login", "tehas-factory"))
            .expect("the bots place fills from the taken login");
        assert_eq!(out.path, "/v9/users/tehas-factory[bot]");
    }

    #[test]
    fn a_bot_without_the_literal_is_refused_at_load() {
        let mut r = reach();
        r.exact.push(pair_app_row());
        let mut row = pair_bot_row();
        row.vars.get_mut("bot").unwrap().after = None;
        r.exact.push(row);
        assert!(r.check().is_err(), "the bot asks without its literal");
    }

    #[test]
    fn a_bot_from_another_source_is_refused_at_load() {
        for source in [
            super::super::Source::Instance,
            super::super::Source::Argument,
        ] {
            let mut r = reach();
            r.exact.push(pair_app_row());
            let mut row = pair_bot_row();
            row.vars.get_mut("bot").unwrap().source = source;
            r.exact.push(row);
            assert!(r.check().is_err(), "the bot fills from {source:?}");
        }
    }

    #[test]
    fn a_bot_with_no_login_taken_before_is_refused_at_load() {
        // The App row alone does not make the pair: with no earlier
        // row of the method taking login the bot reads a word none
        // took, and a login taken under another method is not the pair
        // either.
        let mut r = reach();
        r.exact.push(pair_bot_row());
        assert!(r.check().is_err(), "the bot reads a login none took");
        let mut r = reach();
        let mut other = pair_app_row();
        other.methods = words(&["credentials.whoami"]);
        r.exact.push(other);
        r.exact.push(pair_bot_row());
        assert!(
            r.check().is_err(),
            "the login was taken under another method"
        );
    }

    #[test]
    fn a_number_is_ten_digits() {
        filled_ok("number", "42");
        filled_ok("number", "1234567890");
        filled_refused("number", "4a");
        filled_refused("number", "-1");
        filled_refused("number", "");
        filled_refused("number", "12345678901");
    }

    #[test]
    fn a_bigid_is_twenty_digits() {
        filled_ok("bigid", "12345678901234567890");
        filled_refused("bigid", "1_2");
        filled_refused("bigid", "");
        filled_refused("bigid", "123456789012345678901");
    }

    #[test]
    fn a_sha_is_forty_lowercase_hex() {
        filled_ok("sha", &"a".repeat(40));
        filled_ok("sha", "0123456789abcdef0123456789abcdef01234567");
        filled_refused("sha", &"z".repeat(40));
        filled_refused("sha", &"A".repeat(40));
        filled_refused("sha", &"a".repeat(39));
        filled_refused("sha", &"a".repeat(64));
    }

    #[test]
    fn a_ref_holds_refname_bytes() {
        // A branch name may carry the slash of its folders, so it fills
        // the body; the path rule below is what refuses it there.
        filled_in_body_ok("ref", "release/v1");
        filled_in_body_ok("ref", "v22_riphub-rc.1");
        filled_in_body_refused("ref", "bad ref");
        filled_in_body_refused("ref", "a..b");
        filled_in_body_refused("ref", "");
    }

    #[test]
    fn a_tag_holds_tag_bytes() {
        filled_ok("tag", "v1.0.0");
        filled_in_body_refused("tag", "v1/0");
        filled_in_body_refused("tag", "v1 0");
        filled_in_body_refused("tag", "");
    }

    #[test]
    fn a_filename_is_a_name_of_visible_bytes() {
        // The name of an attached file on its own terms (tehas-app/
        // tehas-factory#5570): the fill of a row of the kind takes
        // Cargo.lock, .env.example, report..txt and a leading dot to
        // 255 bytes; the refusals fall at the body check alone, where
        // only the kind check reaches, and never for a name the site
        // itself writes percent encoded; kind_ok says exactly what
        // filename_ok says, so fill and gate keep the one rule; and a
        // word beside the closed list still says false.
        filled_ok("filename", "Cargo.lock");
        filled_ok("filename", ".env.example");
        filled_ok("filename", "report..txt");
        filled_ok("filename", &"a".repeat(255));
        filled_in_body_refused("filename", ".");
        filled_in_body_refused("filename", "..");
        filled_in_body_refused("filename", "");
        filled_in_body_refused("filename", "a b");
        filled_in_body_refused("filename", "a\u{1}b");
        filled_in_body_refused("filename", "a\u{7f}b");
        filled_in_body_refused("filename", "a/b");
        filled_in_body_refused("filename", "a?b");
        filled_in_body_refused("filename", "a#b");
        filled_in_body_refused("filename", "a\\b");
        filled_in_body_refused("filename", "findc.pmdk.%2Bndctl.txt");
        filled_in_body_refused("filename", &"a".repeat(256));
        filled_in_body_refused("filename", "namé");
        let longer = "y".repeat(256);
        for v in [
            ".",
            "..",
            "",
            "a b",
            "a\u{1}",
            "a\u{7f}",
            "a/b",
            "a?b",
            "a#b",
            "a\\b",
            "findc.pmdk.%2Bndctl.txt",
            "namé",
            longer.as_str(),
        ] {
            assert_eq!(
                super::super::kind_ok("filename", v),
                super::super::filename_ok(v),
                "kind_ok and filename_ok say different words about {v:?}"
            );
        }
        assert!(
            !super::super::kind_ok("filenames", "Cargo.lock"),
            "a word beside the closed list says false"
        );
        filled_refused("filenames", "Cargo.lock");
    }

    #[test]
    fn a_label_is_fifty_bytes_and_its_mark_goes_encoded() {
        filled_ok("label", "kind:bug");
        filled_ok("label", &"l".repeat(50));
        filled_ok("label", "a b");
        filled_ok("label", "kind/bug");
        filled_ok("label", "my mark");
        filled_ok("label", "a.b");
        filled_refused("label", "a\nb");
        filled_refused("label", &"l".repeat(51));
        for bad in ["/a", "a/", "a//b", "a/./b", "a/../b"] {
            filled_refused("label", bad);
        }
        // The mark of a proposal: the slash and the space speak their
        // percent forms inside the one part, the dot stands.
        let r = reach();
        let v = values();
        assert_eq!(
            typed_row("x", "label")
                .render(&r, &v, &taken("x", "kind/bug"))
                .expect("a mark of a proposal fills its part")
                .path,
            "/v9/things/kind%2Fbug"
        );
        assert_eq!(
            typed_row("x", "label")
                .render(&r, &v, &taken("x", "my mark"))
                .expect("a spaced mark fills its part")
                .path,
            "/v9/things/my%20mark"
        );
        // One spelling of a mark, the one the reach takes.
        for mark in ["kind:bug", "a:b/c d", "a.b-c_d"] {
            assert_eq!(
                typed_row("x", "label")
                    .render(&r, &v, &taken("x", mark))
                    .expect("a mark fills its part")
                    .path,
                format!(
                    "/v9/things/{}",
                    crate::reach::label_segment(mark).expect("a mark is one segment")
                ),
                "{mark}"
            );
        }
        // The literal of the row behind the value is held too, the old
        // refusals whole but the slash: a question mark, a hash, a
        // percent or a backslash in it, or in the value, never enters
        // the path; a plain literal of the row stands.
        for bad in ["?to=1", "#frag", "%41", "\\room"] {
            let r = reach();
            let v = values();
            assert!(
                typed_row_with("x", "label", Some(bad))
                    .render(&r, &v, &taken("x", "kind:bug"))
                    .is_err(),
                "a label row with the literal {bad:?} behind the value is refused, not sent"
            );
        }
        filled_refused("label", "a%41b");
        filled_refused("label", "a\\b");
        let r = reach();
        let v = values();
        assert_eq!(
            typed_row_with("x", "label", Some("-x"))
                .render(&r, &v, &taken("x", "my mark"))
                .expect("a plain literal behind the value stands")
                .path,
            "/v9/things/my%20mark-x"
        );
    }

    #[test]
    fn a_login_is_an_account_word() {
        filled_ok("login", "octo-cat");
        filled_ok("login", "app[bot]");
        // The account of a managed user is written name_company: one
        // underscore stands inside, and no more than one (tehas-app/
        // tehas-factory#5533).
        filled_ok("login", "name_company");
        filled_ok("login", "name_company[bot]");
        filled_refused("login", "_lead");
        filled_refused("login", "tail_");
        filled_refused("login", "a__b");
        filled_refused("login", "-lead");
        filled_refused("login", "a--b");
        filled_refused("login", "");
        filled_refused("login", &"a".repeat(40));
    }

    #[test]
    fn a_datetime_is_the_site_word() {
        filled_ok("datetime", "2027-01-01T00:00:00Z");
        filled_refused("datetime", "yesterday");
        filled_refused("datetime", "2027-13-01T00:00:00Z");
    }

    #[test]
    fn a_bool_is_a_truth() {
        filled_ok("bool", "true");
        filled_ok("bool", "false");
        filled_refused("bool", "yes");
        filled_refused("bool", "TRUE");
    }

    #[test]
    fn a_cursor_is_a_base64_word() {
        filled_ok("cursor", "abc-123_X=");
        filled_in_body_ok("cursor", "a1+/=_-");
        filled_ok("cursor", &"x".repeat(256));
        filled_refused("cursor", "a b");
        filled_refused("cursor", "");
        filled_in_body_refused("cursor", &"x".repeat(257));
    }

    #[test]
    fn a_text_runs_to_its_max_alone() {
        filled_ok("text(5)", "hello");
        filled_refused("text(5)", "toolong");
        filled_refused("text(5)", "a\nb");
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        // The closed list of the gate has no word for these kinds and
        // the fill trusts none outside it: a kind the checks answer not
        // says false, never true. The table's reader gives no `id` a
        // type either, so the fill refuses it as any other unknown word.
        filled_refused("shard", "anything");
        filled_refused("text", "without its bound");
        filled_refused("id", "MDQ6VXNlcjE");
    }

    #[test]
    fn a_path_value_holds_no_separator_and_no_percent() {
        // The five refusals of the path rule, read on the text kind,
        // the widest of the typed values: the slash that would make a
        // second part, the question mark and the hash that would end
        // the path, and the percent that would speak an encoded byte
        // stand free of the text's own check, and the control character
        // it refuses too, so the path rule must hold all five itself.
        filled_refused("text(20)", "a/b");
        filled_refused("text(20)", "a?b");
        filled_refused("text(20)", "a#b");
        filled_refused("text(20)", "a%2Fb");
        filled_refused("text(20)", "a\u{0}b");
        filled_ok("text(20)", "a-b_x.1");
    }

    #[test]
    fn a_path_part_never_names_a_folder_of_its_own() {
        // No row of the house puts the folder itself or the one above it
        // into a path, whatever the kind of the value: the widest kind of
        // all takes the two dots and the backslash as ordinary bytes, so
        // the path rule refuses a part that is exactly "." or ".." and
        // one that holds a backslash (tehas-app/tehas-factory#5533).
        filled_refused("client", ".");
        filled_refused("client", "..");
        filled_refused("client", "a\\b");
        filled_refused("text(20)", "..");
        filled_ok("client", "a.b");
    }

    const INSTALLATION: &str = "/v9/yards/{owner}/sheds/{name}/installation";
    const LISTINGS: &str = "/v9/installations";

    #[test]
    fn the_row_that_takes_nothing_shows_a_list_answer_whole() {
        // The App's installed list of the shipped entry carries no
        // answer part, and the code host answers it with a list, not
        // an object. What the row reads of the answer is nothing, so
        // a list is no fault of its shape: the row records itself
        // answered and the answer rides to the component whole,
        // empty or of its items (tehas-app/tehas-factory#5533).
        let r = reach();
        let v = values();
        for body in ["[]", r#"[{"id":12345,"account":{"id":7,"login":"acme"}}]"#] {
            let mut t = Taken::default();
            let shown = listings_row()
                .take(
                    &r,
                    &v,
                    &mut t,
                    now(),
                    &Proof {
                        status: 200,
                        body: body.as_bytes(),
                        sent: &[],
                    },
                )
                .expect("a list answer of a row with nothing to take is an answer");
            assert_eq!(
                shown,
                body.as_bytes(),
                "the answer rides to the component whole"
            );
            assert_eq!(
                t.proof("GET", LISTINGS),
                Some(RowProof {
                    answered: true,
                    equal: None
                }),
                "the row records itself answered"
            );
        }
    }

    #[test]
    fn a_row_that_takes_words_refuses_a_list_answer() {
        // The object ask stands where the row reads members: the
        // installation row takes words out of the answer, so a list
        // proves nothing of them and faults whole, the proof left
        // unrecorded the way a body of no object leaves it
        // (tehas-app/tehas-factory#5533).
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        assert_eq!(
            installation_row()
                .take(
                    &r,
                    &v,
                    &mut t,
                    now(),
                    &Proof {
                        status: 200,
                        body: br#"[{"id":12345}]"#,
                        sent: &[],
                    },
                )
                .unwrap_err(),
            Unproved::Shape,
            "a row that takes words asks an object, and a list is none"
        );
        assert_eq!(
            t.proof("GET", INSTALLATION),
            None,
            "the fault of the shape is not an answer told"
        );
    }

    #[test]
    fn the_row_proof_tells_an_equal_that_refused_from_the_other_faults() {
        // The end of a call asks its row three things: did it answer,
        // did its equal hold, and only else does it read unread. Today
        // an equal that refused was Shape, the same as a body of no
        // object: this law holds the three apart (tehas-app/tehas-factory#5533).
        let r = reach();
        let v = values();
        // The equal of the minted read is recorded held on the row that
        // carries one: the grant's own row names no equal at all, so its
        // record says none, and the equal is proved at the mint.
        let mut held = Taken::default();
        read_grant(&v, &mut held);
        assert_eq!(
            held.proof("GET", INSTALLATION),
            Some(RowProof {
                answered: true,
                equal: None
            }),
            "the row that names no equal records none"
        );
        assert_eq!(held.number("grant"), Some(12345));
        let rendered = token_row().render(&r, &v, &held).expect("the mint renders");
        token_row()
            .take(
                &r,
                &v,
                &mut held,
                now(),
                &Proof::of(&rendered, 200, &token_body(&full_grant())),
            )
            .expect("the mint of the selected token is proved");
        assert_eq!(
            held.proof("POST", &token_row().path),
            Some(RowProof {
                answered: true,
                equal: Some(true)
            }),
            "the equal of the mint is recorded held"
        );
        // Refused: the row answers, the equal does not hold, nothing is
        // taken, and the call reads the proof instead of an unread.
        let mut refused = Taken::default();
        read_grant(&v, &mut refused);
        let rendered = token_row()
            .render(&r, &v, &refused)
            .expect("the mint renders");
        token_row()
            .take(
                &r,
                &v,
                &mut refused,
                now(),
                &Proof::of(
                    &rendered,
                    200,
                    &token_body_of(&full_grant(), Some("all"), 1),
                ),
            )
            .map(|_| ())
            .expect_err("an equal that refused takes the answer whole");
        assert_eq!(
            refused.proof("POST", &token_row().path),
            Some(RowProof {
                answered: true,
                equal: Some(false)
            }),
            "the refusal of the equal is told whole"
        );
        assert!(
            refused.secret("token").is_none(),
            "an answer whose equal refused takes nothing"
        );
        // Not there: no 2xx, so the row answered nothing; the equal is
        // never asked of an answer that did not come.
        let mut absent = Taken::default();
        token_row()
            .take(
                &r,
                &v,
                &mut absent,
                now(),
                &Proof {
                    status: 404,
                    body: &token_body(&full_grant()),
                    sent: &[],
                },
            )
            .expect("a 404 is an answer of nothing, shown and taken none");
        assert_eq!(
            absent.proof("POST", &token_row().path),
            Some(RowProof {
                answered: false,
                equal: None
            }),
            "a row that answered nothing is told from one whose equal refused"
        );
        // A fault of another kind leaves the proof unrecorded: the
        // reader tells it from both above by the absence, and reads
        // unread.
        let mut faulty = Taken::default();
        assert_eq!(
            installation_row()
                .take(
                    &r,
                    &v,
                    &mut faulty,
                    now(),
                    &Proof {
                        status: 200,
                        body: b"no object here",
                        sent: &[],
                    },
                )
                .unwrap_err(),
            Unproved::Shape,
            "a body of no object stays a fault of the proof"
        );
        assert_eq!(
            faulty.proof("GET", INSTALLATION),
            None,
            "a fault is not an answer that refused its equal"
        );
        // A row that holds no equal records none: held is no answer of
        // a row that never asked one.
        let mut noequal = Taken::default();
        person_row()
            .take(
                &r,
                &v,
                &mut noequal,
                now(),
                &Proof {
                    status: 200,
                    body: br#"{"login":"acme-dev","id":7}"#,
                    sent: &[],
                },
            )
            .expect("the person row answers");
        assert_eq!(
            noequal.proof("GET", "/v9/user"),
            Some(RowProof {
                answered: true,
                equal: None
            }),
            "a row of no equal records no equal"
        );
    }

    #[test]
    fn needs_is_demanded_of_full_alone() {
        // The read scope's row holds reads and needs holds writes: the
        // read mint is sent, because needs is the demand of full and
        // every other scope is held by its own table alone
        // (tehas-app/tehas-factory#5533).
        let r = reach();
        let mut v = values();
        v.scope = Some(Scope::Read);
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        let rendered = token_row()
            .render(&r, &v, &t)
            .expect("the read scope mints on its own table alone");
        let body = String::from_utf8(rendered.body.clone().unwrap()).unwrap();
        assert!(
            body.contains("\"contents\":\"read\""),
            "the read scope goes at its row's own word: {body}"
        );
        assert!(
            !body.contains("\"contents\":\"write\""),
            "the needs of full asks nothing of the read scope: {body}"
        );
    }

    #[test]
    fn a_scope_never_asks_more_than_its_table() {
        // The permissions the render sends are the words of the
        // scope's own row, each at its row's level or lower: the full
        // arm cuts to the granted list, and a scope outside full sends
        // its row and nothing beside it (tehas-app/tehas-factory#5533).
        let r = reach();
        for (scope, want) in [
            (Scope::Read, vec!["contents"]),
            (Scope::Files, vec!["contents", "metadata"]),
            (
                Scope::Session,
                vec!["contents", "issues", "pull_requests", "metadata"],
            ),
        ] {
            let mut v = values();
            v.scope = Some(scope);
            let mut t = Taken::default();
            read_grant(&v, &mut t);
            let rendered = token_row()
                .render(&r, &v, &t)
                .unwrap_or_else(|why| panic!("{scope:?} mints on its own table: {why}"));
            // The order of the sent list is no promise: the words and
            // their levels are what the row's table binds.
            let sent: std::collections::BTreeSet<String> =
                rendered.perms.iter().map(|(n, _)| n.clone()).collect();
            let want_set: std::collections::BTreeSet<String> =
                want.iter().map(|w| w.to_string()).collect();
            assert_eq!(
                sent, want_set,
                "the {scope:?} scope sent other words than its table holds: {sent:?}"
            );
        }
    }

    /// The scope the host's lend is asked by takes the row named for the
    /// lend. A row `cycle-merge` never answers it, beside the lend's row
    /// or alone: a merge that is ever served takes no part of it.
    #[test]
    fn the_lends_scope_takes_the_lends_row_and_never_a_merges() {
        let r = reach();
        let mut v = values();
        v.scope = Some(Scope::CycleMerge);
        let mut t = Taken::default();
        read_grant(&v, &mut t);
        let lend = text(&[("contents", "write"), ("checks", "read")]);
        let merge = text(&[("contents", "write"), ("administration", "write")]);
        let mut both = token_row();
        let grants = both.grants.as_mut().expect("the mint row's grants");
        grants.insert("cycle-lend".to_string(), lend.clone());
        grants.insert("cycle-merge".to_string(), merge.clone());
        let sent = both.render(&r, &v, &t).expect("the lend mints").perms;
        assert_eq!(sent.into_iter().collect::<BTreeMap<_, _>>(), lend);
        let mut alone = token_row();
        let grants = alone.grants.as_mut().expect("the mint row's grants");
        grants.insert("cycle-merge".to_string(), merge);
        let err = alone.render(&r, &v, &t).unwrap_err();
        assert!(err.contains("no row here"), "{err}");
    }

    #[test]
    fn the_last_of_a_day_stands_and_the_over_a_day_is_refused() {
        // A row that keeps a count of seconds in place of a calendar
        // end: none, zero, and more than a day are refused, a day and
        // less is taken (tehas-app/tehas-factory#5533).
        let r = reach();
        let v = values();
        let mut tok = token_row();
        if let Some(answer) = tok.answer.as_mut() {
            answer.take.remove("until");
            answer.take.insert(
                "lasts".to_string(),
                vec![Member::Word("expires_in".to_string())],
            );
        }
        let body = |secs: u64| {
            json::write(&obj(vec![
                ("token", Word::Text("ghs_ABCdef123".to_string())),
                ("expires_in", Word::Number(Number::Pos(secs))),
                ("repository_selection", Word::Text("selected".to_string())),
                (
                    "permissions",
                    obj(vec![("metadata", Word::Text("read".to_string()))]),
                ),
                (
                    "repositories",
                    Word::Array(vec![obj(vec![
                        ("full_name", Word::Text("acme/widgets".to_string())),
                        ("id", Word::Number(Number::Pos(9))),
                    ])]),
                ),
            ]))
        };
        for secs in [1_u64, 3600, 86_400] {
            let mut t = Taken::default();
            let b = body(secs);
            tok.take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &b,
                    sent: &[],
                },
            )
            .unwrap_or_else(|why| panic!("a lasts of {secs} is within its day: {why:?}"));
            assert_eq!(t.number("lasts"), Some(secs), "the count stands as taken");
        }
        for (secs, why) in [
            (0_u64, "zero is no life"),
            (86_400 + 1, "past a day is no life either"),
        ] {
            let mut t = Taken::default();
            let b = body(secs);
            let got = tok.take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &b,
                    sent: &[],
                },
            );
            assert!(got.is_err(), "a lasts of {secs} is refused: {why}");
            assert!(
                !t.has("lasts"),
                "the refused count stands in no taken table"
            );
        }
        // None: a row that keeps a count reads it or the answer is no
        // answer: every other word of the row stands proved, only the
        // count is missing.
        let mut t = Taken::default();
        let b = json::write(&obj(vec![
            ("token", Word::Text("ghs_ABCdef123".to_string())),
            ("repository_selection", Word::Text("selected".to_string())),
            (
                "permissions",
                obj(vec![("metadata", Word::Text("read".to_string()))]),
            ),
            (
                "repositories",
                Word::Array(vec![obj(vec![
                    ("full_name", Word::Text("acme/widgets".to_string())),
                    ("id", Word::Number(Number::Pos(9))),
                ])]),
            ),
        ]));
        assert_eq!(
            tok.take(
                &r,
                &v,
                &mut t,
                now(),
                &Proof {
                    status: 200,
                    body: &b,
                    sent: &[],
                },
            )
            .unwrap_err(),
            Unproved::Shape,
            "a row that takes lasts reads it or the answer is no answer"
        );
    }

    #[test]
    fn the_opening_seeds_the_two_words_of_the_call() {
        // The call's own code and callback stand taken from the first
        // row: the opening seeds a closed list of the two words, and a
        // row of source taken fills from them (tehas-app/tehas-factory#5533).
        let mut t = Taken::default();
        t.seed("code", "CODE-9_x");
        t.seed("back", "https://host.test/cb");
        assert_eq!(t.text("code"), Some("CODE-9_x"));
        assert_eq!(t.text("back"), Some("https://host.test/cb"));
        // The fill of a taken-source variable reads the seeded word.
        let r = reach();
        let v = values();
        let rendered = typed_row_with("code", "code", None)
            .render(&r, &v, &t)
            .expect("the path part fills from the seeded code");
        assert!(
            rendered.path.contains("CODE-9_x"),
            "the taken source reads the opening's seed: {}",
            rendered.path
        );
    }

    #[test]
    fn a_literal_behind_a_value_crosses_into_the_path_too() {
        // The eight characters behind a value are part of the part sent:
        // the literal of the bot row stands, a separator behind a value
        // is refused as one inside it.
        let r = reach();
        let v = values();
        typed_row_with("x", "login", Some("[bot]"))
            .render(&r, &v, &taken("x", "octocat"))
            .expect("the bot's literal behind its account stands");
        for suffix in ["#z", "?z", "%z", "/z"] {
            assert!(
                typed_row_with("x", "word", Some(suffix))
                    .render(&r, &v, &taken("x", "value"))
                    .is_err(),
                "the literal {suffix:?} would cross into the path"
            );
        }
    }
}
