//! Each port type to the world's (`to`) and back (`from`). The world's
//! types are written from the ports', so each crossing is case by case;
//! what the ports check when a value is made, `from` checks again, and an
//! answer that does not keep the rule is `Unread(Malformed)`, never a value
//! (10.2, "the shim checks every answer"). The ticket writes, the
//! blueprints, the blueprint writes, the code host writes, the board and
//! the runs have a file each; their `to` and `from` join these so every
//! crossing stays reachable as `cross::to` and `cross::from`.

mod blueprint_writes;
mod blueprints;
mod board;
mod code_host_writes;
mod reads;
mod runs;
mod ticket_writes;

pub use code_host_writes::Misnamed;

/// The ports' types as the world writes them.
pub mod to {
    use crate::bindings::tehas::adapter::outcome as w;
    use tehas_ports as p;

    pub use super::blueprint_writes::to::*;
    pub use super::blueprints::to::*;
    pub use super::board::to::*;
    pub use super::code_host_writes::to::*;
    pub use super::reads::to::*;
    pub use super::runs::to::*;
    pub use super::ticket_writes::to::*;

    pub fn realm(r: p::Realm) -> w::Realm {
        match r {
            p::Realm::CodeHost => w::Realm::CodeHost,
            p::Realm::Issues => w::Realm::Issues,
            p::Realm::Tickets => w::Realm::Tickets,
        }
    }

    pub fn scope(s: p::Scope) -> w::Scope {
        match s {
            p::Scope::Full => w::Scope::Full,
            p::Scope::Cycle => w::Scope::Cycle,
            p::Scope::CycleMerge => w::Scope::CycleMerge,
            p::Scope::Session => w::Scope::Session,
            p::Scope::Read => w::Scope::Read,
            p::Scope::Files => w::Scope::Files,
            p::Scope::Agent => w::Scope::Agent,
            _ => w::Scope::Unknown,
        }
    }

    pub fn actor(a: &p::Actor) -> w::Actor {
        match a {
            p::Actor::Ours(s) => w::Actor::Ours(scope(*s)),
            p::Actor::Person(k) => w::Actor::Person(k.as_str().to_string()),
            p::Actor::Operator => w::Actor::Operator,
            p::Actor::Deploy(k) => w::Actor::Deploy(k.as_str().to_string()),
            p::Actor::Given(k) => w::Actor::Given(k.as_str().to_string()),
            p::Actor::Anonymous => w::Actor::Anonymous,
        }
    }

    pub fn access(a: p::Access) -> w::Access {
        match a {
            p::Access::Fetch => w::Access::Fetch,
            p::Access::Push => w::Access::Push,
        }
    }

    /// The factory's own account is a bot to the world: a world's `ours`
    /// never reads back (`from::account`), so none is written.
    pub fn account_kind(k: p::AccountKind) -> w::AccountKind {
        match k {
            p::AccountKind::Ours | p::AccountKind::Bot => w::AccountKind::Bot,
            p::AccountKind::Person => w::AccountKind::Person,
            p::AccountKind::Unknown => w::AccountKind::Unknown,
        }
    }

    pub fn account(a: &p::Account) -> w::Account {
        w::Account {
            realm: realm(a.realm),
            login: a.login.as_str().to_string(),
            id: a.id.as_ref().map(|i| i.as_str().to_string()),
            kind: account_kind(a.kind),
        }
    }

    pub fn standing(s: p::Standing) -> w::Standing {
        match s {
            p::Standing::None => w::Standing::None,
            p::Standing::Read => w::Standing::Read,
            p::Standing::Triage => w::Standing::Triage,
            p::Standing::Write => w::Standing::Write,
            p::Standing::Maintain => w::Standing::Maintain,
            p::Standing::Admin => w::Standing::Admin,
        }
    }

    pub fn pool(x: p::Pool) -> w::Pool {
        match x {
            p::Pool::Calls => w::Pool::Calls,
            p::Pool::Priced => w::Pool::Priced,
            p::Pool::Search => w::Pool::Search,
            p::Pool::Writes => w::Pool::Writes,
            _ => w::Pool::Unknown,
        }
    }

    pub fn outcome(o: &p::Outcome) -> w::Outcome {
        match o {
            p::Outcome::NotFound => w::Outcome::NotFound,
            p::Outcome::Conflict(l) => w::Outcome::Conflict(match l {
                p::Lost::Changed => w::Lost::Changed,
                p::Lost::Gone => w::Lost::Gone,
                p::Lost::HeadMoved => w::Lost::HeadMoved,
                p::Lost::Elsewhere => w::Lost::Elsewhere,
            }),
            p::Outcome::Refused(r) => w::Outcome::Refused(match r {
                p::Refusal::Invalid => w::Refusal::Invalid,
                p::Refusal::Cycle => w::Refusal::Cycle,
                p::Refusal::NotMergeable => w::Refusal::NotMergeable,
                p::Refusal::Exists => w::Refusal::Exists,
                p::Refusal::Unsupported => w::Refusal::Unsupported,
                p::Refusal::ReadOnly => w::Refusal::ReadOnly,
                _ => w::Refusal::Unknown,
            }),
            p::Outcome::Forbidden => w::Outcome::Forbidden,
            p::Outcome::SignedOut => w::Outcome::SignedOut,
            p::Outcome::Spent { pool: x, until } => w::Outcome::Spent(w::OutcomeSpent {
                pool: pool(*x),
                until: until.secs(),
            }),
            p::Outcome::Unavailable { why, sent } => {
                w::Outcome::Unavailable(w::OutcomeUnavailable {
                    why: match why {
                        p::Passing::Timeout => w::Passing::Timeout,
                        p::Passing::Unreachable => w::Passing::Unreachable,
                        p::Passing::Server => w::Passing::Server,
                        p::Passing::Broken => w::Passing::Broken,
                    },
                    sent: match sent {
                        p::Sent::No => w::Sent::No,
                        p::Sent::Maybe => w::Sent::Maybe,
                    },
                })
            }
            p::Outcome::Unread(u) => w::Outcome::Unread(match u {
                p::Unread::Cut => w::Unread::Cut,
                p::Unread::Inconsistent => w::Unread::Inconsistent,
                p::Unread::TooLarge => w::Unread::TooLarge,
                p::Unread::Malformed => w::Unread::Malformed,
                _ => w::Unread::Unknown,
            }),
        }
    }

    pub fn port_name(n: p::PortName) -> w::PortName {
        match n {
            p::PortName::Tickets => w::PortName::Tickets,
            p::PortName::Blueprints => w::PortName::Blueprints,
            p::PortName::CodeHost => w::PortName::CodeHost,
            p::PortName::Identity => w::PortName::Identity,
            p::PortName::Board => w::PortName::Board,
            _ => w::PortName::Unknown,
        }
    }

    /// A whole list, each item crossed.
    pub fn whole<P, W>(v: &p::Whole<P>, to: impl FnMut(&P) -> W) -> Vec<W> {
        v.items().iter().map(to).collect()
    }

    pub fn report(r: &p::Report) -> w::Report {
        w::Report {
            port: port_name(r.port),
            outcome: outcome(&r.outcome),
            calls: r.calls,
        }
    }

    pub fn meter_row(r: &p::MeterRow) -> w::MeterRow {
        w::MeterRow {
            caller: r.caller.as_str().to_string(),
            port: port_name(r.port),
            pool: pool(r.pool),
            calls: r.calls,
            points: r.points,
        }
    }

    pub fn act(v: &p::Act) -> w::Act {
        match v {
            p::Act::Approve => w::Act::Approve,
            p::Act::Plan => w::Act::Plan,
            p::Act::Refine => w::Act::Refine,
            p::Act::Finish => w::Act::Finish,
            p::Act::Block => w::Act::Block,
            p::Act::Pause => w::Act::Pause,
            p::Act::Unknown => w::Act::Unknown,
            _ => w::Act::Unknown,
        }
    }

    pub fn author(v: &p::Author) -> w::Author {
        match v {
            p::Author::Me => w::Author::Me,
            p::Author::Account(a) => w::Author::Account(a.as_str().to_string()),
        }
    }

    pub fn blocker(v: &p::Blocker) -> w::Blocker {
        w::Blocker {
            on: ref_item(&v.on),
            state: blocker_state(&v.state),
        }
    }

    pub fn blocker_state(v: &p::BlockerState) -> w::BlockerState {
        match v {
            p::BlockerState::Open => w::BlockerState::Open,
            p::BlockerState::Closed => w::BlockerState::Closed,
            p::BlockerState::Merged => w::BlockerState::Merged,
        }
    }

    pub fn change(v: &p::Change) -> w::Change {
        w::Change {
            digest: change_digest(&v.digest),
            body: v.body.clone(),
            files: v.files.iter().map(changed_file).collect(),
            reviews: v.reviews.iter().map(review).collect(),
            comments: v.comments.iter().map(comment).collect(),
        }
    }

    pub fn change_delta(v: &p::ChangeDelta) -> w::ChangeDelta {
        w::ChangeDelta {
            changes: v.changes.iter().map(change_digest).collect(),
            comments: v
                .comments
                .iter()
                .map(|x| (x.0.get().to_string(), comment(&x.1)))
                .collect(),
            next: v.next.as_str().to_string(),
            more: v.more,
        }
    }

    pub fn change_digest(v: &p::ChangeDigest) -> w::ChangeDigest {
        w::ChangeDigest {
            no: v.no.get().to_string(),
            title: v.title.clone(),
            state: change_state(&v.state),
            head: v.head.as_str().to_string(),
            head_commit: v.head_commit.as_str().to_string(),
            base: v.base.as_str().to_string(),
            base_commit: v.base_commit.as_str().to_string(),
            author: v.author.as_ref().map(account),
            author_relation: v.author_relation.as_ref().map(relation),
            from_fork: v.from_fork,
            draft: v.draft,
            merge_state: mergeable(&v.merge_state),
            marks: v.marks.iter().map(mark).collect(),
            closes: v.closes.iter().map(ref_blueprint_no).collect(),
            says_closes: v.says_closes.iter().map(ref_blueprint_no).collect(),
            size: v.size.as_ref().map(size),
            body: v.body.clone(),
            created: v.created.secs(),
            updated: v.updated.secs(),
            edited: v.edited.as_ref().map(|x| x.secs()),
            editor: v.editor.as_ref().map(account),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn change_event(v: &p::ChangeEvent) -> w::ChangeEvent {
        w::ChangeEvent {
            what: change_happened(&v.what),
            by: v.by.as_ref().map(account),
            at: v.at.secs(),
            committed: v.committed.as_ref().map(|x| x.secs()),
        }
    }

    pub fn change_filter(v: &p::ChangeFilter) -> w::ChangeFilter {
        w::ChangeFilter {
            states: change_states(&v.states),
            author: v.author.as_ref().map(author),
            head: v.head.as_ref().map(|x| x.as_str().to_string()),
            carrying: v.carrying.iter().map(mark).collect(),
            closing: v.closing.iter().map(|x| x.get().to_string()).collect(),
            merged_since: v.merged_since.as_ref().map(|x| x.secs()),
            updated_since: v.updated_since.as_ref().map(|x| x.secs()),
            numbers: v.numbers.iter().map(|x| x.get().to_string()).collect(),
            bodies: v.bodies,
        }
    }

    pub fn change_happened(v: &p::ChangeHappened) -> w::ChangeHappened {
        match v {
            p::ChangeHappened::Pushed => w::ChangeHappened::Pushed,
            p::ChangeHappened::Commented => w::ChangeHappened::Commented,
            p::ChangeHappened::Reviewed => w::ChangeHappened::Reviewed,
            p::ChangeHappened::Marked(a) => w::ChangeHappened::Marked(mark(a)),
            p::ChangeHappened::Unmarked(a) => w::ChangeHappened::Unmarked(mark(a)),
            p::ChangeHappened::Merged => w::ChangeHappened::Merged,
            p::ChangeHappened::Closed => w::ChangeHappened::Closed,
            p::ChangeHappened::Reopened => w::ChangeHappened::Reopened,
            p::ChangeHappened::Unknown => w::ChangeHappened::Unknown,
            _ => w::ChangeHappened::Unknown,
        }
    }

    pub fn change_review(v: &p::ChangeReview) -> w::ChangeReview {
        w::ChangeReview {
            id: v.id.to_string(),
            by: v.by.as_ref().map(account),
            at: v.at.secs(),
            body: v.body.clone(),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn change_state(v: &p::ChangeState) -> w::ChangeState {
        match v {
            p::ChangeState::Open => w::ChangeState::Open,
            p::ChangeState::Merged { at, by, commit } => {
                w::ChangeState::Merged(w::ChangeStateMerged {
                    at: at.secs(),
                    by: by.as_ref().map(account),
                    commit: commit.as_ref().map(|x| x.as_str().to_string()),
                })
            }
            p::ChangeState::Closed { at } => {
                w::ChangeState::Closed(w::ChangeStateClosed { at: at.secs() })
            }
        }
    }

    pub fn change_states(v: &p::ChangeStates) -> w::ChangeStates {
        match v {
            p::ChangeStates::Open => w::ChangeStates::Open,
            p::ChangeStates::Merged => w::ChangeStates::Merged,
            p::ChangeStates::Closed => w::ChangeStates::Closed,
            p::ChangeStates::All => w::ChangeStates::All,
        }
    }

    pub fn changed_file(v: &p::ChangedFile) -> w::ChangedFile {
        w::ChangedFile {
            path: v.path.as_str().to_string(),
            added: v.added,
            deleted: v.deleted,
        }
    }

    pub fn check(v: &p::Check) -> w::Check {
        w::Check {
            name: v.name.clone(),
            status: check_status(&v.status),
        }
    }

    pub fn check_status(v: &p::CheckStatus) -> w::CheckStatus {
        match v {
            p::CheckStatus::Queued => w::CheckStatus::Queued,
            p::CheckStatus::Running => w::CheckStatus::Running,
            p::CheckStatus::Done(a) => w::CheckStatus::Done(conclusion(a)),
        }
    }

    pub fn checks(v: &p::Checks) -> w::Checks {
        w::Checks {
            runs: v.runs.iter().map(check).collect(),
            overall: overall(&v.overall),
        }
    }

    pub fn choice(v: &p::Choice) -> w::Choice {
        match v {
            p::Choice::Lean => w::Choice::Lean,
            p::Choice::Classic => w::Choice::Classic,
            p::Choice::Unknown => w::Choice::Unknown,
            _ => w::Choice::Unknown,
        }
    }

    /// None for a case the world does not hold: `Cite` may grow, and has
    /// no `Unknown` to name it.
    pub fn cite(v: &p::Cite) -> Option<w::Cite> {
        Some(match v {
            p::Cite::Ticket(a) => w::Cite::Ticket(ref_ticket_key(a)),
            p::Cite::Blueprint(a) => w::Cite::Blueprint(ref_blueprint_no(a)),
            p::Cite::Change(a) => w::Cite::Change(ref_change_no(a)),
            p::Cite::Account(a) => w::Cite::Account(a.as_str().to_string()),
            p::Cite::Marker(a) => w::Cite::Marker(marker(a)),
            p::Cite::Mark(a) => w::Cite::Mark(mark(a)),
            _ => return None,
        })
    }

    pub fn close_reason(v: &p::CloseReason) -> w::CloseReason {
        match v {
            p::CloseReason::Done => w::CloseReason::Done,
            p::CloseReason::NotPlanned => w::CloseReason::NotPlanned,
            p::CloseReason::Duplicate(a) => w::CloseReason::Duplicate(ticket_key(a)),
        }
    }

    pub fn closed_ticket(v: &p::ClosedTicket) -> w::ClosedTicket {
        w::ClosedTicket {
            digest: ticket_digest(&v.digest),
            closed: v.closed.secs(),
            closer: v.closer.as_ref().map(closer),
            part_count: v.part_count,
            merged: v.merged.iter().map(change_digest).collect(),
        }
    }

    pub fn closer(v: &p::Closer) -> w::Closer {
        match v {
            p::Closer::Change { no, merged } => w::Closer::Change(w::CloserChange {
                no: no.get().to_string(),
                merged: *merged,
            }),
            p::Closer::Commit(a) => w::Closer::Commit(a.as_str().to_string()),
            p::Closer::Account(a) => w::Closer::Account(account(a)),
            p::Closer::ChangeElsewhere {
                project,
                item,
                link,
                ..
            } => w::Closer::ChangeElsewhere(w::CloserChangeElsewhere {
                project: project.as_str().to_string(),
                item: item.as_str().to_string(),
                link: link.as_str().to_string(),
            }),
            p::Closer::Unknown => w::Closer::Unknown,
            _ => w::Closer::Unknown,
        }
    }

    pub fn comment(v: &p::Comment) -> w::Comment {
        w::Comment {
            id: v.id.as_str().to_string(),
            author: v.author.as_ref().map(account),
            editor: v.editor.as_ref().map(account),
            created: v.created.secs(),
            edited: v.edited.as_ref().map(|x| x.secs()),
            body: v.body.clone(),
            markers: v.markers.iter().map(marker).collect(),
            revision: v.revision.as_str().to_string(),
            raw: v.raw.clone(),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn conclusion(v: &p::Conclusion) -> w::Conclusion {
        match v {
            p::Conclusion::Passed => w::Conclusion::Passed,
            p::Conclusion::Failed => w::Conclusion::Failed,
            p::Conclusion::Cancelled => w::Conclusion::Cancelled,
            p::Conclusion::Skipped => w::Conclusion::Skipped,
            p::Conclusion::Unknown => w::Conclusion::Unknown,
            _ => w::Conclusion::Unknown,
        }
    }

    pub fn depth(v: &p::Depth) -> w::Depth {
        match v {
            p::Depth::Cut { notes } => w::Depth::Cut(w::DepthCut { notes: *notes }),
            p::Depth::Last { notes } => w::Depth::Last(w::DepthLast { notes: notes.get() }),
            p::Depth::All => w::Depth::All,
        }
    }

    pub fn edit(v: &p::Edit) -> w::Edit {
        w::Edit {
            by: v.by.as_ref().map(account),
            at: v.at.secs(),
            after: v.after.clone(),
            markers: v.markers.iter().map(marker).collect(),
        }
    }

    pub fn facts(v: &p::Facts) -> w::Facts {
        w::Facts {
            id: v.id.as_ref().map(|i| i.as_str().to_string()),
            name: v.name.as_str().to_string(),
            public: v.public,
            tracker_on: v.tracker_on,
            archived: v.archived,
            default_branch: v.default_branch.as_str().to_string(),
        }
    }

    pub fn filed(v: &p::Filed) -> w::Filed {
        w::Filed {
            key: ticket_key(&v.key),
            title: v.title.clone(),
            first_line: v.first_line.clone(),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn filter(v: &p::Filter) -> w::Filter {
        w::Filter {
            open: v.open.as_ref().map(|x| *x),
            carrying: v.carrying.iter().map(mark).collect(),
            carrying_any: v.carrying_any.iter().map(mark).collect(),
            kind: v.kind.as_ref().map(kind),
            target: v.target.as_ref().map(|x| x.as_str().to_string()),
            blocker: v.blocker.as_ref().map(ticket_key),
            part: v.part.as_ref().map(ticket_key),
            mention: v.mention.as_ref().map(ticket_key),
        }
    }

    pub fn finish_marker(v: &p::FinishMarker) -> w::FinishMarker {
        w::FinishMarker {
            blueprint: v.blueprint.get().to_string(),
            result: finish_result(&v.result),
            by_poll: v.by_poll,
        }
    }

    pub fn finish_result(v: &p::FinishResult) -> w::FinishResult {
        match v {
            p::FinishResult::Opened => w::FinishResult::Opened,
            p::FinishResult::Refused => w::FinishResult::Refused,
            p::FinishResult::Stopped => w::FinishResult::Stopped,
        }
    }

    pub fn happened(v: &p::Happened) -> w::Happened {
        match v {
            p::Happened::Marked(a) => w::Happened::Marked(mark(a)),
            p::Happened::Unmarked(a) => w::Happened::Unmarked(mark(a)),
            p::Happened::Kind(a) => w::Happened::Kind(a.as_ref().map(kind)),
            p::Happened::Priority(a) => w::Happened::Priority(priority(a)),
            p::Happened::BlockerAdded(a) => w::Happened::BlockerAdded(ref_item(a)),
            p::Happened::BlockerRemoved(a) => w::Happened::BlockerRemoved(ref_item(a)),
            p::Happened::Assigned(a) => w::Happened::Assigned(account(a)),
            p::Happened::Unassigned(a) => w::Happened::Unassigned(account(a)),
            p::Happened::Targeted(a) => {
                w::Happened::Targeted(a.as_ref().map(|x| x.as_str().to_string()))
            }
            p::Happened::Retitled { from, to } => w::Happened::Retitled(w::HappenedRetitled {
                from: from.clone(),
                to: to.clone(),
            }),
            p::Happened::Closed { reason, closer: by } => w::Happened::Closed(w::HappenedClosed {
                reason: close_reason(reason),
                closer: by.as_ref().map(closer),
            }),
            p::Happened::Reopened => w::Happened::Reopened,
            p::Happened::Unknown => w::Happened::Unknown,
            _ => w::Happened::Unknown,
        }
    }

    pub fn happened_kind(v: &p::HappenedKind) -> w::HappenedKind {
        match v {
            p::HappenedKind::Marked => w::HappenedKind::Marked,
            p::HappenedKind::Unmarked => w::HappenedKind::Unmarked,
            p::HappenedKind::Kind => w::HappenedKind::Kind,
            p::HappenedKind::Priority => w::HappenedKind::Priority,
            p::HappenedKind::BlockerAdded => w::HappenedKind::BlockerAdded,
            p::HappenedKind::BlockerRemoved => w::HappenedKind::BlockerRemoved,
            p::HappenedKind::Assigned => w::HappenedKind::Assigned,
            p::HappenedKind::Unassigned => w::HappenedKind::Unassigned,
            p::HappenedKind::Targeted => w::HappenedKind::Targeted,
            p::HappenedKind::Retitled => w::HappenedKind::Retitled,
            p::HappenedKind::Closed => w::HappenedKind::Closed,
            p::HappenedKind::Reopened => w::HappenedKind::Reopened,
            p::HappenedKind::Unknown => w::HappenedKind::Unknown,
            _ => w::HappenedKind::Unknown,
        }
    }

    pub fn item(v: &p::Item) -> w::Item {
        match v {
            p::Item::Ticket(a) => w::Item::Ticket(ticket_key(a)),
            p::Item::Change(a) => w::Item::Change(a.get().to_string()),
        }
    }

    pub fn kind(v: &p::Kind) -> w::Kind {
        match v {
            p::Kind::Feature => w::Kind::Feature,
            p::Kind::Bug => w::Kind::Bug,
            p::Kind::Task => w::Kind::Task,
            p::Kind::Epic => w::Kind::Epic,
            p::Kind::Other(a) => w::Kind::Other(a.as_str().to_string()),
            p::Kind::Unknown => w::Kind::Unknown,
            _ => w::Kind::Unknown,
        }
    }

    pub fn last_attempt_marker(v: &p::LastAttemptMarker) -> w::LastAttemptMarker {
        w::LastAttemptMarker {
            base: v.base.as_str().to_string(),
            note: v.note.clone(),
        }
    }

    pub fn mark(v: &p::Mark) -> w::Mark {
        match v {
            p::Mark::Act(a) => w::Mark::Act(act(a)),
            p::Mark::State(a) => w::Mark::State(state(a)),
            p::Mark::Choice(a) => w::Mark::Choice(choice(a)),
            p::Mark::Epic => w::Mark::Epic,
            p::Mark::Project(a) => w::Mark::Project(a.as_str().to_string()),
            p::Mark::Unknown => w::Mark::Unknown,
            _ => w::Mark::Unknown,
        }
    }

    pub fn mark_held(v: &p::MarkHeld) -> w::MarkHeld {
        w::MarkHeld {
            mark: mark(&v.mark),
            id: v.id.as_str().to_string(),
            created: v.created.as_ref().map(|x| x.secs()),
        }
    }

    pub fn marker(v: &p::Marker) -> w::Marker {
        match v {
            p::Marker::Question {
                kind,
                blueprint,
                turn,
            } => w::Marker::Question(w::MarkerQuestion {
                kind: question_kind(kind),
                blueprint: blueprint.get().to_string(),
                turn: turn.get(),
            }),
            p::Marker::Blocked { by } => w::Marker::Blocked(w::MarkerBlocked {
                by: by.iter().map(ref_ticket_key).collect(),
            }),
            p::Marker::HoldCleared => w::Marker::HoldCleared,
            p::Marker::Park(a) => w::Marker::Park(park_marker(a)),
            p::Marker::Finish(a) => w::Marker::Finish(finish_marker(a)),
            p::Marker::LastAttempt(a) => w::Marker::LastAttempt(last_attempt_marker(a)),
            p::Marker::Millwright(a) => w::Marker::Millwright(millwright_marker(a)),
            p::Marker::TicketOf(a) => w::Marker::TicketOf(ref_ticket_key(a)),
            p::Marker::Link { blueprint, remove } => w::Marker::Link(w::MarkerLink {
                blueprint: blueprint.get().to_string(),
                remove: *remove,
            }),
            p::Marker::Declined { question } => w::Marker::Declined(w::MarkerDeclined {
                question: question.as_str().to_string(),
            }),
            p::Marker::Project { name, key, fields } => w::Marker::Project(w::MarkerProject {
                name: name.as_str().to_string(),
                key: key.as_ref().map(|x| x.as_str().to_string()),
                fields: fields.iter().map(|x| (x.0.clone(), x.1.clone())).collect(),
            }),
            p::Marker::Unreadable { kind } => w::Marker::Unreadable(w::MarkerUnreadable {
                kind: marker_kind(kind),
            }),
            p::Marker::Bare { kind, read } => w::Marker::Bare(w::MarkerBare {
                kind: marker_kind(kind),
                read: read.as_ref().map(|x| marker_inner(x)),
            }),
            p::Marker::Unknown => w::Marker::Unknown,
            _ => w::Marker::Unknown,
        }
    }

    pub fn marker_inner(v: &p::Marker) -> w::MarkerInner {
        match v {
            p::Marker::Question {
                kind,
                blueprint,
                turn,
            } => w::MarkerInner::Question(w::MarkerQuestion {
                kind: question_kind(kind),
                blueprint: blueprint.get().to_string(),
                turn: turn.get(),
            }),
            p::Marker::Blocked { by } => w::MarkerInner::Blocked(w::MarkerBlocked {
                by: by.iter().map(ref_ticket_key).collect(),
            }),
            p::Marker::HoldCleared => w::MarkerInner::HoldCleared,
            p::Marker::Park(a) => w::MarkerInner::Park(park_marker(a)),
            p::Marker::Finish(a) => w::MarkerInner::Finish(finish_marker(a)),
            p::Marker::LastAttempt(a) => w::MarkerInner::LastAttempt(last_attempt_marker(a)),
            p::Marker::Millwright(a) => w::MarkerInner::Millwright(millwright_marker(a)),
            p::Marker::TicketOf(a) => w::MarkerInner::TicketOf(ref_ticket_key(a)),
            p::Marker::Link { blueprint, remove } => w::MarkerInner::Link(w::MarkerLink {
                blueprint: blueprint.get().to_string(),
                remove: *remove,
            }),
            p::Marker::Declined { question } => w::MarkerInner::Declined(w::MarkerDeclined {
                question: question.as_str().to_string(),
            }),
            p::Marker::Project { name, key, fields } => w::MarkerInner::Project(w::MarkerProject {
                name: name.as_str().to_string(),
                key: key.as_ref().map(|x| x.as_str().to_string()),
                fields: fields.iter().map(|x| (x.0.clone(), x.1.clone())).collect(),
            }),
            p::Marker::Unreadable { kind } => w::MarkerInner::Unreadable(w::MarkerUnreadable {
                kind: marker_kind(kind),
            }),
            p::Marker::Unknown => w::MarkerInner::Unknown,
            _ => w::MarkerInner::Unknown,
        }
    }

    pub fn marker_kind(v: &p::MarkerKind) -> w::MarkerKind {
        match v {
            p::MarkerKind::Question => w::MarkerKind::Question,
            p::MarkerKind::Blocked => w::MarkerKind::Blocked,
            p::MarkerKind::HoldCleared => w::MarkerKind::HoldCleared,
            p::MarkerKind::Park => w::MarkerKind::Park,
            p::MarkerKind::Finish => w::MarkerKind::Finish,
            p::MarkerKind::LastAttempt => w::MarkerKind::LastAttempt,
            p::MarkerKind::Millwright => w::MarkerKind::Millwright,
            p::MarkerKind::TicketOf => w::MarkerKind::TicketOf,
            p::MarkerKind::Link => w::MarkerKind::Link,
            p::MarkerKind::Declined => w::MarkerKind::Declined,
            p::MarkerKind::Project(a) => w::MarkerKind::Project(a.as_str().to_string()),
            p::MarkerKind::Unknown => w::MarkerKind::Unknown,
            _ => w::MarkerKind::Unknown,
        }
    }

    pub fn mergeable(v: &p::Mergeable) -> w::Mergeable {
        match v {
            p::Mergeable::Yes => w::Mergeable::Yes,
            p::Mergeable::No(a) => w::Mergeable::No(not_mergeable(a)),
            p::Mergeable::Unknown => w::Mergeable::Unknown,
        }
    }

    pub fn millwright_action(v: &p::MillwrightAction) -> w::MillwrightAction {
        match v {
            p::MillwrightAction::Retry => w::MillwrightAction::Retry,
            p::MillwrightAction::Change => w::MillwrightAction::Change,
            p::MillwrightAction::Answer => w::MillwrightAction::Answer,
            p::MillwrightAction::Finish => w::MillwrightAction::Finish,
            p::MillwrightAction::Person => w::MillwrightAction::Person,
            p::MillwrightAction::Ask => w::MillwrightAction::Ask,
        }
    }

    pub fn millwright_marker(v: &p::MillwrightMarker) -> w::MillwrightMarker {
        w::MillwrightMarker {
            blueprint: v.blueprint.get().to_string(),
            action: millwright_action(&v.action),
        }
    }

    pub fn not_mergeable(v: &p::NotMergeable) -> w::NotMergeable {
        match v {
            p::NotMergeable::Conflict => w::NotMergeable::Conflict,
            p::NotMergeable::Behind => w::NotMergeable::Behind,
            p::NotMergeable::ChecksFailing => w::NotMergeable::ChecksFailing,
            p::NotMergeable::ReviewWanted => w::NotMergeable::ReviewWanted,
            p::NotMergeable::Draft => w::NotMergeable::Draft,
            p::NotMergeable::Blocked => w::NotMergeable::Blocked,
            p::NotMergeable::Unknown => w::NotMergeable::Unknown,
            _ => w::NotMergeable::Unknown,
        }
    }

    pub fn overall(v: &p::Overall) -> w::Overall {
        match v {
            p::Overall::Pass => w::Overall::Pass,
            p::Overall::Fail => w::Overall::Fail,
            p::Overall::Pending => w::Overall::Pending,
            p::Overall::None => w::Overall::None,
            p::Overall::Unknown => w::Overall::Unknown,
        }
    }

    pub fn park_marker(v: &p::ParkMarker) -> w::ParkMarker {
        w::ParkMarker {
            blueprint: v.blueprint.get().to_string(),
            step: v.step.as_str().to_string(),
            kind: v.kind.as_str().to_string(),
            provider: v.provider,
            sig: v.sig.as_str().to_string(),
        }
    }

    pub fn part(v: &p::Part) -> w::Part {
        w::Part {
            key: ref_ticket_key(&v.key),
            open: v.open,
            title: v.title.clone(),
            link: v.link.as_ref().map(|l| l.as_str().to_string()),
        }
    }

    pub fn priority(v: &p::Priority) -> w::Priority {
        match v {
            p::Priority::Urgent => w::Priority::Urgent,
            p::Priority::Normal => w::Priority::Normal,
        }
    }

    pub fn question_kind(v: &p::QuestionKind) -> w::QuestionKind {
        match v {
            p::QuestionKind::Park => w::QuestionKind::Park,
            p::QuestionKind::Plan => w::QuestionKind::Plan,
            p::QuestionKind::Unknown => w::QuestionKind::Unknown,
            _ => w::QuestionKind::Unknown,
        }
    }

    pub fn ref_blueprint_no(v: &p::Ref<p::BlueprintNo>) -> w::RefBlueprintNo {
        match v {
            p::Ref::Here(a) => w::RefBlueprintNo::Here(a.get().to_string()),
            p::Ref::Elsewhere { project, item } => {
                w::RefBlueprintNo::Elsewhere(w::RefBlueprintNoElsewhere {
                    project: project.as_str().to_string(),
                    item: item.as_str().to_string(),
                })
            }
        }
    }

    pub fn ref_change_no(v: &p::Ref<p::ChangeNo>) -> w::RefChangeNo {
        match v {
            p::Ref::Here(a) => w::RefChangeNo::Here(a.get().to_string()),
            p::Ref::Elsewhere { project, item } => {
                w::RefChangeNo::Elsewhere(w::RefChangeNoElsewhere {
                    project: project.as_str().to_string(),
                    item: item.as_str().to_string(),
                })
            }
        }
    }

    pub fn ref_item(v: &p::Ref<p::Item>) -> w::RefItem {
        match v {
            p::Ref::Here(a) => w::RefItem::Here(item(a)),
            p::Ref::Elsewhere { project, item } => w::RefItem::Elsewhere(w::RefItemElsewhere {
                project: project.as_str().to_string(),
                item: item.as_str().to_string(),
            }),
        }
    }

    pub fn ref_ticket_key(v: &p::Ref<p::TicketKey>) -> w::RefTicketKey {
        match v {
            p::Ref::Here(a) => w::RefTicketKey::Here(ticket_key(a)),
            p::Ref::Elsewhere { project, item } => {
                w::RefTicketKey::Elsewhere(w::RefTicketKeyElsewhere {
                    project: project.as_str().to_string(),
                    item: item.as_str().to_string(),
                })
            }
        }
    }

    pub fn relation(v: &p::Relation) -> w::Relation {
        match v {
            p::Relation::Owner => w::Relation::Owner,
            p::Relation::Member => w::Relation::Member,
            p::Relation::Collaborator => w::Relation::Collaborator,
            p::Relation::Outside => w::Relation::Outside,
            p::Relation::Unknown => w::Relation::Unknown,
            _ => w::Relation::Unknown,
        }
    }

    pub fn release(v: &p::Release) -> w::Release {
        w::Release {
            id: v.id.as_str().to_string(),
            tag: v.tag.as_str().to_string(),
            title: v.title.clone(),
            draft: v.draft,
            prerelease: v.prerelease,
            published: v.published.as_ref().map(|x| x.secs()),
            notes: v.notes.clone(),
            files: v.files.iter().map(release_file).collect(),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn release_file(v: &p::ReleaseFile) -> w::ReleaseFile {
        w::ReleaseFile {
            name: v.name.as_str().to_string(),
            size: v.size.to_string(),
        }
    }

    pub fn rev(v: &p::Rev) -> w::Rev {
        match v {
            p::Rev::Commit(a) => w::Rev::Commit(a.as_str().to_string()),
            p::Rev::Branch(a) => w::Rev::Branch(a.as_str().to_string()),
            p::Rev::Tag(a) => w::Rev::Tag(a.as_str().to_string()),
        }
    }

    pub fn review(v: &p::Review) -> w::Review {
        w::Review {
            by: v.by.as_ref().map(account),
            verdict: verdict(&v.verdict),
            at: v.at.secs(),
            notes: v.notes.iter().map(review_note).collect(),
        }
    }

    pub fn review_comment(v: &p::ReviewComment) -> w::ReviewComment {
        w::ReviewComment {
            id: v.id.to_string(),
            by: v.by.as_ref().map(account),
            at: v.at.secs(),
            edited: v.edited.as_ref().map(|x| x.secs()),
            body: v.body.clone(),
            path: v.path.as_ref().map(|x| x.as_str().to_string()),
            line: v.line.as_ref().map(|x| *x),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn review_note(v: &p::ReviewNote) -> w::ReviewNote {
        w::ReviewNote {
            by: v.by.as_ref().map(account),
            path: v.path.as_ref().map(|x| x.as_str().to_string()),
            body: v.body.clone(),
        }
    }

    pub fn size(v: &p::Size) -> w::Size {
        w::Size {
            files: v.files,
            added: v.added,
            deleted: v.deleted,
        }
    }

    pub fn state(v: &p::State) -> w::State {
        match v {
            p::State::Running => w::State::Running,
            p::State::Planning => w::State::Planning,
            p::State::Refreshing => w::State::Refreshing,
            p::State::AwaitingMerge => w::State::AwaitingMerge,
            p::State::Shipped => w::State::Shipped,
            p::State::Question => w::State::Question,
            p::State::NeedsPerson => w::State::NeedsPerson,
            p::State::Replaced => w::State::Replaced,
            p::State::Refined => w::State::Refined,
            p::State::Escalated => w::State::Escalated,
            p::State::Proposal => w::State::Proposal,
            p::State::Unknown => w::State::Unknown,
            _ => w::State::Unknown,
        }
    }

    pub fn tag(v: &p::Tag) -> w::Tag {
        w::Tag {
            name: v.name.as_str().to_string(),
            commit: v.commit.as_str().to_string(),
            at: v.at.as_ref().map(|x| x.secs()),
            annotated: v.annotated,
        }
    }

    pub fn target(v: &p::Target) -> w::Target {
        w::Target {
            id: v.id.as_str().to_string(),
            title: v.title.clone(),
            due: v.due.as_ref().map(|x| x.secs()),
            created: v.created.secs(),
            open: v.open,
            open_count: v.open_count,
            closed_count: v.closed_count,
        }
    }

    pub fn target_name(v: &p::TargetName) -> w::TargetName {
        w::TargetName {
            id: v.id.as_str().to_string(),
            title: v.title.clone(),
            open: v.open.as_ref().map(|x| *x),
            due: v.due.as_ref().map(|x| x.secs()),
        }
    }

    pub fn ticket(v: &p::Ticket) -> w::Ticket {
        w::Ticket {
            digest: ticket_digest(&v.digest),
            text: v.text.clone(),
            raw: v.raw.clone(),
            closed: v.closed.as_ref().map(|x| x.secs()),
            closer: v.closer.as_ref().map(closer),
            parts: v.parts.iter().map(part).collect(),
            blockers: v.blockers.iter().map(blocker).collect(),
            assignees: v.assignees.iter().map(account).collect(),
            markers: v.markers.iter().map(marker).collect(),
            mentioned_by: v.mentioned_by.iter().map(ref_change_no).collect(),
            history: took_ticket_event(&v.history),
        }
    }

    pub fn ticket_change(v: &p::TicketChange) -> w::TicketChange {
        w::TicketChange {
            digest: ticket_digest(&v.digest),
            text: v.text.clone(),
            closed: v.closed.as_ref().map(|x| x.secs()),
            parts: v.parts.iter().map(part).collect(),
        }
    }

    pub fn site_page(v: &p::SitePage) -> w::SitePage {
        match v {
            p::SitePage::Project => w::SitePage::Project,
            p::SitePage::Tickets(f) => w::SitePage::Tickets(filter(f)),
            p::SitePage::Unknown => w::SitePage::Unknown,
            _ => w::SitePage::Unknown,
        }
    }

    pub fn ticket_delta(v: &p::TicketDelta) -> w::TicketDelta {
        w::TicketDelta {
            tickets: v.tickets.iter().map(ticket_change).collect(),
            notes: v
                .notes
                .iter()
                .map(|x| (ticket_key(&x.0), comment(&x.1)))
                .collect(),
            next: v.next.as_str().to_string(),
            more: v.more,
        }
    }

    pub fn ticket_digest(v: &p::TicketDigest) -> w::TicketDigest {
        w::TicketDigest {
            key: ticket_key(&v.key),
            title: v.title.clone(),
            state: ticket_state(&v.state),
            kind: v.kind.as_ref().map(kind),
            priority: priority(&v.priority),
            marks: v.marks.iter().map(mark).collect(),
            labels: v.labels.clone(),
            marks_held: v.marks_held.iter().map(mark_held).collect(),
            target: v.target.as_ref().map(target_name),
            author: v.author.as_ref().map(account),
            author_relation: v.author_relation.as_ref().map(relation),
            parent: v.parent.as_ref().map(ref_ticket_key),
            stable_id: v.stable_id.as_ref().map(|s| s.as_str().to_string()),
            url: v.url.as_ref().map(|u| u.as_str().to_string()),
            parent_stable_id: v.parent_stable_id.as_ref().map(|s| s.as_str().to_string()),
            created: v.created.secs(),
            updated: v.updated.secs(),
            revision: v.revision.as_str().to_string(),
            link: v.link.as_str().to_string(),
        }
    }

    pub fn ticket_event(v: &p::TicketEvent) -> w::TicketEvent {
        w::TicketEvent {
            what: happened(&v.what),
            by: v.by.as_ref().map(account),
            at: v.at.as_ref().map(|x| x.secs()),
            mark_id: v.mark_id.as_ref().map(|x| x.as_str().to_string()),
            event_id: v.event_id.as_ref().map(|x| x.as_str().to_string()),
        }
    }

    pub fn ticket_key(v: &p::TicketKey) -> w::TicketKey {
        match v {
            p::TicketKey::Number(a) => w::TicketKey::Number(a.get().to_string()),
            p::TicketKey::Key(a) => w::TicketKey::Key(a.as_str().to_string()),
        }
    }

    pub fn ticket_state(v: &p::TicketState) -> w::TicketState {
        match v {
            p::TicketState::Open => w::TicketState::Open,
            p::TicketState::Closed(a) => w::TicketState::Closed(close_reason(a)),
        }
    }

    pub fn took_change_event(v: &p::Took<p::ChangeEvent>) -> w::TookChangeEvent {
        w::TookChangeEvent {
            items: v.items.iter().map(change_event).collect(),
            more: v.more,
        }
    }

    pub fn took_comment(v: &p::Took<p::Comment>) -> w::TookComment {
        w::TookComment {
            items: v.items.iter().map(comment).collect(),
            more: v.more,
        }
    }

    pub fn took_release(v: &p::Took<p::Release>) -> w::TookRelease {
        w::TookRelease {
            items: v.items.iter().map(release).collect(),
            more: v.more,
        }
    }

    pub fn took_tag(v: &p::Took<p::Tag>) -> w::TookTag {
        w::TookTag {
            items: v.items.iter().map(tag).collect(),
            more: v.more,
        }
    }

    pub fn took_ticket_digest(v: &p::Took<p::TicketDigest>) -> w::TookTicketDigest {
        w::TookTicketDigest {
            items: v.items.iter().map(ticket_digest).collect(),
            more: v.more,
        }
    }

    pub fn took_ticket_event(v: &p::Took<p::TicketEvent>) -> w::TookTicketEvent {
        w::TookTicketEvent {
            items: v.items.iter().map(ticket_event).collect(),
            more: v.more,
        }
    }

    pub fn verdict(v: &p::Verdict) -> w::Verdict {
        match v {
            p::Verdict::Approved => w::Verdict::Approved,
            p::Verdict::ChangesAsked => w::Verdict::ChangesAsked,
            p::Verdict::Commented => w::Verdict::Commented,
            p::Verdict::Unknown => w::Verdict::Unknown,
            _ => w::Verdict::Unknown,
        }
    }

    pub fn window(v: &p::Window) -> w::Window {
        match v {
            p::Window::Whole(a) => w::Window::Whole(a.get()),
            p::Window::Last(a) => w::Window::Last(a.get()),
        }
    }

    pub fn with_closer(v: &p::WithCloser) -> w::WithCloser {
        w::WithCloser {
            digest: ticket_digest(&v.digest),
            closer: v.closer.as_ref().map(closer),
            merged: v.merged.iter().map(change_digest).collect(),
        }
    }

    pub fn within(v: &p::Within) -> w::Within {
        match v {
            p::Within::Titles => w::Within::Titles,
            p::Within::Everything => w::Within::Everything,
        }
    }
}

/// The world's types read as the ports'.
pub mod from {
    use std::num::{NonZeroU32, NonZeroU64};

    use crate::bindings::tehas::adapter::outcome as w;
    use crate::typed::caller;
    use tehas_ports as p;

    pub use super::blueprint_writes::from::*;
    pub use super::blueprints::from::*;
    pub use super::board::from::*;
    pub use super::code_host_writes::from::*;
    pub use super::reads::from::*;
    pub use super::runs::from::*;
    pub use super::ticket_writes::from::*;

    /// What an answer that does not keep a port's rule is.
    pub const MALFORMED: p::Outcome = p::Outcome::Unread(p::Unread::Malformed);

    pub fn realm(r: w::Realm) -> p::Realm {
        match r {
            w::Realm::CodeHost => p::Realm::CodeHost,
            w::Realm::Issues => p::Realm::Issues,
            w::Realm::Tickets => p::Realm::Tickets,
        }
    }

    pub fn scope(s: w::Scope) -> p::Scope {
        match s {
            w::Scope::Full => p::Scope::Full,
            w::Scope::Cycle => p::Scope::Cycle,
            w::Scope::CycleMerge => p::Scope::CycleMerge,
            w::Scope::Session => p::Scope::Session,
            w::Scope::Read => p::Scope::Read,
            w::Scope::Files => p::Scope::Files,
            w::Scope::Agent => p::Scope::Agent,
            w::Scope::Unknown => p::Scope::Unknown,
        }
    }

    pub fn actor(a: w::Actor) -> p::Actor {
        match a {
            w::Actor::Ours(s) => p::Actor::Ours(scope(s)),
            w::Actor::Person(k) => p::Actor::Person(p::PersonKey::new(k)),
            w::Actor::Operator => p::Actor::Operator,
            w::Actor::Deploy(k) => p::Actor::Deploy(p::PersonKey::new(k)),
            w::Actor::Given(k) => p::Actor::Given(p::PersonKey::new(k)),
            w::Actor::Anonymous => p::Actor::Anonymous,
        }
    }

    pub fn access(a: w::Access) -> p::Access {
        match a {
            w::Access::Fetch => p::Access::Fetch,
            w::Access::Push => p::Access::Push,
        }
    }

    /// A remote's URL, which crosses alone: the host fills the credential
    /// (10.2).
    pub fn git_remote(text: String) -> p::Got<p::GitRemote> {
        p::GitRemote::new(text).map_err(|_| MALFORMED)
    }

    pub fn account_kind(k: w::AccountKind) -> p::AccountKind {
        match k {
            w::AccountKind::Ours => p::AccountKind::Ours,
            w::AccountKind::Bot => p::AccountKind::Bot,
            w::AccountKind::Person => p::AccountKind::Person,
            w::AccountKind::Unknown => p::AccountKind::Unknown,
        }
    }

    std::thread_local! {
        /// The factory's own account id of the handle whose answer is read
        /// on this thread, set by `bot` for that read alone.
        static BOT: std::cell::Cell<Option<NonZeroU64>> = const { std::cell::Cell::new(None) };
    }

    /// The bot id `account` reads, set on this thread until the scope
    /// drops; the one before comes back then.
    pub(crate) struct BotScope(Option<NonZeroU64>);

    /// Read the answers of this thread with `id` as the factory's own
    /// account until the scope drops. None makes no account ours.
    pub(crate) fn bot(id: Option<NonZeroU64>) -> BotScope {
        BotScope(BOT.with(|b| b.replace(id)))
    }

    impl Drop for BotScope {
        fn drop(&mut self) {
            BOT.with(|b| b.set(self.0));
        }
    }

    std::thread_local! {
        /// Whether `account` met a component's `ours` in the batch read
        /// on this thread.
        static NAMED_OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The answers of a batch, each key as `read` gives it, unless one
    /// names an account `ours`: that fails the whole answer, every key
    /// `MALFORMED`, as it fails a list.
    pub(crate) fn batch<K, R>(read: impl FnOnce() -> Vec<(K, p::Got<R>)>) -> Vec<(K, p::Got<R>)> {
        let before = NAMED_OURS.with(|n| n.replace(false));
        let read = read();
        if !NAMED_OURS.with(|n| n.replace(before)) {
            return read;
        }
        read.into_iter().map(|(k, _)| (k, Err(MALFORMED))).collect()
    }

    /// An account as the ports read it. The factory's own account is
    /// the host's to judge: a bot whose id is the bot id of the read, in
    /// its canonical decimal, is `Ours`, and nothing else is. A component
    /// that names an account `ours` itself fails the answer.
    pub fn account(a: w::Account) -> p::Got<p::Account> {
        let bot = BOT.with(std::cell::Cell::get);
        let kind = match a.kind {
            w::AccountKind::Ours => {
                NAMED_OURS.with(|n| n.set(true));
                return Err(MALFORMED);
            }
            w::AccountKind::Bot
                if bot.is_some_and(|b| a.id.as_deref() == Some(b.to_string().as_str())) =>
            {
                p::AccountKind::Ours
            }
            k => account_kind(k),
        };
        let mut out = p::Account::new(realm(a.realm), p::Login::new(a.login), kind);
        out.id = a.id.map(p::AccountId::new);
        Ok(out)
    }

    pub fn standing(s: w::Standing) -> p::Standing {
        match s {
            w::Standing::None => p::Standing::None,
            w::Standing::Read => p::Standing::Read,
            w::Standing::Triage => p::Standing::Triage,
            w::Standing::Write => p::Standing::Write,
            w::Standing::Maintain => p::Standing::Maintain,
            w::Standing::Admin => p::Standing::Admin,
        }
    }

    pub fn pool(x: w::Pool) -> p::Pool {
        match x {
            w::Pool::Calls => p::Pool::Calls,
            w::Pool::Priced => p::Pool::Priced,
            w::Pool::Search => p::Pool::Search,
            w::Pool::Writes => p::Pool::Writes,
            w::Pool::Unknown => p::Pool::Unknown,
        }
    }

    pub fn outcome(o: w::Outcome) -> p::Outcome {
        match o {
            w::Outcome::NotFound => p::Outcome::NotFound,
            w::Outcome::Conflict(l) => p::Outcome::Conflict(match l {
                w::Lost::Changed => p::Lost::Changed,
                w::Lost::Gone => p::Lost::Gone,
                w::Lost::HeadMoved => p::Lost::HeadMoved,
                w::Lost::Elsewhere => p::Lost::Elsewhere,
            }),
            w::Outcome::Refused(r) => p::Outcome::Refused(match r {
                w::Refusal::Invalid => p::Refusal::Invalid,
                w::Refusal::Cycle => p::Refusal::Cycle,
                w::Refusal::NotMergeable => p::Refusal::NotMergeable,
                w::Refusal::Exists => p::Refusal::Exists,
                w::Refusal::Unsupported => p::Refusal::Unsupported,
                w::Refusal::ReadOnly => p::Refusal::ReadOnly,
                w::Refusal::Unknown => p::Refusal::Unknown,
            }),
            w::Outcome::Forbidden => p::Outcome::Forbidden,
            w::Outcome::SignedOut => p::Outcome::SignedOut,
            w::Outcome::Spent(s) => p::Outcome::Spent {
                pool: pool(s.pool),
                until: p::At::new(s.until),
            },
            w::Outcome::Unavailable(u) => p::Outcome::Unavailable {
                why: match u.why {
                    w::Passing::Timeout => p::Passing::Timeout,
                    w::Passing::Unreachable => p::Passing::Unreachable,
                    w::Passing::Server => p::Passing::Server,
                    w::Passing::Broken => p::Passing::Broken,
                },
                sent: match u.sent {
                    w::Sent::No => p::Sent::No,
                    w::Sent::Maybe => p::Sent::Maybe,
                },
            },
            w::Outcome::Unread(u) => p::Outcome::Unread(match u {
                w::Unread::Cut => p::Unread::Cut,
                w::Unread::Inconsistent => p::Unread::Inconsistent,
                w::Unread::TooLarge => p::Unread::TooLarge,
                w::Unread::Malformed => p::Unread::Malformed,
                w::Unread::Unknown => p::Unread::Unknown,
            }),
        }
    }

    pub fn port_name(n: w::PortName) -> p::PortName {
        match n {
            w::PortName::Tickets => p::PortName::Tickets,
            w::PortName::Blueprints => p::PortName::Blueprints,
            w::PortName::CodeHost => p::PortName::CodeHost,
            w::PortName::Identity => p::PortName::Identity,
            w::PortName::Board => p::PortName::Board,
            w::PortName::Unknown => p::PortName::Unknown,
        }
    }

    pub fn report(r: w::Report) -> p::Report {
        let mut out = p::Report::new(port_name(r.port), outcome(r.outcome));
        out.calls = r.calls;
        out
    }

    pub fn meter_row(r: w::MeterRow) -> p::MeterRow {
        let mut out = p::MeterRow::new(caller(&r.caller), port_name(r.port), pool(r.pool));
        out.calls = r.calls;
        out.points = r.points;
        out
    }

    /// Each item read, or the first that does not read.
    pub fn list<W, P>(v: Vec<W>, from: impl FnMut(W) -> p::Got<P>) -> p::Got<Vec<P>> {
        v.into_iter().map(from).collect()
    }

    /// A whole list, each item read.
    pub fn whole<W, P>(v: Vec<W>, from: impl FnMut(W) -> p::Got<P>) -> p::Got<p::Whole<P>> {
        list(v, from).map(p::Whole::new)
    }

    /// A link, if it keeps `WebLink`'s rule.
    pub fn web_link(text: String) -> p::Got<p::WebLink> {
        p::WebLink::new(text).map_err(|_| MALFORMED)
    }

    /// A `u64` as its decimal text crosses it (part 5): digits alone, no
    /// sign, no leading zero, within `u64`.
    pub fn decimal(text: &str) -> p::Got<u64> {
        let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        if !digits || (text.len() > 1 && text.starts_with('0')) {
            return Err(MALFORMED);
        }
        text.parse().map_err(|_| MALFORMED)
    }

    /// A number that is never zero, as its decimal text.
    pub fn nonzero(text: &str) -> p::Got<NonZeroU64> {
        NonZeroU64::new(decimal(text)?).ok_or(MALFORMED)
    }

    pub fn act(v: w::Act) -> p::Got<p::Act> {
        Ok(match v {
            w::Act::Approve => p::Act::Approve,
            w::Act::Plan => p::Act::Plan,
            w::Act::Refine => p::Act::Refine,
            w::Act::Finish => p::Act::Finish,
            w::Act::Block => p::Act::Block,
            w::Act::Pause => p::Act::Pause,
            w::Act::Unknown => p::Act::Unknown,
        })
    }

    pub fn author(v: w::Author) -> p::Got<p::Author> {
        Ok(match v {
            w::Author::Me => p::Author::Me,
            w::Author::Account(a) => p::Author::Account(p::AccountId::new(a)),
        })
    }

    pub fn blocker(v: w::Blocker) -> p::Got<p::Blocker> {
        Ok(p::Blocker::new(ref_item(v.on)?, blocker_state(v.state)?))
    }

    pub fn blocker_state(v: w::BlockerState) -> p::Got<p::BlockerState> {
        Ok(match v {
            w::BlockerState::Open => p::BlockerState::Open,
            w::BlockerState::Closed => p::BlockerState::Closed,
            w::BlockerState::Merged => p::BlockerState::Merged,
        })
    }

    pub fn change(v: w::Change) -> p::Got<p::Change> {
        let mut out = p::Change::new(change_digest(v.digest)?);
        out.body = v.body;
        out.files = v
            .files
            .into_iter()
            .map(changed_file)
            .collect::<p::Got<Vec<_>>>()?;
        out.reviews = v
            .reviews
            .into_iter()
            .map(review)
            .collect::<p::Got<Vec<_>>>()?;
        out.comments = v
            .comments
            .into_iter()
            .map(comment)
            .collect::<p::Got<Vec<_>>>()?;
        Ok(out)
    }

    pub fn change_delta(v: w::ChangeDelta) -> p::Got<p::ChangeDelta> {
        let mut out = p::ChangeDelta::new(p::Cursor::new(v.next));
        out.changes = v
            .changes
            .into_iter()
            .map(change_digest)
            .collect::<p::Got<Vec<_>>>()?;
        out.comments = v
            .comments
            .into_iter()
            .map(|x| -> p::Got<_> {
                Ok({
                    let (x0, x1) = x;
                    (p::ChangeNo::from(nonzero(&x0)?), comment(x1)?)
                })
            })
            .collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }

    pub fn change_digest(v: w::ChangeDigest) -> p::Got<p::ChangeDigest> {
        let mut out = p::ChangeDigest::new(
            p::ChangeNo::from(nonzero(&v.no)?),
            change_state(v.state)?,
            p::Branch::new(v.head).map_err(|_| MALFORMED)?,
            p::CommitId::new(v.head_commit).map_err(|_| MALFORMED)?,
            p::Branch::new(v.base).map_err(|_| MALFORMED)?,
            p::CommitId::new(v.base_commit).map_err(|_| MALFORMED)?,
            p::At::new(v.created),
            p::At::new(v.updated),
            web_link(v.link)?,
        );
        out.title = v.title;
        out.author = v.author.map(account).transpose()?;
        out.author_relation = v.author_relation.map(relation).transpose()?;
        out.from_fork = v.from_fork;
        out.draft = v.draft;
        out.merge_state = mergeable(v.merge_state)?;
        out.marks = v.marks.into_iter().map(mark).collect::<p::Got<Vec<_>>>()?;
        out.closes = v
            .closes
            .into_iter()
            .map(ref_blueprint_no)
            .collect::<p::Got<Vec<_>>>()?;
        out.says_closes = v
            .says_closes
            .into_iter()
            .map(ref_blueprint_no)
            .collect::<p::Got<Vec<_>>>()?;
        out.size = v.size.map(size).transpose()?;
        out.body = v.body;
        out.edited = v.edited.map(p::At::new);
        out.editor = v.editor.map(account).transpose()?;
        Ok(out)
    }

    pub fn change_event(v: w::ChangeEvent) -> p::Got<p::ChangeEvent> {
        let mut out = p::ChangeEvent::new(change_happened(v.what)?, p::At::new(v.at));
        out.by = v.by.map(account).transpose()?;
        out.committed = v.committed.map(p::At::new);
        Ok(out)
    }

    pub fn change_filter(v: w::ChangeFilter) -> p::Got<p::ChangeFilter> {
        Ok(p::ChangeFilter {
            states: change_states(v.states)?,
            author: v.author.map(author).transpose()?,
            head: v
                .head
                .map(|x| -> p::Got<_> { p::Branch::new(x).map_err(|_| MALFORMED) })
                .transpose()?,
            carrying: v
                .carrying
                .into_iter()
                .map(mark)
                .collect::<p::Got<Vec<_>>>()?,
            closing: v
                .closing
                .into_iter()
                .map(|x| -> p::Got<_> { Ok(p::BlueprintNo::from(nonzero(&x)?)) })
                .collect::<p::Got<Vec<_>>>()?,
            merged_since: v.merged_since.map(p::At::new),
            updated_since: v.updated_since.map(p::At::new),
            numbers: v
                .numbers
                .into_iter()
                .map(|x| -> p::Got<_> { Ok(p::ChangeNo::from(nonzero(&x)?)) })
                .collect::<p::Got<Vec<_>>>()?,
            bodies: v.bodies,
        })
    }

    pub fn change_happened(v: w::ChangeHappened) -> p::Got<p::ChangeHappened> {
        Ok(match v {
            w::ChangeHappened::Pushed => p::ChangeHappened::Pushed,
            w::ChangeHappened::Commented => p::ChangeHappened::Commented,
            w::ChangeHappened::Reviewed => p::ChangeHappened::Reviewed,
            w::ChangeHappened::Marked(a) => p::ChangeHappened::Marked(mark(a)?),
            w::ChangeHappened::Unmarked(a) => p::ChangeHappened::Unmarked(mark(a)?),
            w::ChangeHappened::Merged => p::ChangeHappened::Merged,
            w::ChangeHappened::Closed => p::ChangeHappened::Closed,
            w::ChangeHappened::Reopened => p::ChangeHappened::Reopened,
            w::ChangeHappened::Unknown => p::ChangeHappened::Unknown,
        })
    }

    pub fn change_review(v: w::ChangeReview) -> p::Got<p::ChangeReview> {
        let mut out =
            p::ChangeReview::new(decimal(&v.id)?, p::At::new(v.at), v.body, web_link(v.link)?);
        out.by = v.by.map(account).transpose()?;
        Ok(out)
    }

    pub fn change_state(v: w::ChangeState) -> p::Got<p::ChangeState> {
        Ok(match v {
            w::ChangeState::Open => p::ChangeState::Open,
            w::ChangeState::Merged(r) => p::ChangeState::Merged {
                at: p::At::new(r.at),
                by: r.by.map(account).transpose()?,
                commit: r
                    .commit
                    .map(|x| -> p::Got<_> { p::CommitId::new(x).map_err(|_| MALFORMED) })
                    .transpose()?,
            },
            w::ChangeState::Closed(r) => p::ChangeState::Closed {
                at: p::At::new(r.at),
            },
        })
    }

    pub fn change_states(v: w::ChangeStates) -> p::Got<p::ChangeStates> {
        Ok(match v {
            w::ChangeStates::Open => p::ChangeStates::Open,
            w::ChangeStates::Merged => p::ChangeStates::Merged,
            w::ChangeStates::Closed => p::ChangeStates::Closed,
            w::ChangeStates::All => p::ChangeStates::All,
        })
    }

    pub fn changed_file(v: w::ChangedFile) -> p::Got<p::ChangedFile> {
        let mut out = p::ChangedFile::new(p::RepoPath::new(v.path).map_err(|_| MALFORMED)?);
        out.added = v.added;
        out.deleted = v.deleted;
        Ok(out)
    }

    pub fn check(v: w::Check) -> p::Got<p::Check> {
        Ok(p::Check::new(v.name, check_status(v.status)?))
    }

    pub fn check_status(v: w::CheckStatus) -> p::Got<p::CheckStatus> {
        Ok(match v {
            w::CheckStatus::Queued => p::CheckStatus::Queued,
            w::CheckStatus::Running => p::CheckStatus::Running,
            w::CheckStatus::Done(a) => p::CheckStatus::Done(conclusion(a)?),
        })
    }

    pub fn checks(v: w::Checks) -> p::Got<p::Checks> {
        let mut out = p::Checks::default();
        out.runs = v.runs.into_iter().map(check).collect::<p::Got<Vec<_>>>()?;
        out.overall = overall(v.overall)?;
        // What the runs add up to is the ports' own sum, never another.
        if out.overall != p::Overall::of(&out.runs) {
            return Err(p::Outcome::Unread(p::Unread::Inconsistent));
        }
        Ok(out)
    }

    pub fn choice(v: w::Choice) -> p::Got<p::Choice> {
        Ok(match v {
            w::Choice::Lean => p::Choice::Lean,
            w::Choice::Classic => p::Choice::Classic,
            w::Choice::Unknown => p::Choice::Unknown,
        })
    }

    pub fn cite(v: w::Cite) -> p::Got<p::Cite> {
        Ok(match v {
            w::Cite::Ticket(a) => p::Cite::Ticket(ref_ticket_key(a)?),
            w::Cite::Blueprint(a) => p::Cite::Blueprint(ref_blueprint_no(a)?),
            w::Cite::Change(a) => p::Cite::Change(ref_change_no(a)?),
            w::Cite::Account(a) => p::Cite::Account(p::Login::new(a)),
            w::Cite::Marker(a) => p::Cite::Marker(marker(a)?),
            w::Cite::Mark(a) => p::Cite::Mark(mark(a)?),
        })
    }

    pub fn close_reason(v: w::CloseReason) -> p::Got<p::CloseReason> {
        Ok(match v {
            w::CloseReason::Done => p::CloseReason::Done,
            w::CloseReason::NotPlanned => p::CloseReason::NotPlanned,
            w::CloseReason::Duplicate(a) => p::CloseReason::Duplicate(ticket_key(a)?),
        })
    }

    pub fn closed_ticket(v: w::ClosedTicket) -> p::Got<p::ClosedTicket> {
        let mut out = p::ClosedTicket::new(ticket_digest(v.digest)?, p::At::new(v.closed));
        out.closer = v.closer.map(closer).transpose()?;
        out.part_count = v.part_count;
        out.merged = v
            .merged
            .into_iter()
            .map(change_digest)
            .collect::<p::Got<Vec<_>>>()?;
        Ok(out)
    }

    pub fn closer(v: w::Closer) -> p::Got<p::Closer> {
        Ok(match v {
            w::Closer::Change(r) => p::Closer::Change {
                no: p::ChangeNo::from(nonzero(&r.no)?),
                merged: r.merged,
            },
            w::Closer::Commit(a) => p::Closer::Commit(p::CommitId::new(a).map_err(|_| MALFORMED)?),
            w::Closer::Account(a) => p::Closer::Account(account(a)?),
            w::Closer::ChangeElsewhere(r) => p::Closer::change_elsewhere(
                p::ProjectName::new(r.project),
                p::ItemName::new(r.item),
                web_link(r.link)?,
            ),
            w::Closer::Unknown => p::Closer::Unknown,
        })
    }

    pub fn comment(v: w::Comment) -> p::Got<p::Comment> {
        let mut out = p::Comment::new(
            p::CommentId::new(v.id),
            p::At::new(v.created),
            p::Revision::new(v.revision),
            web_link(v.link)?,
        );
        out.author = v.author.map(account).transpose()?;
        out.editor = v.editor.map(account).transpose()?;
        out.edited = v.edited.map(p::At::new);
        out.body = v.body;
        out.markers = v
            .markers
            .into_iter()
            .map(marker)
            .collect::<p::Got<Vec<_>>>()?;
        out.raw = v.raw;
        Ok(out)
    }

    pub fn conclusion(v: w::Conclusion) -> p::Got<p::Conclusion> {
        Ok(match v {
            w::Conclusion::Passed => p::Conclusion::Passed,
            w::Conclusion::Failed => p::Conclusion::Failed,
            w::Conclusion::Cancelled => p::Conclusion::Cancelled,
            w::Conclusion::Skipped => p::Conclusion::Skipped,
            w::Conclusion::Unknown => p::Conclusion::Unknown,
        })
    }

    pub fn depth(v: w::Depth) -> p::Got<p::Depth> {
        Ok(match v {
            w::Depth::Cut(r) => p::Depth::Cut { notes: r.notes },
            w::Depth::Last(r) => p::Depth::Last {
                notes: NonZeroU32::new(r.notes).ok_or(MALFORMED)?,
            },
            w::Depth::All => p::Depth::All,
        })
    }

    pub fn edit(v: w::Edit) -> p::Got<p::Edit> {
        let mut out = p::Edit::new(p::At::new(v.at));
        out.by = v.by.map(account).transpose()?;
        out.after = v.after;
        out.markers = v
            .markers
            .into_iter()
            .map(marker)
            .collect::<p::Got<Vec<_>>>()?;
        Ok(out)
    }

    pub fn facts(v: w::Facts) -> p::Got<p::Facts> {
        let mut out = p::Facts::new(
            p::ProjectName::new(v.name),
            p::Branch::new(v.default_branch).map_err(|_| MALFORMED)?,
        );
        out.id = v.id.map(p::ProjectId::new);
        out.public = v.public;
        out.tracker_on = v.tracker_on;
        out.archived = v.archived;
        Ok(out)
    }

    pub fn filed(v: w::Filed) -> p::Got<p::Filed> {
        let mut out = p::Filed::new(ticket_key(v.key)?, web_link(v.link)?);
        out.title = v.title;
        out.first_line = v.first_line;
        Ok(out)
    }

    pub fn filter(v: w::Filter) -> p::Got<p::Filter> {
        Ok(p::Filter {
            open: v.open,
            carrying: v
                .carrying
                .into_iter()
                .map(mark)
                .collect::<p::Got<Vec<_>>>()?,
            carrying_any: v
                .carrying_any
                .into_iter()
                .map(mark)
                .collect::<p::Got<Vec<_>>>()?,
            kind: v.kind.map(kind).transpose()?,
            target: v.target.map(p::TargetId::new),
            blocker: v.blocker.map(ticket_key).transpose()?,
            part: v.part.map(ticket_key).transpose()?,
            mention: v.mention.map(ticket_key).transpose()?,
        })
    }

    pub fn finish_marker(v: w::FinishMarker) -> p::Got<p::FinishMarker> {
        let mut out = p::FinishMarker::new(
            p::BlueprintNo::from(nonzero(&v.blueprint)?),
            finish_result(v.result)?,
        );
        out.by_poll = v.by_poll;
        Ok(out)
    }

    pub fn finish_result(v: w::FinishResult) -> p::Got<p::FinishResult> {
        Ok(match v {
            w::FinishResult::Opened => p::FinishResult::Opened,
            w::FinishResult::Refused => p::FinishResult::Refused,
            w::FinishResult::Stopped => p::FinishResult::Stopped,
        })
    }

    pub fn happened(v: w::Happened) -> p::Got<p::Happened> {
        Ok(match v {
            w::Happened::Marked(a) => p::Happened::Marked(mark(a)?),
            w::Happened::Unmarked(a) => p::Happened::Unmarked(mark(a)?),
            w::Happened::Kind(a) => p::Happened::Kind(a.map(kind).transpose()?),
            w::Happened::Priority(a) => p::Happened::Priority(priority(a)?),
            w::Happened::BlockerAdded(a) => p::Happened::BlockerAdded(ref_item(a)?),
            w::Happened::BlockerRemoved(a) => p::Happened::BlockerRemoved(ref_item(a)?),
            w::Happened::Assigned(a) => p::Happened::Assigned(account(a)?),
            w::Happened::Unassigned(a) => p::Happened::Unassigned(account(a)?),
            w::Happened::Targeted(a) => p::Happened::Targeted(a.map(p::TargetId::new)),
            w::Happened::Retitled(r) => p::Happened::Retitled {
                from: r.from,
                to: r.to,
            },
            w::Happened::Closed(r) => p::Happened::Closed {
                reason: close_reason(r.reason)?,
                closer: r.closer.map(closer).transpose()?,
            },
            w::Happened::Reopened => p::Happened::Reopened,
            w::Happened::Unknown => p::Happened::Unknown,
        })
    }

    pub fn happened_kind(v: w::HappenedKind) -> p::Got<p::HappenedKind> {
        Ok(match v {
            w::HappenedKind::Marked => p::HappenedKind::Marked,
            w::HappenedKind::Unmarked => p::HappenedKind::Unmarked,
            w::HappenedKind::Kind => p::HappenedKind::Kind,
            w::HappenedKind::Priority => p::HappenedKind::Priority,
            w::HappenedKind::BlockerAdded => p::HappenedKind::BlockerAdded,
            w::HappenedKind::BlockerRemoved => p::HappenedKind::BlockerRemoved,
            w::HappenedKind::Assigned => p::HappenedKind::Assigned,
            w::HappenedKind::Unassigned => p::HappenedKind::Unassigned,
            w::HappenedKind::Targeted => p::HappenedKind::Targeted,
            w::HappenedKind::Retitled => p::HappenedKind::Retitled,
            w::HappenedKind::Closed => p::HappenedKind::Closed,
            w::HappenedKind::Reopened => p::HappenedKind::Reopened,
            w::HappenedKind::Unknown => p::HappenedKind::Unknown,
        })
    }

    pub fn item(v: w::Item) -> p::Got<p::Item> {
        Ok(match v {
            w::Item::Ticket(a) => p::Item::Ticket(ticket_key(a)?),
            w::Item::Change(a) => p::Item::Change(p::ChangeNo::from(nonzero(&a)?)),
        })
    }

    pub fn kind(v: w::Kind) -> p::Got<p::Kind> {
        Ok(match v {
            w::Kind::Feature => p::Kind::Feature,
            w::Kind::Bug => p::Kind::Bug,
            w::Kind::Task => p::Kind::Task,
            w::Kind::Epic => p::Kind::Epic,
            w::Kind::Other(a) => p::Kind::Other(p::MarkName::new(a).map_err(|_| MALFORMED)?),
            w::Kind::Unknown => p::Kind::Unknown,
        })
    }

    pub fn last_attempt_marker(v: w::LastAttemptMarker) -> p::Got<p::LastAttemptMarker> {
        let mut out = p::LastAttemptMarker::new(p::Sha256::new(v.base).map_err(|_| MALFORMED)?);
        out.note = v.note;
        Ok(out)
    }

    pub fn mark(v: w::Mark) -> p::Got<p::Mark> {
        Ok(match v {
            w::Mark::Act(a) => p::Mark::Act(act(a)?),
            w::Mark::State(a) => p::Mark::State(state(a)?),
            w::Mark::Choice(a) => p::Mark::Choice(choice(a)?),
            w::Mark::Epic => p::Mark::Epic,
            w::Mark::Project(a) => p::Mark::Project(p::MarkName::new(a).map_err(|_| MALFORMED)?),
            w::Mark::Unknown => p::Mark::Unknown,
        })
    }

    pub fn mark_held(v: w::MarkHeld) -> p::Got<p::MarkHeld> {
        let mut out = p::MarkHeld::new(mark(v.mark)?, p::MarkId::new(v.id));
        out.created = v.created.map(p::At::new);
        Ok(out)
    }

    pub fn marker(v: w::Marker) -> p::Got<p::Marker> {
        Ok(match v {
            w::Marker::Question(r) => p::Marker::Question {
                kind: question_kind(r.kind)?,
                blueprint: p::BlueprintNo::from(nonzero(&r.blueprint)?),
                turn: NonZeroU32::new(r.turn).ok_or(MALFORMED)?,
            },
            w::Marker::Blocked(r) => p::Marker::Blocked {
                by: r
                    .by
                    .into_iter()
                    .map(ref_ticket_key)
                    .collect::<p::Got<Vec<_>>>()?,
            },
            w::Marker::HoldCleared => p::Marker::HoldCleared,
            w::Marker::Park(a) => p::Marker::Park(park_marker(a)?),
            w::Marker::Finish(a) => p::Marker::Finish(finish_marker(a)?),
            w::Marker::LastAttempt(a) => p::Marker::LastAttempt(last_attempt_marker(a)?),
            w::Marker::Millwright(a) => p::Marker::Millwright(millwright_marker(a)?),
            w::Marker::TicketOf(a) => p::Marker::TicketOf(ref_ticket_key(a)?),
            w::Marker::Link(r) => p::Marker::Link {
                blueprint: p::BlueprintNo::from(nonzero(&r.blueprint)?),
                remove: r.remove,
            },
            w::Marker::Declined(r) => p::Marker::Declined {
                question: p::CommentId::new(r.question),
            },
            w::Marker::Project(r) => p::Marker::Project {
                name: p::MarkName::new(r.name).map_err(|_| MALFORMED)?,
                key: r
                    .key
                    .map(|x| -> p::Got<_> { p::MarkerKey::new(x).map_err(|_| MALFORMED) })
                    .transpose()?,
                fields: r.fields.into_iter().collect(),
            },
            w::Marker::Unreadable(r) => p::Marker::Unreadable {
                kind: marker_kind(r.kind)?,
            },
            w::Marker::Bare(r) => p::Marker::Bare {
                kind: marker_kind(r.kind)?,
                read: r
                    .read
                    .map(|x| -> p::Got<_> { Ok(Box::new(marker_inner(x)?)) })
                    .transpose()?,
            },
            w::Marker::Unknown => p::Marker::Unknown,
        })
    }

    pub fn marker_inner(v: w::MarkerInner) -> p::Got<p::Marker> {
        Ok(match v {
            w::MarkerInner::Question(r) => p::Marker::Question {
                kind: question_kind(r.kind)?,
                blueprint: p::BlueprintNo::from(nonzero(&r.blueprint)?),
                turn: NonZeroU32::new(r.turn).ok_or(MALFORMED)?,
            },
            w::MarkerInner::Blocked(r) => p::Marker::Blocked {
                by: r
                    .by
                    .into_iter()
                    .map(ref_ticket_key)
                    .collect::<p::Got<Vec<_>>>()?,
            },
            w::MarkerInner::HoldCleared => p::Marker::HoldCleared,
            w::MarkerInner::Park(a) => p::Marker::Park(park_marker(a)?),
            w::MarkerInner::Finish(a) => p::Marker::Finish(finish_marker(a)?),
            w::MarkerInner::LastAttempt(a) => p::Marker::LastAttempt(last_attempt_marker(a)?),
            w::MarkerInner::Millwright(a) => p::Marker::Millwright(millwright_marker(a)?),
            w::MarkerInner::TicketOf(a) => p::Marker::TicketOf(ref_ticket_key(a)?),
            w::MarkerInner::Link(r) => p::Marker::Link {
                blueprint: p::BlueprintNo::from(nonzero(&r.blueprint)?),
                remove: r.remove,
            },
            w::MarkerInner::Declined(r) => p::Marker::Declined {
                question: p::CommentId::new(r.question),
            },
            w::MarkerInner::Project(r) => p::Marker::Project {
                name: p::MarkName::new(r.name).map_err(|_| MALFORMED)?,
                key: r
                    .key
                    .map(|x| -> p::Got<_> { p::MarkerKey::new(x).map_err(|_| MALFORMED) })
                    .transpose()?,
                fields: r.fields.into_iter().collect(),
            },
            w::MarkerInner::Unreadable(r) => p::Marker::Unreadable {
                kind: marker_kind(r.kind)?,
            },
            w::MarkerInner::Unknown => p::Marker::Unknown,
        })
    }

    pub fn marker_kind(v: w::MarkerKind) -> p::Got<p::MarkerKind> {
        Ok(match v {
            w::MarkerKind::Question => p::MarkerKind::Question,
            w::MarkerKind::Blocked => p::MarkerKind::Blocked,
            w::MarkerKind::HoldCleared => p::MarkerKind::HoldCleared,
            w::MarkerKind::Park => p::MarkerKind::Park,
            w::MarkerKind::Finish => p::MarkerKind::Finish,
            w::MarkerKind::LastAttempt => p::MarkerKind::LastAttempt,
            w::MarkerKind::Millwright => p::MarkerKind::Millwright,
            w::MarkerKind::TicketOf => p::MarkerKind::TicketOf,
            w::MarkerKind::Link => p::MarkerKind::Link,
            w::MarkerKind::Declined => p::MarkerKind::Declined,
            w::MarkerKind::Project(a) => {
                p::MarkerKind::Project(p::MarkName::new(a).map_err(|_| MALFORMED)?)
            }
            w::MarkerKind::Unknown => p::MarkerKind::Unknown,
        })
    }

    pub fn mergeable(v: w::Mergeable) -> p::Got<p::Mergeable> {
        Ok(match v {
            w::Mergeable::Yes => p::Mergeable::Yes,
            w::Mergeable::No(a) => p::Mergeable::No(not_mergeable(a)?),
            w::Mergeable::Unknown => p::Mergeable::Unknown,
        })
    }

    pub fn millwright_action(v: w::MillwrightAction) -> p::Got<p::MillwrightAction> {
        Ok(match v {
            w::MillwrightAction::Retry => p::MillwrightAction::Retry,
            w::MillwrightAction::Change => p::MillwrightAction::Change,
            w::MillwrightAction::Answer => p::MillwrightAction::Answer,
            w::MillwrightAction::Finish => p::MillwrightAction::Finish,
            w::MillwrightAction::Person => p::MillwrightAction::Person,
            w::MillwrightAction::Ask => p::MillwrightAction::Ask,
        })
    }

    pub fn millwright_marker(v: w::MillwrightMarker) -> p::Got<p::MillwrightMarker> {
        Ok(p::MillwrightMarker::new(
            p::BlueprintNo::from(nonzero(&v.blueprint)?),
            millwright_action(v.action)?,
        ))
    }

    pub fn not_mergeable(v: w::NotMergeable) -> p::Got<p::NotMergeable> {
        Ok(match v {
            w::NotMergeable::Conflict => p::NotMergeable::Conflict,
            w::NotMergeable::Behind => p::NotMergeable::Behind,
            w::NotMergeable::ChecksFailing => p::NotMergeable::ChecksFailing,
            w::NotMergeable::ReviewWanted => p::NotMergeable::ReviewWanted,
            w::NotMergeable::Draft => p::NotMergeable::Draft,
            w::NotMergeable::Blocked => p::NotMergeable::Blocked,
            w::NotMergeable::Unknown => p::NotMergeable::Unknown,
        })
    }

    pub fn overall(v: w::Overall) -> p::Got<p::Overall> {
        Ok(match v {
            w::Overall::Pass => p::Overall::Pass,
            w::Overall::Fail => p::Overall::Fail,
            w::Overall::Pending => p::Overall::Pending,
            w::Overall::None => p::Overall::None,
            w::Overall::Unknown => p::Overall::Unknown,
        })
    }

    pub fn park_marker(v: w::ParkMarker) -> p::Got<p::ParkMarker> {
        let mut out = p::ParkMarker::new(
            p::BlueprintNo::from(nonzero(&v.blueprint)?),
            p::Sha256::new(v.sig).map_err(|_| MALFORMED)?,
        );
        out.step = p::MarkerWord::new(v.step).map_err(|_| MALFORMED)?;
        out.kind = p::MarkerWord::new(v.kind).map_err(|_| MALFORMED)?;
        out.provider = v.provider;
        Ok(out)
    }

    pub fn part(v: w::Part) -> p::Got<p::Part> {
        let mut out = p::Part::new(ref_ticket_key(v.key)?, v.open);
        out.title = v.title;
        out.link = v.link.map(web_link).transpose()?;
        Ok(out)
    }

    /// One name an answer holds: the item it names, where it stands. The
    /// batch's own rule, that each name stands inside the text and after
    /// the last, is the reader's to keep (`cross::kept_names`).
    pub fn named(v: w::Named) -> p::Got<p::Named> {
        Ok(p::Named::new(
            p::ProjectName::new(v.project),
            v.here,
            item(v.item)?,
            web_link(v.link)?,
            v.at,
            v.len,
        ))
    }

    pub fn site_page(v: w::SitePage) -> p::Got<p::SitePage> {
        Ok(match v {
            w::SitePage::Project => p::SitePage::Project,
            w::SitePage::Tickets(f) => p::SitePage::Tickets(filter(f)?),
            w::SitePage::Unknown => p::SitePage::Unknown,
        })
    }

    pub fn priority(v: w::Priority) -> p::Got<p::Priority> {
        Ok(match v {
            w::Priority::Urgent => p::Priority::Urgent,
            w::Priority::Normal => p::Priority::Normal,
        })
    }

    pub fn question_kind(v: w::QuestionKind) -> p::Got<p::QuestionKind> {
        Ok(match v {
            w::QuestionKind::Park => p::QuestionKind::Park,
            w::QuestionKind::Plan => p::QuestionKind::Plan,
            w::QuestionKind::Unknown => p::QuestionKind::Unknown,
        })
    }

    pub fn ref_blueprint_no(v: w::RefBlueprintNo) -> p::Got<p::Ref<p::BlueprintNo>> {
        Ok(match v {
            w::RefBlueprintNo::Here(a) => p::Ref::Here(p::BlueprintNo::from(nonzero(&a)?)),
            w::RefBlueprintNo::Elsewhere(r) => p::Ref::Elsewhere {
                project: p::ProjectName::new(r.project),
                item: p::ItemName::new(r.item),
            },
        })
    }

    pub fn ref_change_no(v: w::RefChangeNo) -> p::Got<p::Ref<p::ChangeNo>> {
        Ok(match v {
            w::RefChangeNo::Here(a) => p::Ref::Here(p::ChangeNo::from(nonzero(&a)?)),
            w::RefChangeNo::Elsewhere(r) => p::Ref::Elsewhere {
                project: p::ProjectName::new(r.project),
                item: p::ItemName::new(r.item),
            },
        })
    }

    pub fn ref_item(v: w::RefItem) -> p::Got<p::Ref<p::Item>> {
        Ok(match v {
            w::RefItem::Here(a) => p::Ref::Here(item(a)?),
            w::RefItem::Elsewhere(r) => p::Ref::Elsewhere {
                project: p::ProjectName::new(r.project),
                item: p::ItemName::new(r.item),
            },
        })
    }

    pub fn ref_ticket_key(v: w::RefTicketKey) -> p::Got<p::Ref<p::TicketKey>> {
        Ok(match v {
            w::RefTicketKey::Here(a) => p::Ref::Here(ticket_key(a)?),
            w::RefTicketKey::Elsewhere(r) => p::Ref::Elsewhere {
                project: p::ProjectName::new(r.project),
                item: p::ItemName::new(r.item),
            },
        })
    }

    pub fn relation(v: w::Relation) -> p::Got<p::Relation> {
        Ok(match v {
            w::Relation::Owner => p::Relation::Owner,
            w::Relation::Member => p::Relation::Member,
            w::Relation::Collaborator => p::Relation::Collaborator,
            w::Relation::Outside => p::Relation::Outside,
            w::Relation::Unknown => p::Relation::Unknown,
        })
    }

    pub fn release(v: w::Release) -> p::Got<p::Release> {
        let mut out = p::Release::new(
            p::ReleaseId::new(v.id),
            p::TagName::new(v.tag).map_err(|_| MALFORMED)?,
            web_link(v.link)?,
        );
        out.title = v.title;
        out.draft = v.draft;
        out.prerelease = v.prerelease;
        out.published = v.published.map(p::At::new);
        out.notes = v.notes;
        out.files = v
            .files
            .into_iter()
            .map(release_file)
            .collect::<p::Got<Vec<_>>>()?;
        Ok(out)
    }

    pub fn release_file(v: w::ReleaseFile) -> p::Got<p::ReleaseFile> {
        Ok(p::ReleaseFile::new(
            p::FileName::new(v.name).map_err(|_| MALFORMED)?,
            decimal(&v.size)?,
        ))
    }

    pub fn rev(v: w::Rev) -> p::Got<p::Rev> {
        Ok(match v {
            w::Rev::Commit(a) => p::Rev::Commit(p::CommitId::new(a).map_err(|_| MALFORMED)?),
            w::Rev::Branch(a) => p::Rev::Branch(p::Branch::new(a).map_err(|_| MALFORMED)?),
            w::Rev::Tag(a) => p::Rev::Tag(p::TagName::new(a).map_err(|_| MALFORMED)?),
        })
    }

    pub fn review(v: w::Review) -> p::Got<p::Review> {
        let mut out = p::Review::new(verdict(v.verdict)?, p::At::new(v.at));
        out.by = v.by.map(account).transpose()?;
        out.notes = v
            .notes
            .into_iter()
            .map(review_note)
            .collect::<p::Got<Vec<_>>>()?;
        Ok(out)
    }

    pub fn review_comment(v: w::ReviewComment) -> p::Got<p::ReviewComment> {
        let mut out =
            p::ReviewComment::new(decimal(&v.id)?, p::At::new(v.at), v.body, web_link(v.link)?);
        out.by = v.by.map(account).transpose()?;
        out.edited = v.edited.map(p::At::new);
        out.path = v
            .path
            .map(|x| -> p::Got<_> { p::RepoPath::new(x).map_err(|_| MALFORMED) })
            .transpose()?;
        out.line = v.line;
        Ok(out)
    }

    pub fn review_note(v: w::ReviewNote) -> p::Got<p::ReviewNote> {
        let mut out = p::ReviewNote::default();
        out.by = v.by.map(account).transpose()?;
        out.path = v
            .path
            .map(|x| -> p::Got<_> { p::RepoPath::new(x).map_err(|_| MALFORMED) })
            .transpose()?;
        out.body = v.body;
        Ok(out)
    }

    pub fn size(v: w::Size) -> p::Got<p::Size> {
        let mut out = p::Size::default();
        out.files = v.files;
        out.added = v.added;
        out.deleted = v.deleted;
        Ok(out)
    }

    pub fn state(v: w::State) -> p::Got<p::State> {
        Ok(match v {
            w::State::Running => p::State::Running,
            w::State::Planning => p::State::Planning,
            w::State::Refreshing => p::State::Refreshing,
            w::State::AwaitingMerge => p::State::AwaitingMerge,
            w::State::Shipped => p::State::Shipped,
            w::State::Question => p::State::Question,
            w::State::NeedsPerson => p::State::NeedsPerson,
            w::State::Replaced => p::State::Replaced,
            w::State::Refined => p::State::Refined,
            w::State::Escalated => p::State::Escalated,
            w::State::Proposal => p::State::Proposal,
            w::State::Unknown => p::State::Unknown,
        })
    }

    pub fn tag(v: w::Tag) -> p::Got<p::Tag> {
        let mut out = p::Tag::new(
            p::TagName::new(v.name).map_err(|_| MALFORMED)?,
            p::CommitId::new(v.commit).map_err(|_| MALFORMED)?,
        );
        out.at = v.at.map(p::At::new);
        out.annotated = v.annotated;
        Ok(out)
    }

    pub fn target(v: w::Target) -> p::Got<p::Target> {
        let mut out = p::Target::new(p::TargetId::new(v.id), v.title, p::At::new(v.created));
        out.due = v.due.map(p::At::new);
        out.open = v.open;
        out.open_count = v.open_count;
        out.closed_count = v.closed_count;
        Ok(out)
    }

    pub fn target_name(v: w::TargetName) -> p::Got<p::TargetName> {
        let mut out = p::TargetName::new(p::TargetId::new(v.id), v.title);
        out.open = v.open;
        out.due = v.due.map(p::At::new);
        Ok(out)
    }

    pub fn ticket(v: w::Ticket) -> p::Got<p::Ticket> {
        let mut out = p::Ticket::new(ticket_digest(v.digest)?);
        out.text = v.text;
        out.raw = v.raw;
        out.closed = v.closed.map(p::At::new);
        out.closer = v.closer.map(closer).transpose()?;
        out.parts = v.parts.into_iter().map(part).collect::<p::Got<Vec<_>>>()?;
        out.blockers = v
            .blockers
            .into_iter()
            .map(blocker)
            .collect::<p::Got<Vec<_>>>()?;
        out.assignees = list(v.assignees, account)?;
        out.markers = v
            .markers
            .into_iter()
            .map(marker)
            .collect::<p::Got<Vec<_>>>()?;
        out.mentioned_by = v
            .mentioned_by
            .into_iter()
            .map(ref_change_no)
            .collect::<p::Got<Vec<_>>>()?;
        out.history = took_ticket_event(v.history)?;
        Ok(out)
    }

    pub fn ticket_change(v: w::TicketChange) -> p::Got<p::TicketChange> {
        let mut out = p::TicketChange::new(ticket_digest(v.digest)?);
        out.text = v.text;
        out.closed = v.closed.map(p::At::new);
        out.parts = v.parts.into_iter().map(part).collect::<p::Got<Vec<_>>>()?;
        Ok(out)
    }

    pub fn ticket_delta(v: w::TicketDelta) -> p::Got<p::TicketDelta> {
        let mut out = p::TicketDelta::new(p::Cursor::new(v.next));
        out.tickets = v
            .tickets
            .into_iter()
            .map(ticket_change)
            .collect::<p::Got<Vec<_>>>()?;
        out.notes = v
            .notes
            .into_iter()
            .map(|x| -> p::Got<_> {
                Ok({
                    let (x0, x1) = x;
                    (ticket_key(x0)?, comment(x1)?)
                })
            })
            .collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }

    pub fn ticket_digest(v: w::TicketDigest) -> p::Got<p::TicketDigest> {
        let mut out = p::TicketDigest::new(
            ticket_key(v.key)?,
            ticket_state(v.state)?,
            p::At::new(v.created),
            p::At::new(v.updated),
            p::Revision::new(v.revision),
            web_link(v.link)?,
        );
        out.title = v.title;
        out.kind = v.kind.map(kind).transpose()?;
        out.priority = priority(v.priority)?;
        out.marks = v.marks.into_iter().map(mark).collect::<p::Got<Vec<_>>>()?;
        out.labels = v.labels;
        out.marks_held = v
            .marks_held
            .into_iter()
            .map(mark_held)
            .collect::<p::Got<Vec<_>>>()?;
        out.target = v.target.map(target_name).transpose()?;
        out.author = v.author.map(account).transpose()?;
        out.author_relation = v.author_relation.map(relation).transpose()?;
        out.parent = v.parent.map(ref_ticket_key).transpose()?;
        // A stable id that breaks the rule, or a url that is no web link,
        // is an answer that cannot be read.
        out.stable_id = v
            .stable_id
            .as_deref()
            .map(|s| p::StableId::new(s).map_err(|_| MALFORMED))
            .transpose()?;
        out.url = v
            .url
            .as_deref()
            .map(p::WebLink::new)
            .transpose()
            .map_err(|_| MALFORMED)?;
        out.parent_stable_id = v
            .parent_stable_id
            .as_deref()
            .map(|s| p::StableId::new(s).map_err(|_| MALFORMED))
            .transpose()?;
        Ok(out)
    }

    pub fn ticket_event(v: w::TicketEvent) -> p::Got<p::TicketEvent> {
        let mut out = p::TicketEvent::new(happened(v.what)?);
        out.by = v.by.map(account).transpose()?;
        out.at = v.at.map(p::At::new);
        out.mark_id = v.mark_id.map(p::MarkId::new);
        out.event_id = v.event_id.map(p::EventId::new);
        Ok(out)
    }

    pub fn ticket_key(v: w::TicketKey) -> p::Got<p::TicketKey> {
        Ok(match v {
            w::TicketKey::Number(a) => p::TicketKey::Number(nonzero(&a)?),
            w::TicketKey::Key(a) => p::TicketKey::Key(p::KeyText::new(a).map_err(|_| MALFORMED)?),
        })
    }

    pub fn ticket_state(v: w::TicketState) -> p::Got<p::TicketState> {
        Ok(match v {
            w::TicketState::Open => p::TicketState::Open,
            w::TicketState::Closed(a) => p::TicketState::Closed(close_reason(a)?),
        })
    }

    pub fn took_change_event(v: w::TookChangeEvent) -> p::Got<p::Took<p::ChangeEvent>> {
        let mut out = p::Took::<p::ChangeEvent>::default();
        out.items = v
            .items
            .into_iter()
            .map(change_event)
            .collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }

    pub fn took_comment(v: w::TookComment) -> p::Got<p::Took<p::Comment>> {
        let mut out = p::Took::<p::Comment>::default();
        out.items = v
            .items
            .into_iter()
            .map(comment)
            .collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }

    pub fn took_release(v: w::TookRelease) -> p::Got<p::Took<p::Release>> {
        let mut out = p::Took::<p::Release>::default();
        out.items = v
            .items
            .into_iter()
            .map(release)
            .collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }

    pub fn took_tag(v: w::TookTag) -> p::Got<p::Took<p::Tag>> {
        let mut out = p::Took::<p::Tag>::default();
        out.items = v.items.into_iter().map(tag).collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }

    pub fn took_ticket_digest(v: w::TookTicketDigest) -> p::Got<p::Took<p::TicketDigest>> {
        let mut out = p::Took::<p::TicketDigest>::default();
        out.items = v
            .items
            .into_iter()
            .map(ticket_digest)
            .collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }

    pub fn took_ticket_event(v: w::TookTicketEvent) -> p::Got<p::Took<p::TicketEvent>> {
        let mut out = p::Took::<p::TicketEvent>::default();
        out.items = v
            .items
            .into_iter()
            .map(ticket_event)
            .collect::<p::Got<Vec<_>>>()?;
        out.more = v.more;
        Ok(out)
    }

    pub fn verdict(v: w::Verdict) -> p::Got<p::Verdict> {
        Ok(match v {
            w::Verdict::Approved => p::Verdict::Approved,
            w::Verdict::ChangesAsked => p::Verdict::ChangesAsked,
            w::Verdict::Commented => p::Verdict::Commented,
            w::Verdict::Unknown => p::Verdict::Unknown,
        })
    }

    pub fn window(v: w::Window) -> p::Got<p::Window> {
        Ok(match v {
            w::Window::Whole(a) => p::Window::Whole(p::Bound::new(a).ok_or(MALFORMED)?),
            w::Window::Last(a) => p::Window::Last(NonZeroU32::new(a).ok_or(MALFORMED)?),
        })
    }

    pub fn with_closer(v: w::WithCloser) -> p::Got<p::WithCloser> {
        let mut out = p::WithCloser::new(ticket_digest(v.digest)?);
        out.closer = v.closer.map(closer).transpose()?;
        out.merged = v
            .merged
            .into_iter()
            .map(change_digest)
            .collect::<p::Got<Vec<_>>>()?;
        Ok(out)
    }

    pub fn within(v: w::Within) -> p::Got<p::Within> {
        Ok(match v {
            w::Within::Titles => p::Within::Titles,
            w::Within::Everything => p::Within::Everything,
        })
    }
}

/// The world's names, read and kept: a name that does not read, as much
/// as one past the batch's rule, is the whole answer's fault, given as
/// the `Err` the port says a failed reading is.
pub fn kept_names(
    names: Vec<crate::bindings::tehas::adapter::outcome::Named>,
    text: &str,
) -> tehas_ports::Got<Vec<tehas_ports::Named>> {
    names
        .into_iter()
        .map(from::named)
        .collect::<tehas_ports::Got<Vec<_>>>()
        .and_then(|names| crate::kept(names, text))
}

#[cfg(test)]
mod tests {
    use super::{from, to};
    use crate::bindings::tehas::adapter::outcome as w;
    use tehas_ports as p;

    /// Each case of a port type crosses to the world's and back as itself.
    #[test]
    fn every_case_crosses_both_ways_as_itself() {
        let scopes = [
            p::Scope::Full,
            p::Scope::Cycle,
            p::Scope::CycleMerge,
            p::Scope::Session,
            p::Scope::Read,
            p::Scope::Files,
            p::Scope::Agent,
            p::Scope::Unknown,
        ];
        for s in scopes {
            assert_eq!(from::scope(to::scope(s)), s);
        }
        let key = || p::PersonKey::new("k1");
        let mut actors: Vec<p::Actor> = scopes.iter().map(|s| p::Actor::Ours(*s)).collect();
        actors.extend([
            p::Actor::Person(key()),
            p::Actor::Operator,
            p::Actor::Deploy(key()),
            p::Actor::Given(key()),
            p::Actor::Anonymous,
        ]);
        for a in actors {
            assert_eq!(from::actor(to::actor(&a)), a);
        }
        for r in [p::Realm::CodeHost, p::Realm::Issues, p::Realm::Tickets] {
            assert_eq!(from::realm(to::realm(r)), r);
        }
        for k in [
            p::AccountKind::Bot,
            p::AccountKind::Person,
            p::AccountKind::Unknown,
        ] {
            let mut a = p::Account::new(p::Realm::Issues, p::Login::new("a"), k);
            assert_eq!(from::account(to::account(&a)), Ok(a.clone()));
            a.id = Some(p::AccountId::new("1"));
            assert_eq!(from::account(to::account(&a)), Ok(a));
        }
        // Ours goes out as the bot it is, and reads back as ours only
        // where the read knows the bot id.
        let mut ours = p::Account::new(p::Realm::Issues, p::Login::new("a"), p::AccountKind::Ours);
        ours.id = Some(p::AccountId::new("1"));
        assert_eq!(to::account(&ours).kind, w::AccountKind::Bot);
        let mut bot = ours.clone();
        bot.kind = p::AccountKind::Bot;
        assert_eq!(from::account(to::account(&ours)), Ok(bot));
        let _bot = from::bot(std::num::NonZeroU64::new(1));
        assert_eq!(from::account(to::account(&ours)), Ok(ours));
        for s in [
            p::Standing::None,
            p::Standing::Read,
            p::Standing::Triage,
            p::Standing::Write,
            p::Standing::Maintain,
            p::Standing::Admin,
        ] {
            assert_eq!(from::standing(to::standing(s)), s);
        }
        for n in [
            p::PortName::Tickets,
            p::PortName::Blueprints,
            p::PortName::CodeHost,
            p::PortName::Identity,
            p::PortName::Board,
            p::PortName::Unknown,
        ] {
            let mut r = p::Report::new(n, p::Outcome::NotFound);
            r.calls = 3;
            assert_eq!(from::report(to::report(&r)), r);
        }
        // The runs port's name waits for the world's next major: across,
        // a report of it is the unknown port's.
        assert_eq!(to::port_name(p::PortName::Runs), w::PortName::Unknown);
    }

    fn world_account(kind: w::AccountKind, login: &str, id: Option<&str>) -> w::Account {
        w::Account {
            realm: w::Realm::CodeHost,
            login: login.to_string(),
            kind,
            id: id.map(str::to_string),
        }
    }

    fn kind_of(a: w::Account) -> p::Got<p::AccountKind> {
        from::account(a).map(|a| a.kind)
    }

    fn bot_42() -> from::BotScope {
        from::bot(std::num::NonZeroU64::new(42))
    }

    /// A component never names the factory's account itself: its `ours`
    /// fails the answer, with a bot id or without.
    #[test]
    fn a_components_ours_is_refused() {
        let ours = || world_account(w::AccountKind::Ours, "tehas-bot", Some("42"));
        assert_eq!(kind_of(ours()), Err(from::MALFORMED));
        let _bot = bot_42();
        assert_eq!(kind_of(ours()), Err(from::MALFORMED));
        let mut c = w::Comment {
            id: "c1".to_string(),
            author: Some(ours()),
            body: String::new(),
            created: 0,
            edited: None,
            editor: None,
            markers: Vec::new(),
            revision: "r1".to_string(),
            raw: None,
            link: "https://example.com/c1".to_string(),
        };
        assert_eq!(
            from::comment(c.clone()),
            Err(from::MALFORMED),
            "the whole answer"
        );
        let ours_c = c.clone();
        c.id = "c2".to_string();
        c.author = Some(world_account(w::AccountKind::Bot, "tehas-bot", Some("42")));
        assert!(from::comment(c.clone()).is_ok());
        // A list read and a batch read fail whole, the c2 of the bot too.
        let both = || vec![ours_c.clone(), c.clone()];
        assert_eq!(from::whole(both(), from::comment), Err(from::MALFORMED));
        let read = from::batch(|| {
            let each = both().into_iter();
            each.map(|c| (c.id.clone(), from::comment(c))).collect()
        });
        let m = || Err(from::MALFORMED);
        assert_eq!(read, vec![("c1".into(), m()), ("c2".into(), m())]);
    }

    fn bot(login: &str, id: &str) -> w::Account {
        world_account(w::AccountKind::Bot, login, Some(id))
    }

    #[test]
    fn a_bot_with_the_bot_id_is_ours() {
        let _bot = bot_42();
        assert_eq!(kind_of(bot("tehas-bot", "42")), Ok(p::AccountKind::Ours));
    }

    #[test]
    fn another_bot_stays_a_bot() {
        let _bot = bot_42();
        assert_eq!(kind_of(bot("other-bot", "43")), Ok(p::AccountKind::Bot));
        let no_id = world_account(w::AccountKind::Bot, "tehas-bot", None);
        assert_eq!(kind_of(no_id), Ok(p::AccountKind::Bot));
    }

    #[test]
    fn a_person_with_the_bot_id_is_not_ours() {
        let _bot = bot_42();
        let person = world_account(w::AccountKind::Person, "someone", Some("42"));
        assert_eq!(kind_of(person), Ok(p::AccountKind::Person));
        let unknown = world_account(w::AccountKind::Unknown, "tehas-bot", Some("42"));
        assert_eq!(kind_of(unknown), Ok(p::AccountKind::Unknown));
    }

    /// The login is no proof: the bot's login with another id is a bot.
    #[test]
    fn the_bots_login_with_another_id_is_not_ours() {
        let _bot = bot_42();
        assert_eq!(kind_of(bot("tehas-bot", "99")), Ok(p::AccountKind::Bot));
    }

    #[test]
    fn an_id_not_in_canonical_decimal_is_not_ours() {
        let _bot = bot_42();
        for id in ["042", "+42", " 42", "42 ", "42.0", ""] {
            assert_eq!(
                kind_of(bot("tehas-bot", id)),
                Ok(p::AccountKind::Bot),
                "{id:?}"
            );
        }
    }

    /// With no bot id nothing is ours: none given, and none once the
    /// read that had one is over.
    #[test]
    fn with_no_bot_id_nothing_is_ours() {
        let bot = || bot("tehas-bot", "42");
        assert_eq!(kind_of(bot()), Ok(p::AccountKind::Bot), "no read in flight");
        {
            let _none = from::bot(None);
            assert_eq!(kind_of(bot()), Ok(p::AccountKind::Bot), "a read of none");
        }
        {
            let _bot = bot_42();
            assert_eq!(kind_of(bot()), Ok(p::AccountKind::Ours));
            {
                let _none = from::bot(None);
                assert_eq!(kind_of(bot()), Ok(p::AccountKind::Bot), "nested");
            }
            assert_eq!(kind_of(bot()), Ok(p::AccountKind::Ours), "restored");
        }
        assert_eq!(kind_of(bot()), Ok(p::AccountKind::Bot), "after the read");
        let _bot = bot_42();
        let theirs = std::thread::spawn(move || kind_of(bot())).join().unwrap();
        assert_eq!(theirs, Ok(p::AccountKind::Bot), "another thread");
    }

    fn sha(c: char) -> p::Sha256 {
        p::Sha256::new(c.to_string().repeat(64)).unwrap()
    }

    fn bp(n: u64) -> p::BlueprintNo {
        p::BlueprintNo::new(n).unwrap()
    }

    /// Every case of a marker crosses as itself; a bare marker's reading
    /// one level down too.
    #[test]
    fn every_marker_crosses_both_ways_as_itself() {
        let key = |n: u64| p::TicketKey::Number(std::num::NonZeroU64::new(n).unwrap());
        let mut park = p::ParkMarker::new(bp(3), sha('a'));
        park.step = p::MarkerWord::new("plan").unwrap();
        park.provider = true;
        let mut last = p::LastAttemptMarker::new(sha('b'));
        last.note = "a note".into();
        let markers = vec![
            p::Marker::Question {
                kind: p::QuestionKind::Plan,
                blueprint: bp(3),
                turn: std::num::NonZeroU32::new(2).unwrap(),
            },
            p::Marker::Blocked {
                by: vec![
                    p::Ref::Here(key(4)),
                    p::Ref::Elsewhere {
                        project: p::ProjectName::new("o/p"),
                        item: p::ItemName::new("o/p 5"),
                    },
                ],
            },
            p::Marker::HoldCleared,
            p::Marker::Park(park),
            p::Marker::Finish(p::FinishMarker::new(bp(3), p::FinishResult::Stopped)),
            p::Marker::LastAttempt(last),
            p::Marker::Millwright(p::MillwrightMarker::new(bp(3), p::MillwrightAction::Ask)),
            p::Marker::TicketOf(p::Ref::Here(p::TicketKey::Key(
                p::KeyText::new("ENG-1").unwrap(),
            ))),
            p::Marker::Link {
                blueprint: bp(9),
                remove: true,
            },
            p::Marker::Declined {
                question: p::CommentId::new("c1"),
            },
            p::Marker::Project {
                name: p::MarkName::new("bug").unwrap(),
                key: Some(p::MarkerKey::new("k1").unwrap()),
                fields: vec![("a".into(), "b".into())],
            },
            p::Marker::Unreadable {
                kind: p::MarkerKind::Project(p::MarkName::new("bug").unwrap()),
            },
            p::Marker::Bare {
                kind: p::MarkerKind::Park,
                read: None,
            },
            p::Marker::Bare {
                kind: p::MarkerKind::Blocked,
                read: Some(Box::new(p::Marker::Blocked {
                    by: vec![p::Ref::Here(key(7))],
                })),
            },
            p::Marker::Unknown,
        ];
        for m in markers {
            assert_eq!(from::marker(to::marker(&m)), Ok(m.clone()), "{m:?}");
        }
        // WIT has no recursive type: a bare marker's reading is never bare
        // itself, and one that is reads as a marker this copy does not know.
        let nested = p::Marker::Bare {
            kind: p::MarkerKind::Park,
            read: Some(Box::new(p::Marker::Bare {
                kind: p::MarkerKind::Park,
                read: None,
            })),
        };
        assert_eq!(
            from::marker(to::marker(&nested)),
            Ok(p::Marker::Bare {
                kind: p::MarkerKind::Park,
                read: Some(Box::new(p::Marker::Unknown)),
            })
        );
    }

    /// A number crosses as its decimal text, and text that is no such
    /// number does not read.
    #[test]
    fn a_number_is_its_decimal_text_and_nothing_else() {
        for (text, n) in [("0", 0), ("7", 7), ("18446744073709551615", u64::MAX)] {
            assert_eq!(from::decimal(text), Ok(n));
        }
        for text in [
            "",
            "07",
            "+7",
            "-7",
            " 7",
            "7 ",
            "1e3",
            "18446744073709551616",
            "seven",
        ] {
            assert_eq!(from::decimal(text), Err(from::MALFORMED), "{text:?}");
        }
        assert_eq!(from::nonzero("0"), Err(from::MALFORMED));
        assert_eq!(
            from::item(w::Item::Change("0".into())),
            Err(from::MALFORMED)
        );
    }

    /// What the ports check when a value is made, an answer keeps too.
    #[test]
    fn an_answer_that_breaks_a_ports_rule_does_not_read() {
        assert_eq!(
            from::ticket_key(w::TicketKey::Key("no spaces here".into())),
            Err(from::MALFORMED)
        );
        assert_eq!(
            from::mark(w::Mark::Project(String::new())),
            Err(from::MALFORMED)
        );
        assert_eq!(
            from::closer(w::Closer::Commit("not a sha".into())),
            Err(from::MALFORMED)
        );
    }

    /// A cite the world does not hold names nothing; every one it holds
    /// crosses as itself.
    #[test]
    fn every_cite_crosses_both_ways_as_itself() {
        let key = p::TicketKey::Number(std::num::NonZeroU64::new(1).unwrap());
        for c in [
            p::Cite::Ticket(p::Ref::Here(key)),
            p::Cite::Blueprint(p::Ref::Here(bp(2))),
            p::Cite::Change(p::Ref::Elsewhere {
                project: p::ProjectName::new("o/p"),
                item: p::ItemName::new("o/p 3"),
            }),
            p::Cite::Account(p::Login::new("carol")),
            p::Cite::Marker(p::Marker::HoldCleared),
            p::Cite::Mark(p::Mark::Epic),
        ] {
            assert_eq!(from::cite(to::cite(&c).unwrap()), Ok(c.clone()), "{c:?}");
        }
    }

    /// Checks whose sum is not the ports' sum of their runs do not add up.
    #[test]
    fn checks_that_do_not_add_up_do_not_read() {
        let failed = w::Check {
            name: "gate".into(),
            status: w::CheckStatus::Done(w::Conclusion::Failed),
        };
        let checks = |overall| w::Checks {
            runs: vec![failed.clone()],
            overall,
        };
        assert_eq!(
            from::checks(checks(w::Overall::Pass)),
            Err(p::Outcome::Unread(p::Unread::Inconsistent))
        );
        assert_eq!(
            from::checks(checks(w::Overall::Fail)).map(|c| c.overall),
            Ok(p::Overall::Fail)
        );
    }

    /// A remote's URL reads as itself when it is a git remote, and as
    /// malformed when it is not.
    #[test]
    fn a_remote_url_reads_only_as_a_git_remote() {
        for good in [
            "https://example.test/o/p.git",
            "ssh://git@example.test/o/p.git",
            "git@example.test:o/p.git",
        ] {
            assert_eq!(
                from::git_remote(good.into()).map(|r| r.as_str().to_string()),
                Ok(good.to_string())
            );
        }
        for bad in ["", "https://", "http://example.test/o/p", "a b:c", "/o/p"] {
            assert_eq!(
                from::git_remote(bad.into()),
                Err(from::MALFORMED),
                "{bad:?}"
            );
        }
    }

    /// The fields added beside old ones cross as themselves, empty where
    /// an older answer held none.
    #[test]
    fn the_new_fields_cross_both_ways() {
        let mut held = p::MarkHeld::new(p::Mark::Epic, p::MarkId::new("m1"));
        assert_eq!(from::mark_held(to::mark_held(&held)), Ok(held.clone()));
        held.created = Some(p::At::new(7));
        assert_eq!(from::mark_held(to::mark_held(&held)), Ok(held));
        let key = || p::TicketKey::Number(std::num::NonZeroU64::new(2).unwrap());
        let mut part = p::Part::new(p::Ref::Here(key()), true);
        assert_eq!(from::part(to::part(&part)), Ok(part.clone()));
        part.title = Some("a part".into());
        part.link = Some(p::WebLink::new("https://example.test/o/p/t/2").unwrap());
        assert_eq!(from::part(to::part(&part)), Ok(part.clone()));
        let digest = p::TicketDigest::new(
            key(),
            p::TicketState::Open,
            p::At::new(1),
            p::At::new(2),
            p::Revision::new("r1"),
            p::WebLink::new("https://example.test/o/p/t/1").unwrap(),
        );
        let mut change = p::TicketChange::new(digest);
        assert_eq!(
            from::ticket_change(to::ticket_change(&change)),
            Ok(change.clone())
        );
        change.parts = vec![part];
        assert_eq!(from::ticket_change(to::ticket_change(&change)), Ok(change));
        for page in [
            p::SitePage::Project,
            p::SitePage::Tickets(p::Filter {
                open: Some(true),
                ..Default::default()
            }),
            p::SitePage::Unknown,
        ] {
            assert_eq!(from::site_page(to::site_page(&page)), Ok(page));
        }
    }

    /// A name crosses as itself, and a batch that miscounts its own text
    /// is the answer's own fault: past the end, across a character, out
    /// of order, or with a link that breaks the ports' rule.
    #[test]
    fn a_name_crosses_and_a_bad_batch_is_the_answers_fault() {
        let name = || w::Named {
            project: "acme/b".into(),
            here: false,
            item: w::Item::Change("9".into()),
            link: "https://example.test/acme/b/c/9".into(),
            at: 5,
            len: 8,
        };
        let kept = p::Named::new(
            p::ProjectName::new("acme/b"),
            false,
            p::Item::Change(p::ChangeNo::new(9).unwrap()),
            p::WebLink::new("https://example.test/acme/b/c/9").unwrap(),
            5,
            8,
        );
        let said = "read change 9 here";
        assert_eq!(super::kept_names(vec![name()], said), Ok(vec![kept]));
        let past = w::Named {
            at: 12,
            len: 8,
            ..name()
        };
        assert!(super::kept_names(vec![past], said).is_err());
        let split = w::Named {
            at: 1,
            len: 1,
            ..name()
        };
        assert!(super::kept_names(vec![split], "a\u{e9} change 9").is_err());
        let second = w::Named { at: 10, ..name() };
        assert!(super::kept_names(vec![name(), second], said).is_err());
        let bad_link = w::Named {
            link: "http://example.test/x".into(),
            ..name()
        };
        assert!(super::kept_names(vec![bad_link], said).is_err());
    }
}
