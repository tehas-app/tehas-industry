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

use super::{is_client_value, is_code, is_link, level_rank, Exact, Member, Reach};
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

/// What the call's answers gave so far, and which rows were sent. The
/// component holds no `Taken` and can make no value: only [`Exact::take`]
/// puts one here, from an answer the hop read itself. `Debug` prints
/// names alone.
#[derive(Default)]
pub struct Taken {
    vals: BTreeMap<String, Val>,
    rows: Vec<String>,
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

    /// Mark the row sent, answering whether it was sent before (H18).
    fn sent(&mut self, row: &Exact) -> bool {
        let key = format!("{} {}", row.method, row.path);
        if self.rows.iter().any(|k| k == &key) {
            return true;
        }
        self.rows.push(key);
        false
    }

    fn set(&mut self, name: &str, val: Val) {
        self.vals.insert(name.to_string(), val);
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
    /// The answer's end is past, or more than a day ahead.
    Expired,
    /// A secret of the answer is not a secret's shape.
    Secret,
}

/// The scope as the entry words it, or None for one this copy does not
/// know: a scope with no word, and no row, is refused.
fn scope_word(scope: Scope) -> Option<&'static str> {
    match scope {
        Scope::Full => Some("full"),
        Scope::Cycle => Some("cycle"),
        Scope::CycleMerge => Some("cycle-merge"),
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
        let body = match &self.body {
            None => None,
            Some(shape) => {
                let word = self.fill_body(shape, v, t, &mut sent)?;
                let bytes = json::write(&word);
                // The repository is always named on a mint: a row of
                // grants that takes a token without naming one would
                // mint it over every repository the installation holds.
                if self.grants.is_some() && self.takes_token() && !names_a_repository(&word) {
                    return Err("a mint would name no repository".to_string());
                }
                Some(bytes)
            }
        };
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
        let entries = match &answer {
            Word::Object(entries) => entries,
            _ => return Err(Unproved::Shape),
        };
        if t.sent(self) {
            return Err(Unproved::Shape);
        }
        let shown = |answer: &Word| self.shown(answer, proof.body);
        if !(200..=299).contains(&proof.status) {
            return Ok(shown(&answer));
        }
        let Some(answer_def) = &self.answer else {
            // A row with nothing to take shows its answer whole.
            return Ok(shown(&answer));
        };
        for (member, want) in &answer_def.equal {
            match entries.iter().find(|(k, _)| k == member) {
                Some((_, Word::Text(have))) if have == want => {}
                _ => return Err(Unproved::Shape),
            }
        }
        let mut got: Vec<(String, Val)> = Vec::new();
        for (word, path) in &answer_def.take {
            let value = walk(entries, path)?;
            let val = self.prove(word, value, v, proof.sent, now)?;
            got.push((word.clone(), val));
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
        if in_path && var.ty.strip_suffix('?').unwrap_or(&var.ty) == "scope" {
            return Err("a scope becomes the object of permissions, never a path part");
        }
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
                "name" => v.name.clone().ok_or("the call gave no name")?,
                _ => {
                    if var.ty == "scope" {
                        return Err("a scope becomes the object of permissions, never a string");
                    }
                    return Err("the call gave no argument for this part");
                }
            },
            super::Source::Taken => match t.text(name) {
                Some(x) => x.to_string(),
                None => match t.number(name) {
                    Some(n) => n.to_string(),
                    None => return Err("the call has taken no value for this part"),
                },
            },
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
        let ty = var.ty.strip_suffix('?').unwrap_or(&var.ty);
        let takes = match ty {
            "code" => is_code(&raw),
            "link" => is_link(&raw),
            "client" => is_client_value(&raw),
            "word" => super::is_word(&raw),
            _ => true,
        };
        if !takes {
            return Err("a filled value is not of the kind its row declared");
        }
        Ok(match &var.after {
            Some(a) => format!("{raw}{a}"),
            None => raw,
        })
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
        // what it guards guessing (3.8).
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
            "lasts" => match value {
                Word::Number(Number::Pos(n)) if *n > 0 && *n <= 86_400 => Ok(Val::Number(*n)),
                Word::Number(Number::Pos(n)) if *n > 86_400 => Err(Unproved::Expired),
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

/// Whether a rendered mint body names a repository: a `repository` of
/// text not empty, or a `repository_ids` list with a member. The mint
/// is never sent on a body that names none: a token of every
/// repository the installation holds is wider than any call asked.
fn names_a_repository(word: &Word) -> bool {
    match word {
        Word::Object(entries) => entries.iter().any(|(k, v)| match (k.as_str(), v) {
            ("repository", Word::Text(t)) => !t.is_empty(),
            ("repository_ids", Word::Array(list)) => !list.is_empty(),
            _ => false,
        }),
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
        conversion_row, exchange_row, installation_row, mint_grants, person_row, reach, shape_map,
        takes, token_row, word_member,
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
        json::write(&obj(vec![
            ("repository_selection", Word::Text("selected".to_string())),
            ("permissions", perms(granted)),
            ("id", Word::Number(Number::Pos(12345))),
            (
                "account",
                obj(vec![
                    ("id", Word::Number(Number::Pos(7))),
                    ("login", Word::Text("acme".to_string())),
                ]),
            ),
        ]))
    }

    fn token_body(sent: &[(&str, &str)]) -> Vec<u8> {
        json::write(&obj(vec![
            ("token", Word::Text("ghs_ABCdef123".to_string())),
            (
                "repository",
                obj(vec![
                    ("full_name", Word::Text("acme/widgets".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ]),
            ),
            ("permissions", perms(sent)),
            ("expires_at", Word::Text(UNTIL.to_string())),
        ]))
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
            body.contains("acme/widgets"),
            "the mint names the repository"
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

    /// A token answer whole, save the end it names.
    fn token_body_with(end: (&str, Word)) -> Vec<u8> {
        json::write(&obj(vec![
            ("token", Word::Text("ghs_ABCdef123".to_string())),
            (
                "repository",
                obj(vec![
                    ("full_name", Word::Text("acme/widgets".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ]),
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
            (
                "repository",
                obj(vec![
                    ("full_name", Word::Text("acme/widgets".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ]),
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
        let body = json::write(&obj(vec![("pem", Word::Text("not-a-key".to_string()))]));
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
        let body = json::write(&obj(vec![(
            "pem",
            Word::Text(pem("RSA PRIVATE KEY", "RSA PRIVATE KEY")),
        )]));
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
            let body = json::write(&obj(vec![("pem", Word::Text(pem(header, footer)))]));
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
        let body = json::write(&obj(vec![(
            "pem",
            Word::Text("-----BEGIN PRIVATE KEY-----\nQUJDRA==\n".to_string()),
        )]));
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
        tok.body = Some(shape_map(&[("repository", "{repo}")]));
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
            (
                "repository",
                obj(vec![
                    ("full_name", Word::Text("other/thing".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ]),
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
            (
                "repository",
                obj(vec![
                    ("full_name", Word::Text("ACME/WIDGETS".to_string())),
                    ("id", Word::Number(Number::Pos(99))),
                ]),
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
                    ("login", Word::Text("janit".to_string())),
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
        assert_eq!(t.text("account-login"), Some("janit"));
    }

    #[test]
    fn the_person_row_takes_the_account_whole() {
        let r = reach();
        let v = values();
        let mut t = Taken::default();
        let body = b"{\"login\":\"janit\",\"id\":7,\"site_admin\":false}";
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
        assert_eq!(t.text("login"), Some("janit"));
        assert_eq!(t.number("account-id"), Some(7));
        assert_eq!(t.text("account-login"), Some("janit"));
        // No show named: the answer goes to the component whole.
        assert!(String::from_utf8_lossy(&shown).contains("site_admin"));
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
}
