//! `file-issue`: files a finding about any component in the backlog, the one
//! repository the millwright may open issues in. A person triages it from
//! there: a component's own tracker may be public, and a finding may be a
//! security problem.
//!
//! The rules are here, and the reads and writes go through tehas's ports
//! (I4 slice 12): `Tickets::search` of titles or of everything,
//! `TicketWrites::ensure_mark` for the component's label and its colour,
//! `file` and `note` in the backlog, and `CodeHost::facts` for a
//! component's visibility, each over the site [`Places`] gives for a
//! repository, so the tests drive every verb on tehas's fake site.
//! `skills/millwright/scripts/file-issue` loads the settings and hands its
//! arguments to `industry-millwright file-issue`, which acts as the
//! operator's own `gh` login. The engineer's cycle findings file through
//! [`search`], [`file`] and [`comment`] as the App.
//!
//! Never a duplicate: a filing whose answer was lost is settled by reading
//! the backlog's newest open issues for its title, never sent again.

use std::io::Write;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use github_client::ports;
use queue::ticket::industry;
use regex::Regex;
use tehas_ports::{
    AccountKind, Actor, At, Body, Caller, Colour, Filter, Got, Mark, MarkName, MarkSpec, NewTicket,
    Outcome, Priority, Report, Sent, Site, State, TicketKey, TicketState, Unread, Within,
};

/// The verb's usage, as the script's header says it.
pub const USAGE: &str = "Usage: MW_FACTORY=<name> file-issue <verb> [args]
  search <words>                       open and closed issues matching the
                                       words, in the backlog and in every
                                       component's repository
  new <component> <severity> <title> <body-file> [security]
      [improvement] [cross-project]    files one issue in the backlog;
                                       prints its URL. security adds
                                       that label, for triage's rule;
                                       improvement and cross-project
                                       add industry's labels of a cycle
                                       finding
  comment <backlog-issue> <body-file>  comments on one backlog issue; it
                                       never writes anywhere else
  visibility <component>               prints private or public: private
                                       only when GitHub answers a plain
                                       \"private\": true for its repository
Severity: critical, high, medium or low.";

/// GitHub failed.
pub const GH_FAILED: u8 = 1;
/// An open backlog issue has this title.
pub const ALREADY_OPEN: u8 = 3;
pub const BAD_USAGE: u8 = 64;
/// The body looks like it holds a token.
pub const TOKEN: u8 = 65;
/// The body holds a marker of tehas's or industry's, which only the
/// adapter writes: the same refusal of a body as [`TOKEN`].
pub const MARKER: u8 = 65;
/// A setting is missing or malformed, or the backlog is one of the
/// components' repositories.
pub const SETTINGS: u8 = 78;
/// A write asked for from an audit's agent (`MW_AUDIT`), which files nothing.
pub const IN_AUDIT: u8 = 77;

/// The colour of a component's label, made or put back before each filing.
pub const COMPONENT_COLOUR: &str = "1d76db";

/// The most hits a search reads in each repository.
pub const SEARCH_FIRST: NonZeroU32 = NonZeroU32::new(10).unwrap();
/// The most open backlog issues of a title read before filing it.
pub const SAME_TITLE_FIRST: NonZeroU32 = NonZeroU32::new(20).unwrap();
/// The most of the backlog's newest open issues read to settle a filing
/// whose answer was lost.
pub const SETTLE_FIRST: NonZeroU32 = NonZeroU32::new(20).unwrap();

/// Why `verb` is refused, when it writes and `var` says it runs in an
/// audit's agent ([`crate::audit_agent`]). The agent returns its findings as
/// text, and the parent, which holds the search and the private and public
/// rule, files them (#1159).
pub fn refused_in_audit(verb: &Verb, var: impl Fn(&str) -> Option<String>) -> Option<String> {
    let writes = matches!(verb, Verb::New { .. } | Verb::Comment { .. });
    let in_audit = var(crate::audit_agent::MARK).is_some_and(|v| !v.is_empty());
    (writes && in_audit).then(|| {
        "millwright: an audit's agent files nothing (MW_AUDIT is set): return the finding as text, and the pass that started the audit files it".to_owned()
    })
}

pub const SEVERITIES: [&str; 4] = ["critical", "high", "medium", "low"];

/// The settings the verb runs on, read from the environment the script's
/// `mw_load` set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub factory: String,
    pub industry: String,
    /// Where new issues go.
    pub backlog: String,
    /// Each component a finding can be about, with its repository, which is
    /// only searched and its visibility read, never written. `None` for one
    /// with no repository (`name=-`). Each one's label is a mark's name.
    pub components: Vec<(String, Option<String>)>,
    /// The components of `MW_COMPONENTS` left out because their label
    /// could be no mark's name (`MarkName`: at most 50 letters, digits,
    /// `-`, `_`, `:`, `.`, `/` and spaces), each once, for a notice.
    pub left_out: Vec<String>,
}

impl Settings {
    /// Every setting is checked before anything is read or written (rule 2).
    /// `var` reads one setting; an empty one counts as missing.
    pub fn read(var: impl Fn(&str) -> Option<String>) -> Result<Settings, String> {
        let get = |k: &str| var(k).filter(|v| !v.is_empty());
        let (Some(backlog), Some(list)) = (get("MW_BACKLOG"), get("MW_COMPONENTS")) else {
            return Err("file-issue needs MW_BACKLOG and MW_COMPONENTS in the settings".into());
        };
        let (Some(repo), Some(factory), Some(industry)) =
            (get("MW_REPO"), get("MW_FACTORY"), get("MW_INDUSTRY"))
        else {
            return Err(
                "file-issue needs MW_REPO, MW_FACTORY and MW_INDUSTRY (scripts/mw-env.sh)".into(),
            );
        };
        if !queue::login::is_repo(&backlog) {
            return Err(format!("MW_BACKLOG is not owner/repo: {backlog}"));
        }
        // Filing in the backlog must never reach a component's tracker.
        if repo == backlog {
            return Err(format!("MW_BACKLOG is the factory's repository: {backlog}"));
        }
        let mut components: Vec<(String, Option<String>)> = Vec::new();
        let mut left_out: Vec<String> = Vec::new();
        for pair in list.split_whitespace() {
            let entry = pair
                .split_once('=')
                .filter(|(n, r)| !n.is_empty() && (*r == "-" || queue::login::is_repo(r)));
            let Some((name, r)) = entry else {
                return Err(format!(
                    "MW_COMPONENTS entry is not name=owner/repo: {pair}"
                ));
            };
            if r == backlog {
                return Err(format!("MW_BACKLOG is a component's repository: {backlog}"));
            }
            if MarkName::new(industry::component(name)).is_err() {
                if !left_out.iter().any(|l| l == name) {
                    left_out.push(name.to_owned());
                }
                continue;
            }
            let r = (r != "-").then(|| r.to_owned());
            // A name given twice keeps its last repository, as the script did.
            match components.iter_mut().find(|(n, _)| n == name) {
                Some(c) => c.1 = r,
                None => components.push((name.to_owned(), r)),
            }
        }
        if components.is_empty() {
            return Err("MW_COMPONENTS names no component".into());
        }
        Ok(Settings {
            factory,
            industry,
            backlog,
            components,
            left_out,
        })
    }

    /// The notice of the components left out, when there are any.
    pub fn left_out_notice(&self) -> Option<String> {
        (!self.left_out.is_empty()).then(|| {
            format!(
                "MW_COMPONENTS leaves out {}: a component's label is at most 50 letters, digits, -, _, :, ., / and spaces",
                self.left_out.join(" ")
            )
        })
    }

    /// `Some(repository)` of a known component, `None` inside for one with
    /// no repository; `None` when it is not a component.
    fn component(&self, name: &str) -> Option<Option<&str>> {
        self.components
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, r)| r.as_deref())
    }

    /// The backlog, then each component's repository: where a search
    /// reads.
    pub fn searched(&self) -> Vec<String> {
        std::iter::once(self.backlog.clone())
            .chain(self.components.iter().filter_map(|(_, r)| r.clone()))
            .collect()
    }
}

/// Where `file-issue` reads and writes: the site of each repository, the
/// backlog's and the components', who acts, and the caller the sites
/// count it under.
pub trait Places {
    /// The site of `repo` (`owner/name`).
    fn site(&self, repo: &str) -> Result<Arc<dyn Site>, String>;
    /// Who reads and writes.
    fn actor(&self) -> Actor;
    /// The caller the sites count the reads and writes under.
    fn caller(&self) -> Caller;
    /// What a handle met, for a caller that says it once a pass. The
    /// verb says each failure itself, so by default nothing.
    fn said(&self, _reports: Vec<Report>) {}
    /// The time now, as the sites read it: a filing's attempt starts
    /// here, and an issue made before it is never that filing. By default
    /// this machine's clock.
    fn now(&self) -> At {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        At::new(secs)
    }
}

/// One issue a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub repo: String,
    pub number: u64,
    pub open: bool,
    pub title: String,
}

/// Why a verb stopped: its exit code and the reason in one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stop {
    pub code: u8,
    pub why: String,
}

impl Stop {
    fn gh(why: String) -> Stop {
        Stop {
            code: GH_FAILED,
            why,
        }
    }

    /// A body refused for a marker it holds, before any request.
    fn marker(what: &str) -> Stop {
        Stop {
            code: MARKER,
            why: format!("the body holds a marker of tehas or industry; not {what}"),
        }
    }
}

/// A finding to file in the backlog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub component: String,
    pub severity: String,
    pub title: String,
    /// The finding's text, before the line that says who filed it.
    pub text: String,
    pub security: bool,
    /// The labels of a cycle finding, `tehas:improvement` or
    /// `cross-project`, in the order given. Never `tehas:ready`.
    pub marks: Vec<&'static str>,
}

/// A finding filed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filed {
    /// Where a person opens the issue.
    pub link: String,
    /// GitHub's answer to the filing was lost and the issue was found in
    /// the backlog by its title.
    pub settled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verb {
    Search(String),
    New {
        component: String,
        severity: String,
        title: String,
        body: PathBuf,
        security: bool,
        /// The labels the issue also gets, `tehas:improvement` or
        /// `cross-project`, in the order given. Never `tehas:ready`.
        marks: Vec<&'static str>,
    },
    Comment {
        issue: u64,
        body: PathBuf,
    },
    Visibility(String),
}

/// The verb's shape. What a component or a body file holds is checked when
/// it runs; `None` is bad usage.
pub fn parse(args: &[String]) -> Option<Verb> {
    let (verb, rest) = args.split_first()?;
    match (verb.as_str(), rest) {
        ("search", words) if !words.is_empty() && !words.join(" ").is_empty() => {
            Some(Verb::Search(words.join(" ")))
        }
        ("new", [c, s, t, b, more @ ..]) => {
            let mut security = false;
            let mut marks = Vec::new();
            for w in more {
                let mark = match w.as_str() {
                    "security" if !security => {
                        security = true;
                        continue;
                    }
                    "improvement" => industry::IMPROVEMENT,
                    w if w == industry::CROSS_PROJECT => industry::CROSS_PROJECT,
                    _ => return None,
                };
                if marks.contains(&mark) {
                    return None;
                }
                marks.push(mark);
            }
            Some(Verb::New {
                component: c.clone(),
                severity: s.clone(),
                title: t.clone(),
                body: b.into(),
                security,
                marks,
            })
        }
        ("comment", [n, b]) => Some(Verb::Comment {
            issue: issue_number(n)?,
            body: b.into(),
        }),
        ("visibility", [c]) => Some(Verb::Visibility(c.clone())),
        _ => None,
    }
}

/// Digits only, no leading zero.
fn issue_number(n: &str) -> Option<u64> {
    let digits = !n.starts_with('0') && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| n.parse().ok()).flatten()
}

static TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9_-]{20,}|-----BEGIN [A-Z ]*PRIVATE KEY",
    )
    .expect("the token pattern compiles")
});

/// The text looks like it holds a GitHub token, an API key or a private key.
/// Both verbs that write refuse such a body through this one check, so the
/// two cannot drift apart.
pub fn holds_token(text: &str) -> bool {
    TOKEN_RE.is_match(text)
}

/// The labels a new issue gets, in the order triage reads them, then
/// industry's `marks`.
pub fn labels(component: &str, severity: &str, security: bool, marks: &[&str]) -> Vec<String> {
    let mut l = vec![
        industry::component(component),
        industry::severity(severity),
        industry::FROM_MILLWRIGHT.to_owned(),
        industry::UNTRIAGED.to_owned(),
    ];
    if security {
        l.push(industry::SECURITY.to_owned());
    }
    l.extend(marks.iter().map(|m| (*m).to_owned()));
    l
}

/// The mark of one of [`labels`]: tehas's improvement label is its
/// proposal state; every other is industry's own, a project's mark by its
/// name (`Mark::Unknown`, which no site files, for a name no mark has).
pub fn mark_of(label: &str) -> Mark {
    if label == industry::IMPROVEMENT {
        Mark::State(State::Proposal)
    } else {
        industry::mark(label)
    }
}

/// The body as filed: the finding, then who filed it. A cycle finding
/// (`tehas:improvement` among `marks`) says it came from industry's cycle
/// findings, not the millwright.
pub fn filed_body(body: &str, s: &Settings, component: &str, marks: &[&str]) -> String {
    let by = if marks.contains(&industry::IMPROVEMENT) {
        "the cycle findings"
    } else {
        "the millwright"
    };
    format!(
        "{body}\n\n---\nFiled by {by} of {} ({}). Component: {component}. Untriaged.\n",
        s.factory, s.industry
    )
}

/// Whether `outcome` leaves a write that may have been made: it went out
/// and no answer came, or GitHub's answer did not read. Such a write is
/// settled by a read, never sent again.
pub fn uncertain(outcome: &Outcome) -> bool {
    match outcome {
        Outcome::Unavailable { sent, .. } => *sent != Sent::No,
        Outcome::Unread(_) => true,
        _ => false,
    }
}

/// One pass of `site`: `run` with the handles it asks for, as `at`'s
/// actor, the reports it gathers given to `at`.
async fn on<T: Send + 'static>(
    at: &impl Places,
    site: &Arc<dyn Site>,
    run: impl FnOnce(&ports::Handles, &Actor, &mut Vec<Report>) -> Got<T> + Send + 'static,
) -> Got<T> {
    let by = at.actor();
    let (got, reports) = ports::blocking(site, at.caller(), move |h| {
        let mut reports = Vec::new();
        let got = run(h, &by, &mut reports);
        Ok((got, reports))
    })
    .await?;
    at.said(reports);
    got
}

/// The site of `repo`, or why it could not be made, as a stop.
fn reach(at: &impl Places, repo: &str) -> Result<Arc<dyn Site>, Stop> {
    at.site(repo).map_err(Stop::gh)
}

/// Why a repository's search found nothing to give: its site could not
/// be made, or what the site answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsearched {
    /// The site of the repository could not be made: why.
    Site(String),
    /// The site's outcome. An issue with no number is
    /// `Unread(Malformed)`.
    Outcome(Outcome),
}

impl Unsearched {
    /// Its words, after the repository's name.
    pub fn line(&self) -> String {
        match self {
            Unsearched::Site(why) => why.clone(),
            Unsearched::Outcome(o) => format!("the search: {}", o.line()),
        }
    }
}

/// The issues of `repo` that hold `words`, its first `first` hits, or why
/// it was not searched.
pub async fn search_in(
    at: &impl Places,
    repo: &str,
    words: &str,
    within: Within,
    open: Option<bool>,
    first: NonZeroU32,
) -> Result<Vec<Found>, Unsearched> {
    let site = at.site(repo).map_err(Unsearched::Site)?;
    let asked = words.to_owned();
    let took = on(at, &site, move |h, by, reports| {
        let mut t = h.tickets(by)?;
        let got = t.search(&asked, within, open, first);
        reports.extend(t.take_reports());
        got
    })
    .await
    .map_err(Unsearched::Outcome)?;
    took.items
        .into_iter()
        .map(|d| match d.key {
            TicketKey::Number(n) => Ok(Found {
                repo: repo.to_owned(),
                number: n.get(),
                open: d.state == TicketState::Open,
                title: d.title,
            }),
            _ => Err(Unsearched::Outcome(Outcome::Unread(Unread::Malformed))),
        })
        .collect()
}

/// [`search_in`], its failure a stop that names the repository.
pub async fn search_repo(
    at: &impl Places,
    repo: &str,
    words: &str,
    within: Within,
    open: Option<bool>,
    first: NonZeroU32,
) -> Result<Vec<Found>, Stop> {
    search_in(at, repo, words, within, open, first)
        .await
        .map_err(|u| Stop::gh(format!("{repo}: {}", u.line())))
}

/// The open and closed issues that hold `words` in their title or text,
/// in the backlog, then in each component's repository, the first
/// [`SEARCH_FIRST`] of each: what is found up to a repository that fails,
/// and why it failed.
pub async fn search(s: &Settings, at: &impl Places, words: &str) -> (Vec<Found>, Option<Stop>) {
    let mut out = Vec::new();
    for repo in s.searched() {
        match search_repo(at, &repo, words, Within::Everything, None, SEARCH_FIRST).await {
            Ok(found) => out.extend(found),
            Err(stop) => return (out, Some(stop)),
        }
    }
    (out, None)
}

/// Files `f` in the backlog. Refused first: a component the settings do
/// not name, a severity, an empty title, a text that looks like it holds
/// a token. Then an open backlog issue of the same title stops it
/// ([`ALREADY_OPEN`]); then the component's label is made or put back in
/// its colour, and the issue is filed with its labels, which are asked
/// for, not promised. A filing whose answer was lost is settled by
/// reading the backlog's newest open issues for its title: found, it is
/// filed; not found, it may have been, and it is never sent again.
pub async fn file(s: &Settings, at: &impl Places, f: &Finding) -> Result<Filed, Stop> {
    if s.component(&f.component).is_none() {
        return Err(Stop {
            code: BAD_USAGE,
            why: format!("not a component: {} (MW_COMPONENTS)", f.component),
        });
    }
    if !SEVERITIES.contains(&f.severity.as_str()) || f.title.is_empty() {
        return Err(Stop {
            code: BAD_USAGE,
            why: USAGE.to_owned(),
        });
    }
    if holds_token(&f.text) {
        return Err(Stop {
            code: TOKEN,
            why: "the body looks like it holds a token or key; not filed".to_owned(),
        });
    }
    let text = filed_body(&f.text, s, &f.component, &f.marks);
    if ports::holds_marker(&text) || ports::holds_marker(&f.title) {
        return Err(Stop::marker("filed"));
    }
    let backlog = s.backlog.as_str();
    let open = search_repo(
        at,
        backlog,
        &f.title,
        Within::Titles,
        Some(true),
        SAME_TITLE_FIRST,
    )
    .await?;
    let same: Vec<String> = open
        .iter()
        .filter(|o| o.title == f.title)
        .map(|o| format!("#{}", o.number))
        .collect();
    if !same.is_empty() {
        return Err(Stop {
            code: ALREADY_OPEN,
            why: format!("already open in {backlog}: {}", same.join(" ")),
        });
    }
    let labels = labels(&f.component, &f.severity, f.security, &f.marks);
    let spec = MarkSpec {
        name: MarkName::new(labels[0].clone())
            .map_err(|_| Stop::gh(format!("{}: not a label's name", labels[0])))?,
        colour: Colour::new(COMPONENT_COLOUR).ok(),
        about: None,
    };
    let new = NewTicket {
        title: f.title.clone(),
        text: Body::Text(text),
        markers: Vec::new(),
        marks: labels.iter().map(|l| mark_of(l)).collect(),
        kind: None,
        priority: Priority::Normal,
        target: None,
        parent: None,
    };
    let site = reach(at, backlog)?;
    // An issue made before this is never this filing.
    let start = at.now();
    let filed = match on(at, &site, move |h, by, reports| {
        let mut w = h.ticket_writes(by)?;
        let made = w.ensure_mark(&spec).map_err(|o| (o, true));
        let got = made.and_then(|()| w.file(&new).map_err(|o| (o, false)));
        reports.extend(w.take_reports());
        Ok(got)
    })
    .await
    {
        Ok(filed) => filed,
        // The pass itself lost its answer: the filing may have gone out.
        Err(o) if uncertain(&o) => return settle(at, &site, backlog, &f.title, start, &o).await,
        Err(o) => return Err(Stop::gh(format!("{backlog}: {}", o.line()))),
    };
    match filed {
        Ok(posted) => Ok(Filed {
            link: posted.link.as_str().to_owned(),
            settled: false,
        }),
        Err((o, true)) => Err(Stop::gh(format!(
            "{backlog}: the label {}: {}",
            labels[0],
            o.line()
        ))),
        Err((o, false)) if uncertain(&o) => settle(at, &site, backlog, &f.title, start, &o).await,
        Err((o, false)) => Err(Stop::gh(format!("{backlog}: the filing: {}", o.line()))),
    }
}

/// A filing whose answer `lost` was lost, settled by the backlog's newest
/// open issues ([`SETTLE_FIRST`]): the filing is one of `title` (as the
/// adapter compares titles), made at or after `start`, by the account that
/// acts, when that account is ours (the App's bot, by its type and
/// numeric id). Any other account, the operator's among them (the
/// operator is never ours), cannot be told from another person's filing,
/// so it is never settled as filed: it may have been.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
async fn settle(
    at: &impl Places,
    site: &Arc<dyn Site>,
    backlog: &str,
    title: &str,
    start: At,
    lost: &Outcome,
) -> Result<Filed, Stop> {
    let may = |why: String| {
        Stop::gh(format!(
            "{backlog}: the filing: {}; it may have been filed ({why}): search the backlog before filing again",
            lost.line()
        ))
    };
    let mut open = Filter::default();
    open.open = Some(true);
    let read = on(at, site, move |h, by, reports| {
        let mut i = h.identity(by)?;
        let me = i.me();
        reports.extend(i.take_reports());
        let me = match me {
            Ok(me) => me,
            Err(o) => return Ok(Err(o)),
        };
        let mut t = h.tickets(by)?;
        let got = t.recent(&open, SETTLE_FIRST);
        reports.extend(t.take_reports());
        Ok(Ok((me, got?)))
    })
    .await
    .map_err(|o| may(format!("the backlog not read: {}", o.line())))?;
    let (me, newest) = read.map_err(|o| may(format!("who files not read: {}", o.line())))?;
    if me.kind != AccountKind::Ours || me.id.is_none() {
        return Err(may(
            "the filing account is not ours, so its issue cannot be told from another's".to_owned(),
        ));
    }
    newest
        .items
        .iter()
        .find(|d| {
            ports::same_title(&d.title, title)
                && d.created.secs() >= start.secs()
                && d.author
                    .as_ref()
                    .is_some_and(|a| a.kind == AccountKind::Ours && a.id.is_some() && a.id == me.id)
        })
        .map(|d| Filed {
            link: d.link.as_str().to_owned(),
            settled: true,
        })
        .ok_or_else(|| {
            may(format!(
                "none of ours made since the attempt among the {SETTLE_FIRST} newest open issues"
            ))
        })
}

/// Comments on backlog issue `issue` with `text`, never anywhere else; the
/// comment's link. A comment whose answer was lost is not posted again.
pub async fn comment(
    s: &Settings,
    at: &impl Places,
    issue: u64,
    text: &str,
) -> Result<String, Stop> {
    if holds_token(text) {
        return Err(Stop {
            code: TOKEN,
            why: "the body looks like it holds a token or key; not posted".to_owned(),
        });
    }
    if ports::holds_marker(text) {
        return Err(Stop::marker("posted"));
    }
    let Some(key) = std::num::NonZeroU64::new(issue).map(TicketKey::Number) else {
        return Err(Stop {
            code: BAD_USAGE,
            why: USAGE.to_owned(),
        });
    };
    let backlog = s.backlog.as_str();
    let site = reach(at, backlog)?;
    let body = text.to_owned();
    let posted = on(at, &site, move |h, by, reports| {
        let mut w = h.ticket_writes(by)?;
        let got = w.note(&key, &body, &[]);
        reports.extend(w.take_reports());
        got
    })
    .await;
    match posted {
        Ok(p) => Ok(p.link.as_str().to_owned()),
        Err(o) if uncertain(&o) => Err(Stop::gh(format!(
            "{backlog}#{issue}: the comment: {}; it may have been posted: read the issue before posting again",
            o.line()
        ))),
        Err(o) => Err(Stop::gh(format!(
            "{backlog}#{issue}: the comment: {}",
            o.line()
        ))),
    }
}

/// Whether `repo` is private, as its site's facts say, or why they could
/// not be read.
async fn private(at: &impl Places, repo: &str) -> Result<bool, String> {
    let site = at.site(repo)?;
    on(at, &site, |h, by, reports| {
        let mut c = h.code_host(by)?;
        let got = c.facts();
        reports.extend(c.take_reports());
        got
    })
    .await
    .map(|f| !f.public)
    .map_err(|o| o.line().to_owned())
}

/// Runs one verb: what it prints goes to `out`, what it says to `err`, and
/// the exit code is returned.
pub async fn run(
    verb: &Verb,
    s: &Settings,
    at: &impl Places,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let say = |e: &mut dyn Write, line: &str| {
        let _ = writeln!(e, "millwright: {line}");
    };
    let stop = |e: &mut dyn Write, stop: Stop| {
        if stop.why == USAGE {
            let _ = writeln!(e, "{USAGE}");
        } else {
            let _ = writeln!(e, "millwright: {}", stop.why);
        }
        stop.code
    };
    let usage = |e: &mut dyn Write| {
        let _ = writeln!(e, "{USAGE}");
        BAD_USAGE
    };
    match verb {
        Verb::Search(words) => {
            let (found, failed) = search(s, at, words).await;
            for f in found {
                let state = if f.open { "open" } else { "closed" };
                let _ = writeln!(out, "{}#{} {state} {}", f.repo, f.number, f.title);
            }
            match failed {
                Some(why) => stop(err, why),
                None => 0,
            }
        }
        Verb::New {
            component,
            severity,
            title,
            body,
            security,
            marks,
        } => {
            if s.component(component).is_none() {
                say(
                    err,
                    &format!("not a component: {component} (MW_COMPONENTS)"),
                );
                return BAD_USAGE;
            }
            if !SEVERITIES.contains(&severity.as_str()) || title.is_empty() {
                return usage(err);
            }
            let Some(text) = read_body(body) else {
                return usage(err);
            };
            if holds_token(&text) {
                say(
                    err,
                    &format!(
                        "{} looks like it holds a token or key; not filed",
                        body.display()
                    ),
                );
                return TOKEN;
            }
            if ports::holds_marker(&text) {
                say(
                    err,
                    &format!(
                        "{} holds a marker of tehas or industry; not filed",
                        body.display()
                    ),
                );
                return MARKER;
            }
            let finding = Finding {
                component: component.clone(),
                severity: severity.clone(),
                title: title.clone(),
                text,
                security: *security,
                marks: marks.clone(),
            };
            match file(s, at, &finding).await {
                Ok(filed) => {
                    if filed.settled {
                        say(
                            err,
                            "GitHub's answer to the filing was lost; the issue was found filed",
                        );
                    }
                    let _ = writeln!(out, "{}", filed.link);
                    0
                }
                Err(why) => stop(err, why),
            }
        }
        Verb::Comment { issue, body } => {
            let Some(text) = read_body(body) else {
                return usage(err);
            };
            if holds_token(&text) {
                say(
                    err,
                    &format!(
                        "{} looks like it holds a token or key; not posted",
                        body.display()
                    ),
                );
                return TOKEN;
            }
            if ports::holds_marker(&text) {
                say(
                    err,
                    &format!(
                        "{} holds a marker of tehas or industry; not posted",
                        body.display()
                    ),
                );
                return MARKER;
            }
            match comment(s, at, *issue, &text).await {
                Ok(link) => {
                    let _ = writeln!(out, "{link}");
                    0
                }
                Err(why) => stop(err, why),
            }
        }
        Verb::Visibility(component) => {
            let Some(repo) = s.component(component) else {
                say(
                    err,
                    &format!("not a component: {component} (MW_COMPONENTS)"),
                );
                return BAD_USAGE;
            };
            // An error or a component with no repository counts as public,
            // which keeps the finding in the backlog: a wrong "private"
            // could send a weakness to a public tracker.
            if let Some(r) = repo {
                match private(at, r).await {
                    Ok(true) => {
                        let _ = writeln!(out, "private");
                        return 0;
                    }
                    Ok(false) => {}
                    Err(why) => say(
                        err,
                        &format!(
                            "cannot read the visibility of {r} ({why}); counting it as public"
                        ),
                    ),
                }
            }
            let _ = writeln!(out, "public");
            0
        }
    }
}

/// The body file's text, or `None` when it does not read. Bytes that are not
/// UTF-8 are replaced, and still checked for a token.
fn read_body(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}
