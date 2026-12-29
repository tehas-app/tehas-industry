//! What Obeya presses for whom the code host refuses, on a public repository.

use super::*;

/// One good press of each kind, by its path. The last ends the ticket.
fn presses() -> [(&'static str, Value); 8] {
    [
        (
            "file",
            json!({"draft": "r1", "kind": "idea", "title": "Export", "body": "Export the list."}),
        ),
        (
            "queue",
            json!({"kind": "pin", "pin": {"issue": 432}, "at": 0}),
        ),
        ("ticket/432/comment", json!({"text": "One word."})),
        ("ticket/432/change", json!({"title": "T", "body": "B"})),
        (
            "ticket/432/text",
            json!({"append": "Totals round to whole cents."}),
        ),
        ("ticket/432/act", json!({"kind": "start"})),
        ("ticket/432/act", json!({"kind": "hold", "reason": "Wait."})),
        ("ticket/432/withdraw", json!({"reason": "filed twice"})),
    ]
}

/// Everything a press can leave behind at the code host and in the work order.
fn left(r: &Rig) -> String {
    let filed = r.tracker.shaped.state.filed.lock().unwrap().clone();
    let wrote = r.tracker.world.wrote();
    let order = r.store.order(FACTORY).unwrap();
    format!("{filed:?} {wrote:?} {order:?}")
}

/// The repository being public, whom the code host refuses presses nothing from
/// Obeya, and nothing is written. The refusal is the one reason: once the code host
/// answers of the same person, each of the same presses is done.
#[tokio::test]
async fn whom_the_code_host_refuses_presses_nothing_from_obeya_on_a_public_repository() {
    let r = rig().await;
    r.tracker.track("jules");
    let public: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new()));
    let sites = BTreeMap::from([(FACTORY.to_owned(), public)]);
    r.app.read_public_words(&sites).await;
    let read = format!("/factory/{FACTORY}/milestones.json");
    let nobody = r.doors.ask(("GET", LANDING, &read), None, &[], "").await;
    assert_eq!(nobody.status, 200, "not public");
    let session = r.session().await;
    let before = left(&r);

    r.tracker.person.facts_fail(Some(Outcome::Forbidden));
    let mut wrong = Vec::new();
    for (rest, body) in presses() {
        let (status, v) = r.obeya(&session, "POST", rest, Some(body)).await;
        let title = "GitHub does not let you read the repository";
        if (status, &v["title"]) != (403, &json!(title)) {
            wrong.push(format!("{rest}: {status} {v}"));
        }
    }
    let after = left(&r);
    assert!(wrong.is_empty(), "{}\n{after}", wrong.join("\n"));
    assert_eq!(after, before);

    r.tracker.person.facts_fail(None);
    let mut last = before;
    for (rest, body) in presses() {
        let (status, v) = r.obeya(&session, "POST", rest, Some(body)).await;
        assert_eq!(status, 200, "{rest}: {v}");
        let now = left(&r);
        assert_ne!(now, last, "{rest} did nothing");
        last = now;
    }
}
