//! A factory's pull requests: which are stuck, and the state labels of
//! tehas-industry#1004, which industry writes on every factory it hosts. The
//! rule is in [`queue::pull`]: a pull request carries its linked issue's state
//! label, and an old `WIP: ` / `HALT: ` title prefix comes off. Only what the
//! factory's account opened from a cycle's branch is read, told by its
//! account's id and kind, never by its login: a person's pull request is
//! never touched.
//!
//! The reads and writes go through tehas's ports as the operator (I4 slice
//! 16): the open changes with the issues each closes
//! (`Board::open_changes`), a stuck one's issue (`Board::work_item`) and
//! its head's checks (`CodeHost::checks`), and the writes `mark_change`,
//! `unmark_change` and `edit_change` of the title alone.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use chrono::DateTime;
use port_site::pass::Handles;
use queue::Mark;
use tehas_ports::{
    Account, Board, BoardAsk, Bound, ChangeAsk, ChangeFilter, ChangeItem, CheckStatus, CodeHost,
    Conclusion, Depth, Got, Happened, HappenedKind, MarkerEdit, Outcome, Overall, PortName, Report,
    Site, State, TicketDigest, TicketKey, Unread, Window,
};

use crate::by_hand;
use crate::site::{self, OPERATOR, Said};

/// The mark of the label whose newest event is when a cycle stopped,
/// queue's `NEEDS_PERSON`.
pub const STOP: tehas_ports::Mark = tehas_ports::Mark::State(State::NeedsPerson);

const PROSE: &str = "stopped on the cap `";

/// The most open pull requests a read takes: past it the read fails,
/// never a short list.
pub const PULLS_MAX: u32 = 100;

/// The comments of a stuck pull request's issue its cap is read from:
/// the last things said on an issue that stopped.
pub const NOTES: u32 = 30;

/// The events of a stuck pull request's issue its stop time is read from.
pub const STOPS: u32 = 100;

/// Whether what `tehas api --json` printed is of `repo`. An answer that does
/// not read, or that is of another repository, is an error, and the caller
/// writes no title (rule 2).
pub fn api_of(api: &str, repo: &str) -> Result<(), String> {
    let api = factory_api::Api::read("tehas api", api.as_bytes())?;
    if !api.repo.eq_ignore_ascii_case(repo) {
        return Err(format!("tehas api is of {}, not {repo}", api.repo));
    }
    Ok(())
}

/// A login: `<name>`, or `<slug>[bot]` for an app.
pub fn is_login(login: &str) -> bool {
    queue::login::is_login_or_bot(login)
}

/// The factory's open pull requests, read once for a verb, with the
/// factory's account they were told by.
pub struct Factorys {
    /// The factory's account, by the login its settings give.
    pub account: Account,
    /// Its pull requests from a cycle's branch, with the issues each closes.
    pub pulls: Vec<ChangeItem>,
}

/// The issue a pull request's branch names, among those it closes, with
/// its digest. When it is not there the state cannot be read.
fn linked(p: &ChangeItem) -> Result<(u64, &TicketDigest), String> {
    let number = queue::issue_of(p.change.head.as_str()).unwrap_or(0);
    p.closing
        .iter()
        .find(|(b, _)| b.no.get() == number)
        .and_then(|(_, t)| t.as_ref())
        .map(|t| (number, t))
        .ok_or_else(|| format!("it does not close issue #{number}"))
}

/// The line a read the board cut says instead of acting: how many read.
pub(crate) fn cut_said(read: usize, what: &str, doing: &str) -> String {
    let n = if read == 0 {
        "none".to_owned()
    } else {
        read.to_string()
    };
    format!(
        "the board cut {what}: {n} read, so nothing is {doing}. Run it again when every change reads whole."
    )
}

/// The open changes, going on in smaller asks when the board cuts: the ask
/// again with nothing beside the changes, then each change gets back what
/// that ask held; any further cut answers the counting line and no verb
/// acts. A cut read never ends as a short list, and never invents that a
/// change closes an issue: only this very change among the issue's open
/// changes puts it into `closing`, as the whole ask fills it from what the
/// change closes.
pub(crate) fn open_on_cut(
    board: &mut (dyn Board + Send),
    h: &Handles,
    ask: ChangeAsk,
    list: Bound,
    words: (&'static str, &'static str),
) -> (Result<Vec<ChangeItem>, String>, Vec<Report>) {
    let (what, doing) = words;
    let mut items = match board.open_changes(&ask, list) {
        Ok(whole) => return (Ok(whole.into_items()), Vec::new()),
        Err(Outcome::Unread(Unread::Cut)) => {
            let mut less = ask.clone();
            less.files = None;
            less.closing = false;
            less.siblings = None;
            less.activity = None;
            match board.open_changes(&less, list) {
                Ok(whole) => whole.into_items(),
                Err(Outcome::Unread(Unread::Cut)) => {
                    return (Err(cut_said(0, what, doing)), Vec::new());
                }
                Err(o) => return (Err(site::failed(what, &o)), Vec::new()),
            }
        }
        Err(o) => return (Err(site::failed(what, &o)), Vec::new()),
    };
    // The code host handle belongs to the walk alone: opened after the
    // cut, never before the first ask, so a read that was never cut
    // cannot fail on opening it. Its reports go out with the walk's
    // answer, taken by the pass as the board's are, or the count of
    // requests misses the walk.
    let mut code = match h.code_host(&OPERATOR) {
        Ok(c) => c,
        Err(o) => return (Err(site::failed(what, &o)), Vec::new()),
    };
    let walked = read_back(board, code.as_mut(), &mut items, &ask, list, what, doing);
    (
        walked.map(|()| items),
        site::taken(PortName::CodeHost, &mut *code),
    )
}

/// Each change of the smaller ask gets back what the first ask held of it:
/// its files, its events, and the issue its branch names with the open
/// changes that close that issue. Whether this very change is among those
/// changes is what says it closes the issue, so the walk cannot tell a
/// change closes what it does not, and the cut read answers as the whole
/// one does. Any further cut ends the read with the counting line, naming
/// how many changes were read.
fn read_back(
    board: &mut (dyn Board + Send),
    code: &mut (dyn CodeHost + Send),
    items: &mut [ChangeItem],
    ask: &ChangeAsk,
    list: Bound,
    what: &'static str,
    doing: &'static str,
) -> Result<(), String> {
    for (read, item) in items.iter_mut().enumerate() {
        if let Some(each) = ask.files {
            match code.changed_files(item.change.no, each) {
                Ok(read_files) => item.files = Some(read_files),
                Err(Outcome::Unread(Unread::Cut)) => return Err(cut_said(read, what, doing)),
                Err(o) => return Err(site::failed("a pull request's files", &o)),
            }
        }
        if let Some(window) = ask.activity {
            match code.activity(item.change.no, window) {
                Ok(activity) => item.activity = Some(activity),
                Err(Outcome::Unread(Unread::Cut)) => return Err(cut_said(read, what, doing)),
                Err(o) => return Err(site::failed("a pull request's events", &o)),
            }
        }
        if !ask.closing {
            continue;
        }
        let Some(no) = queue::issue_of(item.change.head.as_str()).and_then(NonZeroU64::new) else {
            continue;
        };
        // The work item is asked for its changes always, whether or not
        // the caller wanted the siblings: being among the open changes
        // that close the issue is the answer to whether this change
        // closes it.
        let mut wask = BoardAsk::new(Depth::Cut { notes: 0 });
        let bound = ask.siblings.unwrap_or(list);
        wask.changes = Some((tehas_ports::ChangeStates::Open, Window::Whole(bound)));
        match board.work_item(&TicketKey::Number(no), &wask) {
            Ok(work) => {
                if work.changes.items.iter().any(|c| c.no == item.change.no) {
                    if let Some(b) = work.blueprints.iter().find(|b| b.no.get() == no.get()) {
                        item.closing
                            .push((b.clone(), work.ticket.digest.clone().into()));
                    }
                    if ask.siblings.is_some() {
                        item.siblings = work
                            .changes
                            .items
                            .iter()
                            .filter(|c| c.no != item.change.no)
                            .cloned()
                            .collect();
                    }
                }
            }
            Err(Outcome::NotFound) => {}
            Err(Outcome::Unread(Unread::Cut)) => return Err(cut_said(read, what, doing)),
            Err(o) => return Err(site::failed("the issue of a pull request", &o)),
        }
    }
    Ok(())
}

/// The factory's open pull requests from a cycle's branch, as the
/// operator reads them: the factory's account by `login`, then the open
/// pull requests that account opened, with the issues each closes, each
/// held to that account again. A factory login that names no account of
/// its kind with an id fails the read, as do more than [`PULLS_MAX`] open
/// pull requests of the factory's. A cut of a busy project goes on in
/// smaller asks ([`open_on_cut`]) or answers a counting line.
pub async fn factorys(site: &Arc<dyn Site>, said: &Said, login: &str) -> Result<Factorys, String> {
    let factory = login.to_owned();
    let account = site::pass(site, said, move |h| site::factory_account(h, &factory))
        .await
        .map_err(|o| site::failed(&format!("the factory's login {login}"), &o))?;
    let author = account.id.clone();
    let pulls = site::pass(site, said, move |h| {
        let mut board = match h.board(&OPERATOR) {
            Ok(b) => b,
            Err(o) => return (Err(o), Vec::new()),
        };
        // The factory's own alone, so a busy project's pull requests by
        // anyone else never push the read past its bound.
        let ask = ChangeAsk {
            filter: ChangeFilter {
                author: author.map(tehas_ports::Author::Account),
                ..ChangeFilter::default()
            },
            files: None,
            closing: true,
            siblings: None,
            activity: None,
        };
        let (got, mut reports) = open_on_cut(
            board.as_mut(),
            h,
            ask,
            Bound::from(NonZeroU32::new(PULLS_MAX).unwrap_or(NonZeroU32::MIN)),
            ("the open pull requests", "written"),
        );
        reports.extend(site::taken(PortName::Board, &mut *board));
        (Ok(got), reports)
    })
    .await
    .map_err(|o| site::failed("the open pull requests", &o))??;
    let pulls = pulls
        .into_iter()
        .filter(|p| {
            queue::issue_of(p.change.head.as_str()).is_some()
                && site::same_account(p.change.author.as_ref(), &account)
        })
        .collect();
    Ok(Factorys { account, pulls })
}

/// One pull request's writes: the marks to put on (true) or take off, and
/// a bare title.
type Plan = (
    tehas_ports::ChangeNo,
    Vec<(tehas_ports::Mark, bool)>,
    Option<String>,
);

/// Brings each of the factory's pull requests to the rule: its state label
/// on, the other state labels off, an old title prefix off. One line for each
/// write; a failed write is a line, and the rest go on.
pub async fn keep(site: &Arc<dyn Site>, said: &Said, f: &Factorys) -> Vec<String> {
    let mut plan: Vec<Plan> = Vec::new();
    let mut lines = Vec::new();
    for p in &f.pulls {
        let no = p.change.no.get();
        let (_, issue) = match linked(p) {
            Ok(i) => i,
            Err(why) => {
                lines.push((no, format!("left #{no} {why}")));
                continue;
            }
        };
        let want = queue::wanted_of(&issue.marks, &p.change.marks);
        let has = |m: &tehas_ports::Mark| p.change.marks.contains(m);
        let marks = queue::STATE_MARKS
            .iter()
            .filter_map(|m| {
                let on = Some(m) == want.as_ref();
                (on != has(m)).then(|| (m.clone(), on))
            })
            .collect();
        let bare = queue::bare(&p.change.title);
        let title = if bare == p.change.title {
            None
        } else if bare.is_empty() {
            lines.push((no, format!("left #{no} its title is only a prefix")));
            None
        } else {
            Some(bare.to_owned())
        };
        plan.push((p.change.no, marks, title));
    }
    let wrote = site::pass(site, said, move |h| {
        let mut out = Vec::new();
        let mut w = match h.code_host_writes(&OPERATOR) {
            Ok(w) => w,
            Err(o) => return (Err(o), Vec::new()),
        };
        for (change, marks, title) in plan {
            let no = change.get();
            for (m, on) in marks {
                let label = label_of(&m);
                let did = if on {
                    w.mark_change(change, &m)
                } else {
                    w.unmark_change(change, &m)
                };
                out.push((
                    no,
                    match (did, on) {
                        (Ok(()), true) => format!("labelled #{no} {label}"),
                        (Ok(()), false) => format!("unlabelled #{no} {label}"),
                        (Err(o), _) => format!("failed #{no} {}", o.line()),
                    },
                ));
            }
            if let Some(title) = title {
                let did = w.edit_change(change, Some(&title), None, &MarkerEdit::default());
                let facts = || h.code_host(&OPERATOR).and_then(|mut c| c.facts());
                out.push((
                    no,
                    match did {
                        Ok(_) => format!("titled #{no} {title}"),
                        Err(Outcome::Forbidden) if by_hand::shut(&facts()) => {
                            format!("left #{no} its title: the repository is public")
                        }
                        Err(o) => format!("failed #{no} {}", o.line()),
                    },
                ));
            }
        }
        (Ok(out), site::taken(PortName::CodeHost, &mut *w))
    })
    .await;
    match wrote {
        Ok(w) => lines.extend(w),
        Err(o) => lines.push((0, format!("failed #- {}", o.line()))),
    }
    // In the order of the pull requests read, each one's lines together.
    let order: Vec<u64> = f.pulls.iter().map(|p| p.change.no.get()).collect();
    lines.sort_by_key(|(no, _)| order.iter().position(|o| o == no).unwrap_or(usize::MAX));
    lines.into_iter().map(|(_, l)| l).collect()
}

/// A state mark as its label: one of [`queue::STATE_LABELS`].
fn label_of(m: &tehas_ports::Mark) -> &'static str {
    queue::STATE_MARKS
        .iter()
        .position(|s| s == m)
        .map_or("-", |i| queue::STATE_LABELS[i])
}

/// What opens a comment on GitHub.
const COMMENT: &str = "<!--";
/// pi-rukas's word for its handoff.
const WORD: &str = "pi-rukas:handoff";

/// What a handoff marker says: the issue it is of, as written when it is a
/// number written plainly, and its cap, None for `none` or one not given.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Handoff {
    issue: Option<u64>,
    cap: Option<String>,
}

/// The first handoff marker in `body`, None when there is none. One whose
/// issue is not followed by ` cap=` names no issue and no cap.
///
/// pi-rukas's handoff marker is not one of tehas's markers
/// (`host/markers.tsv` has no row for it), so a comment holding it reads
/// through the ports as text, the line kept in its body. Its reading is
/// industry's own, and the millwright keeps it here beside its readers, as
/// the millwright read it before the adapter did.
fn handoff(body: &str) -> Option<Handoff> {
    let open = format!("{COMMENT} {WORD} issue=");
    let at = body.find(&open)?;
    let rest = &body[at + open.len()..];
    let Some((number, rest)) = rest.split_once(" cap=") else {
        return Some(Handoff {
            issue: None,
            cap: None,
        });
    };
    let issue = number
        .parse::<u64>()
        .ok()
        .filter(|n| n.to_string() == number);
    let cap = rest
        .split_whitespace()
        .next()
        .filter(|c| *c != "none")
        .map(str::to_owned);
    Some(Handoff { issue, cap })
}

/// Whether `body` names pi-rukas's handoff anywhere, as a stopped cycle's
/// comment does.
pub(crate) fn names_handoff(body: &str) -> bool {
    body.contains(WORD)
}

/// The cap in one of the factory's comments on `issue`: pi-rukas's handoff
/// marker, as the millwright reads it above, or the words tehas's cycle
/// writes where it has no marker.
pub fn cap_of(body: &str, issue: u64) -> Option<String> {
    if let Some(h) = handoff(body) {
        return h.cap.filter(|_| h.issue == Some(issue));
    }
    let at = body.find(PROSE)? + PROSE.len();
    let (cap, _) = body[at..].split_once('`')?;
    (!cap.is_empty()).then(|| cap.to_owned())
}

/// How long ago `since` was, at `now`: `3h5m`, or `2d3h` past a day. None for a
/// time that does not read or has not come.
pub fn ago(since: &str, now: i64) -> Option<String> {
    let at = DateTime::parse_from_rfc3339(since).ok()?.timestamp();
    let seconds = now.checked_sub(at).filter(|s| *s >= 0)?;
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    Some(if days > 0 {
        format!("{days}d{hours}h")
    } else {
        format!("{hours}h{minutes}m")
    })
}

/// What a pull request's checks say. A read that was refused or cut short is
/// [`Checks::Unreadable`], never a pass: on one install GitHub answered a
/// check read with 403, and the line then looked like a green one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checks {
    /// Every check finished and none failed.
    Ok,
    /// A check failed, timed out, was cancelled or waits on an action.
    Failing,
    /// A check has not finished.
    Pending,
    /// The head has no check run and no status.
    None,
    Unreadable,
}

impl Checks {
    pub fn word(self) -> &'static str {
        match self {
            Checks::Ok => "ok",
            Checks::Failing => "failing",
            Checks::Pending => "pending",
            Checks::None => "none",
            Checks::Unreadable => "unreadable",
        }
    }
}

/// What the ports' answer of a head's checks says (`CodeHost::checks`:
/// its check runs and its status contexts). A failure is a failure,
/// whatever else is read; a check that ended in a word the ports do not
/// fold (`Conclusion::Unknown`), and an answer that did not read, is
/// [`Checks::Unreadable`], never a pass; a cancelled one fails, as 1.x
/// read every end but a success, a neutral one and a skip.
pub fn checks_of(got: &Got<tehas_ports::Checks>) -> Checks {
    let Ok(c) = got else {
        return Checks::Unreadable;
    };
    let ended = |r: &tehas_ports::Check, w: Conclusion| r.status == CheckStatus::Done(w);
    if c.overall == Overall::Fail || c.runs.iter().any(|r| ended(r, Conclusion::Cancelled)) {
        return Checks::Failing;
    }
    if c.runs
        .iter()
        .any(|r| matches!(r.status, CheckStatus::Done(Conclusion::Unknown)))
    {
        return Checks::Unreadable;
    }
    match c.overall {
        Overall::Pass => Checks::Ok,
        Overall::Pending => Checks::Pending,
        Overall::None => Checks::None,
        Overall::Fail => Checks::Failing,
        Overall::Unknown => Checks::Unreadable,
    }
}

/// What `industry-millwright stuck` prints for the factory `login`: its
/// open pull requests read ([`factorys`]), then the stuck ones
/// ([`stuck`]). None stuck is no line, and the verb exits 0; a read that
/// failed is the error, and the verb exits 2.
pub async fn stuck_of(
    site: &Arc<dyn Site>,
    said: &Said,
    login: &str,
    now: i64,
) -> Result<Vec<String>, String> {
    let found = factorys(site, said, login).await?;
    Ok(stuck(site, said, &found, now).await)
}

/// The factory's pull requests stopped by the rule, one line each, and one
/// for each whose state cannot be read. The cap and the time are what the
/// issue says, or `-`. For a stuck one alone its issue is read (its last
/// [`NOTES`] comments and its newest [`STOPS`] mark events) and its head's
/// checks; an issue that does not read leaves the cap and the time `-`.
pub async fn stuck(site: &Arc<dyn Site>, said: &Said, f: &Factorys, now: i64) -> Vec<String> {
    let mut lines = Vec::new();
    for p in &f.pulls {
        let no = p.change.no.get();
        let (number, issue) = match linked(p) {
            Ok(i) => i,
            Err(why) => {
                lines.push(format!("left #{no} {why}"));
                continue;
            }
        };
        if queue::mark_of(&issue.marks, &p.change.marks) != Mark::Halt {
            continue;
        }
        let key = issue.key.clone();
        let head = p.change.head_commit.clone();
        let read = site::pass(site, said, move |h| {
            let mut reports = Vec::new();
            let item = h.board(&OPERATOR).and_then(|mut b| {
                let got = b.work_item(&key, &stop_ask());
                reports.extend(site::taken(PortName::Board, &mut *b));
                got
            });
            let checks = h.code_host(&OPERATOR).and_then(|mut c| {
                let got = c.checks(&head, None);
                reports.extend(site::taken(PortName::CodeHost, &mut *c));
                got
            });
            (Ok((item, checks)), reports)
        })
        .await;
        let (item, checks) = match read {
            Ok(r) => r,
            Err(o) => (Err(o.clone()), Err(o)),
        };
        let (cap, since) = match &item {
            Ok(item) => {
                let cap = item
                    .ticket_comments()
                    .items
                    .iter()
                    .rev()
                    .filter(|c| site::same_account(c.author.as_ref(), &f.account))
                    .find_map(|c| cap_of(&c.body, number));
                let since = item
                    .ticket
                    .history
                    .items
                    .iter()
                    .filter(|e| e.what == Happened::Marked(STOP))
                    .filter_map(|e| e.at)
                    .next_back()
                    .map(|at| iso(at.secs()));
                (cap, since)
            }
            Err(_) => (None, None),
        };
        let since = since.as_deref();
        lines.push(format!(
            "stuck #{no} issue={number} cap={} draft={} checks={} since={} for={} {}",
            cap.as_deref().unwrap_or("-"),
            if p.change.draft { "yes" } else { "no" },
            checks_of(&checks).word(),
            since.unwrap_or("-"),
            since.and_then(|s| ago(s, now)).as_deref().unwrap_or("-"),
            p.change.title,
        ));
    }
    lines
}

/// How a stuck pull request's issue is read: its last [`NOTES`] comments
/// whole, and its newest [`STOPS`] mark events, so a busy history of
/// other kinds never pushes the stop out.
fn stop_ask() -> BoardAsk {
    let notes = NonZeroU32::new(NOTES).unwrap_or(NonZeroU32::MIN);
    let stops = NonZeroU32::new(STOPS).unwrap_or(NonZeroU32::MIN);
    let mut ask = BoardAsk::new(Depth::Last { notes });
    ask.history_by_kind = vec![(HappenedKind::Marked, Window::Last(stops))];
    ask
}

/// A time as GitHub and tehas write it: to the second, in UTC.
pub fn iso(secs: i64) -> String {
    DateTime::from_timestamp(secs, 0)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}
