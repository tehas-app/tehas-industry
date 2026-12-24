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
//!
//! The rows of the credential ports are read at the last trusted hop:
//! [`edge`] renders a row's path and body, takes the named fields out
//! of an answer before the component sees it, and shows what is left.
//! The links and the form of the entry are the entry's, never the
//! plugin's: [`pages`] renders them.

pub mod edge;
#[cfg(test)]
mod laws;
pub mod pages;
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
    /// The App's own credential: the last trusted hop signs the request
    /// with the holder's assertion. The component never holds it.
    App,
    /// A credential taken from an earlier answer of the same call: the
    /// row is reached only after the row that took it.
    Taken,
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
    /// The holder gives it: the App's client id and secret, into the
    /// body of a write alone, and only to the origin its vetted row
    /// names (H19). It never reaches the component.
    Holder,
    /// The call took it from an earlier answer of the same call. It
    /// never reaches the component either: the host reads the answer
    /// before the component does.
    Taken,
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
    /// repository are each named by a segment of their own. `{repo}`
    /// stands beside `{owner}`, where it is the repository's name;
    /// alone it can hold no slash, and the check refuses it.
    pub path: String,
    /// Words that would make the path read as another shape. A bound
    /// segment of a path standing on this root and its first segment
    /// past the root may not be one, case folded; past the root of a
    /// path that is not a root, no segment may equal one exactly.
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
    /// A literal of at most eight characters put behind the value: the
    /// one string rule the rows need, for the bot account's `[bot]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// One member of a take path: a word of the answer, or `0` as the only
/// element of a list of one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Member {
    /// A member by its name.
    Word(String),
    /// The only element of a list of one.
    Zero(u8),
}

/// The level of a standing, as the site words it (DS7 3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StandingLevel {
    /// No standing at all.
    None,
    /// Read.
    Read,
    /// Triage.
    Triage,
    /// Write.
    Write,
    /// Maintain.
    Maintain,
    /// Admin.
    Admin,
}

/// How a credential row reads its answer: what to take out, what must
/// hold, and what the component may see.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// Each word the host takes, by the path to it. At least one.
    pub take: BTreeMap<String, Vec<Member>>,
    /// Top members that must hold this text, or the answer is refused.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub equal: BTreeMap<String, String>,
    /// Only with `level`: each word of the site and the port's word for
    /// it. A word not here is none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub standings: BTreeMap<String, StandingLevel>,
    /// Top members the component sees, scalars of 200 bytes at most, a
    /// longer one left out; may be empty. Only for a row that takes a
    /// secret; another row shows its answer whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Vec<String>>,
}

/// The App's own credential shape: the one assertion the hop signs, the
/// levels the mint may ask, and the permissions beside them at one
/// level exactly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppSpec {
    /// The assertion: `jwt-rs256`, the one the holder signs.
    pub assertion: String,
    /// The levels, lowest first. The first word is `read` (H22).
    pub levels: Vec<String>,
    /// Permissions taken beside the asked ones, each at one level
    /// exactly, such as `metadata: read`.
    pub beside: BTreeMap<String, String>,
}

/// One page of the entry: an origin, a path and a query, each holding
/// only the five page variables (H21). The plugin makes no page: these
/// are the entry's, and core renders them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    /// The host of the page: a lowercase domain. That it is the
    /// entry's own is held where the entry's origins are read.
    pub origin: String,
    /// The path, whole segments.
    pub path: String,
    /// The query, each value text; a value may hold a page variable.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub query: BTreeMap<String, String>,
}

/// The links of the entry: the sign-in, the new App's form, the
/// installation, the App's own pages and the home page. Optional as a
/// whole; a provider that needs none fills none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct Pages {
    /// Where a person signs in (3.13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<Page>,
    /// Where the wizard posts a new App's manifest, a user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_app: Option<Page>,
    /// The same for an organisation's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_app_group: Option<Page>,
    /// Where the owner installs the App.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<Page>,
    /// The App's own settings page, a user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<Page>,
    /// The same for an organisation's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_group: Option<Page>,
    /// The owner's home page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<Page>,
}

/// The wizard's form: the field that carries the manifest, the field
/// that carries the state, and the body the core renders with
/// `grants.full`, so the App asks exactly what the mint will need.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Form {
    /// The field that carries the manifest.
    pub field: String,
    /// The field that carries the state.
    pub state: String,
    /// The body, a value of the reach's own shape: a `{scope}` string
    /// becomes the object of the scope's permissions.
    pub body: Shape,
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
    /// The body the row holds whole, or none. A write carries none,
    /// except a row of the credential ports, whose body the host fills
    /// and sends (3.2).
    pub body: Option<Shape>,
    /// The class of the calls this row serves.
    pub credential: Class,
    /// Set on the one row a search reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<bool>,
    /// The ports this row answers, each a contract port.
    pub methods: Vec<String>,
    /// Member by member; `0` is the only element of a list of one: the
    /// shape the row reads its answer by, beside the words of `answer`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Vec<Member>>,
    /// How the host takes the answer apart. Only on the rows of the
    /// credential ports (H15); a row with nothing to take has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
    /// The App's credential shape, on the row that mints or asserts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppSpec>,
    /// Each scope the row can ask, with the permissions of that scope
    /// and their levels, in the site's words. With no `grants` a mint
    /// is `Refused(Unsupported)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grants: Option<BTreeMap<String, BTreeMap<String, String>>>,
    /// What the scope `full` cannot do without (3.8). There exactly
    /// when `full` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<BTreeMap<String, String>>,
    /// The links and forms of the entry, the pages of the provider (3.13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<Pages>,
    /// The wizard's form. With no `form` the wizard takes an existing
    /// App only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<Form>,
}

/// One write a person makes, the body with it. A chosen row may hold a
/// carrier: the figure the write takes from the answer of a read this
/// very call made. The carrier is a field of the chosen row, one place,
/// the bytes the host already trusts: the row names the write, and the
/// carrier names the figure's variable, the read the figure comes from,
/// the field of that read's answer, and the argument pair that names the
/// same item in read and write.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chosen {
    /// The method, one of `POST`, `PATCH`, `PUT`, `DELETE`.
    pub method: String,
    /// The path, whole segments.
    pub path: String,
    /// The carrier of the figure this write takes from the answer of the
    /// read it names. At most one carrier stands in a reach, as at most
    /// one path row stands in the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried: Option<Carrier>,
}

/// The carrier of the chosen row: the write of the row carries, as the
/// figure of its path, the number the answer of `read` holds under
/// `field`. `variable` is the carrier's name, the variable of the
/// write's path the figure fills; `read_arg` names the read's argument
/// that names its item, and `write_arg` the write's own argument that
/// binds the item it acts on, so the pair names the same item on each
/// side. The host trusts these bytes and nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carrier {
    /// The variable of the write's path the figure fills.
    pub variable: String,
    /// The operation of the read the figure must come from.
    pub read: String,
    /// The field of that read's answer that holds the figure.
    pub field: String,
    /// The name of the read's argument that names its item.
    pub read_arg: String,
    /// The name of the write's argument that binds the item it acts on.
    pub write_arg: String,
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

/// The words an answer may take out, and no other (3.2).
const TAKEN_WORDS: [&str; 16] = [
    "grant",
    "granted",
    "token",
    "until",
    "lasts",
    "project",
    "project-id",
    "permissions",
    "key",
    "client-id",
    "client-secret",
    "app",
    "login",
    "account-id",
    "account-login",
    "level",
];

/// The words whose value is a secret (H16).
const SECRET_WORDS: [&str; 3] = ["token", "key", "client-secret"];

/// The scope words a row may name in `grants`. `cycle` stays listed
/// because the port names it; `cycle-lend` is the token the host's
/// supervisor lends, which the port asks by its `cycle-merge` scope;
/// `cycle-merge` is the row of a merge no product serves, and no scope
/// takes it; a scope with no row is refused.
const SCOPES: [&str; 8] = [
    "full",
    "cycle",
    "cycle-merge",
    "cycle-lend",
    "session",
    "read",
    "files",
    "agent",
];

/// The variables a page may hold, and no other (H21).
const PAGE_VARS: [&str; 5] = ["owner", "login", "client-id", "back", "state"];

/// The secret no page and no form may name (H21).
const NO_PAGE_SECRET: &str = "{client-secret}";

/// The one method of the H15 exception, and the words its two rows may
/// take (DS7 3.4).
const STANDING: &str = "identity.standing";
const STANDING_TAKES: [&str; 4] = ["login", "level", "account-id", "account-login"];

/// Whether a port name is one of the credential ports.
fn is_credentials(m: &str) -> bool {
    m.starts_with("credentials.")
}

/// The rows of the standing read (DS7 3.4, H15's one exception): the
/// credential factory and the standing port method alone. Like the
/// credential rows, the host itself reads their answers.
fn is_standing_row(row: &Exact) -> bool {
    row.credential == Class::Factory
        && !row.methods.is_empty()
        && row.methods.iter().all(|m| m == STANDING)
}

/// Whether a row is one of the credential rows: of credential `app` or
/// `taken`, holding a `holder` or `taken` variable, or reading an
/// answer (H15). A row of credential `none` that answers the credential
/// ports and nothing else is one too, as the question whether a name is
/// a group: it asks no credential, and it takes no value of the
/// component's, as none of these rows does. A row of the standing read
/// answers its words as these do, though its class is the factory's.
fn is_credential_row(row: &Exact) -> bool {
    row.credential == Class::App
        || row.credential == Class::Taken
        || (row.credential == Class::None
            && !row.methods.is_empty()
            && row.methods.iter().all(|m| is_credentials(m)))
        || row
            .vars
            .values()
            .any(|v| matches!(v.source, Source::Holder | Source::Taken))
        || row.answer.is_some()
}

/// Where a level stands in `levels`: none for a word it does not hold.
fn level_rank(levels: &[String], word: &str) -> Option<usize> {
    levels.iter().position(|l| l == word)
}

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
                    "root {n} names the owner and the name, or the owner and the repository, once: {}",
                    root.path
                ));
            }
            if names_repo && !segs.contains(&"{owner}") {
                return Err(format!(
                    "root {n} names the repository with no owner beside it: {}",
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
                if x.origin == b.origin && x.method == b.method && x.path == b.path {
                    // Rows of one place stand side by side when their
                    // methods are apart, the read of the standing beside
                    // the read of the assignable, and the same place under
                    // another credential. A call finds its row by its
                    // method, so one method rides one row of a place
                    // alone, whatever the credentials of the two.
                    if let Some(m) = x.methods.iter().find(|m| b.methods.contains(m)) {
                        return Err(format!(
                            "{m}: two rows of one place name it, and one method rides one row alone: {} {}",
                            x.method, x.path
                        ));
                    }
                    // Two rows that name no method and are equal in all
                    // else are one row written twice.
                    if x == b {
                        return Err(format!("two rows are one route: {} {}", x.method, x.path));
                    }
                }
            }
        }
        self.check_credential()?;
        let mut carriers = 0;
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
            if let Some(c) = &row.carried {
                carriers += 1;
                for w in [&c.variable, &c.field, &c.read_arg, &c.write_arg] {
                    if !is_word(w) {
                        return Err(format!("chosen row {n} carries with no named word: {w}"));
                    }
                }
                if !is_operation(&c.read) {
                    return Err(format!(
                        "chosen row {n} reads no named operation: {}",
                        c.read
                    ));
                }
            }
        }
        if carriers > 1 {
            return Err(format!(
                "the reach holds {carriers} carriers, and at most one stands"
            ));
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

    /// The host's question: which class a path is of, for a route of
    /// `class`. A row is a row even under a root; a path no route names
    /// is refused by name. Two rows of one place stand side by side
    /// under their own credentials, as the two rows of `/user` do, so
    /// the exact arm asks the credential beside the place: the row of the
    /// route's own class answers, and
    /// the first row of the place answers for no other class.
    pub fn template(
        &self,
        origin: &str,
        method: &str,
        path: &str,
        class: Class,
    ) -> Result<Fit<'_>, &'static str> {
        if let Some(row) = self.exact.iter().find(|r| {
            r.origin == origin
                && r.method == method
                && r.credential == class
                && row_matches(&r.path, path)
        }) {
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
        // The root opens its subtree whole, as the gateway's fit reads
        // it: past the template a path may stand as deep as it likes,
        // the load having kept every other word clear of the root
        // (check_free_of_roots). Before this the arm bound the template
        // whole, which the first row of the place hid from every deep
        // read.
        let given = segments(path);
        if self.roots.iter().any(|r| {
            let template = segments(&r.path);
            r.origin == origin
                && given.len() >= template.len()
                && template
                    .iter()
                    .zip(&given)
                    .all(|(t, g)| t.starts_with('{') || t == g)
        }) {
            return Ok(Fit::Root);
        }
        Err("no route names this path")
    }

    /// The gateway's question: the fits of that class alone, none of
    /// them a refusal. The path is decoded once, its dot segments are
    /// taken at their word, and a path that lies about either fits
    /// nothing. A row is a fit for its class alone, takes a key no row
    /// names not, and holds each bound word of the path to the type of
    /// its row.
    pub fn filled<'a>(&'a self, repo: &str, class: Class, asked: &Asked<'_>) -> Vec<Fit<'a>> {
        if asked.path.contains(';') || !wire_free(asked.path) {
            return Vec::new();
        }
        let Some(raw) = percent(asked.path) else {
            return Vec::new();
        };
        if !decoded_free(&raw) {
            return Vec::new();
        }
        let Some(path) = dots(&raw) else {
            return Vec::new();
        };
        // The query is told apart at its ampersands first: each key is
        // decoded and judged, and each value too, keeping its
        // semicolon as data, so an escape can never forge a key out of
        // a value.
        let raw_query = asked.query.unwrap_or("");
        if raw_query.contains(';') {
            return Vec::new();
        }
        let mut keys: Vec<String> = Vec::new();
        for pair in raw_query.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            if !wire_free(k) || !wire_free(v) {
                return Vec::new();
            }
            let (Some(k), Some(v)) = (percent(k), percent(v)) else {
                return Vec::new();
            };
            if !value_free(&v) {
                return Vec::new();
            }
            if !decoded_free(&k) {
                return Vec::new();
            }
            keys.push(k);
        }
        let mut out = Vec::new();
        for row in &self.exact {
            if row.origin != asked.origin
                || row.method != asked.method
                || row.credential != class
                || !row_matches(&row.path, &path)
                || !row_fills(row, &path, repo)
                || !row_holds_kind(row, &path)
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
        // A path stands on a root whole: an empty or dot segment, or a
        // slash an escape let in, keeps it off the root though, and the
        // root is judged in the decoded form, taken at its word. Rows
        // and the document keep the path as its dots speak. The root
        // reads no method, and that is the rule: the root says WHERE a
        // request may go and the token says WHAT it may do. A factory
        // must comment, label and open its pull requests, and its token
        // is made for its one repository, its list fixed and no
        // administration in it, so a write under the root is the tokens
        // own to carry, never a wider door opened by the root.
        let rootable = {
            let body = raw.strip_prefix('/').unwrap_or(&raw);
            let mut segs: Vec<&str> = body.split('/').collect();
            if segs.last() == Some(&"") {
                segs.pop();
            }
            segs.iter()
                .all(|s| !s.is_empty() && *s != "." && *s != "..")
                && raw.matches('/').count() == asked.path.matches('/').count()
        };
        if rootable {
            for root in &self.roots {
                if root.origin != asked.origin || !root_fills(root, &raw, repo) {
                    continue;
                }
                if !keys.iter().any(|k| self.key_is_scoped(k, root)) {
                    out.push(Fit::Root);
                }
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
        // The key rule reads the owner with the repository as it reads
        // the owner with the name: beside the owner, the repository
        // segment is the name, so a name key is the label's on either.
        let names_both = {
            let segs = segments(&root.path);
            segs.contains(&"{owner}") && (segs.contains(&"{name}") || segs.contains(&"{repo}"))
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
            // A write the host fills carries the body the host renders:
            // the rows of the credential ports alone. Any other write
            // carries none.
            let host_fills =
                !row.methods.is_empty() && row.methods.iter().all(|m| is_credentials(m));
            if row.body.is_some() && !host_fills {
                return Err(format!("{at} writes with a body it holds"));
            }
            if row.vars.values().any(|v| v.source == Source::Adapter) {
                return Err(format!("{at} writes from the adapter's word"));
            }
        }
        let segs = segments(&row.path);
        if segs.contains(&"{repo}") && !segs.contains(&"{owner}") {
            return Err(format!(
                "{at} names the repository with no owner beside it: {}",
                row.path
            ));
        }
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
            if name == "bot" {
                // The bots own variable stands only as the design
                // words it: the taken login read under the literal,
                // on a row of no credential, and only behind a row
                // of the same method that took that login
                // (tehas-app/tehas-factory#5533).
                if v.source != Source::Taken || v.ty != "login" {
                    return Err(format!(
                        "{at} fills the bot from what is not the taken login"
                    ));
                }
                if v.after.as_deref() != Some("[bot]") {
                    return Err(format!("{at} puts no bot literal behind the bot"));
                }
                if !matches!(row.credential, Class::None) {
                    return Err(format!(
                        "{at} asks the bots place under a credential of its own"
                    ));
                }
                let login_before = self.exact[..n].iter().any(|e| {
                    e.methods.iter().any(|m| row.methods.contains(m))
                        && e.answer
                            .as_ref()
                            .is_some_and(|a| a.take.contains_key("login"))
                });
                if !login_before {
                    return Err(format!(
                        "{at} reads a login no earlier row of the method took"
                    ));
                }
            }
            if LOCATORS.contains(&name.as_str()) && v.source != Source::Instance {
                return Err(format!("{at} fills the locator {name} from elsewhere"));
            }
            if v.source == Source::Instance && !matches!(name.as_str(), "owner" | "name" | "repo") {
                return Err(format!("{at} fills {name} from the instance alone"));
            }
            if v.after.as_ref().is_some_and(|a| {
                a.is_empty() || a.len() > 8 || !a.bytes().all(|b| (0x21..=0x7e).contains(&b))
            }) {
                return Err(format!("{at} puts no literal of eight behind {name}"));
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

    /// The credential laws, H15 to H23: a row that reads an answer,
    /// holds a holder secret or takes one is in the `credentials.*`
    /// methods alone, and those methods hold no other rows; a row that
    /// takes a secret names what is shown, and no shown word is the
    /// first member of a taken secret; the row that mints proves its
    /// token and reads the grant before it; a holder secret goes into
    /// the body of a write alone; `full` holds every other scope and
    /// the levels keep their words; `needs` is within `full` and holds
    /// the rest; a page holds the five variables and names no secret.
    fn check_credential(&self) -> Result<(), String> {
        for (n, row) in self.exact.iter().enumerate() {
            let at = format!("row {n}");
            // The rows of the credential ports alone are the host's to
            // plan: a row of them that names a kind or a source the host
            // does not know is refused at the load of the entry, not at
            // the call, so no credential call dies of a fact the entry
            // carried from the first (tehas-app/tehas-factory#5533).
            if !row.methods.is_empty() && row.methods.iter().all(|m| is_credentials(m)) {
                for (name, v) in &row.vars {
                    if !known_kind(&v.ty) {
                        return Err(format!(
                            "{at} gives {name} no kind the host knows: {}",
                            v.ty
                        ));
                    }
                    if matches!(v.source, Source::Intent | Source::Adapter) {
                        return Err(format!(
                            "{at} fills {name} from a source the host does not know"
                        ));
                    }
                }
            }
            if let Some(a) = &row.answer {
                self.check_answer(&at, a)?;
            }
            if let Some(a) = &row.app {
                self.check_app(&at, a)?;
            }
            let has_full = row.grants.as_ref().is_some_and(|g| g.contains_key("full"));
            if row.needs.is_some() != has_full {
                return Err(format!("{at} has needs exactly when full is there"));
            }
            if let Some(g) = &row.grants {
                self.check_grants(&at, row, g)?;
            }
            if let Some(p) = &row.pages {
                self.check_pages(&at, p)?;
            }
            if let Some(f) = &row.form {
                self.check_form(&at, f)?;
            }
            if let Some(a) = &row.at {
                self.check_at(&at, a)?;
            }
            if row.methods.iter().any(|m| m == "credentials.mint")
                && (row.grants.is_none() || row.app.is_none() || row.needs.is_none())
            {
                return Err(format!("{at} mints with no grants, needs or app"));
            }
            // H19: a holder secret goes into the body of a write alone.
            for (name, v) in &row.vars {
                if v.source != Source::Holder {
                    continue;
                }
                if !WRITES.contains(&row.method.as_str()) {
                    return Err(format!(
                        "{at} puts the holder secret {name} in no write (H19)"
                    ));
                }
                let holder = row
                    .body
                    .as_ref()
                    .is_some_and(|b| shape_holds(b, &format!("{{{name}}}")));
                if !holder {
                    return Err(format!("{at} holds no {name} in its body (H19)"));
                }
            }
            let standing = row.methods.iter().any(|m| m == STANDING);
            if standing {
                // H15's one exception: the rows of identity.standing are
                // of credential factory, answer that method alone, and
                // take login, level and account-id.
                if row.credential != Class::Factory || !row.methods.iter().all(|m| m == STANDING) {
                    return Err(format!(
                        "{at} answers {STANDING} as no factory row of it alone"
                    ));
                }
                let Some(a) = &row.answer else {
                    return Err(format!("{at} answers {STANDING} with no answer to read"));
                };
                for w in a.take.keys() {
                    if !STANDING_TAKES.contains(&w.as_str()) {
                        return Err(format!(
                            "{at} answers {STANDING} and takes no standing word: {w}"
                        ));
                    }
                }
            } else if is_credential_row(row) {
                if row.vars.values().any(|v| v.source == Source::Adapter) {
                    return Err(format!(
                        "{at} is a credential row and holds an adapter variable (H15)"
                    ));
                }
                for m in &row.methods {
                    if !is_credentials(m) {
                        return Err(format!(
                            "{at} is a credential row and answers no credential port: {m} (H15)"
                        ));
                    }
                }
            } else {
                for m in &row.methods {
                    if is_credentials(m) {
                        return Err(format!(
                            "{at} answers {m} with no credential of its own (H15)"
                        ));
                    }
                }
            }
            // H17: a row of credential app that takes a token proves it.
            if row.credential == Class::App {
                if let Some(a) = &row.answer {
                    if a.take.contains_key("token") {
                        for w in ["project", "project-id", "permissions"] {
                            if !a.take.contains_key(w) {
                                return Err(format!("{at} takes a token and not {w} (H17)"));
                            }
                        }
                        if !a.take.contains_key("until") && !a.take.contains_key("lasts") {
                            return Err(format!("{at} takes a token with no end (H17)"));
                        }
                    }
                }
            }
        }
        // H17: the method that mints has one row that takes granted, of
        // credential app, whose path names the instance, sent before the
        // token row. Rows keep their order in the reach: earlier is sent
        // before.
        let minting: Vec<usize> = self
            .exact
            .iter()
            .enumerate()
            .filter(|(_, r)| r.methods.iter().any(|m| m == "credentials.mint"))
            .map(|(i, _)| i)
            .collect();
        if minting.is_empty() {
            return Ok(());
        }
        let granted: Vec<usize> = minting
            .iter()
            .copied()
            .filter(|i| {
                self.exact[*i]
                    .answer
                    .as_ref()
                    .is_some_and(|a| a.take.contains_key("granted"))
            })
            .collect();
        if granted.len() != 1 {
            return Err(format!(
                "the mint has {} rows that take granted, and it has one (H17)",
                granted.len()
            ));
        }
        let g = &self.exact[granted[0]];
        if g.credential != Class::App {
            return Err("the row that takes granted is no row of credential app (H17)".to_string());
        }
        if !path_names_instance(g) {
            return Err(format!(
                "the row that takes granted names no instance: {} (H17)",
                g.path
            ));
        }
        let token: Vec<usize> = minting
            .iter()
            .copied()
            .filter(|i| {
                self.exact[*i]
                    .answer
                    .as_ref()
                    .is_some_and(|a| a.take.contains_key("token"))
            })
            .collect();
        let Some(first_token) = token.iter().copied().min() else {
            return Err("the mint has no row that takes a token (H17)".to_string());
        };
        if granted[0] >= first_token {
            return Err(
                "the row that takes granted is not sent before the token row (H17)".to_string(),
            );
        }
        Ok(())
    }

    /// The laws of one answer (H16, H17's words, 3.2's shape).
    fn check_answer(&self, at: &str, a: &Answer) -> Result<(), String> {
        if a.take.is_empty() {
            return Err(format!("{at} has an answer with nothing to take"));
        }
        for (word, path) in &a.take {
            if !TAKEN_WORDS.contains(&word.as_str()) {
                return Err(format!("{at} takes no named word: {word}"));
            }
            if path.is_empty() || path.len() > 4 {
                return Err(format!("{at} takes {word} by no path of one to four"));
            }
            if matches!(path.first(), Some(Member::Zero(_))) {
                return Err(format!("{at} takes {word} with a 0 that opens no member"));
            }
            for s in path {
                match s {
                    Member::Word(w) => {
                        if !is_word(w) {
                            return Err(format!("{at} takes {word} by no word: {w}"));
                        }
                    }
                    Member::Zero(z) => {
                        if *z != 0 {
                            return Err(format!(
                                "{at} takes {word} with a 0 that is no single element"
                            ));
                        }
                    }
                }
            }
        }
        for w in a.equal.keys() {
            if !is_word(w) {
                return Err(format!("{at} holds equal by no word: {w}"));
            }
        }
        if !a.standings.is_empty() && !a.take.contains_key("level") {
            return Err(format!("{at} holds standings with no level to take"));
        }
        for w in a.standings.keys() {
            if !is_word(w) {
                return Err(format!("{at} standings names no word: {w}"));
            }
        }
        let secret = a.take.keys().any(|w| SECRET_WORDS.contains(&w.as_str()));
        if secret {
            // H16: a row that takes a secret names what is shown.
            let Some(show) = &a.show else {
                return Err(format!("{at} takes a secret and names no show (H16)"));
            };
            for w in show {
                if !is_word(w) {
                    return Err(format!("{at} shows no word: {w}"));
                }
            }
            // H16: no shown word is the first member of a taken secret.
            for word in a.take.keys().filter(|w| SECRET_WORDS.contains(&w.as_str())) {
                if let Some(Member::Word(first)) = a.take[word].first() {
                    if show.iter().any(|s| s == first) {
                        return Err(format!(
                            "{at} shows the first member of the secret {word} (H16)"
                        ));
                    }
                }
            }
        }
        let has_id = a.take.contains_key("account-id");
        let has_login = a.take.contains_key("account-login");
        if has_id != has_login {
            return Err(format!(
                "{at} takes half an account: an account has an id and a login"
            ));
        }
        Ok(())
    }

    /// The laws of the App's credential shape (H22's first word).
    fn check_app(&self, at: &str, a: &AppSpec) -> Result<(), String> {
        if a.assertion != "jwt-rs256" {
            return Err(format!(
                "{at} asserts with no assertion the holder signs: {}",
                a.assertion
            ));
        }
        if a.levels.is_empty() || a.levels.len() > WORDS_MAX || a.levels.iter().any(|l| !is_word(l))
        {
            return Err(format!("{at} names no levels of its own"));
        }
        if a.levels[0] != "read" {
            return Err(format!(
                "{at} has no read as the first word of levels (H22)"
            ));
        }
        for (name, level) in &a.beside {
            if !is_word(name) || !is_word(level) {
                return Err(format!("{at} beside names no words: {name}={level}"));
            }
        }
        Ok(())
    }

    /// The laws of the grant tables: H20, H22 and H23.
    fn check_grants(
        &self,
        at: &str,
        row: &Exact,
        g: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> Result<(), String> {
        let Some(app) = &row.app else {
            return Err(format!(
                "{at} holds grants with no app to rank their levels"
            ));
        };
        for (scope, perms) in g {
            if !SCOPES.contains(&scope.as_str()) {
                return Err(format!("{at} grants no named scope: {scope}"));
            }
            if perms.is_empty() || perms.len() > 16 {
                return Err(format!(
                    "{at} scope {scope} holds no permissions of one to sixteen"
                ));
            }
            for (name, level) in perms {
                if !is_word(name) || !is_word(level) {
                    return Err(format!("{at} {scope} names no words: {name}={level}"));
                }
            }
        }
        // H22: read and files hold the first level alone; session,
        // agent and the lend hold none above the second. The rank is the
        // app's own word, so the cap holds with or without a `full`.
        let second = if app.levels.len() >= 2 { 1 } else { 0 };
        for (scope, perms) in g {
            let cap = match scope.as_str() {
                "read" | "files" => Some(0),
                "session" | "agent" | "cycle-lend" => Some(second),
                _ => None,
            };
            if let Some(cap) = cap {
                for (name, level) in perms {
                    if !level_rank(&app.levels, level).is_some_and(|r| r <= cap) {
                        return Err(format!(
                            "{at} scope {scope} writes with {name} at {level} (H22)"
                        ));
                    }
                }
            }
        }
        let Some(full) = g.get("full") else {
            // With no `full` there is nothing for the other scopes or
            // for needs to be within, so H20 and H23's fit rest. The
            // mint's own check above names full a part of any mint.
            return Ok(());
        };
        // H20: full holds every other scope, each name at the same
        // level or higher.
        for (scope, perms) in g {
            if scope == "full" {
                continue;
            }
            for (name, level) in perms {
                let got = level_rank(&app.levels, level);
                let held = full.get(name).and_then(|l| level_rank(&app.levels, l));
                match (got, held) {
                    (Some(g), Some(h)) if g <= h => {}
                    _ => {
                        return Err(format!(
                            "{at} scope {scope} holds {name} at {level}, which full does not (H20)"
                        ))
                    }
                }
            }
        }
        // H23: needs is within full, and every other scope is within
        // needs and beside. The lend is held within full alone (H20):
        // its reads of the CI are what full asks and needs does not
        // demand, so an installation without them refuses the lend's
        // mint and nothing else.
        if let Some(needs) = &row.needs {
            for (name, level) in needs {
                let asked = level_rank(&app.levels, level);
                let held = full.get(name).and_then(|l| level_rank(&app.levels, l));
                if !(matches!((asked, held), (Some(a), Some(h)) if a <= h)) {
                    return Err(format!(
                        "{at} needs {name} at {level}, which full does not hold (H23)"
                    ));
                }
            }
            for (scope, perms) in g {
                if scope == "full" || scope == "cycle-lend" {
                    continue;
                }
                for (name, level) in perms {
                    let r = level_rank(&app.levels, level);
                    let in_needs = needs
                        .get(name)
                        .and_then(|l| level_rank(&app.levels, l))
                        .is_some_and(|h| r.is_some_and(|x| x <= h));
                    let in_beside = app
                        .beside
                        .get(name)
                        .and_then(|l| level_rank(&app.levels, l))
                        .is_some_and(|h| r.is_some_and(|x| x <= h));
                    if !in_needs && !in_beside {
                        return Err(format!(
                            "{at} scope {scope} asks {name} at {level}, beyond needs and beside (H23)"
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// The laws of the pages (H21): a host of its own, the five
    /// variables alone, and no word of the client secret. That the host
    /// is the entry's own is held where the entry's origins are: in the
    /// manifest's reader.
    fn check_pages(&self, at: &str, p: &Pages) -> Result<(), String> {
        for (name, page) in [
            ("sign-in", &p.sign_in),
            ("new-app", &p.new_app),
            ("new-app-group", &p.new_app_group),
            ("install", &p.install),
            ("app", &p.app),
            ("app-group", &p.app_group),
            ("home", &p.home),
        ] {
            let Some(page) = page else { continue };
            if !is_page_host(&page.origin) {
                return Err(format!("{at} page {name} names no host: {}", page.origin));
            }
            if !is_path(&page.path) || page.path.contains('%') {
                return Err(format!("{at} page {name} has no path it is: {}", page.path));
            }
            for s in [&page.path].into_iter().chain(page.query.values()) {
                if s.contains(NO_PAGE_SECRET) {
                    return Err(format!("{at} page {name} names the client secret (H21)"));
                }
                for v in page_braces(s).ok_or_else(|| {
                    format!("{at} page {name} holds braces it does not close: {s}")
                })? {
                    if !PAGE_VARS.contains(&v) {
                        return Err(format!(
                            "{at} page {name} holds no page variable: {v} (H21)"
                        ));
                    }
                }
            }
            for k in page.query.keys() {
                if k.contains('{') || k.contains('}') {
                    return Err(format!("{at} page {name} binds a key with a variable: {k}"));
                }
            }
        }
        Ok(())
    }

    /// The laws of the wizard's form (H21 beside it).
    fn check_form(&self, at: &str, f: &Form) -> Result<(), String> {
        if !is_word(&f.field) {
            return Err(format!("{at} form names no field word: {}", f.field));
        }
        if !is_word(&f.state) {
            return Err(format!("{at} form names no state word: {}", f.state));
        }
        if !matches!(f.body, Shape::Map(_)) {
            return Err(format!("{at} form holds no body of names"));
        }
        if shape_holds(&f.body, NO_PAGE_SECRET) {
            return Err(format!("{at} form names the client secret (H21)"));
        }
        Ok(())
    }

    /// The laws of the row's own `at`: one to four members, each a word
    /// or a lone zero.
    fn check_at(&self, at: &str, a: &[Member]) -> Result<(), String> {
        if a.is_empty() || a.len() > 4 {
            return Err(format!("{at} is no at of one to four members"));
        }
        for s in a {
            match s {
                Member::Word(w) => {
                    if !is_word(w) {
                        return Err(format!("{at} is no at of words: {w}"));
                    }
                }
                Member::Zero(z) => {
                    if *z != 0 || a.len() != 1 {
                        return Err(format!("{at} is an at whose 0 is no single element"));
                    }
                }
            }
        }
        Ok(())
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

/// Whether a real path is a row's, through the one fit the reach keeps
/// for a path against a template and no second matcher: what the
/// braces name is judged by the reader that holds the instance and the
/// call, never here, and the direct wire asks this alone
/// (tehas-app/tehas-factory#5515).
pub fn row_holds_path(row_path: &str, path: &str) -> bool {
    row_matches(row_path, path)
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
        // `{repo}` stands beside `{owner}` and is the repository's
        // name; `{repo}` alone can hold no slash, and the check of an
        // entry refuses it in a root and in a row.
        "repo" => repo
            .split_once('/')
            .is_some_and(|(_, n)| g.eq_ignore_ascii_case(n)),
        "owner" => repo
            .split_once('/')
            .is_some_and(|(o, _)| g.eq_ignore_ascii_case(o)),
        "name" => repo
            .split_once('/')
            .is_some_and(|(_, n)| g.eq_ignore_ascii_case(n)),
        _ => false,
    }
}

/// Whether each segment a row's brace bounds holds the kind its
/// variable names, answered by [`kind_holds_value`], the one rule the
/// fill of the edge keeps. The literal behind a value comes off first:
/// the fill appends it, so the gateway sees the value and the literal
/// together, and a segment that lacks the literal is refused. The words
/// of the instance answer to `fills_from` alone, as the host fills them
/// (tehas-app/tehas-factory#5570).
fn row_holds_kind(row: &Exact, path: &str) -> bool {
    let given = segments(path);
    let template = segments(&row.path);
    for (t, g) in template.iter().zip(&given) {
        let Some(name) = t.strip_prefix('{').and_then(|t| t.strip_suffix('}')) else {
            continue;
        };
        let Some(v) = row.vars.get(name) else {
            continue;
        };
        if v.source == Source::Instance {
            continue;
        }
        let rest = match &v.after {
            Some(a) => g.strip_suffix(a.as_str()),
            None => Some(*g),
        };
        let Some(rest) = rest else {
            return false;
        };
        if !kind_holds_value(&v.ty, rest) {
            return false;
        }
    }
    true
}

/// Whether the path is this root's, on the instance's repository: its
/// first segments are the root's, filled by the instance's own owner
/// and name, and neither the root's first literal nor a barred word
/// stands where a word could open another shape: on a bound segment,
/// or on the first segment past the root. Deeper they are plain words:
/// a folder may be called repos or networks, and the token reaches the
/// one repository anyhow. Dots, empty segments and an encoded slash
/// stand on nothing at any depth, as ever.
fn root_fills(root: &Root, path: &str, repo: &str) -> bool {
    let template = segments(&root.path);
    let given = segments(path);
    if given.len() < template.len() {
        return false;
    }
    let held = |s: &str| {
        root.barred.iter().any(|w| w.eq_ignore_ascii_case(s)) || s.eq_ignore_ascii_case(template[0])
    };
    template.iter().zip(&given).all(|(t, g)| {
        match t.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
            Some(name) => !held(g) && fills_from(name, g, repo),
            None => t == g,
        }
    }) && !given.get(template.len()).is_some_and(|s| held(s))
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

/// A code (3.2's `code`): one to two hundred and fifty-six of letters,
/// digits, dash and underscore. The setup code and the sign-in code are
/// of this shape before anything dials out.
pub fn is_code(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

/// A link (3.2's `link`): an https address of visible characters, body
/// only. No user info, no space, no fragment a browser would keep.
pub fn is_link(s: &str) -> bool {
    s.strip_prefix("https://")
        .is_some_and(|rest| !rest.is_empty() && s.bytes().all(|b| (0x21..=0x7e).contains(&b)))
}

/// A value of the App's client (3.2's `client`): one to two hundred and
/// fifty-five visible ASCII, body only.
pub fn is_client_value(s: &str) -> bool {
    (1..=255).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic())
}

// The one definition of the typed values of spec 10.1, beside the four
// credential words above: the route table's gate and the reach's fill
// take the same values for a kind because they call these words and
// nothing else. A check that lived in the gate alone stands here now,
// the same bytes of meaning moved down; `adapter-api`'s `typed` matches
// its types onto these, and `reach::edge`'s fill dispatches a row's
// kind word onto [`kind_ok`]. A kind outside the closed list is refused.

fn digits(value: &str, max: usize) -> bool {
    (1..=max).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
}

/// A decimal of at most 10 digits.
pub fn number_ok(value: &str) -> bool {
    digits(value, 10)
}

/// A decimal of at most 20 digits.
pub fn bigid_ok(value: &str) -> bool {
    digits(value, 20)
}

/// 40 lowercase hex.
pub fn sha_ok(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A branch or tag name under git's rules (`git check-ref-format`), at
/// most 255 bytes.
pub fn git_ref_ok(v: &str) -> bool {
    let bad_byte = |b: u8| b < 0x20 || b == 0x7f || b" ~^:?*[\\".contains(&b);
    !v.is_empty()
        && v.len() <= 255
        && !v.bytes().any(bad_byte)
        && !v.contains("..")
        && !v.contains("@{")
        && !v.contains("//")
        && v != "@"
        && !v.starts_with('/')
        && !v.ends_with('/')
        && !v.ends_with('.')
        && v.split('/')
            .all(|c| !c.starts_with('.') && !c.ends_with(".lock"))
}

/// A tag: a branch name under git's rules with no `/` in it.
pub fn tag_ok(v: &str) -> bool {
    git_ref_ok(v) && !v.contains('/')
}

/// The name of an attached file on its own terms, so a file named like
/// `Cargo.lock`, `.env.example` or `report..txt` can be fetched at all:
/// 1 to 255 bytes of visible ASCII (`0x21` to `0x7E`), none of the
/// slash, the question mark, the hash, the percent sign and the
/// backslash, never the lone `.` and never the lone `..`. A space is
/// out, for nothing is encoded on the way and the path takes the bytes
/// as they are; a name the site itself writes percent encoded,
/// `findc.pmdk.%2Bndctl.txt` for one, is refused by the percent and
/// stays refused (tehas-app/tehas-factory#5570).
pub fn filename_ok(v: &str) -> bool {
    let bad = |b: u8| !(0x21..=0x7e).contains(&b) || b"/?#%\\".contains(&b);
    (1..=255).contains(&v.len()) && !v.bytes().any(bad) && v != "." && v != ".."
}

/// At most 50 bytes of letters, digits, `:`, `-`, `_`, the dot, the
/// space and the slash: the mark a proposal carries, whose slash and
/// space speak their percent forms inside one segment (their parts are
/// held to their rules by the encoders of the fill and the gate).
pub fn label_ok(value: &str) -> bool {
    (1..=50).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b":-_./ ".contains(&b))
}

/// A supplier account name: 1 to 39 letters, digits or single inner
/// hyphens, and at most one inner underscore — the account of a managed
/// user is written `name_company`, so one underscore must be able to
/// stand inside — with an optional `[bot]` suffix.
pub fn login_ok(v: &str) -> bool {
    let name = v.strip_suffix("[bot]").unwrap_or(v);
    (1..=39).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !name.starts_with(['-', '_'])
        && !name.ends_with(['-', '_'])
        && !name.contains("--")
        && name.matches('_').count() <= 1
}

/// An RFC 3339 time in UTC with a `Z`, to the second.
pub fn datetime_ok(v: &str) -> bool {
    let b = v.as_bytes();
    let num = |r: std::ops::Range<usize>, lo: u32, hi: u32| {
        b.get(r.clone())
            .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
            && v[r].parse::<u32>().is_ok_and(|n| (lo..=hi).contains(&n))
    };
    b.len() == 20
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && b[19] == b'Z'
        && num(0..4, 0, 9999)
        && num(5..7, 1, 12)
        && num(8..10, 1, 31)
        && num(11..13, 0, 23)
        && num(14..16, 0, 59)
        && num(17..19, 0, 60)
}

/// A truth: the word `true` or the word `false`.
pub fn bool_ok(value: &str) -> bool {
    value == "true" || value == "false"
}

/// A page token: 1 to 256 of letters, digits, `+`, `/`, `=`, `_` and `-`.
pub fn cursor_ok(value: &str) -> bool {
    (1..=256).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+/=_-".contains(&b))
}

/// At most `max` bytes of UTF-8 with no control character.
pub fn text_ok(value: &str, max: u32) -> bool {
    value.len() <= max as usize && !value.chars().any(char::is_control)
}

/// The one rule that holds a value to the kind of a row, called by the
/// fill of the edge and by the hold of the gateway so no second copy of
/// the dispatch stands anywhere: the nullable's mark comes off first, a
/// scope is refused whole (it becomes the object of permissions, never
/// a path part), the four credential words answer for themselves, and
/// every other kind is [`kind_ok`], which says false for a kind outside
/// the closed list (tehas-app/tehas-factory#5570).
pub fn kind_holds_value(ty: &str, value: &str) -> bool {
    let kind = ty.strip_suffix('?').unwrap_or(ty);
    if kind == "scope" {
        return false;
    }
    match kind {
        "code" => is_code(value),
        "link" => is_link(value),
        "client" => is_client_value(value),
        "word" => is_word(value),
        kind => kind_ok(kind, value),
    }
}

/// Whether the kind word `kind` of a table row takes `value`: the closed
/// list of the gate's types, the four credential words excepted, which
/// stand beside this in the same file. A kind outside the list says
/// false: the fill of the reach's edge refuses what no check of the gate
/// answers for, and nothing is encoded on the way.
pub fn kind_ok(kind: &str, value: &str) -> bool {
    match kind {
        "number" => number_ok(value),
        "bigid" => bigid_ok(value),
        "sha" => sha_ok(value),
        "ref" => git_ref_ok(value),
        "tag" => tag_ok(value),
        "filename" => filename_ok(value),
        "label" => label_ok(value),
        "login" => login_ok(value),
        "datetime" => datetime_ok(value),
        "bool" => bool_ok(value),
        "cursor" => cursor_ok(value),
        _ => match kind
            .strip_prefix("text(")
            .and_then(|r| r.strip_suffix(')'))
            .and_then(|n| n.parse::<u32>().ok())
        {
            Some(n) => text_ok(value, n),
            None => false,
        },
    }
}

/// Whether `kind` is a kind the host knows: the twelve typed values, the
/// bounded text, the four credential words and the scope. These are the
/// kinds the fill of a row answers for; the load of an entry refuses any
/// other on a row the host plans, so no row waits for a call to
/// discover that no check of the house knows its kind. A trailing
/// question mark is the nullable's own.
fn known_kind(kind: &str) -> bool {
    let kind = kind.strip_suffix('?').unwrap_or(kind);
    matches!(
        kind,
        "number"
            | "bigid"
            | "sha"
            | "ref"
            | "tag"
            | "filename"
            | "label"
            | "login"
            | "datetime"
            | "bool"
            | "cursor"
            | "word"
            | "client"
            | "code"
            | "link"
            | "scope"
    ) || kind
        .strip_prefix("text(")
        .and_then(|r| r.strip_suffix(')'))
        .and_then(|n| n.parse::<u32>().ok())
        .is_some()
}

/// A page's host: the shape of an origin's name, lower case letters,
/// digits, dots and hyphens, from a letter or digit and to one of them,
/// to two hundred and fifty-three of them. The entry's origins name the
/// hosts its pages may use; the manifest's reader holds that pairing.
fn is_page_host(s: &str) -> bool {
    let mut chars = s.chars();
    !s.is_empty()
        && s.len() <= 253
        && !s.contains("..")
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.starts_with('.')
        && !s.ends_with('.')
        && matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
}

/// A scope marker (3.2's `scope`): a string that is exactly `{word}`,
/// body only; it becomes the object of the scope's permissions.
pub fn is_scope(s: &str) -> bool {
    s.starts_with('{') && s.ends_with('}') && s.len() > 2 && is_word(&s[1..s.len() - 1])
}

/// Whether a body's text holds `needle` whole: the whole value, not a
/// piece of one.
fn shape_holds(shape: &Shape, needle: &str) -> bool {
    match shape {
        Shape::Text(t) => t == needle,
        Shape::List(list) => list.iter().any(|x| shape_holds(x, needle)),
        Shape::Map(map) => map.iter().any(|(_, v)| shape_holds(v, needle)),
        _ => false,
    }
}

/// The braces of a page's path or query value, each's word between
/// them; None when a brace opens and does not close, or closes without
/// opening.
fn page_braces(s: &str) -> Option<Vec<&str>> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(a) = rest.find('{') {
        let inside = rest[a + 1..].find('}')?;
        out.push(&rest[a + 1..a + 1 + inside]);
        rest = &rest[a + 1 + inside + 1..];
    }
    (!rest.contains('}')).then_some(out)
}

/// Whether the row's path names the instance: the owner and the name,
/// or the repository alone, each filled from the instance.
fn path_names_instance(row: &Exact) -> bool {
    let segs = segments(&row.path);
    let from_instance = |name: &str| {
        row.vars
            .get(name)
            .is_some_and(|v| v.source == Source::Instance)
    };
    (segs.contains(&"{owner}")
        && segs.contains(&"{name}")
        && from_instance("owner")
        && from_instance("name"))
        || (segs.contains(&"{repo}") && from_instance("repo"))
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

/// An operation's name: two or more words joined by dots, as the
/// plugin's routes name their operations.
fn is_operation(s: &str) -> bool {
    !s.is_empty() && s.len() <= WORDS_MAX && s.split('.').count() > 1 && s.split('.').all(is_word)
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
/// or the bytes make no text. The host writes exactly the names an
/// escape carries, a space, an accent, an emoji, so the decode takes any
/// bytes that make valid UTF-8; what no path holds, a control byte, a
/// backslash, a second encoding and a semicolon, the gates beside
/// refuse, the request read whole and raw alike.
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
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The bytes the request itself may carry in a path, a key or a value:
/// the wires visible alphabet, without its space, its backslash, and
/// the two marks that open a query or a fragment. What an escape brings
/// is judged beside, decoded.
fn wire_free(s: &str) -> bool {
    s.bytes()
        .all(|b| (0x21..=0x7e).contains(&b) && !matches!(b, b'\\' | b'?' | b'#'))
}

/// What no decoded path or key holds: a control byte or NUL, a
/// backslash, a percent a second encoding let in, and a semicolon.
/// The control check reads the character, so an escaped C1 byte is
/// taken as the control it is.
fn decoded_free(s: &str) -> bool {
    !s.contains(['\\', '%', ';']) && s.chars().all(|c| !c.is_control())
}

/// What no decoded value holds: a control byte or NUL, alone. A slash,
/// a backslash, a percent and a semicolon are data: the value is
/// judged by nobody as a path, and the receiver decodes it once. The
/// raw value keeps the wire rule and the keys the decoded rule whole.
fn value_free(s: &str) -> bool {
    s.chars().all(|c| !c.is_control())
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
