//! One run of millwright: bring the tickets index up to date, read each
//! factory's parked issues, ask the model about those it may decide, check
//! the answer and carry it out on the factory's site, as the App's agent
//! through tehas's ports (I4 slice 14).

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;
use std::time::Duration;

use model_client::{Gateway, Prompt};
use serde_json::{Value, json};
use tehas_ports::{
    Bound, Cursor, Filter, Got, Login, Mark, Outcome, PortName, Site, Standing, TicketKey, WorkItem,
};

use crate::check::{self, Decision, Plan};
use crate::comment;
use crate::facts::{self, ESCALATED, Factory, Facts, Read};
use crate::hold;
use crate::marker::Action;
use crate::site::{self, BATCH, Said};
use crate::tickets::{BLUEPRINTS, CHANGES, Index, MORE, TICKETS, Ticket, TicketComment};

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

/// The most changes one delta of the index reads in a pass. Past it the
/// delta says `more`, and the next pass reads on from its cursor: a lost
/// index is read again over passes, never in one.
pub const DELTA_MAX: NonZeroU32 = NonZeroU32::new(500).unwrap();

/// What one sync wrote, and whether a delta holds more for the next pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Synced {
    pub tickets: usize,
    pub comments: usize,
    pub more: bool,
}

/// Bring the index up to date with `project`'s site, from where the last
/// sync got to: the tickets', the blueprints' and the changes' deltas,
/// each from its stored cursor, each at most `max` changes a pass
/// ([`DELTA_MAX`]). A cursor is moved only once its rows are written.
pub async fn sync(
    site: &Arc<dyn Site>,
    said: &Said,
    index: &mut Index,
    project: &str,
    max: NonZeroU32,
) -> Result<Synced, String> {
    let mut synced = Synced::default();
    let marks = |marks: &[Mark]| -> Vec<String> {
        marks
            .iter()
            .map(|m| site.mark_name(m))
            .filter(|w| !w.is_empty())
            .collect()
    };

    let from = index.cursor(project, TICKETS)?.map(Cursor::new);
    let delta = site::pass(site, said, move |h| {
        let mut t = match h.tickets(&BATCH) {
            Ok(t) => t,
            Err(o) => return (Err(o), Vec::new()),
        };
        let got = t.delta(from.as_ref(), Bound::from(max));
        (got, site::taken(PortName::Tickets, &mut *t))
    })
    .await
    .map_err(|o| site::failed("the tickets' changes", &o))?;
    let rows: Vec<Ticket> = delta
        .tickets
        .iter()
        .filter_map(|t| Ticket::of_ticket(t, marks(&t.digest.marks)))
        .collect();
    index.put_tickets(project, &rows)?;
    index.set_cursor(project, TICKETS, delta.next.as_str())?;
    synced.tickets += rows.len();
    synced.more |= delta.more;

    // On GitHub a ticket and its blueprint are one item: the ticket's
    // change above holds the same title and text, so the blueprints'
    // delta gives the index its comments.
    let from = index.cursor(project, BLUEPRINTS)?.map(Cursor::new);
    let delta = site::pass(site, said, move |h| {
        let mut b = match h.blueprints(&BATCH) {
            Ok(b) => b,
            Err(o) => return (Err(o), Vec::new()),
        };
        let got = b.delta(from.as_ref(), Bound::from(max));
        (got, site::taken(PortName::Blueprints, &mut *b))
    })
    .await
    .map_err(|o| site::failed("the blueprints' changes", &o))?;
    let rows: Vec<TicketComment> = delta
        .comments
        .iter()
        .map(|(no, c)| TicketComment::of(no.get(), c))
        .collect();
    index.put_comments(project, &rows)?;
    index.set_cursor(project, BLUEPRINTS, delta.next.as_str())?;
    synced.comments += rows.len();
    synced.more |= delta.more;

    let from = index.cursor(project, CHANGES)?.map(Cursor::new);
    let delta = site::pass(site, said, move |h| {
        let mut c = match h.code_host(&BATCH) {
            Ok(c) => c,
            Err(o) => return (Err(o), Vec::new()),
        };
        let got = c.delta(from.as_ref(), Bound::from(max));
        (got, site::taken(PortName::CodeHost, &mut *c))
    })
    .await
    .map_err(|o| site::failed("the changes' changes", &o))?;
    let rows: Vec<Ticket> = delta
        .changes
        .iter()
        .map(|c| Ticket::of_change(c, marks(&c.marks)))
        .collect();
    index.put_tickets(project, &rows)?;
    let notes: Vec<TicketComment> = delta
        .comments
        .iter()
        .map(|(no, c)| TicketComment::of(no.get(), c))
        .collect();
    index.put_comments(project, &notes)?;
    index.set_cursor(project, CHANGES, delta.next.as_str())?;
    synced.tickets += rows.len();
    synced.comments += notes.len();
    synced.more |= delta.more;
    // Said to the index's readers, so a record read meanwhile is known to
    // be partial.
    index.set_cursor(project, MORE, if synced.more { "1" } else { "0" })?;
    Ok(synced)
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// One parked issue as the run reads it: the item, whole, and which of its
/// answer's candidates may write (`facts::answer_candidates`): an account
/// whose standing is `Write` or above. A standing that does not read fails
/// the read: read as a no, it would turn a person's answer into no answer,
/// and millwright would post and mark on that (tehas-industry#1219).
async fn read_issue(
    site: &Arc<dyn Site>,
    said: &Said,
    f: &Factory,
    n: u64,
) -> Result<(WorkItem, BTreeSet<String>), String> {
    let key = key(n)?;
    let factory = f.clone();
    site::pass(site, said, move |h| {
        let mut reports = Vec::new();
        let got = (|| {
            let mut board = h.board(&BATCH)?;
            let item = board.work_item(&key, &site::whole());
            reports.extend(site::taken(PortName::Board, &mut *board));
            let mut item = item?;
            let mut who = h.identity(&BATCH)?;
            let strangers = hold::strangers(&item, &factory.allowed, &mut *who);
            queue::ticket::settle(&mut item, &strangers);
            let mut writers = BTreeSet::new();
            let mut each = || -> Got<()> {
                for login in facts::answer_candidates(&item, &factory) {
                    let account = match who.account_by_login(&Login::new(login.as_str())) {
                        Ok(a) => a,
                        // No account of that login: it writes nothing.
                        Err(Outcome::NotFound) => continue,
                        Err(o) => return Err(o),
                    };
                    let Some(id) = account.id else { continue };
                    if who.standing(&id)? >= Standing::Write {
                        writers.insert(login);
                    }
                }
                Ok(())
            };
            let done = each();
            reports.extend(site::taken(PortName::Identity, &mut *who));
            done?;
            Ok((item, writers))
        })();
        (got, reports)
    })
    .await
    .map_err(|o| site::failed(&format!("{}#{n}", f.repo), &o))
}

/// The ticket key of issue `n`.
fn key(n: u64) -> Result<TicketKey, String> {
    NonZeroU64::new(n)
        .map(TicketKey::Number)
        .ok_or_else(|| format!("#{n} is no issue number"))
}

/// What the model reads in place of a comment's words that may be another's
/// than its writer's ([`facts::words_of_another`]). `prompt.md` says what it
/// means.
const LEFT_OUT: &str = "[left out: edited by another account]";

/// What one issue gives the model.
fn input(
    site: &Arc<dyn Site>,
    f: &Factory,
    item: &WorkItem,
    x: &Facts,
    index: &Index,
) -> Result<Value, String> {
    let sig = x.parks.last().map(|p| p.park.sig.as_str());
    let title = &item.ticket.digest.title;
    let body = facts::text(item);
    let text = format!("{title} {}", cut(body, 1000));
    let precedent = index.precedent(
        &f.project,
        x.number,
        sig,
        &text,
        &f.machine(),
        PRECEDENT_PER_ISSUE,
    )?;
    let all = facts::comments(item);
    let start = all.len().saturating_sub(30);
    let comments: Vec<Value> = all[start..]
        .iter()
        .map(|c| {
            let text = if facts::words_of_another(c, f) {
                LEFT_OUT.to_owned()
            } else {
                cut(&c.body, 3000)
            };
            json!({
                "id": c.id.as_str(),
                "by": facts::login(c.author.as_ref()),
                "at": facts::iso(c.created),
                "text": text,
            })
        })
        .collect();
    let labels: Vec<String> = item
        .ticket
        .digest
        .marks
        .iter()
        .map(|m| site.mark_name(m))
        .filter(|w| !w.is_empty())
        .collect();
    Ok(json!({
        "number": x.number,
        "title": title,
        "labels": labels,
        "body": cut(body, 8000),
        "comments": comments,
        "parks": x.parks,
        "allowed": {"actions": x.actions, "starts": x.starts, "max": x.max, "outage": x.outage},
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
    fn start(&self, project: &str, issue: u64) -> impl Future<Output = Result<(), NotStarted>>;
}

/// Why a host start is not one the run counts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotStarted {
    /// The factory said no: nothing was recorded.
    Refused(String),
    /// No answer that says either way: the approval may be recorded.
    Unknown(String),
}

impl std::fmt::Display for NotStarted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (NotStarted::Refused(why) | NotStarted::Unknown(why)) = self;
        f.write_str(why)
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
            "{project}: waiting={} read={} given={} invalid={} demoted={} over={} retry={} person={} ask={}",
            self.waiting,
            self.plan.read,
            self.plan.given,
            self.plan.invalid,
            self.plan.demoted,
            self.plan.over,
            count(Action::Retry),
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

/// The most parked issues one run lists. Past it the list is
/// `Unread(Cut)` and the run fails: a part of it would leave the rest
/// unseen with nothing said.
const PARKED_MAX: NonZeroU32 = NonZeroU32::new(1000).unwrap();

/// The open tickets that carry `needs-human-attention`.
#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: tehas-ports' answer and ask types are built from default with fields set, so a field added later breaks no caller"
)]
fn parked_filter() -> Filter {
    let mut filter = Filter::default();
    filter.open = Some(true);
    filter.carrying = vec![facts::NEEDS_PERSON];
    filter
}

/// One run for factory `f`, on its `site` as [`BATCH`]. Every start is
/// `host`'s `tehas start`, on the approval of the person the facts name;
/// millwright applies no `tehas:ready`.
pub async fn run(
    site: &Arc<dyn Site>,
    said: &Said,
    model: &impl Prompt,
    index: &Index,
    f: &Factory,
    host: &impl HostStart,
) -> Result<Report, String> {
    // Who millwright is, read first: a run whose site cannot say it stops
    // here. Its own comments read as `Ours` by the id of the App's bot
    // account, which `industry millwright` read once and gave to the sites.
    site::pass(site, said, |h| {
        let mut who = match h.identity(&BATCH) {
            Ok(w) => w,
            Err(o) => return (Err(o), Vec::new()),
        };
        let got = who.me().map(|_| ());
        (got, site::taken(PortName::Identity, &mut *who))
    })
    .await
    .map_err(|o| site::failed("who millwright is", &o))?;
    // A factory with an App of its own: its bot account, read by its login
    // once a run, so its parks are told by id. One that is not a bot is no
    // factory's: the run stops rather than read its comments as anyone's.
    let mut resolved = f.clone();
    if !f.bot_is_me() {
        // By its full login, `<slug>[bot]`: the bare slug may name an
        // organisation or a person of the same name (the App `tehas-app`
        // and the organisation `tehas-app`), which is no bot.
        let login = Login::new(queue::login::bot_login(queue::login::login_slug(&f.bot)));
        let account = site::pass(site, said, move |h| {
            let mut who = match h.identity(&BATCH) {
                Ok(w) => w,
                Err(o) => return (Err(o), Vec::new()),
            };
            let got = who.account_by_login(&login);
            (got, site::taken(PortName::Identity, &mut *who))
        })
        .await
        .map_err(|o| site::failed(&format!("the factory's bot {}", f.bot), &o))?;
        if account.kind != tehas_ports::AccountKind::Bot || account.id.is_none() {
            return Err(format!(
                "the factory's bot {} is not a bot account with an id",
                f.bot
            ));
        }
        resolved.bot_id = account.id;
    }
    // For the index's readers, which read no GitHub: the bot by its id.
    index.set_bot_id(
        &f.project,
        resolved.bot_id.as_ref().map(tehas_ports::AccountId::as_str),
    )?;
    let f = &resolved;
    let parked = site::pass(site, said, |h| {
        let mut t = match h.tickets(&BATCH) {
            Ok(t) => t,
            Err(o) => return (Err(o), Vec::new()),
        };
        let got = t.list(&parked_filter(), Bound::from(PARKED_MAX));
        (got, site::taken(PortName::Tickets, &mut *t))
    })
    .await
    .map_err(|o| site::failed("the parked issues", &o))?;

    let mut report = Report::default();
    let mut read: Vec<(WorkItem, Facts)> = Vec::new();
    for d in parked.items() {
        let TicketKey::Number(n) = &d.key else {
            continue;
        };
        let (item, w) = read_issue(site, said, f, n.get()).await?;
        match facts::read(&item, f, &w) {
            Read::Skip(s) => *report.skipped.entry(s.word()).or_default() += 1,
            Read::Decide(x) => read.push((item, *x)),
        }
    }
    report.waiting = read.len();
    read.sort_by(|a, b| a.1.since.cmp(&b.1.since));

    // A question the facts raise is the script's to ask; the model reads the rest.
    let mut decided: Vec<Decision> = read
        .iter()
        .filter_map(|(_, x)| check::script_ask(x))
        .collect();
    let for_model: Vec<&(WorkItem, Facts)> = read
        .iter()
        .filter(|(_, x)| x.script_question.is_none())
        .take(READ_MAX)
        .collect();
    if !for_model.is_empty() {
        let issues = for_model
            .iter()
            .map(|(i, x)| input(site, f, i, x, index))
            .collect::<Result<Vec<_>, _>>()?;
        let past = index.past(&f.project, &f.machine(), PAST_MAX)?;
        let given = json!({"project": f.project, "issues": issues, "decisions": past});
        let ask = format!(
            "{}\n\n## The input\n\n```json\n{}\n```\n",
            PROMPT.replace("@MAX@", &check::APPLY_MAX.to_string()),
            serde_json::to_string_pretty(&given).expect("JSON")
        );
        let answer = model.ask_text(&ask).await.map_err(|e| e.to_string())?.text;
        let object = object(&answer).ok_or("the model's answer holds no JSON object")?;
        let facts: Vec<Facts> = for_model.iter().map(|(_, x)| x.clone()).collect();
        // An index that does not answer is not one that holds nothing: read
        // as a no, every retry and change would go to a person for a reason
        // that is not true (tehas-industry#1130). The first failure stops
        // the run before anything is written.
        let unread: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
        let plan = check::check(object, &facts, |p| {
            index
                .holds(&f.project, p.issue, p.comment.as_deref())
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

    // The escalation's mark goes on by `mark` alone: one of tehas's marks
    // that does not read as the table has it never blocks an escalation or
    // a question. GitHub makes a missing label as it is asked for, with no
    // colour; the factory's labels are set up where it is made or adopted.
    for d in decided {
        let Some((_, before)) = read.iter().find(|(_, x)| x.number == d.issue) else {
            continue;
        };
        // The model may have taken half an hour, and a person may have acted since.
        let (now, w) = read_issue(site, said, f, d.issue).await?;
        let same = match facts::read(&now, f, &w) {
            // A start carries out one person's approval: another's since is
            // theirs to see first.
            Read::Decide(x) => {
                x.since == before.since
                    && x.starts == before.starts
                    && x.answer == before.answer
                    && x.approved_by == before.approved_by
                    // The script's own question is asked whatever is allowed.
                    && (d.asked.is_some() || x.actions.contains(&d.action))
            }
            Read::Skip(_) => false,
        };
        if !same {
            report.changed.push(d.issue);
            continue;
        }
        let what = format!("{}#{}", f.repo, d.issue);
        let body = comment::render(&d, model.name(), &before.approved_by);
        let markers = comment::markers(&d)
            .ok_or_else(|| format!("{what}: no marker can hold the decision"))?;
        let key = key(d.issue)?;
        let on = key.clone();
        site::pass(site, said, move |h| {
            let mut w = match h.ticket_writes(&BATCH) {
                Ok(w) => w,
                Err(o) => return (Err(o), Vec::new()),
            };
            let got = w.note(&on, &body, &markers).map(|_| ());
            (got, site::taken(PortName::Tickets, &mut *w))
        })
        .await
        .map_err(|o| site::failed(&format!("{what}: the decision"), &o))?;
        let escalated = now.ticket.digest.marks.contains(&facts::LEFT_TO_PERSON);
        match d.action {
            Action::Retry => {
                let started = host.start(&f.project, d.issue).await;
                started.map_err(|e| e.to_string())?;
            }
            Action::Person | Action::Ask => {
                let on = key.clone();
                // The mark's label is made, or brought to tehas's colour and
                // text, first (`prepare_one`, Decided 127); a refusal there
                // never blocks the escalation: the mark goes on anyway, and
                // the refusal is said once.
                let prepared = site::pass(site, said, move |h| {
                    let mut w = match h.ticket_writes(&BATCH) {
                        Ok(w) => w,
                        Err(o) => return (Err(o), Vec::new()),
                    };
                    let prepared = w.prepare_one(&facts::LEFT_TO_PERSON);
                    let got = w.mark(&on, &facts::LEFT_TO_PERSON).map(|()| prepared);
                    (got, site::taken(PortName::Tickets, &mut *w))
                })
                .await
                .map_err(|o| site::failed(&format!("{what}: {ESCALATED}"), &o))?;
                if let Err(o) = prepared {
                    eprintln!(
                        "industry-millwright: {what}: {ESCALATED} not set up ({}); marked all the same",
                        o.line()
                    );
                }
            }
        }
        // A person's answer ends the hold the question put on, as the
        // question's comment says (tehas-industry#1267). A decision that
        // leaves the issue to a person keeps the mark it just applied.
        let answered = before.answer.is_some() && d.action == Action::Retry;
        if answered && escalated {
            site::pass(site, said, move |h| {
                let mut w = match h.ticket_writes(&BATCH) {
                    Ok(w) => w,
                    Err(o) => return (Err(o), Vec::new()),
                };
                let got = w.unmark(&key, &facts::LEFT_TO_PERSON);
                (got, site::taken(PortName::Tickets, &mut *w))
            })
            .await
            .map_err(|o| {
                format!(
                    "{what}: the decision is posted, but {ESCALATED} could not be taken off, so the issue reads as waiting for a person until it is: {}",
                    o.line()
                )
            })?;
        }
        report.done.push((d.issue, d.action));
    }
    Ok(report)
}
