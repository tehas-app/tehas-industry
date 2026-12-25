//! A filing sent again finds the tickets it made. It finishes what a cut one
//! left undone, and what stands by now stays as it is.

use super::*;

/// An idea of draft `z1`, into `epic` where there is one, split into `subs`.
fn idea(epic: Option<u64>, subs: usize) -> Value {
    let subs: Vec<_> = (0..subs)
        .map(|i| json!({"title": format!("Part {i}"), "body": "B"}))
        .collect();
    json!({"draft": "z1", "kind": "idea", "title": "T", "body": "B", "epic": epic, "subs": subs})
}

/// The answer to `filing`, and the parts and releases it wrote.
async fn press(r: &Rig, session: &str, filing: &Value) -> (u16, Value, Vec<Write>) {
    let before = r.tracker.world.wrote().len();
    let filing = Some(filing.clone());
    let (status, body) = r.obeya(session, "POST", "file", filing).await;
    let wrote = r.tracker.world.wrote().split_off(before);
    let wrote = wrote.into_iter().map(|w| w.what);
    (status, body, wrote.collect())
}

fn number(n: u64) -> TicketKey {
    TicketKey::Number(n.try_into().unwrap())
}

fn hung(parent: u64, child: u64) -> Write {
    Write::AddPart {
        parent: number(parent),
        child: number(child),
    }
}

fn put_in(n: u64, milestone: u64) -> Write {
    Write::SetTarget {
        ticket: number(n),
        target: Some(tehas_ports::TargetId::new(milestone.to_string())),
    }
}

/// Somebody puts `n` in a release at the code host.
fn moved(r: &Rig, n: u64, milestone: u64) {
    let to = milestone.to_string();
    r.tracker.world.clone().ticket(n, |t| t.target(&to));
}

/// The draft made `n` before, for `jules`.
fn made(r: &Rig, draft: &str, n: u64) {
    let url = format!("https://github.example/{REPO}/issues/{n}");
    let row = workshop_sync::Filed::Issue { number: n, url };
    r.store.set_filed(FACTORY, "jules", draft, &row).unwrap();
}

fn stays(n: u64, title: &str) -> Value {
    json!(format!(
        "#{n} was filed before and is in {title} now. Its release and its epic stay as they are."
    ))
}

/// Three presses of one draft: the first files, and no later one moves the
/// ticket, whatever epic it names.
#[tokio::test]
async fn a_filing_sent_again_leaves_its_ticket_in_its_release() {
    let r = rig().await;
    r.tracker.writer("teammate");
    let session = r.signed_in("teammate", TOKEN).await;
    let (status, body, wrote) = press(&r, &session, &idea(None, 0)).await;
    assert_eq!((status, wrote), (200, vec![put_in(42, 4)]), "{body}");
    let (status, body, wrote) = press(&r, &session, &idea(Some(405), 0)).await;
    assert_eq!(wrote, []);
    let says = stays(42, &shown(4, 12).title);
    assert_eq!((status, &body["title"]), (409, &says), "{body}");
    let (status, body, wrote) = press(&r, &session, &idea(None, 0)).await;
    assert_eq!(wrote, []);
    assert_eq!((status, &body["number"]), (200, &json!(42)), "{body}");
    assert_eq!(body["release"]["slot"], "backlog");
}

/// The workshop's own last read need not know the ticket: what the code host
/// says now counts, also for a ticket only just found.
#[tokio::test]
async fn a_move_made_after_the_filing_stays() {
    for lost in [false, true] {
        let r = rig_filing_now().await;
        let session = r.session().await;
        if lost {
            let unread = Outcome::Unread(Unread::Malformed);
            *r.tracker.shaped.state.lose_file.lock().unwrap() = Some(unread);
        }
        let first = press(&r, &session, &idea(None, 0)).await.0;
        assert_eq!(first, if lost { 502 } else { 200 });
        moved(&r, 52, 2);
        for epic in [None, Some(405)] {
            let (status, body, wrote) = press(&r, &session, &idea(epic, 0)).await;
            assert_eq!(wrote, [], "{lost} {epic:?}");
            let says = stays(52, &shown(2, 10).title);
            assert_eq!((status, &body["title"]), (409, &says), "{lost}: {body}");
        }
    }
}

/// A part in its epic's release is done: nothing is written again. One that
/// is in the release and no longer under the epic is not hung there again.
#[tokio::test]
async fn a_part_is_hung_under_its_epic_once() {
    let r = rig().await;
    let session = r.session().await;
    let filing = idea(Some(405), 2);
    let (status, first, wrote) = press(&r, &session, &filing).await;
    let all = [hung(405, 42), hung(405, 43), put_in(42, 3), put_in(43, 3)];
    assert_eq!((status, &wrote[..]), (200, &all[..]), "{first}");
    let (status, again, wrote) = press(&r, &session, &filing).await;
    assert_eq!((status, again, wrote), (200, first, vec![]));

    let r = rig().await;
    let session = r.session().await;
    made(&r, "obeya-p-z1", 42);
    moved(&r, 42, 3);
    let (status, body, wrote) = press(&r, &session, &idea(Some(405), 0)).await;
    assert_eq!(wrote, []);
    let says = stays(42, &shown(3, 11).title);
    assert_eq!((status, &body["title"]), (409, &says), "{body}");
}

/// What a cut filing left undone is done by the next press: a ticket in no
/// release is hung and put in its own.
#[tokio::test]
async fn a_filing_cut_half_way_is_finished() {
    // Cut before the part was hung, and before it had its release.
    for is_part in [false, true] {
        let r = rig().await;
        let session = r.session().await;
        made(&r, "obeya-p-z1", 42);
        if is_part {
            r.tracker.world.clone().ticket(405, |t| t.part(number(42)));
        }
        let (status, body, wrote) = press(&r, &session, &idea(Some(405), 0)).await;
        assert_eq!(status, 200, "{is_part}: {body}");
        assert_eq!(body["release"]["slot"], "next");
        assert_eq!(wrote.last(), Some(&put_in(42, 3)), "{is_part}");
        assert_eq!(r.milestone_writes(), [(42, 3)]);
        if !is_part {
            assert_eq!(wrote, [hung(405, 42), put_in(42, 3)]);
        }
    }
    // Cut between two tickets, by the code host's refusal.
    let r = rig().await;
    let session = r.session().await;
    let refuse = Arc::clone(&r.tracker.refuse);
    *r.tracker.as_written.lock().unwrap() = Some(Box::new(move || {
        *refuse.lock().unwrap() = Some(Outcome::Forbidden);
    }));
    assert_ne!(press(&r, &session, &idea(None, 1)).await.0, 200);
    *r.tracker.refuse.lock().unwrap() = None;
    let (status, body, wrote) = press(&r, &session, &idea(None, 1)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(wrote, [hung(42, 43), put_in(42, 4), put_in(43, 4)]);
}

/// One ticket that stays where it is keeps no other of the filing from its
/// place.
#[tokio::test]
async fn the_rest_of_a_filing_is_finished_beside_a_ticket_that_stays() {
    let r = rig().await;
    let session = r.session().await;
    for (draft, n) in [("obeya-s1-z1", 42), ("obeya-s2-z1", 43)] {
        made(&r, draft, n);
    }
    moved(&r, 42, 2);
    r.tracker.shaped.state.numbers.lock().unwrap().drain(..2);
    let (status, body, wrote) = press(&r, &session, &idea(Some(405), 3)).await;
    let rest = [hung(405, 43), hung(405, 44), put_in(43, 3), put_in(44, 3)];
    assert_eq!(wrote, rest);
    let says = stays(42, &shown(2, 10).title);
    assert_eq!((status, &body["title"]), (409, &says), "{body}");
}

/// Where the ticket found does not read, nothing is set, the answer says so,
/// and the person stays signed in: the next press finishes the filing.
#[tokio::test]
async fn a_ticket_found_that_does_not_read_is_left_as_it_is() {
    for silent in [
        Outcome::SignedOut,
        Outcome::Forbidden,
        Outcome::NotFound,
        Outcome::Unread(Unread::Malformed),
    ] {
        let r = rig().await;
        let session = r.session().await;
        made(&r, "obeya-p-z1", 42);
        let mut filing = idea(None, 0);
        filing["kind"] = json!("problem");
        *r.tracker.shaped.state.fail_board.lock().unwrap() = Some(silent.clone());
        let (status, body, wrote) = press(&r, &session, &filing).await;
        assert_eq!(wrote, [], "{silent:?}");
        let says = "#42 was filed before, but its release could not be read, so nothing was put \
                    in a release. Press File again.";
        assert_eq!((status, &body["title"]), (502, &json!(says)), "{silent:?}");
        let (status, body, wrote) = press(&r, &session, &filing).await;
        assert_eq!(status, 200, "{silent:?}: {body}");
        assert!(wrote.contains(&put_in(42, 4)), "{silent:?}: {wrote:?}");
    }
}
