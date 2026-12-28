//! How millwright reaches the code host: through tehas's ports, one
//! `port_site::pass::blocking(site, MILLWRIGHT, |h| ..)` per pass of
//! reads or writes, over the `Site` its caller gives (I4 slice 14). One
//! site serves one verb: the batch run reads and writes as the App's agent
//! ([`BATCH`]), the skill's verbs as the operator ([`OPERATOR`], on
//! [`Operator`]'s sites). No raw GitHub call, status or
//! header is read here.
//!
//! What each handle met is kept in [`Said`], each port and outcome once
//! with its calls, which the verb says once at its end.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::file_issue::{NoSite, Places};
use port_site::callers::{FILE_ISSUE, MILLWRIGHT};
use port_site::pass::{Handles, blocking};
use port_site::sites::Sites;
use tehas_ports::{
    ALL_MAX, Account, AccountKind, Actor, BoardAsk, Caller, Depth, Got, Login, Outcome, PortName,
    Report, Reports, Scope, Site, Window,
};

/// Who the batch run reads and writes as: the App's agent, narrowed as its
/// token always was.
pub const BATCH: Actor = Actor::Ours(Scope::Agent);

/// Who the skill's verbs read as: the operator, the person's own account.
pub const OPERATOR: Actor = Actor::Operator;

/// The retired setting that once pointed the skill's verbs at a test's
/// stand-in for the code host. The sites come from the rows file now; the
/// name stands until the sweep leaves it out with its unit.
pub const API_SETTING: &str = "MW_GITHUB_API";

/// The rows file the hidden `--adapter-rows` gave at the start, when a
/// test's host named one: the sites then open over that file
/// and the folder it stands in, the seam's own naming giving every other
/// path.
static ADAPTER_ROWS: OnceLock<Option<PathBuf>> = OnceLock::new();

/// What `main` calls before any verb: the rows file the hidden
/// `--adapter-rows` named, if it named one.
pub fn set_adapter_rows(rows: Option<PathBuf>) {
    let _ = ADAPTER_ROWS.set(rows);
}

/// The skill's sites: the host's rows file, or the file a test's host
/// named with the hidden argument.
fn sites() -> Result<Sites, String> {
    match ADAPTER_ROWS.get().and_then(|given| given.as_ref()) {
        Some(rows) => {
            let folder = rows
                .parent()
                .map_or_else(|| PathBuf::from("."), PathBuf::from);
            Sites::at(rows, folder)
        }
        None => Sites::open(),
    }
}

/// The skill's sites: the row's site of each repository, as the rows file
/// gives it (DS2, 3.4). The file is read when a verb first reaches the
/// code host, so a verb that stops before never opens it; its plain words
/// say why when it does not read.
#[derive(Default)]
pub struct Operator {
    made: OnceLock<Result<Sites, String>>,
}

impl Operator {
    /// The row's site of `repo` (`owner/name`). Err, in plain words: the
    /// rows file does not read, or no row names the repository.
    pub fn site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        self.made
            .get_or_init(sites)
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|sites| sites.site(repo))
    }
}

impl Places for Operator {
    fn site(&self, repo: &str) -> Result<Arc<dyn Site>, NoSite> {
        Operator::site(self, repo).map_err(NoSite)
    }

    fn caller(&self) -> Caller {
        FILE_ISSUE
    }
}

/// A runtime of one thread for a verb's passes.
pub fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("no runtime to read the adapter on: {e}"))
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
    (got, taken(PortName::Identity, &mut *who))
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

/// What `handle` met since the last take, for a pass to hand on. A take
/// that fails is itself said, as one report of `port`, the way the port's
/// own joined reads say it: the pass's answer stands beside it as it came,
/// so a write that landed is never told as one that did not.
pub fn taken<R: Reports + ?Sized>(port: PortName, handle: &mut R) -> Vec<Report> {
    handle.take_reports().unwrap_or_else(|o| {
        let mut said = Report::new(port, o);
        said.calls = 1;
        vec![said]
    })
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
    let (got, reports) = blocking(site, MILLWRIGHT, move |h| Ok(pass(h))).await?;
    said.add(reports);
    got
}

/// The live hold on issue `issue` of `repo`, read whole as the operator:
/// what `held` prints and `reserved` and the sweep ask. What the read met
/// is said once on stderr; a read that failed is an error, never no hold.
/// Whose hold counts is judged by the factory's settings in `dir`
/// (`hold::allowed`), as the workshop judges it.
pub fn read_hold(
    repo: &str,
    issue: u64,
    dir: Option<&Path>,
) -> Result<Option<queue::ticket::Hold>, String> {
    let allowed = crate::hold::allowed(dir, repo);
    let key = std::num::NonZeroU64::new(issue)
        .map(tehas_ports::TicketKey::Number)
        .ok_or_else(|| format!("#{issue} is no issue number"))?;
    let rt = runtime()?;
    rt.block_on(async {
        let site = Operator::default().site(repo)?;
        let said = Said::default();
        let item = pass(&site, &said, move |h| {
            let mut board = match h.board(&OPERATOR) {
                Ok(b) => b,
                Err(o) => return (Err(o), Vec::new()),
            };
            let mut got = board.work_item(&key, &whole());
            if let (Ok(item), Some(list)) = (&mut got, &allowed)
                && let Ok(mut who) = h.identity(&OPERATOR)
            {
                let strangers = crate::hold::strangers(item, list, &mut *who);
                queue::ticket::settle(item, &strangers);
            }
            (got, taken(PortName::Board, &mut *board))
        })
        .await;
        say(repo, &said);
        let item = item.map_err(|o| failed(&format!("{repo}#{issue}"), &o))?;
        Ok(crate::hold::live(&item))
    })
}
