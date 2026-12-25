//! The release tracker. What each verb reads and writes runs on tehas's
//! fake site, a `World` of the repository, as the operator (I4 slice 15):
//! the tracking issue is a blueprint edited against its revision, the parts
//! are what `what_are` says each number is, and the tags and releases are
//! the code host's. `skills/millwright/scripts/release`, which loads the
//! factory's settings and hands the verb to `industry-millwright release`,
//! is run for what stops before GitHub, against a server of the test's own
//! that logs every request and fails it.

use crate::github_reach;

use std::cell::RefCell;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

use millwright::{Io, Memory, TagFacts, TagState, Tracker, release_run, tag_reading};
use port_site::testing::Hosts;
use tehas_ports::fake::{BlueprintsOp, CodeHostOp, FakeSite, Fault, Faulty, Op, TicketsOp, World};

use crate::seam;
use tehas_ports::{
    Act, Actor, At, BlueprintWrites, Blueprints, Board, Caller, ChangeState, CloseReason, CodeHost,
    CodeHostWrites, Got, Identity, Mark, MeterRow, Named, Realm, Site, SitePage, State, TicketKey,
    TicketWrites, Tickets, WebLink,
};
use testing::fake_http::{Answer, Fake, Seen};
use testing::{TestDir, write_exe};

/// The memory's log: what `act` was asked, one line each.
#[derive(Default)]
struct Mem(RefCell<Vec<String>>);

impl Memory for Mem {
    fn act(&self, n: u64, kind: &str, note: &str) {
        self.0.borrow_mut().push(format!("act {n} {kind} {note}"));
    }
}

impl Mem {
    fn log(&self) -> Vec<String> {
        self.0.borrow().clone()
    }
}

/// What a verb printed and how it ended.
struct Ran {
    code: u8,
    out: String,
    err: String,
}

const TODAY: &str = "2026-11-24";

/// `args` run on `site` as the operator, at `now`.
fn run_on(site: Arc<dyn Site>, mem: &Mem, now: At, args: &[&str]) -> Ran {
    let gh = Tracker::on(site, Actor::Operator);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let code = {
        let mut io = Io {
            out: &mut out,
            err: &mut err,
            today: TODAY.to_owned(),
            now: now.secs(),
        };
        release_run(&args, &gh, mem, &mut io)
    };
    Ran {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

fn run(w: &World, mem: &Mem, args: &[&str]) -> Ran {
    run_on(site(w), mem, w.now(), args)
}

fn key(n: u64) -> TicketKey {
    TicketKey::Number(std::num::NonZeroU64::new(n).unwrap())
}

/// The text the tracker `n` holds now.
fn body(w: &World, n: u64) -> String {
    FakeSite::new(w)
        .blueprints(&Actor::Operator, Caller::new("test"))
        .unwrap()
        .blueprint(
            tehas_ports::BlueprintNo::new(n).unwrap(),
            tehas_ports::Depth::Cut { notes: 0 },
        )
        .unwrap()
        .body
}

fn title(w: &World, n: u64) -> String {
    FakeSite::new(w)
        .blueprints(&Actor::Operator, Caller::new("test"))
        .unwrap()
        .blueprint(
            tehas_ports::BlueprintNo::new(n).unwrap(),
            tehas_ports::Depth::Cut { notes: 0 },
        )
        .unwrap()
        .title
}

/// A pull request `n` merged now, closing `closes`.
fn merged(w: World, n: u64, title: &str, closes: &[u64]) -> World {
    let at = w.now();
    w.change(n, &format!("b{n}"), |mut c| {
        c = c.title(title).state(ChangeState::Merged {
            at,
            by: None,
            commit: None,
        });
        for i in closes {
            c = c.closes(*i);
        }
        c
    })
}

/// A release of `tag`, a draft or a prerelease as asked, planted in the
/// world by the fake itself: no write makes a release any more.
fn release_of(w: &World, tag: &str, draft: bool, prerelease: bool) {
    let _ = w.clone().release_as(tag, draft, prerelease, &[]);
}

/// The patch tracker #100 of test.sh, with its parts' states, the release
/// v1.2.0 a day ago and three pull requests merged since.
fn patch() -> World {
    let w = World::new().named("o/r");
    let c = w.push("main", "init", "factory");
    let w = w.tag("v1.2.0", &c).release("v1.2.0", &[]);
    w.advance(86_400);
    let w = w
        .ticket(100, |t| {
            t.title("v1.2.1 fixes").text(
                "## Parts\n\n1. [ ] the first: #21. #22 depends on it.\n2. [x] the second: #23\n\n## Done when\n\n- tagged\n",
            )
        })
        .ticket(21, |t| t.title("t21").closed(CloseReason::Done))
        .ticket(23, |t| t.title("t23").mark(Mark::State(State::Running)))
        .ticket(25, |t| t.title("t25").mark(Mark::Act(Act::Approve)))
        .ticket(41, |t| t.title("t41"))
        .ticket(40, |t| t.title("t40").part(key(41)));
    let w = merged(w, 31, "fix a", &[21]);
    let w = merged(w, 32, "chore b", &[]);
    merged(w, 33, "part of the epic", &[40])
}

fn stamp(at: At) -> String {
    millwright::stamp(at)
}

#[test]
fn show_names_each_part_by_its_first_number_and_what_ships_untracked() {
    let w = patch();
    let published = w.now().secs() - 86_400;
    let mem = Mem::default();
    let o = run(&w, &mem, &["show", "100"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert_eq!(
        o.out,
        format!(
            "release   #100 v1.2.1 fixes (patch)\n\
             part      21 done t21\n\
             part      23 running t23\n\
             untracked #32 (closes -) chore b\n\
             untracked #33 (closes 40) part of the epic\n\
             since     v1.2.0 ({})\n\
             tag       not yet: 1 of 2 parts open\n",
            stamp(At::new(published))
        )
    );
}

#[test]
fn show_says_ready_once_every_part_is_done_and_takes_since() {
    let w = patch().ticket(23, |t| t.closed(CloseReason::Done));
    let o = run(&w, &Mem::default(), &["show", "100", "--since", "v1.2.0"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(
        o.out.ends_with("tag       ready: every part is done\n"),
        "{}",
        o.out
    );
    assert!(o.out.contains("since     v1.2.0 ("), "{}", o.out);
}

#[test]
fn the_latest_release_passes_over_a_draft_and_a_prerelease() {
    let w = patch();
    let c = w.push("main", "more", "factory");
    let w = w.tag("v1.3.0-rc.1", &c).tag("v1.2.9", &c);
    release_of(&w, "v1.3.0-rc.1", false, true);
    release_of(&w, "v1.2.9", true, false);
    let o = run(&w, &Mem::default(), &["show", "100"]);
    assert!(o.out.contains("since     v1.2.0 ("), "{}", o.out);
    let o = run(&w, &Mem::default(), &["show", "100", "--since", "v1.2.9"]);
    assert!(
        o.out
            .contains(&format!("since     v1.2.9 ({})", stamp(w.now()))),
        "a tag whose release is a draft starts when the tag was made: {}",
        o.out
    );
    let o = run(&w, &Mem::default(), &["show", "100", "--since", "v9.9.9"]);
    assert_eq!(o.code, 1);
    assert!(o.err.contains("the tag v9.9.9: not found"), "{}", o.err);
}

#[test]
fn with_no_release_there_is_no_since() {
    let w = World::new()
        .named("o/r")
        .ticket(100, |t| {
            t.title("v0.1.0 first").text("## Parts\n\n- [ ] #1\n")
        })
        .ticket(1, |t| t.title("one").closed(CloseReason::Done));
    let o = run(&w, &Mem::default(), &["show", "100"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(
        o.out.contains("since     no earlier release\n"),
        "{}",
        o.out
    );
}

#[test]
fn the_part_states_read_from_the_ports() {
    let at = At::new(1);
    let w = World::new()
        .named("o/r")
        .ticket(110, |t| {
            t.title("v1.4.0 minor").text(
                "## Parts\n\n- [ ] #1\n- [ ] #2\n- [ ] #3\n- [ ] #4\n- [ ] #5\n- [ ] #6\n- [ ] #7\n- [ ] #8\n- [ ] #9\n\n## Moved out\n\n- #10: later\n",
            )
        })
        .change(1, "b1", |c| {
            c.title("p1").state(ChangeState::Merged {
                at,
                by: None,
                commit: None,
            })
        })
        .change(2, "b2", |c| c.title("p2").state(ChangeState::Closed { at }))
        .change(3, "b3", |c| c.title("p3"))
        .ticket(4, |t| t.title("t4"))
        .change(50, "b50", |c| c.title("closes 4").closes(4))
        .ticket(51, |t| t.title("t51"))
        .ticket(52, |t| t.title("t52").closed(CloseReason::Done))
        .ticket(5, |t| t.title("t5").part(key(51)).part(key(52)))
        .ticket(6, |t| t.title("t6").mark(Mark::State(State::NeedsPerson)))
        .ticket(7, |t| t.title("t7").mark(Mark::Act(Act::Block)))
        .ticket(9, |t| t.title("t9"));
    let o = run(&w, &Mem::default(), &["show", "110"]);
    assert_eq!(o.code, 1, "{}", o.err);
    let parts: Vec<&str> = o
        .out
        .lines()
        .filter(|l| l.starts_with("part") || l.starts_with("moved-out"))
        .collect();
    assert_eq!(
        parts,
        [
            "part      1 done p1",
            "part      2 closed-unmerged p2",
            "part      3 in-review p3",
            "part      4 in-review:#50 t4",
            "part      5 epic:1-of-2-open t5",
            "part      6 stopped t6",
            "part      7 blocked t7",
            "part      8 missing -",
            "part      9 not-labelled t9",
            "moved-out #10",
        ]
    );
}

#[test]
fn a_draft_and_its_closer_read_as_drafts() {
    use millwright::{Closer, ReleasePart, Stands, state_line};
    let pull = ReleasePart::Pull {
        title: "p".into(),
        stands: Stands::Open,
        draft: true,
    };
    assert_eq!(state_line(3, &pull), "3 draft-pr p");
    let issue = ReleasePart::Issue {
        title: "t".into(),
        open: true,
        closer: Some(Closer {
            number: 50,
            draft: true,
        }),
        subs: vec![],
        marks: vec![],
    };
    assert_eq!(state_line(4, &issue), "4 in-review:#50(draft) t");
    let queued = ReleasePart::Issue {
        title: "q".repeat(70),
        open: true,
        closer: None,
        subs: vec![],
        marks: vec![Mark::Act(Act::Approve)],
    };
    assert_eq!(
        state_line(5, &queued),
        format!("5 queued {}", "q".repeat(60)),
        "a title is cut at 60"
    );
}

#[test]
fn take_drop_and_tick_edit_only_parts_and_moved_out() {
    let w = patch();
    let mem = Mem::default();

    let o = run(&w, &mem, &["take", "100", "40", "an epic"]);
    assert_eq!(o.code, 64, "take refuses an epic without --epic");
    let o = run(&w, &mem, &["take", "100", "40", "an epic", "--epic"]);
    assert_eq!(o.code, 64, "a patch takes no epic at all");

    let o = run(&w, &mem, &["take", "100", "25", "an urgent fix"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.out, "took #25 into #100\n");
    assert_eq!(
        body(&w, 100),
        "## Parts\n\n1. [ ] the first: #21. #22 depends on it.\n2. [x] the second: #23\n- [ ] #25 t25\n\n## Done when\n\n- tagged\n",
        "take adds the part after the last one"
    );
    let o = run(&w, &mem, &["take", "100", "25", "again"]);
    assert_eq!((o.code, o.out.as_str()), (0, "#25 is already a part\n"));

    let o = run(&w, &mem, &["drop", "100", "23", "needs a schema change"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(o.out, "moved #23 out of #100\n");
    assert!(
        body(&w, 100).ends_with(&format!(
            "## Moved out\n\n- #23: needs a schema change ({TODAY})\n"
        )),
        "drop moves the part to Moved out with its reason: {}",
        body(&w, 100)
    );
    assert!(!body(&w, 100).contains("the second"));
    let o = run(&w, &mem, &["drop", "100", "23", "twice"]);
    assert_eq!(
        (o.code, o.out.as_str()),
        (0, "#23 is already moved out of #100\n"),
        "a drop found done, as a lost answer leaves it, is done"
    );
    let o = run(&w, &mem, &["drop", "100", "77", "never one"]);
    assert_eq!(o.code, 64, "a number that was never a part");

    let o = run(
        &w,
        &mem,
        &["take", "100", "23", "the schema change was dropped"],
    );
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(!body(&w, 100).contains("- #23:"));
    assert!(body(&w, 100).contains("\n- [ ] #23 t23\n"));

    let o = run(&w, &mem, &["tick", "100"]);
    assert_eq!((o.code, o.out.as_str()), (0, "ticked: 21\n"), "{}", o.err);
    assert!(body(&w, 100).contains("\n1. [x] the first"));
    let o = run(&w, &mem, &["tick", "100"]);
    assert_eq!(o.out, "nothing to tick\n");

    assert_eq!(
        mem.log(),
        [
            "act 25 release-take #100: an urgent fix",
            "act 25 release-take #100: again",
            "act 23 release-drop #100: needs a schema change",
            "act 23 release-drop #100: twice",
            "act 23 release-take #100: the schema change was dropped",
        ]
    );
}

#[test]
fn a_major_is_the_owners_and_a_minor_takes_an_epic() {
    let w = patch()
        .ticket(101, |t| t.title("v2.0.0 the big one"))
        .ticket(102, |t| t.title("v1.3.0 minor").text("## Parts\n"))
        .ticket(104, |t| t.title("no version"))
        .ticket(105, |t| t.title("v1.5.0 minor").text("The plan.\n"));
    let mem = Mem::default();
    let o = run(&w, &mem, &["take", "101", "25", "x"]);
    assert_eq!(o.code, 64);
    assert!(
        o.err
            .contains("#101 is a major release: the owner decides what is in it"),
        "{}",
        o.err
    );
    assert_eq!(run(&w, &mem, &["drop", "101", "25", "x"]).code, 64);

    let o = run(&w, &mem, &["take", "102", "40", "the epic", "--epic"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(body(&w, 102), "## Parts\n\n- [ ] #40 t40\n");

    let o = run(&w, &mem, &["take", "104", "25", "x"]);
    assert_eq!(o.code, 64);
    assert!(o.err.contains("#104 is a none release"), "{}", o.err);

    // A tracker with no Parts section gets one at the end.
    let o = run(&w, &mem, &["take", "105", "25", "x"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(body(&w, 105), "The plan.\n\n## Parts\n\n- [ ] #25 t25\n");

    let o = run(&w, &mem, &["take", "105", "99", "x"]);
    assert_eq!(o.code, 1, "a number that is nothing is not taken");
    assert!(o.err.contains("#99"), "{}", o.err);
}

#[test]
fn shipped_moves_the_done_parts_and_renames_the_tracker_in_one_edit() {
    let w = patch().ticket(103, |t| {
        t.title("v1.2.4 fixes").text(
            "## Parts\n\n1. [ ] done one #21\n2. [ ] open one #25\n\n## Done when\n\n- tagged\n",
        )
    });
    let mem = Mem::default();
    let before = w.wrote().len();
    let o = run(&w, &mem, &["shipped", "103", "v1.2.4", "v1.2.5"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.out,
        "#103: done parts under Shipped in v1.2.4; renamed to v1.2.5\n"
    );
    assert_eq!(
        body(&w, 103),
        "## Parts\n\n2. [ ] open one #25\n\n## Shipped in v1.2.4\n\n- [x] done one #21\n\n## Done when\n\n- tagged\n"
    );
    assert_eq!(title(&w, 103), "v1.2.5 fixes");
    assert_eq!(w.wrote().len() - before, 1, "one edit, title and text");
    assert_eq!(
        mem.log(),
        ["act 103 release-shipped v1.2.4 shipped; tracker is now v1.2.5"]
    );
    let o = run(&w, &mem, &["shipped", "103", "v1.2", "v1.2.5"]);
    assert_eq!(o.code, 64, "a tag that is no version");
}

/// A site whose `n`th handle of the blueprint writes, and every one after
/// while `every`, first runs `edit`: another's edit made between the
/// tracker's read and its write. Every other handle is the inner site's.
struct Racing {
    inner: FakeSite,
    made: Mutex<u32>,
    from: u32,
    every: bool,
    edit: Box<dyn Fn() + Send + Sync>,
}

/// The same for the code host's handles: `then` runs as the `from`th is
/// made.
struct Between {
    inner: FakeSite,
    made: Mutex<u32>,
    from: u32,
    then: Box<dyn Fn() + Send + Sync>,
}

macro_rules! forward {
    () => {
        fn realms(&self) -> &[Realm] {
            self.inner.realms()
        }
        fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
            self.inner.tickets(by, caller)
        }
        fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
            self.inner.ticket_writes(by, caller)
        }
        fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
            self.inner.blueprints(by, caller)
        }
        fn code_host_writes(
            &self,
            by: &Actor,
            caller: Caller,
        ) -> Got<Box<dyn CodeHostWrites + Send>> {
            self.inner.code_host_writes(by, caller)
        }
        fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
            self.inner.identity(by, caller)
        }
        fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
            self.inner.board(by, caller)
        }
        fn meter(&self) -> Vec<MeterRow> {
            self.inner.meter()
        }
        fn mark_name(&self, mark: &Mark) -> String {
            self.inner.mark_name(mark)
        }
        fn until(&self, until: At) -> Arc<dyn Site> {
            self.inner.until(until)
        }
        fn read_names(&self, text: &str) -> Got<Vec<Named>> {
            self.inner.read_names(text)
        }
        fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
            self.inner.read_page(page)
        }
    };
}

impl Site for Racing {
    forward!();
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        let mut made = self.made.lock().unwrap();
        *made += 1;
        if *made == self.from || (self.every && *made > self.from) {
            (self.edit)();
        }
        self.inner.blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.inner.code_host(by, caller)
    }
}

impl Site for Between {
    forward!();
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        let mut made = self.made.lock().unwrap();
        *made += 1;
        if *made == self.from {
            (self.then)();
        }
        self.inner.code_host(by, caller)
    }
}

/// The tracker with another's line added at its end, as a person edits it.
fn edited_elsewhere(w: &World) -> Box<dyn Fn() + Send + Sync> {
    let w = w.clone();
    Box::new(move || {
        let now = body(&w, 100);
        w.edit_elsewhere(
            &key(100),
            &format!("{now}\nA note of the owner's.\n"),
            "owner",
        );
    })
}

#[test]
fn an_edit_that_lost_a_race_is_read_again_and_tried_once_more() {
    let w = patch();
    let racing = Arc::new(Racing {
        inner: FakeSite::new(&w),
        made: Mutex::new(0),
        from: 1,
        every: false,
        edit: edited_elsewhere(&w),
    });
    let mem = Mem::default();
    let o = run_on(racing, &mem, w.now(), &["take", "100", "25", "urgent"]);
    assert_eq!(o.code, 0, "{}", o.err);
    let now = body(&w, 100);
    assert!(now.contains("- [ ] #25 t25"), "{now}");
    assert!(
        now.contains("A note of the owner's."),
        "the owner's edit is kept, not written over: {now}"
    );
    assert_eq!(mem.log(), ["act 25 release-take #100: urgent"]);
}

#[test]
fn an_edit_that_lost_twice_is_refused_with_nothing_written() {
    let w = patch();
    let racing = Arc::new(Racing {
        inner: FakeSite::new(&w),
        made: Mutex::new(0),
        from: 1,
        every: true,
        edit: edited_elsewhere(&w),
    });
    let mem = Mem::default();
    let o = run_on(racing.clone(), &mem, w.now(), &["tick", "100"]);
    assert_eq!(
        *racing.made.lock().unwrap(),
        2,
        "two writes tried, the first and its one retry"
    );
    assert_eq!(o.code, 1, "{}", o.out);
    assert_eq!(
        o.err,
        "millwright: #100 changed while it was edited, twice: nothing written; run the verb again\n"
    );
    assert!(!body(&w, 100).contains("[x] the first"), "nothing ticked");
    assert!(mem.log().is_empty());
}

#[test]
fn more_than_200_merged_pull_requests_are_said_not_cut() {
    let mut w = patch();
    for n in 1000..1200 {
        w = merged(w, n, "another", &[]);
    }
    let o = run(&w, &Mem::default(), &["show", "100"]);
    assert_eq!(o.code, 1, "the parts' verdict: one is open: {}", o.err);
    assert_eq!(o.err, "");
    assert!(
        o.out.contains(
            "untracked not-read: more than 200 merged since v1.2.0 (203 in all)\nsince     v1.2.0 ("
        ),
        "{}",
        o.out
    );
    assert!(!o.out.contains("untracked #"), "no list cut at the bound");
    assert!(o.out.ends_with("tag       not yet: 1 of 2 parts open\n"));
    let w = w.ticket(23, |t| t.closed(CloseReason::Done));
    let o = run(&w, &Mem::default(), &["show", "100"]);
    assert_eq!(o.code, 0, "the verdict stands without the list: {}", o.out);
}

/// The merged pull requests that moved while they were read are read once
/// more; moved twice, the list is said not read and the verdict stands.
#[test]
fn merged_pull_requests_that_moved_while_read_are_read_once_more() {
    let w = patch();
    // The parts' read asks `changes` once (the open issues' closers).
    let moving = |times: u32| -> Arc<dyn Site> {
        Arc::new(
            Faulty::new(FakeSite::new(&w))
                .on(Op::CodeHost(CodeHostOp::Changes), Fault::Inconsistent)
                .after(1)
                .times(times),
        )
    };
    let o = run_on(moving(1), &Mem::default(), w.now(), &["show", "100"]);
    assert!(
        o.out.contains("untracked #32 (closes -) chore b"),
        "{}",
        o.out
    );
    let o = run_on(moving(2), &Mem::default(), w.now(), &["show", "100"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(
        o.out.contains(
            "untracked not-read: the pull requests merged since v1.2.0 moved while they were read, twice"
        ),
        "{}",
        o.out
    );
    assert!(o.out.ends_with("tag       not yet: 1 of 2 parts open\n"));
}

/// An edit whose answer was lost may have been written: said so, nothing
/// logged; the run again finds it done and logs it.
#[test]
fn an_edit_that_may_have_landed_is_said_and_found_done_on_the_next_run() {
    let w = patch();
    let lost: Arc<dyn Site> = Arc::new(Faulty::new(FakeSite::new(&w)).on(
        Op::Blueprints(tehas_ports::fake::BlueprintsOp::Edit),
        Fault::TimeoutMaybe { applied: true },
    ));
    let mem = Mem::default();
    let o = run_on(lost, &mem, w.now(), &["take", "100", "25", "urgent"]);
    assert_eq!(o.code, 1);
    assert!(
        o.err
            .contains("it may have been written; run the verb again"),
        "{}",
        o.err
    );
    assert!(mem.log().is_empty());
    let o = run(&w, &mem, &["take", "100", "25", "urgent"]);
    assert_eq!((o.code, o.out.as_str()), (0, "#25 is already a part\n"));
    assert_eq!(mem.log(), ["act 25 release-take #100: urgent"]);
}

#[test]
fn a_github_read_that_fails_exits_1_and_writes_nothing() {
    let w = patch();
    let mem = Mem::default();
    let before = w.wrote().len();
    for (op, args) in [
        (
            Op::Blueprints(tehas_ports::fake::BlueprintsOp::Blueprint),
            &["show", "100"][..],
        ),
        (
            Op::Tickets(TicketsOp::WhatAre),
            &["take", "100", "25", "x"][..],
        ),
        (
            Op::Blueprints(tehas_ports::fake::BlueprintsOp::Blueprint),
            &["drop", "100", "23", "x"][..],
        ),
        (Op::Tickets(TicketsOp::Several), &["tick", "100"][..]),
        (
            Op::CodeHost(CodeHostOp::Changes),
            &["shipped", "100", "v1.2.1", "v1.2.2"][..],
        ),
        (
            Op::Blueprints(tehas_ports::fake::BlueprintsOp::Edit),
            &["tick", "100"][..],
        ),
    ] {
        let faulty: Arc<dyn Site> = Arc::new(Faulty::new(FakeSite::new(&w)).on(op, Fault::Timeout));
        let o = run_on(faulty, &mem, w.now(), args);
        assert_eq!(o.code, 1, "{args:?}: {}", o.out);
        assert!(o.err.starts_with("millwright: "), "{args:?}: {}", o.err);
    }
    assert_eq!(w.wrote().len(), before, "nothing written");
    assert!(mem.log().is_empty());
}

/// A world with the tag v0.9.0 made `minutes` ago, read at `now`.
fn tagged(minutes: i64) -> (World, At) {
    let w = World::new().named("o/r");
    let c = w.push("main", "init", "factory");
    let w = w.tag("v0.9.0", &c);
    let now = At::new(w.now().secs() + minutes * 60);
    (w, now)
}

#[test]
fn a_tag_whose_release_is_published_says_when() {
    let (w, now) = tagged(30);
    let w = w.release("v0.9.0", &[]);
    let o = run_on(site(&w), &Mem::default(), now, &["tag", "v0.9.0"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.out,
        format!("tag       published v0.9.0 at {}\n", stamp(w.now()))
    );
}

/// The window of #1206: a tag minutes old with no release is pending, not
/// a finding.
#[test]
fn a_young_tag_with_no_release_is_pending() {
    let (w, now) = tagged(4);
    let o = run_on(site(&w), &Mem::default(), now, &["tag", "v0.9.0"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.out,
        "tag       pending v0.9.0: 4 min old, no release yet (stuck after 60 min)\n"
    );
}

#[test]
fn an_old_tag_with_no_release_is_stuck() {
    let (w, now) = tagged(95);
    let o = run_on(site(&w), &Mem::default(), now, &["tag", "v0.9.0"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(
        o.out.starts_with("tag       stuck v0.9.0: 95 min old"),
        "{}",
        o.out
    );
    let o = run_on(
        site(&w),
        &Mem::default(),
        now,
        &["tag", "v0.9.0", "--stuck-after", "120"],
    );
    assert_eq!(o.code, 0, "a longer bound: {}", o.out);
    assert!(o.out.contains("(stuck after 120 min)"), "{}", o.out);
}

#[test]
fn a_draft_is_no_release() {
    let (w, now) = tagged(95);
    release_of(&w, "v0.9.0", true, false);
    let o = run_on(site(&w), &Mem::default(), now, &["tag", "v0.9.0"]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert!(o.out.contains("a draft is there"), "{}", o.out);
}

/// The tag is read first, its release second: a release published between
/// the two reads is read as published, never as a tag stuck without one.
#[test]
fn a_release_published_between_the_two_reads_is_published() {
    let (w, now) = tagged(95);
    let late = w.clone();
    let between = Arc::new(Between {
        inner: FakeSite::new(&w),
        made: Mutex::new(0),
        from: 2,
        then: Box::new(move || release_of(&late, "v0.9.0", false, false)),
    });
    let o = run_on(between, &Mem::default(), now, &["tag"]);
    assert_eq!(o.code, 0, "{}", o.out);
    assert!(
        o.out.starts_with("tag       published v0.9.0 at "),
        "{}",
        o.out
    );
}

/// A failed read is neither pending nor stuck.
#[test]
fn a_tag_github_does_not_answer_for_is_not_read() {
    let (w, now) = tagged(95);
    for op in [
        CodeHostOp::ResolveTag,
        CodeHostOp::Release,
        CodeHostOp::Tags,
    ] {
        let faulty: Arc<dyn Site> =
            Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::CodeHost(op), Fault::Timeout));
        let o = run_on(faulty, &Mem::default(), now, &["tag", "v0.9.0"]);
        assert_eq!(o.code, 2, "{op:?}: {}", o.out);
        assert!(o.out.starts_with("tag       not-read "), "{}", o.out);
        assert!(!o.out.contains("pending") && !o.out.contains("stuck"));
    }
}

#[test]
fn a_tag_that_is_not_there_is_not_read() {
    let (w, now) = tagged(4);
    let o = run_on(site(&w), &Mem::default(), now, &["tag", "v9.9.9"]);
    assert_eq!(o.code, 2, "{}", o.out);
    assert_eq!(o.out, "tag       not-read the tag v9.9.9: no such tag\n");
    let empty = World::new().named("o/r");
    let o = run_on(site(&empty), &Mem::default(), now, &["tag"]);
    assert_eq!(o.code, 2, "{}", o.out);
    assert_eq!(o.out, "tag       not-read the newest tag: no such tag\n");
}

/// A named tag is read by its name and dated from the whole list, however
/// many newer tags there are.
#[test]
fn a_named_tag_older_than_a_hundred_newer_ones_is_read() {
    let (w, now) = tagged(4);
    let c = w.push("main", "more", "factory");
    let mut w = w;
    for n in 0..101 {
        w = w.tag(&format!("v1.0.{n}"), &c);
    }
    let o = run_on(site(&w), &Mem::default(), now, &["tag", "v0.9.0"]);
    assert_eq!(o.code, 0, "{}", o.out);
    assert_eq!(
        o.out,
        "tag       pending v0.9.0: 4 min old, no release yet (stuck after 60 min)\n"
    );
}

#[test]
fn with_no_tag_named_the_newest_is_read() {
    let (w, _) = tagged(0);
    w.advance(600);
    let c = w.push("main", "next", "factory");
    let w = w.tag("v1.0.0", &c);
    let now = At::new(w.now().secs() + 4 * 60);
    let o = run_on(site(&w), &Mem::default(), now, &["tag"]);
    assert_eq!(o.code, 0, "{}", o.err);
    assert_eq!(
        o.out,
        "tag       pending v1.0.0: 4 min old, no release yet (stuck after 60 min)\n"
    );
}

/// The reading alone, with no clock: the bound is where pending turns stuck.
#[test]
fn the_bound_is_where_a_pending_tag_turns_stuck() {
    let facts = Ok(TagFacts {
        name: "v1.0.0".to_owned(),
        made: Some(At::new(1_000_000)),
        release: None,
    });
    let at = |minutes: i64| tag_reading(&facts, 1_000_000 + minutes * 60, 60);
    assert_eq!(at(59).0, TagState::Pending);
    assert_eq!(at(60).0, TagState::Stuck);
    assert!(at(5).1.contains("v1.0.0: 5 min old"), "{}", at(5).1);
    assert_eq!(
        tag_reading(&Err("GitHub could not be reached".to_owned()), 0, 60),
        (
            TagState::NotRead,
            "not-read GitHub could not be reached".to_owned()
        )
    );
    let undated = Ok(TagFacts {
        name: "v1.0.0".to_owned(),
        made: None,
        release: None,
    });
    assert_eq!(tag_reading(&undated, 0, 60).0, TagState::NotRead);
}

/// A server that logs each request on a line of `gh.log` in `d` and fails
/// every one, as a GitHub that is down: what stops before GitHub leaves the
/// log empty.
fn logged(d: &Path, a: &Seen) -> Answer {
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(d.join("gh.log"))
            .unwrap();
        writeln!(f, "{} {}", a.method, a.path).unwrap();
    }
    Answer::new(502, r#"{"message":"bad gateway"}"#)
}

/// The skill's script, its settings and a `gh` that is logged in, against
/// a GitHub that logs and fails every request.
struct Skill {
    dir: TestDir,
    fake: Fake,
}

impl Skill {
    fn new(name: &str) -> Skill {
        let dir = TestDir::new(&format!("industry-millwright-release-{name}"));
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright/scripts");
        for f in ["release", "mw-env.sh"] {
            let body = std::fs::read_to_string(src.join(f)).unwrap();
            write_exe(&dir.join("skill/scripts").join(f), &body);
        }
        write_exe(&dir.join("skill/scripts/mw-mem"), "#!/bin/sh\necho 1\n");
        write_exe(&dir.join("skill/adapters/tehas/factory.sh"), "#!/bin/sh\n");
        github_reach::gh_on_path(&dir.join("bin"));
        let log = dir.join("bin");
        let fake = testing::fake_http::start_with(move |a| logged(&log, a));
        let conf = dir.join("home/.config/millwright");
        std::fs::create_dir_all(&conf).unwrap();
        std::fs::write(
            conf.join("f1.env"),
            "MW_INDUSTRY=i1\nMW_FACTORY=f1\nMW_ADAPTER=tehas\nMW_REPO=o/r\n",
        )
        .unwrap();
        Skill { dir, fake }
    }

    fn command(&self, factory: &str, path: String) -> Command {
        let mut c = Command::new(self.dir.join("skill/scripts/release"));
        c.env_clear()
            .env("HOME", self.dir.join("home"))
            .env("MW_FACTORY", factory)
            .env("MW_GITHUB_API", &self.fake.url)
            .env("PATH", path);
        c
    }

    fn run_as(&self, factory: &str, args: &[&str]) -> Output {
        let bin = Path::new(env!("CARGO_BIN_EXE_industry-millwright"))
            .parent()
            .unwrap()
            .to_owned();
        let path = format!(
            "{}:{}:/usr/bin:/bin",
            self.dir.join("bin").display(),
            bin.display()
        );
        self.command(factory, path).args(args).output().unwrap()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("bin/gh.log")).unwrap_or_default()
    }
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn bad_usage_and_missing_settings_stop_before_github() {
    let s = Skill::new("usage");
    for args in [
        &[][..],
        &["show"][..],
        &["show", "x"][..],
        &["show", "012"][..],
        &["take", "100", "25"][..],
        &["take", "100", "025", "why"][..],
        &["nope", "100"][..],
        &["show", "100", "--since"][..],
        &["shipped", "100", "v1.2", "v1.2.5"][..],
    ] {
        let o = s.run_as("f1", args);
        assert_eq!(o.status.code(), Some(64), "{args:?}: {}", stderr(&o));
    }
    for bad in ["0", "-5", "+5", "an hour", ""] {
        let o = s.run_as("f1", &["tag", "v0.9.0", "--stuck-after", bad]);
        assert_eq!(o.status.code(), Some(64), "{bad:?}");
    }
    assert_eq!(s.log(), "", "no bad call reached GitHub");

    let o = s.run_as("nope", &["show", "100"]);
    assert_eq!(o.status.code(), Some(78), "{}", stderr(&o));
    assert_eq!(s.log(), "", "missing settings reach no GitHub");
}

#[test]
fn a_github_that_fails_exits_1_and_a_tag_2() {
    let s = Skill::new("down");
    // The tracker issue is the first read of `show`, the named tag and its
    // release those of `tag`: the port's fake answers each unreachable.
    let w = World::new().named("o/r");
    let seen = seam::faulty(
        &w,
        &[
            (Op::Blueprints(BlueprintsOp::Blueprint), Fault::Unreachable),
            (Op::CodeHost(CodeHostOp::ResolveTag), Fault::Unreachable),
            (Op::CodeHost(CodeHostOp::Release), Fault::Unreachable),
        ],
    );
    let site = seen.clone() as Arc<dyn Site>;
    let hosts = Hosts::of(&[("o/r", site)]);
    seam::point(&s.dir.join("bin"), &hosts);
    let o = s.run_as("f1", &["show", "100"]);
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(
        stderr(&o).starts_with("millwright: #100: "),
        "{}",
        stderr(&o)
    );
    let o = s.run_as("f1", &["tag", "v0.9.0"]);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    assert!(!seen.asked().is_empty(), "the code host was not asked");
}

#[test]
fn without_industry_millwright_on_path_it_stops_with_78() {
    let s = Skill::new("nobin");
    let path = format!("{}:/usr/bin:/bin", s.dir.join("bin").display());
    let o = s
        .command("f1", path)
        .args(["show", "100"])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(78), "{}", stderr(&o));
    assert!(stderr(&o).contains("release needs industry-millwright on PATH"));
    assert_eq!(s.log(), "");
}

/// An edit of the tracker refused on a public repository exits 76 and gives
/// the person the text it was to have, whole, with a new title where there is
/// one; on one that gives no facts it is a failed write.
#[test]
fn a_tracker_edit_refused_on_a_public_repository_is_the_persons() {
    let w = patch();
    let refused =
        || Faulty::new(FakeSite::new(&w)).on(Op::Blueprints(BlueprintsOp::Edit), Fault::Forbidden);
    let before = body(&w, 100);
    for args in [
        &["take", "100", "25", "an urgent fix"][..],
        &["drop", "100", "23", "needs a schema change"],
        &["shipped", "100", "v1.2.1", "v1.2.2"],
    ] {
        // What the same verb writes where it is not refused.
        let taken = patch();
        let old = title(&taken, 100);
        assert_eq!(run(&taken, &Mem::default(), args).code, 0, "{args:?}");
        let new = Some(title(&taken, 100)).filter(|t| *t != old);
        assert_eq!(new.is_some(), args[0] == "shipped");
        let new = new.map_or(String::new(), |t| format!(" Its new title: {t}"));
        let text = body(&taken, 100);
        let o = run_on(Arc::new(refused()), &Mem::default(), w.now(), args);
        assert_eq!(o.code, 76, "{args:?}: {}", o.err);
        let gives = format!(
            "This repository is public, and this workshop also holds private ones, so the chat changes nothing there. Here is the text, to put in yourself.\n\nIt takes the place of the whole text of o/r#100.{new}\n\n{}\n",
            text.trim_end_matches('\n')
        );
        assert_eq!(o.out, gives, "{args:?}");
        let unread = refused().on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden);
        let o = run_on(Arc::new(unread), &Mem::default(), w.now(), args);
        assert_eq!((o.code, o.out.as_str()), (1, ""), "{args:?}");
        assert!(o.err.contains("; nothing was written"), "{}", o.err);
    }
    assert_eq!(body(&w, 100), before);
}
