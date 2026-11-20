//! Cycle findings (spec `docs/specs/2026-10-17-industry.md`, "Planning,
//! improvement, review and the assignee"): the job that took over the
//! factory's improvement loop. Per factory, the cycles that parked or failed
//! since a cursor, read through the factory API (the session list, each
//! session and its masked log, never the factory's files), are put to the
//! engineer's model, which proposes findings. Those not already tracked are
//! filed in the millwright's backlog through its one filing route,
//! [`millwright::file_issue`], labelled `tehas:improvement` and never
//! `tehas:ready`.
//!
//! The name is "cycle findings", not "improve": that word belongs to the
//! millwright's review of its own skill (`MW_IMPROVE_HOURS`).
//!
//! [`factory_loop_held`] and [`decide`] are pure, with their own tests
//! (AGENTS.md rule 4). [`pass`] reads and writes through traits, so its tests
//! use fakes.
//!
//! Coexistence: a pass runs only while the factory's own loop is held, which
//! tehas does under a limit that is set, says `plan` off and has not expired.
//! Any doubt skips the factory, so the two never run at once.

use std::fmt;
use std::future::Future;
use std::path::Path;

use chrono::{DateTime, Utc};
use factory_api::{LimitState, Status};
use millwright::file_issue::{self, Tracker, Verb};
use model_client::Prompt;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::decide::utc_day;
use crate::record::{self, cut};
use crate::score::ask_twice;
use crate::scoring::CycleApi;
use crate::store::Store;

/// The most findings filed in one pass, as the factory's loop did.
pub const CAP: usize = 3;
/// The most open findings a backlog holds before a pass files more, as the
/// factory's loop held at `TEHAS_IMPROVE_MAX_OPEN`'s default.
pub const OPEN_MAX: usize = 10;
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

/// Why a factory's own loop is not known to be held, so no pass runs on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its status did not read.
    NoStatus,
    /// Its status is more than ten minutes old.
    Stale,
    /// No limit holds: a person cleared it, or industry never set one.
    Cleared,
    Expired,
    Unreadable,
    /// The limit is in a state industry does not know.
    UnknownLimit,
    /// The limit lasts until cleared: a drain or a person set it, not
    /// industry, which always sets one that expires.
    Lasts,
    /// The limit's time is past.
    PastUntil,
    /// The limit lets the factory plan, so its own loop may run.
    PlanOn,
    /// The limit does not say whether the factory may plan.
    PlanUnsaid,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Why::NoStatus => "the factory's status did not read",
            Why::Stale => "the factory's status is stale",
            Why::Cleared => "the factory holds no limit, so its own loop may run",
            Why::Expired => "the factory's limit expired",
            Why::Unreadable => "the factory's limit does not read",
            Why::UnknownLimit => "the factory's limit is in a state industry does not know",
            Why::Lasts => "the factory's limit lasts until cleared: industry did not set it",
            Why::PastUntil => "the factory's limit is past its time",
            Why::PlanOn => "the factory's limit allows planning, so its own loop may run",
            Why::PlanUnsaid => "the factory's limit does not say plan off",
        })
    }
}

/// Whether the factory's own improvement loop is held at `now`: tehas holds
/// it under a limit that is set, says `plan` off and lasts past now. Pure.
/// A temporary double path: it goes once the lowest supported tehas version
/// has no loop (tehas-industry#1016).
pub fn factory_loop_held(status: Option<&Status>, now: DateTime<Utc>) -> Result<(), Why> {
    let s = status.ok_or(Why::NoStatus)?;
    if s.stale {
        return Err(Why::Stale);
    }
    let l = &s.limit;
    match l.state {
        LimitState::None => return Err(Why::Cleared),
        LimitState::Expired => return Err(Why::Expired),
        LimitState::Unreadable => return Err(Why::Unreadable),
        LimitState::Ok => {}
        _ => return Err(Why::UnknownLimit),
    }
    match l.plan {
        Some(true) => return Err(Why::PlanOn),
        None => return Err(Why::PlanUnsaid),
        Some(false) => {}
    }
    match l.until {
        None => Err(Why::Lasts),
        Some(u) if u <= now => Err(Why::PastUntil),
        Some(_) => Ok(()),
    }
}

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
    pub fn from_session(s: &Value) -> Option<Stopped> {
        let word = |k: &str| s[k].as_str().filter(|v| !v.is_empty()).map(str::to_owned);
        if s["kind"].as_str().is_some_and(|k| k != "work") {
            return None;
        }
        let outcome = word("outcome").filter(|o| STOPPED.contains(&o.as_str()))?;
        let ended = DateTime::parse_from_rfc3339(s["ended"].as_str()?)
            .ok()?
            .timestamp();
        Some(Stopped {
            id: word("id")?,
            issue: s["issue"].as_u64()?,
            ended,
            outcome,
            failure_kind: word("failureKind"),
            cause: word("failureCause"),
            park_reason: word("parkReason"),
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
    /// The factory's `tehas status --json`.
    fn status(&self) -> impl Future<Output = Result<Status, String>>;
    /// Its work runs that parked or failed and ended after `since`, newest
    /// first.
    fn stopped_since(&self, since: i64) -> impl Future<Output = Result<Vec<Stopped>, String>>;
}

/// Where the filing route's GitHub comes from. A pass asks for it only once
/// it has cycles to put to the model, so a held pass mints no token, and it
/// is async so a token is minted on the caller's own runtime.
pub trait Tracks {
    type Tracker: Tracker;
    fn tracker(&self) -> impl Future<Output = Result<&Self::Tracker, String>>;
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
    pub api: &'a A,
}

/// What one factory's pass did, as the store keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub read: usize,
    pub filed: usize,
    pub commented: usize,
    pub dropped: usize,
    /// Why no pass ran, when none did.
    pub held: Option<String>,
    /// What failed in the filing, one line each. The cursor still moves:
    /// the cycles were read.
    pub failed: Vec<String>,
}

/// One factory's pass at `now`. A factory whose loop is not known held, that
/// has nowhere to file, or whose backlog already holds [`OPEN_MAX`] open
/// findings, is recorded held with why and read no further. The cursor
/// moves in the same transaction as the record. A model that answers off
/// the shape twice moves it too, so the same cycles are not paid for on
/// every pass. An error is the store, the factory's reads, GitHub or a
/// model that does not answer, which leave the cursor where it was.
pub async fn pass<A: FactoryReads>(
    store: &mut Store,
    target: &Target<'_, A>,
    tracks: &impl Tracks,
    model: &impl Prompt,
    limit: u64,
    now: i64,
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
    let status = target.api.status().await.ok();
    let at = DateTime::from_timestamp(now, 0).ok_or("the clock is out of range")?;
    if let Err(why) = factory_loop_held(status.as_ref(), at) {
        let d = held(why.to_string());
        store.record_findings(name, &d, None, now)?;
        return Ok(d);
    }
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
    let gh = tracks.tracker().await.map_err(|e| format!("{name}: {e}"))?;
    let open = open_findings(gh, &filing.backlog)?;
    if open >= OPEN_MAX {
        let d = held(format!(
            "{} holds {open} open {}, the most at once",
            filing.backlog,
            queue::ticket::industry::IMPROVEMENT
        ));
        store.record_findings(name, &d, None, now)?;
        return Ok(d);
    }
    let mut reads = Vec::new();
    for s in stopped {
        let log = match target.api.session(&s.id).await {
            Ok(session) if record::has_log(&session, record::LOG) => target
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
    for p in &proposals {
        hits.push(match search(gh, filing, &p.search, &p.title) {
            Ok(h) => Some(h),
            Err(e) => {
                done.failed.push(format!("search: {e}"));
                None
            }
        });
    }
    let stack: Vec<String> = filing
        .components
        .iter()
        .filter_map(|(_, r)| r.clone())
        .filter(|r| !r.eq_ignore_ascii_case(target.repo))
        .collect();
    let scratch = std::env::temp_dir();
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
                match write(gh, filing, &scratch, &body, |b| Verb::Comment {
                    issue,
                    body: b,
                }) {
                    Ok(()) => done.commented += 1,
                    Err(e) => done.failed.push(e),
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
                let verb = |b| Verb::New {
                    component: p.component.clone(),
                    severity: p.severity.clone(),
                    title: cut(&p.title, TITLE_MAX),
                    body: b,
                    security: false,
                    marks: marks.clone(),
                };
                match write(gh, filing, &scratch, &cut(&p.body, BODY_MAX), verb) {
                    Ok(()) => done.filed += 1,
                    Err(e) => done.failed.push(e),
                }
            }
        }
    }
    store.record_findings(name, &done, Some(cursor), now)?;
    Ok(done)
}

/// How many open findings `backlog` holds, counted up to [`OPEN_MAX`].
fn open_findings(gh: &impl Tracker, backlog: &str) -> Result<usize, String> {
    let label = format!("label:\"{}\"", queue::ticket::industry::IMPROVEMENT);
    let most = u32::try_from(OPEN_MAX).unwrap_or(u32::MAX);
    gh.issues(backlog, "open", &label, most)
        .map(|found| found.len())
        .map_err(|e| format!("{backlog}: the open findings: {e}"))
}

/// The issues the backlog and the components hold for `words`, through the
/// filing route's own search.
fn search(
    gh: &impl Tracker,
    filing: &file_issue::Settings,
    words: &str,
    title: &str,
) -> Result<Vec<Hit>, String> {
    let words = match words.trim() {
        "" => title.trim(),
        w => w,
    };
    let repos = std::iter::once(filing.backlog.as_str())
        .chain(filing.components.iter().filter_map(|(_, r)| r.as_deref()));
    let mut out = Vec::new();
    for repo in repos {
        for f in gh.issues(repo, "all", words, 10)? {
            out.push(Hit {
                repo: repo.to_owned(),
                number: f.number,
                open: f.state.eq_ignore_ascii_case("open"),
                title: f.title,
            });
        }
    }
    Ok(out)
}

/// Runs one writing verb of the filing route with `body` in a file of its
/// own, which is removed after.
fn write(
    gh: &impl Tracker,
    filing: &file_issue::Settings,
    dir: &Path,
    body: &str,
    verb: impl FnOnce(std::path::PathBuf) -> Verb,
) -> Result<(), String> {
    let file = tempfile_in(dir)?;
    std::fs::write(&file, body).map_err(|e| format!("{}: {e}", file.display()))?;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = file_issue::run(&verb(file.clone()), filing, gh, &mut out, &mut err);
    let _ = std::fs::remove_file(&file);
    match code {
        0 => Ok(()),
        c => Err(format!(
            "file-issue exited {c}: {}",
            String::from_utf8_lossy(&err).trim()
        )),
    }
}

/// A new file name in `dir`, made mode 600 so no one else reads a finding
/// before it is filed.
fn tempfile_in(dir: &Path) -> Result<std::path::PathBuf, String> {
    use std::os::unix::fs::OpenOptionsExt;
    for n in 0..100u32 {
        let p = dir.join(format!(
            "industry-engineer-finding-{}-{n}.md",
            std::process::id()
        ));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&p)
        {
            Ok(_) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", p.display())),
        }
    }
    Err(format!("{}: no free name for a finding", dir.display()))
}
