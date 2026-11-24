//! tehas-ports' laws of the code host's writes and of what a scope may
//! write, run against the adapter's writes handle over hand-made replays:
//! each recording holds exactly the requests the law makes the adapter
//! send, in order, and the fixture's hooks (a push, a branch left) where
//! the law runs them, so a write sent twice, a request where none should
//! go, or a law that skips its hook fails the recording.

use std::cell::Cell;

use tehas_ports::laws::code_host::{Left, Leftover};
use tehas_ports::laws::scopes::Refusals;
use tehas_ports::{
    Body, Branch, CommitId, FileName, Mark, MarkName, MergeHow, NewRelease, Scope, Status,
    StatusState, TagName, laws,
};

use super::super::code_host_writes::same_message;
use super::super::replay::{Hook, Step};
use super::super::site::GitHub;
use super::host_writes::*;
use super::issues::all_played;

fn ok_law(law: laws::Law) {
    if let Err(broken) = law {
        panic!("{}: {}", broken.law, broken.what);
    }
}

/// A push to the fixture, reached in the replay.
fn push(site: &GitHub) -> impl FnMut(&Branch) + '_ {
    move |_| {
        site.shared()
            .wire
            .hook(Hook::Push, || Ok(()))
            .expect("the push hook");
    }
}

// ----- laws::code_host -----

/// What each of `takeover_by_shape`'s cases leaves on its branch, and
/// whether `SameShape` moves it.
struct Case {
    tip: String,
    message: &'static str,
    parents: Vec<&'static str>,
    /// The commits past the base GitHub's compare counts; None when the
    /// shape refuses it before the compare.
    ahead: Option<(u64, u64)>,
    /// An open pull request uses the branch.
    open: bool,
    moves: bool,
}

fn cases() -> Vec<Case> {
    let case = |k: u64, message, parents, ahead, moves| Case {
        tip: sha(0x100 + k),
        message,
        parents,
        ahead,
        open: false,
        moves,
    };
    vec![
        case(0, MESSAGE, vec![BASE], Some((1, 0)), true),
        case(1, "Bump the version\n", vec![BASE], Some((1, 0)), true),
        case(
            2,
            "Bump the version  \t\r\n",
            vec![BASE],
            Some((1, 0)),
            true,
        ),
        // The base moved on since the commit was made.
        case(3, MESSAGE, vec![OLD_BASE], Some((1, 1)), true),
        // Two commits past the base's history.
        case(4, MESSAGE, vec![MID], Some((2, 0)), false),
        case(5, MESSAGE, vec![BASE, MID], None, false),
        case(6, "Bump the version.", vec![BASE], None, false),
        case(7, "bump the version", vec![BASE], None, false),
        case(8, "Bump  the version", vec![BASE], None, false),
        case(
            9,
            "Bump the version\n\nA trailer: x",
            vec![BASE],
            None,
            false,
        ),
        Case {
            open: true,
            ..case(10, MESSAGE, vec![BASE], None, false)
        },
    ]
}

/// The steps of one case: the branch left, read, proposed on, read again.
fn case_steps(k: u64, c: &Case) -> Vec<Step> {
    let name = format!("bump-{k}");
    let left = shape(&c.tip, c.message, OTHER_TREE, &c.parents);
    let pulls = if c.open {
        vec![pull_node(200 + k, "OPEN", &c.tip, &left)]
    } else {
        Vec::new()
    };
    let mut steps = vec![
        Step::Hook(Hook::Leave),
        branch_step(&name, Some(&c.tip)),
        propose_step(&name, Some(&left), &pulls),
    ];
    // A commit on the base with the proposal's message may be its own:
    // only the tree tells, so it is made before the takeover is asked.
    // Any other is asked of from the read alone, the tree made only for a
    // move.
    let may_be_own = c.open || (c.parents == [BASE] && same_message(c.message, MESSAGE));
    if may_be_own {
        steps.push(tree_step());
    }
    if let Some((ahead, behind)) = c.ahead {
        steps.push(compare_step(&c.tip, ahead, behind));
    }
    let new = sha(0x200 + k);
    if c.moves {
        if !may_be_own {
            steps.push(tree_step());
        }
        steps.push(commit_step(&new));
        steps.push(branch_moved_step(&name, &new));
        steps.push(opened_step(&name, MESSAGE, opened(10 + k, &new)));
        steps.push(branch_step(&name, Some(&new)));
    } else {
        steps.push(branch_step(&name, Some(&c.tip)));
    }
    steps
}

/// `SameShape` over 11 branches left by another account, each by the
/// fixture's leave hook, then the commit `propose` left, its change
/// closed, moved for a proposal of other inputs.
#[test]
fn takeover_by_shape() {
    let cases = cases();
    let mut steps = Vec::new();
    for (k, c) in cases.iter().enumerate() {
        steps.extend(case_steps(k as u64, c));
    }
    // The last: a branch left as the first case, moved by a proposal of
    // its own, its change closed, then proposed on with another title.
    let name = "bump-11";
    let tip = sha(0x111);
    let mine = sha(0x211);
    let again = sha(0x311);
    let left = shape(&tip, MESSAGE, OTHER_TREE, &[BASE]);
    steps.extend([
        Step::Hook(Hook::Leave),
        propose_step(name, Some(&left), &[]),
        tree_step(),
        compare_step(&tip, 1, 0),
        commit_step(&mine),
        branch_moved_step(name, &mine),
        opened_step(name, MESSAGE, opened(50, &mine)),
        pull_step(50, "OPEN", &mine, &bot_account(), &[]),
        closed_step(50),
        propose_step(
            name,
            Some(&own(&mine)),
            &[pull_node(50, "CLOSED", &mine, &own(&mine))],
        ),
        tree_step(),
        commit_step(&again),
        branch_moved_step(name, &again),
        opened_step(name, &format!("{MESSAGE}, again"), opened(51, &again)),
    ]);
    let (site, player) = host_site(steps, &[]);
    let mut h = writes(&site, Scope::Full);
    let (files, blobs) = fixture();
    let k = Cell::new(0u64);
    let mut leave = |_: &Left| {
        site.shared()
            .wire
            .hook(Hook::Leave, || Ok(()))
            .expect("the leave hook");
        let n = k.get();
        k.set(n + 1);
        Leftover {
            branch: branch(&format!("bump-{n}")),
            base: commit(BASE),
            into: branch("main"),
        }
    };
    ok_law(laws::code_host::takeover_by_shape(
        h.as_mut(),
        &files,
        &blobs,
        &mut leave,
    ));
    all_played(&player);
    assert_eq!(k.get(), 12);
}

/// A merge at a head the branch moved from, by the fixture's push, is
/// `Conflict(HeadMoved)` from the read before the merge, nothing sent.
#[test]
fn merge_at_a_moved_head_is_a_conflict() {
    let (before, after) = (sha(0xa1), sha(0xa2));
    let (site, player) = host_site(
        vec![
            change_step(3, "OPEN", "fix-3", &before),
            Step::Hook(Hook::Push),
            change_step(3, "OPEN", "fix-3", &after),
            pull_step(3, "OPEN", &after, &bot_account(), &[]),
            change_step(3, "OPEN", "fix-3", &after),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    ok_law(laws::code_host::merge_at_a_moved_head_is_a_conflict(
        h.as_mut(),
        no(3),
        &mut push(&site),
    ));
    all_played(&player);
}

/// A merge at `Proposed.head` merges; after a push it is a conflict.
#[test]
fn merge_at_the_proposed_head() {
    let (one, two, pushed) = (sha(0xc1), sha(0xc2), sha(0xc3));
    let mut steps = fresh("bump-1", &one, 1);
    steps.extend([
        pull_step(1, "OPEN", &one, &bot_account(), &[]),
        merge_step(1, &one, "squash", merged()),
        change_step(1, "MERGED", "bump-1", &one),
    ]);
    steps.extend(fresh("bump-2", &two, 2));
    steps.extend([
        Step::Hook(Hook::Push),
        pull_step(2, "OPEN", &pushed, &bot_account(), &[]),
    ]);
    let (site, player) = host_site(steps, &[]);
    let mut h = writes(&site, Scope::Full);
    let (_, blobs) = fixture();
    ok_law(laws::code_host::merge_at_the_proposed_head(
        h.as_mut(),
        &proposal("bump-1"),
        &proposal("bump-2"),
        &blobs,
        &mut push(&site),
    ));
    all_played(&player);
}

/// The same inputs answer the same change while it is open or merged;
/// after a close unmerged a new change opens on a fresh commit.
#[test]
fn a_closed_proposal_opens_anew() {
    let (first, fresh_commit) = (sha(0xc1), sha(0xc2));
    let mut steps = fresh("bump-1", &first, 1);
    steps.extend([
        propose_step(
            "bump-1",
            Some(&own(&first)),
            &[pull_node(1, "OPEN", &first, &own(&first))],
        ),
        tree_step(),
        pull_step(1, "OPEN", &first, &bot_account(), &[]),
        closed_step(1),
        propose_step(
            "bump-1",
            Some(&own(&first)),
            &[pull_node(1, "CLOSED", &first, &own(&first))],
        ),
        tree_step(),
        commit_step(&fresh_commit),
        branch_moved_step("bump-1", &fresh_commit),
        opened_step("bump-1", MESSAGE, opened(2, &fresh_commit)),
        change_step(2, "OPEN", "bump-1", &fresh_commit),
        pull_step(2, "OPEN", &fresh_commit, &bot_account(), &[]),
        merge_step(2, &fresh_commit, "squash", merged()),
        change_step(2, "MERGED", "bump-1", &fresh_commit),
        propose_step(
            "bump-1",
            Some(&own(&fresh_commit)),
            &[
                pull_node(2, "MERGED", &fresh_commit, &own(&fresh_commit)),
                pull_node(1, "CLOSED", &first, &own(&first)),
            ],
        ),
        tree_step(),
    ]);
    let (site, player) = host_site(steps, &[]);
    let mut h = writes(&site, Scope::Full);
    let (_, blobs) = fixture();
    ok_law(laws::code_host::a_closed_proposal_opens_anew(
        h.as_mut(),
        &proposal("bump-1"),
        &blobs,
    ));
    all_played(&player);
}

/// A way to merge this copy does not know is refused with nothing sent;
/// the site's way merges the repository's way.
#[test]
fn the_sites_way_merges_and_an_unknown_one_is_refused() {
    let head = sha(0xc1);
    let (site, player) = host_site(
        vec![
            change_step(3, "OPEN", "fix-3", &head),
            pull_step_way(3, "OPEN", &head, &bot_account(), &[], "REBASE"),
            merge_step(3, &head, "rebase", merged()),
            change_step(3, "MERGED", "fix-3", &head),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    ok_law(
        laws::code_host::the_sites_way_merges_and_an_unknown_one_is_refused(
            h.as_mut(),
            no(3),
            &commit(&head),
        ),
    );
    all_played(&player);
}

// ----- laws::scopes -----

fn tag() -> TagName {
    TagName::new("v1.3.0").expect("a tag")
}

fn new_release() -> NewRelease {
    NewRelease {
        tag: TagName::new("v1.2.0").expect("a tag"),
        title: "v1.2.0".to_owned(),
        notes: Body::Text(String::new()),
        draft: false,
        prerelease: false,
    }
}

/// What `tags_and_releases_nothing` reads after the refused tag and
/// release: neither is there.
fn nothing_tagged_or_released() -> Vec<Step> {
    vec![tag_step("v1.3.0", None), releases_step(&[])]
}

#[test]
fn an_agent_makes_no_file_write_and_no_push() {
    let (site, player) = host_site(vec![branch_step("bump-1", None)], &[Scope::Agent]);
    let mut h = writes(&site, Scope::Agent);
    let (_, blobs) = fixture();
    ok_law(laws::scopes::an_agent_makes_no_file_write_and_no_push(
        h.as_mut(),
        &proposal("bump-1"),
        &blobs,
    ));
    all_played(&player);
}

#[test]
fn an_agent_merges_tags_and_releases_nothing() {
    let head = sha(0xc1);
    let mut steps = vec![change_step(3, "OPEN", "fix-3", &head)];
    steps.extend(nothing_tagged_or_released());
    let (site, player) = host_site(steps, &[Scope::Agent]);
    let mut h = writes(&site, Scope::Agent);
    ok_law(laws::scopes::an_agent_merges_tags_and_releases_nothing(
        h.as_mut(),
        no(3),
        &commit(&head),
        &tag(),
        &new_release(),
    ));
    all_played(&player);
}

#[test]
fn a_cycle_merges_tags_and_releases_nothing() {
    let head = sha(0xc1);
    for scope in [Scope::Cycle, Scope::Session] {
        let mut steps = vec![change_step(3, "OPEN", "fix-3", &head)];
        steps.extend(nothing_tagged_or_released());
        let (site, player) = host_site(steps, &[scope]);
        let mut h = writes(&site, scope);
        ok_law(laws::scopes::a_cycle_merges_tags_and_releases_nothing(
            h.as_mut(),
            no(3),
            &commit(&head),
            &tag(),
            &new_release(),
        ));
        all_played(&player);
    }
}

#[test]
fn a_cycle_marks_closes_and_uploads_nothing() {
    let head = sha(0xc1);
    let on = Mark::Project(MarkName::new("area-docs").expect("a mark"));
    let off = Mark::Project(MarkName::new("area-web").expect("a mark"));
    let bytes = b"tarball".to_vec();
    let sum = sum_of(&bytes);
    let file = FileName::new("web.tar.gz").expect("a file name");
    let status_of = Status {
        name: "tehas/plugin".to_owned(),
        state: StatusState::Passed,
        about: "Fine.".to_owned(),
        link: None,
    };
    let at = commit(&head);
    for scope in [Scope::Cycle, Scope::CycleMerge, Scope::Session] {
        let (site, player) = host_site(
            vec![
                change_step(3, "OPEN", "fix-3", &head),
                change_step(3, "OPEN", "fix-3", &head),
                releases_step(&[release_json(77, "v1.3.0", true, "")]),
            ],
            &[scope],
        );
        let mut h = writes(&site, scope);
        let tag = tag();
        let refused = Refusals {
            no: no(3),
            on: &on,
            off: &off,
            at: &at,
            status: &status_of,
            upload: (&tag, &file, &sum),
        };
        ok_law(laws::scopes::a_cycle_marks_closes_and_uploads_nothing(
            h.as_mut(),
            &refused,
            &Files(vec![bytes.clone()]),
        ));
        all_played(&player);
    }
}

/// The merge grant covers a change the factory's account opened, by
/// tehas's one rule of `Ours`, and no other: the other's author is read
/// first, and the merge refused with nothing sent.
#[test]
fn a_cycle_with_the_merge_grant_merges_its_own_change() {
    let head = sha(0xc1);
    let mut steps = vec![
        pull_step(2, "OPEN", &head, &person(), &[]),
        change_step(2, "OPEN", "fix-2", &head),
        pull_step(1, "OPEN", &head, &bot_account(), &[]),
        merge_step(1, &head, "squash", merged()),
        change_step(1, "MERGED", "fix-1", &head),
    ];
    steps.extend(nothing_tagged_or_released());
    let (site, player) = host_site(steps, &[Scope::CycleMerge]);
    let mut h = writes(&site, Scope::CycleMerge);
    let at = commit(&head);
    ok_law(
        laws::scopes::a_cycle_with_the_merge_grant_merges_its_own_change(
            h.as_mut(),
            (no(1), &at),
            (no(2), &at),
            &tag(),
            &new_release(),
        ),
    );
    all_played(&player);
}

/// A bot account of the App's login and another id is not the factory's:
/// the merge grant does not cover its change.
#[test]
fn the_merge_grant_never_covers_a_spoofed_bot() {
    let head = sha(0xc1);
    let spoof = super::code_host_reads::who("Bot", "acme-industry", BOT + 1);
    let (site, player) = host_site(
        vec![pull_step(2, "OPEN", &head, &spoof, &[])],
        &[Scope::CycleMerge],
    );
    let mut h = writes(&site, Scope::CycleMerge);
    assert_eq!(
        h.merge(no(2), &CommitId::new(head).unwrap(), MergeHow::Squash),
        Err(tehas_ports::Outcome::Forbidden)
    );
    all_played(&player);
}
