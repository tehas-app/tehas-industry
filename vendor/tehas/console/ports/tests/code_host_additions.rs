//! The laws of `set-draft`, `merge-as`, `diff` and `merge-ways` against the
//! fake, their scopes, `Faulty` over them, the read-only answer of a host
//! that does not have them, and a broken fake each law catches.

use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World, OPERATOR};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.code-host-additions");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn cn(n: u64) -> ChangeNo {
    ChangeNo::new(n).unwrap()
}

fn both() -> [World; 2] {
    [World::same_item(), World::split()]
}

/// The number of the first change of each setup.
fn first_change(w: &World) -> u64 {
    match w.key(1) {
        TicketKey::Number(_) => 50,
        TicketKey::Key(_) => 501,
    }
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

/// The branch each change of `World::change` merges into.
fn main() -> Branch {
    Branch::new("main").unwrap()
}

fn writes(w: &World, actor: &Actor) -> Box<dyn CodeHostWrites + Send> {
    FakeSite::new(w).code_host_writes(actor, C).unwrap()
}

#[test]
fn merge_as_at_a_moved_head_is_a_conflict() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let pusher = w.clone();
        ok(laws::code_host::merge_as_at_a_moved_head_is_a_conflict(
            writes(&w, &full()).as_mut(),
            cn(no),
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "more work", OPERATOR);
            },
        ));
    }
}

/// A world with change `no` open from `work`, and a branch `next` it does
/// not merge into.
fn with_next(w: &World) -> (World, u64) {
    let no = first_change(w);
    let w = w.clone().change(no, "work", |c| c.title("work"));
    w.push("next", "the next minor", OPERATOR);
    (w, no)
}

fn next() -> Branch {
    Branch::new("next").unwrap()
}

/// How many writes the site has on record of a kind.
fn writes_of(w: &World, kind: WriteKind) -> usize {
    w.wrote().iter().filter(|r| r.what.kind() == kind).count()
}

#[test]
fn merge_as_into_another_base_is_a_conflict() {
    for w in both() {
        let (w, no) = with_next(&w);
        ok(laws::code_host::merge_as_into_another_base_is_a_conflict(
            writes(&w, &full()).as_mut(),
            cn(no),
            &next(),
        ));
        let merges = writes_of(&w, WriteKind::MergeAs);
        assert_eq!(merges, 1, "the lost merges are not written");
    }
}

/// The base is compared before anything is written, and before what the
/// site says of the merge itself: a draft that merges into another branch
/// is a conflict too, where into its own base it is refused.
#[test]
fn a_merge_as_into_another_base_writes_nothing_and_says_so_first() {
    let (w, no) = with_next(&World::new());
    let head = w.head("work").unwrap();
    let mut h = writes(&w, &full());
    h.set_draft(cn(no), true).unwrap();
    let wrote = w.wrote().len();
    let mut ask = |base: &Branch| h.merge_as(cn(no), &head, base, MergeHow::Squash, None, true);
    assert_eq!(ask(&next()), Err(Outcome::Conflict(Lost::Changed)));
    assert_eq!(
        ask(&main()),
        Err(Outcome::Refused(Refusal::NotMergeable)),
        "a draft into its own base"
    );
    assert_eq!(w.wrote().len(), wrote);
    assert_eq!(w.head("work"), Some(head));
}

#[test]
fn merge_as_after_the_base_changed_is_a_conflict() {
    for w in both() {
        let (w, no) = with_next(&w);
        let person = w.clone();
        ok(
            laws::code_host::merge_as_after_the_base_changed_is_a_conflict(
                writes(&w, &full()).as_mut(),
                cn(no),
                &mut |no| person.move_base(no.get(), "next"),
            ),
        );
        assert_eq!(writes_of(&w, WriteKind::MergeAs), 1);
    }
}

#[test]
fn merge_as_of_one_merged_into_another_base_is_a_conflict() {
    for w in both() {
        let (w, no) = with_next(&w);
        ok(
            laws::code_host::merge_as_of_one_merged_into_another_base_is_a_conflict(
                writes(&w, &full()).as_mut(),
                cn(no),
                &next(),
            ),
        );
        assert!(w.head("work").is_some(), "its branch stays");
    }
}

#[test]
fn merge_as_compares_the_head_before_the_base() {
    for w in both() {
        let (w, no) = with_next(&w);
        let pusher = w.clone();
        ok(laws::code_host::merge_as_compares_the_head_before_the_base(
            writes(&w, &full()).as_mut(),
            cn(no),
            &next(),
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "more work", OPERATOR);
            },
        ));
    }
}

#[test]
fn merge_again_is_done_and_merges_nothing() {
    for w in both() {
        let (w, no) = with_next(&w);
        ok(laws::code_host::merge_again_is_done_and_merges_nothing(
            writes(&w, &full()).as_mut(),
            cn(no),
        ));
    }
}

#[test]
fn merge_as_drops_the_head_only_after_the_merge() {
    for w in both() {
        let no = first_change(&w);
        let w = w
            .change(no, "drop", |c| c.title("drop"))
            .change(no + 1, "keep", |c| c.title("keep"));
        let sent = w.sent();
        ok(
            laws::code_host::merge_as_drops_the_head_only_after_the_merge(
                writes(&w, &full()).as_mut(),
                cn(no),
                cn(no + 1),
            ),
        );
        assert!(w.sent() > sent);
        assert_eq!(w.head("drop"), None, "the fake's branch is gone");
        let merged: Vec<_> = w
            .wrote()
            .into_iter()
            .filter(|r| r.what.kind() == WriteKind::MergeAs)
            .collect();
        assert_eq!(merged.len(), 2, "the refused merge is not written");
    }
}

#[test]
fn merge_as_drops_no_branch_of_another_project() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "theirs", |c| c.title("theirs").fork(true));
        let mut h = writes(&w, &full());
        ok(laws::code_host::merge_as_drops_no_branch_of_another_project(h.as_mut(), cn(no)));
        // Asked to keep the branch, the merge goes on.
        let head = w.head("theirs").unwrap();
        let left = h.merge_as(cn(no), &head, &main(), MergeHow::Squash, None, false);
        assert_eq!(left, Ok(None));
        assert_eq!(w.head("theirs"), Some(head));
    }
}

#[test]
fn merge_as_drops_no_default_branch() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "main", |c| c.title("from main"));
        let wrote = w.wrote().len();
        ok(laws::code_host::merge_as_drops_no_default_branch(
            writes(&w, &full()).as_mut(),
            cn(no),
        ));
        assert_eq!(w.wrote().len(), wrote, "the refused merge wrote nothing");
    }
}

#[test]
fn merge_as_of_one_merged_at_another_head_is_not_mergeable() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let pusher = w.clone();
        ok(
            laws::code_host::merge_as_of_one_merged_at_another_head_is_not_mergeable(
                writes(&w, &full()).as_mut(),
                cn(no),
                &mut |b: &Branch| {
                    pusher.push(b.as_str(), "more work", OPERATOR);
                },
            ),
        );
    }
}

#[test]
fn merge_as_of_a_closed_change_is_not_mergeable() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        ok(
            laws::code_host::merge_as_of_a_closed_change_is_not_mergeable(
                writes(&w, &full()).as_mut(),
                cn(no),
            ),
        );
    }
}

#[test]
fn merge_as_names_a_branch_that_moved() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let pusher = w.clone();
        ok(laws::code_host::merge_as_names_a_branch_that_moved(
            writes(&w, &full()).as_mut(),
            cn(no),
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "more work", OPERATOR);
            },
        ));
    }
}

#[test]
fn merge_as_again_is_done_again() {
    for w in both() {
        let no = first_change(&w);
        let w = w
            .change(no, "drop", |c| c.title("drop"))
            .change(no + 1, "keep", |c| c.title("keep"));
        ok(laws::code_host::merge_as_again_is_done_again(
            writes(&w, &full()).as_mut(),
            cn(no),
            cn(no + 1),
        ));
        assert_eq!((w.head("drop"), w.head("keep")), (None, None));
    }
}

/// A change merged at one head is not done again at another, and one the
/// grant does not cover is not done again either.
#[test]
fn a_merge_as_again_at_another_head_or_without_the_grant_is_refused() {
    let w = scope_world();
    let (work, theirs) = (w.head("work").unwrap(), w.head("theirs").unwrap());
    let mut h = writes(&w, &full());
    for (no, head) in [(50, &work), (51, &theirs)] {
        let left = h.merge_as(cn(no), head, &main(), MergeHow::Squash, None, false);
        assert_eq!(left, Ok(None));
    }
    assert_eq!(
        h.merge_as(cn(50), &theirs, &main(), MergeHow::Squash, None, true),
        Err(Outcome::Refused(Refusal::NotMergeable))
    );
    let mut h = writes(&w, &Actor::Ours(Scope::CycleMerge));
    assert_eq!(
        h.merge_as(cn(51), &theirs, &main(), MergeHow::Squash, None, true),
        Err(Outcome::Forbidden)
    );
    assert_eq!(
        (w.head("work"), w.head("theirs")),
        (Some(work), Some(theirs))
    );
}

/// Change 50 from `work`, and change 51 open into `work`, so the fake
/// keeps the branch of 50 when it merges.
fn stacked() -> World {
    let w = World::new().change(50, "work", |c| c.title("work"));
    w.push("above", "above", OPERATOR);
    let new = NewChange {
        head: Branch::new("above").unwrap(),
        base: Branch::new("work").unwrap(),
        title: "above".into(),
        body: Body::Text("over the work".into()),
        draft: false,
        closes: vec![],
    };
    writes(&w, &full()).open_change(&new).unwrap();
    w
}

/// The fake names a branch it keeps because another open change merges
/// into it. A branch gone before the merge is none.
#[test]
fn the_fake_names_a_branch_it_keeps_and_none_that_is_gone() {
    let work = Some(Branch::new("work").unwrap());
    let w = stacked();
    let head = w.head("work").unwrap();
    let mut h = writes(&w, &full());
    for _ in 0..2 {
        let left = h.merge_as(cn(50), &head, &main(), MergeHow::Squash, None, true);
        assert_eq!(left, Ok(work.clone()));
        assert_eq!(w.head("work"), Some(head.clone()));
    }
    let w = World::new().change(50, "work", |c| c.title("work"));
    let head = w.head("work").unwrap();
    w.forget_branch("work");
    assert_eq!(
        writes(&w, &full()).merge_as(cn(50), &head, &main(), MergeHow::Squash, None, true),
        Ok(None)
    );
}

/// The receipt of a sent `MergeAs` carries the branch that still stands,
/// and none where it is gone or was to stay; the write is one write either
/// way.
#[test]
fn a_merge_as_sent_as_a_write_keeps_the_branch_in_its_receipt() {
    let sent = |w: &World, drop_head| {
        let site = FakeSite::new(w);
        let mut writer = Writer {
            tickets: site.ticket_writes(&full(), C).unwrap(),
            blueprints: site.blueprint_writes(&full(), C).unwrap(),
            code_host: site.code_host_writes(&full(), C).unwrap(),
        };
        let write = Write::MergeAs {
            no: cn(50),
            head: w.head("work").unwrap(),
            base: main(),
            how: MergeHow::Squash,
            subject: None,
            drop_head,
        };
        let wrote = w.wrote().len();
        let receipt = writer.send(&write, &NoBlobs);
        assert_eq!(w.wrote().len(), wrote + 1);
        receipt
    };
    let work = Branch::new("work").unwrap();
    assert_eq!(sent(&stacked(), true), Ok(Receipt::Merged(Some(work))));
    assert_eq!(sent(&stacked(), false), Ok(Receipt::Merged(None)));
    assert_eq!(sent(&scope_world(), true), Ok(Receipt::Merged(None)));
}

#[test]
fn merge_as_sets_a_subject_or_refuses_it() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let mut h = writes(&w, &full());
        let head = w.head("work").unwrap();
        // A subject of two lines is no subject.
        assert_eq!(
            h.merge_as(
                cn(no),
                &head,
                &main(),
                MergeHow::Merge,
                Some("one\ntwo"),
                false
            ),
            Err(Outcome::Refused(Refusal::Invalid))
        );
        ok(laws::code_host::merge_as_sets_a_subject_or_refuses_it(
            h.as_mut(),
            cn(no),
            "Land the work",
        ));
        let last = w.wrote().pop().unwrap();
        assert_eq!(
            last.what,
            Write::MergeAs {
                no: cn(no),
                head,
                base: main(),
                how: MergeHow::Squash,
                subject: Some("Land the work".into()),
                drop_head: false,
            }
        );
    }
}

#[test]
fn set_draft_goes_both_ways() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        ok(laws::code_host::set_draft_goes_both_ways(
            writes(&w, &full()).as_mut(),
            cn(no),
        ));
    }
}

#[test]
fn a_diff_past_its_limit_is_too_large() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        w.put_file("work", "notes.txt", &[b'x'; 64]);
        let mut h = FakeSite::new(&w).code_host(&full(), C).unwrap();
        ok(laws::code_host::a_diff_past_its_limit_is_too_large(
            h.as_mut(),
            cn(no),
            20,
        ));
        let mut diff = Vec::new();
        h.diff(cn(no), 1 << 10, &mut diff).unwrap();
        assert!(diff.starts_with(b"+++ notes.txt\n"), "{diff:?}");
        let mut none = Vec::new();
        assert_eq!(
            h.diff(cn(no + 7), 1 << 10, &mut none),
            Err(Outcome::NotFound)
        );
    }
}

#[test]
fn merge_ways_are_the_projects() {
    let w = World::new();
    let mut h = FakeSite::new(&w).code_host(&full(), C).unwrap();
    let mut every = MergeWays::new();
    (every.merge, every.squash, every.rebase) = (true, true, true);
    ok(laws::code_host::merge_ways_are_the_projects(
        h.as_mut(),
        every,
    ));
    let mut squash = MergeWays::new();
    squash.squash = true;
    let w = World::new().merge_ways(squash);
    let mut h = FakeSite::new(&w).code_host(&full(), C).unwrap();
    ok(laws::code_host::merge_ways_are_the_projects(
        h.as_mut(),
        squash,
    ));
    // The law catches a host that answers other ways.
    let e = laws::code_host::merge_ways_are_the_projects(h.as_mut(), every).unwrap_err();
    assert_eq!(e.law, "code_host::merge_ways_are_the_projects");
}

/// Change 50 opened by the factory, 51 by alice.
fn scope_world() -> World {
    World::new()
        .change(50, "work", |c| c.title("work"))
        .change(51, "theirs", |c| c.title("theirs").author("alice"))
}

#[test]
fn merge_as_needs_the_merge_grant() {
    const LAW: &str = "scopes::merge_as_needs_the_merge_grant";
    let run = |actor: Actor| {
        let w = scope_world();
        let head = w.head("work").unwrap();
        laws::scopes::merge_as_needs_the_merge_grant(writes(&w, &actor).as_mut(), cn(50), &head)
    };
    for scope in [Scope::Agent, Scope::Cycle, Scope::Session] {
        ok(run(Actor::Ours(scope)));
    }
    // Too much: the full scope and the grant merge.
    for actor in [full(), Actor::Ours(Scope::CycleMerge)] {
        assert_eq!(run(actor).unwrap_err().law, LAW);
    }
}

#[test]
fn a_cycle_with_the_merge_grant_merges_as_its_own_change() {
    const LAW: &str = "scopes::a_cycle_with_the_merge_grant_merges_as_its_own_change";
    let run = |actor: Actor| {
        let w = scope_world();
        let own = w.head("work").unwrap();
        let other = w.head("theirs").unwrap();
        laws::scopes::a_cycle_with_the_merge_grant_merges_as_its_own_change(
            writes(&w, &actor).as_mut(),
            (cn(50), &own),
            (cn(51), &other),
        )
    };
    ok(run(Actor::Ours(Scope::CycleMerge)));
    // Too much: the full scope merges another's change. Too little: a
    // cycle's without the grant merges nothing.
    for actor in [full(), Actor::Ours(Scope::Cycle)] {
        assert_eq!(run(actor).unwrap_err().law, LAW);
    }
}

#[test]
fn a_cycle_sets_a_draft() {
    const LAW: &str = "scopes::a_cycle_sets_a_draft";
    let run = |actor: Actor| {
        let w = scope_world();
        laws::scopes::a_cycle_sets_a_draft(writes(&w, &actor).as_mut(), cn(50))
    };
    for scope in [
        Scope::Cycle,
        Scope::CycleMerge,
        Scope::Session,
        Scope::Agent,
    ] {
        ok(run(Actor::Ours(scope)));
    }
    // Too little: a site that refuses a cycle's draft breaks it.
    let w = scope_world();
    let site =
        Faulty::new(FakeSite::new(&w)).on(Op::CodeHost(CodeHostOp::SetDraft), Fault::Forbidden);
    let mut h = site
        .code_host_writes(&Actor::Ours(Scope::Cycle), C)
        .unwrap();
    let e = laws::scopes::a_cycle_sets_a_draft(h.as_mut(), cn(50)).unwrap_err();
    assert_eq!(e.law, LAW);
}

#[test]
fn faulty_answers_its_fault_for_the_new_methods_and_writes_nothing() {
    let w = scope_world();
    let head = w.head("work").unwrap();
    for op in [CodeHostOp::SetDraft, CodeHostOp::MergeAs] {
        assert!(Op::CodeHost(op).is_write(), "{op:?}");
        assert_eq!(Op::CodeHost(op).pool(), Pool::Writes);
    }
    for op in [CodeHostOp::Diff, CodeHostOp::MergeWays] {
        assert!(!Op::CodeHost(op).is_write(), "{op:?}");
    }
    let site = Faulty::new(FakeSite::new(&w))
        .on(Op::CodeHost(CodeHostOp::SetDraft), Fault::Forbidden)
        .on(Op::CodeHost(CodeHostOp::MergeAs), Fault::Forbidden)
        .on(Op::CodeHost(CodeHostOp::Diff), Fault::TooLarge)
        .on(Op::CodeHost(CodeHostOp::MergeWays), Fault::Timeout);
    let mut h = site.code_host_writes(&full(), C).unwrap();
    let wrote = w.wrote().len();
    assert_eq!(h.set_draft(cn(50), true), Err(Outcome::Forbidden));
    assert_eq!(
        h.merge_as(cn(50), &head, &main(), MergeHow::Squash, None, true),
        Err(Outcome::Forbidden)
    );
    assert_eq!(w.wrote().len(), wrote);
    assert_eq!(w.head("work"), Some(head));
    let mut into = Vec::new();
    assert_eq!(
        h.diff(cn(50), 1 << 10, &mut into),
        Err(Outcome::Unread(Unread::TooLarge))
    );
    assert!(matches!(
        h.merge_ways(),
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            ..
        })
    ));
    // Told no fault, it hands on the branch its site names.
    let w = stacked();
    let head = w.head("work").unwrap();
    let mut h = Faulty::new(FakeSite::new(&w))
        .code_host_writes(&full(), C)
        .unwrap();
    assert_eq!(
        h.merge_as(cn(50), &head, &main(), MergeHow::Squash, None, true),
        Ok(Some(Branch::new("work").unwrap()))
    );
    // Untold, each passes to the site.
    let w = scope_world();
    let site = Faulty::new(FakeSite::new(&w));
    let mut h = site.code_host_writes(&full(), C).unwrap();
    h.set_draft(cn(50), true).unwrap();
    assert!(h.change(cn(50), ALL_MAX).unwrap().digest.draft);
    assert!(h.merge_ways().unwrap().squash);
}

/// The impls of a code host whose methods are those of the handle it
/// holds as `.0`, but the four new ones: those are the traits' own, or
/// `$extra`. A `$change` stands for the read of one change.
macro_rules! forwarding {
    ($ty:ty { $($extra:item)* }) => {
forwarding!([$ty] [fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change> {
    self.0.change(no, bound)
}] { $($extra)* });
    };
    ([$ty:ty] [$change:item] { $($extra:item)* }) => {
forwarding!([$ty] [$change] [fn merge(&mut self, no: ChangeNo, head: &CommitId, how: MergeHow) -> Did {
    self.0.merge(no, head, how)
}] { $($extra)* });
    };
    ([$ty:ty] [$change:item] [$merge:item] { $($extra:item)* }) => {
impl Reports for $ty {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.0.take_reports()
    }
}

impl Cites for $ty {
    fn cite(&self, what: &Cite) -> String {
        self.0.cite(what)
    }
    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.0.link(what)
    }
}

impl CodeHost for $ty {
    fn facts(&mut self) -> Got<Facts> {
        self.0.facts()
    }
    fn branch(&mut self, name: &Branch) -> Got<Option<CommitId>> {
        self.0.branch(name)
    }
    fn file(&mut self, path: &RepoPath, at: &Rev, limit: u64) -> Got<Vec<u8>> {
        self.0.file(path, at, limit)
    }
    fn changes(&mut self, filter: &ChangeFilter, bound: Bound) -> Got<Whole<ChangeDigest>> {
        self.0.changes(filter, bound)
    }
    $change
    fn changed_files(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ChangedFile>> {
        self.0.changed_files(no, bound)
    }
    fn activity(&mut self, no: ChangeNo, window: Window) -> Got<Took<ChangeEvent>> {
        self.0.activity(no, window)
    }
    fn checks(&mut self, at: &CommitId, name: Option<&str>) -> Got<Checks> {
        self.0.checks(at, name)
    }
    fn tags(&mut self, bound: Bound) -> Got<Whole<Tag>> {
        self.0.tags(bound)
    }
    fn recent_tags(&mut self, first: std::num::NonZeroU32) -> Got<Took<Tag>> {
        self.0.recent_tags(first)
    }
    fn resolve_tag(&mut self, name: &TagName) -> Got<CommitId> {
        self.0.resolve_tag(name)
    }
    fn releases(&mut self, bound: Bound) -> Got<Whole<Release>> {
        self.0.releases(bound)
    }
    fn recent_releases(&mut self, first: std::num::NonZeroU32) -> Got<Took<Release>> {
        self.0.recent_releases(first)
    }
    fn latest_release(&mut self) -> Got<Option<Release>> {
        self.0.latest_release()
    }
    fn release(&mut self, tag: &TagName) -> Got<Release> {
        self.0.release(tag)
    }
    fn download(
        &mut self,
        tag: &TagName,
        file: &FileName,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Did {
        self.0.download(tag, file, limit, into)
    }
    fn archive(&mut self, at: &CommitId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        self.0.archive(at, limit, into)
    }
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta> {
        self.0.delta(from, bound)
    }
    fn remote(&mut self, access: Access) -> Got<Remote> {
        self.0.remote(access)
    }
}

impl CodeHostWrites for $ty {
    fn open_change(&mut self, new: &NewChange) -> Got<Posted<ChangeNo>> {
        self.0.open_change(new)
    }
    fn edit_change(
        &mut self,
        no: ChangeNo,
        title: Option<&str>,
        body: Option<&str>,
        markers: &MarkerEdit,
    ) -> Got<WebLink> {
        self.0.edit_change(no, title, body, markers)
    }
    fn mark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        self.0.mark_change(no, mark)
    }
    fn unmark_change(&mut self, no: ChangeNo, mark: &Mark) -> Did {
        self.0.unmark_change(no, mark)
    }
    fn comment_change(
        &mut self,
        no: ChangeNo,
        body: &str,
        markers: &[Marker],
    ) -> Got<Posted<CommentId>> {
        self.0.comment_change(no, body, markers)
    }
    fn close_change(&mut self, no: ChangeNo) -> Did {
        self.0.close_change(no)
    }
    $merge
    fn propose(
        &mut self,
        p: &Proposal,
        files: &dyn Blobs,
    ) -> Result<Proposed, Applied<ProposalPart>> {
        self.0.propose(p, files)
    }
    fn tag(&mut self, name: &TagName, at: &CommitId) -> Did {
        self.0.tag(name, at)
    }
    $($extra)*
}
    };
}

/// A code host of an adapter that came before these methods.
struct Older(Box<dyn CodeHostWrites + Send>);

forwarding!(Older {});

/// A broken host that deletes the head before it knows the merge is made.
struct DropsFirst(Box<dyn CodeHostWrites + Send>, World);

forwarding!(DropsFirst {
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        if drop_head {
            let branch = self.0.change(no, ALL_MAX)?.digest.head;
            self.1.forget_branch(branch.as_str());
        }
        self.0.merge_as(no, head, base, how, subject, false)
    }
});

/// What a host does wrong of the base it is given.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Baseless {
    /// Merges into whatever base the change has.
    Ignores,
    /// Merges, and compares after.
    MergesFirst,
    /// Deletes the branch, and compares after.
    DropsFirst,
    /// Compares only while the change is open.
    OpenOnly,
    /// Calls the change one that cannot merge.
    Refuses,
    /// Compares the base before the head.
    BaseFirst,
}

/// A broken host of the base a merge is held to.
struct OfBase(Box<dyn CodeHostWrites + Send>, World, Baseless);

forwarding!(OfBase {
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        let c = self.0.change(no, ALL_MAX)?.digest;
        let changed = Err(Outcome::Conflict(Lost::Changed));
        let other = c.base != *base;
        match self.2 {
            Baseless::MergesFirst if other => {
                self.0.merge_as(no, head, &c.base, how, subject, drop_head)?;
                return changed;
            }
            Baseless::DropsFirst if other && drop_head => {
                self.1.forget_branch(c.head.as_str());
                return changed;
            }
            Baseless::OpenOnly if other && c.state == ChangeState::Open => return changed,
            Baseless::Refuses if other => return Err(Outcome::Refused(Refusal::NotMergeable)),
            Baseless::BaseFirst if other => return changed,
            Baseless::MergesFirst | Baseless::DropsFirst if other => return changed,
            _ => {}
        }
        self.0.merge_as(no, head, &c.base, how, subject, drop_head)
    }
});

/// Each way to be wrong of the base breaks a law: the ones that merge or
/// delete, or say the wrong thing of it, those of another base; the one
/// that looks at open changes alone, that of a merged one; the one that
/// looks at the base first, that of the head.
#[test]
fn a_host_wrong_of_the_base_breaks_the_laws() {
    use laws::code_host as l;
    use Baseless::*;
    let into = |fault| {
        let (w, no) = with_next(&World::new());
        let mut h = OfBase(writes(&w, &full()), w.clone(), fault);
        l::merge_as_into_another_base_is_a_conflict(&mut h, cn(no), &next())
    };
    let moved = |fault| {
        let (w, no) = with_next(&World::new());
        let mut h = OfBase(writes(&w, &full()), w.clone(), fault);
        l::merge_as_after_the_base_changed_is_a_conflict(&mut h, cn(no), &mut |no| {
            w.move_base(no.get(), "next")
        })
    };
    let ended = |fault| {
        let (w, no) = with_next(&World::new());
        let mut h = OfBase(writes(&w, &full()), w.clone(), fault);
        l::merge_as_of_one_merged_into_another_base_is_a_conflict(&mut h, cn(no), &next())
    };
    let first = |fault| {
        let (w, no) = with_next(&World::new());
        let mut h = OfBase(writes(&w, &full()), w.clone(), fault);
        l::merge_as_compares_the_head_before_the_base(&mut h, cn(no), &next(), &mut |b| {
            w.push(b.as_str(), "more work", OPERATOR);
        })
    };
    for (fault, what) in [
        (Ignores, "drop-head false answered Ok(None)"),
        (MergesFirst, "the change was Open and is Merged"),
        (DropsFirst, "and is at None"),
        (Refuses, "answered Err(Refused(NotMergeable))"),
    ] {
        for (law, broken) in [("into", into(fault)), ("moved", moved(fault))] {
            let e = broken.expect_err(law);
            assert!(e.what.contains(what), "{fault:?}, {law}: {}", e.what);
        }
    }
    for (fault, what) in [
        (Ignores, "drop-head false answered Ok(None)"),
        (OpenOnly, "drop-head false answered Ok(None)"),
        (DropsFirst, "and is at None"),
        (Refuses, "answered Err(Refused(NotMergeable))"),
    ] {
        let e = ended(fault).unwrap_err();
        assert!(e.what.contains(what), "{fault:?}: {}", e.what);
    }
    ok(into(OpenOnly));
    ok(into(BaseFirst));
    let e = first(BaseFirst).unwrap_err();
    assert!(e.what.contains("Conflict(Changed)"), "{}", e.what);
}

/// What a host does wrong of a plain merge asked again.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Again {
    /// Refuses it.
    Refused,
    /// Merges once more: the base moves on.
    Merged,
    /// Is done, whatever the head.
    AnyHead,
}

/// A broken host of a plain merge asked again.
struct OfAgain(Box<dyn CodeHostWrites + Send>, World, Again);

forwarding!([OfAgain] [fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change> {
    self.0.change(no, bound)
}] [fn merge(&mut self, no: ChangeNo, head: &CommitId, how: MergeHow) -> Did {
    let c = self.0.change(no, ALL_MAX)?.digest;
    if c.state == ChangeState::Open {
        return self.0.merge(no, head, how);
    }
    match self.2 {
        Again::Refused => Err(Outcome::Refused(Refusal::NotMergeable)),
        Again::Merged => {
            self.1.push(c.base.as_str(), "merged again", OPERATOR);
            self.0.merge(no, head, how)
        }
        Again::AnyHead => Ok(()),
    }
}] {});

#[test]
fn a_host_wrong_of_a_merge_asked_again_breaks_the_law() {
    for (fault, what) in [
        (Again::Refused, "the merge asked again: "),
        (Again::Merged, "and asked again is at"),
        (Again::AnyHead, "a head that was not merged is done"),
    ] {
        let (w, no) = with_next(&World::new());
        let mut h = OfAgain(writes(&w, &full()), w.clone(), fault);
        let e = laws::code_host::merge_again_is_done_and_merges_nothing(&mut h, cn(no));
        let e = e.expect_err("the law breaks");
        assert!(e.what.contains(what), "{fault:?}: {}", e.what);
    }
}

/// A broken host that says no word of a branch it keeps.
struct Silent(Box<dyn CodeHostWrites + Send>);

forwarding!(Silent {
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        self.0.merge_as(no, head, base, how, subject, drop_head).map(|_| None)
    }
});

/// A broken host whose merge asked again is refused, and which names a
/// branch it was not to delete.
struct Once(Box<dyn CodeHostWrites + Send>);

forwarding!(Once {
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        let c = self.0.change(no, ALL_MAX)?.digest;
        if c.state != ChangeState::Open {
            return Err(Outcome::Refused(Refusal::NotMergeable));
        }
        let left = self.0.merge_as(no, head, base, how, subject, drop_head)?;
        Ok(if drop_head { left } else { Some(c.head) })
    }
});

/// A broken host that names another branch than the change's, from its
/// merge number `.1` on.
struct Misnames(Box<dyn CodeHostWrites + Send>, u32);

forwarding!(Misnames {
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        let left = self.0.merge_as(no, head, base, how, subject, drop_head)?;
        self.1 = self.1.saturating_sub(1);
        Ok(if drop_head && self.1 == 0 { Branch::new("main").ok() } else { left })
    }
});

/// A broken host that merges again at the second ask: the change it reads
/// then has another merge commit. `.1` counts the merges asked.
struct Remerges(Box<dyn CodeHostWrites + Send>, u32);

forwarding!([Remerges] [fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change> {
    let mut c = self.0.change(no, bound)?;
    if let (true, ChangeState::Merged { commit, .. }) = (self.1 > 1, &mut c.digest.state) {
        *commit = CommitId::new("b".repeat(40)).ok();
    }
    Ok(c)
}] {
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        self.1 += 1;
        self.0.merge_as(no, head, base, how, subject, drop_head)
    }
});

/// A broken host of a change no longer open: it deletes the branch it is
/// asked to, whatever head was merged, and says done where `.2`.
struct Careless(Box<dyn CodeHostWrites + Send>, World, bool);

forwarding!(Careless {
    fn merge_as(
        &mut self,
        no: ChangeNo,
        head: &CommitId,
        base: &Branch,
        how: MergeHow,
        subject: Option<&str>,
        drop_head: bool,
    ) -> Got<Option<Branch>> {
        let c = self.0.change(no, ALL_MAX)?.digest;
        if c.state == ChangeState::Open {
            return self.0.merge_as(no, head, base, how, subject, drop_head);
        }
        if drop_head {
            self.1.forget_branch(c.head.as_str());
        }
        if self.2 { Ok(None) } else { Err(Outcome::Refused(Refusal::NotMergeable)) }
    }
});

/// A host that says a merge at another head, or of a closed change, is
/// done, and one that refuses it and deletes the branch all the same,
/// break the laws. So does one that drops the default branch.
#[test]
fn a_host_careless_of_a_change_no_longer_open_breaks_the_laws() {
    for (says_done, what) in [(true, "answered Ok(None)"), (false, "and is at None")] {
        let host = |w: &World| Careless(writes(w, &full()), w.clone(), says_done);
        let w = World::new().change(50, "work", |c| c.title("work"));
        let e =
            laws::code_host::merge_as_of_a_closed_change_is_not_mergeable(&mut host(&w), cn(50))
                .unwrap_err();
        assert_eq!(
            e.law,
            "code_host::merge_as_of_a_closed_change_is_not_mergeable"
        );
        assert!(e.what.contains(what), "{}", e.what);
        let w = World::new().change(50, "work", |c| c.title("work"));
        let pusher = w.clone();
        let e = laws::code_host::merge_as_of_one_merged_at_another_head_is_not_mergeable(
            &mut host(&w),
            cn(50),
            &mut |b| {
                pusher.push(b.as_str(), "more work", OPERATOR);
            },
        )
        .unwrap_err();
        assert_eq!(
            e.law,
            "code_host::merge_as_of_one_merged_at_another_head_is_not_mergeable"
        );
        assert!(e.what.contains(what), "{}", e.what);
    }
    // Merged though it was asked to drop the default branch.
    let w = World::new().change(50, "main", |c| c.title("from main"));
    let e = laws::code_host::merge_as_drops_no_default_branch(
        &mut DropsFirst(writes(&w, &full()), w.clone()),
        cn(50),
    )
    .unwrap_err();
    assert_eq!(e.law, "code_host::merge_as_drops_no_default_branch");
}

/// A host that names another branch, at once or at the second ask alone,
/// and one that merges again at the second ask, break the laws.
#[test]
fn a_host_that_misnames_or_merges_again_breaks_the_laws() {
    let fixture = || {
        World::new()
            .change(50, "drop", |c| c.title("drop"))
            .change(51, "keep", |c| c.title("keep"))
    };
    let named = "the merge of Branch(\"drop\") names Branch(\"main\")";
    let w = fixture();
    let e = laws::code_host::merge_as_drops_the_head_only_after_the_merge(
        &mut Misnames(writes(&w, &full()), 1),
        cn(50),
        cn(51),
    )
    .unwrap_err();
    assert_eq!(
        e.law,
        "code_host::merge_as_drops_the_head_only_after_the_merge"
    );
    assert_eq!(e.what, named);
    let w = fixture();
    let again = laws::code_host::merge_as_again_is_done_again;
    let e = again(&mut Misnames(writes(&w, &full()), 2), cn(50), cn(51)).unwrap_err();
    assert_eq!(e.law, "code_host::merge_as_again_is_done_again");
    assert_eq!(e.what, named);
    let w = fixture();
    let e = again(&mut Remerges(writes(&w, &full()), 0), cn(50), cn(51)).unwrap_err();
    assert_eq!(e.law, "code_host::merge_as_again_is_done_again");
    assert!(e.what.contains("and asked again as"), "{}", e.what);
}

#[test]
fn a_host_silent_of_a_branch_it_keeps_breaks_the_laws() {
    let fixture = || {
        World::new()
            .change(50, "drop", |c| c.title("drop"))
            .change(51, "keep", |c| c.title("keep"))
    };
    let moved = |h: &mut dyn CodeHostWrites, w: &World| {
        let pusher = w.clone();
        laws::code_host::merge_as_names_a_branch_that_moved(h, cn(50), &mut |b| {
            pusher.push(b.as_str(), "more work", OPERATOR);
        })
    };
    let w = fixture();
    let e = moved(&mut Silent(writes(&w, &full())), &w).unwrap_err();
    assert_eq!(e.law, "code_host::merge_as_names_a_branch_that_moved");
    assert!(e.what.contains("names None"), "{}", e.what);
    // Kept for the change above it, and unsaid.
    let w = stacked();
    let above = w.clone().change(60, "keep", |c| c.title("keep"));
    let e = laws::code_host::merge_as_drops_the_head_only_after_the_merge(
        &mut Silent(writes(&above, &full())),
        cn(50),
        cn(60),
    )
    .unwrap_err();
    assert!(e.what.contains("names no branch"), "{}", e.what);
    // The branch named, the same law holds.
    let w = stacked().change(60, "keep", |c| c.title("keep"));
    ok(
        laws::code_host::merge_as_drops_the_head_only_after_the_merge(
            writes(&w, &full()).as_mut(),
            cn(50),
            cn(60),
        ),
    );
    let w = fixture();
    let mut once = Once(writes(&w, &full()));
    let e = laws::code_host::merge_as_again_is_done_again(&mut once, cn(50), cn(51)).unwrap_err();
    assert_eq!(e.law, "code_host::merge_as_again_is_done_again");
    let refused = Outcome::Refused(Refusal::NotMergeable).line();
    assert_eq!(e.what, format!("the merge: {refused}"));
    let w = fixture();
    let e = moved(&mut Once(writes(&w, &full())), &w).unwrap_err();
    assert!(e.what.contains("without drop-head names"), "{}", e.what);
}

#[test]
fn a_host_without_the_new_methods_refuses_them_unsupported_and_sends_nothing() {
    let w = scope_world();
    let head = w.head("work").unwrap();
    let mut h = Older(writes(&w, &full()));
    let sent = w.sent();
    let unsupported = Err(Outcome::Refused(Refusal::Unsupported));
    assert_eq!(h.set_draft(cn(50), true), unsupported);
    assert_eq!(
        h.merge_as(cn(50), &head, &main(), MergeHow::Squash, Some("s"), true),
        Err(Outcome::Refused(Refusal::Unsupported))
    );
    let mut into = Vec::new();
    assert_eq!(h.diff(cn(50), 1 << 10, &mut into), unsupported);
    assert!(into.is_empty());
    assert_eq!(h.merge_ways(), Err(Outcome::Refused(Refusal::Unsupported)));
    assert_eq!(w.sent(), sent);
    // A law of them then fails, naming the refusal.
    let e = laws::code_host::set_draft_goes_both_ways(&mut h, cn(50)).unwrap_err();
    let refused = Outcome::Refused(Refusal::Unsupported).line();
    assert_eq!(e.what, format!("the draft: {refused}"));
    assert!(!h.change(cn(50), ALL_MAX).unwrap().digest.draft);
}

#[test]
fn a_host_that_drops_the_head_first_breaks_the_order() {
    let w = World::new()
        .change(50, "drop", |c| c.title("drop"))
        .change(51, "keep", |c| c.title("keep"));
    let mut h = DropsFirst(writes(&w, &full()), w.clone());
    let e = laws::code_host::merge_as_drops_the_head_only_after_the_merge(&mut h, cn(50), cn(51))
        .unwrap_err();
    assert_eq!(
        e.law,
        "code_host::merge_as_drops_the_head_only_after_the_merge"
    );
    let w = World::new().change(50, "work", |c| c.title("work"));
    let pusher = w.clone();
    let mut h = DropsFirst(writes(&w, &full()), w.clone());
    let e = laws::code_host::merge_as_at_a_moved_head_is_a_conflict(&mut h, cn(50), &mut |b| {
        pusher.push(b.as_str(), "more work", OPERATOR);
    })
    .unwrap_err();
    assert_eq!(e.law, "code_host::merge_as_at_a_moved_head_is_a_conflict");
}
