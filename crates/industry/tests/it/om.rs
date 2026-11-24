//! `industry om intake` through the adapter's ports (I4 slice 21): each
//! pass runs on tehas's fake site, one `World` per repository, so what om
//! reads and writes is the ports' own values.

use std::sync::Arc;

use industry::om::{self, Entry, OnPorts, Report, State};
use sha2::{Digest, Sha256};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketsOp, World, Wrote};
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

async fn pass(entries: &[Entry], state: &mut State, site: Arc<dyn Site>) -> Report {
    let tracker = OnPorts::new(site);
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

/// An issue industry 1.0 filed: the adapter reads its `tehas-om` comment
/// as om's marker (slice 5b), so a pending write finds it and files
/// nothing.
#[tokio::test(flavor = "current_thread")]
async fn an_old_fingerprint_is_found_not_filed_again() {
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

/// The fingerprint's raw text, beside the marker: an issue carrying om's
/// label whose marker no longer reads is found by a search, not filed
/// again.
#[tokio::test(flavor = "current_thread")]
async fn the_fingerprints_text_finds_an_issue_whose_marker_does_not_read() {
    let w = shop().ticket(9, |t| {
        t.title("shop: TimeoutError")
            .text(&format!("Filed by tehas-om.\n\nfingerprint {FP}"))
            .mark(label("om"))
    });
    let mut st = pending();
    let r = pass(&[entry("a.json", draft("file", "p3"))], &mut st, site(&w)).await;
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(filed(&w).is_empty());
    assert_eq!(st.issues.get(FP), Some(&9));
}

/// A search hit that does not carry om's label quotes the fingerprint; it
/// is not the issue om filed.
#[tokio::test(flavor = "current_thread")]
async fn a_quote_of_the_fingerprint_elsewhere_is_not_the_filing() {
    let w = shop().ticket(9, |t| t.title("a person's note").text(FP));
    let mut st = pending();
    pass(&[entry("a.json", draft("file", "p3"))], &mut st, site(&w)).await;
    assert_eq!(filed(&w).len(), 1);
    assert_ne!(st.issues.get(FP), Some(&9));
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

/// An elevation of a filed fingerprint: its label made, a note with the
/// marker beside it, and the label put on.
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
        matches!(&wrote[..], [Write::EnsureMark(_), Write::TicketNote { ticket, markers, .. }, Write::Mark { mark, .. }]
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
    assert!(!github_client::ports::holds_marker(&out), "{out}");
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
