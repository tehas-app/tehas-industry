//! The credential calls, one owner of their items in both directions:
//! the five calls of the credential port as frames (tehas-app/
//! tehas-factory#5179), the cycle mint that crossed the socket before
//! them, and the caller's side of the port.
//!
//! The frames are the host's and the caller's shared word: a call
//! names its port, its method and its typed arguments, and the `for`
//! entry only on the settings row's host, on `mint` of scope `files`
//! and on `app` alone. An end carries the ports' answer as items, or
//! one of the ports' outcomes. A secret crosses in an item and appears
//! in no record: the credential rows are recorded by their template,
//! so a setup code that rode a path lands in no line.
//!
//! The holder of the App's long-lived credentials is asked over the
//! caller's own connection, inside the credential call this caller
//! opened: `{why:"app"}` is answered with the assertion the key signed
//! now, `{why:"client"}` with the App's client, each refused by a
//! holder that has none. A question this end cannot answer is refused,
//! never invented: the host then sends nothing that needs it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tehas_ports::{
    self as p, Account, AccountId, AccountKind, AppFacts, AppMade, At, Client, CredentialHolder,
    Got, Login, Minted, Outcome, ProjectId, ProjectName, Realm, RepoName, Report, Reports, Scope,
    Secret, SetupCode, SignInCode, SignedIn, Token, WebLink,
};

use crate::caller::{Connection, End};
use crate::frame::{Body, Item};
use crate::site::Lender;
use crate::sockets::Socket;
use crate::words::{Fault, Stamp};

/// What the host does when core asks for the cycle's token. The host
/// makes the request of its upstream and reads the answer; the token it
/// hands back passed every check the contract gives it, or the call
/// failed with the fault the answer left.
pub trait Minter: Send + Sync {
    /// The cycle's token, bound as asked: all of the cycle's permissions
    /// with `read_only` false, the reading set with it true. The frame
    /// makes this choice between the cycle's two tables. The host's
    /// peer check takes any process of the instance's login user, as
    /// on the direct path where that same user reads the App key: the
    /// instance group is admitted by the socket directory, not by
    /// that check. Any process of that user can choose the writable
    /// table through the frame, and nothing wider: the frame's choice
    /// is what such a peer controls. No frame can reach
    /// wider than the writable table, and the frame's own permission
    /// entries bind nothing. `stamp` is what the frame carried: the request id
    /// and the resolved addresses, which the request of the upstream
    /// must name. `until` is the call's deadline in seconds when it
    /// carried one; None when it did not, and the host bounds the
    /// request with its own limit either way, never past it.
    fn cycle(&self, read_only: bool, stamp: &Stamp, until: Option<i64>) -> Result<Token, Fault>;
}

/// The token as the answer's items: the secret and the expiry, the two
/// a minted handle carries.
pub(crate) fn item(token: &Token) -> Item {
    Item::Map(vec![
        (
            "token".to_string(),
            Item::Text(token.secret.expose().to_string()),
        ),
        ("until".to_string(), Item::Int(token.until.secs())),
    ])
}

/// The token as core reads it back, or nothing when the answer names no
/// usable token. An empty secret is no token: the value fails here
/// rather than reach the git askpass.
pub(crate) fn of(item: &Item) -> Option<Token> {
    let secret = item.get("token")?.text()?;
    if secret.is_empty() {
        return None;
    }
    let until = item.get("until")?.int()?;
    Some(Token::new(Secret::new(secret), At::new(until)))
}

/// A fault as the caller of this port sees it: the mint's outcome is an
/// end, and an end names why the request reached nowhere, whether
/// anything was sent, and whether to look again. The cause a named
/// upstream fault rode to the caller with the desk, as with any
/// request through the gate. A cause that refuses the ask
/// (`Cause::refuses`) ends `Forbidden`, as the gate's own requests end
/// on it. This one function is the owner of the
/// mint's ends, the direct path's named refusal among them: the host's
/// minter, the served port and the credential desk's mint all map
/// their fault here, so no two of them answer the same frame with two
/// different ends.
pub fn outcome(fault: Fault) -> Outcome {
    match fault {
        Fault::Timeout(s) => Outcome::Unavailable {
            why: p::Passing::Timeout,
            sent: s,
        },
        Fault::Unavailable(s) => Outcome::Unavailable {
            why: p::Passing::Unreachable,
            sent: s,
        },
        Fault::TooLarge => Outcome::Unavailable {
            why: p::Passing::Server,
            sent: p::Sent::Maybe,
        },
        Fault::Upstream(_, cause) if cause.refuses() => Outcome::Forbidden,
        Fault::Upstream(s, _) => Outcome::Unavailable {
            why: p::Passing::Unreachable,
            sent: s,
        },
    }
}

/// One of the credential port's five calls, as the frame's method word
/// names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// What the site says of the App.
    App,
    /// Whether a name is a group and not a person.
    IsGroup,
    /// A token of the App for one project under one scope.
    Mint,
    /// The person behind a finished sign-in, and their token.
    SignedIn,
    /// The long-lived credentials of a new App, for its setup code.
    AppMade,
}

impl Method {
    /// The five calls, in the order the port's wit names them: the
    /// words the entry's rows carry them under, prefixed `credentials.`,
    /// are the words that tell a credential row from every other.
    pub const ALL: [Method; 5] = [
        Method::App,
        Method::IsGroup,
        Method::Mint,
        Method::SignedIn,
        Method::AppMade,
    ];

    /// The method a call frame names, or nothing for a word that names
    /// none of the five.
    pub fn parse(word: &str) -> Option<Method> {
        Some(match word {
            "app" => Method::App,
            "is-group" => Method::IsGroup,
            "mint" => Method::Mint,
            "signed-in" => Method::SignedIn,
            "app-made" => Method::AppMade,
            _ => return None,
        })
    }

    /// The method's word, as the frame names it.
    pub fn word(self) -> &'static str {
        match self {
            Method::App => "app",
            Method::IsGroup => "is-group",
            Method::Mint => "mint",
            Method::SignedIn => "signed-in",
            Method::AppMade => "app-made",
        }
    }

    /// The method's one name against the reach's rows and the table's
    /// operations: with an underscore, as the rows and the design spell
    /// it. The call enters under this name, so the row of the call is
    /// found by the method of the call; the frame's word above keeps its
    /// dashes and no row ever reads it.
    pub fn row_word(self) -> &'static str {
        match self {
            Method::App => "app",
            Method::IsGroup => "is_group",
            Method::Mint => "mint",
            Method::SignedIn => "signed_in",
            Method::AppMade => "app_made",
        }
    }

    /// Whether the frame may carry a `for` project for this method at
    /// all: `app` alone, and `mint` under the `files` scope, which is
    /// the scope the settings row's host writes its unit with
    /// (`TEHAS_ADAPTER_FOR`). Every other call names its project from
    /// the host's own settings.
    pub fn takes_for(self, scope: Option<Scope>) -> bool {
        match self {
            Method::App => true,
            Method::Mint => scope == Some(Scope::Files),
            _ => false,
        }
    }
}

/// The typed arguments of one credential call, read from the frame's
/// `args` item. A call whose arguments do not read is `Refused(Invalid)`
/// before anything runs.
#[derive(Clone, Debug)]
pub struct Args {
    /// The scope of a `mint` alone.
    pub scope: Option<Scope>,
    /// The account name of an `is-group` alone.
    pub name: Option<String>,
    /// The code of a `signed-in` or an `app-made`, never in a record.
    pub code: Option<Secret>,
    /// The caller's own callback, of a `signed-in` alone.
    pub back: Option<String>,
}

impl Args {
    /// The arguments of one method's call, read from the frame. A
    /// missing or unreadable argument of the method's own list refuses
    /// the call; an argument of another method's list is not asked for.
    pub fn read(method: Method, args: &Item) -> Option<Args> {
        let text = |key: &str| args.get(key).and_then(|i| i.text()).map(str::to_string);
        let mut a = Args {
            scope: None,
            name: None,
            code: None,
            back: None,
        };
        match method {
            Method::App => {}
            Method::IsGroup => {
                a.name = Some(text("name")?);
            }
            Method::Mint => {
                a.scope = Some(crate::words::scope_of(&text("scope")?)?);
            }
            Method::SignedIn => {
                a.code = Some(Secret::new(text("code")?));
                a.back = Some(text("back")?);
            }
            Method::AppMade => {
                a.code = Some(Secret::new(text("code")?));
            }
        }
        Some(a)
    }

    /// The arguments as the frame's `args` item.
    pub fn item(&self) -> Item {
        let mut entries: Vec<(String, Item)> = Vec::new();
        if let Some(scope) = self.scope {
            if let Some(word) = crate::words::scope_word(scope) {
                entries.push(("scope".to_string(), Item::Text(word.to_string())));
            }
        }
        if let Some(name) = &self.name {
            entries.push(("name".to_string(), Item::Text(name.clone())));
        }
        if let Some(code) = &self.code {
            entries.push(("code".to_string(), Item::Text(code.expose().to_string())));
        }
        if let Some(back) = &self.back {
            entries.push(("back".to_string(), Item::Text(back.clone())));
        }
        Item::Map(entries)
    }
}

/// The answer of one credential call as the end frame's `ok` item, in
/// the shapes both sides read. Each `end_*` function is the one writer
/// of its shape and each `of_*` the one reader, so the host's answer
/// and the caller's reading cannot come apart.
fn account_item(id: &str, login: &str) -> Item {
    Item::Map(vec![
        ("id".to_string(), Item::Text(id.to_string())),
        ("login".to_string(), Item::Text(login.to_string())),
    ])
}

fn token_item(token: &Token) -> Item {
    Item::Map(vec![
        (
            "secret".to_string(),
            Item::Text(token.secret.expose().to_string()),
        ),
        ("until".to_string(), Item::Int(token.until.secs())),
    ])
}

fn of_token(item: &Item) -> Option<Token> {
    let secret = item.get("secret")?.text()?;
    if secret.is_empty() {
        return None;
    }
    Some(Token::new(
        Secret::new(secret),
        At::new(item.get("until")?.int()?),
    ))
}

fn account_fields(item: &Item) -> Option<(String, String)> {
    Some((
        item.get("id")?.text()?.to_string(),
        item.get("login")?.text()?.to_string(),
    ))
}

fn of_account(item: &Item, kind: AccountKind) -> Option<Account> {
    let (id, login) = account_fields(item)?;
    if login.is_empty() {
        return None;
    }
    let mut account = Account::new(Realm::CodeHost, Login::new(login), kind);
    account.id = (!id.is_empty()).then(|| AccountId::new(id));
    Some(account)
}

/// The App's facts as the end answers an `app` call.
pub fn end_app(facts: &AppFacts) -> Item {
    let mut grants: Vec<(String, Item)> = Vec::new();
    for (name, level) in &facts.grants {
        grants.push((name.clone(), Item::Text(level.clone())));
    }
    let id = facts
        .account
        .id
        .as_ref()
        .map(|i| i.as_str().to_string())
        .unwrap_or_default();
    Item::Map(vec![
        (
            "account".to_string(),
            account_item(&id, facts.account.login.as_str()),
        ),
        ("grants".to_string(), Item::Map(grants)),
        (
            "on".to_string(),
            Item::List(
                facts
                    .on
                    .iter()
                    .map(|l| Item::Text(l.as_str().to_string()))
                    .collect(),
            ),
        ),
        ("here".to_string(), Item::Bool(facts.here)),
        (
            "container-words".to_string(),
            Item::Bool(facts.container_words),
        ),
    ])
}

/// The member of [`end_app_whole`] that names what the upstream knows.
const KNOWS: &str = "knows";

/// [`end_app`], and what the upstream knows beside it: for the console's
/// socket alone, whose update asks it. No other caller is told.
pub fn end_app_whole(facts: &AppFacts) -> Item {
    let end = end_app(facts);
    let (Some(knows), Item::Map(mut members)) = (&facts.knows, end.clone()) else {
        return end;
    };
    let text = |k: &str, v: &str| (k.to_string(), Item::Text(v.to_string()));
    members.push((
        KNOWS.to_string(),
        Item::Map(vec![
            text("release", &knows.release),
            text("operations", &knows.operations),
        ]),
    ));
    Item::Map(members)
}

/// The App's facts as the caller reads them back. The App's own account
/// id is filled by the host from the proved answer, so the item carries
/// the login the caller folds; the kind is the App's, `Bot`.
pub fn of_app(item: &Item) -> Option<AppFacts> {
    let account = of_account(item.get("account")?, AccountKind::Bot)?;
    let mut grants = Vec::new();
    if let Item::Map(entries) = item.get("grants")? {
        for (name, level) in entries {
            grants.push((name.clone(), level.text()?.to_string()));
        }
    } else {
        return None;
    }
    let on = item
        .get("on")?
        .list()?
        .iter()
        .filter_map(|l| l.text())
        .map(|l| Login::new(l.to_string()))
        .collect();
    let mut facts = AppFacts::new(account, grants, on);
    facts.here = of_bool(item.get("here")?)?;
    // A host of an earlier release names no such member.
    facts.container_words = item
        .get("container-words")
        .is_some_and(|i| of_bool(i) == Some(true));
    facts.knows = item.get(KNOWS).and_then(|k| {
        Some(p::Knows::new(
            k.get("release")?.text()?.to_string(),
            k.get("operations")?.text()?.to_string(),
        ))
    });
    Some(facts)
}

/// A minted token as the end answers a `mint` call: the token, the
/// scope it was minted under, the project it is good for and the
/// project's own id.
pub fn end_mint(minted: &Minted) -> Option<Item> {
    Some(Item::Map(vec![
        ("token".to_string(), token_item(&minted.token)),
        (
            "scope".to_string(),
            Item::Text(crate::words::scope_word(minted.scope)?.to_string()),
        ),
        (
            "project".to_string(),
            Item::Text(minted.project.as_str().to_string()),
        ),
        ("id".to_string(), Item::Text(minted.id.as_str().to_string())),
    ]))
}

/// The minted token as the caller reads it back.
pub fn of_mint(item: &Item) -> Option<Minted> {
    let token = of_token(item.get("token")?)?;
    let scope = crate::words::scope_of(item.get("scope")?.text()?)?;
    let project = ProjectName::new(item.get("project")?.text()?);
    let id = ProjectId::new(item.get("id")?.text()?);
    Some(Minted::new(token, scope, project, id))
}

/// The signed-in person and their token as the end answers a
/// `signed-in` call.
pub fn end_signed_in(signed: &SignedIn) -> Item {
    Item::Map(vec![
        ("token".to_string(), token_item(&signed.token)),
        (
            "account".to_string(),
            account_item(
                signed.account.id.as_ref().map(|i| i.as_str()).unwrap_or(""),
                signed.account.login.as_str(),
            ),
        ),
    ])
}

/// The signed-in person as the caller reads them back: a person, with
/// the id and login the proved answer gave.
pub fn of_signed_in(item: &Item) -> Option<SignedIn> {
    Some(SignedIn::new(
        of_account(item.get("account")?, AccountKind::Person)?,
        of_token(item.get("token")?)?,
    ))
}

/// The new App's long-lived credentials as the end answers an
/// `app-made` call.
pub fn end_app_made(made: &AppMade) -> Item {
    let client = match &made.client {
        None => Item::Null,
        Some(c) => Item::Map(vec![
            ("id".to_string(), Item::Text(c.id.clone())),
            (
                "secret".to_string(),
                Item::Text(c.secret.expose().to_string()),
            ),
        ]),
    };
    Item::Map(vec![
        ("app".to_string(), Item::Text(made.app.clone())),
        (
            "login".to_string(),
            Item::Text(made.login.as_str().to_string()),
        ),
        ("key".to_string(), Item::Text(made.key.expose().to_string())),
        ("client".to_string(), client),
    ])
}

/// The new App's credentials as the caller reads them back.
pub fn of_app_made(item: &Item) -> Option<AppMade> {
    let client = match item.get("client")? {
        Item::Null => None,
        c => Some(Client::new(
            c.get("id")?.text()?.to_string(),
            Secret::new(c.get("secret")?.text()?.to_string()),
        )),
    };
    let mut made = AppMade::new(
        item.get("app")?.text()?.to_string(),
        Login::new(item.get("login")?.text()?.to_string()),
        Secret::new(item.get("key")?.text()?.to_string()),
    );
    made.client = client;
    Some(made)
}

/// The assertion the holder signed, as its callback answers: the id,
/// the secret and the end, the three a lent handle carries.
pub fn app_answer(token: &Token) -> Item {
    Item::Map(vec![
        ("id".to_string(), Item::Int(0)),
        (
            "secret".to_string(),
            Item::Text(token.secret.expose().to_string()),
        ),
        ("until".to_string(), Item::Int(token.until.secs())),
    ])
}

/// The signed assertion as the host reads a callback's answer, or
/// nothing where it does not read as a token.
pub fn of_app_answer(item: &Item) -> Option<Token> {
    let secret = item.get("secret")?.text()?;
    if secret.is_empty() {
        return None;
    }
    Some(Token::new(
        Secret::new(secret),
        At::new(item.get("until")?.int()?),
    ))
}

/// The App's client as its callback answers.
pub fn client_answer(client: &Client) -> Item {
    Item::Map(vec![
        ("id".to_string(), Item::Text(client.id.clone())),
        (
            "secret".to_string(),
            Item::Text(client.secret.expose().to_string()),
        ),
    ])
}

/// The client as the host reads a callback's answer.
pub fn of_client_answer(item: &Item) -> Option<Client> {
    let id = item.get("id")?.text()?;
    let secret = item.get("secret")?.text()?;
    if id.is_empty() || secret.is_empty() {
        return None;
    }
    Some(Client::new(id.to_string(), Secret::new(secret)))
}

/// The words the rows of the credential ports keep: the names their
/// take records an answer under, named once here for the host's reader
/// and the gateway's alike, as the ends above are the one shape of the
/// answers back. A row that keeps none of what its method's end needs
/// leaves the call unread, never empty.
pub mod row {
    use tehas_ports::reach::edge::Taken;
    use tehas_ports::At;

    /// The minted or exchanged token, a secret.
    pub const TOKEN: &str = "token";
    /// Its end, the calendar text the row's proof reads.
    pub const UNTIL: &str = "until";
    /// The project's own id, on a mint.
    pub const PROJECT_ID: &str = "project-id";
    /// The account's login, of the App and of the person alike.
    pub const LOGIN: &str = "login";
    /// The account's login as the rows of the entry keep it, the word
    /// the account read takes.
    pub const ACCOUNT_LOGIN: &str = "account-login";
    /// The account's stable id, where the row keeps one.
    pub const ACCOUNT_ID: &str = "account-id";
    /// The account's kind, in the host's own words.
    pub const KIND: &str = "kind";
    /// The permissions held on the repository, names to levels.
    pub const GRANTED: &str = "granted";
    /// The projects the App is installed on.
    pub const INSTALLED: &str = "installed";
    /// Whether a name is a group and not a person.
    pub const GROUP: &str = "group";
    /// Whether the App is installed on this repository.
    pub const HERE: &str = "here";
    /// The new App's name.
    pub const APP: &str = "app";
    /// The new App's private key, a secret.
    pub const KEY: &str = "key";
    /// The exchange client's id.
    pub const CLIENT_ID: &str = "client-id";
    /// The exchange client's secret.
    pub const CLIENT_SECRET: &str = "client-secret";
    /// A token's life as a count of seconds, where the row keeps one in
    /// place of a calendar end.
    pub const LASTS: &str = "lasts";
    /// The installation's own figure: the installation row's proof of
    /// the install. Where it stands taken, the App stands installed on
    /// the repository of the call.
    pub const GRANT: &str = "grant";

    /// The end of a taken token: a row proves `until` as the calendar
    /// text of the answer, and records it so; a row that kept a count
    /// of seconds stands as it is; and where the row took no calendar
    /// end but kept a count of seconds at `lasts`, the end is now plus
    /// that count, the count held to its own bounds of none, zero and
    /// a year by the row's proof (tehas-app/tehas-factory#5533). None
    /// where the row kept no end the host can read.
    pub fn until(row: &Taken) -> Option<At> {
        if let Some(secs) = row.number(UNTIL) {
            return i64::try_from(secs).ok().map(At::new);
        }
        if let Some(text) = row.text(UNTIL) {
            return tehas_ports::events::rfc3339::read(text);
        }
        let lasts = row.number(LASTS)?;
        if lasts == 0 || lasts > 365 * 86_400 {
            return None;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        i64::try_from(now.checked_add(lasts)?).ok().map(At::new)
    }
}

/// The refusal a caller with no holder, or a holder with nothing to
/// give, answers a callback with.
pub fn refused() -> Body {
    Body::map(vec![("refused".to_string(), Item::Bool(true))])
}

/// Whether a callback's answer is the caller's refusal.
pub fn is_refused(body: &Body) -> bool {
    matches!(body.get("refused"), Some(Item::Bool(true)))
}

/// What the host answers when the socket's peer opened a credential
/// call: the desk's holder questions asked inside it, the component
/// entered on the credential export, and the taken values read back
/// into the end's items. `for_project` is the frame's `for` entry,
/// which only the settings row's host takes, on `app` and on `mint` of
/// the `files` scope alone; a host of one project, or a method the
/// rule does not open, answers `Refused(Invalid)` with nothing sent.
pub trait CredentialHost: Send + Sync {
    /// Answer one credential call of `socket`'s caller. `at` is the
    /// call's clock key, already checked not to have passed, and `desk`
    /// is the connection's: the holder's questions ride this call's
    /// callback frames alone. The frame's stamp was checked at the
    /// desk before this call was made.
    fn credential(
        &self,
        socket: Socket,
        method: Method,
        args: &Args,
        for_project: Option<&str>,
        at: Option<At>,
        desk: &crate::lend::Desk,
    ) -> Result<Item, Outcome>;
}

/// Why no host took a credential call, as the caller itself saw it: the
/// two ends after which the caller may do the work in its own process
/// (tehas-app/tehas-factory#5226). Every other end is a host's that took
/// the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Untaken {
    /// Nothing listens on the host's socket: no socket file stands, or
    /// no host accepts on the one that stands. Nothing was sent. A
    /// socket that stands and refuses this end, such as one of the
    /// instance's group that this user may not open, is no such end:
    /// its words are [`AdapterCredentials::unconnected`]'s
    /// (tehas-app/tehas-factory#5638).
    NoConnection,
    /// The host refused the call as unsupported without saying it took
    /// it: a host that does not serve the credential port.
    NoPort,
}

/// The caller's side of the credential port: every call is one
/// connection to the host's socket and one instance of the port, with
/// nothing kept between two (tehas-app/tehas-factory#5179). The holder
/// answers the host's questions inside a call this client opened alone;
/// the lender lends the call's token, as every other caller's port
/// lends its own.
pub struct AdapterCredentials {
    dir: PathBuf,
    socket: Socket,
    keys: Arc<dyn Lender>,
    holder: Option<Arc<dyn CredentialHolder>>,
    project: Option<String>,
    until: Option<At>,
    seen: Vec<Outcome>,
    untaken: Option<Untaken>,
    unconnected: Option<String>,
    cause: Option<String>,
}

impl AdapterCredentials {
    /// The port of `socket` in `dir`, lending through `keys` and
    /// holding the App's long-lived credentials in `holder` where this
    /// caller holds any.
    pub fn new(
        dir: &Path,
        socket: Socket,
        keys: Arc<dyn Lender>,
        holder: Option<Arc<dyn CredentialHolder>>,
    ) -> Self {
        AdapterCredentials {
            dir: dir.to_path_buf(),
            socket,
            keys,
            holder,
            project: None,
            until: None,
            seen: Vec::new(),
            untaken: None,
            unconnected: None,
            cause: None,
        }
    }

    /// The port of one project: the `for` entry the settings row's
    /// host takes on `app` and on a `files` mint alone.
    pub fn of(&self, project: &RepoName) -> Self {
        let mut s = self.clone_shallow();
        s.project = Some(project.as_str().to_string());
        s
    }

    /// The port whose calls end by `at`.
    pub fn until(&self, at: At) -> Self {
        let mut s = self.clone_shallow();
        s.until = Some(at);
        s
    }

    fn clone_shallow(&self) -> Self {
        AdapterCredentials {
            dir: self.dir.clone(),
            socket: self.socket,
            keys: self.keys.clone(),
            holder: self.holder.clone(),
            project: self.project.clone(),
            until: self.until,
            seen: Vec::new(),
            untaken: None,
            unconnected: None,
            cause: None,
        }
    }

    /// One call, on a connection of its own: the frames this end
    /// numbers, the holder's questions answered on the way, and the
    /// end read back. A connection that ends out of step is dropped,
    /// as every other caller's is: this port makes one per call.
    fn call(&mut self, method: Method, args: &Args) -> Got<Item> {
        self.untaken = None;
        self.unconnected = None;
        self.cause = None;
        let mut conn = match Connection::connect_told(&self.dir, self.socket, crate::caller::wall) {
            Ok(c) => c,
            Err((down, none)) => {
                if none {
                    self.untaken = Some(Untaken::NoConnection);
                }
                self.unconnected = Some(down.why);
                return Err(self.kept(Outcome::Unavailable {
                    why: p::Passing::Unreachable,
                    sent: p::Sent::No,
                }));
            }
        };
        let mut entries = vec![("args".to_string(), args.item())];
        if let Some(project) = &self.project {
            entries.push(("for".to_string(), Item::Text(project.clone())));
        }
        // The call's stamp, sent as every port caller sends it: a call
        // that came without it asks of the upstream unformed, and
        // nothing is sent (tehas-app/tehas-industry#3100).
        let within = self.until.map(|at| {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            Duration::from_secs((at.secs().max(0) as u64).saturating_sub(now))
        });
        entries.extend(crate::site::stamp_args(self.keys.resolved(within)));
        // A port call carries the calling socket's scope too (10.4):
        // the gate holds a row of the factory's class unsent without it.
        if let Some(word) = self.keys.scope().and_then(crate::words::scope_word) {
            entries.push(("scope".to_string(), Item::Text(word.to_string())));
        }
        let holder = self.holder.clone();
        let renewer = &mut |_| None;
        let end = conn.call_credential(method.word(), entries, self.until, renewer, &mut |why| {
            let h = holder.as_ref()?;
            match why {
                "app" => h.assertion().map(|t| app_answer(&t)),
                "client" => h.client().map(|c| client_answer(&c)),
                _ => None,
            }
        });
        let end = match end {
            Ok(end) => end,
            Err(why) => return Err(self.kept(why)),
        };
        match end {
            End::Answer(item) => Ok(item),
            End::Outcome(why, cause) => {
                if why == Outcome::Refused(p::Refusal::Unsupported) && !conn.taken() {
                    self.untaken = Some(Untaken::NoPort);
                }
                self.cause = cause;
                Err(self.kept(why))
            }
        }
    }

    /// Why no host took the last call, or None where a host took it or
    /// no call was made.
    pub fn untaken(&self) -> Option<Untaken> {
        self.untaken
    }

    /// The words of the last call's connect where it failed, for any
    /// cause: nothing listening, a socket this user may not open, or a
    /// host that takes no more connections. None where it connected.
    pub fn unconnected(&self) -> Option<&str> {
        self.unconnected.as_deref()
    }

    /// The cause the last call's end carried beside its outcome, as the
    /// host wrote it: the caller holds it to the host's own words before
    /// it says it. None where the end carried none.
    pub fn cause(&self) -> Option<&str> {
        self.cause.as_deref()
    }

    /// The outcome the port reports: kept for `take_reports` once.
    fn kept(&mut self, why: Outcome) -> Outcome {
        self.seen.push(why.clone());
        why
    }
}

/// Whether the upstream of this host knows a container's words: it takes
/// the scope words `cycle-lend` and `cycle-issues`, which its answer of the
/// App tells ([`p::read_app`]), so no call is tried for it. For a host that
/// names an upstream alone: on the direct path no answer tells it, and false
/// means nothing there. An upstream that does not answer for the App yet is
/// older than the words. Any other end is not known, and the caller's to
/// weigh.
pub fn serves_container_words(creds: &mut dyn p::Credentials) -> Got<bool> {
    match creds.app() {
        Ok(facts) => Ok(facts.container_words),
        Err(Outcome::Refused(p::Refusal::Unsupported)) => Ok(false),
        Err(why) => Err(why),
    }
}

/// The truth of a boolean item, or nothing where it is no boolean.
fn of_bool(item: &Item) -> Option<bool> {
    match item {
        Item::Bool(b) => Some(*b),
        _ => None,
    }
}

impl p::Credentials for AdapterCredentials {
    fn app(&mut self) -> Got<AppFacts> {
        of_app(&self.call(
            Method::App,
            &Args {
                scope: None,
                name: None,
                code: None,
                back: None,
            },
        )?)
        .ok_or_else(|| self.kept(Outcome::Unread(p::Unread::Inconsistent)))
    }

    fn is_group(&mut self, name: &Login) -> Got<bool> {
        let item = self.call(
            Method::IsGroup,
            &Args {
                scope: None,
                name: Some(name.as_str().to_string()),
                code: None,
                back: None,
            },
        )?;
        of_bool(&item).ok_or_else(|| self.kept(Outcome::Unread(p::Unread::Inconsistent)))
    }

    fn mint(&mut self, scope: Scope) -> Got<Minted> {
        of_mint(&self.call(
            Method::Mint,
            &Args {
                scope: Some(scope),
                name: None,
                code: None,
                back: None,
            },
        )?)
        .ok_or_else(|| self.kept(Outcome::Unread(p::Unread::Inconsistent)))
    }

    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn> {
        of_signed_in(&self.call(
            Method::SignedIn,
            &Args {
                scope: None,
                name: None,
                code: Some(Secret::new(code.as_str().to_string())),
                back: Some(back.as_str().to_string()),
            },
        )?)
        .ok_or_else(|| self.kept(Outcome::Unread(p::Unread::Inconsistent)))
    }

    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade> {
        of_app_made(&self.call(
            Method::AppMade,
            &Args {
                scope: None,
                name: None,
                code: Some(Secret::new(code.as_str().to_string())),
                back: None,
            },
        )?)
        .ok_or_else(|| self.kept(Outcome::Unread(p::Unread::Inconsistent)))
    }
}

impl Reports for AdapterCredentials {
    /// The ends the calls met since the last take, as the identity
    /// port's: the port has no word of its own in the ledger yet.
    fn take_reports(&mut self) -> p::Got<Vec<Report>> {
        let mut reports: Vec<Report> = Vec::new();
        for why in std::mem::take(&mut self.seen) {
            match reports.iter_mut().find(|r| r.outcome == why) {
                Some(r) => r.calls += 1,
                None => {
                    let mut r = Report::new(p::PortName::Identity, why);
                    r.calls = 1;
                    reports.push(r);
                }
            }
        }
        Ok(reports)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a_token() -> Token {
        Token::new(Secret::new("s3cret"), At::new(1_800_000_000))
    }

    #[test]
    fn the_five_methods_read_their_words_both_ways() {
        for m in [
            Method::App,
            Method::IsGroup,
            Method::Mint,
            Method::SignedIn,
            Method::AppMade,
        ] {
            assert_eq!(Method::parse(m.word()), Some(m));
        }
        assert_eq!(Method::parse("token"), None, "the old words are gone");
    }

    #[test]
    fn only_app_and_a_files_mint_may_take_a_for_project() {
        assert!(Method::App.takes_for(None));
        assert!(Method::Mint.takes_for(Some(Scope::Files)));
        assert!(!Method::Mint.takes_for(Some(Scope::Read)));
        assert!(!Method::Mint.takes_for(None));
        for m in [Method::IsGroup, Method::SignedIn, Method::AppMade] {
            assert!(!m.takes_for(Some(Scope::Files)), "{m:?} names none");
        }
    }

    #[test]
    fn each_method_reads_its_own_arguments_back_from_the_frame() {
        let a = Args {
            scope: Some(Scope::Files),
            name: None,
            code: None,
            back: None,
        };
        assert_eq!(
            Args::read(Method::Mint, &a.item()).unwrap().scope,
            Some(Scope::Files)
        );
        let a = Args {
            scope: None,
            name: Some("tehas-bot".to_string()),
            code: None,
            back: None,
        };
        assert_eq!(
            Args::read(Method::IsGroup, &a.item())
                .unwrap()
                .name
                .as_deref(),
            Some("tehas-bot")
        );
        let a = Args {
            scope: None,
            name: None,
            code: Some(Secret::new("c0de")),
            back: Some("https://back.test/".to_string()),
        };
        let read = Args::read(Method::SignedIn, &a.item()).unwrap();
        assert_eq!(read.code.as_ref().unwrap().expose(), "c0de");
        assert_eq!(read.back.as_deref(), Some("https://back.test/"));
        let a = Args {
            scope: None,
            name: None,
            code: Some(Secret::new("c0de")),
            back: None,
        };
        assert_eq!(
            Args::read(Method::AppMade, &a.item())
                .unwrap()
                .code
                .as_ref()
                .unwrap()
                .expose(),
            "c0de"
        );
    }

    #[test]
    fn a_call_of_no_own_argument_is_unreadable() {
        assert!(Args::read(Method::IsGroup, &Item::Map(vec![])).is_none());
        assert!(Args::read(Method::Mint, &Item::Map(vec![])).is_none());
        assert!(Args::read(Method::SignedIn, &Item::Map(vec![])).is_none());
        assert!(Args::read(Method::AppMade, &Item::Map(vec![])).is_none());
        assert!(
            Args::read(Method::App, &Item::Map(vec![])).is_some(),
            "app asks nothing"
        );
    }

    /// A site that answers for its App alone, as it is told to.
    struct Told(Got<AppFacts>);

    impl Reports for Told {
        fn take_reports(&mut self) -> Got<Vec<Report>> {
            Ok(Vec::new())
        }
    }

    impl p::Credentials for Told {
        fn app(&mut self) -> Got<AppFacts> {
            self.0.clone()
        }
        fn is_group(&mut self, _: &Login) -> Got<bool> {
            panic!("only the App is asked")
        }
        fn mint(&mut self, _: Scope) -> Got<Minted> {
            panic!("only the App is asked")
        }
        fn signed_in(&mut self, _: &SignInCode, _: &WebLink) -> Got<SignedIn> {
            panic!("only the App is asked")
        }
        fn app_made(&mut self, _: &SetupCode) -> Got<AppMade> {
            panic!("only the App is asked")
        }
    }

    /// The words are served where the App's answer tells it, and not by a
    /// gateway whose answer does not or that gives none yet. No other end is
    /// an answer.
    #[test]
    fn the_app_answer_alone_tells_whether_a_containers_words_are_served() {
        let own = "acme/web";
        let old = p::read_app(p::APP_ANSWER.as_bytes(), own);
        let new = p::APP_ANSWER.replacen(
            '{',
            r#"{"adapter":{"release":"v2.1.0","operations":"ab12"},"#,
            1,
        );
        let new = p::read_app(new.as_bytes(), own);
        let served = |got| serves_container_words(&mut Told(got));
        assert_eq!(served(old), Ok(false));
        assert_eq!(served(new), Ok(true));
        let not_yet = Outcome::Refused(p::Refusal::Unsupported);
        assert_eq!(served(Err(not_yet)), Ok(false));
        for why in [
            Outcome::Forbidden,
            Outcome::SignedOut,
            Outcome::Unread(p::Unread::Inconsistent),
        ] {
            assert_eq!(served(Err(why.clone())), Err(why));
        }
    }

    #[test]
    fn the_ends_and_the_readings_are_one_shape() {
        let mut account = Account::new(Realm::CodeHost, Login::new("tehas-bot"), AccountKind::Bot);
        account.id = Some(AccountId::new("12"));
        let mut facts = AppFacts::new(
            account,
            vec![("issues".to_string(), "write".to_string())],
            vec![Login::new("alice")],
        );
        facts.here = true;
        let back = of_app(&end_app(&facts)).unwrap();
        assert_eq!(back.account.login.as_str(), "tehas-bot");
        assert_eq!(back.account.kind, AccountKind::Bot);
        assert_eq!(
            back.grants,
            vec![("issues".to_string(), "write".to_string())]
        );
        assert_eq!(back.on.len(), 1);
        assert!(back.here);
        assert!(!back.container_words);
        facts.container_words = true;
        let told = end_app(&facts);
        assert!(of_app(&told).unwrap().container_words);
        // The end of a host that does not name the member.
        let Item::Map(mut members) = told else {
            panic!("the facts are a map");
        };
        members.retain(|(name, _)| name != "container-words");
        assert!(!of_app(&Item::Map(members)).unwrap().container_words);
        // What the upstream knows is told on the one end made for it.
        facts.knows = Some(p::Knows::new("v2.1.0".into(), "ab12".into()));
        assert_eq!(of_app(&end_app(&facts)).unwrap().knows, None);
        assert_eq!(of_app(&end_app_whole(&facts)).unwrap().knows, facts.knows);

        let minted = Minted::new(
            a_token(),
            Scope::Files,
            ProjectName::new("acme/widgets"),
            ProjectId::new("7"),
        );
        let back = of_mint(&end_mint(&minted).unwrap()).unwrap();
        assert_eq!(back.token.secret.expose(), "s3cret");
        assert_eq!(back.token.until.secs(), 1_800_000_000);
        assert_eq!(back.scope, Scope::Files);
        assert_eq!(back.project.as_str(), "acme/widgets");

        let account = Account::new(Realm::CodeHost, Login::new("carol"), AccountKind::Person);
        let signed = SignedIn::new(account, a_token());
        let back = of_signed_in(&end_signed_in(&signed)).unwrap();
        assert_eq!(back.account.login.as_str(), "carol");
        assert_eq!(back.token.secret.expose(), "s3cret");

        let mut made = AppMade::new(
            "tehas".to_string(),
            Login::new("tehas-bot"),
            Secret::new("k3y"),
        );
        made.client = Some(Client::new("cid".to_string(), Secret::new("csec")));
        let back = of_app_made(&end_app_made(&made)).unwrap();
        assert_eq!(back.app, "tehas");
        assert_eq!(back.key.expose(), "k3y");
        assert_eq!(back.client.as_ref().unwrap().secret.expose(), "csec");
        made.client = None;
        assert!(of_app_made(&end_app_made(&made)).unwrap().client.is_none());
    }

    #[test]
    fn a_holder_answer_rounds_and_a_refusal_reads_as_one() {
        let back = of_app_answer(&app_answer(&a_token())).unwrap();
        assert_eq!(back.secret.expose(), "s3cret");
        assert_eq!(back.until.secs(), 1_800_000_000);
        let client = Client::new("cid".to_string(), Secret::new("csec"));
        let back = of_client_answer(&client_answer(&client)).unwrap();
        assert_eq!(back.id, "cid");
        assert_eq!(back.secret.expose(), "csec");
        assert!(is_refused(&refused()));
        assert!(!is_refused(&Body::map(vec![(
            "why".to_string(),
            Item::Text("app".to_string())
        )])));
    }
}
