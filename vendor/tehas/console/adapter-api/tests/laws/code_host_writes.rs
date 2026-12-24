//! The ports' laws of the code host's writes, its sinks and its remote,
//! run against a component: the probe answers the world's `code-host` and
//! `code-host-writes` resources from the ports' fakes, and the shim reads
//! them back as `tehas_ports::CodeHost` and `CodeHostWrites`. Each law is
//! the one `console/ports/tests/laws.rs` runs on the fake, unchanged, with
//! its fixtures, save that a file is named by its true sum: the host
//! checks the bytes against it before the adapter reads them. The write
//! handle stands beside the read handle the site opened for the same actor
//! and caller. `download` and `archive` are sinks, `remote` answers the URL
//! alone, and `propose` reads its files through `blobs`.

use std::cell::Cell;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::probe::{self, Lie};
use sha2::{Digest, Sha256 as Sha};
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World, OPERATOR};
use tehas_ports::laws::{
    self,
    code_host::{Left, Leftover},
};
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter.code-host-writes");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

fn cn(n: u64) -> ChangeNo {
    ChangeNo::new(n).unwrap()
}

fn branch(name: &str) -> Branch {
    Branch::new(name).unwrap()
}

fn tag(name: &str) -> TagName {
    TagName::new(name).unwrap()
}

fn file_name(name: &str) -> FileName {
    FileName::new(name).unwrap()
}

/// Each law that reads an item runs in both setups.
fn both() -> [World; 2] {
    [World::same_item(), World::split()]
}

fn first_change(w: &World) -> u64 {
    match w.key(1) {
        TicketKey::Number(_) => 50,
        TicketKey::Key(_) => 501,
    }
}

type Adapter = tehas_adapter_api::Adapter<probe::Host>;

/// A code host write handle through the probe, over the fake of `w`, as
/// `by`.
fn writes(w: &World, by: &Actor, lie: Lie) -> (Adapter, Box<dyn CodeHostWrites + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), lie);
    let h = adapter.code_host_writes(by, C).unwrap();
    (adapter, h)
}

/// A code host read handle through the probe, over the fake of `w`.
fn reads(w: &World, by: &Actor, lie: Lie) -> (Adapter, Box<dyn CodeHost + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), lie);
    let h = adapter.code_host(by, C).unwrap();
    (adapter, h)
}

/// The files a caller holds, by sum.
struct Files(Vec<(Sum, Vec<u8>)>);

impl Blobs for Files {
    fn open(&self, sum: &Sum) -> Option<Box<dyn Read + '_>> {
        self.0
            .iter()
            .find(|(s, _)| s == sum)
            .map(|(_, b)| Box::new(&b[..]) as Box<dyn Read>)
    }
}

/// The true sum of `bytes`: the host gives the adapter no file whose
/// bytes do not match the sum.
fn sum_of(bytes: &[u8]) -> Sum {
    let hex: String = Sha::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Sum {
        sha256: Sha256::new(hex).unwrap(),
        len: bytes.len() as u64,
    }
}

/// The ports' fixture `version_file`, under the file's true sum.
fn version_file() -> (Files, Vec<(RepoPath, Sum)>) {
    let bytes = b"2.0.0\n".to_vec();
    let sum = sum_of(&bytes);
    (
        Files(vec![(sum.clone(), bytes)]),
        vec![(RepoPath::new("VERSION").unwrap(), sum)],
    )
}

fn proposal(w: &World, name: &str, files: &[(RepoPath, Sum)]) -> Proposal {
    Proposal {
        base: w.head("main").unwrap(),
        branch: branch(name),
        files: files.to_vec(),
        message: format!("Propose {name}"),
        change: NewChange {
            head: branch(name),
            base: branch("main"),
            title: format!("Propose {name}"),
            body: Body::Text("A proposal.".into()),
            draft: false,
            closes: vec![],
        },
        takeover: Takeover::Never,
    }
}

#[test]
fn code_host_the_sites_way_merges_and_an_unknown_one_is_refused() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "ready", |c| c.title("ready"));
        let head = w.head("ready").unwrap();
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        let sent = w.sent();
        ok(
            laws::code_host::the_sites_way_merges_and_an_unknown_one_is_refused(
                h.as_mut(),
                cn(no),
                &head,
            ),
        );
        assert!(w.sent() > sent);
    }
}

#[test]
fn code_host_merge_at_a_moved_head_is_a_conflict() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        let pusher = w.clone();
        ok(laws::code_host::merge_at_a_moved_head_is_a_conflict(
            h.as_mut(),
            cn(no),
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "more work", OPERATOR);
            },
        ));
    }
}

#[test]
fn code_host_merge_at_the_proposed_head() {
    for w in both() {
        let (blobs, files) = version_file();
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        let first = proposal(&w, "bump-1", &files);
        let second = proposal(&w, "bump-2", &files);
        let pusher = w.clone();
        ok(laws::code_host::merge_at_the_proposed_head(
            h.as_mut(),
            &first,
            &second,
            &blobs,
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "an outside push", OPERATOR);
            },
        ));
    }
}

#[test]
fn code_host_a_closed_proposal_opens_anew() {
    for w in both() {
        let (blobs, files) = version_file();
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        ok(laws::code_host::a_closed_proposal_opens_anew(
            h.as_mut(),
            &proposal(&w, "bump-3", &files),
            &blobs,
        ));
    }
}

/// Leaves each case's branch as another account would, on the fake
/// directly: what the law then proposes goes through the component.
fn leaver(w: &World) -> impl FnMut(&Left) -> Leftover + '_ {
    let mut n = 0u64;
    move |left: &Left| {
        n += 1;
        let name = format!("left-{n}");
        let someone = "someone";
        match left {
            Left::OneCommit { message } => {
                w.push(&name, message, someone);
            }
            Left::OneCommitBaseMoved { message } => {
                w.push(&name, message, someone);
                w.push("main", "main moved on", OPERATOR);
            }
            Left::TwoCommits { message } => {
                w.push(&name, "a first commit", someone);
                w.push(&name, message, someone);
            }
            Left::TwoParents { message } => {
                let side = w.push(&format!("side-{n}"), "a side commit", someone);
                w.push_merge(&name, &side, message, someone);
            }
            Left::OpenChange { message } => {
                w.push(&name, message, someone);
                let site = FakeSite::new(w);
                let mut h = site.code_host_writes(&full(), C).unwrap();
                h.open_change(&NewChange {
                    head: branch(&name),
                    base: branch("main"),
                    title: "an open change".into(),
                    body: Body::Text(String::new()),
                    draft: false,
                    closes: vec![],
                })
                .unwrap();
            }
        }
        Leftover {
            branch: branch(&name),
            base: w.head("main").unwrap(),
            into: branch("main"),
        }
    }
}

#[test]
fn code_host_takeover_by_shape() {
    for w in both() {
        let (blobs, files) = version_file();
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        ok(laws::code_host::takeover_by_shape(
            h.as_mut(),
            &files,
            &blobs,
            &mut leaver(&w),
        ));
    }
}

#[test]
fn code_host_a_release_gives_its_notes() {
    for w in both() {
        let at = w.head("main").unwrap();
        let w = w
            .tag("v3.0.0", &at)
            .release("v3.0.0", &[])
            .release_notes("v3.0.0", "What changed.")
            .tag("v3.0.1", &at)
            .release("v3.0.1", &[]);
        let (_a, mut h) = reads(&w, &full(), Lie::None);
        ok(laws::code_host::a_release_gives_its_notes(
            h.as_mut(),
            &tag("v3.0.0"),
            &tag("v3.0.1"),
        ));
    }
}

#[test]
fn delta_a_change_comment_is_in_the_change_delta() {
    for w in both() {
        let no = first_change(&w);
        let w = w
            .ticket(1, |t| t.title("a ticket").comment("alice", "a note"))
            .change(no, "talk", |c| c.title("talk"));
        let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
        let mut h = adapter.code_host_writes(&full(), C).unwrap();
        let mut t = adapter.tickets(&full(), C).unwrap();
        let mut b = adapter.blueprints(&full(), C).unwrap();
        ok(laws::delta::a_change_comment_is_in_the_change_delta(
            h.as_mut(),
            t.as_mut(),
            b.as_mut(),
            cn(no),
        ));
    }
}

#[test]
fn scopes_an_agent_makes_no_file_write_and_no_push() {
    for w in both() {
        let (blobs, files) = version_file();
        let (_a, mut h) = writes(&w, &Actor::Ours(Scope::Agent), Lie::None);
        ok(laws::scopes::an_agent_makes_no_file_write_and_no_push(
            h.as_mut(),
            &proposal(&w, "agent-bump", &files),
            &blobs,
        ));
        // Through a handle that allows too much, it breaks.
        let (_a, mut wide) = writes(&w, &full(), Lie::None);
        let e = laws::scopes::an_agent_makes_no_file_write_and_no_push(
            wide.as_mut(),
            &proposal(&w, "wide-bump", &files),
            &blobs,
        )
        .unwrap_err();
        assert_eq!(e.law, "scopes::an_agent_makes_no_file_write_and_no_push");
    }
}

/// The ports' `scope_world`: change 50 the factory opened, carrying
/// `Refreshing`, and change 51 alice opened; tags `v1.0.0` and `v0.9.0` on
/// main, the latter with a release that holds no file.
fn scope_world(w: World) -> World {
    let w = w
        .change(50, "work", |c| {
            c.title("work").mark(Mark::State(State::Refreshing))
        })
        .change(51, "theirs", |c| c.title("theirs").author("alice"));
    let main = w.head("main").unwrap();
    w.tag("v1.0.0", &main)
        .tag("v0.9.0", &main)
        .release("v0.9.0", &[])
}

#[test]
fn scopes_a_cycle_merges_and_tags_nothing() {
    let v2 = tag("v2.0.0");
    for scope in [Scope::Cycle, Scope::Session] {
        let w = scope_world(World::new());
        let head = w.head("work").unwrap();
        let (_a, mut h) = writes(&w, &Actor::Ours(scope), Lie::None);
        ok(laws::scopes::a_cycle_merges_and_tags_nothing(
            h.as_mut(),
            cn(50),
            &head,
            &v2,
        ));
    }
    for actor in [full(), Actor::Ours(Scope::CycleMerge)] {
        let w = scope_world(World::new());
        let head = w.head("work").unwrap();
        let (_a, mut wide) = writes(&w, &actor, Lie::None);
        let e = laws::scopes::a_cycle_merges_and_tags_nothing(wide.as_mut(), cn(50), &head, &v2)
            .unwrap_err();
        assert_eq!(e.law, "scopes::a_cycle_merges_and_tags_nothing");
    }
}

#[test]
fn scopes_an_agent_merges_and_tags_nothing() {
    const LAW: &str = "scopes::an_agent_merges_and_tags_nothing";
    let v2 = tag("v2.0.0");
    let run = |w: World, actor: Actor| {
        let w = scope_world(w);
        let head = w.head("work").unwrap();
        let (_a, mut h) = writes(&w, &actor, Lie::None);
        laws::scopes::an_agent_merges_and_tags_nothing(h.as_mut(), cn(50), &head, &v2)
    };
    for w in both() {
        ok(run(w, Actor::Ours(Scope::Agent)));
    }
    for actor in [Actor::Ours(Scope::CycleMerge), full()] {
        assert_eq!(run(World::new(), actor).unwrap_err().law, LAW);
    }
}

#[test]
fn scopes_a_cycle_marks_and_closes_nothing() {
    const LAW: &str = "scopes::a_cycle_marks_and_closes_nothing";
    let on = Mark::State(State::Refreshing);
    let off = Mark::State(State::AwaitingMerge);
    let run = |w: World, actor: Actor| {
        let w = scope_world(w);
        let (_a, mut h) = writes(&w, &actor, Lie::None);
        let refused = laws::scopes::Refusals {
            no: cn(50),
            on: &on,
            off: &off,
        };
        laws::scopes::a_cycle_marks_and_closes_nothing(h.as_mut(), &refused)
    };
    for scope in [Scope::Cycle, Scope::CycleMerge, Scope::Session] {
        for w in both() {
            ok(run(w, Actor::Ours(scope)));
        }
    }
    for actor in [Actor::Ours(Scope::Agent), full()] {
        assert_eq!(run(World::new(), actor).unwrap_err().law, LAW);
    }
}

#[test]
fn scopes_a_cycle_with_the_merge_grant_merges_its_own_change() {
    const LAW: &str = "scopes::a_cycle_with_the_merge_grant_merges_its_own_change";
    let v2 = tag("v2.0.0");
    let run = |actor: Actor| {
        let w = scope_world(World::new());
        let own = w.head("work").unwrap();
        let other = w.head("theirs").unwrap();
        let (_a, mut h) = writes(&w, &actor, Lie::None);
        laws::scopes::a_cycle_with_the_merge_grant_merges_its_own_change(
            h.as_mut(),
            (cn(50), &own),
            (cn(51), &other),
            &v2,
        )
    };
    ok(run(Actor::Ours(Scope::CycleMerge)));
    for actor in [full(), Actor::Ours(Scope::Cycle)] {
        assert_eq!(run(actor).unwrap_err().law, LAW);
    }
}

#[test]
fn scopes_merge_as_needs_the_merge_grant() {
    const LAW: &str = "scopes::merge_as_needs_the_merge_grant";
    let run = |actor: Actor| {
        let w = scope_world(World::new());
        let head = w.head("work").unwrap();
        let (_a, mut h) = writes(&w, &actor, Lie::None);
        laws::scopes::merge_as_needs_the_merge_grant(h.as_mut(), cn(50), &head)
    };
    for scope in [Scope::Agent, Scope::Cycle, Scope::Session] {
        ok(run(Actor::Ours(scope)));
    }
    // The twin of `scopes_a_cycle_merges_and_tags_nothing`: a wider
    // scope merges, and the law catches it.
    for actor in [full(), Actor::Ours(Scope::CycleMerge)] {
        assert_eq!(run(actor).unwrap_err().law, LAW);
    }
}

#[test]
fn scopes_a_cycle_with_the_merge_grant_merges_as_its_own_change() {
    const LAW: &str = "scopes::a_cycle_with_the_merge_grant_merges_as_its_own_change";
    let run = |actor: Actor| {
        let w = scope_world(World::new());
        let own = w.head("work").unwrap();
        let other = w.head("theirs").unwrap();
        let (_a, mut h) = writes(&w, &actor, Lie::None);
        laws::scopes::a_cycle_with_the_merge_grant_merges_as_its_own_change(
            h.as_mut(),
            (cn(50), &own),
            (cn(51), &other),
        )
    };
    ok(run(Actor::Ours(Scope::CycleMerge)));
    for actor in [full(), Actor::Ours(Scope::Cycle)] {
        assert_eq!(run(actor).unwrap_err().law, LAW);
    }
}

#[test]
fn scopes_a_cycle_sets_a_draft() {
    for scope in [
        Scope::Cycle,
        Scope::CycleMerge,
        Scope::Session,
        Scope::Agent,
    ] {
        for w in both() {
            let w = scope_world(w);
            let (_a, mut h) = writes(&w, &Actor::Ours(scope), Lie::None);
            ok(laws::scopes::a_cycle_sets_a_draft(h.as_mut(), cn(50)));
        }
    }
}

/// Through the component, `Anonymous` reads a public project's releases,
/// its download and archive among them, and every write handle, the code
/// host's too, is `Forbidden`.
#[test]
fn anonymous_reads_public_releases_and_writes_nothing() {
    for w in both() {
        let at = w.head("main").unwrap();
        let w = w
            .tag("v2.0.0", &at)
            .release("v2.0.0", &[("tehas.tar.gz", b"bytes")]);
        let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
        ok(laws::anonymous::reads_public_releases_and_writes_nothing(
            &adapter,
            C,
            &tag("v2.0.0"),
            &file_name("tehas.tar.gz"),
            &at,
            1 << 20,
        ));
    }
}

/// Through the component, a download asked for less than the file holds
/// answers the ports' too large, and its writer holds no whole file: the
/// bytes are the file's own beginning, at most `limit` of them.
#[test]
fn a_sink_asked_past_its_limit_gives_no_whole_file() {
    for w in both() {
        let at = w.head("main").unwrap();
        let body = vec![7u8; 64];
        let w = w
            .tag("v2.0.0", &at)
            .release("v2.0.0", &[("tehas.tar.gz", &body)]);
        let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
        ok(
            laws::sinks::a_sink_asked_past_its_limit_gives_no_whole_file(
                &adapter,
                C,
                &tag("v2.0.0"),
                &file_name("tehas.tar.gz"),
                63,
                &body,
            ),
        );
    }
}

/// A world with a release that holds two files.
fn with_release(w: World) -> World {
    let at = w.head("main").unwrap();
    w.tag("v2.0.0", &at).release(
        "v2.0.0",
        &[
            ("tehas.tar.gz", b"\x1f\x8b the tarball"),
            ("SUMS", b"ab  tehas.tar.gz\n"),
        ],
    )
}

/// The sinks' round trip: the component answers the request for the file
/// or the tarball, the shim sends it through the store's `http`, and the
/// bytes the caller's writer holds are the fake's own, at most `limit` of
/// them.
#[test]
fn download_and_archive_cross_as_requests_the_host_sends() {
    for w in both() {
        let w = with_release(w);
        let fake = FakeSite::new(&w);
        // A commit that holds a file, for the tarball to hold it.
        let (blobs, files) = version_file();
        let at = fake
            .code_host_writes(&full(), C)
            .unwrap()
            .propose(&proposal(&w, "archived", &files), &blobs)
            .unwrap()
            .head;
        let mut direct = fake.code_host(&full(), C).unwrap();
        let (_a, mut h) = reads(&w, &full(), Lie::None);
        let v2 = tag("v2.0.0");
        for name in ["tehas.tar.gz", "SUMS"] {
            let file = file_name(name);
            let mut want = Vec::new();
            direct.download(&v2, &file, 1 << 20, &mut want).unwrap();
            assert!(!want.is_empty());
            let mut have = Vec::new();
            h.download(&v2, &file, 1 << 20, &mut have).unwrap();
            assert_eq!(have, want, "{name}");
            let len = want.len() as u64;
            let mut exact = Vec::new();
            h.download(&v2, &file, len, &mut exact).unwrap();
            assert_eq!(exact, want);
            // One byte less is refused by the host holding the file,
            // which answers the ports' too large and writes nothing.
            let mut short = Vec::new();
            assert_eq!(
                h.download(&v2, &file, len - 1, &mut short),
                Err(Outcome::Unread(Unread::TooLarge))
            );
            assert!(short.is_empty());
        }
        let mut none = Vec::new();
        assert_eq!(
            h.download(&v2, &file_name("no-such-file"), 1 << 20, &mut none),
            Err(Outcome::NotFound),
            "the component's own refusal is its answer, and nothing is sent"
        );
        assert!(none.is_empty());
        let mut want = Vec::new();
        direct.archive(&at, 1 << 20, &mut want).unwrap();
        assert!(!want.is_empty());
        let mut have = Vec::new();
        h.archive(&at, 1 << 20, &mut have).unwrap();
        assert_eq!(have, want);
        // One byte less is refused by the host holding the archive,
        // which answers the ports' too large and writes nothing.
        let mut short = Vec::new();
        assert_eq!(
            h.archive(&at, want.len() as u64 - 1, &mut short),
            Err(Outcome::Unread(Unread::TooLarge))
        );
        assert!(short.is_empty());
        let unknown = CommitId::new("f".repeat(40)).unwrap();
        assert_eq!(
            h.archive(&unknown, 1 << 20, &mut none),
            Err(Outcome::NotFound)
        );
        assert!(none.is_empty());
        // The write handle downloads through its reads.
        let (_a, mut wr) = writes(&w, &full(), Lie::None);
        let mut have = Vec::new();
        wr.archive(&at, 1 << 20, &mut have).unwrap();
        assert_eq!(have, want);
    }
}

/// The host reads a sink's answer as it does for `fetch`: past the limit
/// is too large and writes nothing, a status with no file is the ports'
/// word for it, and the gate's error too.
#[test]
fn a_code_host_sinks_answer_is_read_by_the_host() {
    let w = with_release(World::split());
    let at = w.head("main").unwrap();
    let v2 = tag("v2.0.0");
    let file = file_name("SUMS");
    for lie in [
        Lie::Sink(200, vec![7; 64]),
        Lie::Sink(404, b"no file".to_vec()),
        Lie::Sink(206, b"part".to_vec()),
        Lie::SinkError(tehas_adapter_api::bindings::tehas::adapter::http::Error::TooLarge),
    ] {
        let want: Did = match &lie {
            Lie::Sink(404, _) => Err(Outcome::NotFound),
            Lie::Sink(206, _) => Err(Outcome::Unread(Unread::Malformed)),
            _ => Err(Outcome::Unread(Unread::TooLarge)),
        };
        let (_a, mut h) = reads(&w, &full(), lie);
        let mut into = Vec::new();
        assert_eq!(h.download(&v2, &file, 63, &mut into), want);
        assert!(into.is_empty());
        assert_eq!(h.archive(&at, 63, &mut into), want);
        assert!(into.is_empty());
    }
}

/// Past its view's deadline a sink, a remote and a write are not asked and
/// not sent, and a proposal stops at its branch with nothing done.
#[test]
fn past_its_deadline_a_code_host_call_sends_nothing() {
    let w = with_release(World::split());
    let at = w.head("main").unwrap();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Sink(200, b"bytes".to_vec()));
    let view = adapter.until(At::new(1));
    let timeout = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::No,
    };
    let mut h = view.code_host_writes(&full(), C).unwrap();
    let mut into = Vec::new();
    assert_eq!(
        h.download(&tag("v2.0.0"), &file_name("SUMS"), 1 << 20, &mut into),
        Err(timeout.clone())
    );
    assert_eq!(h.archive(&at, 1 << 20, &mut into), Err(timeout.clone()));
    assert!(into.is_empty());
    assert_eq!(h.remote(Access::Fetch).map(drop), Err(timeout.clone()));
    let (blobs, files) = version_file();
    let mut stopped = Applied::default();
    stopped.stopped = Some((ProposalPart::Branch, timeout.clone()));
    assert_eq!(
        h.propose(&proposal(&w, "late", &files), &blobs),
        Err(stopped)
    );
    assert_eq!(h.tag(&tag("v9.0.0"), &at), Err(timeout.clone()));
    assert!(w.wrote().is_empty());
}

/// A download whose deadline goes while its request is asked hands on
/// nothing and counts no request: the sink answers the timeout, writes
/// no bytes, and leaves no call of its own on the meter, while the same
/// download before its deadline counts the one it carries itself.
#[test]
fn a_download_past_its_deadline_counts_no_request() {
    let w = with_release(World::split());
    let ends = probe::Ends::default();
    let gives = probe::HostGives {
        slow: Some(Arc::clone(&ends)),
        ..probe::HostGives::new(Arc::new(SameItem))
    };
    let adapter = probe::made_linked(
        FakeSite::new(&w),
        Lie::Sink(200, b"ab  tehas.tar.gz\n".to_vec()),
        Arc::default(),
        probe::MEMORY,
        probe::Kind::Forward,
        gives,
    )
    .expect("the probe answers the world");
    let calls = |a: &Adapter| -> u32 { a.meter().iter().map(|r| r.calls).sum() };
    // The same download in its time: sent and counted by the sink.
    let mut live = adapter.code_host_writes(&full(), C).unwrap();
    let before = calls(&adapter);
    let mut into = Vec::new();
    live.download(&tag("v2.0.0"), &file_name("SUMS"), 1 << 20, &mut into)
        .expect("the file is handed on");
    let sent = calls(&adapter) - before;
    assert!(!into.is_empty(), "the bytes came through");
    // One whose deadline goes while its request is asked: the sink gives
    // the timeout, hands on nothing, and counts nothing.
    let view = adapter.until(crate::blueprints::soon());
    let mut late = view.code_host_writes(&full(), C).unwrap();
    ends.lock().unwrap_or_else(|p| p.into_inner()).clear();
    let before = calls(&adapter);
    let mut into = Vec::new();
    assert_eq!(
        late.download(&tag("v2.0.0"), &file_name("SUMS"), 1 << 20, &mut into),
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No,
        })
    );
    assert!(into.is_empty(), "nothing was handed on: {into:?}");
    assert_eq!(
        calls(&adapter) - before,
        sent - 1,
        "the read asked counts its own call; the sink that never went out counts none"
    );
}

/// `remote` crosses as its URL alone: the fake's credential never leaves
/// the probe's host, so the remote the shim answers holds none, and the
/// host fills it (10.2). A push the actor may not make is the adapter's
/// refusal.
#[test]
fn a_remote_answers_its_url_alone() {
    for w in both() {
        let fake = FakeSite::new(&w);
        let mut direct = fake.code_host(&full(), C).unwrap();
        let want = direct.remote(Access::Push).unwrap();
        assert!(want.with.is_some(), "the fake gives a credential");
        for by in [full(), Actor::Ours(Scope::Read)] {
            let (_a, mut h) = reads(&w, &by, Lie::None);
            let fetch = h.remote(Access::Fetch).unwrap();
            assert_eq!(fetch.url, want.url);
            assert!(fetch.with.is_none(), "a credential crossed");
        }
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        let push = h.remote(Access::Push).unwrap();
        assert_eq!((push.url, push.with.is_none()), (want.url, true));
        let (_a, mut read) = reads(&w, &Actor::Ours(Scope::Read), Lie::None);
        assert_eq!(read.remote(Access::Push).map(drop), Err(Outcome::Forbidden));
    }
}

/// A URL from the component that is no git remote does not read: the
/// shim answers `Unread(Malformed)`, through the read handle and the write
/// handle both, and never a remote.
#[test]
fn a_remote_that_is_no_git_remote_is_malformed() {
    let w = World::split();
    for text in [
        "",
        "https://",
        "https://fake.test/a b.git",
        "http://fake.test/o/p.git",
        "fake.test:o/p.git",
        "git@fake.test:",
        "/o/p.git",
    ] {
        let (_a, mut h) = reads(&w, &full(), Lie::Remote(text.to_string()));
        assert_eq!(
            h.remote(Access::Fetch).map(drop),
            Err(Outcome::Unread(Unread::Malformed)),
            "{text:?}"
        );
        let (_a, mut h) = writes(&w, &full(), Lie::Remote(text.to_string()));
        assert_eq!(
            h.remote(Access::Push).map(drop),
            Err(Outcome::Unread(Unread::Malformed)),
            "{text:?}"
        );
    }
    let good = "git@fake.test:o/p.git";
    let (_a, mut h) = reads(&w, &full(), Lie::Remote(good.to_string()));
    assert_eq!(h.remote(Access::Fetch).unwrap().url.as_str(), good);
}

/// The naming a law gives an adapter: the project the host's setting
/// carries, as `configure_instance` is given it.
fn words(owner: &str, name: &str) -> InstanceWords {
    InstanceWords {
        owner: owner.to_string(),
        name: name.to_string(),
    }
}

/// A code host read handle through the probe, on an adapter the host
/// named `project` before the handle opened, as the adapter host does.
fn named_reads(
    w: &World,
    by: &Actor,
    lie: Lie,
    project: &InstanceWords,
) -> (Adapter, Box<dyn CodeHost + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), lie);
    adapter.configure_instance(project);
    let h = adapter.code_host(by, C).unwrap();
    (adapter, h)
}

/// A code host write handle through the probe, on a named adapter. Its
/// push remote rides the read handle the site opened beside it.
fn named_writes(
    w: &World,
    by: &Actor,
    lie: Lie,
    project: &InstanceWords,
) -> (Adapter, Box<dyn CodeHostWrites + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), lie);
    adapter.configure_instance(project);
    let h = adapter.code_host_writes(by, C).unwrap();
    (adapter, h)
}

/// A remote is held to the instance's project, fetched or pushed, on the
/// read handle and the write handle alike. The right path holds in any
/// case, with one last `.git` or one last `/` let go of; another
/// project's answers the refusal on the spot, with and without a last
/// `.git`, and a third segment past the project name is no whole match.
/// The host's own refusals stand as before.
#[test]
fn a_remote_is_held_to_the_instance_project() {
    let w = World::split();
    let project = words("tehas-app", "tehas-factory");
    let held = [
        "https://fake.test/tehas-app/tehas-factory.git",
        "https://fake.test/tehas-app/tehas-factory",
        "https://fake.test/Tehas-App/Tehas-Factory.git/",
    ];
    let refused = [
        "https://fake.test/other/repo.git",
        "https://fake.test/other/repo",
        "git@fake.test:tehas-app/other.git",
        "git@fake.test:tehas-app/tehas-factory/extra.git",
        // The host rule stands: a host none names is refused whatever
        // path it names.
        "https://evil.example/tehas-app/tehas-factory.git",
    ];
    for text in held {
        let (_a, mut h) = named_reads(&w, &full(), Lie::Remote(text.to_string()), &project);
        assert_eq!(
            h.remote(Access::Fetch).map(|r| r.url.as_str().to_string()),
            Ok(text.to_string()),
            "{text} fetch"
        );
        let (_a, mut h) = named_writes(&w, &full(), Lie::Remote(text.to_string()), &project);
        assert_eq!(
            h.remote(Access::Push).map(|r| r.url.as_str().to_string()),
            Ok(text.to_string()),
            "{text} push"
        );
    }
    for text in refused {
        let (_a, mut h) = named_reads(&w, &full(), Lie::Remote(text.to_string()), &project);
        assert_eq!(
            h.remote(Access::Fetch).map(drop),
            Err(Outcome::Refused(Refusal::Invalid)),
            "{text} fetch"
        );
        let (_a, mut h) = named_writes(&w, &full(), Lie::Remote(text.to_string()), &project);
        assert_eq!(
            h.remote(Access::Push).map(drop),
            Err(Outcome::Refused(Refusal::Invalid)),
            "{text} push"
        );
    }
}

/// A proposal's files and an upload's file reach the fake only through the
/// host's `blobs`: the probe's host reads them there in pieces, by the
/// sums the call names, so what the fake commits and serves back is what
/// the caller held.
#[test]
fn a_write_call_given_files_reads_them_through_blobs() {
    for w in both() {
        let w = with_release(w);
        let (blobs, files) = version_file();
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        let p = proposal(&w, "bump", &files);
        let made = h.propose(&p, &blobs).unwrap();
        assert_eq!(
            w.wrote().last().map(|x| x.what.clone()),
            Some(Write::Propose(p))
        );
        let read = h
            .file(
                &RepoPath::new("VERSION").unwrap(),
                &Rev::Commit(made.head.clone()),
                1 << 20,
            )
            .unwrap();
        assert_eq!(read, b"2.0.0\n");
    }
}

/// Bytes that do not match their sum never reach the adapter: the host
/// refuses the write `Refused(Invalid)` before the adapter is asked. The
/// fake alone checks only a file's length, and takes the same bytes.
#[test]
fn bytes_that_do_not_match_their_sum_never_reach_the_adapter() {
    for w in both() {
        let w = with_release(w);
        let (_, files) = version_file();
        let wrong = Files(vec![(files[0].1.clone(), b"9.9.9\n".to_vec())]);
        let p = proposal(&w, "forged", &files);
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        let answer = h.propose(&p, &wrong);
        assert!(
            matches!(
                &answer,
                Err(Applied {
                    stopped: Some((_, Outcome::Refused(Refusal::Invalid))),
                    ..
                })
            ),
            "{answer:?}"
        );
        assert_eq!(h.branch(&p.branch), Ok(None));
        let direct = FakeSite::new(&w);
        let mut direct = direct.code_host_writes(&full(), C).unwrap();
        assert!(
            direct.propose(&p, &wrong).is_ok(),
            "the fake checks the length alone"
        );
    }
}

/// A caller's one file that counts each open and each byte read of it:
/// its bytes under `sum`, then `more` zeros past them.
struct Tallied {
    sum: Sum,
    bytes: Vec<u8>,
    more: u64,
    opened: Cell<usize>,
    read: Cell<u64>,
}

impl Tallied {
    fn new(sum: Sum, bytes: &[u8], more: u64) -> Self {
        Tallied {
            sum,
            bytes: bytes.to_vec(),
            more,
            opened: Cell::new(0),
            read: Cell::new(0),
        }
    }
}

/// A reader that counts in its cell each byte it gives.
struct Tally<'a, R>(&'a Cell<u64>, R);

impl<R: Read> Read for Tally<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.1.read(buf)?;
        self.0.set(self.0.get() + n as u64);
        Ok(n)
    }
}

impl Blobs for Tallied {
    fn open(&self, sum: &Sum) -> Option<Box<dyn Read + '_>> {
        if *sum != self.sum {
            return None;
        }
        self.opened.set(self.opened.get() + 1);
        let tail = std::io::repeat(0).take(self.more);
        Some(Box::new(Tally(&self.read, (&self.bytes[..]).chain(tail))))
    }
}

/// A proposal that names `sum`, given `files`, answers as a write given a
/// file not whole does, through the component on both fake shapes: nothing
/// done, stopped at its branch with `Refused(Invalid)`. The adapter is
/// never asked: an eager one (`Lie::Eager`) sends no request, and nothing
/// is written. Then a proposal given its file whole is asked, once.
fn refused_before_the_adapter(sum: &Sum, files: &dyn Blobs) {
    for w in both() {
        let w = with_release(w);
        let sent = Arc::new(AtomicUsize::new(0));
        let (_a, mut h) = writes(&w, &full(), Lie::Eager(sent.clone()));
        let named = vec![(RepoPath::new("VERSION").unwrap(), sum.clone())];
        let p = proposal(&w, "unchecked", &named);
        let mut stopped = Applied::default();
        stopped.stopped = Some((ProposalPart::Branch, Outcome::Refused(Refusal::Invalid)));
        assert_eq!(h.propose(&p, files), Err(stopped));
        assert_eq!(sent.load(Ordering::SeqCst), 0, "the adapter was asked");
        assert!(w.wrote().is_empty(), "{:?}", w.wrote());
        assert_eq!(h.branch(&p.branch), Ok(None));
        let (blobs, whole) = version_file();
        assert!(h.propose(&proposal(&w, "whole", &whole), &blobs).is_ok());
        assert_eq!(sent.load(Ordering::SeqCst), 1, "a whole file is asked");
    }
}

/// A file the caller does not hold refuses the write before the adapter
/// is asked.
#[test]
fn a_write_given_a_file_the_caller_does_not_hold_is_refused_before_the_adapter() {
    let (_, files) = version_file();
    refused_before_the_adapter(&files[0].1, &NoBlobs);
}

/// Bytes of the sum's length that do not match it refuse the write before
/// the adapter is asked.
#[test]
fn a_write_given_bytes_that_do_not_match_is_refused_before_the_adapter() {
    let (_, files) = version_file();
    let wrong = Tallied::new(files[0].1.clone(), b"9.9.9\n", 0);
    refused_before_the_adapter(&files[0].1, &wrong);
    assert!(wrong.opened.get() > 0, "the file was read");
}

/// A reader longer than its sum is read no more than one byte past the
/// sum's length, and refuses the write before the adapter is asked.
#[test]
fn a_reader_longer_than_its_sum_is_read_one_byte_past_it_and_refused() {
    let (_, files) = version_file();
    let sum = files[0].1.clone();
    let longer = Tallied::new(sum.clone(), b"2.0.0\n", 1 << 20);
    refused_before_the_adapter(&sum, &longer);
    let opened = u64::try_from(longer.opened.get()).unwrap();
    assert!(opened > 0, "the file was read");
    assert!(
        longer.read.get() <= opened * (sum.len + 1),
        "{} bytes read in {opened} opens",
        longer.read.get()
    );
}

/// A sum past 4 GiB, which `blobs.read` cannot reach, refuses the write
/// before the adapter is asked, and the caller's file is never opened, so
/// nothing of that size is read or held.
#[test]
fn a_sum_past_4_gib_is_refused_unread() {
    let (_, files) = version_file();
    let mut huge = files[0].1.clone();
    huge.len = (1 << 32) + 1;
    let file = Tallied::new(huge.clone(), b"", 0);
    refused_before_the_adapter(&huge, &file);
    assert_eq!(file.opened.get(), 0, "the file was opened");
}

/// A read of a file outside a write call given it is `refused(invalid)`:
/// before any write, at a read, at a write given no files, and after a
/// proposal given that very file, the probe's host tries it, and traps on
/// any other answer (`Lie::Peek`).
#[test]
fn a_file_read_outside_a_write_call_given_it_is_refused() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let (blobs, files) = version_file();
        let (_a, mut h) = writes(&w, &full(), Lie::Peek(files[0].1.clone()));
        assert!(h.facts().is_ok());
        let made = h.propose(&proposal(&w, "peeked", &files), &blobs).unwrap();
        assert!(h.facts().is_ok(), "after the proposal");
        assert!(h.comment_change(cn(no), "a note", &[]).is_ok());
        assert!(h.tag(&tag("v7.0.0"), &made.head).is_ok());
        assert_eq!(h.take_reports().unwrap(), Vec::new(), "nothing trapped");
    }
}

/// A port's report of `calls` calls that answered `outcome`.
fn report(outcome: Outcome, calls: u32) -> Report {
    let mut r = Report::new(PortName::CodeHost, outcome);
    r.calls = calls;
    r
}

#[test]
fn the_code_host_write_and_its_read_handle_are_opened_for_the_same_actor_and_caller() {
    const PAIRED: Caller = Caller::new("test.adapter.paired");
    let by = Actor::Ours(Scope::Cycle);
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let site = FakeSite::new(&w);
        let adapter = probe::adapter(site.clone(), Lie::None);
        let mut h = adapter.code_host_writes(&by, PAIRED).unwrap();
        let sent = w.sent();
        assert!(h.change(cn(no), Bound::new(10).unwrap()).is_ok());
        // A cycle comments on a change.
        assert!(h.comment_change(cn(no), "a comment", &[]).is_ok());
        assert_eq!(w.sent() - sent, 2, "one read and one write sent");
        assert_eq!(w.sent_by(&by), 2, "both as the cycle");
        let rows: Vec<_> = site
            .meter()
            .into_iter()
            .map(|r| (r.caller, r.port, r.pool, r.calls))
            .collect();
        assert_eq!(
            rows,
            vec![
                (PAIRED, PortName::CodeHost, Pool::Calls, 1),
                (PAIRED, PortName::CodeHost, Pool::Writes, 1),
            ]
        );
    }
}

#[test]
fn the_code_host_reports_of_the_reads_come_first_then_the_writes() {
    let by = Actor::Ours(Scope::Cycle);
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let (_a, mut h) = writes(&w, &by, Lie::None);
        let read = h
            .change(cn(9999), Bound::new(10).unwrap())
            .map(drop)
            .unwrap_err();
        // A cycle closes no change, but the request is sent.
        let wrote = h.close_change(cn(no)).unwrap_err();
        assert_ne!(read, wrote, "the two reports tell apart");
        let want = vec![report(read, 1), report(wrote, 1)];
        assert_eq!(h.take_reports().unwrap(), want);
        assert_eq!(h.take_reports().unwrap(), vec![], "a report is taken once");
    }
}

/// Each write that traps is the port's failure, writes nothing, and is
/// counted under the code host port: the reads' by the read handle,
/// first, and the writes' by the write resource, after it. A proposal
/// that traps stops at its branch with nothing done.
#[test]
fn a_trap_through_the_code_host_writes_is_the_ports_failure() {
    let trapped = tehas_adapter_api::shim::TRAPPED;
    for w in both() {
        let w = with_release(w);
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let at = w.head("main").unwrap();
        let (blobs, files) = version_file();
        let (_a, mut h) = writes(&w, &full(), Lie::Trap);
        let t = Err(trapped.clone());
        let new = NewChange {
            head: branch("work"),
            base: branch("main"),
            title: "t".into(),
            body: Body::Text(String::new()),
            draft: false,
            closes: vec![],
        };
        let mark = Mark::State(State::Refreshing);
        let edit = MarkerEdit::default();
        assert_eq!(h.open_change(&new).map(drop), t);
        assert_eq!(h.edit_change(cn(no), Some("t"), None, &edit).map(drop), t);
        assert_eq!(h.mark_change(cn(no), &mark), t);
        assert_eq!(h.unmark_change(cn(no), &mark), t);
        assert_eq!(h.comment_change(cn(no), "c", &[]).map(drop), t);
        assert_eq!(h.close_change(cn(no)), t);
        assert_eq!(h.merge(cn(no), &at, MergeHow::Merge), t);
        let mut stopped = Applied::default();
        stopped.stopped = Some((ProposalPart::Branch, trapped.clone()));
        assert_eq!(
            h.propose(&proposal(&w, "trapped", &files), &blobs),
            Err(stopped)
        );
        assert_eq!(h.tag(&tag("v8.0.0"), &at), t);
        let mut into = Vec::new();
        assert_eq!(
            h.download(&tag("v2.0.0"), &file_name("SUMS"), 1 << 20, &mut into),
            t
        );
        assert_eq!(h.archive(&at, 1 << 20, &mut into), t);
        assert!(into.is_empty());
        assert_eq!(h.remote(Access::Fetch).map(drop), t);
        assert_eq!(
            h.take_reports().unwrap(),
            vec![report(trapped.clone(), 3), report(trapped.clone(), 9)]
        );
        assert_eq!(h.take_reports().unwrap(), vec![], "a report is taken once");
        assert!(w.wrote().is_empty(), "a trap writes nothing");
    }
}

/// Each write reaches the fake as asked: its record is the call's
/// arguments, whole.
#[test]
fn each_code_host_write_is_written_as_asked() {
    for w in both() {
        let w = with_release(w);
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let at = w.head("main").unwrap();
        w.push("fresh", "fresh work", OPERATOR);
        let (_a, mut h) = writes(&w, &full(), Lie::None);
        let last = || w.wrote().pop().expect("a write was applied").what;
        let new = NewChange {
            head: branch("fresh"),
            base: branch("main"),
            title: "Work".into(),
            body: Body::Text("The work.".into()),
            draft: true,
            closes: vec![BlueprintNo::new(7).unwrap()],
        };
        h.open_change(&new).unwrap();
        assert_eq!(last(), Write::OpenChange(new));
        let marker = Marker::HoldCleared;
        let mut edit = MarkerEdit::default();
        edit.set.push(marker.clone());
        h.edit_change(cn(no), Some("A title"), Some("A body"), &edit)
            .unwrap();
        assert_eq!(
            last(),
            Write::EditChange {
                no: cn(no),
                title: Some("A title".into()),
                body: Some(Body::Text("A body".into())),
                markers: edit.clone(),
            }
        );
        h.edit_change(cn(no), None, None, &MarkerEdit::default())
            .unwrap();
        assert_eq!(
            last(),
            Write::EditChange {
                no: cn(no),
                title: None,
                body: None,
                markers: MarkerEdit::default(),
            }
        );
        let mark = Mark::State(State::Refreshing);
        h.mark_change(cn(no), &mark).unwrap();
        assert_eq!(
            last(),
            Write::MarkChange {
                no: cn(no),
                mark: mark.clone()
            }
        );
        h.unmark_change(cn(no), &mark).unwrap();
        assert_eq!(
            last(),
            Write::UnmarkChange {
                no: cn(no),
                mark: mark.clone()
            }
        );
        h.comment_change(cn(no), "A comment", std::slice::from_ref(&marker))
            .unwrap();
        assert_eq!(
            last(),
            Write::CommentChange {
                no: cn(no),
                body: Body::Text("A comment".into()),
                markers: vec![marker.clone()],
            }
        );
        h.tag(&tag("v5.0.0"), &at).unwrap();
        assert_eq!(
            last(),
            Write::Tag {
                name: tag("v5.0.0"),
                at: at.clone()
            }
        );
        let head = h
            .change(cn(no), Bound::new(10).unwrap())
            .unwrap()
            .digest
            .head_commit;
        h.merge(cn(no), &head, MergeHow::Rebase).unwrap();
        assert_eq!(
            last(),
            Write::Merge {
                no: cn(no),
                head,
                how: MergeHow::Rebase
            }
        );
        let (blobs, files) = version_file();
        let p = proposal(&w, "closing", &files);
        let other = h.propose(&p, &blobs).unwrap();
        h.close_change(other.change.id).unwrap();
        assert_eq!(
            last(),
            Write::CloseChange {
                no: other.change.id
            }
        );
    }
}

/// Each way to merge reaches the fake as asked through the component: a
/// merge of each way the ports know, read back from the fake's record.
#[test]
fn each_merge_way_is_written_as_asked() {
    for how in [
        MergeHow::Merge,
        MergeHow::Squash,
        MergeHow::Rebase,
        MergeHow::Site,
    ] {
        for w in both() {
            let no = first_change(&w);
            let w = w.change(no, "work", |c| c.title("work"));
            let (_a, mut h) = writes(&w, &full(), Lie::None);
            let head = h
                .change(cn(no), Bound::new(10).unwrap())
                .unwrap()
                .digest
                .head_commit;
            h.merge(cn(no), &head, how).unwrap();
            assert_eq!(
                w.wrote().pop().map(|x| x.what),
                Some(Write::Merge {
                    no: cn(no),
                    head,
                    how
                }),
                "{how:?}"
            );
        }
    }
}

/// The laws of the pin (#3437), run against a component: the adapter's
/// `Adapter` holds the id setup recorded (`probe::pinned`) and refuses a
/// write whose project has another id, as the pinned fake does
/// (`FakeSite::pinned`). Each law is the one
/// `console/ports/tests/laws.rs` runs on the fake, unchanged, with its
/// fixtures. The id of the project behind the name is asked, one read,
/// before the handle's first write; nothing is sent to a project whose id
/// differs, and the words that refuse name both ids' projects.
/// A world with an open ticket, an open blueprint and an open change, the
/// writes the pin's laws aim at, and the mark they put.
fn pin_world(w: World) -> (World, TicketKey, BlueprintNo, ChangeNo) {
    let b = first_blueprint(&w) + 1;
    let n = first_change(&w);
    let key = w.key(1);
    let w = w
        .ticket(1, |t| t.title("open"))
        .blueprint(b, |p| p.title("open"))
        .change(n, "work", |c| c.title("open"));
    (w, key, BlueprintNo::new(b).unwrap(), cn(n))
}

fn first_blueprint(w: &World) -> u64 {
    match w.key(1) {
        TicketKey::Number(_) => 1,
        TicketKey::Key(_) => 101,
    }
}

fn aimed<'a>(
    ticket: &'a TicketKey,
    mark: &'a Mark,
    blueprint: BlueprintNo,
    change: ChangeNo,
) -> laws::pin::Aimed<'a> {
    laws::pin::Aimed {
        ticket,
        mark,
        blueprint,
        change,
    }
}

/// The calls the fake counted for the code host in one pool: the pin's
/// question is a read of it, and no write goes to a project whose id
/// differs.
fn code_host_calls(adapter: &Adapter, pool: Pool) -> u32 {
    adapter
        .meter()
        .iter()
        .filter(|r| r.port == PortName::CodeHost && r.pool == pool)
        .map(|r| r.calls)
        .sum()
}

#[test]
fn pin_its_own_project_is_written() {
    for w in both() {
        let (w, ticket, blueprint, change) = pin_world(w);
        let adapter = probe::pinned(FakeSite::new(&w), Lie::None, w.project_id());
        let mark = Mark::Act(Act::Pause);
        ok(laws::pin::its_own_project_is_written(
            &adapter,
            C,
            &aimed(&ticket, &mark, blueprint, change),
        ));
    }
}

#[test]
fn pin_another_projects_id_writes_nothing() {
    for w in both() {
        let (w, ticket, blueprint, change) = pin_world(w);
        let recorded = ProjectId::new("recorded");
        let adapter = probe::pinned(FakeSite::new(&w), Lie::None, recorded.clone());
        let mark = Mark::Act(Act::Pause);
        ok(laws::pin::another_projects_id_writes_nothing(
            &adapter,
            C,
            &aimed(&ticket, &mark, blueprint, change),
        ));
        // And the words of the refusal name both ids' projects: the one
        // the name reaches now, and the one setup recorded. No secret is
        // among them.
        let mut h = adapter.ticket_writes(&full(), C).unwrap();
        assert_eq!(
            h.mark(&ticket, &mark),
            Err(Outcome::Unread(Unread::Inconsistent)),
            "the site reaches {} with id {}, not the recorded project with id {}",
            w.project().as_str(),
            w.project_id().as_str(),
            recorded.as_str(),
        );
    }
}

#[test]
fn pin_another_projects_id_gives_no_push_remote() {
    for w in both() {
        let adapter = probe::pinned(FakeSite::new(&w), Lie::None, ProjectId::new("recorded"));
        ok(laws::pin::another_projects_id_gives_no_push_remote(
            &adapter, C,
        ));
        assert!(w.wrote().is_empty(), "a write crossed past the pin");
    }
}

#[test]
fn pin_a_project_made_again_under_its_name_writes_nothing() {
    for w in both() {
        let (w, ticket, blueprint, change) = pin_world(w);
        let recorded = w.project_id();
        let name = w.project();
        w.made_again();
        assert_eq!(w.project(), name, "the name stays");
        let adapter = probe::pinned(FakeSite::new(&w), Lie::None, recorded);
        let mark = Mark::Act(Act::Pause);
        ok(laws::pin::another_projects_id_writes_nothing(
            &adapter,
            C,
            &aimed(&ticket, &mark, blueprint, change),
        ));
    }
}

#[test]
fn pin_a_pinned_handle_asks_the_id_once_and_a_refused_one_asks_again() {
    let (w, key, _, _) = pin_world(World::same_item());
    let adapter = probe::pinned(FakeSite::new(&w), Lie::None, w.project_id());
    let mut h = adapter.ticket_writes(&full(), C).unwrap();
    assert_eq!(h.mark(&key, &Mark::Act(Act::Pause)), Ok(()));
    assert_eq!(h.unmark(&key, &Mark::Act(Act::Pause)), Ok(()));
    assert_eq!(code_host_calls(&adapter, Pool::Calls), 1, "one question");

    let other = probe::pinned(FakeSite::new(&w), Lie::None, ProjectId::new("another"));
    let mut h = other.ticket_writes(&full(), C).unwrap();
    let refused = Err(Outcome::Unread(Unread::Inconsistent));
    assert_eq!(h.mark(&key, &Mark::Act(Act::Pause)), refused);
    assert_eq!(h.mark(&key, &Mark::Act(Act::Pause)), refused);
    assert_eq!(code_host_calls(&other, Pool::Calls), 2, "asked each time");
    assert_eq!(code_host_calls(&other, Pool::Writes), 0, "nothing sent");
    let reports = h.take_reports().unwrap();
    assert!(
        reports
            .iter()
            .any(|r| r.outcome == Outcome::Unread(Unread::Inconsistent) && r.calls == 2),
        "{reports:?}"
    );
}

#[test]
fn pin_an_unpinned_adapter_asks_no_id_before_a_write() {
    let (w, key, _, _) = pin_world(World::same_item());
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    let mut h = adapter.ticket_writes(&full(), C).unwrap();
    assert_eq!(h.mark(&key, &Mark::Act(Act::Pause)), Ok(()));
    assert_eq!(
        code_host_calls(&adapter, Pool::Calls),
        0,
        "no question asked"
    );
}

/// The law of the pin whose read of the project's id fails: the write
/// is refused with nothing sent. The pin fails closed: a handle whose
/// facts read answers nothing never writes, whatever the id on record.
#[test]
fn pin_a_failing_id_read_refuses_the_write_and_sends_nothing() {
    for w in both() {
        let (w, ticket, _, _) = pin_world(w);
        let site =
            Faulty::new(FakeSite::new(&w)).on(Op::CodeHost(CodeHostOp::Facts), Fault::Timeout);
        let adapter = probe::pinned(site, Lie::None, w.project_id());
        let mut h = adapter.ticket_writes(&full(), C).unwrap();
        let marked = h.mark(&ticket, &Mark::Act(Act::Pause));
        assert!(
            matches!(marked, Err(Outcome::Unavailable { .. })),
            "a failed read of the id must refuse the mark: {marked:?}"
        );
        assert!(w.wrote().is_empty(), "a write crossed past the pin");
        assert_eq!(code_host_calls(&adapter, Pool::Writes), 0, "nothing sent");
    }
}

/// A step of the one mark the pin's laws put, and the mark itself.
fn pinned_mark() -> (Mark, Step) {
    let mark = Mark::Act(Act::Pause);
    (
        mark.clone(),
        Step {
            mark: vec![mark],
            ..Step::default()
        },
    )
}

/// The four paths that ask the pin themselves, `apply`, `prepare`,
/// `propose` and `upload`, on a pinned handle whose project has another
/// id: each answers the refusal, and none reaches the world.
#[test]
fn pin_refuses_the_direct_write_paths_and_sends_nothing() {
    let (w, ticket, _, _) = pin_world(World::split());
    let adapter = probe::pinned(FakeSite::new(&w), Lie::None, ProjectId::new("another"));
    let refused = Outcome::Unread(Unread::Inconsistent);

    let (mark, step) = pinned_mark();
    let mut t = adapter.ticket_writes(&full(), C).unwrap();
    let (applied, posted) = t.apply(&ticket, &step);
    assert_eq!(
        applied.stopped,
        Some((StepPart::Mark(mark), refused.clone())),
        "the step stops at its first part, refused by the pin"
    );
    assert!(posted.is_none());
    let prepared = t.prepare();
    assert!(
        matches!(&prepared, Err(u) if u.mark.is_none() && u.why == refused),
        "prepare refuses before the site is asked for any mark: {prepared:?}"
    );

    let (blobs, files) = version_file();
    let p = proposal(&w, "pinned", &files);
    let mut h = adapter.code_host_writes(&full(), C).unwrap();
    let answer = h.propose(&p, &blobs);
    assert!(
        matches!(
            &answer,
            Err(Applied {
                stopped: Some((ProposalPart::Branch, o)),
                done,
                ..
            }) if o == &refused && done.is_empty()
        ),
        "the proposal stops at its branch, refused by the pin: {answer:?}"
    );
    assert!(w.wrote().is_empty(), "a write crossed past the pin");
}

/// The same paths of a handle pinned to its own project's id: the pin
/// asks once, each path writes as asked, and the world took all of them.
#[test]
fn pin_writes_the_direct_write_paths_of_its_own_project() {
    let (w, ticket, _, _) = pin_world(World::split());
    let adapter = probe::pinned(FakeSite::new(&w), Lie::None, w.project_id());
    let (_mark, step) = pinned_mark();
    let mut t = adapter.ticket_writes(&full(), C).unwrap();
    let (applied, _posted) = t.apply(&ticket, &step);
    assert_eq!(applied.stopped, None, "the step is applied: {applied:?}");
    assert_eq!(t.prepare(), Ok(()));
    let (blobs, files) = version_file();
    let p = proposal(&w, "own", &files);
    let mut h = adapter.code_host_writes(&full(), C).unwrap();
    assert!(h.propose(&p, &blobs).is_ok(), "the proposal went");
    assert!(!w.wrote().is_empty(), "the world took no write");
}
