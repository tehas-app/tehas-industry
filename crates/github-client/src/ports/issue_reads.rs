//! The reads of the project's issues, which are both its tickets and its
//! blueprints on GitHub (one item): `Items`, the handle of both ports, and
//! what their reads share. Each read is a GraphQL question of the project
//! sent through slice 2's `Handle::exchange`, so it keeps the pass's
//! deadline, the holds and the meter, and its answer is read here as the
//! ports' types: a status, a GraphQL error or GitHub's words stop here.
//!
//! What every read holds to:
//! - an answer for another repository or another number is
//!   `Unread(Inconsistent)`;
//! - a pull request's number asked as a ticket or a blueprint is
//!   `NotFound`, and nothing further is asked of it;
//! - a failed request is never an empty list, `more: false` or a default;
//! - an account is read by one function, `account`, which folds GitHub's
//!   two spellings of a bot's login with slice 2's `identity::login`, and
//!   answers no account as the factory's own;
//! - a revision is the sum of the title and the text as GitHub holds them,
//!   markers included, the same on every read.

use std::collections::HashMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use tehas_ports::{
    Account, AccountId, AccountKind, At, Cite, Cites, Got, Holder, HolderId, Identity, ItemName,
    Kept, Outcome, ProjectName, Realm, Ref, Refusal, Report, Reports, Revision, Secret, TicketKey,
    Unread, WebLink,
};

use super::identity::login;
use super::marker_text;
use super::outcome;
use super::pools::{Asked, GRAPHQL};
use super::site::{Cred, Handle};
use super::wire::Ask;
use super::words;
use crate::Method;

pub(crate) const MALFORMED: Outcome = Outcome::Unread(Unread::Malformed);
pub(crate) const INCONSISTENT: Outcome = Outcome::Unread(Unread::Inconsistent);
pub(crate) const CUT: Outcome = Outcome::Unread(Unread::Cut);

/// The most items one GraphQL page holds.
pub(crate) const PAGE: usize = 100;

/// How many characters of a text `Depth::Cut` keeps, as the ports' fake
/// cuts it.
pub(crate) const CUT_TEXT: usize = 200;

/// An account, with the id GitHub keeps for it beside its login.
pub(crate) const ACCOUNT: &str =
    "__typename login ... on User { databaseId } ... on Bot { databaseId }";

/// The handle of the tickets and the blueprints ports on GitHub. It holds
/// slice 2's `Handle`, so a call keeps the pass's deadline, the holds and
/// the meter; the ports' outcomes it meets are counted once each.
pub(crate) struct Items {
    pub(crate) h: Handle,
    /// An outcome already counted where it was met, as a token's.
    told: Option<Outcome>,
}

impl Reports for Items {
    fn take_reports(&mut self) -> Vec<Report> {
        self.h.take_reports()
    }
}

impl Cites for Items {
    /// How GitHub names an item in a body: `#n` here, `owner/name#n`
    /// elsewhere; an account by `@login`; a marker and a mark as code.
    fn cite(&self, what: &Cite) -> String {
        let item = |r: &Ref<u64>| match r {
            Ref::Here(n) => format!("#{n}"),
            Ref::Elsewhere { project, item } => format!("{}{}", project.as_str(), item.as_str()),
        };
        match what {
            Cite::Ticket(Ref::Here(TicketKey::Number(n))) => item(&Ref::Here(n.get())),
            // A key of another tracker has no form in GitHub's text.
            Cite::Ticket(Ref::Here(TicketKey::Key(_))) => String::new(),
            Cite::Ticket(Ref::Elsewhere { project, item: i }) => item(&Ref::Elsewhere {
                project: project.clone(),
                item: i.clone(),
            }),
            Cite::Blueprint(r) => item(&numbered(r, |n| n.get())),
            Cite::Change(r) => item(&numbered(r, |n| n.get())),
            Cite::Account(l) => format!("@{}", l.as_str()),
            Cite::Marker(m) => marker_text::cite(m),
            Cite::Mark(m) => words::cite_mark(m),
            // A cite this copy does not know names nothing.
            _ => String::new(),
        }
    }

    /// The link each read of this project's item gives, and an account's
    /// page; None for a mark, a marker and an item of another project.
    fn link(&self, what: &Cite) -> Option<WebLink> {
        let page = |path: String| WebLink::new(format!("{}{path}", web_root())).ok();
        let project = self.project();
        match what {
            Cite::Ticket(Ref::Here(TicketKey::Number(n))) => page(format!("/{project}/issues/{n}")),
            Cite::Blueprint(Ref::Here(n)) => page(format!("/{project}/issues/{}", n.get())),
            Cite::Change(Ref::Here(n)) => page(format!("/{project}/pull/{}", n.get())),
            Cite::Account(l) => page(format!("/{}", l.as_str())),
            _ => None,
        }
    }
}

/// GitHub's web root.
pub(crate) const WEB: &str = "https://github.com";

fn web_root() -> &'static str {
    WEB
}

fn numbered<T: Copy>(r: &Ref<T>, get: impl Fn(T) -> u64) -> Ref<u64> {
    match r {
        Ref::Here(n) => Ref::Here(get(*n)),
        Ref::Elsewhere { project, item } => Ref::Elsewhere {
            project: project.clone(),
            item: item.clone(),
        },
    }
}

/// A variable of a question.
pub(crate) enum Var {
    Int(u64),
    Text(String),
    /// A list of texts, as a filter's labels.
    Texts(Vec<String>),
    /// Sent as null: no cursor yet.
    Null,
}

/// The body of a question, as it is sent.
pub(crate) fn body<S: AsRef<str>>(doc: &str, vars: &[(S, Var)]) -> String {
    let mut variables = serde_json::Map::new();
    for (name, v) in vars {
        let value = match v {
            Var::Int(n) => json!(n),
            Var::Text(t) => json!(t),
            Var::Texts(t) => json!(t),
            Var::Null => serde_json::Value::Null,
        };
        variables.insert(name.as_ref().to_owned(), value);
    }
    json!({ "query": doc, "variables": variables }).to_string()
}

/// GitHub's answer to a question, its `data.repository` as `T`.
#[derive(Deserialize)]
struct Envelope<T> {
    data: Option<Data<T>>,
}

#[derive(Deserialize)]
struct Data<T> {
    repository: Option<T>,
}

#[derive(Deserialize)]
struct Errors {
    #[serde(default)]
    errors: Vec<PathError>,
}

#[derive(Deserialize)]
struct PathError {
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    path: Vec<serde_json::Value>,
}

/// A node of a union, by its type, read on once its type is known.
#[derive(Deserialize)]
pub(crate) struct Typed {
    #[serde(rename = "__typename")]
    pub(crate) kind: String,
    #[serde(flatten)]
    rest: serde_json::Map<String, serde_json::Value>,
}

/// What every issue answer names first: whose and which it is.
#[derive(Deserialize)]
pub(crate) struct Head {
    number: u64,
    repository: Repo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Repo {
    pub(crate) name_with_owner: String,
}

/// The fields that name an issue or a pull request another item points at.
pub(crate) const NAMED: &str = "number state repository { nameWithOwner }";

/// An issue or a pull request another item points at.
#[derive(Deserialize)]
pub(crate) struct Named {
    pub(crate) number: u64,
    pub(crate) state: String,
    pub(crate) repository: Repo,
}

/// A connection's page.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Page<T> {
    #[serde(default)]
    pub(crate) total_count: Option<u64>,
    #[serde(default)]
    pub(crate) page_info: Option<PageInfo>,
    pub(crate) nodes: Vec<Option<T>>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PageInfo {
    #[serde(default)]
    pub(crate) has_next_page: Option<bool>,
    #[serde(default)]
    pub(crate) end_cursor: Option<String>,
    #[serde(default)]
    pub(crate) has_previous_page: Option<bool>,
    #[serde(default)]
    pub(crate) start_cursor: Option<String>,
}

impl<T> Page<T> {
    /// Every node, none missing: a null node is an answer that disagrees
    /// with itself.
    pub(crate) fn whole(self) -> Got<Vec<T>> {
        self.nodes
            .into_iter()
            .map(|n| n.ok_or(INCONSISTENT))
            .collect()
    }

    /// The nodes of a list GitHub gives in one page, checked against its
    /// count: past the page, `Unread(Cut)`; fewer than it says,
    /// `Unread(Inconsistent)`.
    pub(crate) fn one_page(self) -> Got<Vec<T>> {
        let total = self.total_count.ok_or(MALFORMED)?;
        let nodes = self.whole()?;
        let held = u64::try_from(nodes.len()).unwrap_or(u64::MAX);
        match total.cmp(&held) {
            std::cmp::Ordering::Equal => Ok(nodes),
            std::cmp::Ordering::Greater if nodes.len() >= PAGE => Err(CUT),
            _ => Err(INCONSISTENT),
        }
    }

    /// The cursor of the page after this one going forward, None after the
    /// last. A page that does not say, or says more with no cursor, is
    /// `Unread(Inconsistent)`.
    pub(crate) fn next(&self) -> Got<Option<String>> {
        let info = self.page_info.as_ref().ok_or(MALFORMED)?;
        match info.has_next_page.ok_or(MALFORMED)? {
            false => Ok(None),
            true => info.end_cursor.clone().map(Some).ok_or(INCONSISTENT),
        }
    }

    /// The cursor of the page before this one going back, None before the
    /// first.
    pub(crate) fn previous(&self) -> Got<Option<String>> {
        let info = self.page_info.as_ref().ok_or(MALFORMED)?;
        match info.has_previous_page.ok_or(MALFORMED)? {
            false => Ok(None),
            true => info.start_cursor.clone().map(Some).ok_or(INCONSISTENT),
        }
    }
}

/// An account as GitHub names one in a GraphQL answer.
#[derive(Deserialize, Clone)]
pub(crate) struct Who {
    #[serde(default, rename = "__typename")]
    kind: Option<String>,
    login: String,
    #[serde(default, rename = "databaseId")]
    id: Option<u64>,
}

/// The one reading of an account: its login folded once over GitHub's two
/// spellings, its kind from what GitHub says it is, and its id. GitHub's
/// answers say nothing of the factory's own account, and the site gives no
/// rule for it, so no account read here is `AccountKind::Ours`.
pub(crate) fn account(who: &Who) -> Account {
    let (name, bot) = login(&who.login);
    let kind = match (bot, who.kind.as_deref()) {
        (true, _) | (_, Some("Bot")) => AccountKind::Bot,
        (_, Some("User")) => AccountKind::Person,
        _ => AccountKind::Unknown,
    };
    let mut account = Account::new(Realm::CodeHost, name, kind);
    account.id = who.id.map(|n| AccountId::new(n.to_string()));
    account
}

/// A GitHub time, `YYYY-MM-DDTHH:MM:SSZ`, as the ports' `At`.
pub(crate) fn at(text: &str) -> Got<At> {
    crate::app::epoch_of(text)
        .and_then(|s| i64::try_from(s).ok())
        .map(At::new)
        .ok_or(MALFORMED)
}

/// The revision of a text and the title it sits under, as GitHub holds
/// them, markers included: their sum, each part after its length so no
/// two pairs sum alike.
pub(crate) fn revision(parts: &[&str]) -> Revision {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    for part in parts {
        ctx.update(part.len().to_string().as_bytes());
        ctx.update(b":");
        ctx.update(part.as_bytes());
    }
    let hex: String = ctx
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Revision::new(hex)
}

/// A text cut to `CUT_TEXT` characters, on a character's boundary.
pub(crate) fn cut(text: &str) -> String {
    text.chars().take(CUT_TEXT).collect()
}

impl Typed {
    /// The node read as `T`, now its type is known.
    pub(crate) fn read<T: DeserializeOwned>(self) -> Got<T> {
        serde_json::from_value(serde_json::Value::Object(self.rest)).map_err(|_| MALFORMED)
    }
}

impl Items {
    pub(crate) fn new(h: Handle) -> Items {
        Items { h, told: None }
    }

    /// The project's `owner/name`.
    pub(crate) fn project(&self) -> String {
        format!("{}/{}", self.h.shared.owner, self.h.shared.name)
    }

    /// Whether GitHub's `owner/name` is this project's.
    pub(crate) fn mine(&self, repo: &Repo) -> bool {
        repo.name_with_owner.eq_ignore_ascii_case(&self.project())
    }

    /// An item another names, here or in another project.
    pub(crate) fn named<T>(
        &self,
        repo: &Repo,
        number: u64,
        here: impl FnOnce(u64) -> Got<T>,
    ) -> Got<Ref<T>> {
        if self.mine(repo) {
            return here(number).map(Ref::Here);
        }
        Ok(Ref::Elsewhere {
            project: ProjectName::new(repo.name_with_owner.clone()),
            item: ItemName::new(format!("#{number}")),
        })
    }

    /// Runs one port call: past the deadline a timeout with no request, as
    /// every call; its failure counted once for the pass's report.
    pub(crate) fn answer<T>(&mut self, read: impl FnOnce(&mut Items) -> Got<T>) -> Got<T> {
        let got = self.h.within().and_then(|()| read(self));
        let told = self.told.take();
        if let Err(o) = &got
            && told.as_ref() != Some(o)
        {
            self.h.report(o);
        }
        got
    }

    /// A read that may find its answer moving under it: one `Inconsistent`
    /// read is read again once, inside the caller's deadline, and a
    /// second is the answer. No other outcome is retried.
    pub(crate) fn settled<T>(&mut self, mut read: impl FnMut(&mut Items) -> Got<T>) -> Got<T> {
        match read(self) {
            Err(o) if o == INCONSISTENT => {
                self.h.within()?;
                read(self)
            }
            got => got,
        }
    }

    /// The credential the handle's actor sends and the holder whose
    /// budget it spends. The factory's token is the identity handle's,
    /// kept or minted; a person's is their own. GitHub's GraphQL takes no
    /// anonymous reader, and a deploy credential reads no issues.
    fn credential(&mut self) -> Got<(Secret, Holder)> {
        match self.h.cred.clone() {
            Cred::Ours(scope) => {
                let token = self.token(scope)?;
                let shared = std::sync::Arc::clone(&self.h.shared);
                let id = match shared.tokens.fact(&shared.site, Kept::Grant) {
                    Some(n) => format!("installation:{n}"),
                    None => format!("site:{}", shared.site.as_str()),
                };
                Ok((token, Holder::Ours(HolderId::new(id))))
            }
            Cred::Given(key, _, scope) => {
                let token = self.token(scope)?;
                Ok((token, self.h.person_holder(&key)))
            }
            Cred::Person(key, secret) => Ok((secret, self.h.person_holder(&key))),
            Cred::Deploy(_) => Err(Outcome::Forbidden),
            Cred::Anonymous => Err(Outcome::Refused(Refusal::Unsupported)),
        }
    }

    /// The identity handle's token of `scope`; a failure is counted there.
    fn token(&mut self, scope: tehas_ports::Scope) -> Got<Secret> {
        match Identity::token(&mut self.h, scope) {
            Ok(t) => Ok(t.secret),
            Err(o) => {
                self.told = Some(o.clone());
                Err(o)
            }
        }
    }

    /// One question sent, and GitHub's answer whole: its outcome when it
    /// is none, a person's credential GitHub no longer takes told to the
    /// keyring.
    fn send<S: AsRef<str>>(&mut self, doc: &str, vars: &[(S, Var)]) -> Got<crate::Answer> {
        let (token, holder) = self.credential()?;
        let mut ask = Ask::new(Method::POST, GRAPHQL);
        ask.body = Some(body(doc, vars));
        ask.token = Some(token);
        self.h.exchange(Asked::Query, ask, &holder)
    }

    fn signed_out(&self, o: &Outcome) {
        if let (Outcome::SignedOut, Cred::Person(key, _)) = (o, &self.h.cred) {
            self.h.shared.signed_out(key);
        }
    }

    /// One question, its answer's `data.repository` read as `T`. Any
    /// GraphQL error fails the whole answer, partial data or not.
    pub(crate) fn query<T: DeserializeOwned, S: AsRef<str>>(
        &mut self,
        doc: &str,
        vars: &[(S, Var)],
    ) -> Got<T> {
        let answer = self.send(doc, vars)?;
        if let Err(o) = outcome::of(&answer, Asked::Query, net::now()) {
            self.signed_out(&o);
            return Err(o);
        }
        let envelope: Envelope<T> = serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        envelope.data.and_then(|d| d.repository).ok_or(MALFORMED)
    }

    /// One question of several items, each under its alias. An item is
    /// `NotFound` only when its alias is null and a NOT_FOUND error names
    /// its path; a null that no error names is `Unread(Malformed)`. Any
    /// other error fails them all, with the outcome of the first such
    /// error, so a permission error is never read as not found.
    pub(crate) fn query_each<S: AsRef<str>>(
        &mut self,
        doc: &str,
        vars: &[(S, Var)],
        aliases: &[String],
    ) -> Got<HashMap<String, Got<Typed>>> {
        let answer = self.send(doc, vars)?;
        let errors = match serde_json::from_slice::<Errors>(&answer.body) {
            Ok(e) if answer.status == 200 => e.errors,
            _ => Vec::new(),
        };
        let not_found = |e: &PathError| e.kind.as_deref() == Some("NOT_FOUND");
        // The answer judged with only its first error that is not
        // NOT_FOUND, or with none: its status, a spent budget, or that
        // error names the outcome, through slice 2's mapping.
        let other = errors.iter().position(|e| !not_found(e));
        let mut whole: serde_json::Value =
            serde_json::from_slice(&answer.body).unwrap_or(serde_json::Value::Null);
        if let Some(map) = whole.as_object_mut() {
            match other {
                Some(i) => {
                    let first = map
                        .get("errors")
                        .and_then(|e| e.get(i))
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    map.insert("errors".to_owned(), json!([first]));
                }
                None => {
                    map.remove("errors");
                }
            }
        }
        let judged = crate::Answer {
            status: answer.status,
            headers: answer.headers.clone(),
            body: if whole.is_object() {
                bytes::Bytes::from(whole.to_string())
            } else {
                answer.body.clone()
            },
        };
        if let Err(o) = outcome::of(&judged, Asked::Query, net::now()) {
            self.signed_out(&o);
            return Err(o);
        }
        let named: Vec<&str> = errors
            .iter()
            .filter(|e| not_found(e))
            .map(|e| match e.path.as_slice() {
                [_, alias] => alias.as_str().unwrap_or(""),
                _ => "",
            })
            .collect();
        if named.iter().any(|a| !aliases.iter().any(|x| x == a)) {
            // A NOT_FOUND of no item asked.
            return Err(MALFORMED);
        }
        let envelope: Envelope<HashMap<String, Option<Typed>>> =
            serde_json::from_slice(&answer.body).map_err(|_| MALFORMED)?;
        let mut items = envelope.data.and_then(|d| d.repository).ok_or(MALFORMED)?;
        let mut out = HashMap::new();
        for a in aliases {
            let named = named.contains(&a.as_str());
            // Every alias asked is answered, null or not.
            let got = match (items.remove(a).ok_or(MALFORMED)?, named) {
                (Some(node), false) => Ok(node),
                (None, true) => Err(Outcome::NotFound),
                // An item and an error that says it is not there, or a null
                // no error explains.
                (Some(_), true) | (None, false) => Err(MALFORMED),
            };
            out.insert(a.clone(), got);
        }
        Ok(out)
    }

    /// The issue `number` of this project from a node of
    /// `issueOrPullRequest`: a pull request or nothing is `NotFound`, and
    /// an issue of another number or project `Unread(Inconsistent)`.
    pub(crate) fn issue<T: DeserializeOwned>(&self, node: Option<Typed>, number: u64) -> Got<T> {
        let node = node.ok_or(Outcome::NotFound)?;
        match node.kind.as_str() {
            "Issue" => {}
            "PullRequest" => return Err(Outcome::NotFound),
            _ => return Err(MALFORMED),
        }
        let all = serde_json::Value::Object(node.rest);
        let head: Head = serde_json::from_value(all.clone()).map_err(|_| MALFORMED)?;
        if head.number != number || !self.mine(&head.repository) {
            return Err(INCONSISTENT);
        }
        serde_json::from_value(all).map_err(|_| MALFORMED)
    }
}

/// An item asked by number, under the alias the question gives it.
#[derive(Deserialize)]
pub(crate) struct ByNumber {
    #[serde(rename = "issueOrPullRequest")]
    pub(crate) item: Option<Typed>,
}

/// A question of one item by number: `fields` are asked of it as an issue,
/// beside its type, number and project. `vars` declares the question's
/// variables beside `$owner`, `$name` and `$number`.
pub(crate) fn of_item(vars: &str, fields: &str) -> String {
    format!(
        "query($owner: String!, $name: String!, $number: Int!{vars}) {{ repository(owner: $owner, name: $name) {{ issueOrPullRequest(number: $number) {{ __typename ... on Issue {{ number repository {{ nameWithOwner }} {fields} }} ... on PullRequest {{ number repository {{ nameWithOwner }} }} }} }} }}"
    )
}

/// A question of several items by number, each item `i` under the alias
/// `k<i>` and its number in the variable `$n<i>`, with `fields` asked of
/// each as an issue: no number is written into the question's text.
pub(crate) fn of_items(count: usize, fields: &str) -> String {
    let decls: String = (0..count).map(|i| format!(", $n{i}: Int!")).collect();
    let each: Vec<String> = (0..count)
        .map(|i| {
            format!(
                "{}: issueOrPullRequest(number: $n{i}) {{ __typename ... on Issue {{ number repository {{ nameWithOwner }} {fields} }} ... on PullRequest {{ number repository {{ nameWithOwner }} }} }}",
                alias(i)
            )
        })
        .collect();
    format!(
        "query($owner: String!, $name: String!{decls}) {{ repository(owner: $owner, name: $name) {{ {} }} }}",
        each.join(" ")
    )
}

/// The alias of the `i`th item of a question of several.
pub(crate) fn alias(i: usize) -> String {
    format!("k{i}")
}

/// The variables of a question of several items of `owner/name`.
pub(crate) fn several_vars(owner: &str, name: &str, numbers: &[u64]) -> Vec<(String, Var)> {
    let mut vars = vec![
        ("owner".to_owned(), Var::Text(owner.to_owned())),
        ("name".to_owned(), Var::Text(name.to_owned())),
    ];
    vars.extend(
        numbers
            .iter()
            .enumerate()
            .map(|(i, n)| (format!("n{i}"), Var::Int(*n))),
    );
    vars
}

/// The variables of a question of the project, and of item `number`.
pub(crate) fn project_vars(items: &Items, number: Option<u64>) -> Vec<(&'static str, Var)> {
    let mut vars = vec![
        ("owner", Var::Text(items.h.shared.owner.clone())),
        ("name", Var::Text(items.h.shared.name.clone())),
    ];
    if let Some(n) = number {
        vars.push(("number", Var::Int(n)));
    }
    vars
}
