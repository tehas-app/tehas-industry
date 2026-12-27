//! The joined reads across tickets, blueprints and the code host: `Board`,
//! what it is asked, `BoardAsk` and `ChangeAsk`, what it answers,
//! `WorkItem`, `OpenWork` and `ChangeItem`, and `Join`, the default join
//! over three owned handles and `Links`.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::{
    At, Blocker, BlockerState, Blueprint, BlueprintNo, Blueprints, Bound, ChangeDigest,
    ChangeEvent, ChangeFilter, ChangeNo, ChangeState, ChangeStates, ChangedFile, CodeHost, Comment,
    Depth, Filter, Got, HappenedKind, Item, Links, Mark, Outcome, Ref, Report, Reports, TargetId,
    Ticket, TicketDigest, TicketEvent, TicketKey, TicketState, Tickets, Took, Unread, Whole,
    Window,
};

/// What a joined read asks for, so a cheap poll asks less. A caller fills
/// every field the ask names.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BoardAsk {
    /// How much of each ticket, its notes and its blueprints to read. Its
    /// depth also gives each ticket's history window: none at cut, the
    /// newest n events at last of n, every one at all.
    pub depth: Depth,
    /// Each ticket's history in place of the depth's, read with the ticket
    /// in one read. A poll that must not miss an approval asks the
    /// window whole; a queue read may ask the last n with depth last,
    /// and reads a `more` as possibly cut.
    pub history: Option<Window>,
    /// A window of each ticket's history for each kind named, so a busy
    /// kind cannot cut another out: a poll asks its marks whole beside the
    /// newest few of every other kind. Each kind once: a kind named again
    /// is read by its first window alone. Not empty, the history is each
    /// kind's own window, merged oldest first; a kind not named is not
    /// read, and `history` and the depth's window give no history. `more`
    /// is set when any window held more. Empty, the history is as
    /// `history` says.
    #[serde(default)]
    pub history_by_kind: Vec<(HappenedKind, Window)>,
    /// The changes that close each item's blueprints: the states taken and
    /// how many, in the order the board read gives. None reads none.
    pub changes: Option<(ChangeStates, Window)>,
    /// Which tickets.
    pub filter: Filter,
    /// The control ticket, read whole with its history beside the rest,
    /// whatever the ask's depth and history say. Kept for the 2.0 port
    /// freeze, no host asks it: the control issue is gone and the factory
    /// asks for none.
    pub control: Option<TicketKey>,
    /// Marks the ask reads no events of: a page whose timeline names none
    /// of a mark the ticket carries still vouches for the ticket when the
    /// mark is named here, and the mark is not read again apart. A poll
    /// that decides by a mark's lock rather than by its events names the
    /// mark here and pays no read for it. The control ticket is not held
    /// to the list: its events are read whole whatever it says.
    #[serde(default)]
    pub marks_not_read: Vec<Mark>,
}

new!(
    BoardAsk { depth: Depth },
    history,
    history_by_kind,
    changes,
    filter,
    control,
    marks_not_read
);

/// One ticket with its notes, its blueprints and their changes. A list the
/// ask did not read is empty, with `more`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WorkItem {
    /// The ticket.
    pub ticket: Ticket,
    /// Notes on the ticket itself; empty where ticket and blueprint are one.
    /// As deep as the ask's `depth`, with `more`.
    pub notes: Took<Comment>,
    /// The blueprints linked to it.
    pub blueprints: Vec<Blueprint>,
    /// The changes that close those blueprints, in the order the board read
    /// gives, with `more`.
    pub changes: Took<ChangeDigest>,
}

new!(WorkItem { ticket: Ticket }, notes, blueprints, changes);

impl WorkItem {
    /// The comments a ticket marker is read from: the notes, or, where
    /// ticket and blueprint are one item (`TicketKey::same_item`), that
    /// blueprint's comments.
    pub fn ticket_comments(&self) -> &Took<Comment> {
        if let Some(no) = self.ticket.digest.key.same_item() {
            if let Some(same) = self.blueprints.iter().find(|b| b.no == no) {
                return &same.comments;
            }
        }
        &self.notes
    }
}

/// The list of open tickets is whole; each item has its own answer, so one
/// ticket past a bound, or unread, is `unread` for that item alone and
/// fails closed alone. The others are still answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct OpenWork {
    /// Each open ticket, with its own answer, in list order.
    pub items: Whole<(TicketKey, Got<WorkItem>)>,
    /// The control ticket with its own answer, if it was asked for. Its
    /// failure fails it alone, not the list. Kept for the 2.0 port freeze,
    /// no host asks it, so a component answers none.
    pub control: Option<Got<Ticket>>,
}

/// What a read centred on changes asks for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChangeAsk {
    /// Which changes.
    pub filter: ChangeFilter,
    /// Each change's files, whole up to this bound per change. One change
    /// past it fails the read.
    pub files: Option<Bound>,
    /// The blueprints each closes, with their text and marks, and their
    /// tickets.
    pub closing: bool,
    /// The open changes that close the same blueprints, whole up to this
    /// bound per change, the change itself counted where it is open. One
    /// the site shows that a `change-digest` cannot carry, of another
    /// project or with no base, answers the read `refused` of `unsupported`:
    /// never dropped (Decided 125).
    pub siblings: Option<Bound>,
    /// Each change's events: a stale read asks the last 50.
    pub activity: Option<Window>,
}

/// One change with what the ask named.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChangeItem {
    /// The change.
    pub change: ChangeDigest,
    /// Its files, if asked.
    pub files: Option<Whole<ChangedFile>>,
    /// The blueprints of this project it closes, each with its linked
    /// ticket, if asked. A blueprint of another project, or one not found,
    /// is not listed. The last edit of these blueprints is not told, so
    /// `editor` and `edited` are empty whether or not the body was
    /// edited, and a caller who needs it reads the blueprint itself.
    pub closing: Vec<(Blueprint, Option<TicketDigest>)>,
    /// The other open changes that close the same blueprints, if asked.
    pub siblings: Vec<ChangeDigest>,
    /// Its events, if asked.
    pub activity: Option<Took<ChangeEvent>>,
}

new!(
    ChangeItem {
        change: ChangeDigest
    },
    files,
    closing,
    siblings,
    activity
);

/// The joined reads. A site that serves all three ports answers them with
/// one question and owns its cost.
///
/// The items of a per-item read come in the tickets port's list order:
/// oldest filed first, ties broken by key. An item's changes come open
/// first, in the code host's order, then the rest newest first by the time
/// each was merged or closed, ties broken by the higher number. Asked with
/// window last of n, the open changes past n make the item `unread` of
/// `cut`;
/// the merged and closed ones are the newest that fit in n, with `more`.
/// An item past a window the ask names is `unread` of `cut` whether or not
/// it reads; an item within every window that does not read is `unread` of
/// `malformed`.
pub trait Board: Reports {
    /// The open tickets the filter takes, each with its own answer, and the
    /// control ticket with its own. Open tickets alone, whatever the
    /// filter's `open` says. Each ticket's parts and blockers are whole at
    /// every depth, as the ticket's `parts` field says: past a bound that item
    /// is `unread` of `cut`, never a short list.
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork>;
    /// One ticket whole, as the ask names: its parts and blockers whole at
    /// every depth, or the item `unread` of `cut`.
    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem>;
    /// Several tickets, each as `work-item` answers it for this ask, in one
    /// question where the site allows. One answer for each key, in the order
    /// asked, not in the list order; one that fails, or is past a bound,
    /// fails alone. The ask's filter and its `control` are not applied: a
    /// closed ticket is answered, as closed. A key that names nothing, or a
    /// change where they share one number space, is `not-found`; a ticket
    /// that moved to another project is `conflict` of `elsewhere` where the
    /// site says so, else `not-found`. One part is not read here: each
    /// ticket's `mentioned-by` stands empty, which does not say that no
    /// change names it. A caller that needs it asks `work-item`. The keys
    /// share the requests of the one call: a ticket they did not reach is
    /// `unread` of `cut`, never one with a short list, and a caller asks for
    /// it again with fewer keys, or alone. A ticket too large to read whole
    /// is `unread` of `too-large`, alone; where all of them together are too
    /// large to give, every key is, and a caller does the same. An ask the
    /// adapter does not serve is `refused` of `unsupported` for every key,
    /// with no request. The host asks for at most ten keys in one call and
    /// splits a longer list. Added 2026-12-24.
    fn work_items(
        &mut self,
        keys: &[TicketKey],
        ask: &BoardAsk,
    ) -> Vec<(TicketKey, Got<WorkItem>)> {
        keys.iter()
            .map(|key| {
                let mut item = self.work_item(key, ask);
                if let Ok(item) = &mut item {
                    item.ticket.mentioned_by.clear();
                }
                (key.clone(), item)
            })
            .collect()
    }
    /// The tickets closed since a time. Per item, as the `items` of open-work.
    /// The ask's filter is not applied: every ticket closed since then.
    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>>;
    /// The tickets of a target. Per item, as the `items` of open-work. The
    /// ask's filter is not applied: every ticket of the target.
    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>>;
    /// Changes with what they close, in one question where the site allows:
    /// the refresh's read, a review read, the stale and overlap reads, and
    /// the loop that counts open work every two minutes.
    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>>;
    /// The items these numbers name, each as a blocker: a ticket or a
    /// change with its state, one answer per number in the order asked.
    /// A number that names neither is `not-found`, alone. What a person's
    /// own hold names, where the site's links are not it (Decided 122).
    /// A board that cannot ask both tickets and changes answers each
    /// number `refused` of `unsupported`; one that can answers the read itself,
    /// in one question where the site allows.
    fn as_blockers(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Blocker>)> {
        let no = Outcome::Refused(crate::Refusal::Unsupported);
        numbers.iter().map(|&n| (n, Err(no.clone()))).collect()
    }
}

/// The join over three read handles and the links, for a split setup.
/// Pure code over the traits; each supplier keeps its own budget. It owns
/// its handles, which may come from up to three sites, and borrows
/// nothing.
pub struct Join {
    /// The tickets handle.
    pub tickets: Box<dyn Tickets + Send>,
    /// The blueprints handle.
    pub blueprints: Box<dyn Blueprints + Send>,
    /// The code host handle.
    pub code_host: Box<dyn CodeHost + Send>,
    /// Which blueprints each ticket has.
    pub links: Arc<dyn Links>,
}

/// The most changes of an item's blueprints the join reads to order them
/// for a `Window::Last`. Past it, that item is `Unread(Cut)`.
const ITEM_MAX: NonZeroU32 = NonZeroU32::new(1000).unwrap();

/// An answer the join cannot match to what it asked.
const MISMATCH: Outcome = Outcome::Unread(Unread::Inconsistent);

/// A list the ask did not read: empty, possibly cut.
fn not_read<T>() -> Took<T> {
    Took {
        items: Vec::new(),
        more: true,
    }
}

/// When a change was merged or closed; None while it is open.
fn ended(change: &ChangeDigest) -> Option<At> {
    match change.state {
        ChangeState::Open => None,
        ChangeState::Merged { at, .. } | ChangeState::Closed { at } => Some(at),
    }
}

/// Histories read apart, as one, oldest first: of two events in one
/// second an addition sorts before a removal, and events of one list keep
/// their order; one with no time sorts first. `more` when any list held
/// more.
fn merged(each: Vec<Took<TicketEvent>>) -> Took<TicketEvent> {
    let more = each.iter().any(|t| t.more);
    let mut items: Vec<TicketEvent> = each.into_iter().flat_map(|t| t.items).collect();
    let removal = |e: &TicketEvent| {
        matches!(
            e.what.kind(),
            HappenedKind::Unmarked | HappenedKind::BlockerRemoved | HappenedKind::Unassigned
        )
    };
    items.sort_by_key(|e| (e.at, removal(e)));
    Took { items, more }
}

/// The changes in the board's order, as much as `window` takes.
fn ordered(changes: Vec<ChangeDigest>, window: Window) -> Got<Took<ChangeDigest>> {
    let (mut open, mut rest): (Vec<_>, Vec<_>) =
        changes.into_iter().partition(|c| ended(c).is_none());
    rest.sort_by_key(|c| std::cmp::Reverse((ended(c), c.no)));
    let n = match window {
        Window::Whole(_) => usize::MAX,
        Window::Last(n) => usize::try_from(n.get()).unwrap_or(usize::MAX),
    };
    if open.len() > n {
        return Err(Outcome::Unread(Unread::Cut));
    }
    let room = n - open.len();
    let more = rest.len() > room;
    rest.truncate(room);
    open.append(&mut rest);
    Ok(Took { items: open, more })
}

impl Join {
    fn items(&mut self, keys: Vec<TicketKey>, ask: &BoardAsk) -> Whole<(TicketKey, Got<WorkItem>)> {
        Whole::new(
            keys.into_iter()
                .map(|key| {
                    let item = self.work_item(&key, ask);
                    (key, item)
                })
                .collect(),
        )
    }

    /// The blueprints asked, in the order asked. One left out of the answer
    /// fails them all.
    fn blueprints_of(&mut self, nos: &[BlueprintNo], depth: Depth) -> Got<Vec<Blueprint>> {
        if nos.is_empty() {
            return Ok(Vec::new());
        }
        let mut answers = self.blueprints.several(nos, depth);
        nos.iter()
            .map(|no| {
                let at = answers.iter().position(|(n, _)| n == no).ok_or(MISMATCH)?;
                answers.swap_remove(at).1
            })
            .collect()
    }

    /// The changes that close these blueprints, in the board's order.
    fn changes_closing(
        &mut self,
        nos: Vec<BlueprintNo>,
        states: ChangeStates,
        window: Window,
    ) -> Got<Took<ChangeDigest>> {
        if nos.is_empty() {
            return Ok(Took {
                items: Vec::new(),
                more: false,
            });
        }
        let bound = match window {
            Window::Whole(bound) => bound,
            Window::Last(_) => ITEM_MAX.into(),
        };
        let filter = ChangeFilter {
            states,
            closing: nos,
            ..ChangeFilter::default()
        };
        ordered(self.code_host.changes(&filter, bound)?.into_items(), window)
    }

    /// The changes' states as blockers', in one read: whether each is open,
    /// merged or closed unmerged.
    fn change_states(&mut self, mut nos: Vec<ChangeNo>) -> Got<Vec<(ChangeNo, BlockerState)>> {
        nos.sort();
        nos.dedup();
        let Some(bound) = u32::try_from(nos.len()).ok().and_then(Bound::new) else {
            return Ok(Vec::new());
        };
        let filter = ChangeFilter {
            states: ChangeStates::All,
            numbers: nos,
            ..ChangeFilter::default()
        };
        let all = self.code_host.changes(&filter, bound)?.into_items();
        Ok(all
            .into_iter()
            .map(|d| {
                let state = match d.state {
                    ChangeState::Open => BlockerState::Open,
                    ChangeState::Merged { .. } => BlockerState::Merged,
                    ChangeState::Closed { .. } => BlockerState::Closed,
                };
                (d.no, state)
            })
            .collect())
    }

    fn digest(&mut self, key: &TicketKey) -> Got<TicketDigest> {
        self.tickets
            .several(std::slice::from_ref(key))
            .into_iter()
            .find(|(k, _)| k == key)
            .ok_or(MISMATCH)?
            .1
    }
}

impl Reports for Join {
    /// Every handle is asked at every take, and its kinds merged. A handle
    /// whose take gave no answer is said with a row of its own; the other
    /// handles answer still, and the silent one is asked again next take.
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        let mut all: Vec<Report> = Vec::new();
        let mut ask = |port: crate::PortName, handle: &mut dyn Reports| match handle.take_reports()
        {
            Ok(reports) => {
                for report in reports {
                    add_once(&mut all, report);
                }
            }
            Err(outcome) => {
                let said = Report {
                    port,
                    outcome,
                    calls: 1,
                };
                add_once(&mut all, said);
            }
        };
        ask(crate::PortName::Tickets, &mut *self.tickets);
        ask(crate::PortName::Blueprints, &mut *self.blueprints);
        ask(crate::PortName::CodeHost, &mut *self.code_host);
        Ok(all)
    }
}

/// The report joins the taken ones, kinds once: same port and outcome add calls.
fn add_once(all: &mut Vec<Report>, report: Report) {
    match all
        .iter_mut()
        .find(|r| r.port == report.port && r.outcome == report.outcome)
    {
        Some(same) => same.calls = same.calls.saturating_add(report.calls),
        None => all.push(report),
    }
}

/// Each kind once, by its first window: a second read of a kind would
/// hold its events twice.
pub(crate) fn first_of_each_kind(
    asked: &[(HappenedKind, Window)],
) -> impl Iterator<Item = &(HappenedKind, Window)> {
    asked
        .iter()
        .enumerate()
        .filter(|(i, (kind, _))| !asked[..*i].iter().any(|(k, _)| k == kind))
        .map(|(_, pair)| pair)
}

impl Board for Join {
    /// What the numbers are, then the tickets' states in one read and each
    /// change's own.
    fn as_blockers(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Blocker>)> {
        let items = self.tickets.what_are(numbers);
        let keys: Vec<TicketKey> = items
            .iter()
            .filter_map(|(_, i)| match i {
                Ok(Item::Ticket(k)) => Some(k.clone()),
                _ => None,
            })
            .collect();
        let digests = match keys.is_empty() {
            true => Vec::new(),
            false => self.tickets.several(&keys),
        };
        let nos: Vec<ChangeNo> = items
            .iter()
            .filter_map(|(_, i)| match i {
                Ok(Item::Change(no)) => Some(*no),
                _ => None,
            })
            .collect();
        let changes = self.change_states(nos);
        numbers
            .iter()
            .map(|&n| {
                let item = items
                    .iter()
                    .find(|(m, _)| *m == n)
                    .map_or(Err(MISMATCH), |(_, i)| i.clone());
                let answer = item.and_then(|item| {
                    let state = match &item {
                        Item::Ticket(key) => {
                            let at = digests.iter().position(|(k, _)| k == key);
                            let digest = at.map_or(Err(MISMATCH), |at| digests[at].1.clone())?;
                            match digest.state {
                                TicketState::Open => BlockerState::Open,
                                TicketState::Closed(_) => BlockerState::Closed,
                            }
                        }
                        Item::Change(no) => match &changes {
                            Err(o) => return Err(o.clone()),
                            Ok(all) => all
                                .iter()
                                .find(|(n, _)| n == no)
                                .map_or(Err(MISMATCH), |(_, s)| Ok(*s))?,
                        },
                    };
                    Ok(Blocker::new(Ref::Here(item), state))
                });
                (n, answer)
            })
            .collect()
    }

    /// The filter's open tickets alone, whatever its `open` says, in list
    /// order. The control ticket is read with `Depth::All`.
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        let filter = Filter {
            open: Some(true),
            ..ask.filter.clone()
        };
        let listed = self.tickets.list(&filter, bound)?;
        let control = ask
            .control
            .as_ref()
            .map(|key| self.tickets.ticket(key, Depth::All, None));
        let keys = listed.into_items().into_iter().map(|d| d.key).collect();
        Ok(OpenWork {
            items: self.items(keys, ask),
            control,
        })
    }

    /// The ticket and its history in one read. The notes are read as
    /// `Depth::notes` gives, none at `Depth::Cut { notes: 0 }`; `Depth::All`
    /// takes at most `ALL_MAX` (1000), past it `Unread(Cut)`.
    /// `Depth::Cut`'s cut of each note's text is the site's own read's;
    /// this join does not apply it.
    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        // Each kind's own window replaces the history, so the ticket's read
        // takes the least: a whole one could fail on a busy kind's volume.
        let history = match ask.history_by_kind.is_empty() {
            true => ask.history,
            false => Some(Window::Last(NonZeroU32::MIN)),
        };
        let mut ticket = self.tickets.ticket(key, ask.depth, history)?;
        if !ask.history_by_kind.is_empty() {
            let mut each = Vec::with_capacity(ask.history_by_kind.len());
            for (kind, window) in first_of_each_kind(&ask.history_by_kind) {
                each.push(
                    self.tickets
                        .history(key, *window, Some(std::slice::from_ref(kind)))?,
                );
            }
            ticket.history = merged(each);
        }
        let notes = match ask.depth.notes() {
            Some(window) => self.tickets.notes(key, window)?,
            None => not_read(),
        };
        let nos = self.links.blueprints_of(key)?;
        let blueprints = self.blueprints_of(&nos, ask.depth)?;
        let changes = match ask.changes {
            Some((states, window)) => self.changes_closing(nos, states, window)?,
            None => not_read(),
        };
        Ok(WorkItem {
            ticket,
            notes,
            blueprints,
            changes,
        })
    }

    /// The ask's filter is not applied: every ticket closed since `since`.
    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        let closed = self
            .tickets
            .closed_since(&Filter::default(), since, bound)?;
        let keys = closed
            .into_items()
            .into_iter()
            .map(|c| c.digest.key)
            .collect();
        Ok(self.items(keys, ask))
    }

    /// The ask's filter is not applied: every ticket of the target.
    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        let filter = Filter {
            target: Some(target.clone()),
            ..Filter::default()
        };
        let members = self.tickets.list(&filter, bound)?;
        let keys = members.into_items().into_iter().map(|d| d.key).collect();
        Ok(self.items(keys, ask))
    }

    /// A blueprint a change closes is read without its comments; one of
    /// another project, or one not found, is left out of `closing`, and one
    /// of another project out of `siblings`.
    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        let changes = self.code_host.changes(&ask.filter, bound)?.into_items();
        let mut items = Vec::with_capacity(changes.len());
        for change in changes {
            let here: Vec<BlueprintNo> = change
                .closes
                .iter()
                .filter_map(|r| match r {
                    Ref::Here(no) => Some(*no),
                    Ref::Elsewhere { .. } => None,
                })
                .collect();
            let files = match ask.files {
                Some(each) => Some(self.code_host.changed_files(change.no, each)?),
                None => None,
            };
            let mut closing = Vec::new();
            if ask.closing {
                for no in &here {
                    let blueprint = match self.blueprints.blueprint(*no, Depth::Cut { notes: 0 }) {
                        Ok(blueprint) => blueprint,
                        Err(Outcome::NotFound) => continue,
                        Err(other) => return Err(other),
                    };
                    let ticket = match self.links.ticket_of(*no)? {
                        Some(key) => Some(self.digest(&key)?),
                        None => None,
                    };
                    closing.push((blueprint, ticket));
                }
            }
            let mut siblings = Vec::new();
            if let (Some(each), false) = (ask.siblings, here.is_empty()) {
                let filter = ChangeFilter {
                    closing: here,
                    ..ChangeFilter::default()
                };
                siblings = self.code_host.changes(&filter, each)?.into_items();
                siblings.retain(|c| c.no != change.no);
            }
            let activity = match ask.activity {
                Some(window) => Some(self.code_host.activity(change.no, window)?),
                None => None,
            };
            items.push(ChangeItem {
                change,
                files,
                closing,
                siblings,
                activity,
            });
        }
        Ok(Whole::new(items))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(no: u64, state: ChangeState) -> ChangeDigest {
        ChangeDigest {
            no: crate::ChangeNo::new(no).unwrap(),
            title: String::new(),
            state,
            head: crate::Branch::new("work").unwrap(),
            head_commit: crate::CommitId::new("abc1234").unwrap(),
            base: crate::Branch::new("main").unwrap(),
            base_commit: crate::CommitId::new("abc1230").unwrap(),
            author: None,
            author_relation: None,
            from_fork: false,
            draft: false,
            merge_state: crate::Mergeable::Unknown,
            marks: vec![],
            closes: vec![],
            says_closes: vec![],
            size: None,
            body: None,
            created: At::new(0),
            updated: At::new(0),
            edited: None,
            editor: None,
            link: crate::WebLink::new("https://example.test/c").unwrap(),
        }
    }

    fn closed(no: u64, at: i64) -> ChangeDigest {
        change(no, ChangeState::Closed { at: At::new(at) })
    }

    fn nos(took: &Took<ChangeDigest>) -> Vec<u64> {
        took.items.iter().map(|c| c.no.get()).collect()
    }

    #[test]
    fn changes_come_open_first_then_newest_ended_first() {
        let all = vec![
            closed(1, 10),
            change(2, ChangeState::Open),
            closed(3, 30),
            closed(4, 30),
            closed(5, 20),
        ];
        let whole = ordered(all.clone(), Window::Whole(crate::ALL_MAX)).unwrap();
        assert_eq!(nos(&whole), [2, 4, 3, 5, 1]);
        assert!(!whole.more);
        let three = ordered(all, Window::Last(NonZeroU32::new(3).unwrap())).unwrap();
        assert_eq!(nos(&three), [2, 4, 3]);
        assert!(three.more);
    }
}
