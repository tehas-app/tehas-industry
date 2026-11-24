//! A factory's pull requests awaiting review, counted against its `wip`:
//! the count from the code host's read, when a count is stale, and the
//! reader on tehas's fakes (World and Faulty).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use industry_loop::control::refresh::{Closing, Line, Open, decide};
use industry_loop::reviews::{
    Bridge, EVERY, FILES_MAX, PULLS_MAX, Read, Reader, STALE_AFTER, Wiring, count, due, fresh,
    open_of, unreadable, waiting,
};
use tehas_ports::fake::{
    Asked, BlueprintsOp, BoardOp, CodeHostOp, FakeSite, Fault, Faulty, IdentityOp, MemoryTokens,
    Op, World,
};
use tehas_ports::{
    Actor, At, Body, Branch, Caller, ChangeDigest, ChangeItem, ChangeNo, ChangeState, CloseReason,
    CommitId, Covers, Mark, Mergeable, NewChange, NotMergeable, Pool, Refusal, Scope, Site, SiteId,
    State, WebLink,
};

/// The login the fake World's factory account has.
const FACTORY: &str = "factory";
const CALLER: Caller = Caller::new("industry-loop.poll");
/// The ledger's lock wait a test's backstop stands for.
const OVERRUN: Duration = Duration::from_secs(5);

fn awaiting() -> Vec<Mark> {
    vec![Mark::State(State::AwaitingMerge)]
}

/// An open pull request from `branch`, the bot's when `ours`, with its own
/// marks and those of the issue it closes.
fn open(n: u64, branch: &str, ours: bool, own: Vec<Mark>, issue: Option<(u64, Vec<Mark>)>) -> Open {
    Open {
        number: n,
        branch: branch.to_owned(),
        head_sha: "abc1234".to_owned(),
        by_bot: ours,
        cross_repo: false,
        draft: false,
        merge_state: Mergeable::Unknown,
        marks: own,
        labels: Default::default(),
        closes: issue
            .into_iter()
            .map(|(number, marks)| Closing {
                number,
                open: true,
                marks,
                labels: Default::default(),
                paths: Vec::new(),
            })
            .collect(),
        closes_read: true,
        files: Vec::new(),
        all_files: true,
    }
}

#[test]
fn the_factory_s_pull_requests_waiting_on_a_person_are_counted() {
    let pulls = vec![
        // Done, waiting for a review and a merge.
        open(1, "feature/issue-1", true, awaiting(), Some((1, vec![]))),
        // Stopped, and a person is needed: on the issue.
        open(
            2,
            "feature/issue-2",
            true,
            vec![],
            Some((2, vec![Mark::State(State::NeedsPerson)])),
        ),
        // A cycle works on it: a running cycle, not a review.
        open(
            3,
            "feature/issue-3",
            true,
            awaiting(),
            Some((3, vec![Mark::State(State::Running)])),
        ),
        // A refresh works on it.
        open(
            4,
            "feature/issue-4",
            true,
            vec![
                Mark::State(State::AwaitingMerge),
                Mark::State(State::Refreshing),
            ],
            Some((4, vec![])),
        ),
        // A person's own pull request, and one not from a cycle's branch.
        open(5, "feature/issue-5", false, awaiting(), Some((5, vec![]))),
        open(6, "fix/thing", true, awaiting(), None),
        // Open with no word yet.
        open(7, "feature/issue-7", true, vec![], Some((7, vec![]))),
    ];
    assert_eq!(count(&pulls), Ok(2));
}

#[test]
fn a_pull_request_not_linked_to_its_issue_counts_as_awaiting_review() {
    // Its issue is halted, but the pull request does not close it, so the
    // issue's marks are not read: it counts, rather than counting nothing.
    let halted = open(1, "feature/issue-7", true, vec![], None);
    assert_eq!(count(&[halted]), Ok(1));
    // Another issue's marks are never taken for its own; it still counts.
    let other = open(
        2,
        "feature/issue-7",
        true,
        vec![],
        Some((8, vec![Mark::State(State::Running)])),
    );
    assert_eq!(count(&[other]), Ok(1));
    // Its issue was read, but not its marks: unseen, so it counts.
    let mut unread = open(3, "feature/issue-9", true, vec![], Some((9, vec![])));
    unread.closes_read = false;
    assert_eq!(count(&[unread]), Ok(1));
    // Its own marks show a cycle or a refresh on it: in progress, a
    // running cycle and not a review.
    let busy = vec![
        open(
            4,
            "feature/issue-9",
            true,
            vec![Mark::State(State::Running)],
            None,
        ),
        open(
            5,
            "feature/issue-10",
            true,
            vec![Mark::State(State::Refreshing)],
            None,
        ),
    ];
    assert_eq!(count(&busy), Ok(0));
}

#[test]
fn a_list_that_holds_one_pull_request_twice_is_no_count() {
    let p = open(1, "feature/issue-1", true, awaiting(), Some((1, vec![])));
    assert!(
        count(&[p.clone(), p])
            .unwrap_err()
            .contains("changed while they were read")
    );
}

#[test]
fn an_issue_that_ran_since_the_read_and_runs_no_more_counts_until_the_next() {
    let at = 1_000_000;
    let mut r = Read::new(at, Ok(1));
    r.ran = [4, 5, 6].into();
    let now: BTreeSet<u64> = [5].into();
    assert_eq!(waiting(Some(&r), at + 30, &now), Some(3));
    assert_eq!(waiting(Some(&r), at + 30, &[4, 5, 6].into()), Some(1));
    // A new cycle that has not ended takes its slot as a running one.
    assert_eq!(waiting(Some(&r), at + 30, &[4, 5, 6, 7].into()), Some(1));
    // No fresh count, no count at all.
    assert_eq!(waiting(Some(&r), at + STALE_AFTER + 1, &now), None);
    assert_eq!(waiting(None, at, &now), None);
}

#[test]
fn a_count_is_fresh_until_it_is_stale() {
    let at = 1_000_000;
    let ok = Read::new(at, Ok(3));
    assert_eq!(fresh(Some(&ok), at), Some(3));
    assert_eq!(fresh(Some(&ok), at + STALE_AFTER), Some(3));
    assert_eq!(fresh(Some(&ok), at + STALE_AFTER + 1), None);
    assert_eq!(fresh(Some(&ok), at - 1), None, "a read from the future");
    assert_eq!(fresh(Some(&Read::new(at, Err("x".into()))), at), None);
    assert_eq!(fresh(None, at), None);
}

/// Settings with one factory on `acme/acme-web`, with a `wip` when given.
fn settings_with(wip: Option<u32>) -> settings::Settings {
    let dir = testing::TestDir::new("reviews");
    let put = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    put(
        "industry.toml",
        "[github]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n\
         platform = \"git@github.com:acme/tehas.git\"\n\n[pool.main]\nceiling = 2\n\n\
         [size.small]\ncpus = 2\nmemory_gib = 4\nconcurrency = 1\n",
    );
    let wip = wip.map(|n| format!("wip = {n}\n")).unwrap_or_default();
    put(
        "factories/web/factory.toml",
        &format!("tag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n{wip}"),
    );
    put(
        "factories/web/instance.env",
        "TEHAS_REPO=acme/acme-web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
         PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n",
    );
    put(
        "factories/web/models.json",
        r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#,
    );
    settings::load(&dir).unwrap()
}

/// The covers the factory's tokens are kept under in a test.
fn covers() -> Covers {
    Covers::Site(SiteId::new("acme/acme-web"))
}

/// A test's bridge: the pass on tokio's blocking pool. The fakes send
/// nothing, so no adapter's guard is needed.
fn bridge() -> Bridge {
    Arc::new(|pass| Box::pin(async move { tokio::task::spawn_blocking(pass).await.is_ok() }))
}

/// A reader of `site`, its tokens in `tokens`, and how many times it made
/// a site.
fn reader(site: Arc<dyn Site>, tokens: Arc<MemoryTokens>) -> (Reader, Arc<AtomicUsize>) {
    let made = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&made);
    let r = Reader::new(Wiring {
        site_of: Box::new(move |repo: &str| {
            assert_eq!(repo, "acme/acme-web");
            counted.fetch_add(1, Ordering::SeqCst);
            Ok((Arc::clone(&site), covers()))
        }),
        tokens,
        caller: CALLER,
        bridge: bridge(),
        overrun: OVERRUN,
    });
    (r, made)
}

fn tokens(world: &World) -> Arc<MemoryTokens> {
    Arc::new(MemoryTokens::new(world.clock()))
}

/// What the store was asked to forget.
fn forgot(tokens: &MemoryTokens) -> Vec<Asked> {
    tokens
        .asked()
        .into_iter()
        .filter(|a| matches!(a, Asked::Forget(..)))
        .collect()
}

/// One read of the `web` factory at the world's now, with `running` its
/// issues seen running and `busy` the issues whose bodies are read (it is
/// then a factory industry refreshes).
async fn read_once(
    r: &mut Reader,
    s: &settings::Settings,
    reads: &mut BTreeMap<String, Read>,
    now: i64,
    busy: &[u64],
) {
    let refresh: BTreeSet<String> = match busy.is_empty() {
        true => BTreeSet::new(),
        false => ["web".to_owned()].into(),
    };
    let busy = BTreeMap::from([("web".to_owned(), busy.iter().copied().collect())]);
    r.read(s, reads, &BTreeMap::new(), &refresh, &busy, now)
        .await;
}

/// The bot's conflicting pull request `n` from `feature/issue-<issue>`,
/// closing that issue, which awaits its merge.
fn conflicting(world: World, n: u64, issue: u64, merge: Mergeable) -> World {
    world
        .ticket(issue, |t| t.mark(Mark::State(State::AwaitingMerge)))
        .change(n, &format!("feature/issue-{issue}"), |c| {
            c.closes(issue).merge_state(merge)
        })
}

#[tokio::test]
async fn the_reader_reads_as_the_factory_and_counts() {
    let world = World::new()
        .ticket(1, |t| t.mark(Mark::State(State::AwaitingMerge)))
        .ticket(2, |t| t)
        .change(11, "feature/issue-1", |c| c.closes(1))
        .change(12, "feature/issue-2", |c| c.closes(2))
        .change(13, "feature/issue-1", |c| c.author("someone").closes(1));
    let tokens = tokens(&world);
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let (mut r, made) = reader(site, Arc::clone(&tokens));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    let now = world.now().secs();
    let running = BTreeMap::from([("web".to_owned(), BTreeSet::from([7]))]);
    r.read(
        &s,
        &mut reads,
        &running,
        &BTreeSet::new(),
        &BTreeMap::new(),
        now,
    )
    .await;
    let read = &reads["web"];
    assert_eq!(read.count, Ok(1), "{read:?}");
    assert_eq!(
        read.ran,
        BTreeSet::from([7]),
        "it starts from the issues last running"
    );
    let numbers: Vec<u64> = read.pulls.iter().map(|p| p.number).collect();
    assert_eq!(numbers, [11, 12, 13]);
    assert_eq!(
        read.pulls.iter().map(|p| p.by_bot).collect::<Vec<_>>(),
        [true, true, false]
    );
    assert!(read.bodies.is_empty(), "no factory refreshed, no body read");
    assert!(forgot(&tokens).is_empty());

    // Not due again yet: nothing is asked.
    let sent = world.sent();
    r.read(
        &s,
        &mut reads,
        &running,
        &BTreeSet::new(),
        &BTreeMap::new(),
        now + 30,
    )
    .await;
    assert_eq!(world.sent(), sent);
    assert_eq!(made.load(Ordering::SeqCst), 1, "the site is made once");
}

/// The refresh scheduler gets each pull request with its merge state as the
/// code host gave it: only a conflict asks, and `Unknown`, while the site
/// works it out, is neither a conflict nor mergeable.
#[tokio::test]
async fn only_a_conflict_the_code_host_has_worked_out_asks_a_refresh() {
    let world = conflicting(World::new(), 11, 1, Mergeable::No(NotMergeable::Conflict));
    let world = conflicting(world, 12, 2, Mergeable::Unknown);
    let world = conflicting(world, 13, 3, Mergeable::Yes);
    let tokens = tokens(&world);
    let (mut r, _) = reader(Arc::new(FakeSite::new(&world)), tokens);
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let read = &reads["web"];
    assert_eq!(read.count, Ok(3));
    let states: Vec<Mergeable> = read.pulls.iter().map(|p| p.merge_state).collect();
    assert_eq!(
        states,
        [
            Mergeable::No(NotMergeable::Conflict),
            Mergeable::Unknown,
            Mergeable::Yes
        ]
    );
    // No paths, every file read: nothing for the overlap hold to compare.
    let first = &read.pulls[0];
    assert!(first.files.is_empty() && first.all_files);
    assert_eq!(first.closes[0].marks, awaiting());
    let d = decide(&read.pulls, &BTreeMap::new(), &Line::default(), 1_000);
    let asked: Vec<u64> = d.asks.iter().map(|a| a.pr).collect();
    assert_eq!(asked, [11]);
}

/// A draft is read as one: it shows in what the refresh decision saw.
#[tokio::test]
async fn a_draft_is_read_as_a_draft() {
    let world = World::new().ticket(1, |t| t.mark(Mark::State(State::NeedsPerson)));
    world.push("finish/issue-1", "work", FACTORY);
    let site = FakeSite::new(&world);
    let mut w = site
        .code_host_writes(&Actor::Ours(Scope::Full), CALLER)
        .unwrap();
    w.open_change(&NewChange {
        head: Branch::new("finish/issue-1").unwrap(),
        base: Branch::new("main").unwrap(),
        title: "Finish".to_owned(),
        body: Body::Text(String::new()),
        draft: true,
        closes: vec![tehas_ports::BlueprintNo::from(
            std::num::NonZeroU64::new(1).unwrap(),
        )],
    })
    .unwrap();
    drop(w);
    let (mut r, _) = reader(Arc::new(site), tokens(&world));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let read = &reads["web"];
    assert_eq!(read.pulls.len(), 1, "{read:?}");
    assert!(read.pulls[0].draft);
    assert!(read.pulls[0].seen().contains(&"pr draft".to_owned()));
}

/// More open pull requests than one read takes: no count, and no pull
/// request for the scheduler, never a count of what was seen.
#[tokio::test]
async fn more_than_one_read_takes_is_no_count_and_no_list() {
    let mut world = World::new();
    for n in 1..=u64::from(PULLS_MAX) + 1 {
        world = world.change(n, &format!("feature/issue-{n}"), |c| c);
    }
    let (mut r, _) = reader(Arc::new(FakeSite::new(&world)), tokens(&world));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let read = &reads["web"];
    let e = read.count.clone().unwrap_err();
    assert!(e.contains("more than 100 open pull requests"), "{e}");
    assert!(read.pulls.is_empty());
}

/// #1486: the read carries whether each issue a pull request closes is
/// open, so a conflicting pull request whose issue has closed is never
/// asked a refresh.
#[tokio::test]
async fn a_closed_issue_is_read_as_closed_and_its_pull_request_not_asked() {
    let world = World::new()
        .ticket(1, |t| {
            t.mark(Mark::State(State::AwaitingMerge))
                .closed(CloseReason::Done)
        })
        .change(11, "feature/issue-1", |c| c.closes(1));
    let (mut r, _) = reader(Arc::new(FakeSite::new(&world)), tokens(&world));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let read = &reads["web"];
    let [p] = read.pulls.as_slice() else {
        panic!("one pull request: {read:?}");
    };
    assert_eq!(p.closes.len(), 1, "{p:?}");
    assert!(!p.closes[0].open, "{p:?}");
    let conflict = Open {
        merge_state: Mergeable::No(NotMergeable::Conflict),
        ..p.clone()
    };
    let mut open = conflict.clone();
    open.closes[0].open = true;
    let line = Line {
        busy: Vec::new(),
        ordered: true,
    };
    let now = world.now().secs();
    assert!(
        decide(&[conflict], &BTreeMap::new(), &line, now)
            .asks
            .is_empty()
    );
    assert_eq!(decide(&[open], &BTreeMap::new(), &line, now).asks.len(), 1);
}

/// A pull request past the files one read takes may change anything; the
/// rest of the read stands, and so does the count.
#[tokio::test]
async fn a_pull_request_past_the_files_bound_may_change_anything() {
    let world = World::new().ticket(1, |t| t.mark(Mark::State(State::AwaitingMerge)));
    let world = world.change(11, "feature/issue-1", |mut c| {
        c = c.closes(1);
        for f in 0..=FILES_MAX {
            c = c.file(&format!("src/f{f}.rs"), 1, 0);
        }
        c
    });
    let world = world.change(12, "feature/issue-2", |c| c.file("docs/a.md", 1, 0));
    let (mut r, _) = reader(Arc::new(FakeSite::new(&world)), tokens(&world));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let read = &reads["web"];
    // #11 awaits its merge; #12 closes nothing, so its issue's marks are
    // unseen and it counts too.
    assert_eq!(read.count, Ok(2), "{read:?}");
    assert!(!read.pulls[0].all_files, "the big one may change anything");
    assert!(read.pulls[0].files.is_empty());
    assert!(read.pulls[1].all_files);
    assert_eq!(read.pulls[1].files, ["docs/a.md"]);
}

/// #1736: the board answers `Cut` (one open pull request past the files
/// one read takes), so each change's files are read apart with
/// `changed_files`, which answers: the factory's read stands, with its
/// count and each change's files, and no factory loses its count.
#[tokio::test]
async fn a_cut_board_reads_each_change_s_files_apart() {
    let world = World::new()
        .ticket(1, |t| t.mark(Mark::State(State::AwaitingMerge)))
        .change(11, "feature/issue-1", |c| {
            c.closes(1).file("src/a.rs", 1, 0)
        })
        .change(12, "feature/issue-2", |c| c.file("docs/a.md", 1, 0));
    let faulty = Faulty::new(FakeSite::new(&world))
        .on(Op::Board(BoardOp::OpenChanges), Fault::Cut)
        .times(1);
    let (mut r, _) = reader(Arc::new(faulty), tokens(&world));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let read = &reads["web"];
    assert_eq!(read.count, Ok(2), "{read:?}");
    assert!(read.pulls.iter().all(|p| p.all_files), "{read:?}");
    assert_eq!(read.pulls[0].files, ["src/a.rs"]);
    assert_eq!(read.pulls[1].files, ["docs/a.md"]);
}

/// #1736, failing closed: when the board answers `Cut` and the site will
/// not list a change's files (`Refused(Unsupported)`, any refusal) or
/// gives an answer that cannot be read (any `Unread`, which would stay so
/// until the pull request closes), that change is read as cut, so it may
/// change anything; the rest of the read and the factory's count stand,
/// never a failed read.
#[tokio::test]
async fn a_refused_files_read_counts_the_change_as_cut() {
    for fault in [
        Fault::Refused(Refusal::Unsupported),
        Fault::Refused(Refusal::Invalid),
        Fault::Cut,
        Fault::Malformed,
        Fault::Inconsistent,
    ] {
        let world = World::new()
            .ticket(1, |t| t.mark(Mark::State(State::AwaitingMerge)))
            .change(11, "feature/issue-1", |c| {
                c.closes(1).file("src/a.rs", 1, 0)
            });
        let faulty = Faulty::new(FakeSite::new(&world))
            .on(Op::Board(BoardOp::OpenChanges), Fault::Cut)
            .times(1)
            .on(Op::CodeHost(CodeHostOp::ChangedFiles), fault);
        let (mut r, _) = reader(Arc::new(faulty), tokens(&world));
        let s = settings_with(Some(3));
        let mut reads = BTreeMap::new();
        read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
        let read = &reads["web"];
        assert_eq!(read.count, Ok(1), "{fault:?}: {read:?}");
        let [p] = read.pulls.as_slice() else {
            panic!("one pull request: {read:?}");
        };
        assert!(!p.all_files, "{fault:?}: it may change anything");
        assert!(p.files.is_empty());
    }
}

/// #824: the bodies of the issues that run or may start are read apart,
/// each with its own answer: one that cannot be read is left out.
#[tokio::test]
async fn the_bodies_of_busy_issues_are_read_for_their_paths() {
    let world = World::new()
        .blueprint(4, |b| b.body("Edit `src/q.rs`."))
        .blueprint(9, |b| b.body("Nothing named."));
    let (mut r, _) = reader(Arc::new(FakeSite::new(&world)), tokens(&world));
    let s = settings_with(None);
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[4, 9, 10]).await;
    assert_eq!(
        reads["web"].bodies,
        BTreeMap::from([(4, vec!["src/q.rs".to_owned()]), (9, Vec::new())])
    );
}

/// A credential the code host no longer takes (`SignedOut`) is forgotten
/// once; a refusal (`Forbidden`) keeps it. Either stops the read there: the
/// busy issue's body, which the site would give, is not read.
#[tokio::test]
async fn a_refused_read_stops_and_only_a_sign_out_forgets() {
    for (fault, forgets) in [(Fault::SignedOut, true), (Fault::Forbidden, false)] {
        let world = World::new().blueprint(4, |b| b.body("Edit `src/q.rs`."));
        let faulty = Faulty::new(FakeSite::new(&world)).on(Op::Board(BoardOp::OpenChanges), fault);
        let tokens = tokens(&world);
        let (mut r, _) = reader(Arc::new(faulty), Arc::clone(&tokens));
        let s = settings_with(Some(3));
        let mut reads = BTreeMap::new();
        read_once(&mut r, &s, &mut reads, world.now().secs(), &[4]).await;
        let read = &reads["web"];
        assert!(read.count.is_err(), "{read:?}");
        assert!(read.pulls.is_empty(), "{fault:?}");
        assert!(read.bodies.is_empty(), "{fault:?}: the body was not read");
        let want = match forgets {
            true => vec![Asked::Forget(covers(), None)],
            false => Vec::new(),
        };
        assert_eq!(forgot(&tokens), want, "{fault:?}");
    }
}

/// A refusal on the bodies' read: a sign-out forgets once and a refusal
/// keeps the credential; the count from the open changes stands either way.
#[tokio::test]
async fn a_refused_body_read_keeps_the_count() {
    for (fault, forgets) in [(Fault::SignedOut, true), (Fault::Forbidden, false)] {
        let world = World::new()
            .ticket(1, |t| t.mark(Mark::State(State::AwaitingMerge)))
            .change(11, "feature/issue-1", |c| c.closes(1))
            .blueprint(4, |b| b.body("Edit `src/q.rs`."));
        let faulty =
            Faulty::new(FakeSite::new(&world)).on(Op::Blueprints(BlueprintsOp::Several), fault);
        let tokens = tokens(&world);
        let (mut r, _) = reader(Arc::new(faulty), Arc::clone(&tokens));
        let s = settings_with(Some(3));
        let mut reads = BTreeMap::new();
        read_once(&mut r, &s, &mut reads, world.now().secs(), &[4]).await;
        let read = &reads["web"];
        assert_eq!(read.count, Ok(1), "{fault:?}: {read:?}");
        assert_eq!(read.pulls.len(), 1);
        assert!(read.bodies.is_empty());
        let want = match forgets {
            true => vec![Asked::Forget(covers(), None)],
            false => Vec::new(),
        };
        assert_eq!(forgot(&tokens), want, "{fault:?}");
    }
}

/// Who the factory's account is is read once; a refusal there is forgotten
/// once and no factory is read.
#[tokio::test]
async fn a_refused_who_am_i_is_forgotten_once_and_reads_nothing() {
    let world = World::new().change(11, "feature/issue-1", |c| c);
    let faulty =
        Faulty::new(FakeSite::new(&world)).on(Op::Identity(IdentityOp::Me), Fault::SignedOut);
    let tokens = tokens(&world);
    let (mut r, _) = reader(Arc::new(faulty), Arc::clone(&tokens));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let e = reads["web"].count.clone().unwrap_err();
    assert!(e.starts_with("who the App is: "), "{e}");
    assert_eq!(forgot(&tokens), [Asked::Forget(covers(), None)]);
}

/// A failure that is not a refusal keeps the credential and the site, and
/// the factory waits the same interval before it is read again.
#[tokio::test]
async fn a_failed_read_keeps_the_credential_and_waits_the_same_interval() {
    let until = At::new(2_000_000);
    for fault in [
        Fault::Timeout,
        Fault::Unreachable,
        Fault::Server { applied: false },
        Fault::Spent {
            pool: Pool::Priced,
            until,
        },
        Fault::Inconsistent,
        Fault::Malformed,
    ] {
        let world = World::new().change(11, "feature/issue-1", |c| c);
        let faulty = Faulty::new(FakeSite::new(&world)).on(Op::Board(BoardOp::OpenChanges), fault);
        let tokens = tokens(&world);
        let (mut r, made) = reader(Arc::new(faulty), Arc::clone(&tokens));
        let s = settings_with(Some(3));
        let mut reads = BTreeMap::new();
        let now = world.now().secs();
        read_once(&mut r, &s, &mut reads, now, &[]).await;
        let read = reads["web"].clone();
        assert!(read.count.is_err(), "{fault:?}: {read:?}");
        assert!(
            read.pulls.is_empty(),
            "an unreadable answer is never an empty one"
        );
        read_once(&mut r, &s, &mut reads, now + 30, &[]).await;
        assert_eq!(reads["web"], read, "not read again within EVERY");
        read_once(&mut r, &s, &mut reads, now + EVERY, &[]).await;
        assert_eq!(reads["web"].at, now + EVERY);
        assert!(forgot(&tokens).is_empty(), "{fault:?}");
        assert_eq!(made.load(Ordering::SeqCst), 1);
    }
}

/// The turn's deadline is every handle's: past it nothing is sent and the
/// read says it timed out.
#[tokio::test]
async fn a_read_past_its_deadline_sends_nothing() {
    let world = World::new().change(11, "feature/issue-1", |c| c);
    let past = FakeSite::new(&world).until(At::new(world.now().secs() - 1));
    let (mut r, _) = reader(past, tokens(&world));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let e = reads["web"].count.clone().unwrap_err();
    assert!(e.contains("did not answer within"), "{e}");
    assert_eq!(world.sent(), 0);
}

/// A `within` under a second is a deadline of one second, never one
/// already past: the read goes out.
#[tokio::test]
async fn a_deadline_under_a_second_is_one_second() {
    let world = World::new()
        .ticket(1, |t| t.mark(Mark::State(State::AwaitingMerge)))
        .change(11, "feature/issue-1", |c| c.closes(1));
    for within in [Duration::ZERO, Duration::from_millis(200)] {
        let (r, _) = reader(Arc::new(FakeSite::new(&world)), tokens(&world));
        let mut r = r.with_within(within);
        let s = settings_with(Some(3));
        let mut reads = BTreeMap::new();
        read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
        assert_eq!(reads["web"].count, Ok(1), "{within:?}");
    }
}

#[test]
fn no_reader_marks_the_wip_unread_and_keeps_the_time_of_the_first_mark() {
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    unreadable(&s, &mut reads, &BTreeSet::new(), 1_000, "no secrets");
    unreadable(&s, &mut reads, &BTreeSet::new(), 1_030, "no secrets");
    assert_eq!(reads["web"].at, 1_000);
    assert!(due(&s, &reads, &BTreeSet::new(), 1_000 + EVERY).contains(&"web"));
    unreadable(&s, &mut reads, &BTreeSet::new(), 1_060, "another reason");
    assert_eq!(reads["web"].at, 1_060);
}

#[tokio::test]
async fn a_factory_without_a_wip_is_never_asked_about() {
    let world = World::new();
    let (mut r, made) = reader(Arc::new(FakeSite::new(&world)), tokens(&world));
    let s = settings_with(None);
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    assert!(reads.is_empty());
    assert_eq!(world.sent(), 0);
    assert_eq!(made.load(Ordering::SeqCst), 0);
}

/// A factory whose refreshes industry schedules is read with no `wip`.
#[test]
fn a_factory_industry_refreshes_is_due_without_a_wip() {
    let s = settings_with(None);
    let reads = BTreeMap::new();
    assert!(due(&s, &reads, &BTreeSet::new(), 1_000).is_empty());
    let refresh = BTreeSet::from(["web".to_owned()]);
    assert_eq!(due(&s, &reads, &refresh, 1_000), ["web"]);
}

/// A change as the code host gives it, built by hand for what the fake
/// World cannot hold: a fork's branch.
fn change(n: u64, branch: &str) -> ChangeItem {
    let mut c = ChangeDigest::new(
        ChangeNo::new(n).unwrap(),
        ChangeState::Open,
        Branch::new(branch).unwrap(),
        CommitId::new("abc1234").unwrap(),
        Branch::new("main").unwrap(),
        CommitId::new("abc1230").unwrap(),
        At::new(0),
        At::new(0),
        WebLink::new("https://example.test/c").unwrap(),
    );
    c.merge_state = Mergeable::No(NotMergeable::Conflict);
    ChangeItem::new(c)
}

/// What the code host leaves out is read the safe way: no author is not
/// the bot's, files not asked for may be more than were read, and a fork's
/// or a draft's state is carried as given.
#[test]
fn a_change_reads_into_what_the_scheduler_sees() {
    let mut fork = change(9, "feature/issue-4");
    fork.change.from_fork = true;
    fork.change.draft = true;
    fork.change.marks = vec![
        Mark::State(State::Refreshing),
        Mark::State(State::AwaitingMerge),
    ];
    let site = FakeSite::new(&World::new());
    let got = open_of(&fork, FACTORY, &site, false);
    // Each mark kept by its name as the site spells it, sorted.
    let mut names: Vec<String> = fork
        .change
        .marks
        .iter()
        .map(|m| site.mark_name(m))
        .collect();
    names.sort();
    assert_eq!(got.labels.iter().cloned().collect::<Vec<_>>(), names);
    assert!(got.cross_repo);
    assert!(got.draft);
    assert!(!got.by_bot, "no author named: not the bot's");
    assert!(!got.all_files, "files not read may be anything");
    assert!(got.closes_read, "nothing closed, nothing unread");
    assert_eq!(got.branch, "feature/issue-4");
    assert_eq!(got.head_sha, "abc1234");
    let d = decide(&[got], &BTreeMap::new(), &Line::default(), 1_000);
    assert!(d.asks.is_empty(), "a fork's is never asked for");
}

/// A cycle's pull request from any branch is asked for, as the factory's own
/// scan refreshed it: a `finish/issue-<n>` draft after a stop, a
/// `lean/issue-<n>`, a `feature/issue-<n>`. The factory checks it again.
#[tokio::test]
async fn a_bot_pull_request_from_any_branch_is_asked_for() {
    let world = World::new()
        .ticket(5, |t| t.mark(Mark::State(State::NeedsPerson)))
        .ticket(6, |t| t.mark(Mark::State(State::AwaitingMerge)))
        .ticket(7, |t| t.mark(Mark::State(State::AwaitingMerge)));
    let conflict = Mergeable::No(NotMergeable::Conflict);
    let world = world
        .change(15, "finish/issue-5", |c| c.closes(5).merge_state(conflict))
        .change(16, "lean/issue-6", |c| c.closes(6).merge_state(conflict))
        .change(17, "feature/issue-7-x", |c| {
            c.closes(7).merge_state(conflict)
        });
    let (mut r, _) = reader(Arc::new(FakeSite::new(&world)), tokens(&world));
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let d = decide(
        &reads["web"].pulls,
        &BTreeMap::new(),
        &Line::default(),
        1_000,
    );
    let asked: Vec<u64> = d.asks.iter().map(|a| a.pr).collect();
    assert_eq!(asked, [15, 16, 17]);
}

/// A pass the bridge drops before it ends may have sent: the read is a
/// timeout, never an answer.
#[tokio::test]
async fn a_pass_the_bridge_drops_is_no_answer() {
    let world = World::new().change(11, "feature/issue-1", |c| c);
    let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
    let dropped: Bridge = Arc::new(|_pass| Box::pin(async { false }));
    let mut r = Reader::new(Wiring {
        site_of: Box::new(move |_: &str| Ok((Arc::clone(&site), covers()))),
        tokens: tokens(&world),
        caller: CALLER,
        bridge: dropped,
        overrun: OVERRUN,
    });
    let s = settings_with(Some(3));
    let mut reads = BTreeMap::new();
    read_once(&mut r, &s, &mut reads, world.now().secs(), &[]).await;
    let e = reads["web"].count.clone().unwrap_err();
    assert!(e.contains("did not answer within"), "{e}");
}
