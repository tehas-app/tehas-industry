//! The state a `World` holds, and the rules every port of the fake
//! shares over it: numbering, links, commits, accounts.

use std::num::NonZeroU64;
use std::sync::{Mutex, MutexGuard};

use crate::{
    Account, AccountKind, Actor, At, Attachment, BlueprintNo, Branch, ChangeEvent, ChangeNo,
    ChangeState, ChangedFile, Check, CloseReason, Closer, CommentId, CommitId, DeployCredential,
    Edit, EventId, Happened, Item, KeyText, Kind, Mark, MarkId, MarkSpec, Marker, Mergeable,
    PersonKey, Priority, ProjectId, ProjectName, Proposal, Realm, Release, RepoPath, Review, Run,
    Scope, SignInCode, StableId, Standing, Tag, TagName, Target, TargetId, TicketEvent, TicketKey,
    Token, WebLink,
};

use super::part_links::PartRecord;
use super::world::Status;

use super::world::{Wrote, FACTORY, KEY_PREFIX, OPERATOR};

/// Which setup a world answers as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Layout {
    /// Every ticket is its own blueprint, and tickets, blueprints and
    /// changes share one number space.
    SameItem,
    /// Tickets are keyed `PROJ-n`; blueprints and changes are numbered
    /// apart from them and from each other.
    Split,
}

/// A ticket, a blueprint, or both where they are one item.
#[derive(Debug, Clone)]
pub(crate) struct ItemRec {
    pub ticket: Option<TicketKey>,
    pub blueprint: Option<BlueprintNo>,
    /// The site's own id of the item, which a move keeps: the text the
    /// digest answers as `stable_id`. None where this item has none, as
    /// `TicketSpec::no_stable` leaves it.
    pub stable: Option<crate::StableId>,
    pub title: String,
    pub text: String,
    /// The raw text a spec's `raw` set, until the text or the markers
    /// change. None gives the text with its markers.
    pub raw: Option<String>,
    /// A blueprint read gives no raw text: a spec's `no_raw`.
    pub no_body: bool,
    pub markers: Vec<Marker>,
    pub open: bool,
    pub reason: Option<CloseReason>,
    pub closed: Option<At>,
    pub closer: Option<Closer>,
    pub kind: Option<Kind>,
    pub priority: Priority,
    pub marks: Vec<Mark>,
    /// The label names no mark gives (`World::label`), each with the
    /// count of `marks` it stands after: the site holds labels in the
    /// order they were put on, so a mark put on later stands after them.
    /// None is a name a mark here gives (`holds_label`).
    pub labels: Vec<(usize, String)>,
    pub target: Option<TargetId>,
    pub author: Option<Account>,
    pub editor: Option<Account>,
    pub created: At,
    pub updated: At,
    pub edited: Option<At>,
    pub revision: u64,
    pub seq: u64,
    pub history: Vec<TicketEvent>,
    pub comments: Vec<CommentId>,
    pub body_edits: Vec<Edit>,
    pub parts: Vec<TicketKey>,
    /// What the site records of its own links to its parents.
    pub part_record: PartRecord,
    pub blockers: Vec<Item>,
    /// How many open parts and blockers the handle may not see.
    pub unseen: (usize, usize),
    pub assignees: Vec<Account>,
    pub mentioned_by: Vec<ChangeNo>,
    /// The tickets this one names in its text, as its site's reader
    /// would read a mention of them: the record of `Filter.mention`.
    pub mentions: Vec<TicketKey>,
    pub attachments: Vec<(Attachment, Vec<u8>)>,
}

/// A comment on a blueprint, a note on a ticket, or a comment on a change.
#[derive(Debug, Clone)]
pub(crate) struct CommentRec {
    pub id: CommentId,
    pub author: Option<Account>,
    pub editor: Option<Account>,
    pub created: At,
    pub edited: Option<At>,
    pub body: String,
    pub markers: Vec<Marker>,
    /// The text as given to the world, markers and all; None when only
    /// the body and its typed markers were given.
    pub raw: Option<String>,
    pub revision: u64,
    pub seq: u64,
    pub edits: Vec<Edit>,
    pub gone: bool,
    pub link: WebLink,
}

/// A note on a file of a change, as a test gave it.
#[derive(Debug, Clone)]
pub(crate) struct NoteRec {
    pub id: u64,
    pub login: String,
    pub at: At,
    pub edited: Option<At>,
    pub body: String,
    pub path: Option<RepoPath>,
    pub line: Option<u32>,
}

/// A change.
#[derive(Debug, Clone)]
pub(crate) struct ChangeRec {
    pub no: ChangeNo,
    pub title: String,
    pub body: String,
    pub markers: Vec<Marker>,
    pub state: ChangeState,
    pub head: Branch,
    pub head_commit: CommitId,
    pub base: Branch,
    pub base_commit: CommitId,
    pub author: Option<Account>,
    pub draft: bool,
    pub merge_state: Mergeable,
    pub marks: Vec<Mark>,
    pub closes: Vec<BlueprintNo>,
    pub files: Vec<ChangedFile>,
    pub reviews: Vec<Review>,
    /// Reviews a test gave the world: id, login, time and text.
    pub given_reviews: Vec<(u64, String, At, String)>,
    /// Notes a test gave the world, as their reviewer left them on files.
    pub given_notes: Vec<NoteRec>,
    pub comments: Vec<CommentId>,
    pub events: Vec<ChangeEvent>,
    pub created: At,
    pub edited: Option<At>,
    pub editor: Option<Account>,
    pub seq: u64,
    /// Whether the head of this change lives in another repository.
    pub fork: bool,
}

/// A commit: its parents, message, author and every file at it.
#[derive(Debug, Clone)]
pub(crate) struct CommitRec {
    pub id: CommitId,
    pub parents: Vec<CommitId>,
    pub message: String,
    pub by: String,
    pub files: Vec<(RepoPath, Vec<u8>)>,
    /// How many commits the world had made when it made this one: its date.
    pub made: usize,
}

/// Where the fake's store keeps a file, under its site.
const FILES: &str = "files/";

/// An account of the world, by login, in every realm it serves.
#[derive(Debug, Clone)]
pub(crate) struct AccountRec {
    pub login: String,
    pub kind: AccountKind,
    pub standing: Standing,
    pub assignable: bool,
    pub organisation: bool,
    /// How it stands to the project, as an item it wrote records it.
    pub relation: crate::Relation,
}

/// A release and the bytes of its files.
#[derive(Debug, Clone)]
pub(crate) struct ReleaseRec {
    pub release: Release,
    pub bytes: Vec<Vec<u8>>,
}

/// A proposal the world opened a change for, and the head it opened at.
#[derive(Debug, Clone)]
pub(crate) struct ProposalRec {
    pub proposal: Proposal,
    pub change: ChangeNo,
    pub head: CommitId,
}

/// The id of a new world's project.
pub(crate) const PROJECT_ID: &str = "project-1";

/// Everything a world holds.
#[derive(Debug)]
pub(crate) struct State {
    pub layout: Layout,
    pub project: ProjectName,
    /// The project's own id, which a rename keeps and a project made again
    /// under its name does not.
    pub project_id: ProjectId,
    pub public: bool,
    pub tracker_on: bool,
    pub archived: bool,
    pub default_branch: Branch,
    pub items: Vec<ItemRec>,
    pub comments: Vec<CommentRec>,
    /// Issues whose comments the site refuses to give: the read of
    /// them fails, as a refused read of one issue fails.
    pub broken_comments: Vec<u64>,
    /// The numbers whose own reads cannot be read (`World::unread_item`).
    pub unread_items: Vec<u64>,
    /// Whether a same-item ticket answers its notes as the item's
    /// comments, as the site that wires both faces of one issue does.
    /// Off by default: a same-item ticket answers none.
    pub same_item_notes: bool,
    /// The user number of a login on the code host (`World::user_ids`); None
    /// for the world's own words, `id-<login>`.
    pub user_ids: Option<fn(&str) -> u64>,
    pub changes: Vec<ChangeRec>,
    /// Whether a list of changes gives bodies only where its filter names
    /// the changes. Off by default.
    pub bodies_by_number: bool,
    /// Whether a list of changes without bodies gives no size and does not
    /// say whether a change can merge. Off by default.
    pub lean_lists: bool,
    pub accounts: Vec<AccountRec>,
    pub targets: Vec<Target>,
    pub kinds: Vec<Kind>,
    pub prepared: bool,
    /// The factory's marks made one at a time.
    pub prepared_marks: Vec<Mark>,
    pub project_marks: Vec<MarkSpec>,
    /// Each mark's id by the name the site gives it now. An id is made at
    /// first sight and a rename keeps it, as a site's label ids do.
    pub mark_ids: Vec<(String, MarkId)>,
    /// The time each mark was made, by the name the site gives it now.
    /// Made once, when a prepare, an `ensure_mark` or a spec makes the
    /// mark, and a rename keeps it; a mark made another way names no time.
    pub mark_made: Vec<(String, At)>,
    /// The ids the board's answer carries, by name: what [`World::board_id`]
    /// seeded. A name it does not carry here takes the default id named
    /// from the label, as every label on a site has one; a name in
    /// [`State::board_cleared`] is the board answering the label with no
    /// id at all (#4020, #4050).
    pub board_ids: Vec<(String, MarkId)>,
    /// The names the board's answer carries with no id: what
    /// [`World::unseed_board_id`] cleared. The board's own read refuses
    /// an item carrying such a mark, as the site's board read refuses an
    /// answer whose label node has no id; the digest reads take the
    /// label and hold no id for it (#4050).
    pub board_cleared: Vec<String>,
    pub commits: Vec<CommitRec>,
    pub branches: Vec<(Branch, CommitId)>,
    pub tags: Vec<Tag>,
    pub releases: Vec<ReleaseRec>,
    /// The tag of the release the site marks latest, as a person may mark
    /// an older one; None for no marking.
    pub marked_latest: Option<TagName>,
    /// Each check run, with the App that ran it.
    pub checks: Vec<(CommitId, String, Check)>,
    pub statuses: Vec<(CommitId, Status)>,
    /// The runs of the code host's automation, oldest first.
    pub runs: Vec<Run>,
    pub links: Vec<(TicketKey, BlueprintNo)>,
    pub proposals: Vec<ProposalRec>,
    pub persons: Vec<(PersonKey, String)>,
    pub deploys: Vec<(PersonKey, DeployCredential)>,
    pub given: Vec<(PersonKey, Scope, Token)>,
    pub signed_out: Vec<PersonKey>,
    pub sign_ins: Vec<(SignInCode, String, bool)>,
    /// A person may sign in: false for a site with no client for people.
    pub sign_in_on: bool,
    /// `Tickets::count` can express `Filter::carrying_any`: false for a
    /// site whose count cannot say "at least one of".
    pub count_any_on: bool,
    /// The site whose count cannot express `Filter::carrying_any` says
    /// `Unavailable` instead of `Refused(Unsupported)`: what the plugin
    /// answers until tehas-app/tehas-factory#4539 lands the host's
    /// persisted operation gate.
    pub count_any_unavailable: bool,
    /// `CodeHost::checks` keeps the newest run of each name, whatever its
    /// App: true for a site that collapses runs across Apps.
    pub checks_collapse_apps: bool,
    /// The ways the project lets a change merge: every way, unless a test
    /// turned some off.
    pub merge_ways: crate::MergeWays,
    /// The site records when a ticket became a part of its parent.
    pub part_events_on: bool,
    /// Labels of the project by the site's own name, whatever a ticket
    /// carries.
    pub project_labels: Vec<String>,
    /// What the reads do not tell a handle that is not the factory's own.
    pub untold: Vec<crate::Untold>,
    /// Where the delta of the changes stops (`World::hold_changes`).
    pub held_from: Option<u64>,
    /// Where each of the three deltas stops (`World::hold_touched`).
    pub touched_from: Option<u64>,
    /// The changes that a delta goes on past, each with how many reads do not
    /// give it (`World::give_change_late`).
    pub late: Vec<(u64, u32)>,
    /// The bytes of a delta's cursor (`World::long_cursors`).
    pub cursor_len: usize,
    /// The same for the factory's own handles: empty on a sound site.
    pub untold_ours: Vec<crate::Untold>,
    pub grant_projects: Vec<ProjectName>,
    pub wrote: Vec<Wrote>,
    /// The actor of each request a `FakeSite` sent, oldest first.
    pub sent: Vec<Actor>,
    pub seq: u64,
    pub next_id: u64,
    pub next_ticket: u64,
    pub next_blueprint: u64,
    pub next_change: u64,
    pub next_commit: u64,
    /// The listed files the store cannot hand out: each fetch of one ends
    /// with the host's word of an unreachable site. Taught by the test
    /// with `World::fail_store_file`, as a law teaches a fetch to fail.
    pub unreachable_files: Vec<crate::AttachmentId>,
}

/// Where the first blueprint and change of a split world are numbered, so
/// a caller that takes one for another finds nothing.
const SPLIT_BLUEPRINTS: u64 = 101;
const SPLIT_CHANGES: u64 = 501;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn nz(n: u64) -> NonZeroU64 {
    NonZeroU64::new(n).unwrap_or(NonZeroU64::MIN)
}

fn link(path: String) -> WebLink {
    WebLink::new(format!("https://fake.test/{path}"))
        .unwrap_or_else(|_| WebLink::new("https://fake.test/").expect("a fixed link"))
}

impl State {
    /// The id of a mark, made at first sight; None for a mark that names
    /// no word. Made once and kept in the table, so a rename keeps it, and
    /// the board's answer gives the same id by default (#4050).
    pub(crate) fn mark_id(&mut self, mark: &Mark) -> Option<MarkId> {
        let name = super::site::mark_name(mark);
        if name.is_empty() {
            return None;
        }
        if let Some((_, id)) = self
            .mark_ids
            .iter()
            .find(|(n, _)| super::same_label(n, &name))
        {
            return Some(id.clone());
        }
        let id = self.default_id(&name);
        self.mark_ids.push((name, id.clone()));
        Some(id)
    }

    /// The default id of a label, the shape a site's label ids have. A
    /// tail names it when a renamed label still holds the plain one, so
    /// a recreated label is a new one, with an id of its own (#4050).
    fn default_id(&self, name: &str) -> MarkId {
        let mut id = MarkId::new(format!("LA_{name}"));
        let mut n = 1;
        while self.mark_ids.iter().any(|(_, taken)| taken == &id) {
            n += 1;
            id = MarkId::new(format!("LA_{name}-{n}"));
        }
        id
    }

    /// Record the time a mark was made, once: the first making of its
    /// name stands, a later one changes nothing. A mark naming no word
    /// keeps no time, as the marks read answers none for it.
    pub(crate) fn make_mark(&mut self, mark: &Mark, at: At) {
        let name = super::site::mark_name(mark);
        if name.is_empty() {
            return;
        }
        if !self
            .mark_made
            .iter()
            .any(|(n, _)| super::same_label(n, &name))
        {
            self.mark_made.push((name, at));
        }
    }

    /// The time the marks read answers for when a mark was made, or
    /// None where nothing made it at a known time.
    pub(crate) fn mark_made_at(&self, mark: &Mark) -> Option<At> {
        let name = super::site::mark_name(mark);
        if name.is_empty() {
            return None;
        }
        self.mark_made
            .iter()
            .find(|(n, _)| super::same_label(n, &name))
            .map(|(_, at)| *at)
    }

    /// Seed the id the board's read gives for a mark, as a test that
    /// stands it beside the marks read. An empty name seeds nothing; a
    /// second seeding of the same name replaces the id.
    pub(crate) fn seed_board_id(&mut self, mark: &Mark, id: MarkId) {
        let name = super::site::mark_name(mark);
        if name.is_empty() {
            return;
        }
        self.board_ids.retain(|(n, _)| !super::same_label(n, &name));
        self.board_cleared.retain(|n| !super::same_label(n, &name));
        self.board_ids.push((name, id));
    }

    /// Clear the id the board's answer carries for a mark: the board
    /// answers the label with no id, and its own read refuses an item
    /// carrying it, as the site's board read refuses such an answer; the
    /// digest reads take the label and hold no id for it (#4050). An
    /// empty name clears nothing; seeding the name again lifts the clear.
    pub(crate) fn unseed_board_id(&mut self, mark: &Mark) {
        let name = super::site::mark_name(mark);
        if name.is_empty() {
            return;
        }
        self.board_ids.retain(|(n, _)| !super::same_label(n, &name));
        if !self
            .board_cleared
            .iter()
            .any(|n| super::same_label(n, &name))
        {
            self.board_cleared.push(name);
        }
    }

    /// The id the board's answer carries for a name: the seeded one, or
    /// the id the marks read gave the label, or the default named from
    /// it, as every label on a site carries one. None where the answer
    /// carries the label with no id (#4050).
    pub(crate) fn board_id_of(&self, name: &str) -> Option<MarkId> {
        if name.is_empty()
            || self
                .board_cleared
                .iter()
                .any(|n| super::same_label(n, name))
        {
            return None;
        }
        Some(
            self.board_ids
                .iter()
                .find(|(n, _)| super::same_label(n, name))
                .or_else(|| {
                    self.mark_ids
                        .iter()
                        .find(|(n, _)| super::same_label(n, name))
                })
                .map(|(_, id)| id.clone())
                .unwrap_or_else(|| self.default_id(name)),
        )
    }

    /// The id of the event `what` about to join the history of the item
    /// at `at`, for a mark event alone. An item's history only grows, so
    /// its place and length name the event.
    pub(crate) fn event_id(&self, at: usize, what: &Happened) -> Option<EventId> {
        matches!(what, Happened::Marked(_) | Happened::Unmarked(_)).then(|| {
            EventId::new(format!(
                "event-{}-{}",
                at + 1,
                self.items[at].history.len() + 1
            ))
        })
    }

    /// Renames the mark `from` to `to` where the site holds it: its id
    /// stays, and every item, change and event that names it names `to`,
    /// as a site's label events give a label's current name.
    pub(crate) fn rename_mark(&mut self, from: &Mark, to: &Mark) {
        let id = self.mark_id(from);
        let (old, new) = (super::site::mark_name(from), super::site::mark_name(to));
        self.mark_ids
            .retain(|(n, _)| !super::same_label(n, &new) && !super::same_label(n, &old));
        if let Some(id) = id {
            self.mark_ids.push((new.clone(), id));
        }
        let made = self
            .mark_made
            .iter()
            .find(|(n, _)| super::same_label(n, &old))
            .map(|(_, at)| *at);
        self.mark_made
            .retain(|(n, _)| !super::same_label(n, &new) && !super::same_label(n, &old));
        if let Some(at) = made {
            self.mark_made.push((new.clone(), at));
        }
        let rename = |m: &mut Mark| {
            if super::same_mark(m, from) {
                *m = to.clone();
            }
        };
        for item in &mut self.items {
            // The site holds a name once: renaming onto a name another of
            // its marks holds already drops the old one, not leaving two
            // equal. A rename naming only the case of the mark itself is
            // that mark, not another: it renames, as a code host does.
            let onto_other = item
                .marks
                .iter()
                .any(|x| super::same_mark(x, to) && !super::same_mark(x, from));
            if onto_other {
                item.marks.retain(|m| !super::same_mark(m, from));
            } else {
                item.marks.iter_mut().for_each(rename);
            }
            if item.marks.iter().any(|x| super::same_mark(x, to)) {
                item.labels.retain(|(_, n)| !super::same_label(n, &new));
            }
            for e in &mut item.history {
                if let crate::Happened::Marked(m) | crate::Happened::Unmarked(m) = &mut e.what {
                    rename(m);
                }
            }
        }
        for c in &mut self.changes {
            c.marks.iter_mut().for_each(rename);
        }
        if let Mark::Project(name) = from {
            let spec = self
                .project_marks
                .iter()
                .position(|m| super::same_label(m.name.as_str(), name.as_str()));
            if let Some(at) = spec {
                match to {
                    Mark::Project(to) => self.project_marks[at].name = to.clone(),
                    _ => {
                        self.project_marks.remove(at);
                    }
                }
            }
        }
    }

    /// The answer of a read of `n` alone, or of several with it, where the
    /// world was told it cannot be read.
    pub(crate) fn readable(&self, n: u64) -> crate::Got<()> {
        match self.unread_items.contains(&n) {
            true => Err(crate::Outcome::Unread(crate::Unread::TooLarge)),
            false => Ok(()),
        }
    }

    pub(crate) fn new(layout: Layout) -> Self {
        let (blueprints, changes) = match layout {
            Layout::SameItem => (1, 1),
            Layout::Split => (SPLIT_BLUEPRINTS, SPLIT_CHANGES),
        };
        let mut state = State {
            layout,
            project: ProjectName::new("fake/project"),
            project_id: ProjectId::new(PROJECT_ID),
            public: true,
            tracker_on: true,
            archived: false,
            default_branch: Branch::new("main").expect("a branch"),
            items: Vec::new(),
            comments: Vec::new(),
            broken_comments: Vec::new(),
            unread_items: Vec::new(),
            same_item_notes: false,
            user_ids: None,
            changes: Vec::new(),
            bodies_by_number: false,
            lean_lists: false,
            accounts: Vec::new(),
            targets: Vec::new(),
            kinds: vec![Kind::Feature, Kind::Bug, Kind::Task, Kind::Epic],
            prepared: false,
            prepared_marks: Vec::new(),
            project_marks: Vec::new(),
            mark_ids: Vec::new(),
            mark_made: Vec::new(),
            board_ids: Vec::new(),
            board_cleared: Vec::new(),
            commits: Vec::new(),
            branches: Vec::new(),
            tags: Vec::new(),
            releases: Vec::new(),
            marked_latest: None,
            checks: Vec::new(),
            statuses: Vec::new(),
            runs: Vec::new(),
            links: Vec::new(),
            proposals: Vec::new(),
            persons: Vec::new(),
            deploys: Vec::new(),
            given: Vec::new(),
            signed_out: Vec::new(),
            sign_ins: Vec::new(),
            sign_in_on: true,
            count_any_on: true,
            count_any_unavailable: false,
            checks_collapse_apps: false,
            merge_ways: crate::MergeWays {
                merge: true,
                squash: true,
                rebase: true,
            },
            part_events_on: true,
            project_labels: Vec::new(),
            untold: Vec::new(),
            held_from: None,
            touched_from: None,
            late: Vec::new(),
            cursor_len: 0,
            untold_ours: Vec::new(),
            grant_projects: Vec::new(),
            wrote: Vec::new(),
            sent: Vec::new(),
            seq: 0,
            next_id: 1,
            next_ticket: 1,
            next_blueprint: blueprints,
            next_change: changes,
            next_commit: 1,
            unreachable_files: Vec::new(),
        };
        state.grant_projects.push(state.project.clone());
        state.add_account(FACTORY, AccountKind::Ours, Standing::Write);
        state.add_account(OPERATOR, AccountKind::Person, Standing::Admin);
        let root = state.new_commit(Vec::new(), "the first commit", FACTORY, Vec::new());
        let main = state.default_branch.clone();
        state.branches.push((main, root));
        state
    }

    pub fn add_account(&mut self, login: &str, kind: AccountKind, standing: Standing) {
        match self.accounts.iter_mut().find(|a| a.login == login) {
            Some(a) => {
                a.kind = kind;
                a.standing = standing;
            }
            None => self.accounts.push(AccountRec {
                login: login.to_string(),
                kind,
                standing,
                assignable: standing != Standing::None,
                organisation: false,
                relation: crate::Relation::Outside,
            }),
        }
    }

    /// The realm of the tickets port's accounts.
    pub fn ticket_realm(&self) -> Realm {
        match self.layout {
            Layout::SameItem => Realm::CodeHost,
            Layout::Split => Realm::Tickets,
        }
    }

    /// An account by login, in a realm. Its id is the realm's own.
    pub fn account(&self, login: &str, realm: Realm) -> Account {
        let kind = self
            .accounts
            .iter()
            .find(|a| a.login == login)
            .map_or(AccountKind::Person, |a| a.kind);
        Account {
            realm,
            login: crate::Login::new(login),
            id: Some(self.id_of(login, realm)),
            kind,
        }
    }

    /// The id of `login` in a realm: the number the world was given, or its
    /// own word.
    pub fn id_of(&self, login: &str, realm: Realm) -> crate::AccountId {
        match self.user_ids {
            Some(of) if realm == Realm::CodeHost && login != FACTORY => {
                crate::AccountId::new(of(login).to_string())
            }
            _ => account_id(login, realm),
        }
    }

    /// How the author of an item stands to the project: `Outside` for an
    /// account the world gave no relation; None for no author.
    pub fn relation_of(&self, author: Option<&Account>) -> Option<crate::Relation> {
        let login = author?.login.as_str();
        Some(
            self.accounts
                .iter()
                .find(|a| a.login == login)
                .map_or(crate::Relation::Outside, |a| a.relation),
        )
    }

    /// A file on the site's store, linked from the end of the item's text
    /// on a line of its own, as a person pastes it.
    pub fn attach(&mut self, at: usize, name: Option<String>, bytes: Vec<u8>) {
        let id = crate::AttachmentId::new(self.fresh_id("file"));
        let link = super::site::web(&format!("{FILES}{}", id.as_str()));
        let item = &mut self.items[at];
        if !item.text.is_empty() {
            item.text.push('\n');
        }
        item.text.push_str(link.as_str());
        item.text_changed();
        let mut a = Attachment::new(id, link);
        a.name = name;
        a.size = Some(bytes.len() as u64);
        item.attachments.push((a, bytes));
    }

    /// A file the site holds on its store, listed as the item's text
    /// already links it: the answer to the attachments question names it,
    /// with the name the site gives when the link's last road segment
    /// carries an ending, and no size told. The caller types by that name,
    /// as it does on the site: a file whose name speaks a kind it keeps no
    /// bytes of is known by the name and need not be fetched. The text
    /// keeps the link where the law wrote it; nothing is added to it. A
    /// link the item already lists is not listed twice: the site knows its
    /// file once, so a law that tells the issue again keeps the one
    /// attachment, its id and the bytes taught under it.
    pub fn list_file(&mut self, at: usize, link: &str) {
        if self.items[at]
            .attachments
            .iter()
            .any(|(a, _)| a.link.as_str() == link)
        {
            return;
        }
        let id = crate::AttachmentId::new(self.fresh_id("file"));
        let link = crate::WebLink::new(link).expect("the law links a whole web address");
        let mut a = Attachment::new(id, link);
        a.name = a
            .link
            .as_str()
            .rsplit('/')
            .next()
            .filter(|last| !last.is_empty() && last.contains('.'))
            .map(|last| last.to_string());
        self.items[at].attachments.push((a, Vec::new()));
    }

    /// The bytes the store holds for a file it lists: the answer to the
    /// attachments question named the link and the world now says what the
    /// store keeps under it, so the fetch hands them out. Whether an
    /// attachment of that link stands at all.
    pub fn give_file_bytes(&mut self, link: &str, bytes: Vec<u8>) -> bool {
        for item in &mut self.items {
            for (a, held) in &mut item.attachments {
                if a.link.as_str() == link {
                    *held = bytes;
                    return true;
                }
            }
        }
        false
    }

    /// A listed file the store cannot hand out: its fetch ends with the
    /// host's word of an unreachable site, and no byte is written.
    /// Whether an attachment of that link stands at all.
    pub fn fail_file(&mut self, link: &str) -> bool {
        let id = self
            .items
            .iter()
            .flat_map(|i| i.attachments.iter())
            .find(|(a, _)| a.link.as_str() == link)
            .map(|(a, _)| a.id.clone());
        match id {
            Some(id) => {
                if !self.unreachable_files.contains(&id) {
                    self.unreachable_files.push(id);
                }
                true
            }
            None => false,
        }
    }

    /// The files a text links to on the fake's store, in the order it
    /// links them, each once: a name and size from the world where it
    /// holds the file. A word names a file two ways: as one of the fake's
    /// own cites, or as the link of a file the world holds on an item,
    /// what a law seeded with `list_file` and `give_file_bytes`, as the
    /// site knows a pasted reply image by the address it hands out.
    pub fn attachments_in(&self, text: &str) -> Vec<Attachment> {
        let prefix = super::site::web(FILES);
        let mut found: Vec<Attachment> = Vec::new();
        for word in text.split(|c: char| c.is_whitespace() || "()<>[]\"'".contains(c)) {
            if let Some(id) = word.strip_prefix(prefix.as_str()) {
                if id.is_empty() || found.iter().any(|a| a.id.as_str() == id) {
                    continue;
                }
                let held = self
                    .items
                    .iter()
                    .flat_map(|i| i.attachments.iter())
                    .find(|(a, _)| a.id.as_str() == id)
                    .map(|(a, _)| a.clone());
                found.push(held.unwrap_or_else(|| {
                    Attachment::new(
                        crate::AttachmentId::new(id),
                        super::site::web(&format!("{FILES}{id}")),
                    )
                }));
                continue;
            }
            // Not a cite of the fake: a word may yet stand for a file the
            // world holds on an item, named by the link it lists it under.
            let held = self
                .items
                .iter()
                .flat_map(|i| i.attachments.iter())
                .find(|(a, _)| a.link.as_str() == word)
                .map(|(a, _)| a.clone());
            if let Some(a) = held.filter(|a| !found.iter().any(|f| f.id.as_str() == a.id.as_str()))
            {
                found.push(a);
            }
        }
        found
    }

    /// The login an account id names in a realm, if the world has it.
    pub fn login_of(&self, id: &crate::AccountId, realm: Realm) -> Option<&AccountRec> {
        self.accounts
            .iter()
            .find(|a| account_id(&a.login, realm) == *id || self.id_of(&a.login, realm) == *id)
    }

    /// Bump the world's version, the one every change token and cursor
    /// reads.
    pub fn bump(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    pub fn fresh_id(&mut self, what: &str) -> String {
        let id = format!("{what}-{}", self.next_id);
        self.next_id += 1;
        id
    }

    pub fn ticket_link(&self, key: &TicketKey) -> WebLink {
        let project = self.project.as_str();
        match key {
            TicketKey::Number(n) => link(format!("{project}/t/{n}")),
            TicketKey::Key(k) => link(format!("{project}/t/{}", k.as_str())),
        }
    }

    pub fn blueprint_link(&self, no: BlueprintNo) -> WebLink {
        link(format!("{}/b/{}", self.project.as_str(), no.get()))
    }

    pub fn change_link(&self, no: ChangeNo) -> WebLink {
        link(format!("{}/c/{}", self.project.as_str(), no.get()))
    }

    pub fn comment_link(&self, id: &CommentId) -> WebLink {
        link(format!("{}/n/{}", self.project.as_str(), id.as_str()))
    }

    pub fn release_link(&self, tag: &TagName) -> WebLink {
        link(format!("{}/r/{}", self.project.as_str(), tag.as_str()))
    }

    /// The item of a ticket.
    pub fn ticket_at(&self, key: &TicketKey) -> Option<usize> {
        self.items
            .iter()
            .position(|i| i.ticket.as_ref() == Some(key))
    }

    /// The item of a blueprint.
    pub fn blueprint_at(&self, no: BlueprintNo) -> Option<usize> {
        self.items.iter().position(|i| i.blueprint == Some(no))
    }

    /// Move the ticket `from` to the key `to`, as a move moves an item on
    /// the site: the key changes and the item's own stable id keeps, and
    /// what named the old key names the new one. Where ticket and
    /// blueprint are one item the blueprint moves with it, so the item
    /// stays one item. False where there is no ticket at `from`, an item
    /// already holds `to` or its blueprint number, or ticket and blueprint
    /// are one item and `to` is a key, not a number. A move to a key the
    /// fake would hand out later moves its counter past it, so no new
    /// ticket gets the moved one's key.
    pub fn move_ticket(&mut self, from: &TicketKey, to: TicketKey) -> bool {
        let Some(at) = self.ticket_at(from) else {
            return false;
        };
        if self.ticket_at(&to).is_some_and(|other| other != at) {
            return false;
        }
        let blueprint = match (self.layout, self.items[at].blueprint, &to) {
            (Layout::SameItem, Some(_), TicketKey::Number(n)) => {
                let no = BlueprintNo::from(*n);
                if self.blueprint_at(no).is_some_and(|other| other != at) {
                    return false;
                }
                Some(no)
            }
            (Layout::SameItem, Some(_), TicketKey::Key(_)) => return false,
            (_, blueprint, _) => blueprint,
        };
        let issued = match &to {
            TicketKey::Number(n) => Some(n.get()),
            TicketKey::Key(k) => k
                .as_str()
                .strip_prefix(KEY_PREFIX)
                .and_then(|n| n.parse::<u64>().ok()),
        };
        if let Some(n) = issued {
            self.next_ticket = self.next_ticket.max(n.saturating_add(1));
        }
        self.items[at].ticket = Some(to.clone());
        self.items[at].blueprint = blueprint;
        for item in self.items.iter_mut() {
            for p in item.parts.iter_mut() {
                if *p == *from {
                    *p = to.clone();
                }
            }
            for e in item.part_record.events.iter_mut() {
                if e.parent == *from {
                    e.parent = to.clone();
                }
            }
            for b in item.blockers.iter_mut() {
                if let Item::Ticket(k) = b {
                    if *k == *from {
                        *k = to.clone();
                    }
                }
            }
        }
        for (k, _) in self.links.iter_mut() {
            if *k == *from {
                *k = to.clone();
            }
        }
        true
    }

    pub fn change_at(&self, no: ChangeNo) -> Option<usize> {
        self.changes.iter().position(|c| c.no == no)
    }

    pub fn comment_at(&self, id: &CommentId) -> Option<usize> {
        self.comments.iter().position(|c| c.id == *id)
    }

    pub fn commit(&self, id: &CommitId) -> Option<&CommitRec> {
        self.commits.iter().find(|c| c.id == *id)
    }

    pub fn branch_at(&self, name: &Branch) -> Option<CommitId> {
        self.branches
            .iter()
            .find(|(b, _)| b == name)
            .map(|(_, c)| c.clone())
    }

    /// Point a branch at a commit, made if not there. An open change from
    /// the branch follows it.
    pub fn set_branch(&mut self, name: &Branch, at: CommitId) {
        match self.branches.iter_mut().find(|(b, _)| b == name) {
            Some((_, c)) => *c = at.clone(),
            None => self.branches.push((name.clone(), at.clone())),
        }
        let tips: Vec<Option<CommitId>> = self
            .changes
            .iter()
            .map(|c| self.branch_at(&c.base))
            .collect();
        for (change, tip) in self.changes.iter_mut().zip(tips) {
            if change.head == *name && change.state == ChangeState::Open {
                change.head_commit = at.clone();
                if let Some(tip) = tip {
                    change.base_commit = tip;
                }
            }
        }
    }

    /// A new commit over `parents`, its files the first parent's with
    /// `files` written over them. Its id comes from a counter, never a
    /// digest.
    pub fn new_commit(
        &mut self,
        parents: Vec<CommitId>,
        message: &str,
        by: &str,
        files: Vec<(RepoPath, Vec<u8>)>,
    ) -> CommitId {
        let id = CommitId::new(format!("{:040x}", self.next_commit)).expect("forty hex digits");
        self.next_commit += 1;
        let mut tree = parents
            .first()
            .and_then(|p| self.commit(p))
            .map(|c| c.files.clone())
            .unwrap_or_default();
        for (path, bytes) in files {
            match tree.iter_mut().find(|(p, _)| *p == path) {
                Some((_, b)) => *b = bytes,
                None => tree.push((path, bytes)),
            }
        }
        self.commits.push(CommitRec {
            id: id.clone(),
            parents,
            message: message.to_string(),
            by: by.to_string(),
            files: tree,
            made: self.commits.len(),
        });
        id
    }

    /// Every commit reachable from `from`, itself included.
    pub fn ancestors(&self, from: &CommitId) -> Vec<CommitId> {
        let mut seen: Vec<CommitId> = Vec::new();
        let mut todo = vec![from.clone()];
        while let Some(id) = todo.pop() {
            if seen.contains(&id) {
                continue;
            }
            if let Some(c) = self.commit(&id) {
                todo.extend(c.parents.iter().cloned());
            }
            seen.push(id);
        }
        seen
    }

    /// A new ticket's key, and where ticket and blueprint are one item, its
    /// blueprint's number.
    pub fn next_ticket_key(&mut self) -> (TicketKey, Option<BlueprintNo>) {
        match self.layout {
            Layout::SameItem => {
                let n = self.next_shared();
                (TicketKey::Number(nz(n)), BlueprintNo::new(n))
            }
            Layout::Split => {
                let n = self.next_ticket;
                self.next_ticket += 1;
                (split_key(n), None)
            }
        }
    }

    pub fn next_blueprint_no(&mut self) -> (BlueprintNo, Option<TicketKey>) {
        match self.layout {
            Layout::SameItem => {
                let n = self.next_shared();
                (BlueprintNo::from(nz(n)), Some(TicketKey::Number(nz(n))))
            }
            Layout::Split => {
                let n = self.next_blueprint;
                self.next_blueprint += 1;
                (BlueprintNo::from(nz(n)), None)
            }
        }
    }

    pub fn next_change_no(&mut self) -> ChangeNo {
        match self.layout {
            Layout::SameItem => ChangeNo::from(nz(self.next_shared())),
            Layout::Split => {
                let n = self.next_change;
                self.next_change += 1;
                ChangeNo::from(nz(n))
            }
        }
    }

    /// The next number of the one space a same-item world shares.
    fn next_shared(&mut self) -> u64 {
        let used = self
            .items
            .iter()
            .filter_map(|i| i.blueprint.map(BlueprintNo::get))
            .chain(self.changes.iter().map(|c| c.no.get()))
            .max()
            .unwrap_or(0);
        let n = self.next_ticket.max(used + 1);
        self.next_ticket = n + 1;
        n
    }

    /// A new item, ticket, blueprint or both, open, made now by `author`.
    pub fn new_item(
        &mut self,
        ticket: Option<TicketKey>,
        blueprint: Option<BlueprintNo>,
        author: Option<Account>,
        now: At,
    ) -> usize {
        let seq = self.bump();
        // The stable id rides on the item's own sequence number, not on
        // `fresh_id`: a fresh id here would shift every comment, mark and
        // event id the fake hands out after it, which callers name.
        let stable =
            StableId::new(format!("item-{seq}")).expect("the fake's own item id keeps the rule");
        self.items.push(ItemRec {
            ticket,
            blueprint,
            stable: Some(stable),
            title: String::new(),
            text: String::new(),
            raw: None,
            no_body: false,
            markers: Vec::new(),
            open: true,
            reason: None,
            closed: None,
            closer: None,
            kind: None,
            priority: Priority::Normal,
            marks: Vec::new(),
            labels: Vec::new(),
            target: None,
            author,
            editor: None,
            created: now,
            updated: now,
            edited: None,
            revision: 1,
            seq,
            history: Vec::new(),
            comments: Vec::new(),
            body_edits: Vec::new(),
            parts: Vec::new(),
            part_record: PartRecord::default(),
            blockers: Vec::new(),
            unseen: (0, 0),
            assignees: Vec::new(),
            mentioned_by: Vec::new(),
            mentions: Vec::new(),
            attachments: Vec::new(),
        });
        self.items.len() - 1
    }

    /// A new comment, kept on the item or the change the caller names.
    pub fn new_comment(
        &mut self,
        author: Option<Account>,
        body: &str,
        markers: Vec<Marker>,
        raw: Option<String>,
        now: At,
    ) -> CommentId {
        let id = CommentId::new(self.fresh_id("comment"));
        let seq = self.bump();
        let link = self.comment_link(&id);
        self.comments.push(CommentRec {
            id: id.clone(),
            author,
            editor: None,
            created: now,
            edited: None,
            body: body.to_string(),
            markers,
            raw,
            revision: 1,
            seq,
            edits: Vec::new(),
            gone: false,
            link,
        });
        id
    }

    /// A comment with a number and a time a test gave it.
    pub fn new_comment_at(
        &mut self,
        author: Option<Account>,
        id: CommentId,
        body: &str,
        created: At,
        edited: Option<At>,
    ) -> CommentId {
        let seq = self.bump();
        let link = self.comment_link(&id);
        self.comments.push(CommentRec {
            id: id.clone(),
            author,
            editor: None,
            created,
            edited,
            body: body.to_string(),
            markers: Vec::new(),
            raw: Some(body.to_string()),
            revision: 1,
            seq,
            edits: Vec::new(),
            gone: false,
            link,
        });
        id
    }

    /// Whether a login may write to the project, as its standing here
    /// says; None for a name the site does not know.
    pub fn may_write(&self, login: &str) -> Option<bool> {
        self.accounts
            .iter()
            .find(|a| a.login == login)
            .map(|a| a.standing >= crate::Standing::Write)
    }

    /// The item changed: a new revision, seen by the next delta.
    pub fn touch(&mut self, at: usize, now: At) {
        let seq = self.bump();
        let item = &mut self.items[at];
        item.revision += 1;
        item.seq = seq;
        item.updated = now;
    }
}

/// An account's id in a realm: the world's own spelling, stable across
/// renames because the world never renames.
pub(crate) fn account_id(login: &str, realm: Realm) -> crate::AccountId {
    if login == FACTORY {
        return crate::AccountId::new(super::world::FACTORY_ID.to_string());
    }
    match realm {
        Realm::CodeHost => crate::AccountId::new(format!("id-{login}")),
        Realm::Issues => crate::AccountId::new(format!("iid-{login}")),
        Realm::Tickets => crate::AccountId::new(format!("tid-{login}")),
    }
}

/// A split world's ticket key of number `n`.
pub(crate) fn split_key(n: u64) -> TicketKey {
    TicketKey::Key(KeyText::new(format!("{KEY_PREFIX}{n}")).expect("a key"))
}
