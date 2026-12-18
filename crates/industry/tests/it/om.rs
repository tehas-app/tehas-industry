//! `industry om intake` through the adapter's ports (I4 slice 21): each
//! pass drives om over the test host's sockets, with tehas's fake site
//! served behind them, one `World` per repository, so what om reads and
//! writes is the ports' own values, reached as a host reaches them.

use std::sync::Arc;

use industry::om::{self, Entry, OnPorts, Report, State};
use port_site::testing::Hosts;
use sha2::{Digest, Sha256};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketSpec, TicketsOp, World, Wrote};
use tehas_ports::{Body, Mark, MarkName, MarkSpec, NewTicket, Site, TicketKey, Write};

const FP: &str = "55e9e1dd33558317";
const REPO: &str = "o/shop";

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
    let hosts = Hosts::of(&[(REPO, site)]);
    let served = hosts.sites().site(REPO).expect("the row is there");
    let tracker = OnPorts::new(served);
    let mut save = |_: &State| Ok(());
    om::intake(entries, REPO, state, &tracker, "now", &mut save).await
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
    let (_, out) = om::text(&d, REPO).unwrap();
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

/// A marker left in the text after the neutral pass, in a fence it keeps,
/// is refused before anything is sent: the adapter writes markers alone.
#[test]
fn a_text_that_still_holds_a_marker_is_refused() {
    let d = om::Draft {
        kind: om::Kind::File,
        fingerprint: FP.into(),
        priority: "p3".into(),
        title: "shop: a title".into(),
        body: "```\n<!-- tehas:stopped -->\n```\n".into(),
    };
    assert!(om::text(&d, REPO).is_err());
}

/// A plain comment kept in a fence is text of the report, not a marker:
/// the draft is filed.
#[test]
fn a_fenced_plain_comment_is_filed() {
    assert!(
        om::text(
            &draft_with(
                "shop: a title",
                "```\n<!-- a plain note from the log -->\n```\n"
            ),
            REPO
        )
        .is_ok()
    );
}

/// A marker of industry's, kept in a fence as written, is refused too.
#[test]
fn a_fenced_industry_marker_is_refused() {
    assert!(
        om::text(
            &draft_with("shop: a title", "```\n<!-- industry:planning -->\n```\n"),
            REPO
        )
        .is_err()
    );
}

/// White space between the opener and the word keeps a marker a marker.
#[test]
fn a_marker_with_white_space_after_the_opener_is_refused() {
    assert!(
        om::text(
            &draft_with("shop: a title", "```\n<!--   tehas:blocked by=7 -->\n```\n"),
            REPO
        )
        .is_err()
    );
}

/// Capitals hide nothing: the words of either case and a colon are a
/// marker.
#[test]
fn a_marker_in_capitals_is_refused() {
    assert!(
        om::text(
            &draft_with("shop: a title", "```\n<!-- TEHAS:ready -->\n```\n"),
            REPO
        )
        .is_err()
    );
    assert!(
        om::text(
            &draft_with("shop: a title", "```\n<!-- Industry:running -->\n```\n"),
            REPO
        )
        .is_err()
    );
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
            let why = om::text(&d, REPO).expect_err(&format!("{:?}", s.shape));
            assert!(why.contains(&format!("{:?}", s.shape)), "{why}");
            assert!(!why.contains(&s.value), "{why}");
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
                let why = om::text(&d, REPO).expect_err(&format!("{:?} {hidden:?}", s.shape));
                assert!(!why.contains(&s.value), "{why}");
            }
        }
    }
}

#[test]
fn a_draft_of_plain_lines_is_filed_as_it_was() {
    let plain = redact::plain_lines().join("\n");
    let (title, body) = om::text(&draft_with("shop: a title", &plain), REPO).unwrap();
    assert_eq!(title, "shop: a title");
    // The neutral pass quotes a mention as ever; every other line stands.
    for line in redact::plain_lines().iter().filter(|l| !l.contains('@')) {
        assert!(body.contains(line.as_str()), "{line}: {body}");
    }
    for line in redact::plain_lines() {
        om::text(&draft_with(&line, "b"), REPO).unwrap();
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
        assert!(!r.problems[0].contains(&s.value), "{:?}", r.problems);
        assert!(writes(&w).is_empty(), "{:?}", s.shape);
        let r = pass(&[e], &mut st, site(&w)).await;
        assert!(r.problems.is_empty(), "{:?}", r.problems);
    }
}

/// A refused draft is said once: that version of the file is recorded, so
/// a later pass neither files it nor says it again.
#[tokio::test(flavor = "current_thread")]
async fn a_refused_draft_is_said_once() {
    let text = serde_json::json!({"om": 1, "draft": {
        "action": "file", "fingerprint": FP, "priority": "p3",
        "title": "shop: a title", "body": "```\n<!-- tehas:stopped -->\n```\n",
    }})
    .to_string();
    let e = entry("a.json", text);
    let w = shop();
    let mut st = State::default();
    let r = pass(std::slice::from_ref(&e), &mut st, site(&w)).await;
    assert_eq!(r.problems.len(), 1);
    let r = pass(&[e], &mut st, site(&w)).await;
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
    let tracker = OnPorts::new(hosts.sites().site(REPO).expect("the row is there"));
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
        "now",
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
    let tracker = OnPorts::new(hosts.sites().site(REPO).expect("the row is there"));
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
        "now",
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
