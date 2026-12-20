//! Abandoned work (spec 2026-11-02, "Finding abandoned work"): a stopped
//! issue or a factory's pull request that nobody has touched for some hours.
//! The millwright's own activity does not count, so it cannot keep a ticket
//! looking fresh by touching it. GitHub is read by [`read`], through
//! tehas's ports as the operator (I4 slice 16), and industry's refresh asks
//! by [`asks`]; [`stale`] decides, with no network, clock or files.

use std::num::NonZeroU32;
use std::sync::Arc;

use chrono::DateTime;
use tehas_ports::{
    Account, At, Author, BoardAsk, Bound, ChangeAsk, ChangeFilter, ChangeItem, ChangeStates, Depth,
    Filter, Mark, Mergeable, NotMergeable, PortName, Site, State, TicketState, Window, WorkItem,
};
pub use wire::refreshes::{Ask, AskOutcome};

use crate::pulls::{ago, iso, open_on_cut};
use crate::site::{self, OPERATOR, Said};

/// The mark a handoff puts on an issue beside the stop.
pub const QUESTION: Mark = Mark::State(State::Question);
/// A refresh is queued or running.
pub const REFRESHING: Mark = Mark::State(State::Refreshing);
/// A run owns the issue.
pub const RUNNING: Mark = Mark::State(State::Running);
/// A cycle stopped on the issue.
pub const STOPPED: Mark = Mark::State(State::NeedsPerson);

/// The most stopped or questioned issues, and the most open pull requests,
/// a read takes: past it the read fails, never a short list.
pub const LIST_MAX: u32 = 100;

/// The open pull requests that close one issue a read takes for `also=`:
/// past it the read fails.
pub const SIBLINGS_MAX: u32 = 10;

/// The most hours a setting may give: a month.
pub const HOURS_MAX: u64 = 720;

/// How many comments and events are read per ticket. When every one is
/// the millwright's own, the last other activity is older than all of them.
pub const EVENTS: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Issue,
    Pull,
}

/// One touch of a ticket: who, by login as the line names it and by
/// account as the ignored are told, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touch {
    pub who: String,
    pub by: Option<Account>,
    pub at: String,
}

impl Touch {
    /// A touch by `by` at `at`; `-` for no account, as for a deleted one.
    pub fn new(by: Option<&Account>, at: At) -> Touch {
        Touch {
            who: by.map_or_else(|| "-".to_owned(), |a| a.login.as_str().to_owned()),
            by: by.cloned(),
            at: iso(at.secs()),
        }
    }
}

/// An open issue or pull request, as far as staleness goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub number: u64,
    pub title: String,
    /// When it was opened, and by whom: the floor of its activity.
    pub opened: Touch,
    /// Its touches, in any order.
    pub touches: Vec<Touch>,
    /// The comments or the events were cut at [`EVENTS`].
    pub cut: bool,
    /// Its own marks, and for a pull request its issue's too.
    pub marks: Vec<Mark>,
    /// For a pull request: the issue its branch names.
    pub issue: Option<u64>,
    /// For a pull request: its head commit.
    pub head: String,
    pub draft: bool,
    pub conflicting: bool,
    /// For a pull request: GitHub has not worked out whether it conflicts
    /// (`UNKNOWN`, or a word this reader does not know). It is then not
    /// [`Item::conflicting`] either, and never a takeover.
    pub mergeable_unknown: bool,
    /// For a pull request: whether the issue its branch names is open, or
    /// `None` when the pull request does not close it, so its state was not
    /// read. Work whose issue is closed has landed or is not wanted, and is
    /// never a takeover (tehas-industry#1114).
    pub issue_open: Option<bool>,
    /// For a pull request: the other open pull requests that close its issue.
    pub others: Vec<u64>,
}

fn seconds(at: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(at).ok().map(|t| t.timestamp())
}

impl Item {
    fn has(&self, mark: &Mark) -> bool {
        self.marks.contains(mark)
    }

    /// The newest touch by anyone not ignored, or None when none can be
    /// known: every touch read is ignored and the timeline was cut. The
    /// ignored are told by account, never by login.
    pub fn last(&self, ignore: &[Account]) -> Option<&Touch> {
        let counted = |t: &&Touch| !ignored(ignore, t);
        let newest = self
            .touches
            .iter()
            .chain(std::iter::once(&self.opened))
            .filter(counted)
            .filter_map(|t| seconds(&t.at).map(|s| (s, t)))
            .max_by_key(|(s, _)| *s)
            .map(|(_, t)| t);
        let all_ignored = !self.touches.is_empty() && self.touches.iter().all(|t| !counted(&t));
        if self.cut && all_ignored {
            return None;
        }
        newest
    }

    /// The millwright's newest touch, when it is newer than `last`: it has
    /// acted since anyone else did, and the ticket waits on someone else.
    pub fn acted(&self, ignore: &[Account], last: &Touch) -> Option<&Touch> {
        let after = seconds(&last.at)?;
        self.touches
            .iter()
            .filter(|t| ignored(ignore, t))
            .filter_map(|t| seconds(&t.at).map(|s| (s, t)))
            .filter(|(s, _)| *s > after)
            .max_by_key(|(s, _)| *s)
            .map(|(_, t)| t)
    }

    /// A conflict that is the millwright's to resolve. Industry asks the
    /// factory to refresh a conflicting pull request (tehas-industry#821),
    /// and `asks` are its asks from `industry status --json`. One the
    /// factory took or declined at this head at least `hours` before `now`,
    /// and that still conflicts, is one the refresh did not resolve, for a
    /// reason GitHub does not show: a refresh that parked, its cap, a changed
    /// body. Not while a refresh is queued, and not when another open pull
    /// request closes the issue: that one carries the work, a takeover's or
    /// a person's. With no ask at this head it is never a takeover: industry
    /// has not had its turn. Nor when the issue is closed: its work landed
    /// another way, or is not wanted, and the pull request is a person's to
    /// close (tehas-industry#1114).
    ///
    /// Industry asks only for a pull request whose issue carries
    /// `tehas:awaiting-merge` or `needs-human-attention` (and none of
    /// `tehas:running`, `tehas:millwright-escalated` or `tehas:plan`), so one
    /// whose issue carries neither, a `tehas:question` alone among them, is
    /// never a takeover: no ask is ever made for it.
    pub fn takeover(&self, asks: &[Ask], hours: u64, now: i64) -> bool {
        let bound = i64::try_from(hours.saturating_mul(3600)).unwrap_or(i64::MAX);
        self.kind == Kind::Pull
            && self.conflicting
            && self.issue_open == Some(true)
            && !self.has(&REFRESHING)
            && self.others.is_empty()
            && !self.head.is_empty()
            && asks.iter().any(|a| {
                a.pr == self.number
                    && a.head_sha == self.head
                    && a.answered()
                    && now.saturating_sub(a.since) >= bound
            })
    }
}

/// The items stale at `now`, one line each, oldest first:
///
/// ```text
/// stale issue #<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> <title>
/// stale pull #<n> issue=<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> draft=<yes|no> conflict=<yes|no|unknown> also=<n,...|-> closed=<yes|no|-> takeover=<yes|no> <title>
/// ```
///
/// An issue a run owns is not stale. `mw=` is the millwright's touch since
/// the last one by anyone else: it has acted, and acting again only repeats
/// it. `conflict=unknown`: GitHub has not worked it out. `also=` the other
/// open pull requests that close the issue. `closed=` whether that issue is
/// closed, `-` when the pull request does not close it.
/// `takeover=yes` is [`Item::takeover`] with `asks`. An item whose last
/// touch cannot be known is left out: a wrong `stale` would act on it.
pub fn stale(
    items: &[Item],
    asks: &[Ask],
    ignore: &[Account],
    hours: u64,
    now: i64,
) -> Vec<String> {
    let bound = i64::try_from(hours.saturating_mul(3600)).unwrap_or(i64::MAX);
    let mut found: Vec<(i64, String)> = Vec::new();
    for it in items {
        if it.has(&RUNNING) {
            continue;
        }
        let Some(last) = it.last(ignore) else {
            continue;
        };
        let Some(at) = seconds(&last.at) else {
            continue;
        };
        if now.saturating_sub(at) < bound {
            continue;
        }
        let age = ago(&last.at, now).unwrap_or_else(|| "-".to_owned());
        let mw = it.acted(ignore, last).map_or("-", |t| t.at.as_str());
        let yes = |b: bool| if b { "yes" } else { "no" };
        let line = match it.kind {
            Kind::Issue => format!(
                "stale issue #{} last={} by={} for={age} mw={mw} {}",
                it.number, last.at, last.who, it.title
            ),
            Kind::Pull => format!(
                "stale pull #{} issue={} last={} by={} for={age} mw={mw} draft={} conflict={} also={} closed={} takeover={} {}",
                it.number,
                it.issue.map_or("-".to_owned(), |n| n.to_string()),
                last.at,
                last.who,
                yes(it.draft),
                if it.mergeable_unknown {
                    "unknown"
                } else {
                    yes(it.conflicting)
                },
                if it.others.is_empty() {
                    "-".to_owned()
                } else {
                    it.others
                        .iter()
                        .map(u64::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                },
                it.issue_open.map_or("-", |open| yes(!open)),
                yes(it.takeover(asks, hours, now)),
                it.title
            ),
        };
        found.push((at, line));
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, l)| l).collect()
}

/// A count of hours from a setting: whole, 1 to [`HOURS_MAX`].
pub fn hours(text: &str) -> Result<u64, String> {
    match text.parse::<u64>() {
        Ok(h) if (1..=HOURS_MAX).contains(&h) && !text.starts_with('0') => Ok(h),
        _ => Err(format!(
            "the hours are whole, 1 to {HOURS_MAX}, not {text:?}"
        )),
    }
}

/// Whether `t` is by one of the ignored accounts.
fn ignored(ignore: &[Account], t: &Touch) -> bool {
    ignore.iter().any(|a| site::same_account(t.by.as_ref(), a))
}

fn last(n: u32) -> Window {
    Window::Last(NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN))
}

fn bound(n: u32) -> Bound {
    Bound::from(NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN))
}

/// How the stopped and questioned issues are read: their last [`EVENTS`]
/// comments and events, and the open pull requests that close each, so
/// one in review is told.
fn issues_ask() -> BoardAsk {
    let mut ask = BoardAsk::new(Depth::Last {
        notes: NonZeroU32::new(EVENTS).unwrap_or(NonZeroU32::MIN),
    });
    ask.history = Some(last(EVENTS));
    ask.changes = Some((ChangeStates::Open, last(SIBLINGS_MAX)));
    ask.filter = Filter {
        carrying_any: vec![STOPPED, QUESTION],
        ..Filter::default()
    };
    ask
}

/// An open issue in GitHub's answer, or None when an open pull request
/// closes it: it is in review, not stopped.
fn issue_item(w: &WorkItem) -> Option<Item> {
    if !w.changes.items.is_empty() {
        return None;
    }
    let d = &w.ticket.digest;
    let number = d.key.same_item()?.get();
    let notes = w.ticket_comments();
    let mut touches: Vec<Touch> = notes
        .items
        .iter()
        .map(|c| Touch::new(c.author.as_ref(), c.created))
        .collect();
    touches.extend(
        w.ticket
            .history
            .items
            .iter()
            .filter_map(|e| e.at.map(|at| Touch::new(e.by.as_ref(), at))),
    );
    if let Some(b) = w.blueprints.iter().find(|b| b.no.get() == number)
        && let Some(at) = b.edited
    {
        touches.push(Touch::new(b.editor.as_ref(), at));
    }
    Some(Item {
        kind: Kind::Issue,
        number,
        title: d.title.clone(),
        opened: Touch::new(d.author.as_ref(), d.created),
        touches,
        cut: notes.more || w.ticket.history.more,
        marks: d.marks.clone(),
        issue: None,
        head: String::new(),
        draft: false,
        conflicting: false,
        mergeable_unknown: false,
        issue_open: None,
        others: Vec::new(),
    })
}

/// A pull request of the factory's from a cycle's branch, with its
/// newest touches, its issue's marks and state, and the other open pull
/// requests that close that issue.
fn pull_item(p: &ChangeItem) -> Option<Item> {
    let c = &p.change;
    let number = queue::issue_of(c.head.as_str())?;
    let activity = p.activity.as_ref()?;
    let mut touches: Vec<Touch> = activity
        .items
        .iter()
        .map(|e| Touch::new(e.by.as_ref(), e.at))
        .collect();
    if let Some(at) = c.edited {
        touches.push(Touch::new(c.editor.as_ref(), at));
    }
    let mut marks = c.marks.clone();
    let mut issue_open = None;
    let mut others = Vec::new();
    if let Some((_, ticket)) = p.closing.iter().find(|(b, _)| b.no.get() == number) {
        if let Some(t) = ticket {
            marks.extend(t.marks.iter().cloned());
            issue_open = Some(t.state == TicketState::Open);
        }
        others = p
            .siblings
            .iter()
            .filter(|s| {
                s.closes
                    .iter()
                    .any(|r| matches!(r, tehas_ports::Ref::Here(n) if n.get() == number))
            })
            .map(|s| s.no.get())
            .filter(|n| *n != c.no.get())
            .collect();
    }
    let (conflicting, mergeable_unknown) = match c.merge_state {
        Mergeable::No(NotMergeable::Conflict) => (true, false),
        Mergeable::Yes | Mergeable::No(_) => (false, false),
        Mergeable::Unknown => (false, true),
    };
    Some(Item {
        kind: Kind::Pull,
        number: c.no.get(),
        title: c.title.clone(),
        opened: Touch::new(c.author.as_ref(), c.created),
        touches,
        cut: activity.more,
        marks,
        issue: Some(number),
        head: c.head_commit.as_str().to_owned(),
        draft: c.draft,
        conflicting,
        mergeable_unknown,
        issue_open,
        others,
    })
}

/// What [`stale`] reads, as the operator: the factory's account by
/// `login`, the ignored accounts by their logins (one GitHub has no
/// account of ignores nothing), the open issues carrying the stop or a
/// question that no open pull request closes, and the factory's open
/// pull requests from a cycle's branch, each with its newest [`EVENTS`]
/// events. Any list past [`LIST_MAX`], or an item that does not read,
/// fails the read: a half-read answer would hide what is stale.
pub async fn read(
    site: &Arc<dyn Site>,
    said: &Said,
    login: &str,
    ignore: &[String],
) -> Result<(Vec<Item>, Vec<Account>), String> {
    let factory_login = login.to_owned();
    let factory = site::pass(site, said, move |h| {
        site::factory_account(h, &factory_login)
    })
    .await
    .map_err(|o| site::failed(&format!("the factory's login {login}"), &o))?;
    let logins = ignore.to_vec();
    let ignored = site::pass(site, said, move |h| {
        let mut who = match h.identity(&OPERATOR) {
            Ok(w) => w,
            Err(o) => return (Err(o), Vec::new()),
        };
        let mut found = Vec::new();
        let mut got = Ok(());
        for l in &logins {
            // As given, never folded: `<slug>[bot]` names the App's bot.
            match who.account_by_login(&tehas_ports::Login::new(l.as_str())) {
                Ok(a) => found.push(a),
                // Said, never skipped silently: its touches all count.
                Err(tehas_ports::Outcome::NotFound) => {
                    eprintln!(
                        "industry-millwright: --ignore {l}: GitHub has no such account; its touches count"
                    );
                }
                Err(o) => {
                    got = Err(o);
                    break;
                }
            }
        }
        (got.map(|()| found), site::taken(PortName::Identity, &mut *who))
    })
    .await
    .map_err(|o| site::failed("the ignored logins", &o))?;
    let issues = site::pass(site, said, |h| {
        let mut board = match h.board(&OPERATOR) {
            Ok(b) => b,
            Err(o) => return (Err(o), Vec::new()),
        };
        let got = board.open_work(&issues_ask(), bound(LIST_MAX));
        (got, site::taken(PortName::Board, &mut *board))
    })
    .await
    .map_err(|o| site::failed("the stopped and questioned issues", &o))?;
    let mut found = Vec::new();
    for (key, item) in issues.items.into_items() {
        let item = item.map_err(|o| site::failed(&format!("issue {key:?}"), &o))?;
        found.extend(issue_item(&item));
    }
    let author = factory.id.clone();
    let pulls = site::pass(site, said, move |h| {
        let mut board = match h.board(&OPERATOR) {
            Ok(b) => b,
            Err(o) => return (Err(o), Vec::new()),
        };
        let ask = ChangeAsk {
            filter: ChangeFilter {
                author: author.map(Author::Account),
                ..ChangeFilter::default()
            },
            files: None,
            closing: true,
            siblings: Some(bound(SIBLINGS_MAX)),
            activity: Some(last(EVENTS)),
        };
        let (got, mut reports) = open_on_cut(
            board.as_mut(),
            h,
            ask,
            bound(LIST_MAX),
            ("the open pull requests", "said stale"),
        );
        reports.extend(site::taken(PortName::Board, &mut *board));
        (Ok(got), reports)
    })
    .await
    .map_err(|o| site::failed("the open pull requests", &o))??;
    for p in pulls.into_iter() {
        if site::same_account(p.change.author.as_ref(), &factory)
            && let Some(it) = pull_item(&p)
        {
            found.push(it);
        }
    }
    Ok((found, ignored))
}

/// The refresh asks of `factory` in `snapshot`, what `industry status
/// --json` prints. A snapshot that does not read, or does not name the
/// factory, is an error: no ask read is no takeover, never a guess.
pub fn asks(snapshot: &str, factory: &str) -> Result<Vec<Ask>, String> {
    let s: wire::View =
        serde_json::from_str(snapshot).map_err(|e| format!("industry status --json: {e}"))?;
    s.pools
        .into_iter()
        .flat_map(|p| p.factories)
        .find(|f| f.name == factory)
        .map(|f| f.refreshes.asks)
        .ok_or_else(|| format!("industry status --json names no factory {factory:?}"))
}
