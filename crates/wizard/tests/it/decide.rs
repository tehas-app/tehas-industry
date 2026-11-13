use settings::WizardLimits;
use wizard::decide::{
    self, Count, DraftRow, Expiry, Kind, Refusal, Visibility, audience, drafts_order, expiry,
};

const DAY: i64 = 86_400;

#[test]
fn a_private_repo_says_everyone_with_access() {
    assert_eq!(
        audience(Visibility::Private, "acme/app"),
        "This will be visible to everyone with access to acme/app."
    );
    assert_eq!(
        audience(Visibility::Public, "acme/app"),
        "This will be public on GitHub."
    );
}

#[test]
fn a_draft_of_28_days_is_soon_with_2_days_left() {
    let now = 100 * DAY;
    assert_eq!(expiry(now - 28 * DAY, now), Expiry::Soon { days_left: 2 });
    assert_eq!(expiry(now - 26 * DAY, now), Expiry::Fresh);
    assert_eq!(
        expiry(now - 27 * DAY - 1, now),
        Expiry::Soon { days_left: 3 }
    );
}

#[test]
fn a_draft_of_31_days_is_gone() {
    let now = 100 * DAY;
    assert_eq!(expiry(now - 31 * DAY, now), Expiry::Gone);
    assert_eq!(expiry(now - 30 * DAY, now), Expiry::Gone);
    assert_eq!(
        expiry(now - 30 * DAY + 1, now),
        Expiry::Soon { days_left: 1 }
    );
}

fn row(id: i64, touched: i64) -> DraftRow {
    DraftRow {
        id,
        factory: "acme".into(),
        login: "ann".into(),
        kind: Kind::Feature,
        part: None,
        title: None,
        body: None,
        touched,
        kept: false,
        filed_number: None,
        version: 1,
        tokens: 0,
    }
}

#[test]
fn drafts_are_newest_touched_first() {
    let mut d = vec![row(1, 10), row(2, 30), row(3, 20)];
    drafts_order(&mut d);
    let ids: Vec<i64> = d.iter().map(|r| r.id).collect();
    assert_eq!(ids, [2, 3, 1]);
}

#[test]
fn each_limit_is_said_by_its_name() {
    let l = WizardLimits::default();
    let ok = Count::default();
    assert_eq!(decide::may_send(&l, &ok, 10), Ok(()));
    let rate = Count {
        person_window: l.messages_per_10_minutes,
        ..ok
    };
    assert_eq!(decide::may_send(&l, &rate, 10), Err(Refusal::Rate));
    let full = Count {
        draft_messages: l.messages_per_draft,
        ..ok
    };
    assert_eq!(decide::may_send(&l, &full, 10), Err(Refusal::DraftFull));
    let spent = Count {
        draft_tokens: l.tokens_per_draft,
        ..ok
    };
    assert_eq!(decide::may_send(&l, &spent, 10), Err(Refusal::DraftFull));
    let day = Count {
        factory_tokens: l.tokens_per_factory_per_day,
        ..ok
    };
    assert_eq!(decide::may_send(&l, &day, 10), Err(Refusal::FactoryDay));
    assert_eq!(decide::may_call(&l, &day), Err(Refusal::FactoryDay));
    assert_eq!(
        decide::may_send(&l, &ok, decide::MESSAGE_CHARS + 1),
        Err(Refusal::TooLong)
    );
    assert_eq!(decide::may_send(&l, &ok, 0), Err(Refusal::Empty));
    let filed = Count {
        person_filed: l.filed_per_person_per_day,
        ..ok
    };
    assert_eq!(decide::may_file(&l, &filed), Err(Refusal::Filed));
    assert_eq!(decide::may_file(&l, &ok), Ok(()));
    let kept = Count {
        person_drafts: l.drafts_per_person,
        ..ok
    };
    assert_eq!(decide::may_start(&l, &kept), Err(Refusal::Drafts));
    // Each refusal has its own words.
    let all = [
        Refusal::Empty,
        Refusal::TooLong,
        Refusal::Rate,
        Refusal::DraftFull,
        Refusal::FactoryDay,
        Refusal::Drafts,
        Refusal::Filed,
        Refusal::Rest,
    ];
    let texts: std::collections::BTreeSet<&str> = all.iter().map(|r| r.text()).collect();
    assert_eq!(texts.len(), all.len());
}
