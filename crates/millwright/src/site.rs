//! How millwright reaches GitHub: through tehas's ports, one
//! `github_client::ports::blocking(site, MILLWRIGHT, |h| ..)` per pass of
//! reads or writes, over the `Site` its caller gives (I4 slice 14). One
//! site serves one verb: the batch run reads and writes as the App's agent
//! ([`BATCH`]), the skill's verbs as the operator's `gh` login
//! ([`OPERATOR`]). No raw GitHub call, status or header is read here.
//!
//! What each handle met is kept in [`Said`], each port and outcome once
//! with its calls, which the verb says once at its end.

use std::cell::RefCell;
use std::sync::Arc;

use github_client::ports::{self, Handles, MILLWRIGHT};
use tehas_ports::{
    ALL_MAX, Actor, BoardAsk, Depth, Got, Outcome, PortName, Report, Scope, Site, Window,
};

/// Who the batch run reads and writes as: the App's agent, narrowed as its
/// token always was.
pub const BATCH: Actor = Actor::Ours(Scope::Agent);

/// Who the skill's verbs read as: the login `gh` has on the machine.
pub const OPERATOR: Actor = Actor::Operator;

/// The skill's site of `repo`: the operator's `gh` login, asked of `gh`
/// once, on the API root `MW_GITHUB_API` names when it is set, as
/// `file-issue`'s (slice 12). A root the setting names and the verbs do not
/// take, or no login, stops the verb before anything is read.
fn operator(repo: &str) -> Result<Arc<dyn Site>, String> {
    let (token, api) = crate::github::Gh::ambient().operator()?;
    let token = tehas_ports::Secret::new(token.trim());
    ports::operator_site("industry-millwright", repo, token, Some(&api))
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
        let site = operator(repo)?;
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
