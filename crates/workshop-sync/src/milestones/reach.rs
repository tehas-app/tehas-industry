//! The milestones' reads and writes of GitHub, on tehas's ports (I4 slice
//! 19): what 1.x's `Forge` did over its own client, each call one pass of
//! the seam's `blocking` under `WORKSHOP_MILESTONES`, its handles made in it
//! and dropped with it, so no task shares one and none is called on a
//! runtime thread. The decisions stay pure in `queue::milestone` and
//! `queue::release`; what comes back here is the milestones' own shapes,
//! and a failure is said in our words (`open_work::outcome_says`), never
//! GitHub's.
//!
//! - The milestones are the tickets port's targets (`Tickets::targets`),
//!   each one's number read by the adapter (`milestone_of`); one
//!   that names no number fails the read. The tags are `CodeHost::tags`.
//!   Neither is ever read short: past the bound the read fails.
//! - The tickets closed since a time are `Board::closed_work`; those of a
//!   milestone `Board::target_work`, every one of them read or the read
//!   fails, so a release never lists short.
//! - A milestone is made with `TicketWrites::new_target`, renamed, opened
//!   and closed with `edit_target` (a rename with an open or a close is
//!   two edits, the rename first), and a ticket put in one with
//!   `set_target`.
//! - The bump is `CodeHostWrites::propose` with `Takeover::SameShape` of
//!   its title: the same press twice answers the same pull request, and a
//!   branch that holds one commit of that title over the default branch's
//!   history is taken over whoever wrote it, once no open pull request
//!   uses it. Its state is `CodeHost::changes` of its number alone (the
//!   digest, never its files, reviews or comments), with the default branch
//!   beside it (`CodeHost::facts`), its checks `CodeHost::checks`; it is
//!   merged with `merge(head, MergeHow::Merge)`, closed with
//!   `close_change`, and its merge commit tagged with `tag`.
//!
//! Who writes: the factory's account (`Actor::Ours(Scope::Full)`) through
//! the factory's queue site for the pass, and a person
//! (`Actor::Person(key)`) through the ticket pages' site for a press, as
//! the ticket page's own press does. Reads are the factory's account's,
//! through the site of the pass or the press.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::sync::Arc;

use port_site::{
    callers::WORKSHOP_MILESTONES,
    pass::{Handles, blocking},
    targets::milestone_of,
};
use queue::milestone::{Closed, Version, parse_title};
use queue::ticket;
use tehas_ports::{
    Account, AccountKind, Actor, Applied, At, Blobs, BoardAsk, Body, Bound, Branch, ChangeFilter,
    ChangeNo, ChangeState, ChangeStates, CloseReason, CommitId, Depth, Got, Happened, HappenedKind,
    Lost, MergeHow, Mergeable, NewChange, Outcome, Overall, PersonKey, Proposal, ProposalPart,
    Refusal, RepoPath, Rev, Scope, Sent, Sha256, Site, Standing, Sum, TagName, Takeover,
    TargetEdit, TargetId, TicketEvent, TicketKey, TicketState, Tickets, Took, Unread, Window,
    WorkItem,
};

use super::filling::{Event, Planned, Why};
use super::{Base, Bump, Epic, Held, InRelease, Merge, Milestone, Opened, READ_MARGIN, sort_of};
use crate::holders::{self, Shut};
use crate::open_work::{self, QueueSite, outcome_says};
use crate::whose_text::Epics;

/// Who the reads are made as: the factory's account, whole, as 1.x's
/// installation token read.
const READER: Actor = Actor::Ours(Scope::Full);

/// The most tickets one read of a milestone, or of the closed ones, takes:
/// ten pages of a hundred, as 1.x's lists read. Past it the read fails,
/// never a short list; for the closed ones a shorter one is made (`closed`).
const TICKETS_MAX: u32 = 1000;

/// How many shorter reads look for where one read of the closed tickets fits,
/// each halving the time in question: to half an hour in five days.
const SHORTER_READS: u32 = 8;

/// The open changes that close a ticket the release rules read, as 1.x's
/// five. More make that ticket's read fail, so the release waits.
const CLOSERS: NonZeroU32 = NonZeroU32::new(5).unwrap();

/// The most bytes of a release file read: a version file is small.
const FILE_MAX: u64 = 1 << 20;

/// What [`Reach::may_write`] asks, as its failure says it.
pub(super) const MAY_WRITE: &str = "whether the person may write to the repository";

/// The one change a bump's read asks for. The read is its digest alone,
/// never its files, reviews or comments, so a bump that has many of them
/// reads as 1.x's `GET /pulls/{n}` did. The digest is cut only past the
/// adapter's page of its labels or of the tickets it closes (100 each, and
/// a bump has neither); a cut read fails closed: the pass keeps the last
/// view, and Release is refused, each said as `pull request #N: more than
/// the read takes`.
const ONE_CHANGE: u32 = 1;

/// How many of a ticket's moves between milestones are read, the newest.
const MOVES: NonZeroU32 = NonZeroU32::new(50).unwrap();

/// A failed read or write of the milestones' GitHub: what to say, in our
/// words, the port's outcome when one gave it, and whose sign-in it was, so
/// a press can tell a person whose sign-in GitHub no longer takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Failed {
    pub(super) said: String,
    pub(super) outcome: Option<Outcome>,
    /// A part of the write was made before the one that failed.
    pub(super) begun: bool,
    /// GitHub no longer takes the sign-in of the person the call was made as.
    /// The App's own refusal is never one.
    pub(super) signed_out: bool,
}

impl Failed {
    /// What a call as the App failed on.
    fn of(what: &str, o: Outcome) -> Failed {
        Failed {
            said: outcome_says(what, &o),
            outcome: Some(o),
            begun: false,
            signed_out: false,
        }
    }

    pub(super) fn said(said: impl Into<String>) -> Failed {
        Failed {
            said: said.into(),
            outcome: None,
            begun: false,
            signed_out: false,
        }
    }
}

impl Failed {
    /// Whether something of what was asked may be on GitHub: a part of it was
    /// made, or no answer that reads came to what was sent.
    pub(super) fn may_be_done(&self) -> bool {
        self.begun
            || match &self.outcome {
                Some(Outcome::Unavailable { sent, .. }) => *sent != Sent::No,
                Some(Outcome::Unread(_)) => true,
                _ => false,
            }
    }

    /// Whose failure this is: what a pass over many tickets goes by.
    pub(super) fn heap(&self) -> Heap {
        let Some(o) = &self.outcome else {
            return Heap::Site;
        };
        match o {
            _ if o.sites_fault() => Heap::Site,
            // Nobody can act until the App is signed in again.
            Outcome::SignedOut => Heap::Site,
            Outcome::Forbidden => Heap::App(Why::NotAllowed),
            Outcome::Refused(Refusal::ReadOnly | Refusal::Unsupported) => Heap::App(Why::Refused),
            // The ticket itself was read: this is the milestone.
            Outcome::NotFound => Heap::App(Why::Changed),
            Outcome::Refused(_) => Heap::Ticket(Why::Refused),
            Outcome::Conflict(_) => Heap::Ticket(Why::Changed),
            _ => Heap::Ticket(Why::Unread),
        }
    }

    /// What failed in a clause without what was asked, for a sentence of
    /// the caller's own.
    pub(super) fn clause(&self) -> String {
        self.outcome.as_ref().map_or_else(
            || self.said.clone(),
            |o| open_work::outcome_clause(o, open_work::Speaker::Operator),
        )
    }
}

impl From<Failed> for String {
    fn from(f: Failed) -> String {
        f.said
    }
}

/// Who a write is made as: the factory's account, or a person by the key
/// their user token is lent under by the workshop. No token
/// crosses here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum By {
    App,
    Person(PersonKey),
}

impl By {
    /// What a write as this actor failed on: a person's sign-in GitHub no
    /// longer takes is said as theirs, not the App's.
    fn failed(&self, what: &str, o: Outcome) -> Failed {
        match (self, &o) {
            (By::Person(_), Outcome::SignedOut) => Failed {
                said: format!(
                    "{what}: {} no longer takes the sign-in of the person who pressed",
                    port_site::entry::label()
                ),
                outcome: Some(o),
                begun: false,
                signed_out: true,
            },
            _ => Failed::of(what, o),
        }
    }
}

/// The sites one pass or press reaches GitHub through.
pub(super) struct Reach {
    queue: QueueSite,
    person: Option<Arc<dyn Site>>,
    /// A person's press: its reads go through the person's site too.
    pressing: bool,
}

impl Reach {
    /// The pass's, through the factory's queue site alone.
    pub(super) fn pass(sites: &super::Sites) -> Reach {
        Reach {
            queue: sites.queue.clone(),
            person: sites.person.clone(),
            pressing: false,
        }
    }

    /// A person's press's, through the ticket pages' site.
    pub(super) fn press(sites: &super::Sites) -> Reach {
        Reach {
            pressing: true,
            ..Reach::pass(sites)
        }
    }

    /// The site reads go through.
    fn reads(&self) -> Arc<dyn Site> {
        match (&self.person, self.pressing) {
            (Some(p), true) => Arc::clone(p),
            _ => Arc::clone(&self.queue.site),
        }
    }

    /// The site and actor a write by `by` goes through.
    fn writes(&self, by: &By) -> Result<(Arc<dyn Site>, Actor), Failed> {
        match by {
            By::App => Ok((self.reads(), Actor::Ours(Scope::Full))),
            By::Person(key) => match &self.person {
                Some(p) => Ok((Arc::clone(p), Actor::Person(key.clone()))),
                None => Err(Failed::said("no site takes a person's press here")),
            },
        }
    }

    /// One pass of `blocking` on the reads' site.
    async fn read<T, F>(&self, what: &str, pass: F) -> Result<T, Failed>
    where
        T: Send + 'static,
        F: FnOnce(&Handles) -> Got<T> + Send + 'static,
    {
        blocking(&self.reads(), WORKSHOP_MILESTONES, pass)
            .await
            .map_err(|o| Failed::of(what, o))
    }

    /// Every milestone, open and closed: the project's targets, each one's
    /// number the adapter's.
    pub(super) async fn milestones(&self) -> Result<Vec<Milestone>, Failed> {
        let targets = self
            .read("the milestones' read", |h| {
                h.tickets(&READER)?.targets(tehas_ports::ALL_MAX)
            })
            .await?;
        targets
            .into_items()
            .into_iter()
            .map(|t| {
                let number = milestone_of(&t.id).ok_or_else(|| {
                    Failed::of(
                        "the milestones' read",
                        Outcome::Unread(tehas_ports::Unread::Malformed),
                    )
                })?;
                Ok(Milestone {
                    number,
                    title: t.title,
                    open: t.open,
                    open_issues: u64::from(t.open_count),
                    closed_issues: u64::from(t.closed_count),
                    due: t.due.map(At::secs),
                })
            })
            .collect()
    }

    /// The project's tags, by name.
    pub(super) async fn tags(&self) -> Result<Vec<String>, Failed> {
        let tags = self
            .read("the tags' read", |h| {
                h.code_host(&READER)?.tags(tehas_ports::ALL_MAX)
            })
            .await?;
        Ok(tags
            .into_items()
            .into_iter()
            .map(|t| t.name.as_str().to_owned())
            .collect())
    }

    /// The open epics, through the queue site as the sync reads them
    /// (`open_work::open_work`): a read at most `max_age` seconds old, 0 for
    /// one made now, which a press acts on.
    /// With them, what the read made of their texts. A ticket that did
    /// not read fails the read: the milestones never place a release on epics
    /// they could not all see.
    pub(super) async fn epics(
        &self,
        max_age: i64,
        allowed: &BTreeSet<String>,
    ) -> Result<(Vec<Epic>, Epics), Failed> {
        let (work, _) = open_work::open_work(&self.queue, max_age)
            .await
            .map_err(|o| Failed::of("the epics' read", o))?;
        let (mut items, unread) = open_work::split_work(&work);
        if let Some((n, o)) = unread.into_iter().next() {
            return Err(Failed::of(&format!("the epics' read of #{n}"), o));
        }
        let judged = holders::judge(&self.queue, &items, allowed, net::now()).await;
        let mut texts = Epics::default();
        for item in &mut items {
            texts.settle(item, &judged, allowed);
        }
        Ok((open_work::epics_of(&items), texts))
    }

    /// The tickets closed since `since`, seconds since the epoch, as the
    /// milestones read them, each with its author, and the time they are read
    /// from: every one, or the read fails. Past what one read takes the port
    /// gives none, so shorter reads look for the earliest time, up to `now`,
    /// that one does take, and the log says that the older ones are left out.
    async fn closed(&self, since: i64, now: i64) -> Result<(Vec<Closed>, Authors, i64), Failed> {
        let what = "the closed tickets' read";
        let (mut from, mut fits, mut got) = (since, now.max(since), Vec::new());
        let mut cut = since;
        for _ in 0..=SHORTER_READS {
            let read = self.read(what, move |h| {
                h.board(&READER)?
                    .closed_work(&plain_ask(), At::new(from), tickets_bound())
            });
            match read.await {
                Ok(all) => (fits, got) = (from, all.into_items()),
                Err(f) if f.outcome == Some(Outcome::Unread(Unread::Cut)) => cut = from,
                Err(f) => return Err(f),
            }
            if fits == since {
                break;
            }
            from = cut + (fits - cut) / 2;
        }
        if fits > since {
            let from = crate::flow::stamp(fits);
            eprintln!(
                "industry-workshop: more than {TICKETS_MAX} closed tickets to read: those closed \
                 before {from} are left out and join no milestone on their own"
            );
        }
        let (mut out, mut authors) = (Vec::new(), Authors::new());
        for item in every(what, got)? {
            let (Some(number), Some(closed_at)) = (number_of(&item), item.ticket.closed) else {
                continue;
            };
            let kind = item
                .ticket
                .digest
                .kind
                .as_ref()
                .and_then(crate::fields::kind_name);
            out.push(Closed {
                number,
                title: item.ticket.digest.title.clone(),
                issue_type: kind,
                completed: done(&item),
                is_epic: open_work::is_epic(&item),
                in_milestone: item.ticket.digest.target.is_some(),
                closed_at: closed_at.secs(),
            });
            authors.insert(number, item.ticket.digest.author);
        }
        Ok((out, authors, fits))
    }

    /// Of the tickets closed since `from` those that join the current
    /// milestone (`ms::joins`, after `since`): who wrote or closed it may
    /// write (`whose_text`), or a merged change or a commit closed it. With
    /// them, what becomes the pass's `read_from`: `now`, or, while some wait
    /// for the next pass to be asked about, where this read began (none for
    /// `since`). When older ones were left out it is never before that, so
    /// the next pass does not read them again. None when one cannot be told
    /// of, so that nothing moves.
    pub(super) async fn joined(
        &self,
        (from, since, now): (i64, i64, i64),
        allowed: &BTreeSet<String>,
    ) -> Result<Option<(Vec<u64>, Option<i64>)>, Failed> {
        let (closed, authors, fits) = self.closed(from, now).await?;
        let mut joins = queue::milestone::joins(&closed, since);
        let author = |n: &u64| authors.get(n).and_then(Option::as_ref);
        let who = joins.iter().filter_map(|n| ticket::person(author(n)));
        let judged = holders::standings(&self.queue, who.collect(), allowed, net::now()).await;
        let own = |n: &u64| judged.wrote(author(n), allowed).0;
        let left = closed.iter().filter(|c| joins.contains(&c.number));
        let left = left.filter(|c| own(&c.number) != Some(true));
        let left: BTreeMap<u64, i64> = left.map(|c| (c.number, c.closed_at)).collect();
        let Some(shut) = holders::closers(&self.queue, &left).await else {
            return Ok(None);
        };
        let who = shut.values().filter_map(|s| match s {
            Shut::By(a) => ticket::person(Some(a)),
            _ => None,
        });
        let judged = holders::standings(&self.queue, who.collect(), allowed, net::now()).await;
        let mut unknown = false;
        joins.retain(|n| {
            let counts = match shut.get(n) {
                Some(Shut::Change) => Some(true),
                // An author who is not known stays so beside a closer who may
                // not.
                Some(Shut::By(a)) => match judged.wrote(Some(a), allowed).0 {
                    Some(true) => Some(true),
                    closer => own(n).and(closer),
                },
                Some(Shut::Unsaid) => own(n),
                None => Some(!left.contains_key(n)),
            };
            unknown |= counts.is_none();
            counts == Some(true)
        });
        let later = left.keys().any(|n| !shut.contains_key(n));
        // A start later than `since` never goes back: those before it were
        // settled or left out.
        let kept = (fits > since).then_some(fits + READ_MARGIN);
        let next = if later { kept } else { kept.max(Some(now)) };
        Ok((!unknown).then_some((joins, next)))
    }

    /// Every ticket of milestone `m`, read with `ask`: each must read.
    async fn of_milestone(&self, m: u64, ask: BoardAsk) -> Result<Vec<WorkItem>, Failed> {
        let what = "the milestone's tickets' read";
        let target = TargetId::new(m.to_string());
        let got = self
            .read(what, move |h| {
                h.board(&READER)?
                    .target_work(&ask, &target, tickets_bound())
            })
            .await?;
        every(what, got.into_items())
    }

    /// The tickets milestone `m` holds closed as done, each with its kind
    /// of change.
    pub(super) async fn closed_held(&self, m: u64) -> Result<Vec<Held>, Failed> {
        Ok(self
            .of_milestone(m, plain_ask())
            .await?
            .iter()
            .filter(|i| done(i))
            .filter_map(|i| {
                let title = i.ticket.digest.title.clone();
                Some(Held {
                    issue: number_of(i)?,
                    kind: sort_of(kind_of(i).as_deref(), &title),
                    title,
                })
            })
            .collect())
    }

    /// Every ticket milestone `m` holds, open and closed, as the release
    /// rules read them: what industry decides a release on.
    pub(super) async fn members(&self, m: u64) -> Result<Vec<InRelease>, Failed> {
        let mut ask = plain_ask();
        ask.changes = Some((ChangeStates::Open, Window::Last(CLOSERS)));
        Ok(self
            .of_milestone(m, ask)
            .await?
            .iter()
            .filter_map(|i| {
                let title = i.ticket.digest.title.clone();
                Some(InRelease {
                    issue: number_of(i)?,
                    kind: sort_of(kind_of(i).as_deref(), &title),
                    title,
                    open: i.ticket.digest.state == TicketState::Open,
                    completed: done(i),
                    open_pull: i
                        .changes
                        .items
                        .iter()
                        .find(|c| c.state == ChangeState::Open)
                        .map(|c| c.no.get()),
                })
            })
            .collect())
    }

    /// One write by `by` through its site, under `WORKSHOP_MILESTONES`.
    async fn write<T, F>(&self, by: &By, what: &str, pass: F) -> Result<T, Failed>
    where
        T: Send + 'static,
        F: FnOnce(&Handles, &Actor) -> Got<T> + Send + 'static,
    {
        let (site, actor) = self.writes(by)?;
        blocking(&site, WORKSHOP_MILESTONES, move |h| pass(h, &actor))
            .await
            .map_err(|o| by.failed(what, o))
    }

    /// Whether the person of `key` may write to the repository, asked now:
    /// their own account as the person, then its standing as the factory. None
    /// where the site has a word for the standing that does not read: what the
    /// person writes themselves is then the site's to judge. No answer is a
    /// failure, and only a refused sign-in of the person's own is one of
    /// theirs.
    pub(super) async fn may_write(&self, key: &PersonKey) -> Result<Option<bool>, Failed> {
        let what = MAY_WRITE;
        let by = By::Person(key.clone());
        let me = move |h: &Handles, a: &Actor| h.identity(a)?.me();
        let me = self.write(&by, what, me).await?;
        let Some(id) = me.id else {
            return Ok(Some(false));
        };
        let (site, _) = self.writes(&by)?;
        let standing = blocking(&site, WORKSHOP_MILESTONES, move |h| {
            h.identity(&READER)?.standing(&id)
        });
        match standing.await {
            Ok(standing) => Ok(Some(standing >= Standing::Write)),
            Err(Outcome::NotFound) => Ok(Some(false)),
            Err(Outcome::Unread(_)) => Ok(None),
            Err(o) => Err(Failed::said(outcome_says(what, &o))),
        }
    }

    /// Makes an open milestone titled `title`, as `by`.
    pub(super) async fn make(&self, by: &By, title: &str) -> Result<(), Failed> {
        let title = title.to_owned();
        self.write(by, "a new milestone", move |h, a| {
            h.ticket_writes(a)?.new_target(&title, None).map(|_| ())
        })
        .await
    }

    /// Renames milestone `m`, then opens or closes it, as `by`: two edits,
    /// the rename first, so a pass between them reads it renamed.
    pub(super) async fn edit(
        &self,
        by: &By,
        m: u64,
        title: Option<&str>,
        open: Option<bool>,
    ) -> Result<(), Failed> {
        let what = format!("a change of milestone {m}");
        if let Some(t) = title {
            let edit = TargetEdit::Retitle(t.to_owned());
            self.write(by, &what, move |h, a| {
                h.ticket_writes(a)?
                    .edit_target(&TargetId::new(m.to_string()), &edit)
            })
            .await?;
        }
        if let Some(o) = open {
            let edit = if o {
                TargetEdit::Reopen
            } else {
                TargetEdit::Close
            };
            let done = if title.is_some() {
                " after its rename"
            } else {
                ""
            };
            self.write(by, &format!("{what}{done}"), move |h, a| {
                h.ticket_writes(a)?
                    .edit_target(&TargetId::new(m.to_string()), &edit)
            })
            .await?;
        }
        Ok(())
    }

    /// Puts ticket `issue` in milestone `m`, as `by`.
    pub(super) async fn set(&self, by: &By, issue: u64, m: u64) -> Result<(), Failed> {
        let what = format!("the milestone of #{issue}");
        let key = ticket_key(issue).ok_or_else(|| Failed::of(&what, Outcome::NotFound))?;
        self.write(by, &what, move |h, a| {
            h.ticket_writes(a)?
                .set_target(&key, Some(&TargetId::new(m.to_string())))
        })
        .await
    }

    /// Puts ticket `issue` in milestone `m`, as the App, when it is still in
    /// the release `was` that the pass read it in, none for a ticket in no
    /// open milestone, or a closed one in none at all. One that is not is left alone, and the release it is
    /// in now is given, none when that is no release.
    ///
    /// It is read right before the write, through the same handle. The code
    /// host has no write that asks for the milestone as it was, so what a
    /// person sets between these two requests is still written over.
    pub(super) async fn move_from(
        &self,
        was: Option<Version>,
        issue: u64,
        m: u64,
    ) -> Result<Result<(), Option<Version>>, Failed> {
        let what = format!("the milestone of #{issue}");
        let key = ticket_key(issue).ok_or_else(|| Failed::of(&what, Outcome::NotFound))?;
        self.write(&By::App, &what, move |h, a| {
            let mut tickets = h.ticket_writes(a)?;
            let read = tickets.several(std::slice::from_ref(&key)).pop();
            let read = match read.map(|(_, got)| got) {
                // Gone since the queue was read: nothing to place.
                None | Some(Err(Outcome::NotFound)) => return Ok(Err(None)),
                Some(got) => got?,
            };
            // A closed ticket belongs to a closed release as well.
            let closed = read.state != TicketState::Open;
            let open = read.target.filter(|t| closed || t.open != Some(false));
            let now = open.map(|t| parse_title(&t.title).map(|(v, _)| v.milestone()));
            let same = match now {
                None => was.is_none(),
                Some(v) => v.is_some() && v == was.map(|w| w.milestone()),
            };
            if !same {
                return Ok(Err(now.flatten()));
            }
            let to = TargetId::new(m.to_string());
            tickets.set_target(&key, Some(&to)).map(Ok)
        })
        .await
    }

    /// Why ticket `issue` of the backlog stays there and does not go into milestone `m`,
    /// if it does ([`taken_back`]). One that is gone does not.
    pub(super) async fn taken_back(
        &self,
        issue: u64,
        m: u64,
        planned: Option<Planned>,
    ) -> Result<Option<Why>, Failed> {
        let what = format!("the milestones #{issue} was in");
        let key = ticket_key(issue).ok_or_else(|| Failed::of(&what, Outcome::NotFound))?;
        self.read(&what, move |h| {
            match moves(&mut *h.tickets(&READER)?, &key) {
                Err(Outcome::NotFound) => Ok(None),
                got => got.map(|took| taken_back(&took, planned.as_ref(), m)),
            }
        })
        .await
    }

    /// [`Reach::set`] of a move that a plan of Auto release makes, with the code host's
    /// event of it, for [`taken_back`] to know it by. None where the event cannot be told
    /// from what else happened to the ticket; the move is made all the same.
    pub(super) async fn set_planned(
        &self,
        by: &By,
        issue: u64,
        m: u64,
    ) -> Result<Option<Event>, Failed> {
        let what = format!("the milestone of #{issue}");
        let key = ticket_key(issue).ok_or_else(|| Failed::of(&what, Outcome::NotFound))?;
        self.write(by, &what, move |h, a| {
            let mut tickets = h.ticket_writes(a)?;
            let before = moves(&mut *tickets, &key).ok();
            let to = TargetId::new(m.to_string());
            tickets.set_target(&key, Some(&to))?;
            let after = moves(&mut *tickets, &key).ok();
            Ok(before.zip(after).and_then(|(b, a)| own_event(&b, &a, &to)))
        })
        .await
    }

    /// Puts ticket `issue` of the backlog `from` in milestone `m`, as the App. Its moves
    /// and then the milestone it is in are read right before the write, through the same
    /// handle: one that a person took out of a milestone stays, and so does one that is
    /// not in the backlog. `epic`, where the ticket is a part of one, is read with it: one
    /// that is not in `m` keeps the part out. The code host has no write that asks for the
    /// milestone as it was, so what a person sets between that read and the write is
    /// written over.
    pub(super) async fn out_of_backlog(
        &self,
        from: Version,
        issue: u64,
        m: u64,
        planned: Option<Planned>,
        epic: Option<u64>,
    ) -> Result<Turn, Failed> {
        let what = format!("the milestone of #{issue}");
        let key = ticket_key(issue).ok_or_else(|| Failed::of(&what, Outcome::NotFound))?;
        let epic = epic.and_then(ticket_key);
        self.write(&By::App, &what, move |h, a| {
            let stays = |why| Ok(Turn::Stays(why));
            let mut tickets = h.ticket_writes(a)?;
            let took = match moves(&mut *tickets, &key) {
                Err(Outcome::NotFound) => return stays(Why::Gone),
                got => got?,
            };
            let to = TargetId::new(m.to_string());
            let asked: Vec<TicketKey> = epic.iter().chain([&key]).cloned().collect();
            let mut read = tickets.several(&asked);
            let mut of = |key: &TicketKey| {
                let at = read.iter().position(|(k, _)| k == key)?;
                Some(read.swap_remove(at).1)
            };
            if let Some(epic) = &epic {
                let stands = match of(epic) {
                    None | Some(Err(Outcome::NotFound)) => None,
                    Some(got) => got?.target,
                };
                if stands.is_none_or(|t| t.id != to) {
                    return stays(Why::EpicOut);
                }
            }
            let read = match of(&key) {
                None | Some(Err(Outcome::NotFound)) => return stays(Why::Gone),
                Some(got) => got?,
            };
            if read.state != TicketState::Open {
                return stays(Why::Closed);
            }
            let target = read.target.filter(|t| t.open != Some(false));
            if target.as_ref().is_some_and(|t| t.id == to) {
                return Ok(Turn::In { now: false });
            }
            let version = target.and_then(|t| parse_title(&t.title));
            if version.is_none_or(|(v, _)| v.milestone() != from.milestone()) {
                return stays(Why::Moved);
            }
            if let Some(why) = taken_back(&took, planned.as_ref(), m) {
                return stays(why);
            }
            tickets.set_target(&key, Some(&to))?;
            Ok(Turn::In { now: true })
        })
        .await
    }

    /// The default branch, its head and `paths` as they are there.
    pub(super) async fn base(&self, paths: &[String]) -> Result<Base, Failed> {
        let asked: Vec<(String, RepoPath)> = paths
            .iter()
            .map(|p| {
                RepoPath::new(p.clone())
                    .map(|r| (p.clone(), r))
                    .map_err(|_| Failed::said(format!("{p} is not a path in the project")))
            })
            .collect::<Result<_, _>>()?;
        let read = self
            .read("the default branch's read", move |h| {
                let mut c = h.code_host(&READER)?;
                let branch = c.facts()?.default_branch;
                let head = c.branch(&branch)?;
                let mut files = Vec::new();
                if let Some(head) = &head {
                    for (p, r) in &asked {
                        files.push((p.clone(), c.file(r, &Rev::Commit(head.clone()), FILE_MAX)));
                    }
                }
                Ok((branch, head, files))
            })
            .await?;
        let (branch, head, files) = read;
        let head = head.ok_or_else(|| {
            Failed::said(format!(
                "the default branch {} is not there",
                branch.as_str()
            ))
        })?;
        let mut out = Vec::new();
        for (p, got) in files {
            let bytes = got.map_err(|o| Failed::of(&format!("the file {p}"), o))?;
            let text = String::from_utf8(bytes)
                .map_err(|_| Failed::said(format!("{p}: not UTF-8 text")))?;
            out.push((p, text));
        }
        Ok(Base {
            branch: branch.as_str().to_owned(),
            sha: head.as_str().to_owned(),
            files: out,
        })
    }

    /// Opens `bump` from `base`'s head as `by`: one `propose`, idempotent
    /// by its inputs. A bump short of its pull request says how far it got,
    /// and the next press of the same bump finishes it.
    pub(super) async fn propose(
        &self,
        by: &By,
        base: &Base,
        bump: &Bump,
    ) -> Result<Opened, Failed> {
        let what = "the version bump";
        let p = proposal(base, bump)?;
        let files = Files::of(&bump.files);
        let (site, actor) = self.writes(by)?;
        let got = blocking(&site, WORKSHOP_MILESTONES, move |h| {
            let mut w = h.code_host_writes(&actor)?;
            Ok(w.propose(&p, &files))
        })
        .await
        .map_err(|o| by.failed(what, o))?;
        match got {
            Ok(done) => Ok(Opened {
                number: done.change.id.get(),
                head: Some(done.head.as_str().to_owned()),
                url: Some(done.change.link.as_str().to_owned()),
            }),
            Err(applied) => Err(short(by, &bump.branch, applied)),
        }
    }

    /// Pull request `no` as far as the release reads it.
    pub(super) async fn change(&self, no: u64) -> Result<BumpState, Failed> {
        let what = format!("pull request #{no}");
        let n = ChangeNo::new(no).ok_or_else(|| Failed::of(&what, Outcome::NotFound))?;
        let filter = ChangeFilter {
            states: ChangeStates::All,
            numbers: vec![n],
            ..ChangeFilter::default()
        };
        let (got, default) = self
            .read(&what, move |h| {
                let mut c = h.code_host(&READER)?;
                let got = c.changes(&filter, one_change())?;
                Ok((got, c.facts()?.default_branch))
            })
            .await?;
        let d = got
            .into_items()
            .into_iter()
            .find(|d| d.no == n)
            .ok_or_else(|| Failed::of(&what, Outcome::NotFound))?;
        let (open, merged, commit, by) = match d.state {
            ChangeState::Open => (true, false, None, None),
            ChangeState::Merged { by, commit, .. } => (
                false,
                true,
                commit.map(|c| c.as_str().to_owned()),
                by.map(|a| a.login.as_str().to_owned()),
            ),
            ChangeState::Closed { .. } => (false, false, None, None),
        };
        Ok(BumpState {
            open,
            merged,
            merge_sha: commit,
            merged_by: by,
            branch: d.head.as_str().to_owned(),
            from_fork: d.from_fork,
            into_default: d.base == default,
            head: d.head_commit.as_str().to_owned(),
            merge: d.merge_state,
            url: Some(d.link.as_str().to_owned()),
        })
    }

    /// What the checks at `head` add up to.
    pub(super) async fn checks(&self, head: &str) -> Result<Overall, Failed> {
        let what = "the version bump's checks";
        let at = CommitId::new(head).map_err(|_| Failed::of(what, Outcome::NotFound))?;
        let checks = self
            .read(what, move |h| h.code_host(&READER)?.checks(&at, None))
            .await?;
        Ok(checks.overall)
    }

    /// Closes pull request `no` unmerged, as the factory: done with nothing
    /// sent when it is closed already.
    pub(super) async fn close(&self, no: u64) -> Result<(), Failed> {
        let what = format!("the close of pull request #{no}");
        let n = ChangeNo::new(no).ok_or_else(|| Failed::of(&what, Outcome::NotFound))?;
        self.write(&By::App, &what, move |h, a| {
            h.code_host_writes(a)?.close_change(n)
        })
        .await
    }

    /// Merges pull request `no` as `by`, a merge commit, only while its
    /// head is `head`. What GitHub refused is said in the person's words.
    pub(super) async fn merge(&self, by: &By, no: u64, head: &str) -> Result<Merge, Failed> {
        let what = "the merge";
        let n = ChangeNo::new(no).ok_or_else(|| Failed::of(what, Outcome::NotFound))?;
        let at = CommitId::new(head).map_err(|_| Failed::of(what, Outcome::NotFound))?;
        let (site, actor) = self.writes(by)?;
        let got = blocking(&site, WORKSHOP_MILESTONES, move |h| {
            Ok(h.code_host_writes(&actor)?.merge(n, &at, MergeHow::Merge))
        })
        .await
        .map_err(|o| by.failed(what, o))?;
        merged(by, got)
    }

    /// Tags `sha` as the factory: the same tag on the same commit is done.
    pub(super) async fn tag(&self, tag: &str, sha: &str) -> Result<(), Failed> {
        let what = format!("the tag {tag}");
        let name = TagName::new(tag).map_err(|_| Failed::said(format!("{tag} is not a tag")))?;
        let at = CommitId::new(sha).map_err(|_| Failed::of(&what, Outcome::NotFound))?;
        let got = self
            .write(&By::App, &what, move |h, a| {
                Ok(h.code_host_writes(a)?.tag(&name, &at))
            })
            .await?;
        match got {
            Ok(()) => Ok(()),
            Err(Outcome::Conflict(Lost::Elsewhere)) => Err(Failed {
                said: format!("the tag {tag} is already on another commit"),
                outcome: Some(Outcome::Conflict(Lost::Elsewhere)),
                begun: false,
                signed_out: false,
            }),
            Err(o) => Err(Failed::of(&what, o)),
        }
    }
}

/// A bump pull request as a read of it gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BumpState {
    pub(super) open: bool,
    pub(super) merged: bool,
    /// The commit it merged as; None while not merged, or when GitHub
    /// holds none.
    pub(super) merge_sha: Option<String>,
    pub(super) merged_by: Option<String>,
    /// The branch it merges from, by its name alone: one of a fork may have
    /// the same.
    pub(super) branch: String,
    /// Its branch is in another repository.
    pub(super) from_fork: bool,
    /// It merges into the default branch.
    pub(super) into_default: bool,
    /// The head commit, which a merge names so a branch moved since is not
    /// merged.
    pub(super) head: String,
    /// Whether it can merge now.
    pub(super) merge: Mergeable,
    /// Where a person opens it.
    pub(super) url: Option<String>,
}

/// What a merge came to: done, or refused in the person's words, as 1.x
/// said it; a sign-in no longer taken, a spent budget or an outage is the
/// merge's failure.
fn merged(by: &By, got: tehas_ports::Did) -> Result<Merge, Failed> {
    let refused = |s: &str| Ok(Merge::Refused(s.to_owned()));
    match got {
        Ok(()) => Ok(Merge::Done),
        Err(Outcome::Conflict(Lost::HeadMoved)) => refused(super::BUMP_CHANGED),
        Err(Outcome::Refused(Refusal::NotMergeable)) => {
            refused("The version bump cannot be merged now.")
        }
        Err(Outcome::Forbidden | Outcome::NotFound) => refused(super::MAY_NOT_WRITE),
        Err(o) => Err(by.failed("the merge", o)),
    }
}

/// What a bump GitHub took part of says: how far it got, and that the next
/// press of the same bump finishes it.
fn short(by: &By, branch: &str, applied: Applied<ProposalPart>) -> Failed {
    let Some((part, o)) = applied.stopped else {
        return Failed::said("the version bump answered nothing");
    };
    let made = |parts: &[ProposalPart]| -> &'static str {
        match parts {
            [] => "",
            [ProposalPart::Branch] => "its branch was made, ",
            _ => "its branch and commit were made, ",
        }
    };
    let begun = !applied.done.is_empty();
    let why = match (&part, &o) {
        (ProposalPart::Branch, Outcome::Refused(Refusal::Exists)) => format!(
            "the branch {branch} is there and is not this version bump, or an open pull \
             request uses it: merge, close or rename it first"
        ),
        _ => {
            let what = format!(
                "the version bump ({}its {} was not)",
                made(&applied.done),
                part_word(part)
            );
            return Failed {
                begun,
                ..by.failed(&what, o)
            };
        }
    };
    Failed {
        said: why,
        outcome: Some(o),
        begun,
        signed_out: false,
    }
}

fn part_word(p: ProposalPart) -> &'static str {
    match p {
        ProposalPart::Branch => "branch",
        ProposalPart::Commit => "commit",
        ProposalPart::Change => "pull request",
    }
}

/// The proposal of `bump` from `base`'s head: its files by sum, its commit
/// message the bump's title, as 1.x's was, so a branch 1.x left is taken
/// over too.
fn proposal(base: &Base, bump: &Bump) -> Result<Proposal, Failed> {
    let branch = Branch::new(bump.branch.clone())
        .map_err(|_| Failed::said(format!("{} is not a branch", bump.branch)))?;
    let into = Branch::new(base.branch.clone())
        .map_err(|_| Failed::said(format!("{} is not a branch", base.branch)))?;
    let at = CommitId::new(base.sha.clone())
        .map_err(|_| Failed::said(format!("{} is not a commit", base.sha)))?;
    let files = bump
        .files
        .iter()
        .map(|(p, text)| {
            let path = RepoPath::new(p.clone())
                .map_err(|_| Failed::said(format!("{p} is not a path in the project")))?;
            Ok((path, sum_of(text.as_bytes())))
        })
        .collect::<Result<_, Failed>>()?;
    Ok(Proposal {
        base: at,
        branch: branch.clone(),
        files,
        message: bump.title.clone(),
        change: NewChange {
            head: branch,
            base: into,
            title: bump.title.clone(),
            body: Body::Text(bump.body.clone()),
            draft: false,
            closes: Vec::new(),
        },
        takeover: Takeover::SameShape {
            message: bump.title.clone(),
        },
    })
}

/// The sum of `bytes`, as a proposal names a file.
fn sum_of(bytes: &[u8]) -> Sum {
    use sha2::Digest as _;
    let hex: String = sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Sum {
        sha256: Sha256::new(hex).unwrap_or_else(|_| unreachable!("a sha-256 is 64 hex digits")),
        len: bytes.len() as u64,
    }
}

/// The bump's files, by sum, for `propose`.
struct Files(BTreeMap<String, Vec<u8>>);

impl Files {
    fn of(files: &[(String, String)]) -> Files {
        Files(
            files
                .iter()
                .map(|(_, text)| {
                    let bytes = text.as_bytes().to_vec();
                    (sum_of(&bytes).sha256.as_str().to_owned(), bytes)
                })
                .collect(),
        )
    }
}

impl Blobs for Files {
    fn open(&self, sum: &Sum) -> Option<Box<dyn std::io::Read + '_>> {
        let bytes = self.0.get(sum.sha256.as_str())?;
        Some(Box::new(bytes.as_slice()))
    }
}

/// Who wrote each ticket of a read, by its number.
type Authors = BTreeMap<u64, Option<Account>>;

/// What the milestones ask of each ticket: its fields alone.
fn plain_ask() -> BoardAsk {
    BoardAsk::new(Depth::Cut { notes: 0 })
}

fn one_change() -> Bound {
    Bound::new(ONE_CHANGE).unwrap_or(tehas_ports::ALL_MAX)
}

fn tickets_bound() -> Bound {
    Bound::new(TICKETS_MAX).unwrap_or(tehas_ports::ALL_MAX)
}

/// Every ticket of a read, each read whole: one that did not read fails
/// the read, said with its number; one gone since the list is left out.
fn every(what: &str, items: Vec<(TicketKey, Got<WorkItem>)>) -> Result<Vec<WorkItem>, Failed> {
    let mut out = Vec::new();
    for (key, got) in items {
        match got {
            Ok(item) => out.push(item),
            Err(Outcome::NotFound) => {}
            Err(o) => {
                let n =
                    open_work::number_of(&key).map_or_else(String::new, |n| format!(" of #{n}"));
                return Err(Failed::of(&format!("{what}{n}"), o));
            }
        }
    }
    Ok(out)
}

fn number_of(item: &WorkItem) -> Option<u64> {
    open_work::number_of(&item.ticket.digest.key)
}

fn ticket_key(n: u64) -> Option<TicketKey> {
    std::num::NonZeroU64::new(n).map(TicketKey::Number)
}

/// Closed as done.
fn done(item: &WorkItem) -> bool {
    item.ticket.digest.state == TicketState::Closed(CloseReason::Done)
}

/// Its type's name, when it has one the milestones read.
fn kind_of(item: &WorkItem) -> Option<String> {
    item.ticket
        .digest
        .kind
        .as_ref()
        .and_then(crate::fields::kind_name)
}

/// Whose failure a failed call is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Heap {
    /// The code host's, or the way to it: the next ticket would meet it as well.
    Site,
    /// What the App may not do, or what every ticket would meet: whose it is shows when
    /// others were moved.
    App(Why),
    /// This ticket's own.
    Ticket(Why),
}

/// What the turn of one ticket of the backlog came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Turn {
    /// It is in the milestone: put there `now`, or it was there already.
    In {
        now: bool,
    },
    Stays(Why),
}

/// The newest moves of a ticket between milestones, oldest first.
fn moves(tickets: &mut (impl Tickets + ?Sized), key: &TicketKey) -> Got<Took<TicketEvent>> {
    let only = [HappenedKind::Targeted];
    tickets.history(key, Window::Last(MOVES), Some(&only))
}

/// Why a ticket of the backlog is left to people and does not go into milestone `into`: who
/// took it out of a milestone last was no program, or is not known. GitHub tells a move
/// from one milestone to another as one taken off, with its account, and one put on, which
/// reads as none where the ticket is not in it now; another code host may tell it as one
/// event.
///
/// A move that an applied plan of Auto release made (`planned`) is under a person's
/// account too. It keeps the ticket out of the release that was planned and of no other.
fn taken_back(moves: &Took<TicketEvent>, planned: Option<&Planned>, into: u64) -> Option<Why> {
    let outs = taken_out(&moves.items);
    let Some((_, last)) = outs.last() else {
        return moves.more.then_some(Why::LongHistory);
    };
    let Some(by) = last.by.as_ref().filter(|by| !by.names_nobody()) else {
        return Some(Why::TakenBackByNobody);
    };
    if matches!(by.kind, AccountKind::Ours | AccountKind::Bot) {
        return None;
    }
    let login = by.login.as_str().to_owned();
    if let Some(p) = planned
        && outs.iter().filter(|(_, e)| p.event.is(e)).count() == 1
        && p.event.is(last)
    {
        return (p.out_of == into).then_some(Why::Planned(login));
    }
    Some(Why::TakenBack(login))
}

/// The events that took a ticket out of a milestone, each with its place.
fn taken_out(items: &[TicketEvent]) -> Vec<(usize, &TicketEvent)> {
    let mut at: Option<&TargetId> = None;
    let mut out = Vec::new();
    for (n, e) in items.iter().enumerate() {
        let Happened::Targeted(to) = &e.what else {
            continue;
        };
        if to.is_none() || (at.is_some() && at != to.as_ref()) {
            out.push((n, e));
        }
        at = to.as_ref();
    }
    out
}

/// The event with which a move to `to` took a ticket out of a milestone, from its moves
/// `before` and `after` it. None unless it is there, new, and the last thing that happened.
fn own_event(
    before: &Took<TicketEvent>,
    after: &Took<TicketEvent>,
    to: &TargetId,
) -> Option<Event> {
    let outs = taken_out(&after.items);
    let (at, last) = outs.last()?;
    let own = Event::of(last)?;
    let known = taken_out(&before.items);
    let is_known = |e: &TicketEvent| {
        let of = Event::of(e);
        of.is_none() || known.iter().any(|(_, k)| Event::of(k) == of)
    };
    // Two that are new: a person was there between the move and this read.
    let one_new = !is_known(last) && outs.iter().filter(|(_, e)| !is_known(e)).count() == 1;
    let put_on = |e: &TicketEvent| {
        matches!(&e.what, Happened::Targeted(Some(t)) if t == to) && e.by == last.by
    };
    let behind = &after.items[at + 1..];
    let alone = behind.len() <= 1 && behind.iter().all(put_on);
    (one_new && alone).then_some(own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tehas_ports::{EventId, Login, Realm};

    fn by(login: &str, kind: AccountKind) -> Option<Account> {
        let realm = Realm::CodeHost;
        Some(Account::new(realm, Login::new(login), kind))
    }

    /// A move at `at`, with the id that the code host gives it.
    fn moved(to: Option<&str>, by: Option<Account>, at: i64) -> TicketEvent {
        let mut e = TicketEvent::new(Happened::Targeted(to.map(TargetId::new)));
        e.by = by;
        e.at = Some(At::new(at));
        e.event_id = Some(EventId::new(format!("{to:?} {at}")));
        e
    }

    fn took(items: Vec<TicketEvent>, more: bool) -> Took<TicketEvent> {
        let mut t = Took::default();
        t.items = items;
        t.more = more;
        t
    }

    /// GitHub's history of a ticket that was filed in the backlog 3, put in the release 4
    /// and taken back, as the adapter gives it: each move is one taken off and one put on,
    /// and one put on a milestone that is not the ticket's now is left out.
    fn on_github(person: Option<Account>) -> Took<TicketEvent> {
        let app = by("industry", AccountKind::Ours);
        let items = vec![
            moved(Some("3"), app.clone(), 100),
            moved(None, app, 200),
            moved(None, person.clone(), 300),
            moved(Some("3"), person, 300),
        ];
        took(items, false)
    }

    #[test]
    fn on_github_who_took_it_off_last_decides() {
        let jules = || by("jules", AccountKind::Person);
        let ghost = by("ghost", AccountKind::Unknown);
        for (who, want) in [
            (jules(), Some(Why::TakenBack("jules".into()))),
            (by("a-bot", AccountKind::Bot), None),
            (by("industry", AccountKind::Ours), None),
            (None, Some(Why::TakenBackByNobody)),
            (ghost, Some(Why::TakenBackByNobody)),
            // An account whose kind the code host does not say may be a person's.
            (
                by("mannequin", AccountKind::Unknown),
                Some(Why::TakenBack("mannequin".into())),
            ),
        ] {
            assert_eq!(
                taken_back(&on_github(who.clone()), None, 4),
                want,
                "{who:?}"
            );
        }
        let filed = |more| took(vec![moved(Some("3"), jules(), 100)], more);
        assert_eq!(taken_back(&filed(false), None, 4), None);
        assert_eq!(taken_back(&filed(true), None, 4), Some(Why::LongHistory));
        assert_eq!(taken_back(&took(vec![], false), None, 4), None);
    }

    /// The event of a plan's move is told from what a person does in the same second, and
    /// where it cannot be, the move counts as the person's.
    #[test]
    fn a_plan_s_move_is_known_by_the_code_host_s_event_alone() {
        let jules = || by("jules", AccountKind::Person);
        let to = TargetId::new("3");
        // Put in the release 4 by the program before.
        let app = by("industry", AccountKind::Ours);
        let in_4 = vec![moved(None, app.clone(), 200), moved(Some("4"), app, 200)];
        let before = took(in_4, false);
        let after = on_github(jules());
        let event = own_event(&before, &after, &to).expect("its own event");
        assert_eq!((event.at, event.by.as_str()), (300, "jules"));
        let planned = |out_of| Planned {
            out_of,
            event: event.clone(),
            kept_at: 0,
        };
        let word = |t: &Took<TicketEvent>, out_of| taken_back(t, Some(&planned(out_of)), 4);
        assert_eq!(word(&after, 4), Some(Why::Planned("jules".into())));
        assert_eq!(word(&after, 2), None, "free for another release");
        // By hand in the same second: another event, with another id.
        let mut again = after.clone();
        let mut off = moved(None, jules(), 300);
        off.event_id = Some(EventId::new("another"));
        again.items.push(off.clone());
        let hers = Some(Why::TakenBack("jules".into()));
        assert_eq!(word(&again, 2), hers);
        assert_eq!(own_event(&before, &again, &to), None, "not the last thing");
        // With no ids the two cannot be told apart.
        let plain = |t: &Took<TicketEvent>| {
            let mut t = t.clone();
            t.items.iter_mut().for_each(|e| e.event_id = None);
            t
        };
        let event = own_event(&plain(&before), &plain(&after), &to).expect("by its time");
        let planned = Planned {
            out_of: 2,
            event,
            kept_at: 0,
        };
        let word = |t: &Took<TicketEvent>| taken_back(&plain(t), Some(&planned), 4);
        assert_eq!((word(&after), word(&again)), (None, hers));
        // Nothing new happened, or its time is not given.
        assert_eq!(own_event(&after, &after, &to), None);
        let mut timeless = after.clone();
        timeless.items.iter_mut().for_each(|e| e.at = None);
        assert_eq!(own_event(&before, &timeless, &to), None);
    }
}
