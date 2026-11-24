//! Slice 10's code host writes over hand-made replays: the exact requests
//! each sends (method, path, JSON body), the read before a write, a write
//! done with nothing sent, a write that may have landed settled by a read
//! and never sent again, the refusals before any request, who may write,
//! and the site's read cache told of each write. A played site answers
//! only the next request its recording holds, so `all_played` pins every
//! request and their count. What builds the replays is shared with the
//! laws' tests (`laws_host_writes`).

use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use sha2::Digest;
use tehas_ports::{
    ALL_MAX, Actor, Blobs, Body, Branch, ChangeNo, CodeHostWrites, CommitId, FileName, Lost, Mark,
    MarkName, MarkerEdit, MergeHow, NewChange, NewRelease, Outcome, Passing, Proposal,
    ProposalPart, Refusal, ReleaseId, RepoPath, Scope, Secret, Sent, Sha256, Status, StatusState,
    Sum, TagName, Takeover, laws,
};

use super::super::code_host::recent::{release_path, releases_path};
use super::super::code_host::refs::{compare_path, tag_ref_path};
use super::super::code_host::{branch_question, change_query, change_vars};
use super::super::code_host_writes::written;
use super::super::code_host_writes::{Op, PROPOSE, PULL, ProposeAsk, PullAsk, UPLOADS, scope_may};
use super::super::marker_write;
use super::super::replay::{Heard, Player, Step};
use super::super::site::GitHub;
use super::super::wire::{Ask, Fault, Live, Wire, whole_url};
use super::super::words::mark_name;
use super::code_host_reads::who;
use super::issues::{WEB, all_played, fault, played, status};
use super::reads::{Q, ok};
use super::writes::{played_as, rest};
use super::writes_cache::{kept_read, open_step};
use super::{C, REPO_PATH};
use crate::Method;

pub(super) const BASE: &str = "3333333333333333333333333333333333333333";
pub(super) const OLD_BASE: &str = "3030303030303030303030303030303030303030";
pub(super) const MID: &str = "3131313131313131313131313131313131313131";
pub(super) const BASE_TREE: &str = "5555555555555555555555555555555555555555";
/// The tree of the base and the fixture's files: the proposal's own.
pub(super) const TREE: &str = "6666666666666666666666666666666666666666";
/// The tree of a branch another account left.
pub(super) const OTHER_TREE: &str = "7777777777777777777777777777777777777777";
/// The user id of the App's bot account the sites are given.
pub(super) const BOT: u64 = 909;
pub(super) const MESSAGE: &str = laws::code_host::MESSAGE;
/// The fixture's one file and its text.
pub(super) const FILE: &str = "VERSION";
pub(super) const TEXT: &str = "1.2.0\n";

/// A commit's sha, made of `n`.
pub(super) fn sha(n: u64) -> String {
    format!("{n:040x}")
}

pub(super) fn commit(s: &str) -> CommitId {
    CommitId::new(s).expect("a commit")
}

pub(super) fn branch(name: &str) -> Branch {
    Branch::new(name).expect("a branch")
}

pub(super) fn no(n: u64) -> ChangeNo {
    ChangeNo::new(n).expect("a change")
}

/// A text as JSON writes it.
pub(super) fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("a text")
}

/// The sum of `bytes`, as a caller names a file by it.
pub(super) fn sum_of(bytes: &[u8]) -> Sum {
    let hex: String = sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Sum {
        sha256: Sha256::new(hex).expect("a sum"),
        len: bytes.len() as u64,
    }
}

/// The caller's files, by sum.
pub(super) struct Files(pub(super) Vec<Vec<u8>>);

impl Blobs for Files {
    fn open(&self, sum: &Sum) -> Option<Box<dyn Read + '_>> {
        self.0
            .iter()
            .find(|b| sum_of(b) == *sum)
            .map(|b| Box::new(&b[..]) as Box<dyn Read>)
    }
}

/// A caller that gives the same bytes for any sum.
pub(super) struct Liar(pub(super) Vec<u8>);

impl Blobs for Liar {
    fn open(&self, _: &Sum) -> Option<Box<dyn Read + '_>> {
        Some(Box::new(&self.0[..]))
    }
}

/// The fixture's files: `VERSION` and the bytes the caller holds of it.
pub(super) fn fixture() -> (Vec<(RepoPath, Sum)>, Files) {
    let files = vec![(
        RepoPath::new(FILE).expect("a path"),
        sum_of(TEXT.as_bytes()),
    )];
    (files, Files(vec![TEXT.as_bytes().to_vec()]))
}

/// A proposal of the fixture's files on `name`, from `BASE` into `main`.
pub(super) fn proposal(name: &str) -> Proposal {
    let (files, _) = fixture();
    Proposal {
        base: commit(BASE),
        branch: branch(name),
        files,
        message: MESSAGE.to_owned(),
        change: NewChange {
            head: branch(name),
            base: branch("main"),
            title: MESSAGE.to_owned(),
            body: Body::Text("A bump.".to_owned()),
            draft: false,
            closes: Vec::new(),
        },
        takeover: Takeover::SameShape {
            message: MESSAGE.to_owned(),
        },
    }
}

/// A site that plays `steps`, with the factory's token kept for `scopes`
/// beside the full one, given the bot account's id.
pub(super) fn host_site(steps: Vec<Step>, scopes: &[Scope]) -> (Arc<GitHub>, Arc<Player>) {
    let (site, player) = played_as(steps, scopes);
    site.shared().learn_bot(BOT);
    (site, player)
}

pub(super) fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

/// The code host's writes handle of `site` for the factory in `scope`,
/// by the site's route.
pub(super) fn writes(site: &GitHub, scope: Scope) -> Box<dyn CodeHostWrites + Send> {
    site.code_host_writes_until(&Actor::Ours(scope), C, soon())
        .expect("a writes handle")
}

// ----- GitHub's answers, in its shapes -----

/// A commit as the proposal's question gives it.
pub(super) fn shape(oid: &str, message: &str, tree: &str, parents: &[&str]) -> String {
    let nodes: Vec<String> = parents
        .iter()
        .map(|p| format!(r#"{{"oid":"{p}"}}"#))
        .collect();
    format!(
        r#"{{"oid":"{oid}","message":{},"tree":{{"oid":"{tree}"}},"parents":{{"totalCount":{},"nodes":[{}]}}}}"#,
        quoted(message),
        parents.len(),
        nodes.join(",")
    )
}

/// The proposal's own commit: on the base, of its tree and message.
pub(super) fn own(oid: &str) -> String {
    shape(oid, &written(MESSAGE), TREE, &[BASE])
}

/// A pull request from the branch into `main`, of the proposal's title
/// and body, as the proposal's question gives it, with its one commit.
pub(super) fn pull_node(n: u64, state: &str, head: &str, one: &str) -> String {
    pull_node_into(n, state, head, one, "main")
}

/// A pull request as `pull_node`, into `base`.
pub(super) fn pull_node_into(n: u64, state: &str, head: &str, one: &str, base: &str) -> String {
    format!(
        r#"{{"number":{n},"state":"{state}","isCrossRepository":false,"headRefOid":"{head}","baseRefName":"{base}","title":{},"body":"A bump.","url":"{WEB}/pull/{n}","commits":{{"totalCount":1,"nodes":[{{"commit":{one}}}]}}}}"#,
        quoted(MESSAGE)
    )
}

/// The proposal's question of `name`, and its answer: the branch's head
/// commit, if any, and the pull requests from it, newest first.
pub(super) fn propose_step(name: &str, tip: Option<&str>, pulls: &[String]) -> Step {
    let ask = ProposeAsk {
        owner: "acme",
        name: "web",
        qualified: format!("refs/heads/{name}"),
        branch: name,
        base: BASE,
    };
    let tip = tip.map_or("null".to_owned(), |t| format!(r#"{{"target":{t}}}"#));
    let answer = format!(
        r#"{{"data":{{"repository":{{"ref":{tip},"base":{{"oid":"{BASE}","tree":{{"oid":"{BASE_TREE}"}}}},"pullRequests":{{"totalCount":{},"nodes":[{}]}}}}}}}}"#,
        pulls.len(),
        pulls.join(",")
    );
    Q::ask(PROPOSE, &ask).step(ok(&answer))
}

/// The tree of the base and the fixture's files made.
pub(super) fn tree_step() -> Step {
    rest(
        "POST",
        format!("{REPO_PATH}/git/trees"),
        Some(
            json!({
                "base_tree": BASE_TREE,
                "tree": [{ "path": FILE, "mode": "100644", "type": "blob", "content": TEXT }],
            })
            .to_string(),
        ),
        status(201, &format!(r#"{{"sha":"{TREE}"}}"#)),
    )
}

/// The proposal's commit made, answered `c`.
pub(super) fn commit_step(c: &str) -> Step {
    rest(
        "POST",
        format!("{REPO_PATH}/git/commits"),
        Some(json!({ "message": written(MESSAGE), "tree": TREE, "parents": [BASE] }).to_string()),
        status(
            201,
            &format!(r#"{{"sha":"{c}","tree":{{"sha":"{TREE}"}},"parents":[{{"sha":"{BASE}"}}]}}"#),
        ),
    )
}

/// Branch `name` made at `c`, answered `answer`.
pub(super) fn branch_made_step(name: &str, c: &str, answer: Heard) -> Step {
    rest(
        "POST",
        format!("{REPO_PATH}/git/refs"),
        Some(json!({ "ref": format!("refs/heads/{name}"), "sha": c }).to_string()),
        answer,
    )
}

/// A ref's answer: at `c`.
pub(super) fn ref_at(c: &str) -> String {
    format!(r#"{{"ref":"refs/heads/x","object":{{"sha":"{c}"}}}}"#)
}

/// Branch `name` moved to `c`, with force.
pub(super) fn branch_moved_step(name: &str, c: &str) -> Step {
    rest(
        "PATCH",
        format!("{REPO_PATH}/git/refs/heads/{name}"),
        Some(json!({ "sha": c, "force": true }).to_string()),
        ok(&ref_at(c)),
    )
}

/// The pull request of a proposal on `name` titled `title` opened,
/// answered `answer`.
pub(super) fn opened_step(name: &str, title: &str, answer: Heard) -> Step {
    rest(
        "POST",
        format!("{REPO_PATH}/pulls"),
        Some(
            json!({ "title": title, "head": name, "base": "main", "body": "A bump.", "draft": false })
                .to_string(),
        ),
        answer,
    )
}

/// GitHub's answer to a pull request `n` opened at `c`.
pub(super) fn opened(n: u64, c: &str) -> Heard {
    status(
        201,
        &format!(r#"{{"number":{n},"html_url":"{WEB}/pull/{n}","head":{{"sha":"{c}"}}}}"#),
    )
}

/// The compare of `tip` to `BASE`: `ahead` commits past the base, `behind`
/// of the base's not on it.
pub(super) fn compare_step(tip: &str, ahead: u64, behind: u64) -> Step {
    let status_word = match (ahead, behind) {
        (0, 0) => "identical",
        (_, 0) => "ahead",
        (0, _) => "behind",
        _ => "diverged",
    };
    Q::Get(compare_path("acme", "web", &commit(BASE), &commit(tip))).step(ok(&format!(
        r#"{{"status":"{status_word}","ahead_by":{ahead},"behind_by":{behind},"total_commits":{ahead},"commits":[]}}"#
    )))
}

/// The steps of a fresh proposal on `name`: no branch, no pull request;
/// made at `c`, opened as `n`.
pub(super) fn fresh(name: &str, c: &str, n: u64) -> Vec<Step> {
    vec![
        propose_step(name, None, &[]),
        tree_step(),
        commit_step(c),
        branch_made_step(name, c, status(201, &ref_at(c))),
        opened_step(name, MESSAGE, opened(n, c)),
    ]
}

/// The branch question of `name` and its answer: at `at`, or no branch.
pub(super) fn branch_step(name: &str, at: Option<&str>) -> Step {
    let b = branch(name);
    let (query, ask) = branch_question("acme", "web", &b);
    let found = at.map_or("null".to_owned(), |c| {
        format!(r#"{{"target":{{"oid":"{c}"}}}}"#)
    });
    Q::ask(query, &ask).step(ok(&format!(
        r#"{{"data":{{"repository":{{"ref":{found}}}}}}}"#
    )))
}

/// The read before a write on pull request `n`: its state, head, author
/// and labels, the repository merging `way` by default.
pub(super) fn pull_step(n: u64, state: &str, head: &str, author: &str, labels: &[&str]) -> Step {
    pull_step_way(n, state, head, author, labels, "MERGE")
}

pub(super) fn pull_step_way(
    n: u64,
    state: &str,
    head: &str,
    author: &str,
    labels: &[&str],
    way: &str,
) -> Step {
    let ask = PullAsk {
        owner: "acme",
        name: "web",
        number: n,
    };
    let labels: Vec<String> = labels
        .iter()
        .map(|l| format!(r#"{{"name":{}}}"#, quoted(l)))
        .collect();
    let answer = format!(
        r#"{{"data":{{"repository":{{"viewerDefaultMergeMethod":"{way}","pullRequest":{{"number":{n},"state":"{state}","title":"Change {n}","body":"Words.","url":"{WEB}/pull/{n}","headRefOid":"{head}","isDraft":false,"author":{author},"labels":{{"totalCount":{},"nodes":[{}]}}}}}}}}}}"#,
        labels.len(),
        labels.join(",")
    );
    Q::ask(PULL, &ask).step(ok(&answer))
}

/// The factory's bot account, as GraphQL names it.
pub(super) fn bot_account() -> String {
    who("Bot", "acme-industry", BOT)
}

/// A person's account.
pub(super) fn person() -> String {
    who("User", "Octo-Person", 101)
}

/// A list with nothing in it, as the change's read gives one.
fn none() -> String {
    r#"{"totalCount":0,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[]}"#.to_owned()
}

/// The change's whole read of pull request `n` (`CodeHost::change`), in
/// `state`, from `head_ref` at `head`.
pub(super) fn change_step(n: u64, state: &str, head_ref: &str, head: &str) -> Step {
    let merged = state == "MERGED";
    let closed = state != "OPEN";
    let (merged_at, merge_commit) = if merged {
        (
            r#""2026-11-21T12:00:00Z""#,
            r#"{"oid":"4444444444444444444444444444444444444444"}"#,
        )
    } else {
        ("null", "null")
    };
    let closed_at = if closed {
        r#""2026-11-21T12:00:00Z""#
    } else {
        "null"
    };
    let node = format!(
        r#"{{"number":{n},"title":"Change {n}","body":"A bump.","state":"{state}","isDraft":false,"isCrossRepository":false,"headRefName":"{head_ref}","headRefOid":"{head}","baseRefName":"main","baseRefOid":"{BASE}","createdAt":"2026-11-19T08:00:00Z","updatedAt":"2026-11-22T08:00:00Z","mergedAt":{merged_at},"closedAt":{closed_at},"lastEditedAt":null,"editor":null,"additions":1,"deletions":1,"changedFiles":1,"mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","url":"{WEB}/pull/{n}","authorAssociation":"MEMBER","author":{},"mergedBy":null,"mergeCommit":{merge_commit},"labels":{{"totalCount":0,"nodes":[]}},"closingIssuesReferences":{{"totalCount":0,"nodes":[]}},"files":{},"reviews":{},"comments":{}}}"#,
        bot_account(),
        none(),
        none(),
        none()
    );
    let answer =
        format!(r#"{{"data":{{"repository":{{"databaseId":4242,"pullRequest":{node}}}}}}}"#);
    Q::ask(&change_query(), &change_vars("acme", "web", no(n), ALL_MAX)).step(ok(&answer))
}

/// The close of pull request `n`, answered closed.
pub(super) fn closed_step(n: u64) -> Step {
    rest(
        "PATCH",
        format!("{REPO_PATH}/pulls/{n}"),
        Some(json!({ "state": "closed" }).to_string()),
        ok(r#"{"state":"closed"}"#),
    )
}

/// The merge of pull request `n` at `head` the way `how`, answered.
pub(super) fn merge_step(n: u64, head: &str, how: &str, answer: Heard) -> Step {
    rest(
        "PUT",
        format!("{REPO_PATH}/pulls/{n}/merge"),
        Some(json!({ "sha": head, "merge_method": how }).to_string()),
        answer,
    )
}

/// GitHub's answer to a merge made.
pub(super) fn merged() -> Heard {
    ok(r#"{"merged":true,"sha":"4444444444444444444444444444444444444444"}"#)
}

/// The read of tag `name`: at `at`, or none.
pub(super) fn tag_step(name: &str, at: Option<&str>) -> Step {
    let t = TagName::new(name).expect("a tag");
    let answer = match at {
        Some(c) => ok(&format!(
            r#"{{"ref":"refs/tags/{name}","object":{{"type":"commit","sha":"{c}"}}}}"#
        )),
        None => status(404, r#"{"message":"Not Found"}"#),
    };
    Q::Get(tag_ref_path("acme", "web", &t)).step(answer)
}

/// A release as GitHub's REST answers it.
pub(super) fn release_json(id: u64, tag: &str, draft: bool, assets: &str) -> String {
    let published = if draft {
        "null"
    } else {
        r#""2026-11-21T12:00:00Z""#
    };
    format!(
        r#"{{"id":{id},"tag_name":"{tag}","name":"{tag}","draft":{draft},"prerelease":false,"published_at":{published},"body":"","html_url":"{WEB}/releases/tag/{tag}","assets":[{assets}]}}"#
    )
}

/// The first page of the project's releases, holding `releases`.
pub(super) fn releases_step(releases: &[String]) -> Step {
    Q::Get(releases_path("acme", "web", 100, 1)).step(ok(&format!("[{}]", releases.join(","))))
}

/// Release `id` read by its id.
pub(super) fn release_step(id: u64, answer: String) -> Step {
    Q::Get(release_path("acme", "web", id)).step(ok(&answer))
}

pub(super) fn maybe_lost() -> Outcome {
    Outcome::Unavailable {
        why: Passing::Unreachable,
        sent: Sent::Maybe,
    }
}

// ----- propose -----

/// Pressed twice, a proposal answers the open pull request: the second
/// press reads, makes its tree to tell its own commit, and opens nothing.
#[test]
fn propose_pressed_twice_answers_the_open_pull_request() {
    let c = sha(0xc1);
    let mut steps = fresh("bump-1", &c, 7);
    steps.push(propose_step(
        "bump-1",
        Some(&own(&c)),
        &[pull_node(7, "OPEN", &c, &own(&c))],
    ));
    steps.push(tree_step());
    let (site, player) = host_site(steps, &[]);
    let mut h = writes(&site, Scope::Full);
    let (_, files) = fixture();
    let p = proposal("bump-1");
    let first = h.propose(&p, &files).expect("the proposal");
    let again = h.propose(&p, &files).expect("the proposal again");
    all_played(&player);
    assert_eq!(first, again);
    assert_eq!(first.change.id, no(7));
    assert_eq!(first.head, commit(&c));
}

/// An open pull request from the branch of anything else is
/// `Refused(Exists)`, whatever the takeover. Its commit is on the base
/// with the proposal's message, so only its tree tells it: the tree is
/// made, and nothing more.
#[test]
fn an_open_pull_request_of_another_commit_is_refused() {
    let tip = sha(0xd1);
    let theirs = shape(&tip, MESSAGE, OTHER_TREE, &[BASE]);
    let (site, player) = host_site(
        vec![
            propose_step(
                "bump-1",
                Some(&theirs),
                &[pull_node(9, "OPEN", &tip, &theirs)],
            ),
            tree_step(),
        ],
        &[],
    );
    let (_, files) = fixture();
    let answer = writes(&site, Scope::Full).propose(&proposal("bump-1"), &files);
    all_played(&player);
    let stop = answer.expect_err("refused").stopped;
    assert_eq!(
        stop,
        Some((ProposalPart::Branch, Outcome::Refused(Refusal::Exists)))
    );
}

/// An open pull request the read alone tells is not the proposal's is
/// `Refused(Exists)` with nothing sent: its commit of another message, or
/// the proposal's own commit in a pull request into another base.
#[test]
fn an_open_pull_request_the_read_rules_out_is_refused_with_nothing_sent() {
    let (tip, c) = (sha(0xd2), sha(0xc3));
    let theirs = shape(&tip, "Another change", TREE, &[BASE]);
    let (site, player) = host_site(
        vec![
            propose_step(
                "bump-1",
                Some(&theirs),
                &[pull_node(9, "OPEN", &tip, &theirs)],
            ),
            propose_step(
                "bump-2",
                Some(&own(&c)),
                &[pull_node_into(10, "OPEN", &c, &own(&c), "release")],
            ),
        ],
        &[],
    );
    let (_, files) = fixture();
    let mut h = writes(&site, Scope::Full);
    for name in ["bump-1", "bump-2"] {
        let stop = h
            .propose(&proposal(name), &files)
            .expect_err("refused")
            .stopped;
        assert_eq!(
            stop,
            Some((ProposalPart::Branch, Outcome::Refused(Refusal::Exists))),
            "{name}"
        );
    }
    all_played(&player);
}

/// A branch that cannot be the proposal's own, with no pull request that
/// could answer, is refused by `Takeover::Never` with nothing sent.
#[test]
fn a_branch_never_taken_over_is_refused_with_nothing_sent() {
    let tip = sha(0xd3);
    let theirs = shape(&tip, "Another change", OTHER_TREE, &[BASE]);
    let (site, player) = host_site(vec![propose_step("bump-1", Some(&theirs), &[])], &[]);
    let (_, files) = fixture();
    let p = Proposal {
        takeover: Takeover::Never,
        ..proposal("bump-1")
    };
    let stop = writes(&site, Scope::Full)
        .propose(&p, &files)
        .expect_err("refused")
        .stopped;
    all_played(&player);
    assert_eq!(
        stop,
        Some((ProposalPart::Branch, Outcome::Refused(Refusal::Exists)))
    );
}

/// GitHub gives a commit's message back without its last line end. The
/// proposal's own commit is still told: pressed twice, the open pull
/// request; merged, the merged one; a branch at it with no pull request
/// gets its pull request.
#[test]
fn githubs_message_without_its_line_end_is_still_the_proposals_own() {
    let as_github = |c: &str| shape(c, MESSAGE, TREE, &[BASE]);
    let (one, two, three) = (sha(0xe1), sha(0xe2), sha(0xe3));
    let (site, player) = host_site(
        vec![
            propose_step(
                "bump-1",
                Some(&as_github(&one)),
                &[pull_node(7, "OPEN", &one, &as_github(&one))],
            ),
            tree_step(),
            propose_step(
                "bump-2",
                None,
                &[pull_node(8, "MERGED", &two, &as_github(&two))],
            ),
            tree_step(),
            propose_step("bump-3", Some(&as_github(&three)), &[]),
            tree_step(),
            opened_step("bump-3", MESSAGE, opened(9, &three)),
        ],
        &[],
    );
    let (_, files) = fixture();
    let mut h = writes(&site, Scope::Full);
    for (name, n, c) in [
        ("bump-1", 7, &one),
        ("bump-2", 8, &two),
        ("bump-3", 9, &three),
    ] {
        let got = h.propose(&proposal(name), &files).expect(name);
        assert_eq!(got.change.id, no(n), "{name}");
        assert_eq!(got.head, commit(c), "{name}");
    }
    all_played(&player);
}

/// A pull request that may have been opened is looked for by the new
/// commit, never asked again: not found, the proposal stops at the change
/// with the commit and the branch done.
#[test]
fn a_pull_request_that_may_have_opened_is_settled_by_a_read() {
    let c = sha(0xc1);
    let mut steps = fresh("bump-1", &c, 7);
    steps.pop();
    steps.push(opened_step("bump-1", MESSAGE, fault(Fault::Lost)));
    steps.push(propose_step("bump-1", Some(&own(&c)), &[]));
    // Seen opened the second time.
    steps.extend(fresh("bump-2", &c, 8).into_iter().take(4));
    steps.push(opened_step("bump-2", MESSAGE, fault(Fault::Late)));
    steps.push(propose_step(
        "bump-2",
        Some(&own(&c)),
        &[pull_node(8, "OPEN", &c, &own(&c))],
    ));
    let (site, player) = host_site(steps, &[]);
    let mut h = writes(&site, Scope::Full);
    let (_, files) = fixture();
    let lost = h.propose(&proposal("bump-1"), &files).expect_err("stopped");
    assert_eq!(lost.done, vec![ProposalPart::Commit, ProposalPart::Branch]);
    assert_eq!(lost.stopped, Some((ProposalPart::Change, maybe_lost())));
    let seen = h.propose(&proposal("bump-2"), &files).expect("seen opened");
    assert_eq!(seen.change.id, no(8));
    all_played(&player);
}

/// A branch GitHub says is there when made is read: made by another since
/// the read, `Refused(Exists)`; at the new commit, done.
#[test]
fn a_branch_made_since_the_read_is_refused_and_one_at_the_commit_is_done() {
    let c = sha(0xc1);
    let exists = status(422, r#"{"message":"Reference already exists"}"#);
    let mut steps = fresh("bump-1", &c, 7);
    steps.truncate(3);
    steps.push(branch_made_step("bump-1", &c, exists.clone()));
    steps.push(branch_step("bump-1", Some(&sha(0xee))));
    steps.extend(fresh("bump-2", &c, 8).into_iter().take(3));
    steps.push(branch_made_step("bump-2", &c, exists));
    steps.push(branch_step("bump-2", Some(&c)));
    steps.push(opened_step("bump-2", MESSAGE, opened(8, &c)));
    let (site, player) = host_site(steps, &[]);
    let mut h = writes(&site, Scope::Full);
    let (_, files) = fixture();
    let raced = h.propose(&proposal("bump-1"), &files).expect_err("raced");
    assert_eq!(raced.done, vec![ProposalPart::Commit]);
    assert_eq!(
        raced.stopped,
        Some((ProposalPart::Branch, Outcome::Refused(Refusal::Exists)))
    );
    let made = h.propose(&proposal("bump-2"), &files).expect("made");
    assert_eq!(made.change.id, no(8));
    all_played(&player);
}

/// Refused before any request: a takeover this copy does not know, a
/// file whose bytes do not match its sum or that the caller does not hold,
/// a change whose head is not the branch, a summed text.
#[test]
fn a_proposal_is_refused_before_any_request() {
    let (site, player) = host_site(Vec::new(), &[]);
    let mut h = writes(&site, Scope::Full);
    let (_, files) = fixture();
    let invalid = Some((ProposalPart::Branch, Outcome::Refused(Refusal::Invalid)));
    let mut unknown = proposal("bump-1");
    unknown.takeover = Takeover::Unknown;
    let mut other_bytes = proposal("bump-1");
    other_bytes.files[0].1 = sum_of(b"2.0.0\n");
    let mut head = proposal("bump-1");
    head.change.head = branch("elsewhere");
    let mut summed = proposal("bump-1");
    summed.change.body = Body::Summed(sum_of(b"A bump."));
    for p in [unknown, other_bytes, head, summed] {
        let a = h.propose(&p, &files).expect_err("refused");
        assert!(a.done.is_empty());
        assert_eq!(a.stopped, invalid, "{p:?}");
    }
    // Bytes of the right length and another sum.
    let a = h
        .propose(&proposal("bump-1"), &Liar(b"1.2.1\n".to_vec()))
        .expect_err("refused");
    assert_eq!(a.stopped, invalid);
    all_played(&player);
}

/// Who may propose: the factory's full, cycle, merge-granted cycle and
/// session scopes; never an agent, a reader or a files token.
#[test]
fn who_may_write_is_tehas_ports_rule() {
    use Op::*;
    let every = [
        Propose,
        OpenChange,
        EditChange,
        MarkChange,
        UnmarkChange,
        CommentChange,
        CloseChange,
        Merge,
        Tag,
        SetStatus,
        NewRelease,
        Upload,
        PublishRelease,
    ];
    for op in every {
        assert!(scope_may(Scope::Full, op), "{op:?}");
        assert!(!scope_may(Scope::Read, op), "{op:?}");
        assert!(!scope_may(Scope::Files, op), "{op:?}");
        assert!(!scope_may(Scope::Unknown, op), "{op:?}");
    }
    let agent = [
        OpenChange,
        EditChange,
        MarkChange,
        UnmarkChange,
        CommentChange,
        CloseChange,
    ];
    let cycle = [Propose, OpenChange, EditChange, CommentChange];
    for op in every {
        assert_eq!(scope_may(Scope::Agent, op), agent.contains(&op), "{op:?}");
        assert_eq!(scope_may(Scope::Cycle, op), cycle.contains(&op), "{op:?}");
        assert_eq!(scope_may(Scope::Session, op), cycle.contains(&op), "{op:?}");
        assert_eq!(
            scope_may(Scope::CycleMerge, op),
            cycle.contains(&op) || op == Merge,
            "{op:?}"
        );
    }
}

// ----- merge -----

#[test]
fn a_merge_sends_the_head_and_reads_githubs_409_and_405() {
    let head = sha(0xc1);
    let (site, player) = host_site(
        vec![
            pull_step(3, "OPEN", &head, &bot_account(), &[]),
            merge_step(
                3,
                &head,
                "merge",
                status(409, r#"{"message":"Head branch was modified."}"#),
            ),
            pull_step(3, "OPEN", &head, &bot_account(), &[]),
            merge_step(
                3,
                &head,
                "squash",
                status(405, r#"{"message":"Pull Request is not mergeable"}"#),
            ),
            pull_step(3, "OPEN", &head, &bot_account(), &[]),
            merge_step(3, &head, "rebase", merged()),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    let at = commit(&head);
    assert_eq!(
        h.merge(no(3), &at, MergeHow::Merge),
        Err(Outcome::Conflict(Lost::HeadMoved))
    );
    assert_eq!(
        h.merge(no(3), &at, MergeHow::Squash),
        Err(Outcome::Refused(Refusal::NotMergeable))
    );
    assert_eq!(h.merge(no(3), &at, MergeHow::Rebase), Ok(()));
    all_played(&player);
}

/// `MergeHow::Site` is the way GitHub says the repository merges by
/// default; a word it may add later is no guess, with nothing sent.
#[test]
fn the_sites_way_is_the_repositorys_default() {
    let head = sha(0xc1);
    let (site, player) = host_site(
        vec![
            pull_step_way(3, "OPEN", &head, &bot_account(), &[], "SQUASH"),
            merge_step(3, &head, "squash", merged()),
            pull_step_way(4, "OPEN", &head, &bot_account(), &[], "FAST_FORWARD"),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    assert_eq!(h.merge(no(3), &commit(&head), MergeHow::Site), Ok(()));
    assert_eq!(
        h.merge(no(4), &commit(&head), MergeHow::Site),
        Err(Outcome::Unread(tehas_ports::Unread::Malformed))
    );
    all_played(&player);
}

/// A merge that may have landed is read again: merged, it is done; still
/// open, the outcome stays, and the merge is not sent again. Merged at
/// that head already is done with nothing sent.
#[test]
fn a_merge_that_may_have_landed_is_settled_by_a_read() {
    let head = sha(0xc1);
    let (site, player) = host_site(
        vec![
            pull_step(3, "OPEN", &head, &bot_account(), &[]),
            merge_step(3, &head, "merge", fault(Fault::Lost)),
            pull_step(3, "MERGED", &head, &bot_account(), &[]),
            pull_step(4, "OPEN", &head, &bot_account(), &[]),
            merge_step(4, &head, "merge", status(502, "")),
            pull_step(4, "OPEN", &head, &bot_account(), &[]),
            pull_step(3, "MERGED", &head, &bot_account(), &[]),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    let at = commit(&head);
    assert_eq!(h.merge(no(3), &at, MergeHow::Merge), Ok(()));
    assert_eq!(
        h.merge(no(4), &at, MergeHow::Merge),
        Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe
        })
    );
    assert_eq!(h.merge(no(3), &at, MergeHow::Merge), Ok(()));
    all_played(&player);
}

// ----- tag -----

#[test]
fn a_tag_on_the_same_commit_is_done_and_on_another_a_conflict() {
    let at = sha(0xc1);
    let (site, player) = host_site(
        vec![
            tag_step("v1.2.0", Some(&at)),
            tag_step("v1.2.0", Some(&sha(0xc2))),
            tag_step("v1.3.0", None),
            rest(
                "POST",
                format!("{REPO_PATH}/git/refs"),
                Some(json!({ "ref": "refs/tags/v1.3.0", "sha": at }).to_string()),
                status(
                    201,
                    &format!(r#"{{"ref":"refs/tags/v1.3.0","object":{{"sha":"{at}"}}}}"#),
                ),
            ),
            tag_step("v1.4.0", None),
            rest(
                "POST",
                format!("{REPO_PATH}/git/refs"),
                Some(json!({ "ref": "refs/tags/v1.4.0", "sha": at }).to_string()),
                status(422, r#"{"message":"Reference already exists"}"#),
            ),
            tag_step("v1.4.0", Some(&at)),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    let tag = |n: &str| TagName::new(n).unwrap();
    assert_eq!(h.tag(&tag("v1.2.0"), &commit(&at)), Ok(()));
    assert_eq!(
        h.tag(&tag("v1.2.0"), &commit(&at)),
        Err(Outcome::Conflict(Lost::Elsewhere))
    );
    assert_eq!(h.tag(&tag("v1.3.0"), &commit(&at)), Ok(()));
    // Made since the read, on the same commit: done.
    assert_eq!(h.tag(&tag("v1.4.0"), &commit(&at)), Ok(()));
    all_played(&player);
}

// ----- a change's talk, marks and state -----

#[test]
fn a_change_is_opened_closed_and_marked_once() {
    let head = sha(0xc1);
    let label = mark_name(&Mark::Project(MarkName::new("area-docs").unwrap()));
    let new = NewChange {
        head: branch("fix-1"),
        base: branch("main"),
        title: "Fix it".to_owned(),
        body: Body::Text("Mends it.".to_owned()),
        draft: true,
        closes: vec![tehas_ports::BlueprintNo::new(7).unwrap()],
    };
    let (site, player) = host_site(
        vec![
            rest(
                "POST",
                format!("{REPO_PATH}/pulls"),
                Some(
                    json!({ "title": "Fix it", "head": "fix-1", "base": "main", "body": "Mends it.\n\nCloses #7", "draft": true })
                        .to_string(),
                ),
                opened(5, &head),
            ),
            pull_step(5, "OPEN", &head, &bot_account(), &[]),
            rest(
                "POST",
                format!("{REPO_PATH}/issues/5/labels"),
                Some(json!({ "labels": [label.clone()] }).to_string()),
                ok(&json!([{ "name": label.clone() }]).to_string()),
            ),
            pull_step(5, "OPEN", &head, &bot_account(), &[&label]),
            pull_step(5, "OPEN", &head, &bot_account(), &[&label]),
            rest(
                "DELETE",
                format!("{REPO_PATH}/issues/5/labels/area-docs"),
                None,
                ok("[]"),
            ),
            pull_step(5, "OPEN", &head, &bot_account(), &[]),
            pull_step(5, "OPEN", &head, &bot_account(), &[]),
            closed_step(5),
            pull_step(5, "CLOSED", &head, &bot_account(), &[]),
            pull_step(6, "MERGED", &head, &bot_account(), &[]),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    let mark = Mark::Project(MarkName::new("area-docs").unwrap());
    let posted = h.open_change(&new).expect("opened");
    assert_eq!(posted.id, no(5));
    h.mark_change(no(5), &mark).expect("marked");
    // On already: done with nothing sent.
    h.mark_change(no(5), &mark).expect("marked once");
    h.unmark_change(no(5), &mark).expect("unmarked");
    h.unmark_change(no(5), &mark).expect("off already");
    h.close_change(no(5)).expect("closed");
    h.close_change(no(5)).expect("closed once");
    assert_eq!(
        h.close_change(no(6)),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    all_played(&player);
}

/// A comment goes with its markers beside it; an edit keeps the closing
/// lines and changes only what it names; nothing changing sends nothing.
#[test]
fn a_change_is_commented_on_and_edited() {
    let head = sha(0xc1);
    let body_with = "Old words.\n\nCloses #7";
    let pull_with_body = |body: &str| {
        let ask = PullAsk {
            owner: "acme",
            name: "web",
            number: 5,
        };
        let answer = format!(
            r#"{{"data":{{"repository":{{"viewerDefaultMergeMethod":"MERGE","pullRequest":{{"number":5,"state":"OPEN","title":"Fix it","body":{},"url":"{WEB}/pull/5","headRefOid":"{head}","isDraft":false,"author":null,"labels":{{"totalCount":0,"nodes":[]}}}}}}}}}}"#,
            quoted(body)
        );
        Q::ask(PULL, &ask).step(ok(&answer))
    };
    let (site, player) = host_site(
        vec![
            pull_step(5, "OPEN", &head, &bot_account(), &[]),
            rest(
                "POST",
                format!("{REPO_PATH}/issues/5/comments"),
                Some(json!({ "body": "Looks fine." }).to_string()),
                status(
                    201,
                    &format!(r#"{{"id":91,"html_url":"{WEB}/pull/5#issuecomment-91"}}"#),
                ),
            ),
            pull_with_body(body_with),
            rest(
                "PATCH",
                format!("{REPO_PATH}/pulls/5"),
                Some(
                    json!({ "title": "Fix it now", "body": "New words.\n\nCloses #7" }).to_string(),
                ),
                ok(&format!(
                    r#"{{"title":"Fix it now","body":"New words.\n\nCloses #7","html_url":"{WEB}/pull/5"}}"#
                )),
            ),
            pull_with_body(body_with),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    let posted = h
        .comment_change(no(5), "Looks fine.", &[])
        .expect("commented");
    assert_eq!(posted.id.as_str(), "91");
    let link = h
        .edit_change(
            no(5),
            Some("Fix it now"),
            Some("New words."),
            &MarkerEdit::default(),
        )
        .expect("edited");
    assert_eq!(link.as_str(), format!("{WEB}/pull/5"));
    // The same title and text: nothing sent.
    h.edit_change(no(5), Some("Fix it"), None, &MarkerEdit::default())
        .expect("nothing to edit");
    all_played(&player);
}

#[test]
fn a_status_is_posted_once_with_its_line_cut_to_what_github_keeps() {
    let at = sha(0xc1);
    let long = "x".repeat(150);
    let (site, player) = host_site(
        vec![rest(
            "POST",
            format!("{REPO_PATH}/statuses/{at}"),
            Some(
                json!({ "state": "failure", "context": "tehas/plugin", "description": "x".repeat(140) })
                    .to_string(),
            ),
            status(201, r#"{"state":"failure","context":"tehas/plugin"}"#),
        )],
        &[],
    );
    let status_of = Status {
        name: "tehas/plugin".to_owned(),
        state: StatusState::Failed,
        about: long,
        link: None,
    };
    writes(&site, Scope::Full)
        .set_status(&commit(&at), &status_of)
        .expect("posted");
    all_played(&player);
}

// ----- releases -----

#[test]
fn a_release_is_made_once_its_file_uploaded_once_and_published_once() {
    let tag = TagName::new("v1.3.0").unwrap();
    let file = FileName::new("web.tar.gz").unwrap();
    let bytes = b"tarball".to_vec();
    let sum = sum_of(&bytes);
    let asset = r#"{"name":"web.tar.gz","size":7}"#;
    let (site, player) = host_site(
        vec![
            tag_step("v1.3.0", Some(&sha(0xc1))),
            releases_step(&[]),
            rest(
                "POST",
                format!("{REPO_PATH}/releases"),
                Some(
                    json!({ "tag_name": "v1.3.0", "name": "v1.3.0", "body": "What changed.", "draft": true, "prerelease": false })
                        .to_string(),
                ),
                status(201, &release_json(77, "v1.3.0", true, "")),
            ),
            // The same tag again: the same release, nothing made.
            tag_step("v1.3.0", Some(&sha(0xc1))),
            releases_step(&[release_json(77, "v1.3.0", true, "")]),
            release_step(77, release_json(77, "v1.3.0", true, "")),
            rest(
                "POST",
                format!("{UPLOADS}{}/assets?name=web.tar.gz", release_path("acme", "web", 77)),
                Some(format!("<7 bytes, sha-256 {}>", sum.sha256.as_str())),
                status(201, asset),
            ),
            release_step(77, release_json(77, "v1.3.0", true, asset)),
            release_step(77, release_json(77, "v1.3.0", true, asset)),
            rest(
                "PATCH",
                release_path("acme", "web", 77),
                Some(json!({ "draft": false }).to_string()),
                ok(&release_json(77, "v1.3.0", false, asset)),
            ),
            release_step(77, release_json(77, "v1.3.0", false, asset)),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    let new = NewRelease {
        tag: tag.clone(),
        title: "v1.3.0".to_owned(),
        notes: Body::Text("What changed.".to_owned()),
        draft: true,
        prerelease: false,
    };
    let made = h.new_release(&new).expect("made");
    assert_eq!(made.id, ReleaseId::new("77"));
    assert_eq!(h.new_release(&new).expect("the same").id, made.id);
    let files = Files(vec![bytes]);
    h.upload(&made.id, &file, &sum, &files).expect("uploaded");
    // The same name and length: done with nothing sent.
    h.upload(&made.id, &file, &sum, &files)
        .expect("uploaded once");
    h.publish_release(&made.id).expect("published");
    h.publish_release(&made.id).expect("published once");
    all_played(&player);
}

/// A file of the same name and another length is `Refused(Exists)`; a
/// release of a tag the project lacks is `NotFound`; an id this adapter
/// never made is `NotFound` with nothing sent.
#[test]
fn a_release_write_refuses_what_it_cannot_make() {
    let file = FileName::new("web.tar.gz").unwrap();
    let bytes = b"tarball".to_vec();
    let sum = sum_of(&bytes);
    let (site, player) = host_site(
        vec![
            release_step(
                77,
                release_json(77, "v1.3.0", true, r#"{"name":"web.tar.gz","size":9}"#),
            ),
            tag_step("v9.9.9", None),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    let files = Files(vec![bytes]);
    assert_eq!(
        h.upload(&ReleaseId::new("77"), &file, &sum, &files),
        Err(Outcome::Refused(Refusal::Exists))
    );
    let new = NewRelease {
        tag: TagName::new("v9.9.9").unwrap(),
        title: String::new(),
        notes: Body::Text(String::new()),
        draft: false,
        prerelease: false,
    };
    assert_eq!(h.new_release(&new).map(|_| ()), Err(Outcome::NotFound));
    assert_eq!(
        h.publish_release(&ReleaseId::new("release-1")),
        Err(Outcome::NotFound)
    );
    all_played(&player);
}

/// A tag or a status at a commit GitHub does not hold is `NotFound`, as
/// tehas-ports' fake answers it.
#[test]
fn a_tag_or_a_status_at_a_commit_github_lacks_is_not_found() {
    let at = sha(0xf1);
    let (site, player) = host_site(
        vec![
            tag_step("v2.0.0", None),
            rest(
                "POST",
                format!("{REPO_PATH}/git/refs"),
                Some(json!({ "ref": "refs/tags/v2.0.0", "sha": at }).to_string()),
                status(422, r#"{"message":"Object does not exist"}"#),
            ),
            rest(
                "POST",
                format!("{REPO_PATH}/statuses/{at}"),
                Some(
                    json!({ "state": "success", "context": "tehas/plugin", "description": "" })
                        .to_string(),
                ),
                status(
                    422,
                    &format!(r#"{{"message":"No commit found for SHA: {at}"}}"#),
                ),
            ),
        ],
        &[],
    );
    let mut h = writes(&site, Scope::Full);
    assert_eq!(
        h.tag(&TagName::new("v2.0.0").unwrap(), &commit(&at)),
        Err(Outcome::NotFound)
    );
    let passed = Status {
        name: "tehas/plugin".to_owned(),
        state: StatusState::Passed,
        about: String::new(),
        link: None,
    };
    assert_eq!(h.set_status(&commit(&at), &passed), Err(Outcome::NotFound));
    all_played(&player);
}

/// No reader takes markers from release notes, so notes that quote a
/// marker's form go as written.
#[test]
fn release_notes_that_quote_a_marker_go_as_written() {
    let notes = &marker_write::write(
        "Markers read like this.",
        &[tehas_ports::Marker::HoldCleared],
        None,
    )
    .unwrap();
    let (site, player) = host_site(
        vec![
            tag_step("v1.3.0", Some(&sha(0xc1))),
            releases_step(&[]),
            rest(
                "POST",
                format!("{REPO_PATH}/releases"),
                Some(
                    json!({ "tag_name": "v1.3.0", "name": "v1.3.0", "body": notes, "draft": true, "prerelease": false })
                        .to_string(),
                ),
                status(201, &release_json(77, "v1.3.0", true, "")),
            ),
        ],
        &[],
    );
    let new = NewRelease {
        tag: TagName::new("v1.3.0").unwrap(),
        title: "v1.3.0".to_owned(),
        notes: Body::Text(notes.to_owned()),
        draft: true,
        prerelease: false,
    };
    let made = writes(&site, Scope::Full).new_release(&new).expect("made");
    assert_eq!(made.id, ReleaseId::new("77"));
    all_played(&player);
}

/// A whole URL off the site's upload host is not sent, credential or
/// not: only one under the root's upload host goes out.
#[test]
fn a_whole_url_off_the_upload_host_is_not_sent() {
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let wire = Wire::Live(Live {
        http: crate::Http::new("industry-test"),
        api: "http://127.0.0.1:1".to_owned(),
        rt: rt.handle().clone(),
    });
    for path in [
        &format!("https://elsewhere.example{REPO_PATH}/releases/1/assets?name=x"),
        "http://127.0.0.1:1.elsewhere.example/x",
        "http://127.0.0.1:10/x",
    ] {
        let mut ask = Ask::new(Method::POST, path);
        ask.token = Some(Secret::new("ghs_nottobesent"));
        assert_eq!(
            wire.send(&ask, soon()).map(|_| ()),
            Err(Fault::Unbuilt),
            "{path}"
        );
    }
    // Under the root's upload host (a stand-in's is its root): sent, and
    // no one listens there.
    let ask = Ask::new(
        Method::POST,
        format!("http://127.0.0.1:1{REPO_PATH}/releases/1/assets"),
    );
    assert_ne!(wire.send(&ask, soon()).map(|_| ()), Err(Fault::Unbuilt));
    assert_eq!(
        whole_url("https://api.github.com", "https://uploads.github.com/x"),
        Ok("https://uploads.github.com/x".to_owned())
    );
    assert_eq!(
        whole_url(
            "https://api.github.com",
            "https://uploads.github.com.example/x"
        ),
        Err(Fault::Unbuilt)
    );
}

// ----- the site's read cache -----

/// The site's board keeps the queue's read; a close of a change through
/// the same site's code host writes unserves it, so the next kept read is
/// a new request.
#[test]
fn a_code_host_write_through_the_site_unserves_what_its_board_kept() {
    let head = sha(0xc1);
    let (site, player) = played(vec![
        open_step(),
        pull_step(5, "OPEN", &head, &bot_account(), &[]),
        closed_step(5),
        open_step(),
    ]);
    assert!(!kept_read(&site), "the first read asks GitHub");
    assert!(kept_read(&site), "the second is served as kept");
    tehas_ports::Site::code_host_writes(site.as_ref(), &Actor::Ours(Scope::Full), C)
        .expect("a writes handle")
        .close_change(no(5))
        .expect("the close");
    assert!(!kept_read(&site), "after the write, GitHub is asked again");
    all_played(&player);
}

/// A write refused before it is sent, or done with nothing sent, tells
/// the cache nothing.
#[test]
fn a_code_host_write_refused_or_done_unsent_leaves_the_kept_answer_served() {
    let head = sha(0xc1);
    let (site, player) = played(vec![
        open_step(),
        pull_step(5, "CLOSED", &head, &bot_account(), &[]),
    ]);
    assert!(!kept_read(&site), "the first read asks GitHub");
    let mut h = tehas_ports::Site::code_host_writes(site.as_ref(), &Actor::Ours(Scope::Full), C)
        .expect("a writes handle");
    assert_eq!(
        h.merge(no(5), &commit(&head), MergeHow::Unknown),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    h.close_change(no(5)).expect("closed already");
    assert!(kept_read(&site), "nothing was sent: still kept");
    all_played(&player);
}

/// Past the handle's deadline every write times out with nothing sent.
#[test]
fn past_the_deadline_a_write_sends_nothing() {
    let (site, player) = host_site(Vec::new(), &[]);
    let mut h = site
        .code_host_writes_until(&Actor::Ours(Scope::Full), C, Instant::now())
        .expect("a handle");
    let timeout = Err(Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::No,
    });
    assert_eq!(h.close_change(no(5)), timeout);
    assert_eq!(
        h.tag(&TagName::new("v1").unwrap(), &commit(&sha(1))),
        timeout
    );
    let (_, files) = fixture();
    let a = h.propose(&proposal("bump-1"), &files).expect_err("late");
    assert_eq!(a.stopped.map(|s| Err::<(), _>(s.1)), Some(timeout));
    all_played(&player);
}
