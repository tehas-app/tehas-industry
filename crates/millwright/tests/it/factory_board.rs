//! What the tehas adapter reads of the factory's repository, on tehas's
//! fake site as the operator (I4 slice 16): the sweep's stops and queue,
//! park-evidence's label changes and park comment, and an epic's chain.
//! The lines are the verbs' own, word for word.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;

use factory_api::{History, Status};
use millwright::Said;
use millwright::facts::{APPROVE, NEEDS_PERSON};
use millwright::{
    Chain, Listed, NotRead, Park, ParkReads, ReadFound, Sites, SweepReads, part_line,
};
use tehas_ports::fake::{BoardOp, CodeHostOp, FakeSite, Fault, Faulty, Op, TicketsOp, World};
use tehas_ports::{
    AccountKind, Act, Actor, At, BlockerState, BoardAsk, ChangeState, Depth, Happened, Item,
    ItemName, Mark, Marker, MarkerKind, Part, ProjectName, Ref, Site, Standing, State, TicketKey,
    WorkItem,
};

const REPO: &str = "acme/web";
/// 2026-01-01T00:00:00Z.
const JAN1: i64 = 1_767_225_600;
const DAY: i64 = 86_400;
const RUNNING: Mark = Mark::State(State::Running);
const BLOCK: Mark = Mark::Act(Act::Block);

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn blocked(by: &[u64]) -> Marker {
    Marker::Blocked {
        by: by.iter().map(|n| Ref::Here(key(*n))).collect(),
    }
}

/// A world of acme/web at the first of January, alice a person and the
/// factory's own bot beside her.
fn world() -> World {
    let w = World::new()
        .named(REPO)
        .with_account("alice", AccountKind::Person, Standing::Write)
        .with_account("f-bot", AccountKind::Bot, Standing::Write);
    w.set_now(At::new(JAN1));
    w
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

fn faulty(w: &World, op: Op, fault: Fault) -> Arc<dyn Site> {
    Arc::new(Faulty::new(FakeSite::new(w)).on(op, fault))
}

/// Issue `n` of `w` as the chain reads it, whole.
fn item(w: &World, n: u64) -> WorkItem {
    let site = site(w);
    let mut board = site
        .board(&Actor::Operator, port_site::callers::MILLWRIGHT)
        .unwrap();
    board
        .work_item(&key(n), &BoardAsk::new(Depth::All))
        .unwrap()
}

async fn stops(site: &Arc<dyn Site>) -> Result<Vec<String>, String> {
    millwright::stops(site, &Said::default()).await
}

async fn chain(w: &World, n: u64) -> Chain {
    chain_with(&site(w), &|_: &str| Err("no other repository".into()), n).await
}

async fn chain_with(site: &Arc<dyn Site>, sites: &Sites<'_>, n: u64) -> Chain {
    millwright::chain(site, &Said::default(), sites, REPO, n).await
}

// The sweep.

#[tokio::test(flavor = "current_thread")]
async fn a_stop_is_when_the_mark_last_went_on_and_one_in_review_is_not_stopped() {
    let w = world()
        .ticket(5, |t| {
            t.title("five")
                .mark(NEEDS_PERSON)
                .event(
                    Happened::Marked(NEEDS_PERSON),
                    Some("f-bot"),
                    Some(At::new(JAN1 + 3600)),
                )
                .event(
                    Happened::Marked(Mark::Epic),
                    Some("alice"),
                    Some(At::new(JAN1 + 7200)),
                )
        })
        // No event of the mark: the time the issue last changed.
        .ticket(6, |t| t.title("six").mark(NEEDS_PERSON))
        // In review: an open change closes it.
        .ticket(7, |t| t.title("seven").mark(NEEDS_PERSON))
        .change(20, "feature/issue-7", |c| c.closes(7))
        // A closed change that closed nothing leaves 8 stopped.
        .ticket(8, |t| t.title("eight").mark(NEEDS_PERSON))
        .change(21, "feature/issue-8", |c| {
            c.closes(8).state(ChangeState::Closed { at: At::new(JAN1) })
        })
        .ticket(9, |t| t.title("not stopped"));
    assert_eq!(
        stops(&site(&w)).await.unwrap(),
        [
            "stopped 5 2026-01-01T01:00:00Z",
            "stopped 6 2026-01-01T00:00:00Z",
            "stopped 8 2026-01-01T00:00:00Z",
        ]
    );
    assert!(stops(&site(&world())).await.unwrap().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn stops_that_are_not_read_whole_are_no_stops() {
    let w = world().ticket(5, |t| t.mark(NEEDS_PERSON));
    let cut = stops(&faulty(&w, Op::Board(BoardOp::OpenWork), Fault::Cut)).await;
    assert_eq!(
        cut,
        Err("the stopped issues: more than 200, past the bound this read takes".into())
    );
    let down = stops(&faulty(
        &w,
        Op::Board(BoardOp::OpenWork),
        Fault::Server { applied: false },
    ))
    .await;
    assert_eq!(
        down,
        Err("the stopped issues: the site failed; it may have been sent".into())
    );
    // One issue that does not read fails them all: here, more open changes
    // close 6 than the read takes.
    let mut w = w.ticket(6, |t| t.mark(NEEDS_PERSON));
    for n in 100..121 {
        w = w.change(n, &format!("b{n}"), |c| c.closes(6));
    }
    let one = stops(&site(&w)).await;
    assert_eq!(one, Err("#6: the answer is longer than its bound".into()));
}

#[tokio::test(flavor = "current_thread")]
async fn queued_leaves_out_running_stopped_and_held() {
    let w = world()
        .ticket(1, |t| t.mark(APPROVE))
        .ticket(2, |t| t.mark(APPROVE).mark(RUNNING))
        .ticket(3, |t| t.mark(APPROVE).mark(NEEDS_PERSON))
        .ticket(4, |t| t.mark(APPROVE))
        .ticket(5, |t| t)
        .ticket(6, |t| {
            t.mark(APPROVE).closed(tehas_ports::CloseReason::Done)
        })
        .ticket(10, |t| t.mark(APPROVE))
        // A change with the mark is no issue.
        .change(11, "b", |c| c.mark(APPROVE));
    let said = Said::default();
    let n = millwright::queued(&site(&w), &said, &["4".into()]).await;
    assert_eq!(n, Ok(2));
    let n = millwright::queued(&site(&w), &said, &[]).await;
    assert_eq!(n, Ok(3));
    let cut = millwright::queued(
        &faulty(&w, Op::Tickets(TicketsOp::List), Fault::Cut),
        &said,
        &[],
    )
    .await;
    assert_eq!(
        cut,
        Err("the ready issues: more than 1000, past the bound this read takes".into()),
        "a count that is not whole is no count"
    );
}

/// The sweep's reads: the host's answers as given, and GitHub's from the
/// site, each named in `asked` as the sweep comes to it, and each line the
/// sweep gives out after the read it came from.
struct Reads {
    site: Arc<dyn Site>,
    rt: tokio::runtime::Runtime,
    history: String,
    asked: std::cell::RefCell<Vec<&'static str>>,
    /// The host's section that breaks off after its lines.
    cut: &'static str,
}

impl Reads {
    fn new(site: Arc<dyn Site>, history: serde_json::Value) -> Reads {
        Reads {
            site,
            rt: millwright::site_runtime().unwrap(),
            history: serde_json::json!({"api": 1, "runs": history}).to_string(),
            asked: std::cell::RefCell::new(Vec::new()),
            cut: "",
        }
    }

    fn ask(&self, what: &'static str) {
        self.asked.borrow_mut().push(what);
    }

    /// How the host's section `what` ends: `code`, or broken off.
    fn end(&self, what: &str, code: u8) -> Result<u8, NotRead> {
        if self.cut == what {
            return Err(NotRead::NoAnswer("stopped".into()));
        }
        Ok(code)
    }

    /// The sweep's exit code, and its lines as given out joined by `|`,
    /// each after `>` and the read it came after, so a line held to the
    /// end shows.
    fn sweep(&self) -> (u8, String) {
        self.tagged(|out| millwright::sweep(self, "t1", "30", out))
    }

    /// `verb`'s exit code, and the lines it gave out tagged as
    /// [`Reads::sweep`] says.
    fn tagged(&self, verb: impl FnOnce(&mut dyn FnMut(&str)) -> u8) -> (u8, String) {
        let mut lines = Vec::new();
        let code = verb(&mut |l| {
            let after = self.asked.borrow().last().copied().unwrap_or("");
            lines.push(format!("{after}>{l}"));
        });
        (code, lines.join("|"))
    }
}

impl SweepReads for Reads {
    fn status(&self) -> Result<Status, NotRead> {
        self.ask("status");
        let mut status: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../vendor/tehas/api/status.quiet.json"
        ))
        .unwrap();
        let changed = serde_json::json!({"api": 1, "stale": false, "state": "warn",
            "reasons": ["a", "b"], "demand": {"waiting": 1}, "room": {"cycles": 3, "slice": 2}});
        for (k, v) in changed.as_object().unwrap() {
            status[k] = v.clone();
        }
        Status::parse(&status.to_string()).map_err(|e| NotRead::Malformed(e.to_string()))
    }

    fn dispatch_log(&self) -> String {
        self.ask("log");
        "2026-01-01T10:00:00Z skip #4: a planning session is open on it\n".into()
    }

    fn queued(&self, held: &[String]) -> Result<usize, NotRead> {
        self.ask("queued");
        self.rt
            .block_on(millwright::queued(&self.site, &Said::default(), held))
            .map_err(NotRead::NoAnswer)
    }

    fn stopped(&self) -> Result<Vec<String>, NotRead> {
        self.ask("stopped");
        self.rt
            .block_on(millwright::stops(&self.site, &Said::default()))
            .map_err(NotRead::NoAnswer)
    }

    fn history(&self) -> Result<History, NotRead> {
        self.ask("history");
        History::parse(&self.history).map_err(|e| NotRead::Malformed(e.to_string()))
    }

    fn disk(&self) -> String {
        self.ask("disk");
        "fs /home/tehas 1024 9216 /\n".into()
    }
}

/// The sweep's issues: 1 and 4 ready, 4 held by the dispatcher's last
/// poll; 5 stopped when the factory marked it, 6 stopped with no event of
/// the mark, its newest work run a start the factory refused.
fn swept() -> World {
    world()
        .ticket(1, |t| t.mark(APPROVE))
        .ticket(4, |t| t.mark(APPROVE))
        .ticket(5, |t| {
            t.mark(NEEDS_PERSON).event(
                Happened::Marked(NEEDS_PERSON),
                Some("f-bot"),
                Some(At::new(JAN1 + 3600)),
            )
        })
        .ticket(6, |t| t.mark(NEEDS_PERSON))
}

fn refused_6() -> serde_json::Value {
    serde_json::json!([
        {"kind": "work", "issue": 5, "outcome": "parked", "progress": {"step": "develop"}},
        {"kind": "work", "issue": 6, "outcome": "refused"}
    ])
}

/// The sweep's lines as the verb prints them, in order, with GitHub
/// answering: the factory's status, the queue less what the dispatcher
/// holds, each stop with `refused` where the history says so, the disk,
/// and 0.
#[test]
fn the_sweep_prints_health_room_demand_queue_stops_and_disk_and_exits_0() {
    let w = swept();
    let reads = Reads::new(site(&w), refused_6());
    assert_eq!(
        reads.sweep(),
        (
            0,
            "status>health warn a; b|status>free 2|status>waiting 1|queued>queued 1|\
             history>stopped 5 2026-01-01T01:00:00Z|history>stopped 6 2026-01-01T00:00:00Z refused|\
             disk>disk / 1024 9216 30"
                .into()
        )
    );
    assert_eq!(
        *reads.asked.borrow(),
        ["status", "log", "queued", "stopped", "history", "disk"]
    );
    assert!(w.wrote().is_empty(), "the sweep writes nothing");
    // No stops: the history is not asked, and the disk still comes last.
    let w = world().ticket(1, |t| t.mark(APPROVE));
    let reads = Reads::new(site(&w), refused_6());
    assert_eq!(
        reads.sweep(),
        (
            0,
            "status>health warn a; b|status>free 2|status>waiting 1|queued>queued 1|\
             disk>disk / 1024 9216 30"
                .into()
        )
    );
    assert!(!reads.asked.borrow().contains(&"history"));
}

/// Stops GitHub did not give end the lines after the queue, with 1: no
/// stop and no disk line that would read as none.
#[test]
fn the_sweep_ends_at_stops_not_read_with_1() {
    let w = swept();
    let s = faulty(&w, Op::Board(BoardOp::OpenWork), Fault::Cut);
    let reads = Reads::new(s, refused_6());
    assert_eq!(
        reads.sweep(),
        (
            1,
            "status>health warn a; b|status>free 2|status>waiting 1|queued>queued 1".into()
        )
    );
    assert_eq!(
        *reads.asked.borrow(),
        ["status", "log", "queued", "stopped"]
    );
}

// park-evidence.

/// Issue 12 after its last run ended on the second: alice put tehas:ready
/// on before it and took it off after, the bot took a label off, and the
/// factory and a person commented.
fn parked() -> World {
    world().ticket(12, |t| {
        t.title("parked")
            .mark(NEEDS_PERSON)
            .event(
                Happened::Marked(APPROVE),
                Some("alice"),
                Some(At::new(JAN1 + DAY / 2)),
            )
            .event(
                Happened::Unmarked(APPROVE),
                Some("alice"),
                Some(At::new(JAN1 + 2 * DAY)),
            )
            .event(
                Happened::Unmarked(Mark::Epic),
                Some("f-bot"),
                Some(At::new(JAN1 + 2 * DAY + 3600)),
            )
            .event(
                Happened::Unmarked(Mark::Epic),
                None,
                Some(At::new(JAN1 + 3 * DAY)),
            )
            .comment("f-bot", "cycle stopped: first")
            .comment("alice", "a person")
            .comment("f-bot", "cycle stopped: newest")
    })
}

#[tokio::test(flavor = "current_thread")]
async fn park_evidence_names_a_persons_label_changes_since_the_end_and_the_newest_park() {
    let w = parked();
    let s = site(&w);
    let ready = s.mark_name(&APPROVE);
    let end = Some(At::new(JAN1 + DAY));
    let park = millwright::park(&s, &Said::default(), 12, end)
        .await
        .unwrap();
    assert_eq!(
        park,
        Park {
            label_changes: vec![
                format!("2026-01-03T00:00:00Z unlabeled {ready} by alice"),
                "tehas:ready was taken off by a person: leave the issue out of the queue".into(),
            ],
            comment: "cycle stopped: newest".into(),
        },
        "a bot's change, one by nobody and one before the end do not count"
    );
    // With no end every change counts; on again after off is a re-approval.
    let w = parked().ticket(12, |t| {
        t.event(
            Happened::Marked(APPROVE),
            Some("alice"),
            Some(At::new(JAN1 + 4 * DAY)),
        )
    });
    let park = millwright::park(&site(&w), &Said::default(), 12, None)
        .await
        .unwrap();
    assert_eq!(
        park.label_changes,
        [
            format!("2026-01-01T12:00:00Z labeled {ready} by alice"),
            format!("2026-01-03T00:00:00Z unlabeled {ready} by alice"),
            format!("2026-01-05T00:00:00Z labeled {ready} by alice"),
        ]
    );
}

impl Reads {
    /// park-evidence 12's exit code and its lines, as [`Reads::sweep`].
    fn park_evidence(&self) -> (u8, String) {
        self.tagged(|out| millwright::park_evidence(self, "t1", 12, "30", out))
    }
}

impl ParkReads for Reads {
    fn disk(&self) -> String {
        self.ask("disk");
        "fs /home/tehas 1024 9216 /\n".into()
    }

    fn runs(&self, n: u64) -> Result<History, NotRead> {
        assert_eq!(n, 12);
        self.ask("runs");
        History::parse(&self.history).map_err(|e| NotRead::Malformed(e.to_string()))
    }

    fn park(&self, n: u64, end: Option<At>) -> Result<Park, NotRead> {
        self.ask("park");
        self.rt
            .block_on(millwright::park(&self.site, &Said::default(), n, end))
            .map_err(NotRead::NoAnswer)
    }

    fn failing(&self, n: u64, out: &mut dyn FnMut(&str)) -> Result<u8, NotRead> {
        self.ask("failing");
        out(&format!("run /home/tehas/tehas/logs/work-{n}-2.jsonl"));
        out("      2 FAILED: test/a_test.sh: one");
        self.end("failing", 0)
    }

    fn branch(&self, n: u64, out: &mut dyn FnMut(&str)) -> Result<u8, NotRead> {
        self.ask("branch");
        out(&format!("feature/issue-{n}-fix"));
        // The branch's exit is not the verb's.
        self.end("branch", 1)
    }

    fn uncommitted(&self, _: u64, out: &mut dyn FnMut(&str)) -> Result<u8, NotRead> {
        self.ask("uncommitted");
        out("none");
        // A code no other section gives: the verb's exit is this one's.
        self.end("uncommitted", 3)
    }
}

/// park-evidence's lines as the verb prints them, in order, with GitHub
/// answering: the disk, the last runs, a person's label changes since the
/// last end (the second), the newest park comment, and the host's three
/// sections; the exit is the last section's, 3, not the others' 0 and 1.
#[test]
fn park_evidence_reads_the_disk_the_runs_the_labels_and_the_comment() {
    let w = parked();
    let ready = site(&w).mark_name(&APPROVE);
    let reads = Reads::new(site(&w), parked_runs());
    assert_eq!(
        reads.park_evidence(),
        (
            3,
            format!(
                ">== disk now (bytes: mount, free, total, floor)|disk>disk / 1024 9216 30|\
                 disk>== last runs|\
                 runs>2026-01-01T00:00:00Z done step=develop cap=- kind=- provider=false|\
                 runs>2026-01-02T00:00:00Z parked step=review cap=verify-failed kind=test provider=true|\
                 runs>== label changes by a person since the last end|\
                 park>2026-01-03T00:00:00Z unlabeled {ready} by alice|\
                 park>tehas:ready was taken off by a person: leave the issue out of the queue|\
                 park>== park comment|park>cycle stopped: newest|\
                 park>== failing checks (gate lines from the newest run)|\
                 failing>run /home/tehas/tehas/logs/work-12-2.jsonl|\
                 failing>      2 FAILED: test/a_test.sh: one|\
                 failing>== the run's branch against main|branch>feature/issue-12-fix|\
                 branch>== uncommitted work in the kept worktree|uncommitted>none"
            )
        )
    );
    assert_eq!(
        *reads.asked.borrow(),
        ["disk", "runs", "park", "failing", "branch", "uncommitted"]
    );
    assert!(w.wrote().is_empty(), "park-evidence writes nothing");
}

/// Issue 12's runs: done on the first, parked on the second.
fn parked_runs() -> serde_json::Value {
    serde_json::json!([
        {"kind": "work", "issue": 12, "ended": "2026-01-01T00:00:00Z", "outcome": "done",
         "progress": {"step": "develop"}, "provider": false},
        {"kind": "work", "issue": 12, "ended": "2026-01-02T00:00:00Z", "outcome": "parked",
         "progress": {"step": "review"}, "cap": "verify-failed", "failureKind": "test",
         "provider": true}
    ])
}

/// A park read GitHub did not give prints no label change and no comment,
/// which would read as none, and still the host's sections; 2 whatever
/// the last section's exit.
#[test]
fn park_evidence_with_the_park_not_read_prints_the_host_and_exits_2() {
    let w = parked();
    let s = faulty(&w, Op::Board(BoardOp::WorkItem), Fault::Cut);
    let reads = Reads::new(s, parked_runs());
    assert_eq!(
        reads.park_evidence(),
        (
            2,
            ">== disk now (bytes: mount, free, total, floor)|disk>disk / 1024 9216 30|\
             disk>== last runs|\
             runs>2026-01-01T00:00:00Z done step=develop cap=- kind=- provider=false|\
             runs>2026-01-02T00:00:00Z parked step=review cap=verify-failed kind=test provider=true|\
             runs>== label changes by a person since the last end|\
             park>== park comment|\
             park>== failing checks (gate lines from the newest run)|\
             failing>run /home/tehas/tehas/logs/work-12-2.jsonl|\
             failing>      2 FAILED: test/a_test.sh: one|\
             failing>== the run's branch against main|branch>feature/issue-12-fix|\
             branch>== uncommitted work in the kept worktree|uncommitted>none"
                .into()
        )
    );
    assert_eq!(
        *reads.asked.borrow(),
        ["disk", "runs", "park", "failing", "branch", "uncommitted"]
    );
}

/// A section of the host that broke off says so after the lines it gave, in
/// its own place, and the verb exits 2: it is never taken for a section with
/// nothing to show. The sections after it are read all the same.
#[test]
fn park_evidence_says_which_section_of_the_host_broke_off() {
    let w = parked();
    for (cut, line, next) in [
        ("failing", "      2 FAILED: test/a_test.sh: one", "branch"),
        ("branch", "feature/issue-12-fix", "uncommitted"),
        ("uncommitted", "none", ""),
    ] {
        let mut reads = Reads::new(site(&w), parked_runs());
        reads.cut = cut;
        let (code, said) = reads.park_evidence();
        let broke = format!("{cut}>{line}|{cut}>NOT READ TO THE END: stopped");
        assert!(said.contains(&broke), "{said}");
        assert_eq!(said.matches("NOT READ").count(), 1, "{said}");
        assert!(said.contains(&format!("{next}>")), "{said}");
        assert_eq!(code, 2, "{cut}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_park_comment_is_cut_to_900_characters_and_none_is_none() {
    let long = format!("pi-rukas:handoff {}", "\u{e9}".repeat(1000));
    let w = world()
        .ticket(12, |t| t.comment("f-bot", &long))
        .ticket(13, |t| t.comment("alice", "no park here"));
    let s = site(&w);
    let park = millwright::park(&s, &Said::default(), 12, None)
        .await
        .unwrap();
    assert_eq!(park.comment.chars().count(), 900);
    assert_eq!(park.label_changes, ["none"]);
    let park = millwright::park(&s, &Said::default(), 13, None)
        .await
        .unwrap();
    assert_eq!(park.comment, "none");
}

#[tokio::test(flavor = "current_thread")]
async fn park_evidence_that_is_not_read_is_an_error() {
    let w = parked();
    let got = millwright::park(
        &faulty(&w, Op::Board(BoardOp::WorkItem), Fault::Cut),
        &Said::default(),
        12,
        None,
    )
    .await;
    assert_eq!(got, Err("#12: the answer is longer than its bound".into()));
    let got = millwright::park(&site(&w), &Said::default(), 99, None).await;
    assert_eq!(
        got,
        Err("#99: not found, or not visible to this actor".into())
    );
}

// The chain.

/// Epic 10 lists 11, closed, and 12, ready and blocked by 11 and the pull
/// request 30.
fn epic(pr: ChangeState) -> World {
    world()
        .ticket(10, |t| {
            t.title("E")
                .text("- one ticket 11\n- two ticket 12\ntext ticket 99")
        })
        .ticket(11, |t| t.title("a").closed(tehas_ports::CloseReason::Done))
        .ticket(12, |t| {
            t.title("b").mark(APPROVE).mark(BLOCK).comment_marked(
                "f-bot",
                "x",
                vec![blocked(&[11, 30])],
            )
        })
        .change(30, "c", |c| c.title("thirty").state(pr))
}

fn merged() -> ChangeState {
    ChangeState::Merged {
        at: At::new(JAN1),
        by: None,
        commit: None,
    }
}

#[tokio::test(flavor = "current_thread")]
async fn chain_lists_the_parts_where_they_are_and_the_head() {
    let c = chain(&epic(merged()), 10).await;
    assert_eq!(c.failed, None);
    assert_eq!(
        c.lines,
        [
            "#10 epic: E",
            "parts: the issues its body's list names; it has no sub-issues",
            "#11 done  a",
            "#12 can start  b",
            "head: #12 ",
        ]
    );
    let c = chain(&epic(ChangeState::Open), 10).await;
    assert_eq!(c.lines[3], "#12 waits #30 (open)  b");
    // Sub-issues come before the body's list.
    let w = epic(ChangeState::Open).ticket(10, |t| t.part(key(12)));
    let c = chain(&w, 10).await;
    assert_eq!(
        c.lines,
        [
            "#10 epic: E",
            "parts: its sub-issues",
            "#12 waits #30 (open)  b",
            "head: none: every open part waits, is parked or is not queued",
        ]
    );
    let c = chain(&world().ticket(10, |t| t.title("E")), 10).await;
    assert_eq!(
        c,
        Chain {
            lines: vec![
                "#10 epic: E".into(),
                "no parts found: no sub-issues, no blocked marker, and no list in the body".into()
            ],
            failed: None,
        }
    );
}

/// An epic whose list cites a pull request, another repository's issue, a
/// number that is gone, a repository this token cannot see and a colour
/// still lists its parts and its head (issues #1248, #1250).
#[tokio::test(flavor = "current_thread")]
async fn chain_reads_past_a_reference_that_is_not_a_part() {
    let w = world()
        .ticket(10, |t| {
            t.title("E").text(
                "- part ticket 11\n- landed in change 791\n- upstream ticket 1896 of trail/pi\n\
                 - gone ticket 2457\n- hidden ticket 1 of no/no\n- `ticket 2458` and --b: #3a3a3a",
            )
        })
        .ticket(11, |t| t.title("a").mark(APPROVE))
        .change(791, "braces", |c| c.title("braces").state(merged()));
    let pi = World::new()
        .named("trail/pi")
        .ticket(1896, |t| t.title("ask"));
    let hidden = World::new().named("no/no").tracker_off();
    let sites = |repo: &str| -> Result<Arc<dyn Site>, String> {
        match repo {
            "trail/pi" => Ok(site(&pi)),
            "no/no" => Ok(site(&hidden)),
            other => Err(format!("asked for {other}")),
        }
    };
    let c = chain_with(&site(&w), &sites, 10).await;
    assert_eq!(c.failed, None);
    assert_eq!(
        c.lines,
        [
            "#10 epic: E",
            "parts: the issues its body's list names; it has no sub-issues",
            "#11 can start  a",
            "#791 cited: a pull request (merged), not a part  braces",
            "trail/pi#1896 elsewhere: open in another repository, not this factory's to start  ask",
            "#2457 not found: no issue or pull request has this number",
            "no/no#1 not found: the code host shows no such repository to this token",
            "head: #11 ",
        ]
    );
    let pi = pi.ticket(1896, |t| t.closed(tehas_ports::CloseReason::Done));
    let sites = |_: &str| -> Result<Arc<dyn Site>, String> { Ok(site(&pi)) };
    let w = w.ticket(10, |t| {
        t.text("- upstream ticket 1896 of trail/pi\n- ticket 7 of trail/pi")
    });
    let c = chain_with(&site(&w), &sites, 10).await;
    assert_eq!(
        &c.lines[2..4],
        [
            "trail/pi#1896 done  ask",
            "trail/pi#7 not found: no issue or pull request has this number"
        ]
    );
    // A site that cannot be made for the other repository fails the read.
    let c = chain(&w, 10).await;
    assert_eq!(
        c.failed,
        Some(("parts", "trail/pi: no other repository".to_owned()))
    );
    assert_eq!(c.lines.len(), 2, "the epic's lines stand");
}

#[tokio::test(flavor = "current_thread")]
async fn a_part_in_review_running_parked_or_unqueued_says_so() {
    let w = world()
        .ticket(10, |t| {
            t.title("E")
                .text("- ticket 1\n- ticket 2\n- ticket 3\n- ticket 4\n- ticket 5")
        })
        .ticket(1, |t| t.title("t").mark(APPROVE))
        .change(9, "feature/issue-1", |c| c.closes(1))
        .ticket(2, |t| t.title("t").mark(RUNNING))
        .ticket(3, |t| t.title("t").mark(NEEDS_PERSON))
        .ticket(4, |t| t.title("t"))
        .ticket(5, |t| {
            t.title("t")
                .mark(APPROVE)
                .closed(tehas_ports::CloseReason::Done)
        });
    let c = chain(&w, 10).await;
    assert_eq!(
        &c.lines[2..],
        [
            "#1 review #9  t",
            "#2 running  t",
            "#3 parked  t",
            "#4 not queued  t",
            "#5 done  t",
            "head: #2 ",
        ]
    );
}

/// The chain holds a part on its "blocked by" links as the queue does
/// (issue #823): an open link of the factory's repository is named, and a
/// link to another repository or one that does not read holds it.
#[tokio::test(flavor = "current_thread")]
async fn a_parts_links_hold_as_the_queue_reads_them() {
    let w = |five_open: bool| {
        let w = world()
            .ticket(10, |t| t.title("E").text("- ticket 1"))
            .ticket(1, |t| {
                t.title("t").mark(APPROVE).blocker(Item::Ticket(key(5)))
            });
        if five_open {
            w.ticket(5, |t| t.title("five"))
        } else {
            w.ticket(5, |t| t.closed(tehas_ports::CloseReason::Done))
        }
    };
    assert_eq!(chain(&w(true), 10).await.lines[2], "#1 waits #5 (open)  t");
    assert_eq!(chain(&w(false), 10).await.lines[2], "#1 can start  t");
    // A link the fake world cannot hold: one to another repository, open
    // and closed, and one with a key the queue cannot name.
    let none = BTreeSet::new();
    let line = |blocker: tehas_ports::Blocker| {
        let mut one = item(&world().ticket(1, |t| t.title("t").mark(APPROVE)), 1);
        one.ticket.blockers = vec![blocker];
        part_line("#1", &ReadFound::Here(Box::new(one)), REPO, &none)
    };
    let elsewhere = Ref::Elsewhere {
        project: ProjectName::new("acme/api"),
        item: ItemName::new("5"),
    };
    let held = "#1 held: a blocked-by link names an issue elsewhere or does not read  t";
    assert_eq!(
        line(tehas_ports::Blocker::new(
            elsewhere.clone(),
            BlockerState::Open
        )),
        held
    );
    assert_eq!(
        line(tehas_ports::Blocker::new(elsewhere, BlockerState::Closed)),
        "#1 can start  t"
    );
    let keyed = Ref::Here(Item::Ticket(TicketKey::Key(
        tehas_ports::KeyText::new("ABC-5").unwrap(),
    )));
    assert_eq!(
        line(tehas_ports::Blocker::new(keyed, BlockerState::Open)),
        held
    );
}

/// The chain reads a part's marker by the one reading industry's queue uses
/// (issue #823): a marker that reads names its blockers, and one that does
/// not names none and says so. A blocker nothing has holds.
#[tokio::test(flavor = "current_thread")]
async fn a_parts_marker_reads_as_the_queue_reads_it() {
    let w = |marker: Marker| {
        world()
            .ticket(10, |t| t.title("E").text("- ticket 1"))
            .ticket(1, |t| {
                t.title("t")
                    .mark(APPROVE)
                    .mark(BLOCK)
                    .comment_marked("alice", "", vec![marker])
            })
    };
    assert_eq!(
        chain(&w(blocked(&[7])), 10).await.lines[2],
        "#1 waits #7 (open)  t"
    );
    for bad in [
        Marker::Unreadable {
            kind: MarkerKind::Blocked,
        },
        Marker::Bare {
            kind: MarkerKind::Blocked,
            read: None,
        },
        blocked(&[]),
    ] {
        assert_eq!(
            chain(&w(bad.clone()), 10).await.lines[2],
            "#1 held: its blocked marker does not read  t",
            "{bad:?}"
        );
    }
}

/// An epic's own marker names its parts when it has no sub-issues; a
/// fenced block's lines are not its list, and a list that names nothing
/// says so (issues #1249, #1250).
#[tokio::test(flavor = "current_thread")]
async fn an_epic_says_where_its_parts_came_from() {
    let source = |w: World| item(&w, 10);
    let reader = site(&world());
    let names = |text: &str| reader.read_names(text);
    let e = millwright::epic(
        &source(world().ticket(10, |t| {
            t.text("- ticket 4")
                .comment_marked("alice", "", vec![blocked(&[7, 8])])
        })),
        REPO,
        names,
    )
    .expect("the names read");
    assert_eq!(
        e.source_line(),
        "parts: its own blocked marker; it has no sub-issues"
    );
    assert_eq!(
        e.parts.iter().map(Listed::name).collect::<Vec<_>>(),
        ["#7", "#8"]
    );
    let e = millwright::epic(
        &source(world().ticket(10, |t| {
            t.text("## Sub-issues (to cut)\n1. the check\n2. use it\n- upstream half")
        })),
        REPO,
        names,
    )
    .expect("the names read");
    assert!(e.parts.is_empty());
    assert_eq!(
        e.source_line(),
        "no parts found: no sub-issues, no blocked marker, and none of the body's 3 list items names an issue"
    );
    let e = millwright::epic(
        &source(world().ticket(10, |t| {
            t.text("```css\n- a: ticket 123\n```\n- part ticket 5")
        })),
        REPO,
        names,
    )
    .expect("the names read");
    assert_eq!(e.parts.iter().map(Listed::name).collect::<Vec<_>>(), ["#5"]);
    let e = millwright::epic(
        &source(world().ticket(10, |t| {
            t.text(
                "1. first ticket 4\n  * second change 5 and ticket 6 of Acme/Web\n\
                 - ticket 4 again\nnot a list ticket 9\n2) no ticket 8\n- by key ticket ABC-5",
            )
        })),
        REPO,
        names,
    )
    .expect("the names read");
    assert_eq!(
        e.parts.iter().map(Listed::name).collect::<Vec<_>>(),
        ["#4", "#5", "#6"]
    );
}

/// A sub-issue of another repository is that repository's, not this one's
/// number (issue #1248): named as the site names it, with whether it is
/// open, and not read on.
#[test]
fn a_sub_issue_elsewhere_keeps_its_name() {
    let mut e = item(&world().ticket(10, |t| t.part(key(3))).ticket(3, |t| t), 10);
    e.ticket.parts.push(Part::new(
        Ref::Elsewhere {
            project: ProjectName::new("trail/pi"),
            item: ItemName::new("1896"),
        },
        true,
    ));
    let epic = millwright::epic(&e, REPO, |text| panic!("asked what {text:?} names"))
        .expect("no name is read");
    assert_eq!(epic.source_line(), "parts: its sub-issues");
    assert_eq!(
        epic.parts.iter().map(Listed::name).collect::<Vec<_>>(),
        ["#3", "trail/pi#1896"]
    );
    let none = BTreeSet::new();
    assert_eq!(
        part_line(
            "trail/pi#1896",
            &ReadFound::Named { open: true },
            REPO,
            &none
        ),
        "trail/pi#1896 elsewhere: open in another repository, not this factory's to start"
    );
    assert_eq!(
        part_line(
            "trail/pi#1896",
            &ReadFound::Named { open: false },
            REPO,
            &none
        ),
        "trail/pi#1896 done"
    );
}

/// An epic whose list's names cannot be read is a failed read of the epic,
/// never an epic with no parts. The names are asked for the list alone, once
/// for each item with a digit, so sub-issues and a marker need none.
#[tokio::test(flavor = "current_thread")]
async fn an_epic_whose_names_do_not_read_is_a_failed_chain() {
    let deaf = |w: &World| -> Arc<dyn Site> {
        Arc::new(Faulty::new(FakeSite::new(w)).on_reads(Fault::Unreachable))
    };
    let none = |_: &str| -> Result<Arc<dyn Site>, String> { Err("no other repository".into()) };
    let w = epic(ChangeState::Open);
    let c = chain_with(&deaf(&w), &none, 10).await;
    assert_eq!(c.lines, Vec::<String>::new());
    let (what, why) = c.failed.expect("the read failed");
    assert_eq!(what, "epic");
    assert!(why.starts_with("#10: "), "{why}");
    for w in [
        epic(ChangeState::Open).ticket(10, |t| t.part(key(12))),
        epic(ChangeState::Open).ticket(10, |t| t.comment_marked("alice", "", vec![blocked(&[12])])),
    ] {
        let c = chain_with(&deaf(&w), &none, 10).await;
        assert_eq!(c.failed, None);
        assert_eq!(c.lines[2], "#12 waits #30 (open)  b");
    }
    let w = epic(ChangeState::Open).ticket(10, |t| {
        t.text("- no number\n- one ticket 11\n- two ticket 12")
    });
    assert_eq!(chain(&w, 10).await.failed, None);
    assert_eq!(w.names_asks(), 2);
}

#[tokio::test(flavor = "current_thread")]
async fn chain_says_which_read_failed() {
    let c = chain(&world(), 10).await;
    assert_eq!(
        c,
        Chain {
            lines: Vec::new(),
            failed: Some((
                "epic",
                "#10: not found, or not visible to this actor".into()
            )),
        }
    );
    let w = epic(ChangeState::Open);
    let c = chain_with(
        &faulty(&w, Op::Board(BoardOp::WorkItem), Fault::SignedOut),
        &|_: &str| unreachable!(),
        10,
    )
    .await;
    assert_eq!(
        c.failed,
        Some(("epic", "#10: the credential is no longer good".to_owned()))
    );
    let c = chain_with(
        &faulty(
            &w,
            Op::Tickets(TicketsOp::WhatAre),
            Fault::Server { applied: false },
        ),
        &|_: &str| unreachable!(),
        10,
    )
    .await;
    assert_eq!(c.lines.len(), 2, "the epic's lines stand: {c:?}");
    assert_eq!(c.failed.map(|f| f.0), Some("parts"));
    let c = chain_with(
        &faulty(
            &w,
            Op::CodeHost(CodeHostOp::Changes),
            Fault::Server { applied: false },
        ),
        &|_: &str| unreachable!(),
        10,
    )
    .await;
    assert_eq!(c.failed.map(|f| f.0), Some("blockers"));
}
