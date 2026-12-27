//! The fake's record of when a ticket became a part of its parent, what a
//! site's labels are beside those its tickets carry, and what the reads of
//! a handle do not tell, each as a test sets it.

use super::site::mark_name;
use super::state::State;
use super::world::World;
use crate::{
    Account, Actor, At, Blueprint, ChangeDigest, Got, Happened, LabelNames, Mark, MarkHeld,
    Outcome, PartSince, Ref, TicketEvent, TicketKey, Unread, Untold,
};

/// One event of a ticket's link to a parent.
#[derive(Debug, Clone)]
pub(crate) struct PartLink {
    pub parent: TicketKey,
    /// The link was made; false where it was taken off.
    pub on: bool,
    pub by: Option<Account>,
    pub at: Option<At>,
}

/// What the site records of a ticket's links to its parents.
#[derive(Debug, Clone, Default)]
pub(crate) struct PartRecord {
    /// The events, oldest first.
    pub events: Vec<PartLink>,
    /// When it last moved into this project, and by whom.
    pub moved: Option<(At, Option<Account>)>,
    /// The site gives no answer that surely holds the newest event.
    pub cut: bool,
}

impl State {
    /// The ticket `key` is a part of now, if any.
    pub fn parent_of(&self, key: &TicketKey) -> Option<TicketKey> {
        self.items
            .iter()
            .find(|i| i.parts.contains(key))
            .and_then(|i| i.ticket.clone())
    }

    /// Record that `child` was linked to `parent`, or taken off it.
    pub fn record_part(
        &mut self,
        parent: &TicketKey,
        child: &TicketKey,
        on: bool,
        by: Option<Account>,
        at: At,
    ) {
        if let Some(i) = self.ticket_at(child) {
            self.items[i].part_record.events.push(PartLink {
                parent: parent.clone(),
                on,
                by,
                at: Some(at),
            });
        }
    }

    /// Since when the ticket is a part of its parent: the newest event of
    /// its links, where that is the link to the parent it has now, or the
    /// later move into this project.
    pub fn part_since(&self, key: &TicketKey) -> Got<PartSince> {
        let at = self.ticket_at(key).ok_or(Outcome::NotFound)?;
        let record = &self.items[at].part_record;
        let mut answer = PartSince::new();
        let Some(parent) = self.parent_of(key) else {
            return Ok(answer);
        };
        if record.cut {
            return Err(Outcome::Unread(Unread::Cut));
        }
        let newest = (record.events.last()).filter(|e| e.on && e.parent == parent);
        if let Some((made, by)) = newest.and_then(|e| Some((e.at?, e.by.clone()))) {
            let (since, by) = match &record.moved {
                Some((moved, mover)) if *moved > made => (*moved, mover.clone()),
                _ => (made, by),
            };
            answer.since = Some(since);
            answer.by = by;
        }
        answer.parent = Some(Ref::Here(parent));
        Ok(answer)
    }

    /// The marks the site holds, each once with its id, by id: those any
    /// item carries, the factory's once prepared, and each project mark
    /// ensured.
    pub fn marks_named(&mut self) -> Vec<MarkHeld> {
        let mut all: Vec<Mark> = self.items.iter().flat_map(|i| i.marks.clone()).collect();
        all.extend(self.changes.iter().flat_map(|c| c.marks.clone()));
        if self.prepared {
            all.extend(crate::laws::marks::factory_marks());
        }
        all.extend(self.prepared_marks.iter().cloned());
        all.extend(
            self.project_marks
                .iter()
                .map(|m| Mark::Project(m.name.clone())),
        );
        let mut named: Vec<MarkHeld> = Vec::new();
        for m in all {
            if let Some(id) = self.mark_id(&m) {
                if !named.iter().any(|n| n.mark == m) {
                    let mut held = MarkHeld::new(m, id);
                    held.created = self.mark_made_at(&held.mark);
                    named.push(held);
                }
            }
        }
        named.sort_by(|a, b| a.id.cmp(&b.id));
        named
    }

    /// Every label the site holds, each once: its marks by their names,
    /// then the names tickets carry, then the project's own. Names are one
    /// whatever their case, as on the site.
    pub fn labels_held(&mut self) -> Vec<String> {
        let mut held: Vec<String> = Vec::new();
        let marks = self.marks_named();
        let marks = marks.iter().map(|m| mark_name(&m.mark));
        let carried = self.items.iter().flat_map(|i| i.labels.iter());
        let carried = carried.map(|(_, name)| name.clone());
        for name in marks.chain(carried).collect::<Vec<_>>() {
            if !name.is_empty() && !held.iter().any(|h| super::same_label(h, &name)) {
                held.push(name);
            }
        }
        for name in &self.project_labels {
            if name.is_empty() || !held.iter().any(|h| super::same_label(h, name)) {
                held.push(name.clone());
            }
        }
        held
    }

    /// The names of the labels the site holds, `Unread(Cut)` past `bound`.
    pub fn label_names(&mut self, bound: crate::Bound) -> Got<LabelNames> {
        let held = self.labels_held();
        if held.len() > bound.get() as usize {
            return Err(Outcome::Unread(Unread::Cut));
        }
        Ok(LabelNames::read_list(held))
    }

    /// What the reads of `actor`'s handles do not tell here.
    pub fn untold_of(&self, actor: &Actor) -> Vec<Untold> {
        match actor {
            Actor::Ours(_) | Actor::Given(_) => self.untold_ours.clone(),
            _ => self.untold.clone(),
        }
    }
}

/// The blueprint as a handle that does not tell `untold` reads it.
pub(crate) fn told_blueprint(untold: &[Untold], mut b: Blueprint) -> Blueprint {
    if untold.contains(&Untold::TextEdits) {
        b.edited = None;
        b.editor = None;
    }
    b
}

/// The change as a handle that does not tell `untold` reads it.
pub(crate) fn told_change(untold: &[Untold], mut c: ChangeDigest) -> ChangeDigest {
    if untold.contains(&Untold::TextEdits) {
        c.edited = None;
        c.editor = None;
    }
    if untold.contains(&Untold::Closes) {
        c.closes = Vec::new();
    }
    c
}

impl World {
    /// Make `child` a part of `parent` now, as a person does on the site:
    /// taken off the parent it has, if it has another. No write of a handle
    /// is recorded. Nothing where the world does not hold both.
    pub fn link_part(&self, parent: &TicketKey, child: &TicketKey, by: &str) {
        self.unlink_part(child, by);
        let now = self.now();
        let mut s = self.lock();
        if let (Some(at), Some(_)) = (s.ticket_at(parent), s.ticket_at(child)) {
            let by = s.account(by, s.ticket_realm());
            s.items[at].parts.push(child.clone());
            s.record_part(parent, child, true, Some(by), now);
        }
    }

    /// Take `child` off the parent it has now, as a person does on the
    /// site. Nothing where it is a part of none.
    pub fn unlink_part(&self, child: &TicketKey, by: &str) {
        let now = self.now();
        let mut s = self.lock();
        let Some(parent) = s.parent_of(child) else {
            return;
        };
        let by = s.account(by, s.ticket_realm());
        for item in &mut s.items {
            item.parts.retain(|p| p != child);
        }
        s.record_part(&parent, child, false, Some(by), now);
    }

    /// The site does not show the newest event of the ticket's links yet,
    /// as just after it: the record ends one event earlier.
    pub fn part_event_late(&self, child: &TicketKey) {
        let mut s = self.lock();
        if let Some(at) = s.ticket_at(child) {
            s.items[at].part_record.events.pop();
        }
    }

    /// The site cannot say that it gives the newest event of the ticket's
    /// links: `parts-since` is `Unread(Cut)` for it.
    pub fn part_events_cut(&self, child: &TicketKey) {
        let mut s = self.lock();
        if let Some(at) = s.ticket_at(child) {
            s.items[at].part_record.cut = true;
        }
    }

    /// The ticket moved into this project now: its history holds the move,
    /// `Happened::Unknown`, and its links are no older than it.
    pub fn moved_in(&self, key: &TicketKey, by: &str) {
        let now = self.now();
        let mut s = self.lock();
        if let Some(at) = s.ticket_at(key) {
            let by = Some(s.account(by, s.ticket_realm()));
            s.items[at].part_record.moved = Some((now, by.clone()));
            let mut event = TicketEvent::new(Happened::Unknown);
            event.at = Some(now);
            event.by = by;
            event.event_id = s.event_id(at, &event.what);
            s.items[at].history.push(event);
            s.touch(at, now);
        }
    }

    /// A site that does not record when a link was made: `parts-since` is
    /// `Refused(Unsupported)` for each key, with no request.
    pub fn without_part_events(self) -> Self {
        self.lock().part_events_on = false;
        self
    }

    /// A label of the project that no ticket need carry, by the site's own
    /// name, one no label name can be among them. A name the site holds
    /// already, whatever its case, is one label with it.
    pub fn project_label(self, name: &str) -> Self {
        self.lock().project_labels.push(name.to_string());
        self
    }

    /// What the blueprint and code host reads do not tell a handle that is
    /// not the factory's own: `untold` names it, and the fields stand
    /// empty. Nothing by default.
    pub fn untold(self, parts: &[Untold]) -> Self {
        self.lock().untold = parts.to_vec();
        self
    }

    /// `untold` for the factory's own handles, `ours` and `given`, against
    /// the port's rule: a broken site for a host to refuse.
    pub fn untold_ours(self, parts: &[Untold]) -> Self {
        self.lock().untold_ours = parts.to_vec();
        self
    }
}
