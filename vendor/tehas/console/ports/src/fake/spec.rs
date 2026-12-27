//! The builders a test makes a world's tickets, blueprints and changes
//! with.

use super::state::{nz, Layout, State};
use super::world::OPERATOR;
use crate::{
    Act, At, BlueprintNo, ChangeState, ChangedFile, CloseReason, Closer, Happened, Item, Kind,
    Mark, Marker, Mergeable, Priority, Realm, RepoPath, TargetId, TicketEvent, TicketKey,
};

/// An event of a ticket's history as a test seeds it.
#[derive(Debug, Clone)]
pub(crate) enum Seed {
    /// By a login, with the world's account of it, and an id of its own as
    /// the site would give it when true.
    Made(Happened, Option<String>, Option<At>, bool),
    /// Exactly as given.
    Given(TicketEvent),
}

/// A ticket as a test builds it.
#[derive(Debug, Clone, Default)]
pub struct TicketSpec {
    pub(crate) title: Option<String>,
    pub(crate) text: Option<String>,
    pub(crate) raw: Option<String>,
    pub(crate) markers: Vec<Marker>,
    pub(crate) marks: Vec<(Mark, Option<String>)>,
    pub(crate) closed: Option<CloseReason>,
    pub(crate) closer: Option<Closer>,
    pub(crate) kind: Option<Kind>,
    pub(crate) priority: Option<Priority>,
    pub(crate) target: Option<TargetId>,
    pub(crate) author: Option<String>,
    pub(crate) comments: Vec<(String, String, Vec<Marker>)>,
    pub(crate) notes: Vec<(u64, String, At, Option<At>, String)>,
    pub(crate) assignees: Vec<String>,
    pub(crate) parts: Vec<TicketKey>,
    pub(crate) blockers: Vec<Item>,
    /// How many open parts and blockers the handle may not see.
    pub(crate) unseen: (usize, usize),
    /// The tickets this one's text names, as its site's reader would
    /// read a mention of them.
    pub(crate) mentions: Vec<TicketKey>,
    /// Each event, and whether the fake gives it an id as the site would.
    pub(crate) events: Vec<Seed>,
    pub(crate) attachments: Vec<(Option<String>, Vec<u8>)>,
    /// The store links the text carries that the site lists as its own.
    pub(crate) listed: Vec<String>,
    /// The site gives this item no stable id: the digest holds none.
    pub(crate) no_stable: bool,
}

impl TicketSpec {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Its title.
    pub fn title(mut self, title: &str) -> Self {
        self.title = Some(title.to_string());
        self
    }

    /// Its text.
    pub fn text(mut self, text: &str) -> Self {
        self.text = Some(text.to_string());
        self
    }

    /// Its text as the site holds it, in place of the one the reads
    /// give by default: the text and after it the markers, in the fake's
    /// own words. Within one spec, the order of `raw`, `text`, `marker` and
    /// an attachment does not matter. It lasts until the text or the
    /// markers change after this spec: a write of either, an attachment's
    /// link, `World::edit_elsewhere`, or a later spec's text or markers. A
    /// new title changes nothing. Where a ticket and a blueprint are one
    /// item, either's spec sets it, and the last one counts.
    pub fn raw(mut self, raw: &str) -> Self {
        self.raw = Some(raw.to_string());
        self
    }

    /// One of our markers in its text.
    pub fn marker(mut self, marker: Marker) -> Self {
        self.markers.push(marker);
        self
    }

    /// A mark it carries, put on by the factory with no event.
    pub fn mark(mut self, mark: Mark) -> Self {
        self.marks.push((mark, None));
        self
    }

    /// An act put on by `login`, with its event in the history.
    pub fn act(mut self, act: Act, login: &str) -> Self {
        self.marks.push((Mark::Act(act), Some(login.to_string())));
        self
    }

    /// A mark put on by `login`, with its event in the history.
    pub fn marked(mut self, mark: Mark, login: &str) -> Self {
        self.marks.push((mark, Some(login.to_string())));
        self
    }

    /// Closed, for this reason.
    pub fn closed(mut self, reason: CloseReason) -> Self {
        self.closed = Some(reason);
        self
    }

    /// Closed, for this reason, by `closer` in place of the operator's
    /// account: a commit that said it closes it, say.
    pub fn closed_by(mut self, reason: CloseReason, closer: Closer) -> Self {
        self.closed = Some(reason);
        self.closer = Some(closer);
        self
    }

    /// Its type.
    pub fn kind(mut self, kind: Kind) -> Self {
        self.kind = Some(kind);
        self
    }

    /// Its priority.
    pub fn priority(mut self, priority: Priority) -> Self {
        self.priority = Some(priority);
        self
    }

    /// Its target.
    pub fn target(mut self, id: &str) -> Self {
        self.target = Some(TargetId::new(id));
        self
    }

    /// Who filed it.
    pub fn author(mut self, login: &str) -> Self {
        self.author = Some(login.to_string());
        self
    }

    /// The site gives this ticket no stable id: its digest holds none, as
    /// a site's read that cannot name the item holds none.
    pub fn no_stable(mut self) -> Self {
        self.no_stable = true;
        self
    }

    /// A comment by `login`: a note on the ticket, or, where ticket and
    /// blueprint are one item, a comment on the item.
    pub fn comment(mut self, login: &str, body: &str) -> Self {
        self.comments
            .push((login.to_string(), body.to_string(), Vec::new()));
        self
    }

    /// A comment by `login` with our markers beside its body.
    pub fn comment_marked(mut self, login: &str, body: &str, markers: Vec<Marker>) -> Self {
        self.comments
            .push((login.to_string(), body.to_string(), markers));
        self
    }

    /// A comment numbered `id` by the site, by `login`, written at `at`.
    pub fn note(mut self, id: u64, login: &str, at: At, body: &str) -> Self {
        self.notes
            .push((id, login.to_string(), at, None, body.to_string()));
        self
    }

    /// A comment as `note` gives it, edited at `edited`: its later time,
    /// which a window of the reads can see.
    pub fn note_edited(mut self, id: u64, login: &str, at: At, edited: At, body: &str) -> Self {
        self.notes
            .push((id, login.to_string(), at, Some(edited), body.to_string()));
        self
    }

    /// An account it is assigned to.
    pub fn assignee(mut self, login: &str) -> Self {
        self.assignees.push(login.to_string());
        self
    }

    /// A part, by key.
    pub fn part(mut self, key: TicketKey) -> Self {
        self.parts.push(key);
        self
    }

    /// Open parts the handle may not see, `n` of them.
    pub fn unseen_parts(mut self, n: usize) -> Self {
        self.unseen.0 += n;
        self
    }

    /// Open blockers the handle may not see, `n` of them.
    pub fn unseen_blockers(mut self, n: usize) -> Self {
        self.unseen.1 += n;
        self
    }

    /// What it waits on.
    pub fn blocker(mut self, on: Item) -> Self {
        self.blockers.push(on);
        self
    }

    /// A ticket its text names, as the site's reader reads a mention of
    /// it: what `Filter.mention` takes this ticket for.
    pub fn mention(mut self, key: TicketKey) -> Self {
        self.mentions.push(key);
        self
    }

    /// An event of its history, as given: a mark event with no id of its
    /// own, as a site that gives none.
    pub fn event(mut self, what: Happened, by: Option<&str>, at: Option<At>) -> Self {
        self.events
            .push(Seed::Made(what, by.map(str::to_string), at, false));
        self
    }

    /// An event of its history exactly as given: its account with the id
    /// it carries, its time, its own id and its mark's id, each as the test
    /// chose. For a test of what a rule makes of a label event's ids.
    pub fn seeded(mut self, e: TicketEvent) -> Self {
        self.events.push(Seed::Given(e));
        self
    }

    /// `n` events of its history, a mark on and off by turns, a second
    /// apart from `from`.
    pub fn events(mut self, n: u32, from: At) -> Self {
        for i in 0..n {
            let what = if i % 2 == 0 {
                Happened::Marked(Mark::Epic)
            } else {
                Happened::Unmarked(Mark::Epic)
            };
            let at = At::new(from.secs() + i64::from(i));
            self.events
                .push(Seed::Made(what, Some(OPERATOR.to_string()), Some(at), true));
        }
        self
    }

    /// A file its text links to on the site's store.
    pub fn attachment(mut self, name: &str, bytes: &[u8]) -> Self {
        self.attachments
            .push((Some(name.to_string()), bytes.to_vec()));
        self
    }

    /// A file pasted into its text, stored as an image with no name.
    pub fn pasted(mut self, bytes: &[u8]) -> Self {
        self.attachments.push((None, bytes.to_vec()));
        self
    }

    /// Every file the text links on the site's own store, held by the
    /// site and named by its answer to the attachments question: each
    /// link stands in the text where the law wrote it, and the answer
    /// lists it. `stores` names the prefixes of the site's own store, as
    /// the caller's world speaks them, the ports keep no supplier name
    /// of their own (R1). Call it after the text, as the links are read
    /// from the text this spec gives. A link outside `stores` stays
    /// unlisted: the site lists only its own store.
    pub fn listed_of_text(mut self, stores: &[&str]) -> Self {
        if let Some(text) = &self.text {
            for word in text.split(|c: char| c.is_whitespace() || "()<>[]\"'".contains(c)) {
                let store = stores.iter().any(|p| word.starts_with(*p));
                if store && !self.listed.iter().any(|l| l == word) {
                    self.listed.push(word.to_string());
                }
            }
        }
        self
    }

    pub(crate) fn apply(self, s: &mut State, at: usize, now: At) {
        let realm = s.ticket_realm();
        if let Some(login) = &self.author {
            s.items[at].author = Some(s.account(login, realm));
        }
        let item = &mut s.items[at];
        if let Some(t) = self.title {
            item.title = t;
        }
        if self.text.is_some() || !self.markers.is_empty() {
            item.text_changed();
        }
        if let Some(t) = self.text {
            item.text = t;
        }
        item.markers.extend(self.markers);
        if let Some(k) = self.kind {
            item.kind = Some(k);
        }
        if let Some(p) = self.priority {
            item.priority = p;
        }
        if let Some(t) = self.target {
            item.target = Some(t);
        }
        item.parts.extend(self.parts);
        item.blockers.extend(self.blockers);
        item.unseen.0 += self.unseen.0;
        item.unseen.1 += self.unseen.1;
        item.mentions.extend(self.mentions);
        for (mark, by) in self.marks {
            if let Some(login) = by {
                let by = Some(s.account(&login, realm));
                let mut e = TicketEvent::new(Happened::Marked(mark.clone()));
                e.by = by;
                e.at = Some(now);
                e.mark_id = s.mark_id(&mark);
                e.event_id = s.event_id(at, &e.what);
                s.items[at].history.push(e);
            }
            s.items[at].put_mark(&mark);
        }
        for seed in self.events {
            let e = match seed {
                Seed::Made(what, by, when, ided) => {
                    let mut e = TicketEvent::new(what);
                    e.by = by.map(|l| s.account(&l, realm));
                    e.at = when;
                    if ided {
                        e.event_id = s.event_id(at, &e.what);
                    }
                    e
                }
                Seed::Given(e) => e,
            };
            s.items[at].history.push(e);
        }
        for login in self.assignees {
            let a = s.account(&login, realm);
            s.items[at].assignees.push(a);
        }
        let comment_realm = if s.layout == Layout::SameItem || s.items[at].blueprint.is_some() {
            Realm::CodeHost
        } else {
            realm
        };
        for (login, body, markers) in self.comments {
            let author = Some(s.account(&login, comment_realm));
            let raw = markers.is_empty().then(|| body.clone());
            let id = s.new_comment(author, &body, markers, raw, now);
            s.items[at].comments.push(id);
        }
        for (id, login, created, edited, body) in self.notes {
            let author = Some(s.account(&login, comment_realm));
            let id = s.new_comment_at(
                author,
                crate::CommentId::new(id.to_string()),
                &body,
                created,
                edited,
            );
            s.items[at].comments.push(id);
        }
        for (name, bytes) in self.attachments {
            s.attach(at, name, bytes);
        }
        for link in self.listed {
            s.list_file(at, &link);
        }
        if let Some(raw) = self.raw {
            (s.items[at].raw, s.items[at].no_body) = (Some(raw), false);
        }
        if self.no_stable {
            s.items[at].stable = None;
        }
        if let Some(reason) = self.closed {
            let closer = Some(match self.closer {
                Some(closer) => closer,
                None => Closer::Account(s.account(OPERATOR, realm)),
            });
            let item = &mut s.items[at];
            item.open = false;
            item.reason = Some(reason.clone());
            item.closed = Some(now);
            item.closer = closer.clone();
            let mut e = TicketEvent::new(Happened::Closed { reason, closer });
            e.at = Some(now);
            item.history.push(e);
        }
        s.touch(at, now);
    }
}

/// A blueprint as a test builds it.
#[derive(Debug, Clone, Default)]
pub struct BlueprintSpec {
    pub(crate) title: Option<String>,
    pub(crate) body: Option<String>,
    pub(crate) raw: Option<String>,
    pub(crate) no_raw: bool,
    pub(crate) markers: Vec<Marker>,
    pub(crate) comments: Vec<(String, String, Vec<Marker>)>,
    pub(crate) comments_as: Vec<(crate::Account, String)>,
    pub(crate) notes: Vec<(u64, String, At, String)>,
    pub(crate) closed: bool,
    pub(crate) author: Option<String>,
    pub(crate) attachments: Vec<(Option<String>, Vec<u8>)>,
}

impl BlueprintSpec {
    /// Its title.
    pub fn title(mut self, title: &str) -> Self {
        self.title = Some(title.to_string());
        self
    }

    /// Its body.
    pub fn body(mut self, body: &str) -> Self {
        self.body = Some(body.to_string());
        self
    }

    /// Its body as the site holds it, as [`TicketSpec::raw`] says.
    pub fn raw(mut self, raw: &str) -> Self {
        (self.raw, self.no_raw) = (Some(raw.to_string()), false);
        self
    }

    /// A blueprint read gives no raw text, as the adapter's does for an
    /// answer with no body. A ticket read of the same item still gives
    /// one. It lasts through every change of the body or the markers,
    /// until a spec sets a raw text with `raw`.
    pub fn no_raw(mut self) -> Self {
        (self.raw, self.no_raw) = (None, true);
        self
    }

    /// One of our markers in its body, in the order given.
    pub fn marker(mut self, marker: Marker) -> Self {
        self.markers.push(marker);
        self
    }

    /// A comment by `login`.
    pub fn comment(mut self, login: &str, body: &str) -> Self {
        self.comments
            .push((login.to_string(), body.to_string(), Vec::new()));
        self
    }

    /// A comment by `login` with our markers beside its body.
    pub fn comment_marked(mut self, login: &str, body: &str, markers: Vec<Marker>) -> Self {
        self.comments
            .push((login.to_string(), body.to_string(), markers));
        self
    }

    /// A comment by `author` as given, after those by login: an account
    /// whose id is not the world's for its login, as one that holds the
    /// factory's login under another id.
    pub fn comment_as(mut self, author: crate::Account, body: &str) -> Self {
        self.comments_as.push((author, body.to_string()));
        self
    }

    /// A comment numbered `id` by the site, by `login`, written at `at`.
    pub fn note(mut self, id: u64, login: &str, at: At, body: &str) -> Self {
        self.notes
            .push((id, login.to_string(), at, body.to_string()));
        self
    }

    /// Closed.
    pub fn closed(mut self) -> Self {
        self.closed = true;
        self
    }

    /// Who opened it.
    pub fn author(mut self, login: &str) -> Self {
        self.author = Some(login.to_string());
        self
    }

    /// A file its body links to on the site's store.
    pub fn attachment(mut self, name: &str, bytes: &[u8]) -> Self {
        self.attachments
            .push((Some(name.to_string()), bytes.to_vec()));
        self
    }

    /// A file pasted into its body, stored as an image with no name.
    pub fn pasted(mut self, bytes: &[u8]) -> Self {
        self.attachments.push((None, bytes.to_vec()));
        self
    }

    pub(crate) fn apply(self, s: &mut State, at: usize, now: At) {
        if let Some(login) = &self.author {
            s.items[at].author = Some(s.account(login, Realm::CodeHost));
        }
        let item = &mut s.items[at];
        if let Some(t) = self.title {
            item.title = t;
        }
        if self.body.is_some() || !self.markers.is_empty() {
            item.text_changed();
        }
        if let Some(b) = self.body {
            item.text = b;
        }
        item.markers.extend(self.markers);
        for (login, body, markers) in self.comments {
            let author = Some(s.account(&login, Realm::CodeHost));
            let raw = markers.is_empty().then(|| body.clone());
            let id = s.new_comment(author, &body, markers, raw, now);
            s.items[at].comments.push(id);
        }
        for (author, body) in self.comments_as {
            let id = s.new_comment(Some(author), &body, Vec::new(), Some(body.clone()), now);
            s.items[at].comments.push(id);
        }
        for (id, login, created, body) in self.notes {
            let author = Some(s.account(&login, Realm::CodeHost));
            let id = s.new_comment_at(
                author,
                crate::CommentId::new(id.to_string()),
                &body,
                created,
                None,
            );
            s.items[at].comments.push(id);
        }
        for (name, bytes) in self.attachments {
            s.attach(at, name, bytes);
        }
        if self.raw.is_some() || self.no_raw {
            (s.items[at].raw, s.items[at].no_body) = (self.raw, self.no_raw);
        }
        if self.closed {
            let item = &mut s.items[at];
            item.open = false;
            item.reason = Some(CloseReason::Done);
            item.closed = Some(now);
        }
        s.touch(at, now);
    }
}

/// A change as a test builds it.
#[derive(Debug, Clone, Default)]
pub struct ChangeSpec {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) author: Option<String>,
    pub(crate) marks: Vec<Mark>,
    pub(crate) closes: Vec<BlueprintNo>,
    pub(crate) files: Vec<ChangedFile>,
    pub(crate) comments: Vec<(String, String)>,
    pub(crate) talks: Vec<(u64, String, At, String)>,
    pub(crate) reviews: Vec<(u64, String, At, String)>,
    pub(crate) notes: Vec<super::state::NoteRec>,
    pub(crate) events: Vec<(String, crate::ChangeHappened)>,
    pub(crate) state: Option<ChangeState>,
    pub(crate) merge_state: Option<Mergeable>,
    pub(crate) fork: bool,
    pub(crate) authorless: bool,
}

impl ChangeSpec {
    /// Its title.
    pub fn title(mut self, title: &str) -> Self {
        self.title = title.to_string();
        self
    }

    /// Its body.
    pub fn body(mut self, body: &str) -> Self {
        self.body = body.to_string();
        self
    }

    /// Who opened it.
    pub fn author(mut self, login: &str) -> Self {
        self.author = Some(login.to_string());
        self
    }

    /// A mark it carries.
    pub fn mark(mut self, mark: Mark) -> Self {
        self.marks.push(mark);
        self
    }

    /// A blueprint it closes.
    pub fn closes(mut self, no: u64) -> Self {
        self.closes.push(BlueprintNo::from(nz(no)));
        self
    }

    /// A file it changes.
    pub fn file(mut self, path: &str, added: u32, deleted: u32) -> Self {
        self.files.push(ChangedFile {
            path: RepoPath::new(path).expect("a path"),
            added,
            deleted,
        });
        self
    }

    /// A comment by `login`.
    pub fn comment(mut self, login: &str, body: &str) -> Self {
        self.comments.push((login.to_string(), body.to_string()));
        self
    }

    /// A comment of its conversation: numbered `id`, by `login`, at `at`,
    /// with this text.
    pub fn talk(mut self, id: u64, login: &str, at: At, body: &str) -> Self {
        self.talks
            .push((id, login.to_string(), at, body.to_string()));
        self
    }

    /// A review its reviewer submitted: numbered `id`, by `login`, at
    /// `at`, with this text.
    pub fn review(mut self, id: u64, login: &str, at: At, body: &str) -> Self {
        self.reviews
            .push((id, login.to_string(), at, body.to_string()));
        self
    }

    /// A note its reviewer left on a file: numbered `id`, by `login`, at
    /// `at`, on `path` at `line`, with this text.
    pub fn note(mut self, id: u64, login: &str, at: At, body: &str, path: &str, line: u32) -> Self {
        self.notes.push(super::state::NoteRec {
            id,
            login: login.to_string(),
            at,
            edited: None,
            body: body.to_string(),
            path: Some(RepoPath::new(path).expect("a path")),
            line: Some(line),
        });
        self
    }

    /// An event of its activity, by `login`, now.
    pub fn event(mut self, login: &str, what: crate::ChangeHappened) -> Self {
        self.events.push((login.to_string(), what));
        self
    }

    /// Its state.
    pub fn state(mut self, state: ChangeState) -> Self {
        self.state = Some(state);
        self
    }

    /// Whether it can merge.
    pub fn merge_state(mut self, m: Mergeable) -> Self {
        self.merge_state = Some(m);
        self
    }

    /// Whether the head lives in another repository: a fork's change, whose
    /// head is no branch of this one.
    pub fn fork(mut self, yes: bool) -> Self {
        self.fork = yes;
        self
    }

    /// Its last note on a file edited at `at`.
    pub fn note_edited(mut self, at: At) -> Self {
        if let Some(n) = self.notes.last_mut() {
            n.edited = Some(at);
        }
        self
    }

    /// The site holds no author for it: the digest's author and its
    /// relation answer as they do for a change the site gives no person
    /// for, whatever `author` was given beside this.
    pub fn authorless(mut self, yes: bool) -> Self {
        self.authorless = yes;
        self
    }
}
