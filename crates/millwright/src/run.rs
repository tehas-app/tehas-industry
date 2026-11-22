//! One run of millwright: bring the tickets index up to date, read each
//! factory's parked issues, ask the model about those it may decide, check
//! the answer and carry it out on GitHub.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::time::Duration;

use model_client::{Gateway, Prompt};
use serde_json::{Value, json};

use crate::check::{self, Decision, Plan};
use crate::comment;
use crate::facts::{self, ESCALATED, Factory, Facts, Issue, Read};
use crate::github::GitHub;
use crate::marker::Action;
use crate::tickets::Index;

/// The most issues the model reads in one run, per factory.
pub const READ_MAX: usize = 10;
const PRECEDENT_PER_ISSUE: usize = 8;
const PAST_MAX: usize = 30;
const PROMPT: &str = queue::fill!(include_str!("prompt.md"));
/// The model's bound. A run decides at most a handful of issues.
pub const MODEL_TIMEOUT: Duration = Duration::from_secs(1800);
/// The longest answer from the model read whole.
const MODEL_ANSWER_MAX: usize = 4 << 20;

/// The model, through industry's gateway at `url`, pool `pool`, under
/// millwright's own key (spec, "Why in industry"). It has no tools, so it has
/// no token, repository or network.
pub fn gateway(url: &str, pool: &str, key: String, model: &str) -> Gateway {
    Gateway::new(url, pool, key, model)
        .timeout(MODEL_TIMEOUT)
        .answer_max(MODEL_ANSWER_MAX)
}

/// The JSON object in a model's text: the model may wrap it in a fence or
/// a sentence.
pub fn object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (start < end).then(|| &text[start..=end])
}

/// Bring the index up to date with `repo` of `project`, from where the last
/// sync got to. A cursor is moved only once its rows are written.
pub fn sync(
    gh: &impl GitHub,
    index: &mut Index,
    project: &str,
    repo: &str,
) -> Result<(usize, usize), String> {
    let since = index.cursor(project, "tickets")?;
    let tickets = gh.tickets(repo, since.as_deref())?;
    index.put_tickets(project, &tickets)?;
    if let Some(last) = tickets.iter().map(|t| t.updated_at.as_str()).max() {
        index.set_cursor(project, "tickets", last)?;
    }
    let since = index.cursor(project, "comments")?;
    let comments = gh.comments(repo, since.as_deref())?;
    index.put_comments(project, &comments)?;
    if let Some(last) = comments.iter().map(|c| c.updated_at.as_str()).max() {
        index.set_cursor(project, "comments", last)?;
    }
    Ok((tickets.len(), comments.len()))
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// The candidates GitHub says may write. A permission read that fails fails
/// the run: read as a no, it would turn a person's answer into no answer, and
/// millwright would post and label on that (tehas-industry#1219).
fn writers(gh: &impl GitHub, f: &Factory, issue: &Issue) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    for l in facts::answer_candidates(issue, f) {
        if gh
            .can_write(&f.repo, &l)
            .map_err(|e| format!("{}#{}: {e}", f.repo, issue.number))?
        {
            out.insert(l);
        }
    }
    Ok(out)
}

/// What one issue gives the model.
fn input(f: &Factory, issue: &Issue, x: &Facts, index: &Index) -> Result<Value, String> {
    let sig = x.parks.last().map(|p| p.park.sig.as_str());
    let text = format!("{} {}", issue.title, cut(&issue.body, 1000));
    let precedent = index.precedent(
        &f.project,
        issue.number,
        sig,
        &text,
        &f.bot,
        PRECEDENT_PER_ISSUE,
    )?;
    let start = issue.comments.len().saturating_sub(30);
    let comments: Vec<Value> = issue.comments[start..]
        .iter()
        .map(|c| json!({"id": c.id, "by": c.author, "at": c.at, "text": cut(&c.body, 3000)}))
        .collect();
    Ok(json!({
        "number": issue.number,
        "title": issue.title,
        "labels": issue.labels,
        "body": cut(&issue.body, 8000),
        "comments": comments,
        "parks": x.parks,
        "allowed": {"actions": x.actions, "starts": x.starts, "max": x.max, "outage": x.outage},
        "approval": x.approval,
        "only_person": x.only_person,
        "asked_before": x.asked,
        "answer": x.answer,
        "precedent": precedent,
    }))
}

/// The factory's own `tehas start <n>`, run as its user: the only way
/// millwright starts work. It carries out the approval of the person named
/// in [`Facts::approved_by`], never millwright's own.
pub trait HostStart {
    /// Approve `issue` of factory `project` from the host. An error is
    /// anything but a recorded approval.
    fn start(&self, project: &str, issue: u64) -> impl Future<Output = Result<(), String>>;
}

/// For a run that starts nothing: every start it asks for fails.
pub struct NoHostStart;

impl HostStart for NoHostStart {
    async fn start(&self, project: &str, issue: u64) -> Result<(), String> {
        Err(format!(
            "{project}: #{issue}: this run starts nothing from the host"
        ))
    }
}

/// What a run did for one factory, for the log.
#[derive(Debug, Default)]
pub struct Report {
    pub skipped: BTreeMap<&'static str, usize>,
    pub waiting: usize,
    pub plan: Plan,
    pub done: Vec<(u64, Action)>,
    /// Issues that changed while the model read, left for the next run.
    pub changed: Vec<u64>,
}

impl Report {
    pub fn line(&self, project: &str) -> String {
        let count = |a: Action| self.done.iter().filter(|(_, b)| *b == a).count();
        let mut line = format!(
            "{project}: waiting={} read={} given={} invalid={} demoted={} over={} retry={} change={} person={} ask={}",
            self.waiting,
            self.plan.read,
            self.plan.given,
            self.plan.invalid,
            self.plan.demoted,
            self.plan.over,
            count(Action::Retry),
            count(Action::Change),
            count(Action::Person),
            count(Action::Ask),
        );
        if !self.done.is_empty() {
            let issues: Vec<String> = self.done.iter().map(|(n, _)| format!("#{n}")).collect();
            line.push_str(&format!(" issues={}", issues.join(",")));
        }
        for n in &self.changed {
            line.push_str(&format!(" changed=#{n}"));
        }
        for (why, n) in &self.skipped {
            line.push_str(&format!(" {why}={n}"));
        }
        line
    }
}

/// One run for factory `f`. Every start is `host`'s `tehas start`, on the
/// approval of the person the facts name; millwright applies no
/// `tehas:ready`.
pub async fn run(
    gh: &impl GitHub,
    model: &impl Prompt,
    index: &Index,
    f: &Factory,
    host: &impl HostStart,
) -> Result<Report, String> {
    let mut report = Report::default();
    let mut read: Vec<(Issue, Facts)> = Vec::new();
    for n in gh.parked(&f.repo)? {
        let issue = gh.issue(&f.repo, n)?;
        let w = writers(gh, f, &issue)?;
        match facts::read(&issue, f, &w) {
            Read::Skip(s) => *report.skipped.entry(s.word()).or_default() += 1,
            Read::Decide(x) => read.push((issue, *x)),
        }
    }
    report.waiting = read.len();
    read.sort_by(|a, b| a.1.since.cmp(&b.1.since));

    // A question the facts raise is the script's to ask; the model reads the rest.
    let mut decided: Vec<Decision> = read
        .iter()
        .filter_map(|(_, x)| check::script_ask(x))
        .collect();
    let for_model: Vec<&(Issue, Facts)> = read
        .iter()
        .filter(|(_, x)| x.script_question.is_none())
        .take(READ_MAX)
        .collect();
    if !for_model.is_empty() {
        let issues = for_model
            .iter()
            .map(|(i, x)| input(f, i, x, index))
            .collect::<Result<Vec<_>, _>>()?;
        let past = index.past(&f.project, &f.me, &f.bot, PAST_MAX)?;
        let given = json!({"project": f.project, "issues": issues, "decisions": past});
        let ask = format!(
            "{}\n\n## The input\n\n```json\n{}\n```\n",
            PROMPT.replace("@MAX@", &check::APPLY_MAX.to_string()),
            serde_json::to_string_pretty(&given).expect("JSON")
        );
        let answer = model.ask(&ask, None).await?.text;
        let object = object(&answer).ok_or("the model's answer holds no JSON object")?;
        let facts: Vec<Facts> = for_model.iter().map(|(_, x)| x.clone()).collect();
        // An index that does not answer is not one that holds nothing: read
        // as a no, every retry and change would go to a person for a reason
        // that is not true (tehas-industry#1130). The first failure stops
        // the run before anything is written.
        let unread: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
        let plan = check::check(object, &facts, |p| {
            index
                .holds(&f.project, p.issue, p.comment)
                .unwrap_or_else(|e| {
                    unread.borrow_mut().get_or_insert(e);
                    false
                })
        })
        .map_err(|e| format!("the model's decisions: {e}"))?;
        if let Some(e) = unread.into_inner() {
            return Err(format!("the ticket index could not say what it holds: {e}"));
        }
        decided.extend(plan.apply.iter().cloned());
        report.plan = Plan {
            apply: Vec::new(),
            ..plan
        };
    }
    decided.truncate(check::APPLY_MAX);

    if decided
        .iter()
        .any(|d| matches!(d.action, Action::Person | Action::Ask))
    {
        // Before any comment: a comment without its label reads as not
        // waiting, and the next run would ask again (tehas-industry#1129).
        gh.make_label(
            &f.repo,
            ESCALATED,
            "c5def5",
            "Millwright left this issue to a person",
        )?;
    }
    for d in decided {
        let Some((_, before)) = read.iter().find(|(i, _)| i.number == d.issue) else {
            continue;
        };
        // The model may have taken half an hour, and a person may have acted since.
        let now = gh.issue(&f.repo, d.issue)?;
        let w = writers(gh, f, &now)?;
        let same = match facts::read(&now, f, &w) {
            // A start carries out one person's approval: another's since is
            // theirs to see first.
            Read::Decide(x) => {
                x.since == before.since
                    && x.starts == before.starts
                    && x.answer == before.answer
                    && x.approved_by == before.approved_by
            }
            Read::Skip(_) => false,
        };
        if !same {
            report.changed.push(d.issue);
            continue;
        }
        gh.comment(
            &f.repo,
            d.issue,
            &comment::render(&d, &f.repo, model.name(), &before.approved_by),
        )?;
        match d.action {
            Action::Retry | Action::Change => host.start(&f.project, d.issue).await?,
            Action::Person | Action::Ask => gh.add_label(&f.repo, d.issue, ESCALATED)?,
        }
        // A person's answer ends the hold the question put on, as the
        // question's comment says (tehas-industry#1267). A decision that
        // leaves the issue to a person keeps the label it just applied.
        let answered =
            before.answer.is_some() && matches!(d.action, Action::Retry | Action::Change);
        if answered && now.labels.iter().any(|l| l == ESCALATED) {
            gh.remove_label(&f.repo, d.issue, ESCALATED).map_err(|e| {
                format!(
                    "{}#{}: the decision is posted, but {ESCALATED} could not be taken off, so the issue reads as waiting for a person until it is: {e}",
                    f.repo, d.issue
                )
            })?;
        }
        report.done.push((d.issue, d.action));
    }
    Ok(report)
}
