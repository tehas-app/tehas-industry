//! The code host port: changes, branches, files, checks, merges, tags,
//! releases and the git remote, and its two traits, `CodeHost` and
//! `CodeHostWrites`.

use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::mark::unknown_tag;
use crate::{
    unknown, Account, AccountId, Applied, At, Blobs, BlueprintNo, Body, Bound, Branch, ChangeNo,
    Cites, Comment, CommentId, CommitId, Cursor, Did, FileName, GitRemote, Got, Login, Mark,
    Marker, MarkerEdit, Outcome, Posted, ProjectId, ProjectName, Ref, Refusal, Relation, ReleaseId,
    RepoPath, Reports, Rev, Secret, Sum, TagName, Token, Took, Untold, WebLink, Whole, Window,
};

/// What the code host says of the project. `tracker-on`: the code host's
/// own tracker is on, so it can hold blueprints (and tickets, where they
/// come from it).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Facts {
    /// The project's own id on the site, which a rename or a move keeps;
    /// None from a site that gives none. A write handle pinned to an id
    /// refuses every write where this is not it, None among them.
    pub id: Option<ProjectId>,
    /// The project's current name, after any rename or move. Where the
    /// site holds it to be the project the handle was made for, it is the
    /// configured spelling, so a name that differs means the project
    /// moved. The adapter folds the site's case.
    pub name: ProjectName,
    /// Anyone may read it.
    pub public: bool,
    /// The code host's own tracker is on.
    pub tracker_on: bool,
    /// It is archived.
    pub archived: bool,
    /// The branch changes go into by default.
    pub default_branch: Branch,
}

new!(
    Facts {
        name: ProjectName,
        default_branch: Branch
    },
    id,
    public,
    tracker_on,
    archived
);

/// Whether a change can merge now. A conflict wins: a change whose
/// branch conflicts with its base is `no` of `conflict`, whatever else
/// holds it. While the site has not worked out whether it conflicts, the
/// answer is `unknown`, never another reason, so a conflicting draft never
/// reads as `no` of `draft` and is asked again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mergeable {
    /// It can.
    Yes,
    /// It cannot, for this reason; `conflict` before every other.
    No(NotMergeable),
    /// The site has not worked it out yet, a conflict among it.
    #[default]
    Unknown,
}

/// Why a change cannot merge now, in the words both code hosts have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum NotMergeable {
    /// Its branch conflicts with the base.
    Conflict,
    /// Its branch is behind the base.
    Behind,
    /// Its checks fail.
    ChecksFailing,
    /// It wants a review.
    ReviewWanted,
    /// It is a draft.
    Draft,
    /// A rule of the site holds it.
    Blocked,
    /// A reason this copy does not know.
    #[serde(other)]
    Unknown,
}

/// Whether a change is open, merged or closed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChangeState {
    /// Open.
    Open,
    /// Merged.
    Merged {
        /// When.
        at: At,
        /// Who merged it, if the site says.
        by: Option<Account>,
        /// The commit it merged as. None when the site holds no merge
        /// commit for it (an old or rewritten history): a reader that
        /// needs a base to diff fails closed.
        commit: Option<CommitId>,
    },
    /// Closed unmerged.
    Closed {
        /// When.
        at: At,
    },
}

/// The size of a change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Size {
    /// How many files it changes.
    pub files: u32,
    /// How many lines it adds.
    pub added: u32,
    /// How many lines it deletes.
    pub deleted: u32,
}

/// A change's fields without its files, reviews or comments.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChangeDigest {
    /// The change.
    pub no: ChangeNo,
    /// Its title.
    pub title: String,
    /// Open, merged or closed.
    pub state: ChangeState,
    /// The branch it merges from.
    pub head: Branch,
    /// The commit at its head.
    pub head_commit: CommitId,
    /// The branch it merges into.
    pub base: Branch,
    /// The base commit the site records for the change, from the same
    /// answer as `head-commit`: what a hook names as the change's base. It
    /// may lag the tip of `base`, which the `branch` read gives.
    pub base_commit: CommitId,
    /// Who opened it; None where the site names nobody.
    pub author: Option<Account>,
    /// How its author stands to the project, as the site records it with
    /// the change; None where the site does not say.
    #[serde(default)]
    pub author_relation: Option<Relation>,
    /// Its head is in another project.
    pub from_fork: bool,
    /// It is a draft.
    pub draft: bool,
    /// Whether it can merge now.
    pub merge_state: Mergeable,
    /// The marks it carries.
    pub marks: Vec<Mark>,
    /// The blueprints this change says it closes, as the site records it.
    /// A site may record none for a change into a branch other than the
    /// default: `says-closes` reads the text.
    pub closes: Vec<Ref<BlueprintNo>>,
    /// The blueprints the change's text names with the site's closing
    /// syntax, whatever its base. Given when the filter asks for bodies,
    /// empty otherwise. The adapter owns the syntax.
    #[serde(default)]
    pub says_closes: Vec<Ref<BlueprintNo>>,
    /// Its size, if the site says.
    pub size: Option<Size>,
    /// Given when the filter asks for bodies. Without our markers, as every
    /// body.
    pub body: Option<String>,
    /// When it was opened.
    pub created: At,
    /// When the site last saw the change change, as it records it: at or
    /// after `created`, `edited` and its merge or close. A caller compares
    /// it with a time it stored.
    pub updated: At,
    /// When its title or body was last edited; None when unedited.
    pub edited: Option<At>,
    /// The last account to edit the change's title or body; None when
    /// unedited. Where the site names nobody any more: ghost, with no id.
    pub editor: Option<Account>,
    /// Where a person opens it.
    pub link: WebLink,
}

new!(
    ChangeDigest {
        no: ChangeNo,
        state: ChangeState,
        head: Branch,
        head_commit: CommitId,
        base: Branch,
        base_commit: CommitId,
        created: At,
        updated: At,
        link: WebLink
    },
    title,
    author,
    author_relation,
    from_fork,
    draft,
    merge_state,
    marks,
    closes,
    says_closes,
    size,
    body,
    edited,
    editor
);

/// A change, read whole.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Change {
    /// Its fields.
    pub digest: ChangeDigest,
    /// Its body, without our markers.
    pub body: String,
    /// The files it changes.
    pub files: Vec<ChangedFile>,
    /// Every review, not the latest of each reviewer: a consumer takes the
    /// latest per reviewer and reads the verdict `unknown` as no approval
    /// (Decided 112).
    pub reviews: Vec<Review>,
    /// Its comments.
    pub comments: Vec<Comment>,
}

new!(
    Change {
        digest: ChangeDigest
    },
    body,
    files,
    reviews,
    comments
);

/// One file a change changes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChangedFile {
    /// The file.
    pub path: RepoPath,
    /// How many lines it adds.
    pub added: u32,
    /// How many lines it deletes.
    pub deleted: u32,
}

new!(ChangedFile { path: RepoPath }, added, deleted);

/// A review of a change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Review {
    /// Who reviewed; None where the site names nobody.
    pub by: Option<Account>,
    /// What the review says.
    pub verdict: Verdict,
    /// When.
    pub at: At,
    /// Its notes.
    pub notes: Vec<ReviewNote>,
}

new!(
    Review {
        verdict: Verdict,
        at: At
    },
    by,
    notes
);

/// What a review says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Verdict {
    /// It approves the change.
    Approved,
    /// It asks for changes.
    ChangesAsked,
    /// It comments only.
    Commented,
    /// A verdict this copy does not know, and a review the site dismissed.
    /// Never an approval.
    #[serde(other)]
    Unknown,
}

/// One note of a review, on a file or on the whole change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ReviewNote {
    /// Who wrote it; None where the site names nobody.
    pub by: Option<Account>,
    /// The file it is on, if any.
    pub path: Option<RepoPath>,
    /// Its text.
    pub body: String,
}

/// The body of a review of a change: what its reviewer said and when they
/// submitted it. A review is written once, so it has no edit; the notes its
/// reviewer left on files are `review-comments`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChangeReview {
    /// The review's own number on the change.
    pub id: u64,
    /// Who submitted it; None where the site names nobody.
    pub by: Option<Account>,
    /// When it was submitted.
    pub at: At,
    /// Its text, as the site wrote it, never cut.
    pub body: String,
    /// Where a person opens it.
    pub link: WebLink,
}

new!(
    ChangeReview {
        id: u64,
        at: At,
        body: String,
        link: WebLink
    },
    by
);

/// A comment on one review of a change: the note a review left on a file.
/// Written at `at`, and editable after it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ReviewComment {
    /// The comment's own number on the change.
    pub id: u64,
    /// Who wrote it; None where the site names nobody.
    pub by: Option<Account>,
    /// When it was written.
    pub at: At,
    /// When it was last edited; None when unedited.
    pub edited: Option<At>,
    /// Its text, as the site wrote it, never cut.
    pub body: String,
    /// The file it is on, where the site says one.
    pub path: Option<RepoPath>,
    /// The line it names: where the file moved since, the line the comment
    /// stood on when it was written. None where the site says none.
    pub line: Option<u32>,
    /// Where a person opens it.
    pub link: WebLink,
}

new!(
    ReviewComment {
        id: u64,
        at: At,
        body: String,
        link: WebLink
    },
    by,
    edited,
    path,
    line
);

/// One event of a change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChangeEvent {
    /// What happened.
    pub what: ChangeHappened,
    /// Who; None where the site names nobody.
    pub by: Option<Account>,
    /// When, as the site records it. For a push whose own time the site
    /// does not record, the newest commit's time, as `committed`: so `at`
    /// does not order events. The list's order does (Decided 126).
    pub at: At,
    /// For a push, when its newest commit was made, which may be long before.
    pub committed: Option<At>,
}

new!(
    ChangeEvent {
        what: ChangeHappened,
        at: At
    },
    by,
    committed
);

/// What happened to a change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
#[non_exhaustive]
pub enum ChangeHappened {
    /// Commits were pushed.
    Pushed,
    /// A comment was written.
    Commented,
    /// A review was given.
    Reviewed,
    /// A mark went on.
    Marked(Mark),
    /// A mark came off.
    Unmarked(Mark),
    /// It was merged.
    Merged,
    /// It was closed.
    Closed,
    /// It was reopened.
    Reopened,
    /// An event this copy does not know.
    #[serde(
        untagged,
        deserialize_with = "unknown::read_any",
        serialize_with = "unknown_tag"
    )]
    Unknown,
}

/// Which states of change a filter takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChangeStates {
    /// Open changes.
    #[default]
    Open,
    /// Merged changes.
    Merged,
    /// Changes closed unmerged.
    Closed,
    /// Every change.
    All,
}

/// Whose changes a filter takes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Author {
    /// This handle's account.
    Me,
    /// This account.
    Account(AccountId),
}

/// Every field narrows; a filter with `states` open and nothing else set
/// takes every open change.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChangeFilter {
    /// The states taken.
    pub states: ChangeStates,
    /// Changes by this author.
    pub author: Option<Author>,
    /// Changes from this branch.
    pub head: Option<Branch>,
    /// Changes carrying every one of these marks. Empty narrows nothing,
    /// as in tickets' `filter`.
    #[serde(default)]
    pub carrying: Vec<Mark>,
    /// Changes that close one of these blueprints. Empty narrows nothing.
    pub closing: Vec<BlueprintNo>,
    /// Changes merged since a time.
    pub merged_since: Option<At>,
    /// Changes updated since a time.
    pub updated_since: Option<At>,
    /// These changes alone, in one question where the site allows. Empty
    /// narrows nothing.
    pub numbers: Vec<ChangeNo>,
    /// Give each digest its body.
    pub bodies: bool,
}

/// Changes and their comments changed since a cursor, with their bodies.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ChangeDelta {
    /// The changes that changed. One the component cannot give whole may be
    /// left out: its comments are given, the component's log names it, and
    /// it comes again when it changes. `more` does not count it, so a delta
    /// that left one out answers `more` false where nothing else waits.
    pub changes: Vec<ChangeDigest>,
    /// The comments on changes written or edited since the cursor, each
    /// with its change, beside the tickets' notes of `ticket-delta`: the
    /// conversation of a change, read with the change's own cursor. A
    /// comment of a ticket or a blueprint is never here. Empty when none was
    /// written or edited.
    #[serde(default)]
    pub comments: Vec<(ChangeNo, Comment)>,
    /// Where the next delta starts: after the last change read. It carries a
    /// change held back that the list went on past.
    pub next: Cursor,
    /// More is still to be read: the bound cut this delta, one is held back
    /// for a later read, or the lists were not read to their end. A component
    /// answers false when nothing is, also where `changes` left one out.
    #[serde(default)]
    pub more: bool,
}

new!(ChangeDelta { next: Cursor }, changes, comments, more);

/// The checks on a commit, and what they add up to: its check runs and
/// its status contexts, and their `overall`.
///
/// The runs are the newest of each App and name, as a site's "latest"
/// filter gives them: runs of different Apps are never collapsed,
/// so two Apps' runs of one name are both held. A check of the checks
/// record names no App, so a name may stand more than once here.
///
/// A status context is held as one run named by its context, from its
/// newest state: success is done with `passed`, failure and error are done
/// with `failed`, and pending is not done (`running`). It is never
/// collapsed with a check run of the same name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Checks {
    /// Each check.
    pub runs: Vec<Check>,
    /// What they add up to.
    pub overall: Overall,
}

/// One check on a commit: a check run, or a status context held as a
/// run named by its context, as the checks record holds it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Check {
    /// Its name: a run's name, or a status's context. Runs of different
    /// Apps may share it.
    pub name: String,
    /// How far it is.
    pub status: CheckStatus,
}

new!(Check {
    name: String,
    status: CheckStatus
});

/// How far a check is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CheckStatus {
    /// Waiting to run.
    Queued,
    /// Running.
    Running,
    /// Done, with this conclusion.
    Done(Conclusion),
}

/// The words both code hosts have. The adapter folds its site's into
/// these: a success or a neutral end is `passed`; a skip is `skipped`; a
/// failure, a time out and a run that could not start are `failed`; a
/// cancel is `cancelled`; anything else, and a finished run that names no
/// conclusion, is `unknown`, never a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum Conclusion {
    /// It passed.
    Passed,
    /// It failed.
    Failed,
    /// It was cancelled.
    Cancelled,
    /// It was skipped.
    Skipped,
    /// A conclusion this copy does not know.
    #[serde(other)]
    Unknown,
}

/// What the checks on a commit add up to. Never `pass` from an answer
/// that could not be read: that reads `unread`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Overall {
    /// Every check passed or was skipped.
    Pass,
    /// A check failed, whatever the others are.
    Fail,
    /// None failed and a check has not finished.
    Pending,
    /// There are no checks.
    #[default]
    None,
    /// Every check finished, none failed, and not every one passed: one
    /// was cancelled or ended in a word the site does not fold. What ended
    /// them is not known, so it is no pass.
    Unknown,
}

impl Overall {
    /// What the runs add up to, over every one given: the newest run of
    /// each App and name and each status context's newest state. None is
    /// `None`; a `Failed` one is `Fail`; every one `Passed` or `Skipped` is
    /// `Pass`; every one done otherwise is `Unknown`; else `Pending`.
    pub fn of(runs: &[Check]) -> Overall {
        if runs.is_empty() {
            return Overall::None;
        }
        let done = |r: &Check| match r.status {
            CheckStatus::Done(c) => Some(c),
            CheckStatus::Queued | CheckStatus::Running => None,
        };
        if runs.iter().any(|r| done(r) == Some(Conclusion::Failed)) {
            Overall::Fail
        } else if runs
            .iter()
            .all(|r| matches!(done(r), Some(Conclusion::Passed | Conclusion::Skipped)))
        {
            Overall::Pass
        } else if runs.iter().all(|r| done(r).is_some()) {
            Overall::Unknown
        } else {
            Overall::Pending
        }
    }
}

/// A change to open.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NewChange {
    /// The branch it merges from.
    pub head: Branch,
    /// The branch it merges into.
    pub base: Branch,
    /// Its title.
    pub title: String,
    /// Its body.
    pub body: Body,
    /// Open it as a draft.
    pub draft: bool,
    /// The blueprints this change closes when it merges. The adapter writes
    /// them in its site's syntax, apart from `body`, and keeps them when an
    /// `edit-change` replaces the body.
    pub closes: Vec<BlueprintNo>,
}

/// How a change merges. It may grow: an adapter's match on it has an arm
/// for the rest, and that arm refuses the merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum MergeHow {
    /// A merge commit.
    Merge,
    /// The change's commits as one commit.
    Squash,
    /// Its commits on top of the base.
    Rebase,
    /// The way the site's settings for the project make the default: a
    /// caller that keeps no rule of its own leaves it to the project.
    Site,
    /// A way this copy does not know: `refused` of `invalid` before any
    /// request, never written.
    #[serde(other)]
    Unknown,
}

/// The ways the project's settings let a change merge: what
/// `merge-ways` answers. A way the settings turn off is false.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MergeWays {
    /// With a merge commit.
    pub merge: bool,
    /// Its commits as one commit.
    pub squash: bool,
    /// Its commits on top of the base.
    pub rebase: bool,
}

new!(MergeWays {}, merge, squash, rebase);

/// Files committed on a fresh branch from `base`, and a change opened for
/// them. Asked twice with the same inputs, it answers the same change while
/// that change is open or merged. Once it was closed unmerged, the next ask
/// moves `branch` to a fresh commit of the same files from `base` and opens
/// a new change; the closed one is never reopened or answered again. The
/// branch is the proposal's own then, so `takeover` is not asked. The
/// files are named by sum; their bytes come from the caller's `blobs`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Proposal {
    /// The commit the branch starts from.
    pub base: CommitId,
    /// The branch.
    pub branch: Branch,
    /// The files, each by its sum.
    pub files: Vec<(RepoPath, Sum)>,
    /// The commit's message, written as given, with one line end after it.
    /// One commit, with `base` its one parent.
    pub message: String,
    /// The change to open.
    pub change: NewChange,
    /// What to do when `branch` is already there and is not this proposal.
    pub takeover: Takeover,
}

/// One part of a `proposal`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProposalPart {
    /// The branch.
    Branch,
    /// The commit.
    Commit,
    /// The change.
    Change,
}

/// The caller's rule for a branch that is already there, applied by the
/// adapter as written, so the adapter decides nothing of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
#[non_exhaustive]
pub enum Takeover {
    /// Never move it: `refused` of `exists`.
    Never,
    /// Move it when every commit on it past `base`'s history is by this
    /// handle's account and no open change uses it: an earlier proposal of
    /// the caller's own that was left. Else `refused` of `exists`.
    OwnWithoutChange,
    /// Move it when exactly one commit on it is past `base`'s history, as
    /// `own-without-change` counts them, that commit has one parent, its
    /// message is `message`, and no open change uses it, whoever wrote the
    /// commit: a proposal left by one account and pressed again by another.
    /// `base` may have moved on since that commit was made: its parent is
    /// then an older commit of `base`'s history. The two messages compare
    /// as bytes once white space at the end of each (spaces, tabs, line
    /// ends) is taken off; nothing else is folded, not case, not inner
    /// white space, not a trailer. A caller that passes its
    /// proposal's `message` matches the commit `propose` left. Else `refused`
    /// of `exists`.
    SameShape {
        /// The message the one commit must have.
        message: String,
    },
    /// A rule this copy does not know: `refused` of `invalid` before any
    /// request.
    #[serde(
        untagged,
        deserialize_with = "unknown::read_any",
        serialize_with = "unknown_tag"
    )]
    Unknown,
}

/// What `propose` made: the change, and the head commit it opened at, so a
/// caller merges at that head without a read that races an outside push.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Proposed {
    /// The change.
    pub change: Posted<ChangeNo>,
    /// The commit it opened at.
    pub head: CommitId,
}

new!(Proposed { change: Posted<ChangeNo>, head: CommitId });

/// A tag of the project.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Tag {
    /// Its name.
    pub name: TagName,
    /// The commit it names, peeled.
    pub commit: CommitId,
    /// When the tag itself was made, if the site says: an annotated tag's
    /// own date, never its commit's; None for a tag the site keeps no time
    /// for (Decided 128).
    pub at: Option<At>,
    /// It is an annotated tag.
    pub annotated: bool,
}

new!(
    Tag {
        name: TagName,
        commit: CommitId
    },
    at,
    annotated
);

/// A release of a tag.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Release {
    /// The release.
    pub id: ReleaseId,
    /// The tag it is of.
    pub tag: TagName,
    /// Its title.
    pub title: String,
    /// It is a draft.
    pub draft: bool,
    /// It is a prerelease.
    pub prerelease: bool,
    /// When it was published; None for a draft.
    pub published: Option<At>,
    /// Its notes, without our markers; `""` when it has none.
    #[serde(default)]
    pub notes: String,
    /// Its files.
    pub files: Vec<ReleaseFile>,
    /// Where a person opens it.
    pub link: WebLink,
}

new!(
    Release {
        id: ReleaseId,
        tag: TagName,
        link: WebLink
    },
    title,
    draft,
    prerelease,
    published,
    notes,
    files
);

/// One file of a release.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ReleaseFile {
    /// Its name.
    pub name: FileName,
    /// Its size in bytes.
    pub size: u64,
}

new!(ReleaseFile {
    name: FileName,
    size: u64
});

/// What git is to do at a remote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Access {
    /// Fetch.
    Fetch,
    /// Push.
    Push,
}

/// Where git fetches or pushes, and a credential narrowed to it. None for an
/// anonymous fetch. Holds a credential, so it is no data type.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Remote {
    /// The remote.
    pub url: GitRemote,
    /// The credential for it, if any.
    pub with: Option<GitCredential>,
}

new!(Remote { url: GitRemote }, with);

/// A token for an `https` remote, or a deploy key for an `ssh` one, as the
/// actor's credential is.
#[derive(Debug, Clone)]
pub enum GitCredential {
    /// A token, for `https`.
    Token(Token),
    /// A private key, for `ssh`.
    Key(Secret),
}

/// The code host port's reads. A handle is bound to one project, one actor
/// and one caller name.
pub trait CodeHost: Reports + Cites {
    /// What the reads of this handle do not tell, for the actor it was
    /// opened by, with no request: the same answer as long as the handle
    /// lives. A field named here says nothing where it stands empty: a
    /// caller tells it as not known, never as none, and takes no text for
    /// unedited by it. Empty when the reads tell all their records hold. A
    /// handle of the factory's own account, `ours` or `given`, answers
    /// empty: a site whose reads cannot tell such a handle all of it has no
    /// reads for it. Where one names anything, the host refuses its reads,
    /// `refused` of `unsupported`, so no decision stands on a field that is
    /// not told. For a component without this function, the host takes a
    /// person's handle as one that names both `text-edits` and `closes`.
    /// Added 2026-12-24.
    fn untold(&self) -> Vec<Untold> {
        Untold::unsaid()
    }
    /// What the code host says of the project.
    fn facts(&mut self) -> Got<Facts>;
    /// The commit a branch points at; None when there is no such branch.
    fn branch(&mut self, name: &Branch) -> Got<Option<CommitId>>;
    /// A file's bytes at a revision, at most `limit`.
    fn file(&mut self, path: &RepoPath, at: &Rev, limit: u64) -> Got<Vec<u8>>;
    /// The changes the filter takes, whole.
    fn changes(&mut self, filter: &ChangeFilter, bound: Bound) -> Got<Whole<ChangeDigest>>;
    /// One change, whole.
    fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change>;
    /// The files a change changes, whole.
    fn changed_files(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ChangedFile>>;
    /// A change's events, oldest first in the site's order: every kind
    /// `ChangeHappened` names. An adapter that cannot give one of them refuses
    /// the read `refused` of `unsupported`; it never leaves one out (Decided
    /// 124). An event of any other kind may be left out, and so are a review
    /// not yet submitted and a label no mark can have. `at` does not order
    /// them; `more` may be true where only items the adapter leaves out remain
    /// (Decided 126).
    fn activity(&mut self, no: ChangeNo, window: Window) -> Got<Took<ChangeEvent>>;
    /// The reviews of a change, whole, oldest first: what each reviewer
    /// said, never the notes they left on files, which are
    /// `review-comments`. Where the site holds a review as not yet
    /// submitted, the adapter does not list it; a review needs no account. A
    /// host that does not know reviews answers `refused` of `unsupported`.
    /// Added 2026-11-28.
    fn reviews(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ChangeReview>> {
        let _ = (no, bound);
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// The notes reviewers left on files of a change, whole, oldest first.
    /// A host that does not know them answers `refused` of `unsupported`.
    /// Added 2026-11-28.
    fn review_comments(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ReviewComment>> {
        let _ = (no, bound);
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// The conversation of a change: the comments its participants wrote
    /// on the change itself, oldest first, none of them a review's note
    /// on a file (`review-comments`) or a review body (`reviews`). A host
    /// with no such discussion answers `refused` of `unsupported`. Added
    /// 2026-11-28.
    fn conversation(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<Comment>> {
        let _ = (no, bound);
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// Whether `who` may write to the project: true where the site says
    /// they hold a role that writes. A host that cannot tell answers `refused`
    /// of `unsupported`; it does not answer false for what it does not know.
    /// Added 2026-11-28.
    fn may_write(&mut self, who: &Login) -> Got<bool> {
        let _ = who;
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// The checks on a commit, or those of this name: its check runs, the
    /// newest of each App and name, so an old failure beside a passing
    /// re-run is not read, and its status contexts, each one's newest state
    /// held as a run named by its context. Runs of different Apps, or of one
    /// App in different suites (one App's workflows), are never collapsed:
    /// two such runs of one name are both given (Decided 129). As amended
    /// 2026-11-25: where the site says which workflow and event a suite
    /// runs, a newer run of the same workflow and event, scheduled or
    /// re-run, supersedes, and runs are held by App, workflow, event and
    /// name, the newest by its start, then the larger id, a run not yet
    /// started the newest; parallel distinct workflows, and one workflow's
    /// runs of two events, stay apart. A suite the site does not place in a
    /// workflow keeps the fold by App, suite and name, and a read that
    /// cannot learn the workflows fails: `forbidden` where it is refused,
    /// else `unread`. `overall` adds all of them up, so a failed status
    /// beside a passing run is `fail`. The fold of a status is the checks
    /// record's own rule.
    fn checks(&mut self, at: &CommitId, name: Option<&str>) -> Got<Checks>;
    /// The commit a branch points at and the checks on it, or those of
    /// this name: what `branch` then `checks` answer, None when there is
    /// no such branch. A failure of either fails the whole. An adapter may
    /// ask both in one question; one that cannot asks the two in turn.
    /// Added 2026-11-25.
    fn branch_checks(
        &mut self,
        branch: &Branch,
        name: Option<&str>,
    ) -> Got<Option<(CommitId, Checks)>> {
        let Some(head) = self.branch(branch)? else {
            return Ok(None);
        };
        let checks = self.checks(&head, name)?;
        Ok(Some((head, checks)))
    }
    /// The project's tags, whole, in the site's order: no order is
    /// promised, so a caller that wants the newest asks `recent-tags`.
    fn tags(&mut self, bound: Bound) -> Got<Whole<Tag>>;
    /// The newest `first` tags, with `more`: newest first by the date of the
    /// commit each names, ties in the site's order. That is not the order of
    /// `Tag.at`: a tag made later on an older commit comes after one made
    /// earlier on a newer commit. A caller that reads one page of the newest
    /// asks this, never `tags`.
    fn recent_tags(&mut self, first: NonZeroU32) -> Got<Took<Tag>>;
    /// The commit a tag names, an annotated tag peeled.
    fn resolve_tag(&mut self, name: &TagName) -> Got<CommitId>;
    /// The project's releases, whole, drafts among them, in the site's
    /// order: no order is promised, as in `tags`.
    fn releases(&mut self, bound: Bound) -> Got<Whole<Release>>;
    /// The newest `first` releases, drafts among them, with `more`: newest
    /// first by when the site made each, a draft too, not by when it was
    /// published.
    fn recent_releases(&mut self, first: NonZeroU32) -> Got<Took<Release>>;
    /// The release the site marks latest; on a site with no marking, the
    /// newest published that is neither a draft nor a prerelease. None when
    /// there is none. A draft or a prerelease is never the latest.
    fn latest_release(&mut self) -> Got<Option<Release>>;
    /// The release of a tag.
    fn release(&mut self, tag: &TagName) -> Got<Release>;
    /// One release file into `into`, within a size and time limit. The
    /// credential goes to the site's own hosts only.
    fn download(
        &mut self,
        tag: &TagName,
        file: &FileName,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Did;
    /// The source at a commit as a tarball.
    fn archive(&mut self, at: &CommitId, limit: u64, into: &mut dyn std::io::Write) -> Did;
    /// Changes and their comments changed since the cursor, with bodies,
    /// each list oldest first. `bound` counts both lists together. Past
    /// it, a page of the first changes with `more`, and a `next` that
    /// resumes after the last change of either list: never `unread` of `cut`. A
    /// page with `more` holds at most `bound` changes. It may hold fewer, or
    /// none: where the next change is held back, or where all that was read is
    /// passed over. Its `next` may then be where the read began or another. A
    /// change held back comes with a later read, also after newer ones. A
    /// change is held back for less than a minute after it was last touched,
    /// by the site's clock. A caller that asks again at once may get the same
    /// answer until then; it leaves it to its next run. A change that the
    /// site does not answer for in full waits by reads and not by time. The
    /// later ones are given meanwhile where they can be, and a page given
    /// while it waits says `more`; where nothing can be given, the read may
    /// fail instead. It may be left out, at once or after a few reads. While
    /// the sign-in is over or a limit is spent it waits as long as that
    /// lasts.
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta>;
    /// The remote for git, with a credential for this handle's actor.
    fn remote(&mut self, access: Access) -> Got<Remote>;
    /// A change's diff, as the site renders it, into `into`, within a size
    /// and time limit: past `limit`, `unread` of `too-large`, and what
    /// `into` holds is no whole diff. A host that gives no diff answers
    /// `refused` of `unsupported`. Added 2026-12-21.
    fn diff(&mut self, no: ChangeNo, limit: u64, into: &mut dyn std::io::Write) -> Did {
        let _ = (no, limit, into);
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// The ways the project's settings let a change merge. A host that
    /// cannot tell answers `refused` of `unsupported`. Added 2026-12-21.
    fn merge_ways(&mut self) -> Got<MergeWays> {
        Err(Outcome::Refused(Refusal::Unsupported))
    }
}

/// The code host port's writes.
pub trait CodeHostWrites: CodeHost {
    /// Open a change.
    fn open_change(&mut self, new: &NewChange) -> Got<Posted<ChangeNo>>;
    /// The title and body. Keeps `closes`, and the markers not named in
    /// `markers`.
    fn edit_change(
        &mut self,
        no: ChangeNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &MarkerEdit,
    ) -> Got<WebLink>;
    /// Put a mark on a change.
    fn mark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did;
    /// Take a mark off a change.
    fn unmark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did;
    /// Write a comment on a change, its markers beside it.
    fn comment_change(
        &mut self,
        no: ChangeNo,
        body: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>>;
    /// Close a change unmerged.
    fn close_change(&mut self, no: ChangeNo) -> Did;
    /// Merge only if the head is still `head`: `conflict` of `head-moved` if
    /// not. A change already merged at `head` is done: nothing more is
    /// merged. It is not held to a base: `merge-as` is. Retiring: a caller
    /// asks `merge-as` where the site serves it, and `merge` leaves with the
    /// world's next major.
    fn merge(&mut self, no: ChangeNo, head: &CommitId, how: MergeHow) -> Did;
    /// The whole bump, idempotent by its inputs while its change is open
    /// or merged (see `proposal`). A branch already there is handled by
    /// `p.takeover`. Answers the change and its head.
    fn propose(
        &mut self,
        p: &Proposal,
        files: &dyn Blobs,
    ) -> Result<Proposed, Applied<ProposalPart>>;
    /// Same tag on the same commit is done; elsewhere `conflict` of
    /// `elsewhere`.
    fn tag(&mut self, name: &TagName, at: &CommitId) -> Did;
    /// Make an open change a draft (`draft` true) or ready for review
    /// (false). A change already so is done. A change not open is
    /// `refused` of `invalid`. A host that has no drafts answers `refused`
    /// of `unsupported`. Added 2026-12-21.
    fn set_draft(&mut self, no: ChangeNo, draft: bool) -> Did {
        let _ = (no, draft);
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// `merge`, held to a base, with two more asks. `base` is the branch the
    /// caller checked the change against. A change that merges into another
    /// branch, open or merged at `head`, is `conflict` of `changed`, and
    /// nothing is merged or deleted. An adapter for a site that cannot hold
    /// the merge to a base reads the change first; a change of base between
    /// that read and the merge is not excluded. `subject` is the subject of
    /// the commit the merge makes, where the site lets it be set: where it
    /// cannot, as for a rebase, the merge is `refused` of `unsupported`
    /// before any request; an empty subject, or one of more than a line, is
    /// `refused` of `invalid`. `drop-head` asks that the change's branch be
    /// deleted too, only after the merge succeeded, only while it points at
    /// `head`, and only a branch of this project. Asked with `drop-head` for
    /// a change whose branch is the project's default branch, or whose head
    /// is in another project, the call is `refused` of `invalid` and merges
    /// nothing. The answer names the change's branch where it was to be
    /// deleted and still stands, or may still stand; none otherwise. The
    /// merge is done all the same: a caller never merges again for it. A
    /// site that cannot hold the delete to `head` deletes nothing and names
    /// the branch. The head pin is `merge`'s, and is compared first: at a
    /// head that moved, `conflict` of `head-moved`, nothing merged and
    /// nothing deleted. A change already merged at `head` into `base` is
    /// done again: nothing more is merged, and `drop-head` is served and
    /// answered as the first time. A change merged at another head, or
    /// closed unmerged, is `refused` of `not-mergeable`. A host that cannot
    /// merge this way at all answers `refused` of `unsupported`. Added
    /// 2026-12-21.
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        let _ = (no, head, base, how, subject, drop_head);
        Err(Outcome::Refused(Refusal::Unsupported))
    }
    /// Whether `merge_as` may be asked of this handle at all, told with
    /// nothing sent: `refused` of `unsupported` where it cannot be, as of a
    /// host built before `merge_as` was. Ok says no more than that it may
    /// be asked: the merge still answers for itself. A guard that reads
    /// before it lets a merge-as through asks this first, so such a host
    /// is sent nothing. Added 2026-12-22.
    fn merges_as(&mut self) -> Did {
        Ok(())
    }
}
