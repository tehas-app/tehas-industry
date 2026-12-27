//! The supply of entries the host's route-words law rides (tehas-app/
//! tehas-factory#5608): one entry per port method and per shape of
//! argument the port methods really make, built by the shim's own
//! constructors, held shapes and all, each marked held where its call
//! stands held by purpose. The module sits behind the `law-entries`
//! feature, off by default and opened by a dev-dependency of the
//! adapter host, so the shipped crate carries no law supply and none of
//! its expects.

use std::num::{NonZeroU32, NonZeroU64};

use tehas_ports::{
    AccountId, Act, At, Author, BlueprintNo, BoardAsk, Bound, Branch, ChangeAsk, ChangeFilter,
    ChangeNo, CommentId, CommitId, Cursor, Depth, FileName, Filter, HappenedKind, Login, Mark,
    MarkerKey, RepoPath, RunFilter, RunId, State, TagName, TargetId, TicketKey, Window,
};

use super::reads::{en_label_names, en_parts_since, en_work_items};
use super::runs::{en_recent, en_run};

use super::{
    en_account_by_login, en_activity, en_add_part, en_apply, en_archive, en_as_blockers, en_assign,
    en_assignable, en_attachments, en_attachments_in, en_blockers, en_blueprint, en_body_edits,
    en_body_edits_of, en_body_edits_together, en_bp_comment, en_bp_comments, en_bp_delta,
    en_bp_edit, en_bp_several, en_branch, en_branch_checks, en_ch_delta, en_ch_file, en_change,
    en_changed_files, en_changes, en_checks, en_close, en_close_at, en_close_change,
    en_closed_since, en_closed_work, en_comment_change, en_comments_by_id, en_conversation,
    en_count, en_delta, en_diff, en_download, en_edit, en_edit_change, en_edit_comment,
    en_edit_target, en_ensure_mark, en_facts, en_fetch, en_file, en_filed_by, en_find_marked,
    en_history, en_kinds, en_latest_release, en_list, en_mark, en_mark_change, en_marks,
    en_may_write, en_me, en_merge, en_merge_as, en_merge_ways, en_new_target, en_note,
    en_note_edits, en_notes, en_open_blueprint, en_open_change, en_open_changes, en_open_work,
    en_parts, en_prepare, en_prepare_one, en_propose, en_recent_releases, en_recent_tags,
    en_release, en_releases, en_remote, en_resolve_tag, en_review_comments, en_reviews,
    en_set_draft, en_set_kind, en_set_target, en_several, en_several_with_closers, en_stop_waiting,
    en_tag, en_tags, en_target_work, en_targets, en_ticket, en_unmark, en_unmark_change,
    en_wait_on, en_what_are, en_what_is, en_work_item, Entry,
};

/// One value of an entry: a word's name beside the values it gives.
type LawValue = (&'static str, Vec<String>);

/// One entry shape of the law: a port method's name beside one shape
/// of its entry, built by that method's own constructor from a typed
/// sample of the call, and its held mark. A held shape comes out too:
/// the law carries it on the held shape list with its reason, so a hold
/// nobody names is a finding and a hold that cures is one too.
type LawEntry = (&'static str, Vec<LawValue>, bool);

/// The entries the host's route-words law rides: one per method and per
/// shape of argument the port methods really make, built by those same
/// constructors with the law's typed samples: number 7, key AB-7, the
/// times 2026-01-03 and 2026-01-05, a wordless filter and the real
/// narrowing filters of the programs' polls, a history asked and none,
/// and a window.
pub fn law_entries() -> Vec<LawEntry> {
    let n = NonZeroU64::new(7).expect("7 is a number");
    let eight = NonZeroU64::new(8).expect("8 is a number");
    let seven = TicketKey::Number(n);
    let eight_ = TicketKey::Number(eight);
    let key = TicketKey::Key(tehas_ports::KeyText::new("AB-7").expect("a key"));
    let at3 = At::new(1_767_398_400);
    let at5 = At::new(1_767_571_200);
    let bound = Bound::new(50).expect("50 is a bound");
    let first = NonZeroU32::new(10).expect("10 is a first");
    let wordless = Filter::default();
    // The filters the programs really give, from their call sites: the
    // poll's closed issues still carrying the running mark, and the
    // queue's open and closed reads narrowed to the watched marks.
    let running_closed = Filter {
        open: Some(false),
        carrying: vec![Mark::State(State::Running)],
        ..Filter::default()
    };
    let watched = vec![
        Mark::Act(Act::Approve),
        Mark::State(State::Running),
        Mark::State(State::AwaitingMerge),
        Mark::State(State::NeedsPerson),
        Mark::Act(Act::Plan),
        Mark::State(State::Planning),
    ];
    let watched_open = Filter {
        open: Some(true),
        carrying_any: watched.clone(),
        ..Filter::default()
    };
    let watched_closed = Filter {
        open: Some(false),
        carrying_any: watched,
        ..Filter::default()
    };
    let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
    ask.history_by_kind = vec![
        (HappenedKind::Marked, Window::Whole(tehas_ports::ALL_MAX)),
        (HappenedKind::Unmarked, Window::Whole(tehas_ports::ALL_MAX)),
        (HappenedKind::Retitled, Window::Last(NonZeroU32::MIN)),
    ];
    ask.changes = Some((
        tehas_ports::ChangeStates::Open,
        Window::Last(NonZeroU32::new(20).expect("20")),
    ));
    let open_ask = ChangeAsk {
        filter: ChangeFilter::default(),
        files: None,
        closing: false,
        siblings: None,
        activity: None,
    };
    // The board's list of the changes still carrying the refreshing mark,
    // as the poll gives it (the dispatcher's refreshing list).
    let refreshing_ask = ChangeAsk {
        filter: ChangeFilter {
            states: tehas_ports::ChangeStates::Open,
            carrying: vec![Mark::State(State::Refreshing)],
            ..ChangeFilter::default()
        },
        files: None,
        closing: false,
        siblings: None,
        activity: None,
    };
    let branch = Branch::new("main").expect("a branch");
    let tag = TagName::new("v1").expect("a tag name");
    let commit = CommitId::new("a".repeat(40)).expect("a commit id");
    let cursor = Cursor::new("c1");
    let mut made: Vec<LawEntry> = Vec::new();
    // A held shape comes out marked: it begins no call, so the law
    // judges none of its values, yet its hold must stand on the held
    // shape list with its reason and be seen to shrink.
    let mut push = |m: &'static str, e: &Entry| {
        made.push((m, e.values.clone(), e.held));
    };
    push("identity.me", &en_me());
    push(
        "identity.account_by_login",
        &en_account_by_login(&Login::new("acme-dev")),
    );
    push("identity.assignable", &en_assignable(&AccountId::new("77")));
    push("tickets.ticket", &en_ticket(&seven, false));
    push("tickets.ticket", &en_ticket(&seven, true));
    push(
        "tickets.what_is",
        &en_what_is(n).with(super::words::numbers(&[n.get().to_string()])),
    );
    push(
        "tickets.what_are",
        &en_what_are(&[n, eight]).with(super::words::numbers(&[
            n.get().to_string(),
            eight.get().to_string(),
        ])),
    );
    push("tickets.list", &en_list(&wordless, bound));
    push("tickets.list", &en_list(&running_closed, bound));
    push("tickets.list", &en_list(&watched_open, bound));
    push("tickets.count", &en_count(&wordless));
    push(
        "tickets.several",
        &en_several(&[seven.clone(), key.clone()])
            .with(super::words::numbers(&[n.get().to_string()])),
    );
    push(
        "tickets.several_with_closers",
        &en_several_with_closers(&[seven.clone(), key.clone()])
            .with(super::words::numbers(&[n.get().to_string()])),
    );
    push(
        "tickets.parts_since",
        &en_parts_since(&[seven.clone(), key.clone()])
            .with(super::words::numbers(&[n.get().to_string()])),
    );
    push("tickets.label_names", &en_label_names(bound));
    push("tickets.history", &en_history(&seven, None));
    push(
        "tickets.history",
        &en_history(&seven, Some(&[HappenedKind::Closed][..])),
    );
    push("tickets.notes", &en_notes(&seven));
    push(
        "tickets.note_edits",
        &en_note_edits(&CommentId::new("77"), bound),
    );
    push("tickets.blockers", &en_blockers(&seven));
    push("tickets.parts", &en_parts(&seven));
    push(
        "tickets.closed_since",
        &en_closed_since(&wordless, at3, bound),
    );
    push(
        "tickets.closed_since",
        &en_closed_since(&watched_closed, at3, bound),
    );
    push(
        "tickets.filed_by",
        &en_filed_by(&AccountId::new("77"), at3, bound),
    );
    push(
        "tickets.find_marked",
        &en_find_marked(&MarkerKey::new("build").expect("a marker key"), Some(true)),
    );
    push("tickets.kinds", &en_kinds());
    push("tickets.marks", &en_marks(bound));
    push("tickets.targets", &en_targets(bound));
    push("tickets.delta", &en_delta(None, bound));
    push("tickets.delta", &en_delta(Some(&cursor), bound));
    push("ticket-writes.apply", &en_apply(&seven));
    push("ticket-writes.prepare", &en_prepare());
    push("ticket-writes.prepare_one", &en_prepare_one());
    push("ticket-writes.ensure_mark", &en_ensure_mark());
    push("ticket-writes.mark", &en_mark(&seven));
    push("ticket-writes.unmark", &en_unmark(&seven));
    push("ticket-writes.close", &en_close(&seven));
    push("ticket-writes.close_at", &en_close_at(&seven));
    push("ticket-writes.note", &en_note(&seven, "a note"));
    push("ticket-writes.file", &en_file());
    push(
        "ticket-writes.edit",
        &en_edit(&seven, Some("a title"), Some("a text")),
    );
    push("ticket-writes.set_kind", &en_set_kind(&seven));
    push("ticket-writes.wait_on", &en_wait_on(&seven));
    push("ticket-writes.stop_waiting", &en_stop_waiting(&seven));
    push(
        "ticket-writes.assign",
        &en_assign(&seven, &AccountId::new("77")),
    );
    push("ticket-writes.add_part", &en_add_part(&seven, &eight_));
    push(
        "ticket-writes.new_target",
        &en_new_target("a target", Some(at5)),
    );
    push("ticket-writes.edit_target", &en_edit_target("7"));
    push(
        "ticket-writes.set_target",
        &en_set_target(&seven, Some(&TargetId::new("7"))),
    );
    push(
        "blueprints.blueprint",
        &en_blueprint(BlueprintNo::new(7).expect("a blueprint number")),
    );
    push(
        "blueprints.several",
        &en_bp_several(&[
            BlueprintNo::new(7).expect("a blueprint number"),
            BlueprintNo::new(8).expect("a blueprint number"),
        ]),
    );
    push(
        "blueprints.comments",
        &en_bp_comments(BlueprintNo::new(7).expect("a blueprint number"), bound),
    );
    push(
        "blueprints.comments_by_id",
        &en_comments_by_id(&[CommentId::new("77")]),
    );
    push(
        "blueprints.body_edits",
        &en_body_edits(BlueprintNo::new(7).expect("a blueprint number"), bound),
    );
    push(
        "blueprints.body_edits_of",
        &en_body_edits_of(&[BlueprintNo::new(7).expect("a blueprint number")], bound)
            .with(super::words::numbers(&["7".to_string()])),
    );
    push(
        "blueprints.body_edits_together",
        &en_body_edits_together(&[BlueprintNo::new(7).expect("a blueprint number")], bound)
            .with(super::words::numbers(&["7".to_string()])),
    );
    push(
        "blueprints.attachments",
        &en_attachments(BlueprintNo::new(7).expect("a blueprint number")),
    );
    push("blueprints.attachments_in", &en_attachments_in("a text"));
    push("blueprints.fetch", &en_fetch("a1", 3));
    push("blueprints.delta", &en_bp_delta(None, bound));
    push("blueprints.delta", &en_bp_delta(Some(&cursor), bound));
    push("blueprint-writes.open", &en_open_blueprint());
    push(
        "blueprint-writes.edit",
        &en_bp_edit(
            BlueprintNo::new(7).expect("a blueprint number"),
            Some("a title"),
            Some("a body"),
        ),
    );
    push(
        "blueprint-writes.comment",
        &en_bp_comment(BlueprintNo::new(7).expect("a blueprint number"), "a body"),
    );
    push(
        "blueprint-writes.edit_comment",
        &en_edit_comment("77", "a body", Some(NonZeroU64::new(77).expect("77"))),
    );
    push("code-host.facts", &en_facts());
    push("code-host.branch", &en_branch(&branch));
    push(
        "code-host.file",
        &en_ch_file(&RepoPath::new("docs/read.md").expect("a path"), 3),
    );
    push(
        "code-host.changes",
        &en_changes(&ChangeFilter::default(), bound),
    );
    push(
        "code-host.changes",
        &en_changes(
            &ChangeFilter {
                numbers: [ChangeNo::new(7).expect("a change number")]
                    .into_iter()
                    .collect(),
                ..ChangeFilter::default()
            },
            bound,
        ),
    );
    push(
        "code-host.changes",
        &en_changes(
            &ChangeFilter {
                author: Some(Author::Me),
                head: Some(Branch::new("feature").expect("a branch")),
                ..ChangeFilter::default()
            },
            bound,
        ),
    );
    push(
        "code-host.changes",
        &en_changes(
            &ChangeFilter {
                states: tehas_ports::ChangeStates::Open,
                bodies: true,
                ..ChangeFilter::default()
            },
            bound,
        ),
    );
    push(
        "code-host.change",
        &en_change(ChangeNo::new(7).expect("a change number"), bound),
    );
    push(
        "code-host.changed_files",
        &en_changed_files(ChangeNo::new(7).expect("a change number"), bound),
    );
    push(
        "code-host.activity",
        &en_activity(ChangeNo::new(7).expect("a change number")),
    );
    push(
        "code-host.reviews",
        &en_reviews(ChangeNo::new(7).expect("a change number"), bound),
    );
    push(
        "code-host.review_comments",
        &en_review_comments(ChangeNo::new(7).expect("a change number"), bound),
    );
    push(
        "code-host.conversation",
        &en_conversation(ChangeNo::new(7).expect("a change number"), bound),
    );
    push(
        "code-host.may_write",
        &en_may_write(&Login::new("acme-dev")),
    );
    push("code-host.checks", &en_checks(&commit, Some("ci")));
    push(
        "code-host.branch_checks",
        &en_branch_checks(&branch, Some("ci")),
    );
    push("code-host.tags", &en_tags(bound));
    push(
        "code-host.download",
        &en_download(
            &tag,
            &FileName::new("acme-1.0.tar.gz").expect("a file name"),
            4096,
        ),
    );
    push("code-host.archive", &en_archive(&commit, 4096));
    push("code-host.recent_tags", &en_recent_tags(first));
    push("code-host.resolve_tag", &en_resolve_tag(&tag));
    push("code-host.releases", &en_releases(bound));
    push("code-host.recent_releases", &en_recent_releases(first));
    push("code-host.latest_release", &en_latest_release());
    push("code-host.release", &en_release(&tag));
    push("code-host.delta", &en_ch_delta(Some(&cursor), bound));
    push("code-host.remote", &en_remote());
    push(
        "code-host.diff",
        &en_diff(ChangeNo::new(7).expect("a change number"), 4096),
    );
    push("code-host.merge_ways", &en_merge_ways());
    push("code-host-writes.open_change", &en_open_change());
    push(
        "code-host-writes.edit_change",
        &en_edit_change(
            ChangeNo::new(7).expect("a change number"),
            Some("a title"),
            Some("a body"),
        ),
    );
    push(
        "code-host-writes.mark_change",
        &en_mark_change(ChangeNo::new(7).expect("a change number")),
    );
    push(
        "code-host-writes.unmark_change",
        &en_unmark_change(ChangeNo::new(7).expect("a change number")),
    );
    push(
        "code-host-writes.comment_change",
        &en_comment_change(ChangeNo::new(7).expect("a change number"), "a body"),
    );
    push(
        "code-host-writes.close_change",
        &en_close_change(ChangeNo::new(7).expect("a change number")),
    );
    push(
        "code-host-writes.merge",
        &en_merge(ChangeNo::new(7).expect("a change number"), &commit),
    );
    push("code-host-writes.propose", &en_propose(&branch, &[]));
    push("code-host-writes.tag", &en_tag(&tag, &commit));
    for draft in [true, false] {
        push(
            "code-host-writes.set_draft",
            &en_set_draft(ChangeNo::new(7).expect("a change number"), draft),
        );
    }
    // A head is dropped off a branch of the change's own, never the
    // default one.
    let head = Branch::new("feature").expect("a branch");
    for subject in [Some("Land the work"), None] {
        for dropped in [Some(&head), None] {
            push(
                "code-host-writes.merge_as",
                &en_merge_as(
                    ChangeNo::new(7).expect("a change number"),
                    &commit,
                    subject,
                    dropped,
                ),
            );
        }
    }
    push("runs.recent", &en_recent(&RunFilter::default(), first));
    push(
        "runs.recent",
        &en_recent(
            &RunFilter {
                head_commit: Some(commit.clone()),
                branch: Some(branch.clone()),
                workflow: Some("ci".to_string()),
            },
            first,
        ),
    );
    push("runs.run", &en_run(RunId::new(7).expect("a run's number")));
    let plain_ask = BoardAsk::new(Depth::Cut { notes: 0 });
    let mut history_ask = BoardAsk::new(Depth::Cut { notes: 0 });
    history_ask.history_by_kind = vec![(HappenedKind::Marked, Window::Whole(tehas_ports::ALL_MAX))];
    push("board.open_work", &en_open_work(&ask, bound));
    push("board.work_item", &en_work_item(&seven, &plain_ask));
    push("board.work_item", &en_work_item(&seven, &history_ask));
    push("board.work_item", &en_work_item(&seven, &ask));
    push(
        "board.work_items",
        &en_work_items(&[seven.clone(), key.clone()], &plain_ask)
            .with(super::words::numbers(&[n.get().to_string()])),
    );
    push(
        "board.work_items",
        &en_work_items(&[seven.clone(), key.clone()], &history_ask)
            .with(super::words::numbers(&[n.get().to_string()])),
    );
    push("board.closed_work", &en_closed_work(&ask, at3, bound));
    push(
        "board.target_work",
        &en_target_work(&TargetId::new("7"), bound),
    );
    push(
        "board.target_work",
        &en_target_work(&TargetId::new("weekly"), bound),
    );
    push("board.open_changes", &en_open_changes(&open_ask, bound));
    push(
        "board.open_changes",
        &en_open_changes(&refreshing_ask, bound),
    );
    push(
        "board.as_blockers",
        &en_as_blockers(&[n, eight]).with(super::words::numbers(&[
            n.get().to_string(),
            eight.get().to_string(),
        ])),
    );
    made
}
