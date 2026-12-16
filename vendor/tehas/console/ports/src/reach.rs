//! The reach: what one adapter may ask of its origin, said once in
//! tehas's words. The plugin's manifest declares it and the release's
//! vetted entry holds it, so the host and the gateway read the same
//! bytes; no core names a supplier's path, field or document.
//!
//! A path is a root's or a row's: [`Reach::roots`] open the origin,
//! [`Reach::persisted`] is the one document the origin keeps for the
//! instance, [`Reach::exact`] are the rows read by their shape alone,
//! and [`Reach::chosen`] are the writes a person makes. The rest of the
//! fields say how a search reads ([`Search`]), how an authored document
//! is written back ([`Authored`]), how an answer is taken apart
//! ([`Answers`]) and which headers cross ([`Headers`]).
//!
//! [`Reach::check`] holds the laws a reach must keep before a host
//! trusts it: a broken shape is refused by name, and the whole table
//! goes with it. [`Reach::template`] answers the host's question, which
//! class a path is of; [`Reach::filled`] answers the gateway's, which
//! fits the request on the instance's repository may stand.

#[cfg(test)]
mod laws;
mod search;

use serde::de::{Error, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;

/// Most roots one reach opens.
const ROOTS_MAX: usize = 4;
/// Most exact rows one reach holds.
const EXACT_MAX: usize = 32;
/// Most chosen writes one reach holds.
const CHOSEN_MAX: usize = 16;
/// Most words in any one list, and the most locators.
const WORDS_MAX: usize = 64;
/// Longest path, in characters.
const PATH_MAX: usize = 256;
/// Longest own word of an authored document.
const OWN_MAX: usize = 32;

/// Who pays for a call: the factory's credential, a person's, or none.
/// An exact row names the class of its callers, and the gateway takes a
/// row only for the class of the call before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    /// The factory's own credential.
    Factory,
    /// A person's credential, held by the host.
    Person,
    /// No credential at all.
    None,
}

/// Where a variable's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The host fills it from the instance: the repository's owner and
    /// name, and nothing else.
    Instance,
    /// The caller gives it with the request.
    Argument,
    /// The host's intent fills it: what the person is doing.
    Intent,
    /// The adapter names it. Never on a write.
    Adapter,
}

/// A value a row holds in its body, plain JSON at rest: no numbers with
/// a point, no negative number, nothing that is no data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A truth.
    Bool(bool),
    /// A whole number.
    Number(u64),
    /// Text.
    Text(String),
    /// A list of values.
    List(Vec<Shape>),
    /// A map of names to values.
    Map(BTreeMap<String, Shape>),
}

impl Serialize for Shape {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Shape::Bool(b) => s.serialize_bool(*b),
            Shape::Number(n) => s.serialize_u64(*n),
            Shape::Text(t) => s.serialize_str(t),
            Shape::List(list) => {
                let mut out = s.serialize_seq(Some(list.len()))?;
                for x in list {
                    out.serialize_element(x)?;
                }
                out.end()
            }
            Shape::Map(map) => {
                let mut out = s.serialize_map(Some(map.len()))?;
                for (k, v) in map {
                    out.serialize_entry(k, v)?;
                }
                out.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Shape {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Shape;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a bool, a whole number, text, a list or a map")
            }
            fn visit_bool<E: Error>(self, b: bool) -> Result<Shape, E> {
                Ok(Shape::Bool(b))
            }
            fn visit_u64<E: Error>(self, n: u64) -> Result<Shape, E> {
                Ok(Shape::Number(n))
            }
            fn visit_i64<E: Error>(self, n: i64) -> Result<Shape, E> {
                u64::try_from(n)
                    .map(Shape::Number)
                    .map_err(|_| E::custom("a number is no fewer than none"))
            }
            fn visit_u128<E: Error>(self, n: u128) -> Result<Shape, E> {
                u64::try_from(n)
                    .map(Shape::Number)
                    .map_err(|_| E::custom("a number is too many"))
            }
            fn visit_str<E: Error>(self, t: &str) -> Result<Shape, E> {
                Ok(Shape::Text(t.to_string()))
            }
            fn visit_borrowed_str<E: Error>(self, t: &'de str) -> Result<Shape, E> {
                Ok(Shape::Text(t.to_string()))
            }
            fn visit_string<E: Error>(self, t: String) -> Result<Shape, E> {
                Ok(Shape::Text(t))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Shape, A::Error> {
                let mut list = Vec::new();
                while let Some(x) = a.next_element::<Shape>()? {
                    list.push(x);
                }
                Ok(Shape::List(list))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Shape, A::Error> {
                let mut map = BTreeMap::new();
                while let Some((k, v)) = a.next_entry::<String, Shape>()? {
                    map.insert(k, v);
                }
                Ok(Shape::Map(map))
            }
        }
        d.deserialize_any(Any)
    }
}

/// One root the reach opens: an origin, a path of whole segments, and
/// the words no bound segment may be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Root {
    /// The origin this root opens.
    pub origin: String,
    /// The path: whole segments, literals and `{owner}`, `{name}` or
    /// `{repo}`. The first segment is a literal, and the owner and the
    /// repository are each named by a segment of their own.
    pub path: String,
    /// Words no segment bound by this root may be: a word that would
    /// make the path read as another shape.
    pub barred: Vec<String>,
}

/// One variable of an exact row: its kind and where its value comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Var {
    /// The kind, a contract word such as `text(256)` or `word`.
    pub ty: String,
    /// Where the value comes from.
    pub source: Source,
}

/// One row read by its shape alone. The row is the route: an origin, a
/// method, a path, and what a call may carry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Exact {
    /// The origin the row asks.
    pub origin: String,
    /// The method, one of `GET`, `POST`, `PATCH`, `PUT`, `DELETE`.
    pub method: String,
    /// The path, whole segments; past a root no segment is that root's
    /// first literal, a barred word, or an escape.
    pub path: String,
    /// Each variable the path and the call name, by its name.
    pub vars: BTreeMap<String, Var>,
    /// Each query key the row takes, with its kind. Free text is the
    /// search key's and the order keys' alone, and on a search row.
    pub keys: BTreeMap<String, String>,
    /// The body the row holds whole, or none. A write carries none.
    pub body: Option<Shape>,
    /// The class of the calls this row serves.
    pub credential: Class,
    /// Set on the one row a search reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<bool>,
    /// The ports this row answers, each a contract port.
    pub methods: Vec<String>,
}

/// One write a person makes, the body with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chosen {
    /// The method, one of `POST`, `PATCH`, `PUT`, `DELETE`.
    pub method: String,
    /// The path, whole segments.
    pub path: String,
}

/// The one document the origin keeps for the instance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Persisted {
    /// The origin that keeps it.
    pub origin: String,
    /// The path, whole segments.
    pub path: String,
}

/// How a search reads, in tehas's words. The rule is here, the words to
/// match are the reach's: [`Search::searched`] answers which variables
/// of a text are search strings, and [`Search::one_repository`] whether
/// one string asks the instance's repository alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Search {
    /// The qualifier that names the repository, held exactly once and
    /// equal to the instance's. In no other list of the reach.
    pub scope: String,
    /// Words that qualify by a plain value. None begins as a locator.
    pub plain: Vec<String>,
    /// Words that qualify by a date. None begins as a locator.
    pub dated: Vec<String>,
    /// Words no term may carry: they would scope to another repository
    /// or an account.
    pub refused: Vec<String>,
    /// The field a search is read under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// The argument the string is given to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub argument: Option<String>,
    /// The query key the string rides as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Each order key, with the words it takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<BTreeMap<String, Vec<String>>>,
}

/// How an authored document is written back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authored {
    /// The path the document is written to, whole segments.
    pub path: String,
    /// The method: `PATCH`, `PUT` or `POST`.
    pub write: String,
    /// The fields that name the document.
    pub id: Vec<String>,
    /// The fields that name its author.
    pub author: Vec<String>,
    /// The fields that name its kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Vec<String>>,
    /// The word that marks a document of ours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<String>,
}

/// Where an answer's lists of items came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnswerRoot {
    /// Ours.
    Own,
    /// Found among the rest.
    Found,
    /// The answer about us alone.
    #[serde(rename = "self")]
    This,
    /// Named by ids.
    Ids,
}

/// How an answer is taken apart: which fields hold it, and which name
/// what it speaks of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answers {
    /// The field the answer's body rides under.
    pub data: String,
    /// Each list by its name, with where its items came from.
    pub roots: BTreeMap<String, AnswerRoot>,
    /// How a thing in an answer is identified.
    pub identity: AnswerIdentity,
    /// The fields that point at other answers.
    pub references: Vec<String>,
    /// The fields that name an account.
    pub accounts: Vec<String>,
    /// The keys that name an account inside a map.
    pub account_keys: Vec<String>,
    /// The fields that name us.
    pub self_keys: Vec<String>,
    /// The fields that name a stub: a thing named but not read.
    pub stub_keys: Vec<String>,
    /// The fields that hold a bare word where a map is expected.
    pub bare_keys: Vec<String>,
    /// The field of a page's next part.
    pub connection: Vec<String>,
    /// The field the items of a page ride under.
    pub items: String,
    /// The fields that name what a thing links to.
    pub linked: Vec<String>,
    /// The field that says where an answer was cut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<String>,
}

/// How a thing in an answer is identified.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerIdentity {
    /// The fields that carry the address.
    pub at: Vec<String>,
    /// The field that carries the number.
    pub number: String,
    /// The field that carries the name.
    pub name: String,
}

/// The headers that cross: which are sent, which are read back.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Headers {
    /// The headers a call may send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send: Option<Vec<String>>,
    /// The headers an answer may carry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<Vec<String>>,
    /// The header that carries the request's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// What one adapter may ask of its origin, said once. The manifest
/// declares it and the vetted entry holds it, byte for byte the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reach {
    /// The roots the reach opens, one to four.
    pub roots: Vec<Root>,
    /// Words that name a repository or an account in a query key,
    /// beside the ones the rule always holds.
    #[serde(default)]
    pub locators: Vec<String>,
    /// The rows read by their shape alone.
    #[serde(default)]
    pub exact: Vec<Exact>,
    /// The writes a person makes.
    #[serde(default)]
    pub chosen: Vec<Chosen>,
    /// The one document the origin keeps for the instance.
    #[serde(default)]
    pub persisted: Option<Persisted>,
    /// How a search reads, when the reach has one.
    #[serde(default)]
    pub search: Option<Search>,
    /// How an authored document is written back, when there is one.
    #[serde(default)]
    pub authored: Option<Authored>,
    /// How an answer is taken apart. Held whenever the reach persists.
    #[serde(default)]
    pub answers: Option<Answers>,
    /// The headers that cross.
    #[serde(default)]
    pub headers: Headers,
}

/// Which class a path is of. Every fit the gateway gives is a call it
/// admits: none of them is a refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fit<'a> {
    /// The path is of a root, on the instance's repository.
    Root,
    /// The path is the persisted document.
    Persisted,
    /// The path is an exact row.
    Exact(&'a Exact),
}

/// What a caller asks the gateway: an origin, a method, a path and the
/// query that rides with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked<'a> {
    /// The origin the call goes to.
    pub origin: &'a str,
    /// The method, spelled as the reach spells it.
    pub method: &'a str,
    /// The path, as it came.
    pub path: &'a str,
    /// The query, without its `?`, as it came: it is read once through
    /// the same eyes as the path, so a semicolon or a stray or double
    /// percent holds the whole request back.
    pub query: Option<&'a str>,
}

/// The words that name a repository or an account when a query key
/// holds one. A key is held to them whole, word by word.
const LOCATORS: [&str; 7] = ["owner", "name", "repo", "org", "user", "account", "login"];

/// The methods of a write.
const WRITES: [&str; 4] = ["POST", "PATCH", "PUT", "DELETE"];

/// The methods the reach admits at all.
const METHODS: [&str; 5] = ["GET", "POST", "PATCH", "PUT", "DELETE"];

impl Reach {
    /// The laws the reach must keep, named at the first that breaks. A
    /// reach that breaks one is refused whole: no host reads half of it.
    pub fn check(&self) -> Result<(), String> {
        if self.roots.is_empty() || self.roots.len() > ROOTS_MAX {
            return Err(format!(
                "the reach names {} roots: between one and {ROOTS_MAX}",
                self.roots.len()
            ));
        }
        for (n, root) in self.roots.iter().enumerate() {
            if !is_origin(&root.origin) {
                return Err(format!("root {n} names no origin: {}", root.origin));
            }
            if !is_path(&root.path) || root.path.contains('%') {
                return Err(format!("root {n} has no path it is: {}", root.path));
            }
            let segs = segments(&root.path);
            if segs[0].starts_with('{') {
                return Err(format!("root {n} opens on a variable: {}", root.path));
            }
            let names_pair = segs.contains(&"{owner}") && segs.contains(&"{name}");
            let names_repo = segs.contains(&"{repo}");
            if !(names_pair ^ names_repo) {
                return Err(format!(
                    "root {n} names the owner and the repository, or the repository alone, once: {}",
                    root.path
                ));
            }
            for s in &segs {
                let var = s
                    .strip_prefix('{')
                    .and_then(|s| s.strip_suffix('}'))
                    .unwrap_or(s);
                if (s.starts_with('{') || s.ends_with('}'))
                    && !matches!(var, "owner" | "name" | "repo")
                {
                    return Err(format!("root {n} holds no root variable: {s}"));
                }
                if !s.starts_with('{') && (s.contains('{') || s.contains('}')) {
                    return Err(format!("root {n} holds braces in a literal: {s}"));
                }
            }
            for w in &root.barred {
                if !is_word(w) {
                    return Err(format!("root {n} bars no word: {w}"));
                }
            }
        }
        if self.locators.len() > WORDS_MAX || self.locators.iter().any(|w| !is_word(w)) {
            return Err("a locator is no word, or there are too many".to_string());
        }
        if self.exact.len() > EXACT_MAX {
            return Err(format!("the reach holds {} exact rows", self.exact.len()));
        }
        if self.chosen.len() > CHOSEN_MAX {
            return Err(format!("the reach holds {} chosen rows", self.chosen.len()));
        }
        let scope = self.search.as_ref().map(|s| s.scope.as_str());
        for (n, row) in self.exact.iter().enumerate() {
            self.check_exact(n, row, scope)?;
        }
        for (a, x) in self.exact.iter().enumerate() {
            for b in self.exact.iter().skip(a + 1) {
                if x.method == b.method && x.path == b.path {
                    return Err(format!("two rows are one route: {} {}", x.method, x.path));
                }
            }
        }
        for (n, row) in self.chosen.iter().enumerate() {
            if !WRITES.contains(&row.method.as_str()) {
                return Err(format!(
                    "chosen row {n} writes with no write: {}",
                    row.method
                ));
            }
            if !is_path(&row.path) || row.path.contains('%') {
                return Err(format!("chosen row {n} has no path it is: {}", row.path));
            }
            check_free_of_roots(self, &row.path, &format!("chosen row {n}"))?;
        }
        if let Some(p) = &self.persisted {
            if !is_origin(&p.origin) {
                return Err(format!("the document names no origin: {}", p.origin));
            }
            if !is_path(&p.path) || p.path.contains('%') {
                return Err(format!("the document has no path it is: {}", p.path));
            }
            if self
                .exact
                .iter()
                .any(|r| r.origin == p.origin && r.path == p.path)
            {
                return Err(format!("a route is a row and the document: {}", p.path));
            }
        }
        if self.persisted.is_some() && self.answers.is_none() {
            return Err("the reach persists with no answers".to_string());
        }
        if let Some(s) = &self.search {
            self.check_search(s)?;
        }
        if let Some(a) = &self.authored {
            if !is_path(&a.path) || a.path.contains('%') {
                return Err(format!("the authored path is none: {}", a.path));
            }
            if !matches!(a.write.as_str(), "PATCH" | "PUT" | "POST") {
                return Err(format!("the authored write is no write: {}", a.write));
            }
            for w in &a.id {
                if !is_word(w) {
                    return Err(format!("the authored id names no word: {w}"));
                }
            }
            for w in &a.author {
                if !is_word(w) {
                    return Err(format!("the authored author names no word: {w}"));
                }
            }
            if let Some(kinds) = &a.kind {
                for w in kinds {
                    if !is_word(w) {
                        return Err(format!("the authored kind names no word: {w}"));
                    }
                }
            }
            if a.own
                .as_ref()
                .is_some_and(|o| o.is_empty() || o.len() > OWN_MAX)
            {
                return Err("the authored own is no word of its own".to_string());
            }
        }
        if let Some(a) = &self.answers {
            self.check_answers(a)?;
        }
        for w in self
            .headers
            .send
            .iter()
            .chain(self.headers.read.iter())
            .flat_map(|l| l.iter())
        {
            if !is_word(w) {
                return Err(format!("a header names no word: {w}"));
            }
        }
        if let Some(r) = &self.headers.request_id {
            if !is_word(r) {
                return Err(format!("the request id header names no word: {r}"));
            }
        }
        Ok(())
    }

    /// The host's question: which class a path is of. A row is a row
    /// even under a root; a path no route names is refused by name.
    pub fn template(
        &self,
        origin: &str,
        method: &str,
        path: &str,
    ) -> Result<Fit<'_>, &'static str> {
        if let Some(row) = self
            .exact
            .iter()
            .find(|r| r.origin == origin && r.method == method && row_matches(&r.path, path))
        {
            return Ok(Fit::Exact(row));
        }
        if method == "GET"
            && self
                .persisted
                .as_ref()
                .is_some_and(|p| p.origin == origin && p.path == path)
        {
            return Ok(Fit::Persisted);
        }
        if self
            .roots
            .iter()
            .any(|r| r.origin == origin && bound_by(&segments(&r.path), &segments(path)).is_some())
        {
            return Ok(Fit::Root);
        }
        Err("no route names this path")
    }

    /// The gateway's question: the fits of that class alone, none of
    /// them a refusal. The path is decoded once, its dot segments are
    /// taken at their word, and a path that lies about either fits
    /// nothing. A row is a fit for its class alone, and takes a key no
    /// row names not.
    pub fn filled<'a>(&'a self, repo: &str, class: Class, asked: &Asked<'_>) -> Vec<Fit<'a>> {
        if asked.path.contains(';') {
            return Vec::new();
        }
        let Some(raw) = percent(asked.path) else {
            return Vec::new();
        };
        if raw.contains('%') || raw.contains(';') {
            return Vec::new();
        }
        let Some(path) = dots(&raw) else {
            return Vec::new();
        };
        let raw_query = asked.query.unwrap_or("");
        if raw_query.contains(';') {
            return Vec::new();
        }
        let Some(raw_query) = percent(raw_query) else {
            return Vec::new();
        };
        if raw_query.contains('%') || raw_query.contains(';') {
            return Vec::new();
        }
        let keys: Vec<String> = query_keys(Some(raw_query.as_str()));
        let mut out = Vec::new();
        for row in &self.exact {
            if row.origin != asked.origin
                || row.method != asked.method
                || row.credential != class
                || !row_matches(&row.path, &path)
                || !row_fills(row, &path, repo)
            {
                continue;
            }
            if self.row_takes(row, &keys) {
                out.push(Fit::Exact(row));
            }
        }
        if asked.method == "GET"
            && self
                .persisted
                .as_ref()
                .is_some_and(|p| p.origin == asked.origin && p.path == path)
        {
            out.push(Fit::Persisted);
        }
        for root in &self.roots {
            if root.origin != asked.origin || !root_fills(root, &path, repo) {
                continue;
            }
            if !keys.iter().any(|k| self.key_is_scoped(k, root)) {
                out.push(Fit::Root);
            }
        }
        out
    }

    /// Whether an exact row takes a request's keys: each is a key the
    /// row names, a variable the caller gives, or, on a search row, the
    /// search key and an order key.
    fn row_takes(&self, row: &Exact, keys: &[String]) -> bool {
        keys.iter().all(|k| {
            let k = k.as_str();
            row.keys.contains_key(k)
                || row.vars.iter().any(|(name, v)| {
                    name == k && matches!(v.source, Source::Argument | Source::Intent)
                })
                || row.search == Some(true)
                    && self.search.as_ref().is_some_and(|s| {
                        s.key.as_deref() == Some(k)
                            || s.order.as_ref().is_some_and(|o| o.contains_key(k))
                    })
        })
    }

    /// Whether a query key names a repository or an account: one of the
    /// words whole, or one the reach names beside them. A `name` past a
    /// root that names the owner and the repository is the label's.
    fn key_is_scoped(&self, key: &str, root: &Root) -> bool {
        let k = key.to_ascii_lowercase();
        let parts: Vec<&str> = k
            .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
            .filter(|p| !p.is_empty())
            .collect();
        let names_both = {
            let segs = segments(&root.path);
            segs.contains(&"{owner}") && segs.contains(&"{name}")
        };
        LOCATORS
            .iter()
            .copied()
            .chain(self.locators.iter().map(|s| s.as_str()))
            .any(|w| {
                if w == "name" && k == "name" && names_both {
                    return false;
                }
                parts.iter().any(|p| p.starts_with(w))
            })
    }

    /// The laws of one exact row.
    fn check_exact(&self, n: usize, row: &Exact, scope: Option<&str>) -> Result<(), String> {
        let at = format!("row {n}");
        if !is_origin(&row.origin) {
            return Err(format!("{at} names no origin: {}", row.origin));
        }
        if !METHODS.contains(&row.method.as_str()) {
            return Err(format!("{at} asks by no method: {}", row.method));
        }
        if !is_path(&row.path) || row.path.contains('%') {
            return Err(format!("{at} has no path it is: {}", row.path));
        }
        if row.search == Some(false) {
            return Err(format!("{at} says its search is none"));
        }
        if row.methods.is_empty() {
            return Err(format!("{at} answers no port"));
        }
        if row.methods.iter().any(|m| !is_port(m))
            || row
                .methods
                .iter()
                .enumerate()
                .any(|(a, x)| row.methods[a + 1..].iter().any(|y| x == y))
        {
            return Err(format!("{at} names no port of its own"));
        }
        if WRITES.contains(&row.method.as_str()) {
            if row.body.is_some() {
                return Err(format!("{at} writes with a body it holds"));
            }
            if row.vars.values().any(|v| v.source == Source::Adapter) {
                return Err(format!("{at} writes from the adapter's word"));
            }
        }
        let segs = segments(&row.path);
        for s in &segs {
            if s.contains('%') {
                return Err(format!("{at} escapes inside its path: {s}"));
            }
            if *s == "text" {
                return Err(format!("{at} carries free text in its path"));
            }
            if let Some(name) = s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                if let Some(v) = row.vars.get(name) {
                    if ty_is_text(&v.ty) {
                        return Err(format!("{at} fills a segment with free text: {name}"));
                    }
                }
            }
        }
        for s in &segs {
            if let Some(name) = s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                if !row.vars.contains_key(name) {
                    return Err(format!("{at} binds {name} with no variable for it"));
                }
            }
        }
        for (name, v) in &row.vars {
            if !is_word(name) {
                return Err(format!("{at} names no variable: {name}"));
            }
            if v.ty.is_empty() || !v.ty.chars().all(|c| c.is_ascii_graphic()) {
                return Err(format!("{at} gives {name} no kind"));
            }
            if LOCATORS.contains(&name.as_str()) && v.source != Source::Instance {
                return Err(format!("{at} fills the locator {name} from elsewhere"));
            }
            if v.source == Source::Instance && !matches!(name.as_str(), "owner" | "name" | "repo") {
                return Err(format!("{at} fills {name} from the instance alone"));
            }
        }
        for (k, ty) in &row.keys {
            if !is_word(k) {
                return Err(format!("{at} names no key: {k}"));
            }
            if ty_is_text(ty)
                && !(row.search == Some(true)
                    && self.search.as_ref().is_some_and(|s| {
                        s.key.as_deref() == Some(k.as_str())
                            || s.order.as_ref().is_some_and(|o| o.contains_key(k.as_str()))
                    }))
            {
                return Err(format!("{at} carries free text in the key {k}"));
            }
        }
        if let Some(scope) = scope {
            if row.keys.keys().any(|k| k == scope) {
                return Err(format!("the scope {scope} is in a row's keys"));
            }
        }
        check_free_of_roots(self, &row.path, &at)
    }

    /// The laws of the search: its scope is the instance's and its
    /// alone, and none of its words begins as a locator.
    fn check_search(&self, s: &Search) -> Result<(), String> {
        if !is_word(&s.scope) {
            return Err(format!("the scope names no word: {}", s.scope));
        }
        for list in [&s.plain, &s.dated, &s.refused] {
            for w in list {
                if !is_word(w) {
                    return Err(format!("the search names no word: {w}"));
                }
            }
        }
        for list in [&s.plain, &s.dated] {
            for w in list {
                let low = w.to_ascii_lowercase();
                if LOCATORS.iter().any(|p| low.starts_with(p)) {
                    return Err(format!("the search word {w} begins as a locator"));
                }
            }
        }
        for w in self
            .locators
            .iter()
            .chain(self.exact.iter().flat_map(|r| r.keys.keys()))
            .chain(self.exact.iter().flat_map(|r| r.vars.keys()))
            .chain(self.roots.iter().flat_map(|r| r.barred.iter()))
        {
            if w == &s.scope {
                return Err(format!("the scope {} is in another list", s.scope));
            }
        }
        if let Some(f) = &s.field {
            if !is_word(f) {
                return Err(format!("the search field names no word: {f}"));
            }
        }
        if let Some(a) = &s.argument {
            if !is_word(a) {
                return Err(format!("the search argument names no word: {a}"));
            }
        }
        if let Some(k) = &s.key {
            if !is_word(k) {
                return Err(format!("the search key names no word: {k}"));
            }
        }
        if let Some(order) = &s.order {
            for (k, words) in order {
                if !is_word(k) || words.is_empty() || words.iter().any(|w| !is_word(w)) {
                    return Err(format!("the order {k} names no words"));
                }
            }
        }
        Ok(())
    }

    /// The laws of the answers: every field it names is a word.
    fn check_answers(&self, a: &Answers) -> Result<(), String> {
        let fields = std::iter::once(a.data.as_str())
            .chain(a.roots.keys().map(|k| k.as_str()))
            .chain(a.identity.at.iter().map(|s| s.as_str()))
            .chain(std::iter::once(a.identity.number.as_str()))
            .chain(std::iter::once(a.identity.name.as_str()))
            .chain(a.references.iter().map(|s| s.as_str()))
            .chain(a.accounts.iter().map(|s| s.as_str()))
            .chain(a.account_keys.iter().map(|s| s.as_str()))
            .chain(a.self_keys.iter().map(|s| s.as_str()))
            .chain(a.stub_keys.iter().map(|s| s.as_str()))
            .chain(a.bare_keys.iter().map(|s| s.as_str()))
            .chain(a.connection.iter().map(|s| s.as_str()))
            .chain(std::iter::once(a.items.as_str()))
            .chain(a.linked.iter().map(|s| s.as_str()))
            .chain(a.cut.iter().map(|s| s.as_str()));
        for w in fields {
            if !is_word(w) {
                return Err(format!("the answers name no word: {w}"));
            }
        }
        Ok(())
    }
}

/// A path's bound segments against a template: the values at the
/// braces, or None when the segments do not come together.
fn bound_by(template: &[&str], given: &[&str]) -> Option<Vec<String>> {
    if template.len() != given.len() {
        return None;
    }
    let mut bound = Vec::new();
    for (t, g) in template.iter().zip(given) {
        if t.starts_with('{') {
            bound.push(g.to_string());
        } else if t != g {
            return None;
        }
    }
    Some(bound)
}

/// Whether a request path is a row's: the same segments, with the
/// row's braces bound by any value.
fn row_matches(row_path: &str, path: &str) -> bool {
    bound_by(&segments(row_path), &segments(path)).is_some()
}

/// Whether an instance variable of the row is filled by the instance's
/// repository, segment by segment.
fn row_fills(row: &Exact, path: &str, repo: &str) -> bool {
    let given = segments(path);
    let template = segments(&row.path);
    for (t, g) in template.iter().zip(&given) {
        let Some(name) = t.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
            continue;
        };
        let Some(v) = row.vars.get(name) else {
            continue;
        };
        if v.source != Source::Instance {
            continue;
        }
        if !fills_from(name, g, repo) {
            return false;
        }
    }
    true
}

/// Whether the segment `g` is what the instance word `name` stands
/// for on the repository `repo`.
fn fills_from(name: &str, g: &str, repo: &str) -> bool {
    match name {
        "repo" => g.eq_ignore_ascii_case(repo),
        "owner" => repo
            .split_once('/')
            .is_some_and(|(o, _)| g.eq_ignore_ascii_case(o)),
        "name" => repo
            .split_once('/')
            .is_some_and(|(_, n)| g.eq_ignore_ascii_case(n)),
        _ => false,
    }
}

/// Whether the path is this root's, on the instance's repository: the
/// same segments, none of the bound ones a barred word or the root's
/// own first literal, and the owner and the name the instance's.
fn root_fills(root: &Root, path: &str, repo: &str) -> bool {
    let template = segments(&root.path);
    let bound = match bound_by(&template, &segments(path)) {
        Some(b) => b,
        None => return false,
    };
    if bound
        .iter()
        .any(|b| root.barred.iter().any(|w| w.eq_ignore_ascii_case(b)) || b == template[0])
    {
        return false;
    }
    template
        .iter()
        .filter(|t| t.starts_with('{'))
        .zip(bound)
        .all(
            |(t, g)| match t.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
                Some(name) => fills_from(name, &g, repo),
                None => true,
            },
        )
}

/// Whether a path that is not a root keeps clear of the roots: past a
/// root no segment is that root's first literal or a barred word.
fn check_free_of_roots(reach: &Reach, path: &str, at: &str) -> Result<(), String> {
    for root in &reach.roots {
        let template = segments(&root.path);
        let given = segments(path);
        if given.len() <= template.len() {
            continue;
        }
        let under = template
            .iter()
            .zip(&given)
            .all(|(t, g)| t.starts_with('{') || t == g);
        if !under {
            continue;
        }
        for s in &given[template.len()..] {
            if *s == template[0] || root.barred.iter().any(|w| w.as_str() == *s) {
                return Err(format!("{at} walks back into the root on {s}: {path}"));
            }
        }
    }
    Ok(())
}

/// The path's whole segments, the empty ones dropped.
fn segments(path: &str) -> Vec<&str> {
    path.split('/').filter(|s| !s.is_empty()).collect()
}

/// The query's keys, each before its `=`, in order.
fn query_keys(query: Option<&str>) -> Vec<String> {
    query
        .unwrap_or("")
        .split('&')
        .filter(|k| !k.is_empty())
        .map(|k| k.split('=').next().unwrap_or(k).to_string())
        .collect()
}

/// A word of the reach: a letter or underscore, then words' characters,
/// to sixty-four of them.
fn is_word(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && s.len() <= WORDS_MAX
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// An origin's name: a lowercase word of letters, digits and hyphens.
fn is_origin(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// A path: a slash, then printable characters, to two hundred and
/// fifty-six of them.
fn is_path(s: &str) -> bool {
    s.starts_with('/') && s.chars().count() <= PATH_MAX && s.chars().all(|c| matches!(c, '!'..='~'))
}

/// A contract port: two names, letters and hyphens, then letters and
/// underscores.
fn is_port(s: &str) -> bool {
    let Some((first, rest)) = s.split_once('.') else {
        return false;
    };
    let mut first_chars = first.chars();
    let mut rest_chars = rest.chars();
    !first.is_empty()
        && !rest.is_empty()
        && s.match_indices('.').count() == 1
        && matches!(first_chars.next(), Some(c) if c.is_ascii_lowercase())
        && first.chars().all(|c| c.is_ascii_lowercase() || c == '-')
        && matches!(rest_chars.next(), Some(c) if c.is_ascii_lowercase())
        && rest.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

/// Whether a kind carries free text: `text`, with a bound and a
/// question after it or not.
fn ty_is_text(ty: &str) -> bool {
    let base = ty.strip_suffix('?').unwrap_or(ty);
    let base = match base.split_once('(') {
        Some((b, rest)) if rest.ends_with(')') && !rest.is_empty() => b,
        _ => base,
    };
    base == "text"
}

/// The path after one percent decode, None when an escape is no escape
/// or a byte comes that no path holds.
fn percent(path: &str) -> Option<String> {
    if !path.contains('%') {
        return Some(path.to_string());
    }
    let bytes = path.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let hi = (hex[0] as char).to_digit(16)?;
            let lo = (hex[1] as char).to_digit(16)?;
            let byte = (hi * 16 + lo) as u8;
            if !(0x21..=0x7e).contains(&byte) {
                return None;
            }
            out.push(byte);
            i += 3;
        } else {
            if !(bytes[i].is_ascii_graphic() || bytes[i] == b' ') {
                return None;
            }
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The path with its dot segments taken at their word: `.` gone, `..`
/// back one, none going above the top. None for a path that tries.
fn dots(path: &str) -> Option<String> {
    let mut held: Vec<&str> = Vec::new();
    let trailing = path.ends_with('/');
    for s in path.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                held.pop()?;
            }
            s => held.push(s),
        }
    }
    let mut out = String::new();
    for s in held {
        out.push('/');
        out.push_str(s);
    }
    if trailing && !out.is_empty() {
        out.push('/');
    }
    Some(if out.is_empty() { "/".to_string() } else { out })
}
