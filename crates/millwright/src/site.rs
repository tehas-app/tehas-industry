//! How millwright reaches GitHub: through tehas's ports, one
//! `github_client::ports::blocking(site, MILLWRIGHT, |h| ..)` per pass of
//! reads or writes, over the `Site` its caller gives (I4 slice 14). One
//! site serves one verb: the batch run reads and writes as the App's agent
//! ([`BATCH`]), the skill's verbs as the operator's `gh` login
//! ([`OPERATOR`], on [`Operator`]'s sites). No raw GitHub call, status or
//! header is read here.
//!
//! What each handle met is kept in [`Said`], each port and outcome once
//! with its calls, which the verb says once at its end.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use github_client::ports::{self, GhLogin, Handles, MILLWRIGHT};
use tehas_ports::{
    ALL_MAX, Account, AccountKind, Actor, BoardAsk, Caller, Depth, Got, Login, Outcome, PortName,
    Report, Scope, Site, Window,
};

/// Who the batch run reads and writes as: the App's agent, narrowed as its
/// token always was.
pub const BATCH: Actor = Actor::Ours(Scope::Agent);

/// Who the skill's verbs read as: the login `gh` has on the machine.
pub const OPERATOR: Actor = Actor::Operator;

/// The setting that points the skill's verbs at another API root: a
/// test's stand-in for GitHub. Only `https://` or plain HTTP to this
/// machine is taken (`ports::api_root`).
pub const API_SETTING: &str = "MW_GITHUB_API";

/// The skill's sites: each repository's as the operator's own `gh` login,
/// asked of `gh` once, when a verb first reaches GitHub, on the API root
/// [`API_SETTING`] names when it is set (slice 12's, for every verb since
/// slice 16). One site per repository for the verb's life. A root the
/// setting names and the verbs do not take, or no login, stops the verb
/// before anything is read.
pub struct Operator {
    login: GhLogin,
    api: Option<String>,
    sites: Mutex<HashMap<String, Arc<dyn Site>>>,
}

impl Default for Operator {
    fn default() -> Self {
        Operator::new(GhLogin::new(), std::env::var(API_SETTING).ok())
    }
}

impl Operator {
    /// The sites of `login`, on `api` when given.
    pub fn new(login: GhLogin, api: Option<String>) -> Operator {
        Operator {
            login,
            api,
            sites: Mutex::new(HashMap::new()),
        }
    }

    /// The operator's site of `repo` (`owner/name`).
    pub fn site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        let mut sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(site) = sites.get(repo) {
            return Ok(Arc::clone(site));
        }
        let site = self
            .login
            .site("industry-millwright", repo, self.api.as_deref())?;
        sites.insert(repo.to_owned(), Arc::clone(&site));
        Ok(site)
    }
}

impl crate::file_issue::Places for Operator {
    fn site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        Operator::site(self, repo)
    }

    fn actor(&self) -> Actor {
        OPERATOR
    }

    fn caller(&self) -> Caller {
        ports::FILE_ISSUE
    }
}

/// A runtime of one thread for a verb's passes.
pub fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("no runtime to read GitHub on: {e}"))
}

/// Says what a verb's handles met, once, on stderr, each line after
/// `who`.
pub fn say(who: &str, said: &Said) {
    for line in said.lines() {
        eprintln!("industry-millwright: {who}: {line}");
    }
}

/// A factory's account, by the login its settings give: an App's bot
/// account (`<slug>[bot]`) or a person's, with its id. The login is asked
/// as given, never folded to its bare slug first: an App's slug may also
/// be an organisation's or a person's login, which is no bot. Its pull requests
/// are told by that id and kind, never by the login (the strict rule of
/// slice 14). An account of another kind, or one with no id, is none: the
/// verb stops rather than read anyone's pull requests as the factory's.
pub fn factory_account(h: &Handles, login: &str) -> (Got<Account>, Vec<Report>) {
    let mut who = match h.identity(&OPERATOR) {
        Ok(w) => w,
        Err(o) => return (Err(o), Vec::new()),
    };
    let wanted = if login.to_ascii_lowercase().ends_with("[bot]") {
        AccountKind::Bot
    } else {
        AccountKind::Person
    };
    let got = who.account_by_login(&Login::new(login)).and_then(|a| {
        if a.id.is_some()
            && (a.kind == wanted || (wanted == AccountKind::Bot && a.kind == AccountKind::Ours))
        {
            Ok(a)
        } else {
            Err(Outcome::NotFound)
        }
    });
    (got, who.take_reports())
}

/// Whether `a` is `account`: the same kind of account with the same id.
/// An account with no id is no one's.
pub fn same_account(a: Option<&Account>, account: &Account) -> bool {
    let kind = |k: AccountKind| match k {
        AccountKind::Ours => AccountKind::Bot,
        other => other,
    };
    a.is_some_and(|a| a.id.is_some() && a.id == account.id && kind(a.kind) == kind(account.kind))
}

/// What a pass's handles met, each kind of outcome once with its calls.
#[derive(Debug, Default)]
pub struct Said(RefCell<Vec<Report>>);

impl Said {
    /// Adds one handle's reports, merged with those of the same port and
    /// outcome.
    pub fn add(&self, reports: Vec<Report>) {
        let mut all = self.0.borrow_mut();
        for r in reports {
            match all
                .iter_mut()
                .find(|a| a.port == r.port && a.outcome == r.outcome)
            {
                Some(a) => a.calls += r.calls,
                None => all.push(r),
            }
        }
    }

    /// What was met since the last take, one line each.
    pub fn lines(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.borrow_mut())
            .iter()
            .map(|r| format!("{}: {} ({} calls)", port(r.port), r.outcome.line(), r.calls))
            .collect()
    }
}

/// A port as the lines name it.
fn port(p: PortName) -> &'static str {
    match p {
        PortName::Tickets => "the tickets",
        PortName::Blueprints => "the blueprints",
        PortName::CodeHost => "the code host",
        PortName::Board => "the board",
        PortName::Identity => "the identity",
        _ => "a port",
    }
}

/// A read or write that failed, as the run's line says it: what was asked
/// and the outcome in industry's words, never GitHub's.
pub fn failed(what: &str, o: &Outcome) -> String {
    format!("{what}: {}", o.line())
}

/// How a parked issue is read: every note and every event, whole, or
/// `Unread(Cut)` past `ALL_MAX`. An approval is never missed for a window.
pub fn whole() -> BoardAsk {
    let mut ask = BoardAsk::new(Depth::All);
    ask.history = Some(Window::Whole(ALL_MAX));
    ask
}

/// One pass of `site` for millwright: `pass` gets the pass's handles and
/// gives its answer and the reports of each handle it made, which `said`
/// keeps, failed or not.
pub async fn pass<T: Send + 'static>(
    site: &Arc<dyn Site>,
    said: &Said,
    pass: impl FnOnce(&Handles) -> (Got<T>, Vec<Report>) + Send + 'static,
) -> Got<T> {
    let (got, reports) = ports::blocking(site, MILLWRIGHT, move |h| Ok(pass(h))).await?;
    said.add(reports);
    got
}

/// The live hold on issue `issue` of `repo`, read whole as the operator:
/// what `held` prints and `reserved` and the sweep ask. What the read met
/// is said once on stderr; a read that failed is an error, never no hold.
pub fn read_hold(repo: &str, issue: u64) -> Result<Option<queue::ticket::Hold>, String> {
    let key = std::num::NonZeroU64::new(issue)
        .map(tehas_ports::TicketKey::Number)
        .ok_or_else(|| format!("#{issue} is no issue number"))?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("no runtime to read GitHub on: {e}"))?;
    rt.block_on(async {
        let site = Operator::default().site(repo)?;
        let said = Said::default();
        let item = pass(&site, &said, move |h| {
            let mut board = match h.board(&OPERATOR) {
                Ok(b) => b,
                Err(o) => return (Err(o), Vec::new()),
            };
            let got = board.work_item(&key, &whole());
            (got, board.take_reports())
        })
        .await;
        for line in said.lines() {
            eprintln!("industry-millwright: {repo}: {line}");
        }
        let item = item.map_err(|o| failed(&format!("{repo}#{issue}"), &o))?;
        Ok(crate::hold::live(&item))
    })
}
