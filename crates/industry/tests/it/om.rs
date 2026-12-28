//! `industry om intake` through the adapter's ports (I4 slice 21): each
//! pass drives om over the test host's sockets, with tehas's fake site
//! served behind them, one `World` per repository, so what om reads and
//! writes is the ports' own values, reached as a host reaches them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use industry::om::{self, Entry, OnPorts, Report, State};
use port_site::testing::{ById, Hosts};
use sha2::{Digest, Sha256};
use tehas_ports::fake::{
    FACTORY, FACTORY_ID, FakeSite, Fault, Faulty, Op, TicketSpec, TicketsOp, World, Wrote,
};
use tehas_ports::{
    AccountKind, Actor, At, BlueprintWrites, Blueprints, Board, Body, Caller, CodeHost,
    CodeHostWrites, Got, Identity, Mark, MarkName, MarkSpec, MeterRow, Named, NewTicket, Realm,
    Site, SitePage, Standing, TicketKey, TicketWrites, Tickets, WebLink, Write,
};
use ticket_text::Home;

const FP: &str = "55e9e1dd33558317";
const REPO: &str = "o/shop";
/// Where the fake site says the project's page is.
const HOME: Home = Home {
    repo: REPO,
    host: "fake.test",
    path: REPO,
};

fn draft(action: &str, prio: &str) -> String {
    serde_json::json!({"om": 1, "draft": {
        "action": action, "fingerprint": FP, "priority": prio, "alert": false,
        "title": "shop: TimeoutError in charge", "body": "## What the live product shows\n\n- Kind: `TimeoutError`\n",
        "signal": {}, "analysis": {}
    }})
    .to_string()
}

fn entry(name: &str, text: String) -> Entry {
    Entry {
        name: name.into(),
        digest: format!("{:x}", Sha256::digest(text.as_bytes())),
        text,
    }
}

fn label(name: &str) -> Mark {
    Mark::Project(MarkName::new(name).unwrap())
}

fn shop() -> World {
    World::new().named(REPO)
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

fn key(n: u64) -> TicketKey {
    TicketKey::Number(std::num::NonZeroU64::new(n).unwrap())
}

/// One intake pass: `site` served on the sockets of `REPO`'s row, and om
/// reaching it as a host does, through the seam's site of the row.
async fn pass(entries: &[Entry], state: &mut State, site: Arc<dyn Site>) -> Report {
    pass_on(entries, state, &Hosts::of(&[(REPO, site)])).await
}

/// One intake pass over `hosts`.
async fn pass_on(entries: &[Entry], state: &mut State, hosts: &Hosts) -> Report {
    pass_when(entries, state, hosts, &net::now).await
}

/// [`pass`] with the clock standing at `at`.
async fn pass_at(entries: &[Entry], state: &mut State, site: Arc<dyn Site>, at: i64) -> Report {
    pass_when(entries, state, &Hosts::of(&[(REPO, site)]), &|| at).await
}

async fn pass_when(
    entries: &[Entry],
    state: &mut State,
    hosts: &Hosts,
    clock: &dyn Fn() -> i64,
) -> Report {
    let tracker = OnPorts::new(&hosts.sites(), REPO).expect("the row is there");
    let mut save = |_: &State| Ok(());
    om::intake(entries, REPO, state, &tracker, clock, &mut save).await
}

fn writes(w: &World) -> Vec<Write> {
    w.wrote()
        .into_iter()
        .map(|Wrote { what, .. }| what)
        .collect()
}

fn filed(w: &World) -> Vec<NewTicket> {
    writes(w)
        .into_iter()
        .filter_map(|x| match x {
            Write::FileTicket(new) => Some(new),
            _ => None,
        })
        .collect()
}

/// A state whose write of `FP` began on an earlier pass and was not seen
/// to end.
fn pending() -> State {
    let mut st = State::default();
    st.pending.insert(FP.to_owned(), "earlier".to_owned());
    st
}

#[tokio::test(flavor = "current_thread")]
async fn a_draft_is_filed_with_its_labels_made_and_its_marker_beside_the_text() {
    let w = shop();
    let mut st = State::default();
    let r = pass(&[entry("a.json", draft("file", "p1"))], &mut st, site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let made = filed(&w);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].markers, vec![om::marker(FP).unwrap()]);
    assert_eq!(made[0].marks, vec![label("om"), label("om:p1")]);
    let Body::Text(text) = &made[0].text else {
        panic!("{:?}", made[0].text);
    };
    assert!(text.starts_with("Filed by tehas-om"), "{text}");
    assert!(!text.contains("tehas-om fingerprint"), "{text}");
    // Each label is made to exist before the issue, its colour left be.
    let spec = |name: &str| MarkSpec {
        name: MarkName::new(name).unwrap(),
        colour: None,
        about: None,
    };
    assert_eq!(
        writes(&w)[..2],
        [
            Write::EnsureMark(spec("om")),
            Write::EnsureMark(spec("om:p1"))
        ]
    );
    assert_eq!(r.opened.len(), 1);
    assert_eq!(st.issues.get(FP).copied(), Some(r.opened[0].1));
}

/// An issue om filed, read through the ports: its marker, in a body of
/// ours, finds it, closed too, and nothing is filed. That 1.0's literal
/// text reads as this marker is the adapter's test
/// (`ports::tests::find_marked`, over 1.0's body).
#[tokio::test(flavor = "current_thread")]
async fn a_filed_fingerprint_is_found_not_filed_again() {
    let w = shop().ticket(7, |t| {
        t.title("shop: TimeoutError in charge")
            .mark(label("om"))
            .marker(om::marker(FP).unwrap())
            .closed(tehas_ports::CloseReason::Done)
    });
    let mut st = pending();
    let r = pass(&[entry("a.json", draft("file", "p3"))], &mut st, site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(filed(&w).is_empty(), "{:?}", writes(&w));
    assert_eq!(st.issues.get(FP), Some(&7));
    assert!(st.pending.is_empty());
}

/// The draft's own marker, escaped by the neutral pass, as 1.0's bodies
/// hold it.
fn escaped() -> String {
    format!("Filed by tehas-om.\n\n&lt;!-- tehas-om fingerprint={FP} -->\n")
}

/// The fingerprint's raw text, beside the marker: an issue of ours carrying
/// om's label whose marker no longer reads is found by its escaped line.
#[tokio::test(flavor = "current_thread")]
async fn the_fingerprints_text_finds_an_issue_whose_marker_does_not_read() {
    let w = shop().ticket(9, |t| {
        t.title("shop: TimeoutError")
            .text(&escaped())
            .mark(label("om"))
    });
    let mut st = pending();
    let r = pass(&[entry("a.json", draft("file", "p3"))], &mut st, site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(filed(&w).is_empty());
    assert_eq!(st.issues.get(FP), Some(&9));
}

/// The same on a host that tells the App's own account by the id each call
/// names, as a real one does: om reads its id and gives it to its sites, so
/// what it filed is its own and is not filed twice
/// (tehas-app/tehas-industry#3114).
#[tokio::test(flavor = "current_thread")]
async fn a_host_that_tells_the_app_by_its_id_finds_oms_own_filing() {
    let world = |kind| {
        shop()
            .with_account(FACTORY, kind, Standing::Write)
            .ticket(9, |t| {
                t.title("shop: TimeoutError")
                    .text(&escaped())
                    .mark(label("om"))
            })
    };
    let (named, unnamed) = (world(AccountKind::Ours), world(AccountKind::Bot));
    let row = ById {
        id: FACTORY_ID,
        named: site(&named),
        unnamed: site(&unnamed),
    };
    let hosts = Hosts::by_id(&[(REPO, row)], None);
    let mut st = pending();
    let r = pass_on(&[entry("a.json", draft("file", "p3"))], &mut st, &hosts).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(filed(&named).is_empty() && filed(&unnamed).is_empty());
    assert_eq!(st.issues.get(FP), Some(&9));
}

/// How a test's issue is made.
type Shape = fn(TicketSpec) -> TicketSpec;

/// A search hit that is not om's filing: no om label, a person's issue, or
/// the bare fingerprint without om's word. Each is filed anew.
#[tokio::test(flavor = "current_thread")]
async fn a_hit_that_is_not_oms_own_text_is_not_the_filing() {
    let cases: [(&str, Shape); 3] = [
        ("no label", |t| t.title("a note").text(&escaped())),
        ("a person's", |t| {
            t.title("a copy")
                .author("stranger")
                .text(&escaped())
                .mark(label("om"))
        }),
        ("bare hex", |t| t.title("a note").text(FP).mark(label("om"))),
    ];
    for (why, spec) in cases {
        let w = shop().ticket(9, spec);
        let mut st = pending();
        pass(&[entry("a.json", draft("file", "p3"))], &mut st, site(&w)).await;
        assert_eq!(filed(&w).len(), 1, "{why}");
        assert_ne!(st.issues.get(FP), Some(&9), "{why}");
    }
}

/// `find_marked` past its bound: the om issues made since the write began
/// are read for the marker in their text, so one big issue cannot stop
/// every look.
#[tokio::test(flavor = "current_thread")]
async fn past_find_marked_s_bound_the_issues_made_since_are_read() {
    let w = shop().ticket(7, |t| {
        t.title("filed")
            .mark(label("om"))
            .marker(om::marker(FP).unwrap())
    });
    let cut = || -> Arc<dyn Site> {
        Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::Tickets(TicketsOp::FindMarked), Fault::Cut))
    };
    // The world's clock, 1_000_000, as the write's start.
    let mut st = State::default();
    st.pending
        .insert(FP.to_owned(), "1970-01-12T13:46:40+00:00".to_owned());
    let r = pass(&[entry("a.json", draft("file", "p3"))], &mut st, cut()).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(filed(&w).is_empty());
    assert_eq!(st.issues.get(FP), Some(&7));

    // With no start to narrow by, the cut is the answer: nothing is filed.
    let mut st = pending();
    let r = pass(&[entry("a.json", draft("file", "p3"))], &mut st, cut()).await;
    assert_eq!(r.problems.len(), 1);
    assert!(filed(&w).is_empty());
}

/// A look for the marker that fails files nothing: the write stays
/// pending, for the next pass to look again.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_look_for_the_marker_files_nothing() {
    for op in [TicketsOp::FindMarked, TicketsOp::Search] {
        let w = shop();
        let faulty: Arc<dyn Site> =
            Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::Tickets(op), Fault::Timeout));
        let mut st = pending();
        let r = pass(&[entry("a.json", draft("file", "p3"))], &mut st, faulty).await;
        assert_eq!(r.problems.len(), 1, "{op:?}");
        assert!(filed(&w).is_empty(), "{op:?}");
        assert!(st.pending.contains_key(FP));
    }
}

/// A filing whose answer was lost after it was made stays pending, and
/// the next pass finds it by its marker: one issue for one fingerprint.
#[tokio::test(flavor = "current_thread")]
async fn a_lost_filing_is_found_on_the_next_pass() {
    let w = shop();
    let lost: Arc<dyn Site> = Arc::new(Faulty::new(FakeSite::new(&w)).on(
        Op::Tickets(TicketsOp::File),
        Fault::TimeoutMaybe { applied: true },
    ));
    let e = entry("a.json", draft("file", "p3"));
    let mut st = State::default();
    let r = pass(std::slice::from_ref(&e), &mut st, lost).await;
    assert_eq!(r.problems.len(), 1);
    assert!(st.pending.contains_key(FP));
    assert_eq!(filed(&w).len(), 1);
    let r = pass(&[e], &mut st, site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(filed(&w).len(), 1, "never filed twice");
    assert!(st.issues.contains_key(FP) && st.pending.is_empty());
}

/// How long after a write began its "not there" says nothing: the longest
/// call, and then the settle time the shipped adapter names.
fn landing() -> i64 {
    let settle = port_site::entry::settle_seconds();
    i64::try_from(port_site::sites::PASS.as_secs() + settle).unwrap()
}

/// `site` over `w` whose answers to `op` are lost, the write made or not.
fn losing(w: &World, op: TicketsOp, applied: bool) -> Arc<dyn Site> {
    Arc::new(Faulty::new(FakeSite::new(w)).on(Op::Tickets(op), Fault::TimeoutMaybe { applied }))
}

/// What a pass says of the draft in `file` whose write may land until
/// `until`.
fn waits(file: &str, until: &str) -> String {
    format!(
        "{file}: a write begun earlier was not seen to end and may still land; waiting until {until}, nothing filed again before that"
    )
}

/// The notes written to `w`.
fn noted(w: &World) -> usize {
    let note = |x: &&Write| matches!(x, Write::TicketNote { .. });
    writes(w).iter().filter(note).count()
}

/// The settle time is the shipped entry's own, and the message names the
/// second the wait ends at.
#[test]
fn the_wait_is_the_longest_call_and_the_adapters_settle_time() {
    assert_eq!(landing(), 120 + 60);
}

/// A filing whose answer was lost and that is not found is not filed again
/// while it may still land, on the same pass or a later one, and the pass
/// says until when. Once it can no longer land it is filed.
#[tokio::test(flavor = "current_thread")]
async fn a_lost_filing_not_found_is_filed_again_only_once_it_cannot_land() {
    let w = shop();
    let at = w.now().secs();
    assert_eq!(at, 1_000_000);
    let e = [
        entry("a.json", draft("file", "p3")),
        entry("b.json", draft("elevate", "p2")),
    ];
    let mut st = State::default();
    let r = pass_at(&e, &mut st, losing(&w, TicketsOp::File, false), at).await;
    let until = "1970-01-12T13:49:40+00:00";
    assert_eq!(r.problems.len(), 2, "{:?}", r.problems);
    assert!(r.problems[0].contains("timed out"), "{:?}", r.problems);
    assert_eq!(r.problems[1], waits("b.json", until));
    let before = st.clone();
    let r = pass_at(&e, &mut st, site(&w), at + landing()).await;
    assert_eq!(r.problems, [waits("a.json", until), waits("b.json", until)]);
    assert!(filed(&w).is_empty(), "{:?}", writes(&w));
    assert_eq!(st, before, "the wait does not begin anew");
    let r = pass_at(&e[..1], &mut st, site(&w), at + landing() + 1).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(filed(&w).len(), 1);
    assert!(st.pending.is_empty());
}

/// An elevation whose answer was lost after its note was made is found by
/// that note, at once, and not noted a second time.
#[tokio::test(flavor = "current_thread")]
async fn a_lost_elevation_is_found_by_its_note() {
    let w = shop().ticket(7, |t| t.title("filed").mark(label("om")));
    let at = w.now().secs();
    let e = [entry("b.json", draft("elevate", "p2"))];
    let mut st = State::default();
    st.issues.insert(FP.to_owned(), 7);
    let r = pass_at(&e, &mut st, losing(&w, TicketsOp::Note, true), at).await;
    assert_eq!(r.problems.len(), 1, "{:?}", r.problems);
    assert_eq!(noted(&w), 1);
    let r = pass_at(&e, &mut st, site(&w), at + 1).await;
    assert_eq!(r, Report::default());
    assert_eq!(noted(&w), 1, "never noted twice");
    assert!(st.pending.is_empty() && st.files.contains_key("b.json"));
}

/// One whose note is not there waits as a filing does, and is noted once it
/// can no longer land.
#[tokio::test(flavor = "current_thread")]
async fn a_lost_elevation_not_found_is_noted_again_only_once_it_cannot_land() {
    let w = shop().ticket(7, |t| t.title("filed").mark(label("om")));
    let at = w.now().secs();
    let e = [entry("b.json", draft("elevate", "p2"))];
    let mut st = State::default();
    st.issues.insert(FP.to_owned(), 7);
    pass_at(&e, &mut st, losing(&w, TicketsOp::Note, false), at).await;
    let r = pass_at(&e, &mut st, site(&w), at + landing()).await;
    assert_eq!(r.problems, [waits("b.json", "1970-01-12T13:49:40+00:00")]);
    assert_eq!(noted(&w), 0);
    let r = pass_at(&e, &mut st, site(&w), at + landing() + 1).await;
    assert_eq!(r.raised, [(FP.to_owned(), 7)], "{:?}", r.problems);
    assert_eq!(noted(&w), 1);
}

/// A state whose write of `FP` began at `at`.
fn begun(at: i64) -> State {
    let mut st = State::default();
    let at = chrono::DateTime::from_timestamp(at, 0).unwrap();
    st.pending.insert(FP.to_owned(), at.to_rfc3339());
    st
}

const YEAR: i64 = 365 * 24 * 3600;

/// A write whose time stands ahead of the clock is waited for from now on,
/// and no longer than any other. The new time is saved, so the wait ends.
#[tokio::test(flavor = "current_thread")]
async fn a_write_begun_ahead_of_the_clock_waits_no_longer_than_another() {
    for action in ["file", "elevate"] {
        let w = shop().ticket(7, |t| t.title("filed").mark(label("om")));
        let at = w.now().secs();
        let e = [entry("a.json", draft(action, "p2"))];
        let mut st = begun(at + YEAR);
        if action == "elevate" {
            st.issues.insert(FP.to_owned(), 7);
        }
        let until = "1970-01-12T13:49:40+00:00";
        for later in [0, 60] {
            let r = pass_at(&e, &mut st, site(&w), at + later).await;
            assert_eq!(r.problems, [waits("a.json", until)], "{action} {later}");
        }
        assert_eq!(filed(&w).len() + noted(&w), 0, "{action}");
        let r = pass_at(&e, &mut st, site(&w), at + landing() + 1).await;
        assert!(r.problems.is_empty(), "{action}: {:?}", r.problems);
        assert_eq!(filed(&w).len() + noted(&w), 1, "{action}");
    }
}

/// The same write is found when it landed, however long ago: the time ahead
/// of the clock is no bound for the look.
#[tokio::test(flavor = "current_thread")]
async fn a_landed_write_begun_ahead_of_the_clock_is_found() {
    let words = om::text(&om::parse(&draft("elevate", "p2")).unwrap(), &HOME)
        .unwrap()
        .1;
    for action in ["file", "elevate"] {
        let marker = || vec![om::marker(FP).unwrap()];
        let w = shop().ticket(7, |t| {
            t.title("filed")
                .mark(label("om"))
                .mark(label("om:p2"))
                .marker(om::marker(FP).unwrap())
                .comment_marked(FACTORY, &words, marker())
        });
        let at = w.now().secs() + 2 * 3600;
        let e = [entry("a.json", draft(action, "p2"))];
        let mut st = begun(at + YEAR);
        if action == "elevate" {
            st.issues.insert(FP.to_owned(), 7);
        }
        let r = pass_at(&e, &mut st, site(&w), at).await;
        assert_eq!(r, Report::default(), "{action}");
        assert!(writes(&w).is_empty(), "{action}: {:?}", writes(&w));
        assert!(st.pending.is_empty() && st.files.contains_key("a.json"));
    }
}

/// A look for a filing that is cut ends the wait of a time ahead of the clock
/// too: the time is put right, so a later look has a start to narrow by.
#[tokio::test(flavor = "current_thread")]
async fn a_cut_look_puts_a_time_ahead_of_the_clock_right() {
    let w = shop();
    let at = w.now().secs();
    let cut = || -> Arc<dyn Site> {
        Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::Tickets(TicketsOp::FindMarked), Fault::Cut))
    };
    let e = [entry("a.json", draft("file", "p3"))];
    let mut st = begun(at + YEAR);
    let r = pass_at(&e, &mut st, cut(), at).await;
    assert_eq!(
        r.problems,
        ["a.json: the search for its marker: the answer is longer than its bound"]
    );
    let r = pass_at(&e, &mut st, cut(), at + landing() + 1).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(filed(&w).len(), 1);
}

/// More newer comments than the look reads hide the lost one for good: while
/// it may still land the draft waits, and then it is noted again, once, and
/// the pass says what it could not see.
#[tokio::test(flavor = "current_thread")]
async fn an_elevation_whose_look_is_cut_is_noted_again_once_it_cannot_land() {
    for ahead in [0, YEAR] {
        let w = shop().ticket(7, |t| {
            (0..101).fold(
                t.title("filed").mark(label("om")).mark(label("om:p2")),
                |t, _| t.comment("stranger", "me too"),
            )
        });
        let at = w.now().secs();
        let e = [entry("b.json", draft("elevate", "p2"))];
        let mut st = begun(at + ahead);
        st.issues.insert(FP.to_owned(), 7);
        let r = pass_at(
            &e,
            &mut st,
            site(&w),
            at + landing() * i64::from(ahead == 0),
        )
        .await;
        assert_eq!(
            r.problems,
            ["b.json: the look for its comment: the answer is longer than its bound"]
        );
        assert_eq!(noted(&w), 0);
        let r = pass_at(&e, &mut st, site(&w), at + landing() + 1).await;
        assert_eq!(
            r.problems,
            [
                "b.json: the look for its comment could not see all comments of #7; it is sent again and may stand there twice"
            ]
        );
        assert_eq!((r.raised.len(), noted(&w)), (1, 1));
        let r = pass_at(&e, &mut st, site(&w), at + landing() + 2).await;
        assert_eq!((r, noted(&w)), (Report::default(), 1), "once");
    }
}

/// A comment too large to read hides the lost one as well: the draft waits
/// and is then noted again, once.
#[tokio::test(flavor = "current_thread")]
async fn an_elevation_beside_a_comment_too_large_to_read_is_noted_again() {
    let w = shop().ticket(7, |t| {
        t.title("filed").mark(label("om")).mark(label("om:p2"))
    });
    let at = w.now().secs();
    let e = [entry("b.json", draft("elevate", "p2"))];
    let large = || -> Arc<dyn Site> {
        let op = Op::Blueprints(tehas_ports::fake::BlueprintsOp::Blueprint);
        Arc::new(Faulty::new(FakeSite::new(&w)).on(op, Fault::TooLarge))
    };
    let mut st = begun(at);
    st.issues.insert(FP.to_owned(), 7);
    let r = pass_at(&e, &mut st, large(), at + landing()).await;
    assert_eq!(
        r.problems,
        ["b.json: the look for its comment: an item is too large to read whole"]
    );
    assert_eq!(noted(&w), 0);
    let r = pass_at(&e, &mut st, large(), at + landing() + 1).await;
    assert_eq!(
        r.problems,
        [
            "b.json: the look for its comment could not see all comments of #7; it is sent again and may stand there twice"
        ]
    );
    let r = pass_at(&e, &mut st, large(), at + landing() + 2).await;
    assert_eq!((r, noted(&w)), (Report::default(), 1), "once");
}

/// A time a few seconds ahead of the clock still narrows the look: a comment
/// of ours of the same words from a month before is not the lost one.
#[tokio::test(flavor = "current_thread")]
async fn a_time_just_ahead_of_the_clock_still_bounds_the_look() {
    let words = om::text(&om::parse(&draft("elevate", "p2")).unwrap(), &HOME)
        .unwrap()
        .1;
    let w = shop().ticket(7, |t| {
        t.title("filed").mark(label("om:p2")).comment_marked(
            FACTORY,
            &words,
            vec![om::marker(FP).unwrap()],
        )
    });
    let at = w.now().secs() + 30 * 24 * 3600;
    let e = [entry("b.json", draft("elevate", "p2"))];
    let mut st = begun(at + 5);
    st.issues.insert(FP.to_owned(), 7);
    let r = pass_at(&e, &mut st, site(&w), at).await;
    assert_eq!(r.problems, [waits("b.json", "1970-02-11T13:49:40+00:00")]);
    let r = pass_at(&e, &mut st, site(&w), at + landing() + 1).await;
    assert_eq!(r.raised, [(FP.to_owned(), 7)], "{:?}", r.problems);
    assert_eq!(noted(&w), 1);
}

/// A write the site refused cannot land: no later pass or draft waits for it.
#[tokio::test(flavor = "current_thread")]
async fn a_refused_write_begins_no_wait() {
    for (op, action) in [(TicketsOp::File, "file"), (TicketsOp::Note, "elevate")] {
        for fault in [
            Fault::Refused(tehas_ports::Refusal::Invalid),
            Fault::Forbidden,
        ] {
            let w = shop().ticket(7, |t| t.title("filed").mark(label("om")));
            let at = w.now().secs();
            let e = [entry("a.json", draft(action, "p2"))];
            let mut st = State::default();
            if action == "elevate" {
                st.issues.insert(FP.to_owned(), 7);
            }
            let no = Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::Tickets(op), fault));
            let r = pass_at(&e, &mut st, no, at).await;
            assert_eq!(r.problems.len(), 1, "{:?}", r.problems);
            assert!(st.pending.is_empty(), "{action}: {:?}", st.pending);
            let r = pass_at(&e, &mut st, site(&w), at + 1).await;
            assert!(r.problems.is_empty(), "{action}: {:?}", r.problems);
            assert_eq!(filed(&w).len() + noted(&w), 1, "{action}");
        }
    }
}

/// A draft written again whose answer is lost too waits from the second
/// write on.
#[tokio::test(flavor = "current_thread")]
async fn a_second_lost_answer_has_its_own_wait() {
    let w = shop();
    let at = w.now().secs();
    let e = [entry("a.json", draft("file", "p3"))];
    let lost = || losing(&w, TicketsOp::File, false);
    let mut st = State::default();
    pass_at(&e, &mut st, lost(), at).await;
    let second = at + landing() + 1;
    let r = pass_at(&e, &mut st, lost(), second).await;
    assert!(r.problems[0].contains("timed out"), "{:?}", r.problems);
    let r = pass_at(&e, &mut st, site(&w), second + landing()).await;
    assert_eq!(r.problems, [waits("a.json", "1970-01-12T13:52:41+00:00")]);
    assert!(filed(&w).is_empty(), "{:?}", writes(&w));
}

/// A note of the same words is not the lost one when somebody else wrote
/// it, when the issue lacks the label the raise puts on first, or when it
/// is from long before the write.
#[tokio::test(flavor = "current_thread")]
async fn a_note_that_is_not_the_lost_elevation_s_is_not_taken_for_it() {
    let words = om::text(&om::parse(&draft("elevate", "p2")).unwrap(), &HOME)
        .unwrap()
        .1;
    for (why, login, mark, age) in [
        ("another's", "stranger", "om:p2", 0),
        ("no label", FACTORY, "om:p3", 0),
        ("long before", FACTORY, "om:p2", 2 * 3600),
        ("the lost one", FACTORY, "om:p2", 0),
    ] {
        let marker = vec![om::marker(FP).unwrap()];
        let w = shop().ticket(7, |t| {
            t.title("filed")
                .mark(label(mark))
                .comment_marked(login, &words, marker)
        });
        let at = w.now().secs() + age;
        let mut st = begun(at);
        st.issues.insert(FP.to_owned(), 7);
        let e = [entry("b.json", draft("elevate", "p2"))];
        let r = pass_at(&e, &mut st, site(&w), at + landing() + 1).await;
        assert!(r.problems.is_empty(), "{why}: {:?}", r.problems);
        assert_eq!(noted(&w), usize::from(why != "the lost one"), "{why}");
    }
}

/// An elevation of a filed fingerprint: its label made and put on, then
/// the note with the marker beside it, the one write not to repeat, last.
#[tokio::test(flavor = "current_thread")]
async fn an_elevation_notes_the_issue_and_labels_it() {
    let w = shop().ticket(7, |t| t.title("filed").mark(label("om")));
    let mut st = State::default();
    st.issues.insert(FP.to_owned(), 7);
    let r = pass(
        &[entry("b.json", draft("elevate", "p2"))],
        &mut st,
        site(&w),
    )
    .await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.raised, vec![(FP.to_owned(), 7)]);
    let wrote = writes(&w);
    assert!(
        matches!(&wrote[..], [Write::EnsureMark(_), Write::Mark { mark, .. }, Write::TicketNote { ticket, markers, .. }]
            if *ticket == key(7) && *markers == vec![om::marker(FP).unwrap()] && *mark == label("om:p2")),
        "{wrote:?}"
    );
}

#[test]
fn a_tehas_om_body_keeps_its_fence_and_loses_its_own_mentions() {
    let body = "## Where it surfaces in the source\n\nRead at `v1.4.2`.\n\n```\n>17 | raise TimeoutError(@someone)\n```\n\nPing @someone, see #12.\n\n<!-- tehas-om fingerprint=55e9e1dd33558317 -->\n";
    let d = om::Draft {
        kind: om::Kind::File,
        fingerprint: FP.into(),
        priority: "p3".into(),
        title: "shop: TimeoutError in charge".into(),
        body: body.into(),
    };
    let (_, out) = om::text(&d, &HOME).unwrap();
    // The fence is code: kept as written.
    assert!(
        out.contains("```\n>17 | raise TimeoutError(@someone)\n```"),
        "{out}"
    );
    // Outside it, a mention does not reach a person.
    assert!(!out.contains("Ping @someone"), "{out}");
    // The draft's own marker is escaped by the pass, as 1.0 filed it, so it
    // is text: the adapter writes industry's marker beside the text.
    assert!(!out.contains("<!--"), "{out}");
}

/// A site that knows the texts `known` takes as holding a marker, and is
/// the inner site for all else. Which words make a marker is the adapter's
/// to know: what stands here is that om asks, with the text as it would be
/// filed, and does as it is told.
struct Knows<F>(Arc<dyn Site>, F);

impl<F: Fn(&str) -> bool + Send + Sync> Site for Knows<F> {
    fn realms(&self) -> &[Realm] {
        self.0.realms()
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.0.tickets(by, caller)
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.0.ticket_writes(by, caller)
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.0.blueprints(by, caller)
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.0.blueprint_writes(by, caller)
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.0.code_host(by, caller)
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.0.code_host_writes(by, caller)
    }
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.0.identity(by, caller)
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.0.board(by, caller)
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.0.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.0.mark_name(mark)
    }
    fn holds_marker(&self, text: &str) -> bool {
        (self.1)(text)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        self.0.until(until)
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.0.read_names(text)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.0.read_page(page)
    }
}

/// A draft file of `title` and `body`.
fn entry_with(title: &str, body: &str) -> Entry {
    let text = serde_json::json!({"om": 1, "draft": {
        "action": "file", "fingerprint": FP, "priority": "p3",
        "title": title, "body": body,
    }})
    .to_string();
    entry("a.json", text)
}

/// A draft whose `part` holds `marker` is skipped and said once, on a first
/// pass and on one after a write that was begun and never seen to end; and
/// nothing at all is asked of GitHub, on that pass or the next.
async fn skipped_and_said_once(part: &str, marker: &'static str, e: Entry) {
    for mut st in [State::default(), pending()] {
        let w = shop();
        let github = Arc::new(Faulty::new(FakeSite::new(&w)));
        let knows = || -> Arc<dyn Site> {
            Arc::new(Knows(github.clone(), move |t: &str| t.contains(marker)))
        };
        let r = pass(std::slice::from_ref(&e), &mut st, knows()).await;
        assert_eq!(
            r.problems,
            [format!(
                "a.json: skipped: the {part} still holds a marker: the adapter writes markers alone"
            )],
            "{marker}"
        );
        let r = pass(std::slice::from_ref(&e), &mut st, knows()).await;
        assert_eq!(r, Report::default(), "{marker}: said once");
        assert!(github.asked().is_empty(), "{marker}: {:?}", github.asked());
        assert!(writes(&w).is_empty(), "{marker}");
    }
}

/// [`skipped_and_said_once`] for a marker in a fence, which the neutral
/// pass keeps as it was written.
async fn fenced_is_skipped(marker: &'static str) {
    let e = entry_with("shop: a title", &format!("```\n{marker}\n```\n"));
    skipped_and_said_once("body", marker, e).await;
}

/// A marker left in the text after the neutral pass, in a fence it keeps,
/// is refused before anything is sent: the adapter writes markers alone.
#[tokio::test(flavor = "current_thread")]
async fn a_text_that_still_holds_a_marker_is_refused() {
    fenced_is_skipped("<!-- tehas:stopped -->").await;
}

/// A report that quotes an older one whole, its marker with it, would be
/// taken for the older one by the search of its fingerprint, and that one
/// never filed (tehas-app/tehas-industry#2920). Each form the adapter knows
/// is its own to name, so a closing one and one behind a white space that is
/// no plain blank are skipped as well, and so is a bare one, which the adapter
/// knows outside a fence alone.
#[tokio::test(flavor = "current_thread")]
async fn a_draft_that_quotes_an_older_report_s_marker_is_refused() {
    for marker in [
        "<!-- tehas-om fingerprint=66e9e1dd33558317 -->",
        "<!-- /tehas:last-attempt -->",
        "<!--\u{a0}tehas:ready -->",
    ] {
        fenced_is_skipped(marker).await;
    }
    let bare = "tehas:blocked by=3";
    let e = entry_with("shop: a title", &format!("As the log says:\n\n{bare}\n"));
    skipped_and_said_once("body", bare, e).await;
}

/// The title is asked about as well as the body, and the skip names it.
#[tokio::test(flavor = "current_thread")]
async fn a_title_that_holds_a_marker_is_refused() {
    let e = entry_with("shop: tehas:blocked by=3", "a body");
    skipped_and_said_once("title", "tehas:blocked by=3", e).await;
}

/// A plain comment kept in a fence is text of the report, not a marker:
/// the draft is filed.
#[tokio::test(flavor = "current_thread")]
async fn a_fenced_plain_comment_is_filed() {
    let w = shop();
    let e = entry_with(
        "shop: a title",
        "```\n<!-- a plain note from the log -->\n```\n",
    );
    let r = pass(&[e], &mut State::default(), site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let made = filed(&w);
    assert_eq!(made.len(), 1);
    assert!(
        matches!(&made[0].text, Body::Text(t) if t.contains("<!-- a plain note from the log -->")),
        "{:?}",
        made[0].text
    );
}

/// A site that cannot tell files nothing and says so, on each pass while
/// it lasts: the draft may be a plain one, so it is not recorded as
/// skipped, and the first site that can tell files it.
#[tokio::test(flavor = "current_thread")]
async fn a_site_that_cannot_tell_files_nothing_and_the_draft_waits() {
    let w = shop();
    let github = Arc::new(Faulty::new(FakeSite::new(&w)));
    let e = entry("a.json", draft("file", "p3"));
    for mut st in [State::default(), pending()] {
        for _ in 0..2 {
            let deaf: Arc<dyn Site> = Arc::new(Knows(github.clone(), |_: &str| true));
            let r = pass(std::slice::from_ref(&e), &mut st, deaf).await;
            assert_eq!(
                r.problems,
                ["a.json: the site could not be asked whether the title holds a marker; not filed"]
            );
            assert!(github.asked().is_empty(), "{:?}", github.asked());
            assert!(st.files.is_empty(), "{:?}", st.files);
        }
    }
    let r = pass(&[e], &mut State::default(), site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(filed(&w).len(), 1);
}

/// A host that stalls past the caller's limit on its first answer and gives
/// each later one is no host that read a marker: the draft is filed on that
/// pass, and nothing is said of it (tehas-app/tehas-industry#2920).
#[tokio::test(flavor = "current_thread")]
async fn a_lost_first_answer_about_a_plain_draft_files_it() {
    let w = shop();
    let stalled = AtomicBool::new(false);
    let slow: Arc<dyn Site> = Arc::new(Knows(site(&w), move |_: &str| {
        if !stalled.swap(true, Ordering::SeqCst) {
            // The caller waits five seconds for an answer.
            std::thread::sleep(Duration::from_secs(6));
        }
        false
    }));
    let mut st = State::default();
    let r = pass(&[entry("a.json", draft("file", "p3"))], &mut st, slow).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(filed(&w).len(), 1);
    assert!(st.issues.contains_key(FP), "{st:?}");
}

/// A page that does not read files nothing and records nothing, on each pass
/// while it lasts: no draft is at fault, so the first pass that reads the page
/// files it (tehas-app/tehas-industry#2927).
#[tokio::test(flavor = "current_thread")]
async fn a_page_that_does_not_read_files_nothing_and_the_draft_waits() {
    let w = shop();
    let e = entry("a.json", draft("file", "p3"));
    for start in [State::default(), pending()] {
        let mut st = start.clone();
        for _ in 0..2 {
            let deaf = Arc::new(Faulty::new(FakeSite::new(&w)).on_reads(Fault::Unreachable));
            let r = pass(std::slice::from_ref(&e), &mut st, deaf.clone()).await;
            let [said] = r.problems.as_slice() else {
                panic!("{:?}", r.problems);
            };
            assert!(
                said.starts_with("the address of the project's page: "),
                "{said}"
            );
            assert!(said.ends_with("; nothing filed"), "{said}");
            assert_eq!(st, start, "nothing is recorded");
            assert!(deaf.asked().is_empty(), "{:?}", deaf.asked());
        }
    }
    let mut st = State::default();
    let r = pass(&[e], &mut st, site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(filed(&w).len(), 1);
    assert_eq!(st.files.len(), 1);
}

/// The page the site names decides which links stand: the project's own do,
/// and another's is shown as code. It is asked for once a pass.
#[tokio::test(flavor = "current_thread")]
async fn a_link_to_another_project_is_filed_as_code() {
    let w = shop();
    let own = "https://fake.test/o/shop/t/7";
    let other = "https://fake.test/o/else/wiki";
    let mut drafts = Vec::new();
    for (i, name) in ["a.json", "b.json"].iter().enumerate() {
        let mut e = entry_with("shop: a title", &format!("See {own} and {other}."));
        e.name = (*name).to_owned();
        e.text = e.text.replace(FP, &format!("{i}{}", &FP[1..]));
        drafts.push(e);
    }
    let r = pass(&drafts, &mut State::default(), site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    let made = filed(&w);
    assert_eq!(made.len(), 2);
    for new in &made {
        let Body::Text(text) = &new.text else {
            panic!("{:?}", new.text);
        };
        assert!(
            text.contains(&format!("See {own} and `{other}`.")),
            "{text}"
        );
    }
    assert_eq!(w.page_asks(), 1);
}

/// An address with no host or no path tells no link of the project from a
/// foreign one, so it is no home for a text.
#[test]
fn a_home_is_read_from_a_page_with_a_path() {
    let link = |s: &str| WebLink::new(s).expect("a link");
    for page in ["https://fake.test/o/shop", "https://fake.test/o/shop/?x=1"] {
        assert_eq!(om::home(REPO, &link(page)), Ok(HOME), "{page}");
    }
    for page in [
        "https://fake.test",
        "https://fake.test/",
        "https://fake.test/?x=1",
    ] {
        assert!(om::home(REPO, &link(page)).is_err(), "{page}");
    }
}

/// A marker of industry's, kept in a fence as written, is refused too.
#[tokio::test(flavor = "current_thread")]
async fn a_fenced_industry_marker_is_refused() {
    fenced_is_skipped("<!-- industry:planning -->").await;
}

/// White space between the opener and the word keeps a marker a marker:
/// the site is asked with the text as it was written.
#[tokio::test(flavor = "current_thread")]
async fn a_marker_with_white_space_after_the_opener_is_refused() {
    fenced_is_skipped("<!--   tehas:blocked by=7 -->").await;
}

/// Capitals hide nothing: the site is asked with the words in the case
/// they were written in.
#[tokio::test(flavor = "current_thread")]
async fn a_marker_in_capitals_is_refused() {
    for marker in ["<!-- TEHAS:ready -->", "<!-- Industry:running -->"] {
        fenced_is_skipped(marker).await;
    }
}

fn draft_with(title: &str, body: &str) -> om::Draft {
    om::Draft {
        kind: om::Kind::File,
        fingerprint: FP.into(),
        priority: "p3".into(),
        title: title.into(),
        body: body.into(),
    }
}

/// A draft quotes the live product's logs, and the issue may be public:
/// a title or body that holds any shape of secret is refused, naming the
/// shape and not the value (IND-G10 N7.2 X10).
#[test]
fn a_draft_that_holds_a_secret_is_refused() {
    for s in redact::secret_samples() {
        for d in [
            draft_with("shop: a title", &s.text),
            draft_with(&s.text, "## What the live product shows\n"),
        ] {
            let why = om::text(&d, &HOME).expect_err(&format!("{:?}", s.shape));
            assert!(why.contains(&format!("{:?}", s.shape)), "{why}");
            assert!(!s.shows_in(&why), "{why}");
        }
    }
}

/// A value split by a character the neutral pass drops is joined again by
/// that pass, so the draft is refused all the same: as written it may hold
/// no secret, but as filed it would.
#[test]
fn a_secret_split_by_a_hidden_character_is_refused() {
    for hidden in ['\u{200b}', '\u{200d}', '\u{ad}', '\u{2060}', '\u{feff}'] {
        for s in redact::secret_samples() {
            let half = s.value.chars().count() / 2;
            let at = s.value.char_indices().nth(half).map(|(i, _)| i).unwrap();
            let split = format!("{}{hidden}{}", &s.value[..at], &s.value[at..]);
            let text = s.text.replace(&s.value, &split);
            assert_ne!(text, s.text, "{:?}", s.shape);
            for d in [
                draft_with("shop: a title", &text),
                draft_with(&text, "## What the live product shows\n"),
            ] {
                let why = om::text(&d, &HOME).expect_err(&format!("{:?} {hidden:?}", s.shape));
                assert!(!s.shows_in(&why), "{why}");
            }
        }
    }
}

#[test]
fn a_draft_of_plain_lines_is_filed_as_it_was() {
    let plain = redact::plain_lines().join("\n");
    let (title, body) = om::text(&draft_with("shop: a title", &plain), &HOME).unwrap();
    assert_eq!(title, "shop: a title");
    // The neutral pass quotes a mention as ever; every other line stands.
    for line in redact::plain_lines().iter().filter(|l| !l.contains('@')) {
        assert!(body.contains(line.as_str()), "{line}: {body}");
    }
    for line in redact::plain_lines() {
        om::text(&draft_with(&line, "b"), &HOME).unwrap();
    }
}

/// Through a pass: the draft is not filed, the problem names the shape
/// alone, and the next pass does not say it again.
#[tokio::test(flavor = "current_thread")]
async fn a_pass_files_no_draft_that_holds_a_secret() {
    for s in redact::secret_samples() {
        let text = serde_json::json!({"om": 1, "draft": {
            "action": "file", "fingerprint": FP, "priority": "p3",
            "title": "shop: a title", "body": s.text,
        }})
        .to_string();
        let e = entry("a.json", text);
        let w = shop();
        let mut st = State::default();
        let r = pass(std::slice::from_ref(&e), &mut st, site(&w)).await;
        assert_eq!(r.problems.len(), 1, "{:?}: {:?}", s.shape, r.problems);
        assert!(!s.shows_in(&r.problems[0]), "{:?}", r.problems);
        assert!(writes(&w).is_empty(), "{:?}", s.shape);
        let r = pass(&[e], &mut st, site(&w)).await;
        assert!(r.problems.is_empty(), "{:?}", r.problems);
    }
}

/// A refused draft is said once: that version of the file is recorded, so
/// a later pass neither files it nor says it again.
#[tokio::test(flavor = "current_thread")]
async fn a_refused_draft_is_said_once() {
    let e = entry_with("shop: a title", "```\n<!-- tehas:stopped -->\n```\n");
    let w = shop();
    let knows =
        || -> Arc<dyn Site> { Arc::new(Knows(site(&w), |t: &str| t.contains("<!-- tehas:"))) };
    let mut st = State::default();
    let r = pass(std::slice::from_ref(&e), &mut st, knows()).await;
    assert_eq!(r.problems.len(), 1);
    let r = pass(&[e], &mut st, knows()).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(filed(&w).is_empty());
}

/// A done draft's record of itself must reach the state file: a save that
/// fails is said like every other, so the next pass does not redo the write
/// believing the record was kept.
#[tokio::test(flavor = "current_thread")]
async fn a_state_write_that_fails_on_a_done_draft_is_said() {
    let w = shop();
    let hosts = Hosts::of(&[(REPO, site(&w))]);
    let mut st = State::default();
    st.issues.insert(FP.to_owned(), 7); // the file's draft is done by fingerprint
    let tracker = OnPorts::new(&hosts.sites(), REPO).expect("the row is there");
    let mut save = |_: &State| Err("state: the disk is full".to_owned());
    // A second, unfiling draft follows a.json: the pass must stop at the
    // failed save, so this one is neither filed nor spoken of.
    let other = serde_json::json!({"om": 1, "draft": {
        "action": "file", "fingerprint": "66e9e1dd33558317", "priority": "p1", "alert": false,
        "title": "shop: TimeoutError in charge", "body": "## What the live product shows\n\n- Kind: `TimeoutError`\n",
        "signal": {}, "analysis": {}
    }})
    .to_string();
    let r = om::intake(
        &[entry("a.json", draft("file", "p1")), entry("b.json", other)],
        REPO,
        &mut st,
        &tracker,
        &net::now,
        &mut save,
    )
    .await;
    assert!(
        r.problems.iter().any(|p| p.contains("the disk is full")),
        "the failed save is said, not dropped: {:?}",
        r.problems
    );
    assert!(
        r.opened.is_empty(),
        "the pass stops at the failure: {:?}",
        r.opened
    );
    assert_eq!(
        r.problems.len(),
        1,
        "the failure is said once, and the draft after it says nothing: {:?}",
        r.problems
    );
}

/// A done file whose digest changed is not done: the pass files the new
/// version, and the state write on that path says its failure like every
/// other: a lost record there would make the next pass file it again.
#[tokio::test(flavor = "current_thread")]
async fn a_done_file_whose_digest_changed_is_filed_again_and_a_failed_write_said() {
    let w = shop();
    let mut st = State::default();
    st.issues.insert(FP.to_owned(), 7); // done by fingerprint...
    st.files
        .insert("a.json".to_owned(), "the-earlier-digest".to_owned()); // ...but the file moved on
    let hosts = Hosts::of(&[(REPO, site(&w))]);
    let tracker = OnPorts::new(&hosts.sites(), REPO).expect("the row is there");
    let mut save = |_: &State| Err("state: the disk is full".to_owned());
    // The new version of the file: new text, new digest, new fingerprint.
    let newer = serde_json::json!({"om": 1, "draft": {
        "action": "file", "fingerprint": "66e9e1dd33558317", "priority": "p1", "alert": false,
        "title": "shop: TimeoutError in charge", "body": "## What the live product shows\n\n- Kind: `TimeoutError`\n",
        "signal": {}, "analysis": {}
    }})
    .to_string();
    let r = om::intake(
        &[entry("a.json", newer)],
        REPO,
        &mut st,
        &tracker,
        &net::now,
        &mut save,
    )
    .await;
    assert!(
        r.problems.iter().any(|p| p.contains("the disk is full")),
        "the changed digest is not Done: the filing path ran, and its save said: {:?}",
        r.problems
    );
    assert!(
        r.opened.is_empty(),
        "the pass stops at the failure: {:?}",
        r.opened
    );
}

/// The lead's ruling: an om issue our bot wrote, its marker standing, is
/// ours after an edit only when the last editor stands at Triage or
/// higher. Read through om's own look (past `find_marked`'s bound, and the
/// search beside it), so the rule is om's as well as the adapter's.
#[tokio::test(flavor = "current_thread")]
async fn an_edit_keeps_the_filing_ours_only_by_triage_or_higher() {
    use tehas_ports::{AccountKind, Standing};
    for (login, standing, ours) in [
        ("triager", Some(Standing::Triage), true),
        ("maintainer", Some(Standing::Maintain), true),
        ("reader", Some(Standing::Read), false),
        ("stranger", None, false),
    ] {
        let mut w = shop();
        if let Some(standing) = standing {
            w = w.with_account(login, AccountKind::Person, standing);
        }
        let w = w.ticket(7, |t| {
            t.title("filed")
                .text(&escaped())
                .mark(label("om"))
                .marker(om::marker(FP).unwrap())
        });
        // The edit keeps the marker and the text.
        w.edit_elsewhere(&key(7), &escaped(), login);
        let cut: Arc<dyn Site> = Arc::new(
            Faulty::new(FakeSite::new(&w)).on(Op::Tickets(TicketsOp::FindMarked), Fault::Cut),
        );
        let mut st = State::default();
        st.pending
            .insert(FP.to_owned(), "1970-01-12T13:46:40+00:00".to_owned());
        let r = pass(&[entry("a.json", draft("file", "p3"))], &mut st, cut).await;
        assert!(r.problems.is_empty(), "{login}: {:?}", r.problems);
        assert_eq!(st.issues.get(FP) == Some(&7), ours, "{login}");
        assert_eq!(filed(&w).len(), usize::from(!ours), "{login}");
    }
}
