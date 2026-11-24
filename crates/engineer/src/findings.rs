//! Cycle findings (spec `docs/specs/2026-10-17-industry.md`, "Planning,
//! improvement, review and the assignee"): the job that took over the
//! factory's improvement loop. Per factory, the cycles that parked or failed
//! since a cursor, read through the factory API (the session list, each
//! session and its masked log, never the factory's files), are put to the
//! engineer's model, which proposes findings. Those not already tracked are
//! filed in the millwright's backlog through its one filing route,
//! [`millwright::file_issue`], labelled `tehas:improvement` and never
//! `tehas:ready`, as [`crate::ACTOR`] on the backlog's site.
//!
//! The name is "cycle findings", not "improve": that word belongs to the
//! millwright's review of its own skill (`MW_IMPROVE_HOURS`).
//!
//! [`decide`] is pure, with its own tests (AGENTS.md rule 4). [`pass`] reads
//! the factory through a trait and GitHub through tehas's ports, so its
//! tests use fakes and tehas's fake site. How many findings the backlog
//! holds open is `Tickets::list` of the open tickets carrying tehas's
//! improvement mark; the search (`Tickets::search` of the backlog and of
//! each component's repository, each on its own site), the filing
//! (`ensure_mark` and `file`) and the comment (`note`) are the millwright's
//! route, all as [`crate::ACTOR`] (I4, slice 12).
//!
//! Every tehas industry manages (from `factory_api::LOWEST`) has no
//! improvement loop of its own (tehas#1927), so a pass runs on every factory
//! with somewhere to file (tehas-industry#1016).

use std::future::Future;
use std::num::NonZeroU32;
use std::sync::Arc;

use chrono::DateTime;
use factory_api::mcp::Session;
use millwright::file_issue::{self, Finding, Places, Unsearched};
use model_client::Prompt;
use serde::Deserialize;
use serde_json::{Value, json};
use tehas_ports::{
    Actor, At, Bound, Caller, Filter, Mark, Outcome, Report, Site, State, Unread, Within,
};

use crate::decide::utc_day;
use crate::record::{self, cut};
use crate::score::ask_twice;
use crate::scoring::CycleApi;
use crate::store::Store;
use crate::{Said, on_tickets};

/// The most findings filed in one pass, as the factory's loop did.
pub const CAP: usize = 3;
/// The most open findings a backlog holds before a pass files more, as the
/// factory's own loop held them before tehas 1.0 removed it.
pub const OPEN_MAX: usize = 10;
/// [`OPEN_MAX`] as the bound of the list that counts them: a longer list
/// is `Unread(Cut)`, a full backlog.
const OPEN_BOUND: NonZeroU32 = NonZeroU32::new(OPEN_MAX as u32).unwrap();
/// The most findings the model may propose in one pass.
pub const PROPOSALS_MAX: usize = 6;
/// The most stopped cycles read in one pass; the rest wait for the next.
pub const READ_MAX: usize = 12;
/// How far back the first pass of a factory reads.
pub const FIRST_READ: i64 = 86_400;
/// How much of a cycle's masked console the model reads.
pub const LOG_BYTES: usize = 6 * 1024;
/// The longest title and body a finding may have, in characters.
pub const TITLE_MAX: usize = 120;
pub const BODY_MAX: usize = 4000;
/// The outcomes of a cycle that stopped without a pull request to merge.
pub const STOPPED: [&str; 2] = ["parked", "failed"];

/// A cycle that parked or failed, as `factory_sessions` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    pub id: String,
    pub issue: u64,
    /// When it ended, in seconds since the epoch.
    pub ended: i64,
    pub outcome: String,
    pub failure_kind: Option<String>,
    pub cause: Option<String>,
    pub park_reason: Option<String>,
}

impl Stopped {
    /// One session of a `factory_sessions` answer, when it is a work run that
    /// parked or failed and says when it ended.
    pub fn from_session(s: &Session) -> Option<Stopped> {
        let word = |w: Option<&str>| w.filter(|v| !v.is_empty()).map(str::to_owned);
        if !s.is_work() {
            return None;
        }
        let outcome = word(s.outcome()).filter(|o| STOPPED.contains(&o.as_str()))?;
        let ended = DateTime::parse_from_rfc3339(s.ended.as_deref()?)
            .ok()?
            .timestamp();
        Some(Stopped {
            id: word(s.id.as_deref())?,
            issue: s.issue?,
            ended,
            outcome,
            failure_kind: word(s.failure_kind.as_deref()),
            cause: word(s.failure_cause.as_deref()),
            park_reason: word(s.park_reason.as_deref()),
        })
    }
}

/// One finding the model proposes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Proposal {
    pub title: String,
    pub body: String,
    pub component: String,
    pub severity: String,
    /// The words to search the backlog and the components for, to find the
    /// same finding filed before.
    pub search: String,
}

/// One issue a search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub repo: String,
    pub number: u64,
    pub open: bool,
    pub title: String,
}

/// What comes of one proposal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Filed in the backlog; `cross_project` when its text names another
    /// repository of the stack.
    File {
        proposal: usize,
        cross_project: bool,
    },
    /// The same finding is open in the backlog: it is seen again, said there.
    Comment {
        proposal: usize,
        issue: u64,
    },
    Drop {
        proposal: usize,
        why: String,
    },
}

/// A title as compared: lower case, words only.
fn plain(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `text` names the repository `repo` (`owner/name`) whole, in any
/// case: `acme/tehas` is named in "see acme/tehas#4" and in a link to it,
/// but not in "acme/tehas-industry" or "acme/tehas.io". Pure.
pub fn names_repo(text: &str, repo: &str) -> bool {
    // A character that may go on a repository's name, so a match next to
    // one is part of a longer name.
    fn slug(c: char) -> bool {
        c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')
    }
    let (text, repo) = (text.to_ascii_lowercase(), repo.to_ascii_lowercase());
    if repo.is_empty() {
        return false;
    }
    text.match_indices(&repo).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let mut after = text[at + repo.len()..].chars();
        let starts = !before.is_some_and(slug);
        let ends = match after.next() {
            None => true,
            // A full stop that ends a sentence, not one inside a name.
            Some('.') => !after.next().is_some_and(slug),
            Some(c) => !slug(c),
        };
        starts && ends
    })
}

/// What comes of each proposal, in order. `hits[i]` are the issues the
/// search for proposal `i` found, open and closed, or None when the search
/// failed: such a proposal is dropped, since it may be filed already.
/// `backlog` is where
/// findings are filed; `components` the names a finding may be about;
/// `stack` the repositories of the stack other than the factory's own.
/// At most `cap` are filed. Pure.
pub fn decide(
    proposals: &[Proposal],
    hits: &[Option<Vec<Hit>>],
    backlog: &str,
    components: &[String],
    stack: &[String],
    cap: usize,
) -> Vec<Action> {
    let mut out = Vec::new();
    let mut filed = 0;
    let mut seen: Vec<String> = Vec::new();
    for (i, p) in proposals.iter().enumerate() {
        let title = plain(&p.title);
        let drop = |why: String| Action::Drop { proposal: i, why };
        if title.is_empty() || p.body.trim().is_empty() {
            out.push(drop("no title or no body".to_owned()));
            continue;
        }
        if seen.contains(&title) {
            out.push(drop("proposed twice in this pass".to_owned()));
            continue;
        }
        seen.push(title.clone());
        if !components.contains(&p.component) {
            out.push(drop(format!("not a component: {}", p.component)));
            continue;
        }
        let Some(Some(found)) = hits.get(i) else {
            out.push(drop("the search for it failed".to_owned()));
            continue;
        };
        let same = found.iter().find(|h| plain(&h.title) == title);
        match same {
            Some(h) if h.open && h.repo == backlog => {
                out.push(Action::Comment {
                    proposal: i,
                    issue: h.number,
                });
                continue;
            }
            Some(h) if h.open => {
                out.push(drop(format!("already open as {}#{}", h.repo, h.number)));
                continue;
            }
            Some(h) => {
                out.push(drop(format!("already closed as {}#{}", h.repo, h.number)));
                continue;
            }
            None => {}
        }
        if filed >= cap {
            out.push(drop(format!("past the cap of {cap} a pass")));
            continue;
        }
        filed += 1;
        let text = format!("{}\n{}", p.title, p.body);
        let cross_project = stack.iter().any(|r| names_repo(&text, r));
        out.push(Action::File {
            proposal: i,
            cross_project,
        });
    }
    out
}

/// One stopped cycle as the model reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub stopped: Stopped,
    /// The end of its masked console, when the session still has one.
    pub log: Option<String>,
}

/// What the model is asked of a factory's stopped cycles.
pub fn prompt(factory: &str, reads: &[Read], components: &[String]) -> String {
    let cycles = reads
        .iter()
        .map(|r| {
            let s = &r.stopped;
            let mut lines = vec![format!(
                "## Session {} (issue #{}): {}",
                s.id, s.issue, s.outcome
            )];
            for (k, v) in [
                ("failure kind", &s.failure_kind),
                ("cause", &s.cause),
                ("park reason", &s.park_reason),
            ] {
                if let Some(v) = v {
                    lines.push(format!("{k}: {}", cut(v, 400)));
                }
            }
            if let Some(log) = &r.log {
                lines.push(format!("The end of its console, masked:\n{log}"));
            }
            lines.join("\n")
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    format!(
        "You read the cycles of the software factory {factory} that parked or failed, and \
         propose findings: problems of the factory, its tools or the components it builds on \
         that made a cycle stop, which a person could fix so the next cycle finishes.\n\n\
         Propose only what the records show, at most {PROPOSALS_MAX}, none when nothing is \
         clear. One stop of one issue is rarely a finding; a cause that repeats is. Never \
         quote a secret, a token or a key.\n\n# The cycles\n\n{cycles}\n\n# Answer\n\n\
         Answer with one JSON object and nothing else: {{\"findings\": a list, each \
         {{\"title\": at most {TITLE_MAX} characters, \"body\": what the cycles show and \
         which sessions, at most {BODY_MAX} characters, \"component\": one of {components}, \
         \"severity\": one of critical, high, medium, low, \"search\": three to six words \
         to find the same finding filed before}}}}.",
        components = components.join(", "),
    )
}

/// The schema the model's answer is held to.
pub fn schema(components: &[String]) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["findings"],
        "properties": {
            "findings": {
                "type": "array",
                "maxItems": PROPOSALS_MAX,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["title", "body", "component", "severity", "search"],
                    "properties": {
                        "title": {"type": "string", "maxLength": TITLE_MAX},
                        "body": {"type": "string", "maxLength": BODY_MAX},
                        "component": {"type": "string", "enum": components},
                        "severity": {"type": "string", "enum": file_issue::SEVERITIES},
                        "search": {"type": "string"},
                    },
                },
            },
        },
    })
}

/// The model's answer, or why it does not read.
pub fn parse(answer: &str) -> Result<Vec<Proposal>, String> {
    #[derive(Deserialize)]
    struct Answer {
        findings: Vec<Proposal>,
    }
    let a: Answer = serde_json::from_str(answer.trim()).map_err(|_| "not the shape asked for")?;
    if a.findings.len() > PROPOSALS_MAX {
        return Err(format!("more than {PROPOSALS_MAX} findings"));
    }
    Ok(a.findings)
}

/// What a pass reads of one factory beside a cycle's session and log.
pub trait FactoryReads: CycleApi {
    /// Its work runs that parked or failed and ended after `since`, newest
    /// first.
    fn stopped_since(&self, since: i64) -> impl Future<Output = Result<Vec<Stopped>, String>>;
}

/// Where one factory's findings go: the millwright's backlog and the
/// components, as its `millwright.env` names them.
pub struct Target<'a, A> {
    pub name: &'a str,
    /// The factory's own repository, left out of the stack a finding is
    /// cross-project about.
    pub repo: &'a str,
    /// None when `MW_BACKLOG` or `MW_COMPONENTS` is not set, or does not
    /// read: then no pass runs, and this says why.
    pub filing: Result<file_issue::Settings, String>,
    /// The site of the backlog's project, where the open findings are
    /// counted, searched and filed; None when there is nowhere to file.
    pub backlog: Option<Arc<dyn Site>>,
    /// The site of each component's repository, by its `owner/name`, where
    /// a finding is searched for before it is filed.
    pub components: Vec<(String, Arc<dyn Site>)>,
    pub api: &'a A,
}

/// The filing route's places: the backlog's site and each component's, as
/// [`crate::ACTOR`], what each handle met kept in the pass's [`Said`].
struct Filing<'a> {
    backlog: (&'a str, &'a Arc<dyn Site>),
    components: &'a [(String, Arc<dyn Site>)],
    said: &'a Said,
    /// The pass's time, when a filing's attempt starts.
    now: i64,
}

impl Places for Filing<'_> {
    fn site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        if repo == self.backlog.0 {
            return Ok(Arc::clone(self.backlog.1));
        }
        self.components
            .iter()
            .find(|(r, _)| r == repo)
            .map(|(_, site)| Arc::clone(site))
            .ok_or_else(|| format!("{repo}: no site"))
    }

    fn actor(&self) -> Actor {
        crate::ACTOR
    }

    fn caller(&self) -> Caller {
        github_client::ports::ENGINEER
    }

    fn said(&self, reports: Vec<Report>) {
        self.said.add(reports);
    }

    fn now(&self) -> At {
        At::new(self.now)
    }
}

/// What one factory's pass did, as the store keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub read: usize,
    pub filed: usize,
    pub commented: usize,
    pub dropped: usize,
    /// Why no pass ran, when none did, or why its proposals were held.
    pub held: Option<String>,
    /// What failed in the filing, one line each. The cursor still moves:
    /// the cycles were read. When a component's repository could not be
    /// searched, every proposal is one, `not searched: <title>: held`,
    /// with `held` naming the repository, and the cursor stays.
    pub failed: Vec<String>,
}

/// One factory's pass at `now`. A factory that has nowhere to file, or whose
/// backlog already holds [`OPEN_MAX`] open
/// findings, is recorded held with why and read no further. The cursor
/// moves in the same transaction as the record. A model that answers off
/// the shape twice moves it too, so the same cycles are not paid for on
/// every pass. An error is the store, the factory's reads, GitHub or a
/// model that does not answer, which leave the cursor where it was. What
/// the backlog's site met goes to `said`.
pub async fn pass<A: FactoryReads>(
    store: &mut Store,
    target: &Target<'_, A>,
    model: &impl Prompt,
    limit: u64,
    now: i64,
    said: &Said,
) -> Result<Done, String> {
    let name = target.name;
    let held = |why: String| Done {
        held: Some(why),
        ..Done::default()
    };
    let filing = match &target.filing {
        Ok(f) => f,
        Err(e) => {
            let d = held(format!("nowhere to file: {e}"));
            store.record_findings(name, &d, None, now)?;
            return Ok(d);
        }
    };
    if store.spent(utc_day(now))? >= limit {
        let d = held("the day's token limit is spent".to_owned());
        store.record_findings(name, &d, None, now)?;
        return Ok(d);
    }
    let since = store.findings_cursor(name)?.unwrap_or(now - FIRST_READ);
    let mut stopped = target.api.stopped_since(since).await?;
    stopped.retain(|s| s.ended > since);
    // Oldest first, so a pass that reads only part moves the cursor to the
    // last one it read and the next pass goes on from there.
    stopped.sort_by_key(|s| (s.ended, s.id.clone()));
    stopped.truncate(READ_MAX);
    let Some(cursor) = stopped.last().map(|s| s.ended) else {
        let d = Done::default();
        store.record_findings(name, &d, None, now)?;
        return Ok(d);
    };
    let backlog = target
        .backlog
        .as_ref()
        .ok_or_else(|| format!("{name}: no site for {}", filing.backlog))?;
    let open = match open_findings(backlog, said).await {
        Ok(open) => Some(open),
        Err(Outcome::Unread(Unread::Cut)) => None,
        Err(e) => {
            return Err(format!(
                "{}: the open findings: {}",
                filing.backlog,
                e.line()
            ));
        }
    };
    let label = queue::ticket::industry::IMPROVEMENT;
    let open = match open {
        Some(n) if n < OPEN_MAX => n,
        full => {
            let why = match full {
                Some(n) => format!("holds {n} open {label}, the most at once"),
                None => format!("holds more than {OPEN_MAX} open {label}, past the most at once"),
            };
            let d = held(format!("{} {why}", filing.backlog));
            store.record_findings(name, &d, None, now)?;
            return Ok(d);
        }
    };
    let gh = Filing {
        backlog: (&filing.backlog, backlog),
        components: &target.components,
        said,
        now,
    };
    let mut reads = Vec::new();
    for s in stopped {
        let log = match target.api.session(&s.id).await {
            Ok(session) if session.has_log(record::LOG) => target
                .api
                .log_tail(&s.id, record::LOG, LOG_BYTES)
                .await
                .ok()
                .map(|t| cut(&t, LOG_BYTES)),
            _ => None,
        };
        reads.push(Read { stopped: s, log });
    }
    let components: Vec<String> = filing.components.iter().map(|(n, _)| n.clone()).collect();
    let mut tokens = 0;
    let answer = ask_twice(
        model,
        &prompt(name, &reads, &components),
        &schema(&components),
        &mut tokens,
        parse,
    )
    .await;
    store.spend(utc_day(now), tokens)?;
    let mut done = Done {
        read: reads.len(),
        ..Done::default()
    };
    let Some(proposals) = answer? else {
        done.failed
            .push("the model answered off the shape twice: these cycles are passed over".into());
        store.record_findings(name, &done, Some(cursor), now)?;
        return Ok(done);
    };
    let mut hits = Vec::new();
    let mut unreached: Vec<(String, String)> = Vec::new();
    for p in &proposals {
        // One repository the App cannot reach holds the whole pass: no
        // search after it is of use.
        if !unreached.is_empty() {
            break;
        }
        hits.push(
            match search(&gh, filing, &p.search, &p.title, &mut unreached).await {
                Ok(h) => Some(h),
                Err(e) => {
                    done.failed.push(format!("search: {e}"));
                    None
                }
            },
        );
    }
    // A component's repository the App cannot reach holds every proposal
    // of the pass, whatever its component: a finding held only there
    // would not be seen, so none is filed or commented on as if it had
    // no hit. Said once, each proposal reported not searched, and the
    // cursor kept, so the cycles are read again once it answers.
    if !unreached.is_empty() {
        let said: Vec<String> = unreached
            .iter()
            .map(|(repo, why)| {
                let names: Vec<&str> = filing
                    .components
                    .iter()
                    .filter(|(_, r)| r.as_deref() == Some(repo.as_str()))
                    .map(|(n, _)| n.as_str())
                    .collect();
                format!("component {} ({repo}): {why}", names.join(" "))
            })
            .collect();
        done.held = Some(format!(
            "not searched this pass, every proposal held, this pass will be asked again: {}",
            said.join("; ")
        ));
        done.failed = proposals
            .iter()
            .map(|p| format!("not searched: {}: held", p.title))
            .collect();
        store.record_findings(name, &done, None, now)?;
        return Ok(done);
    }
    let stack: Vec<String> = filing
        .components
        .iter()
        .filter_map(|(_, r)| r.clone())
        .filter(|r| !r.eq_ignore_ascii_case(target.repo))
        .collect();
    let cap = CAP.min(OPEN_MAX - open);
    for action in decide(&proposals, &hits, &filing.backlog, &components, &stack, cap) {
        match action {
            Action::Drop { .. } => done.dropped += 1,
            Action::Comment { proposal, issue } => {
                let p = &proposals[proposal];
                let body = format!(
                    "Seen again by the cycle findings of {name}:\n\n{}",
                    cut(&p.body, BODY_MAX)
                );
                match file_issue::comment(filing, &gh, issue, &body).await {
                    Ok(_) => done.commented += 1,
                    Err(stop) => done
                        .failed
                        .push(format!("comment on #{issue}: {}", stop.why)),
                }
            }
            Action::File {
                proposal,
                cross_project,
            } => {
                let p = &proposals[proposal];
                let mut marks = vec![queue::ticket::industry::IMPROVEMENT];
                if cross_project {
                    marks.push(queue::ticket::industry::CROSS_PROJECT);
                }
                let finding = Finding {
                    component: p.component.clone(),
                    severity: p.severity.clone(),
                    title: cut(&p.title, TITLE_MAX),
                    text: cut(&p.body, BODY_MAX),
                    security: false,
                    marks,
                };
                match file_issue::file(filing, &gh, &finding).await {
                    Ok(_) => done.filed += 1,
                    Err(stop) => done.failed.push(format!("file: {}", stop.why)),
                }
            }
        }
    }
    store.record_findings(name, &done, Some(cursor), now)?;
    Ok(done)
}

/// How many open findings the backlog's site holds: its open tickets that
/// carry tehas's improvement mark, its proposal state. More than
/// [`OPEN_MAX`] is `Unread(Cut)`.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
async fn open_findings(backlog: &Arc<dyn Site>, said: &Said) -> tehas_ports::Got<usize> {
    let mut open = Filter::default();
    open.open = Some(true);
    open.carrying = vec![Mark::State(State::Proposal)];
    on_tickets(backlog, said, move |t| {
        t.list(&open, Bound::from(OPEN_BOUND))
    })
    .await
    .map(|found| found.items().len())
}

/// The issues the backlog and the components hold for `words`, through the
/// filing route's own search ([`file_issue::search_in`], as
/// [`file_issue::search`] reads, the first [`file_issue::SEARCH_FIRST`]
/// of each): every hit, or the first failure. A component's repository
/// the App cannot reach (no site, `NotFound` or `Forbidden`: not
/// installed there, or not granted it) is kept in `unreached` with why,
/// and neither searched again this pass nor a failure of this search; one
/// already there is skipped.
async fn search(
    gh: &Filing<'_>,
    filing: &file_issue::Settings,
    words: &str,
    title: &str,
    unreached: &mut Vec<(String, String)>,
) -> Result<Vec<Hit>, String> {
    let words = match words.trim() {
        "" => title.trim(),
        w => w,
    };
    let mut out = Vec::new();
    for repo in filing.searched() {
        if unreached.iter().any(|(r, _)| *r == repo) {
            continue;
        }
        let found = file_issue::search_in(
            gh,
            &repo,
            words,
            Within::Everything,
            None,
            file_issue::SEARCH_FIRST,
        )
        .await;
        match found {
            Ok(found) => out.extend(found.into_iter().map(|f| Hit {
                repo: f.repo,
                number: f.number,
                open: f.open,
                title: f.title,
            })),
            Err(u) if repo != filing.backlog && unreachable(&u) => {
                unreached.push((repo, u.line()));
            }
            Err(u) => return Err(format!("{repo}: {}", u.line())),
        }
    }
    Ok(out)
}

/// Whether a search's failure says the App cannot reach the repository at
/// all, rather than that this search failed.
fn unreachable(u: &Unsearched) -> bool {
    matches!(
        u,
        Unsearched::Site(_) | Unsearched::Outcome(Outcome::NotFound | Outcome::Forbidden)
    )
}
