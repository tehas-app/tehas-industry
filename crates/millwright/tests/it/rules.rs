//! The rules millwright holds, not the model: what it may decide on an issue
//! (facts) and what of the model's answer it carries out (check). Each case
//! is a rule; most come from the prototype's tests.

use std::collections::BTreeSet;

use millwright::check::{self, Decision, Precedent};
use millwright::facts::{self, Factory, Facts, Read, Skip};
use millwright::marker::Action;
use millwright::{markers, question_of, render};
use tehas_ports::{BlueprintNo, Marker, MillwrightAction, MillwrightMarker, ParkMarker, Sha256};

use super::item::{self, Comment, Event, EventKind, Issue};

const SIG_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SIG_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn factory() -> Factory {
    Factory {
        project: "acme-web".into(),
        repo: "acme/web".into(),
        bot: "acme-bot".into(),
        me: "acme-millwright".into(),
        allowed: vec!["alice".into(), "carol".into()],
        bot_id: Some(tehas_ports::AccountId::new("id-acme-bot")),
    }
}

fn t(minute: u32) -> String {
    format!("2026-10-20T10:{minute:02}:00Z")
}

fn labeled(label: &str, actor: &str, minute: u32) -> Event {
    Event {
        kind: EventKind::Labeled(label.into()),
        actor: actor.into(),
        at: t(minute),
    }
}

fn said(id: u64, author: &str, minute: u32, body: &str) -> Comment {
    Comment {
        id,
        author: author.into(),
        at: t(minute),
        edited_at: None,
        editor: None,
        body: body.into(),
    }
}

fn park(issue: u64, sig: &str, provider: bool) -> String {
    format!(
        "The cycle stopped.\n<!-- tehas:park issue={issue} step=gate kind=test provider={} sig={sig} -->",
        if provider { 1 } else { 0 }
    )
}

/// The park's typed marker: what a site's read gives the comment that
/// carries it, the words beside it being what a person sees.
fn park_marker(issue: u64, sig: &str, provider: bool) -> Marker {
    let mut p = ParkMarker::new(
        BlueprintNo::new(issue).expect("a blueprint number"),
        Sha256::new(sig).expect("a park signature"),
    );
    p.step = tehas_ports::MarkerWord::new("gate").expect("a word");
    p.kind = tehas_ports::MarkerWord::new("test").expect("a word");
    p.provider = provider;
    Marker::Park(p)
}

/// The factory's bot's park comment: its words, and its park marker as the
/// site's read gives it.
fn bot_park(id: u64, minute: u32, issue: u64, sig: &str, provider: bool) -> Comment {
    let body = park(issue, sig, provider);
    item::marked(&body, &[park_marker(issue, sig, provider)]);
    said(id, "acme-bot", minute, &body)
}

/// A millwright decision's typed marker on issue 7.
fn millwright_mark(action: MillwrightAction) -> Marker {
    Marker::Millwright(MillwrightMarker::new(
        BlueprintNo::new(7).expect("a blueprint number"),
        action,
    ))
}

/// Each label a fixture pushes, as the site that owns the words names the
/// mark the rules read (the rule of the host, #3325).
fn ready_word() -> String {
    item::word(&facts::APPROVE)
}

fn refine_word() -> String {
    item::word(&facts::ASK_REFINE)
}

fn escalated_word() -> String {
    item::word(&facts::LEFT_TO_PERSON)
}

/// Issue 7: alice approved it at :01, the cycle parked at :10.
fn parked() -> Issue {
    Issue {
        number: 7,
        open: true,
        title: "Add the export button".into(),
        body: "Add a button that exports the table as CSV.".into(),
        labels: vec![item::word(&facts::NEEDS_PERSON)],
        edited_at: None,
        events: vec![labeled(&ready_word(), "alice", 1)],
        comments: vec![bot_park(100, 10, 7, SIG_A, false)],
    }
}

fn decide(issue: &Issue) -> Facts {
    decide_with(issue, &BTreeSet::new())
}

fn decide_with(issue: &Issue, writers: &BTreeSet<String>) -> Facts {
    match facts::read(&item::item(issue, &factory()), &factory(), writers) {
        Read::Decide(f) => *f,
        Read::Skip(s) => panic!("skipped: {s:?}"),
    }
}

fn skip(issue: &Issue) -> Skip {
    match facts::read(&item::item(issue, &factory()), &factory(), &BTreeSet::new()) {
        Read::Skip(s) => s,
        Read::Decide(f) => panic!("decided: {f:?}"),
    }
}

fn mine(issue: u64, action: Action, minute: u32, id: u64, extra: &Decision) -> Comment {
    let mut d = extra.clone();
    d.issue = issue;
    d.action = action;
    let body = item::written(&d, "m", "alice");
    item::marked(&body, &markers(&d).expect("the decision's markers"));
    said(id, "acme-millwright", minute, &body)
}

fn decision(action: Action) -> Decision {
    Decision {
        issue: 7,
        action,
        why: "Because.".into(),
        note: Some("Decide the scope.".into()),
        question: "Should the export include hidden columns?".into(),
        options: vec!["Yes, all columns.".into(), "No, visible ones only.".into()],
        precedent: vec![Precedent {
            issue: 3,
            comment: None,
        }],
        demoted: None,
        asked: None,
    }
}

// --- Markers -----------------------------------------------------------------

#[test]
fn a_park_marker_is_read_only_for_its_issue_and_in_its_exact_form() {
    let p = item::park_of(&park(7, SIG_A, true), 7).unwrap();
    assert_eq!(
        (p.step.as_str(), p.kind.as_str(), p.provider),
        ("gate", "test", true)
    );
    assert_eq!(p.sig, SIG_A);
    assert_eq!(item::park_of(&park(7, SIG_A, false), 8), None);
    for bad in [
        "<!-- tehas:park issue=7 step=gate kind=test provider=2 sig=aaaa -->".to_owned(),
        format!("<!-- tehas:park issue=7 step=Gate kind=test provider=0 sig={SIG_A} -->"),
        format!("<!-- tehas:park issue=7 step=gate kind=test provider=2 sig={SIG_A} -->"),
        format!("<!-- tehas:park issue=7 step=gate kind=test provider=0 sig={SIG_A} extra -->"),
    ] {
        assert_eq!(item::park_of(&bad, 7), None, "{bad}");
    }
    // The adapter's reader takes a wrapped marker wherever it stands
    // outside a quote and code, where 1.0 took one on a line of its own.
    let inline =
        format!("text <!-- tehas:park issue=7 step=gate kind=test provider=0 sig={SIG_A} -->");
    assert!(item::park_of(&inline, 7).is_some());
    let quoted =
        format!("> <!-- tehas:park issue=7 step=gate kind=test provider=0 sig={SIG_A} -->");
    assert_eq!(item::park_of(&quoted, 7), None);
    let empty = format!("<!-- tehas:park issue=7 step= kind= provider=0 sig={SIG_A} -->");
    assert_eq!(item::park_of(&empty, 7).unwrap().step, "");
}

#[test]
fn millwright_s_marker_reads_as_its_decision_on_its_issue() {
    // As 1.0 wrote it, read by the adapter's reader of markers.
    assert_eq!(
        item::line(7, Action::Ask),
        "<!-- tehas:millwright issue=7 action=ask -->"
    );
    assert_eq!(
        item::decision_of("<!-- tehas:millwright issue=7 action=ask -->\ntext", 7),
        Some(Action::Ask)
    );
    // A marker of another issue is none of this one's.
    assert_eq!(
        item::decision_of("<!-- tehas:millwright issue=7 action=ask -->", 8),
        None
    );
    // The reader takes no line to be the decision's: one further down
    // reads too, and only millwright's own comments are read for it.
    assert_eq!(
        item::decision_of("hi\n<!-- tehas:millwright issue=7 action=retry -->", 7),
        Some(Action::Retry)
    );
    // A word not of the row does not read; another kind is not millwright's.
    assert_eq!(
        item::decision_of("<!-- tehas:millwright issue=7 action=merge -->", 7),
        None
    );
    assert_eq!(
        item::decision_of("<!-- tehas:other issue=7 action=ask -->", 7),
        None
    );
    // An older comment's `change` was a start.
    assert_eq!(
        item::decision_of("<!-- tehas:millwright issue=7 action=change -->", 7),
        Some(Action::Retry)
    );
}

#[test]
fn millwright_s_marker_from_before_the_rename_no_longer_counts() {
    assert_eq!(
        item::decision_of("<!-- tehas:fixer issue=7 action=retry -->\ntext", 7),
        None
    );
}

#[test]
fn a_comment_carries_the_marker_tehas_reads_beside_its_words() {
    for a in [Action::Retry, Action::Person, Action::Ask] {
        let d = decision(a);
        let markers = markers(&d).expect("markers");
        assert_eq!(millwright::marker::decision(&markers, 7), Some(a));
        assert_eq!(
            item::decision_of(&item::written(&d, "m", "alice"), 7),
            Some(a)
        );
        let body = render(&d, "m", "alice");
        assert!(body.contains("**Precedent:** #3"));
        assert!(!body.contains("<!--"), "the words hold no marker: {body}");
    }
}

#[test]
fn the_model_s_text_pings_nobody_and_hides_nothing() {
    let mut d = decision(Action::Person);
    d.why = "Ask @alice <!-- hidden -->".into();
    d.note = Some("Tell @bob.".into());
    let body = render(&d, "m", "alice");
    assert!(!body.contains("@alice") && !body.contains("@bob"));
    assert!(body.contains("@\u{200b}alice"));
    assert_eq!(
        body.matches("<!--").count(),
        0,
        "no marker in the words: {body}"
    );
}

/// `text` as `defuse` breaks its mentions, to compare a plain line with.
fn mentions_broken(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '@' && chars.peek().is_some_and(|n| n.is_ascii_alphanumeric()) {
            out.push('\u{200b}');
        }
    }
    out
}

/// Each of the model's texts, as a person and an ask render them: the
/// reason, the note, the question and an answer.
fn rendered_with(text: &str) -> Vec<String> {
    let mut person = decision(Action::Person);
    person.why = text.into();
    person.note = Some(text.into());
    let mut ask = decision(Action::Ask);
    ask.question = text.into();
    ask.options = vec![text.into(), "No.".into()];
    [person, ask]
        .iter()
        .map(|d| render(d, "m", "alice"))
        .collect()
}

/// The model reads logs, and the issue may be public: every shape of
/// secret in its text is hidden wherever the comment quotes it (IND-G10
/// N7.2 X9).
#[test]
fn the_model_s_text_holds_no_secret() {
    for s in redact::secret_samples() {
        for body in rendered_with(&s.text) {
            assert!(!body.contains(&s.value), "{:?}: {body}", s.shape);
            assert!(body.contains(redact::HIDDEN), "{:?}: {body}", s.shape);
        }
    }
}

#[test]
fn the_model_s_plain_text_stays_as_it_was() {
    for line in redact::plain_lines() {
        for body in rendered_with(&line) {
            assert!(body.contains(&mentions_broken(&line)), "{line}: {body}");
            assert!(!body.contains(redact::HIDDEN), "{line}: {body}");
        }
    }
}

#[test]
fn a_question_is_read_back_from_the_comment() {
    let body = render(&decision(Action::Ask), "m", "alice");
    assert_eq!(
        question_of(&body).as_deref(),
        Some("Should the export include hidden columns?")
    );
    assert!(body.contains("- Yes, all columns.\n- No, visible ones only."));
}

#[test]
fn a_precedent_with_a_comment_shows_as_its_issue_alone() {
    let mut d = decision(Action::Retry);
    d.precedent = vec![
        Precedent {
            issue: 3,
            comment: Some("55".into()),
        },
        Precedent {
            issue: 4,
            comment: None,
        },
    ];
    let body = render(&d, "m", "alice");
    assert!(body.contains("**Precedent:** #3, #4\n"));
    assert!(!body.contains("issuecomment"));
    assert!(!body.contains("https://"));
}

// --- Facts -------------------------------------------------------------------

#[test]
fn a_fresh_park_may_be_retried_left_or_asked_about() {
    let f = decide(&parked());
    assert_eq!(f.actions, [Action::Retry, Action::Person, Action::Ask]);
    assert_eq!((f.starts, f.max, f.outage), (0, 2, false));
    assert_eq!(f.parks.len(), 1);
    assert_eq!(f.since, t(10));
    assert_eq!(f.script_question, None);
}

#[test]
fn issues_not_parked_or_busy_are_not_millwright_s() {
    // Number 1 is the old control issue's: it is millwright's like any parked issue.
    let mut i = parked();
    i.number = 1;
    i.comments = vec![bot_park(100, 10, 1, SIG_A, false)];
    let f = decide(&i);
    assert_eq!(f.actions, [Action::Retry, Action::Person, Action::Ask]);
    let mut i = parked();
    i.labels.clear();
    assert_eq!(skip(&i), Skip::NotParked);
    let mut i = parked();
    i.open = false;
    assert_eq!(skip(&i), Skip::NotParked);
    // Each busy mark, pushed on as the label the site names it with: the
    // word to mark map is the site's, as the host builds it at the open.
    for busy in facts::BUSY.iter() {
        let mut i = parked();
        i.labels.push(item::word(busy));
        assert_eq!(skip(&i), Skip::Busy(busy.clone()));
    }
}

#[test]
fn an_issue_no_allowed_person_approved_is_not_millwright_s() {
    let mut i = parked();
    i.events = vec![labeled(&ready_word(), "mallory", 1)];
    assert_eq!(skip(&i), Skip::NotApproved);
    i.events = vec![labeled(&ready_word(), "acme-millwright", 1)];
    assert_eq!(skip(&i), Skip::NotApproved);
    i.events.clear();
    assert_eq!(skip(&i), Skip::NotApproved);
}

#[test]
fn a_body_edited_since_the_approval_breaks_the_grant() {
    let mut i = parked();
    i.edited_at = Some(t(5));
    assert_eq!(skip(&i), Skip::Changed);
    i.edited_at = Some(t(0));
    decide(&i);
}

/// Issue 7 as alice asked for a refine of it at :01, and the session parked.
fn refined() -> Issue {
    let mut i = parked();
    i.events = vec![labeled(&refine_word(), "alice", 1)];
    i
}

#[test]
fn a_person_s_refine_approves_the_issue_for_a_note_or_a_question() {
    let f = decide(&refined());
    assert_eq!(f.approval, facts::REFINE);
    assert_eq!(f.actions, [Action::Person, Action::Ask]);
    assert_eq!(f.since, t(10));
    assert_eq!(decide(&parked()).approval, facts::READY);
}

#[test]
fn a_refine_from_outside_the_allowed_list_approves_nothing() {
    let mut i = refined();
    i.events = vec![labeled(&refine_word(), "mallory", 1)];
    assert_eq!(skip(&i), Skip::NotApproved);
    i.events = vec![labeled(&refine_word(), "acme-millwright", 1)];
    assert_eq!(skip(&i), Skip::NotApproved);
}

#[test]
fn a_body_edited_since_the_refine_breaks_the_grant() {
    let mut i = refined();
    i.edited_at = Some(t(5));
    assert_eq!(skip(&i), Skip::Changed);
    i.edited_at = Some(t(0));
    decide(&i);
}

#[test]
fn a_pending_refine_is_busy() {
    let mut i = refined();
    i.labels.push(refine_word());
    assert_eq!(skip(&i), Skip::Busy(facts::ASK_REFINE));
}

#[test]
fn the_newest_approval_decides_between_ready_and_refine() {
    let mut i = parked();
    i.events.push(labeled(&ready_word(), "acme-millwright", 12));
    i.events.push(labeled(&refine_word(), "alice", 20));
    let f = decide(&i);
    assert_eq!((f.approval.as_str(), f.starts), (facts::REFINE, 0));
    i.events.push(labeled(&ready_word(), "alice", 40));
    let f = decide(&i);
    assert_eq!(f.approval, facts::READY);
    assert!(f.actions.contains(&Action::Retry));
}

#[test]
fn a_refine_stop_with_no_park_marker_asks_for_a_person_s_refine() {
    let mut i = refined();
    i.comments.clear();
    let f = decide(&i);
    assert_eq!(
        f.script_question.as_deref(),
        Some(facts::NO_PARK_REFINE_QUESTION)
    );
    let d = check::script_ask(&f).unwrap();
    assert_eq!(d.options, facts::NO_PARK_REFINE_OPTIONS);
}

#[test]
fn a_retry_on_a_refine_goes_to_a_person_with_the_reason() {
    let f = decide(&refined());
    let d = checked(
        r#"{"decisions": [{"issue": 7, "action": "retry", "why": "x", "precedent": [{"issue": 3}]}]}"#,
        &f,
    );
    assert_eq!(d[0].action, Action::Person);
    assert!(d[0].demoted.as_deref().unwrap().contains("tehas:refine"));
}

#[test]
fn a_rename_counts_only_from_outside_the_allowed_list() {
    let mut i = parked();
    i.events.push(Event {
        kind: EventKind::Renamed,
        actor: "alice".into(),
        at: t(5),
    });
    decide(&i);
    i.events.push(Event {
        kind: EventKind::Renamed,
        actor: "mallory".into(),
        at: t(6),
    });
    assert_eq!(skip(&i), Skip::Changed);
}

#[test]
fn after_one_start_a_plain_retry_is_no_longer_allowed() {
    let mut i = parked();
    i.events.push(labeled(&ready_word(), "acme-millwright", 12));
    i.comments
        .push(mine(7, Action::Retry, 12, 101, &decision(Action::Retry)));
    i.comments.push(bot_park(102, 30, 7, SIG_B, false));
    let f = decide(&i);
    assert_eq!(f.starts, 1);
    assert_eq!(f.actions, [Action::Person, Action::Ask]);
}

#[test]
fn at_the_limit_only_a_person_decides() {
    let mut i = parked();
    i.events.push(labeled(&ready_word(), "acme-millwright", 12));
    i.events.push(labeled(&ready_word(), "acme-millwright", 32));
    i.comments.push(bot_park(102, 30, 7, SIG_B, false));
    i.comments.push(bot_park(103, 50, 7, SIG_A, false));
    let f = decide(&i);
    assert_eq!(f.actions, [Action::Person]);
    assert!(f.only_person.unwrap().contains("the limit"));
}

#[test]
fn a_person_s_new_approval_counts_the_starts_from_none() {
    let mut i = parked();
    i.events.push(labeled(&ready_word(), "acme-millwright", 12));
    i.events.push(labeled(&ready_word(), "acme-millwright", 32));
    i.events.push(labeled(&ready_word(), "alice", 40));
    i.comments.push(bot_park(103, 50, 7, SIG_A, false));
    assert_eq!(decide(&i).starts, 0);
}

#[test]
fn two_parks_the_same_way_in_a_row_are_a_person_s() {
    let mut i = parked();
    i.events.push(labeled(&ready_word(), "alice", 15));
    i.comments.push(bot_park(102, 30, 7, SIG_A, false));
    let f = decide(&i);
    assert_eq!(f.actions, [Action::Person]);
    assert_eq!(
        f.only_person.as_deref(),
        Some("its last two cycles parked the same way")
    );
}

#[test]
fn a_provider_outage_is_never_the_same_way() {
    let mut i = parked();
    i.comments = vec![
        bot_park(100, 10, 7, SIG_A, true),
        bot_park(102, 30, 7, SIG_A, true),
    ];
    let f = decide(&i);
    assert!(f.outage);
    assert!(f.actions.contains(&Action::Retry));
}

#[test]
fn only_the_bot_s_park_markers_count() {
    let mut i = parked();
    let body = park(7, SIG_A, false);
    item::marked(&body, &[park_marker(7, SIG_A, false)]);
    i.comments = vec![said(100, "mallory", 10, &body)];
    let f = decide(&i);
    assert!(f.parks.is_empty());
    assert_eq!(f.script_question.as_deref(), Some(facts::NO_PARK_QUESTION));
}

/// The start is the approving person's act: the facts name who applied
/// the `tehas:ready` it rests on, and a label from outside the allowed list
/// since does not take that over.
#[test]
fn the_facts_name_the_person_whose_approval_a_start_carries_out() {
    let mut i = parked();
    assert_eq!(decide(&i).approved_by, "alice");
    i.events.push(labeled(&ready_word(), "dave", 5));
    assert_eq!(decide(&i).approved_by, "alice");
    i.events.push(labeled(&ready_word(), "carol", 6));
    assert_eq!(decide(&i).approved_by, "carol");
}

/// A host start leaves no label event, so millwright's decisions to start
/// are its starts: the limit holds with no `tehas:ready` of the app's.
#[test]
fn a_host_start_counts_by_millwright_s_decision() {
    let mut i = parked();
    i.comments
        .push(mine(7, Action::Retry, 12, 101, &decision(Action::Retry)));
    i.comments.push(bot_park(102, 30, 7, SIG_B, false));
    let f = decide(&i);
    assert_eq!(f.starts, 1);
    assert_eq!(f.actions, [Action::Person, Action::Ask]);

    i.comments
        .push(mine(7, Action::Retry, 32, 103, &decision(Action::Retry)));
    i.comments.push(bot_park(104, 50, 7, SIG_A, false));
    let f = decide(&i);
    assert_eq!(f.starts, 2);
    assert_eq!(f.actions, [Action::Person]);
    assert!(f.only_person.unwrap().contains("the limit"));
}

/// A decision and its label are one start, not two; and a person's new
/// approval counts the decisions before it out too.
#[test]
fn a_decision_and_its_label_are_one_start() {
    let mut i = parked();
    i.events.push(labeled(&ready_word(), "acme-millwright", 12));
    i.comments
        .push(mine(7, Action::Retry, 12, 101, &decision(Action::Retry)));
    i.comments.push(bot_park(102, 30, 7, SIG_B, false));
    assert_eq!(decide(&i).starts, 1);
    assert_eq!(decide(&i).starts, 1);

    i.events.push(labeled(&ready_word(), "alice", 40));
    i.comments.push(bot_park(103, 50, 7, SIG_A, false));
    assert_eq!(decide(&i).starts, 0);
}

/// The comment says the start is the factory's `tehas start`, for the
/// person whose approval it carries out, and names no label or grant.
#[test]
fn the_comment_names_the_host_start_and_the_approving_person() {
    let d = decision(Action::Retry);
    let host = render(&d, "m", "alice");
    assert!(
        host.contains("`tehas start`, for `alice`'s approval"),
        "{host}"
    );
    assert!(!host.contains("grant"), "{host}");
    assert!(!host.contains("applies `tehas:ready`"), "{host}");
    assert_eq!(
        millwright::marker::decision(&markers(&d).unwrap(), 7),
        Some(Action::Retry)
    );
    // A login is shown as text: it pings nobody and closes no code span.
    let odd = render(&d, "m", "@al`ice");
    assert!(odd.contains("for `@\u{200b}alice`'s approval"), "{odd}");
}

#[test]
fn a_retry_since_the_park_is_decided_until_the_next_park() {
    let mut i = parked();
    i.comments
        .push(mine(7, Action::Retry, 12, 101, &decision(Action::Retry)));
    assert_eq!(skip(&i), Skip::Decided);
}

#[test]
fn an_escalated_issue_waits_until_a_person_hands_it_back() {
    let mut i = parked();
    i.labels.push(escalated_word());
    i.comments
        .push(mine(7, Action::Person, 12, 101, &decision(Action::Person)));
    assert_eq!(skip(&i), Skip::Waiting);
    i.labels.retain(|l| *l != escalated_word());
    decide(&i);
}

#[test]
fn an_answer_after_the_ask_is_read_even_with_the_escalation_label_on() {
    let mut i = parked();
    i.labels.push(escalated_word());
    i.comments
        .push(mine(7, Action::Ask, 12, 101, &decision(Action::Ask)));
    i.comments.push(said(102, "carol", 15, "Start it again."));
    let x = decide_with(&i, &BTreeSet::from(["carol".to_owned()]));
    assert_eq!(x.answer.unwrap().by, "carol");
    assert!(i.labels.iter().any(|l| *l == escalated_word()));
}

/// One rule for "the same account": an App is `<slug>[bot]` in REST and
/// `<slug>` in GraphQL, and GitHub's case is not the setting's.
#[test]
fn the_bot_and_millwright_are_known_by_either_spelling() {
    let f = Factory {
        bot: "acme-bot[bot]".into(),
        me: "Acme-Millwright".into(),
        allowed: vec!["Alice".into(), "carol".into(), "acme-bot".into()],
        ..factory()
    };
    let mut i = parked();
    i.labels.push(escalated_word());
    i.comments[0].author = "ACME-bot".into();
    i.events.push(labeled(&ready_word(), "acme-millwright", 11));
    i.comments
        .push(mine(7, Action::Ask, 12, 101, &decision(Action::Ask)));
    i.comments
        .push(said(102, "Acme-Bot", 13, "Visible ones only."));
    assert_eq!(
        facts::answer_candidates(&item::item(&i, &f), &f),
        BTreeSet::new(),
        "the bot is no candidate"
    );
    i.comments.push(said(103, "carol", 14, "All of them."));
    let both = BTreeSet::from(["carol".to_owned(), "Acme-Bot".to_owned()]);
    let Read::Decide(x) = facts::read(&item::item(&i, &f), &f, &both) else {
        panic!("decided")
    };
    assert_eq!(x.parks.len(), 1, "the park is the bot's");
    assert_eq!(x.asked.len(), 1, "the question is millwright's");
    assert_eq!(x.starts, 1, "the label is millwright's");
    assert_eq!(x.answer.unwrap().by, "carol");
    assert_eq!(
        x.approval,
        facts::READY,
        "Alice's approval counts as alice's"
    );
}

#[test]
fn an_issue_a_person_escalated_is_not_read() {
    let mut i = parked();
    i.labels.push(escalated_word());
    assert_eq!(skip(&i), Skip::Waiting);
}

#[test]
fn the_label_from_before_the_rename_no_longer_escalates() {
    let mut i = parked();
    i.labels.push("tehas:fixer-escalated".into());
    decide(&i);
}

#[test]
fn a_question_waits_for_an_answer_from_a_writer() {
    let mut i = parked();
    i.labels.push(escalated_word());
    i.comments
        .push(mine(7, Action::Ask, 12, 101, &decision(Action::Ask)));
    assert_eq!(skip(&i), Skip::Waiting);

    // The bot and outsiders do not answer, nor does a writer who is not an
    // allowed labeller, whatever the caller says of them.
    i.comments
        .push(said(102, "acme-bot", 13, "Visible ones only."));
    i.comments.push(said(103, "mallory", 14, "All of them."));
    let candidates = facts::answer_candidates(&item::item(&i, &factory()), &factory());
    assert!(candidates.is_empty(), "{candidates:?}");
    assert_eq!(skip(&i), Skip::Waiting);
    let mallory = BTreeSet::from(["mallory".to_owned()]);
    let Read::Skip(s) = facts::read(&item::item(&i, &factory()), &factory(), &mallory) else {
        panic!("mallory answered")
    };
    assert_eq!(s, Skip::Waiting);

    i.comments
        .push(said(104, "carol", 15, "Visible ones only."));
    let writers = BTreeSet::from(["carol".to_owned()]);
    let f = decide_with(&i, &writers);
    let a = f.answer.unwrap();
    assert_eq!(
        (a.by.as_str(), a.comment, a.text.as_str()),
        ("carol", "104".to_owned(), "Visible ones only.")
    );
    assert_eq!(a.question, "Should the export include hidden columns?");
    assert!(
        !f.actions.contains(&Action::Ask),
        "answered, so no second question"
    );
    assert_eq!(f.asked, ["Should the export include hidden columns?"]);
}

/// Millwright no longer decides `change`, but an older comment's `change`
/// was a start, and it still counts as one: fewer starts would let more
/// through.
#[test]
fn an_older_change_still_counts_as_a_start() {
    let mut i = parked();
    let body = "Work differently.";
    item::marked(body, &[millwright_mark(MillwrightAction::Change)]);
    i.comments.push(said(101, "acme-millwright", 12, body));
    assert_eq!(skip(&i), Skip::Decided);
    i.comments.push(bot_park(102, 30, 7, SIG_B, false));
    let f = decide(&i);
    assert_eq!(f.starts, 1);
    assert_eq!(f.actions, [Action::Person, Action::Ask]);
    // The marker the site's read gives reads as the start it was: `change`
    // was a start, and fewer starts would let more through.
    assert_eq!(
        millwright::marker::decision(&item::given(body), 7),
        Some(Action::Retry)
    );
}

/// Neither question the script asks promises that millwright applies
/// `tehas:ready`: a start is `tehas start`, and a refine is a person's.
#[test]
fn the_script_s_options_never_promise_a_label_from_millwright() {
    for o in facts::NO_PARK_OPTIONS
        .iter()
        .chain(&facts::NO_PARK_REFINE_OPTIONS)
    {
        assert!(!o.contains(facts::READY), "{o}");
        assert!(!o.contains("millwright applies"), "{o}");
    }
    assert!(facts::NO_PARK_OPTIONS[0].contains("`tehas start`"));
    assert!(!facts::NO_PARK_REFINE_QUESTION.contains("grant"));
}

/// The script's question is known by the asked line its comment carries,
/// not by its words, so a reword asks no live issue again. A comment from
/// before the line is still known by the words it was asked in.
#[test]
fn the_script_s_question_is_known_by_its_asked_line() {
    let mut i = parked();
    i.comments.clear();
    let d = check::script_ask(&decide(&i)).unwrap();
    assert_eq!(d.asked, Some(facts::NO_PARK_KEY));
    let ms = markers(&d).expect("markers");
    assert_eq!(
        millwright::marker::asked(&ms).as_deref(),
        Some(facts::NO_PARK_KEY)
    );
    // Written as 1.0 wrote it, on the comment's last line; the mark the
    // site's read gives the comment is what knows the question as asked.
    let body = item::written(&d, "m", "alice");
    assert!(
        body.ends_with("\n<!-- tehas:millwright asked=no-park -->"),
        "{body}"
    );
    item::marked(&body, &ms);
    assert_eq!(
        millwright::marker::asked(&item::given(&body)).as_deref(),
        Some(facts::NO_PARK_KEY)
    );

    // Other words, the same mark: asked already.
    let reworded = body.replace("Should it start the issue again", "Should it go again");
    item::marked(&reworded, &ms);
    i.comments.push(said(101, "acme-millwright", 12, &reworded));
    assert_eq!(decide(&i).script_question, None);

    // The refine question in its words of before, with no asked mark:
    // asked too, by the words it was asked in.
    let mut r = refined();
    r.comments.clear();
    let old = "A person's `tehas:refine` asked for a refining session on this issue, and the factory's last comment carries no park marker, so millwright cannot tell how the session stopped. Millwright's grant starts no planning session. Should a person apply `tehas:refine` again as it is, or change the request first?";
    let mut before = check::script_ask(&decide(&r)).unwrap();
    before.question = old.into();
    before.asked = None;
    let before_body = item::written(&before, "m", "alice");
    item::marked(&before_body, &markers(&before).expect("markers"));
    r.comments
        .push(said(101, "acme-millwright", 12, &before_body));
    assert_eq!(decide(&r).script_question, None);

    // A model's own question carries no asked mark, and is not the script's.
    let mut j = parked();
    j.comments.clear();
    j.comments
        .push(mine(7, Action::Ask, 12, 101, &decision(Action::Ask)));
    assert!(millwright::marker::asked(&item::given(&j.comments[0].body)).is_none());
    assert!(decide(&j).script_question.is_some());
}

#[test]
fn a_missing_park_marker_is_asked_about_once() {
    let mut i = parked();
    i.comments.clear();
    let f = decide(&i);
    assert_eq!(f.since, t(1));
    let d = check::script_ask(&f).unwrap();
    assert_eq!(d.action, Action::Ask);

    // Asked, then handed back by a person: not asked again.
    i.comments.push(mine(7, Action::Ask, 12, 101, &d));
    assert_eq!(decide(&i).script_question, None);
}

// --- Check -------------------------------------------------------------------

fn found(p: &Precedent) -> bool {
    p.issue == 3 || (p.issue == 4 && p.comment.as_deref() == Some("40"))
}

fn checked(answer: &str, f: &Facts) -> Vec<Decision> {
    check::check(answer, std::slice::from_ref(f), found)
        .unwrap()
        .apply
}

#[test]
fn an_answer_of_the_wrong_shape_is_refused() {
    let f = decide(&parked());
    assert!(check::check("[]", std::slice::from_ref(&f), found).is_err());
    assert!(check::check("{\"decided\": []}", &[f], found).is_err());
}

#[test]
fn a_retry_with_precedent_is_carried_out() {
    let f = decide(&parked());
    let d = checked(
        r#"{"decisions": [{"issue": 7, "action": "retry", "why": "Flaky gate.", "precedent": [{"issue": 3}]}]}"#,
        &f,
    );
    assert_eq!(d.len(), 1);
    assert_eq!(
        (d[0].action, d[0].demoted.as_deref()),
        (Action::Retry, None)
    );
}

#[test]
fn a_decision_without_precedent_the_index_holds_goes_to_a_person() {
    let f = decide(&parked());
    let d = checked(
        r#"{"decisions": [{"issue": 7, "action": "retry", "why": "Looks transient.", "precedent": [{"issue": 99}, {"issue": 4, "comment": 41}]}]}"#,
        &f,
    );
    assert_eq!(d[0].action, Action::Person);
    assert_eq!(
        d[0].demoted.as_deref(),
        Some("it named no past ticket the factory could find")
    );
    assert!(
        d[0].note
            .as_deref()
            .unwrap()
            .contains("Its reason: Looks transient.")
    );
    assert!(d[0].precedent.is_empty());
}

#[test]
fn an_issue_is_not_its_own_precedent() {
    let f = decide(&parked());
    let d = checked(
        r#"{"decisions": [{"issue": 7, "action": "retry", "why": "x", "precedent": [{"issue": 7}]}]}"#,
        &f,
    );
    assert_eq!(d[0].action, Action::Person);
}

#[test]
fn a_retry_after_an_outage_needs_no_precedent() {
    let mut i = parked();
    i.comments = vec![bot_park(100, 10, 7, SIG_A, true)];
    let f = decide(&i);
    let d = checked(
        r#"{"decisions": [{"issue": 7, "action": "retry", "why": "Outage."}]}"#,
        &f,
    );
    assert_eq!(d[0].action, Action::Retry);
}

#[test]
fn a_choice_outside_the_allowed_actions_goes_to_a_person_with_the_reason() {
    let mut i = parked();
    i.events.push(labeled(&ready_word(), "acme-millwright", 12));
    i.comments.push(bot_park(102, 30, 7, SIG_B, false));
    let f = decide(&i);
    let d = checked(
        r#"{"decisions": [{"issue": 7, "action": "retry", "why": "x", "precedent": [{"issue": 3}]}]}"#,
        &f,
    );
    assert_eq!(d[0].action, Action::Person);
    assert!(
        d[0].demoted
            .as_deref()
            .unwrap()
            .contains("a second is a person's to start")
    );
}

#[test]
fn a_question_is_carried_out_once() {
    let f = decide(&parked());
    let ask = r#"{"decisions": [{"issue": 7, "action": "ask", "why": "Two readings.", "question": "Should the export include hidden columns?", "options": ["Yes.", "No."]}]}"#;
    let d = checked(ask, &f);
    assert_eq!((d[0].action, d[0].options.len()), (Action::Ask, 2));

    let mut i = parked();
    i.comments
        .push(mine(7, Action::Ask, 12, 101, &decision(Action::Ask)));
    let f = decide(&i);
    let d = checked(ask, &f);
    assert_eq!(d[0].demoted.as_deref(), Some("it asked this before"));
}

/// The comment shows a question masked, and the question read back from it
/// is masked too, so one that holds a secret is still known as asked.
#[test]
fn a_question_that_holds_a_secret_is_carried_out_once() {
    for s in redact::secret_samples() {
        let mut asked = decision(Action::Ask);
        asked.question = format!("Should the run use this: {}?", s.text);
        let mut i = parked();
        i.comments.push(mine(7, Action::Ask, 12, 101, &asked));
        let f = decide(&i);
        let ask = serde_json::json!({"decisions": [{
            "issue": 7, "action": "ask", "why": "Two readings.",
            "question": asked.question, "options": ["Yes.", "No."],
        }]})
        .to_string();
        let d = checked(&ask, &f);
        assert_eq!(
            d[0].demoted.as_deref(),
            Some("it asked this before"),
            "{:?}",
            s.shape
        );
    }
}

#[test]
fn a_question_needs_two_to_five_answers() {
    let f = decide(&parked());
    for options in [
        "[\"Only one.\"]",
        "[\"a\",\"b\",\"c\",\"d\",\"e\",\"f\"]",
        "[\"a\", \"\"]",
    ] {
        let a = format!(
            r#"{{"decisions": [{{"issue": 7, "action": "ask", "why": "x", "question": "q?", "options": {options}}}]}}"#
        );
        let plan = check::check(&a, std::slice::from_ref(&f), found).unwrap();
        assert_eq!((plan.invalid, plan.apply.len()), (1, 0), "{options}");
    }
}

#[test]
fn an_answer_is_precedent_for_its_own_issue() {
    let mut i = parked();
    i.labels.push(escalated_word());
    i.comments
        .push(mine(7, Action::Ask, 12, 101, &decision(Action::Ask)));
    i.comments
        .push(said(104, "carol", 15, "Visible ones only."));
    let f = decide_with(&i, &BTreeSet::from(["carol".to_owned()]));
    let d = checked(
        r#"{"decisions": [{"issue": 7, "action": "retry", "why": "Answered.", "precedent": [{"issue": 7, "comment": 104}]}]}"#,
        &f,
    );
    assert_eq!(
        (d[0].action, d[0].demoted.as_deref()),
        (Action::Retry, None)
    );
    let d = checked(
        r#"{"decisions": [{"issue": 7, "action": "ask", "why": "x", "question": "Another?", "options": ["a", "b"]}]}"#,
        &f,
    );
    assert_eq!(
        d[0].demoted.as_deref(),
        Some("a person answered its question already")
    );
}

#[test]
fn decisions_of_the_wrong_shape_or_for_other_issues_are_dropped_and_the_first_kept() {
    let f = decide(&parked());
    let plan = check::check(
        r#"{"decisions": [
            {"issue": 8, "action": "retry", "why": "x"},
            {"issue": 7, "action": "merge", "why": "x"},
            {"issue": 7, "action": "person", "why": ""},
            {"issue": 7, "action": "person", "why": "x", "extra": 1},
            {"issue": 7, "action": "change", "why": "x"},
            {"issue": 7, "action": "person", "why": "First."},
            {"issue": 7, "action": "person", "why": "Second."}
        ]}"#,
        &[f],
        found,
    )
    .unwrap();
    assert_eq!((plan.given, plan.invalid), (7, 5));
    assert_eq!(plan.apply.len(), 1);
    assert_eq!(plan.apply[0].why, "First.");
}

#[test]
fn a_run_carries_out_at_most_five() {
    let issues: Vec<Facts> = (10..17)
        .map(|n| {
            let mut i = parked();
            i.number = n;
            i.comments = vec![bot_park(100 + n, 10, n, SIG_A, false)];
            decide(&i)
        })
        .collect();
    let all: Vec<String> = (10..17)
        .map(|n| format!(r#"{{"issue": {n}, "action": "person", "why": "x"}}"#))
        .collect();
    let plan = check::check(
        &format!("{{\"decisions\": [{}]}}", all.join(",")),
        &issues,
        found,
    )
    .unwrap();
    assert_eq!((plan.apply.len(), plan.over), (check::APPLY_MAX, 2));
}

// --- One login: the app writes the factory's comments and millwright's -------

/// The factory and millwright are one account; comments tell them apart by
/// marker.
fn one_login() -> Factory {
    Factory {
        bot: "acme[bot]".into(),
        me: "acme[bot]".into(),
        ..factory()
    }
}

fn decide_as_one(issue: &Issue) -> Read {
    facts::read(
        &item::item(issue, &one_login()),
        &one_login(),
        &BTreeSet::new(),
    )
}

#[test]
fn is_millwrights_is_any_marker_of_millwright_s() {
    let d = item::written(&decision(Action::Retry), "m", "alice");
    assert!(item::is_millwrights(&d, 7));
    assert!(item::is_millwrights(
        &format!("note\n{}", item::line(7, Action::Ask)),
        7
    ));
    assert!(!item::is_millwrights(&park(7, SIG_A, false), 7));
    // One of millwright's that does not read is still millwright's.
    assert!(item::is_millwrights(
        "text <!-- tehas:millwright issue=7 -->",
        7
    ));
    // Its words with no wrapper are no marker of anyone's.
    assert!(!item::is_millwrights("text tehas:millwright issue=7", 7));
}

#[test]
fn one_login_split_by_marker() {
    let mut i = parked();
    let quoted = format!(
        "{}\n{}",
        item::line(7, Action::Retry),
        park(7, SIG_B, false)
    );
    item::marked(
        &quoted,
        &[
            millwright_mark(MillwrightAction::Retry),
            park_marker(7, SIG_B, false),
        ],
    );
    i.comments = vec![
        said(100, "acme[bot]", 10, &park(7, SIG_A, false)),
        // Millwright's comment quotes the park marker line; it stays millwright's.
        said(101, "acme[bot]", 11, &quoted),
    ];
    // The factory's park is the only park, and millwright's comment is its
    // own decision, so the issue is decided.
    assert!(matches!(decide_as_one(&i), Read::Skip(Skip::Decided)));
    i.comments.remove(1);
    let Read::Decide(x) = decide_as_one(&i) else {
        panic!("decided")
    };
    assert_eq!(x.parks.len(), 1);
    assert_eq!(x.parks[0].park.sig, SIG_A);
    // A marker-less comment of the app is never a decision.
    assert!(x.asked.is_empty());
}

#[test]
fn one_login_millwright_comment_is_not_a_park() {
    let mut i = parked();
    let body = format!(
        "{}\n{}",
        item::line(7, Action::Person),
        park(7, SIG_B, false)
    );
    item::marked(
        &body,
        &[
            millwright_mark(MillwrightAction::Person),
            park_marker(7, SIG_B, false),
        ],
    );
    i.comments = vec![said(101, "acme[bot]", 11, &body)];
    let Read::Decide(x) = decide_as_one(&i) else {
        panic!("decided")
    };
    assert!(x.parks.is_empty(), "{:?}", x.parks);
}

#[test]
fn others_are_others() {
    let mut i = parked();
    let quoted = format!(
        "{}\n{}",
        item::line(7, Action::Retry),
        park(7, SIG_B, false)
    );
    item::marked(
        &quoted,
        &[
            millwright_mark(MillwrightAction::Retry),
            park_marker(7, SIG_B, false),
        ],
    );
    i.comments = vec![
        said(100, "acme[bot]", 10, &park(7, SIG_A, false)),
        said(101, "mallory", 11, &quoted),
    ];
    let Read::Decide(x) = decide_as_one(&i) else {
        panic!("decided")
    };
    assert_eq!(x.parks.len(), 1);
    assert_eq!(x.parks[0].park.sig, SIG_A);
    assert!(x.asked.is_empty());
    // Nor is a stranger's answer candidate the app itself.
    let c = facts::answer_candidates(&item::item(&i, &one_login()), &one_login());
    assert!(c.is_empty());
}

#[test]
fn ready_by_the_app_counts() {
    let mut i = parked();
    i.events.push(labeled(&ready_word(), "acme[bot]", 12));
    let Read::Decide(x) = decide_as_one(&i) else {
        panic!("decided")
    };
    assert_eq!(x.starts, 1);
    // Someone else's tehas:ready after the approval is not millwright's.
    let mut j = parked();
    j.events.push(labeled(&ready_word(), "mallory", 12));
    let Read::Decide(y) = decide_as_one(&j) else {
        panic!("decided")
    };
    assert_eq!(y.starts, 0);
}

/// The factory's own App is told by its account's id, never by login: a
/// person whose login spells the bot's parks nothing, and neither does
/// millwright's App where the factory posts as an App of its own.
#[test]
fn a_park_counts_only_from_the_factory_s_bot_by_its_id() {
    let f = factory();
    // A User with the bot's login.
    let mut by_user = item::item(&parked(), &f);
    let c = &mut by_user.blueprints[0].comments.items[0];
    if let Some(a) = c.author.as_mut() {
        a.kind = tehas_ports::AccountKind::Person;
        a.id = Some(tehas_ports::AccountId::new("id-someone"));
    }
    match facts::read(&by_user, &f, &BTreeSet::new()) {
        Read::Decide(x) => assert!(x.parks.is_empty(), "{:?}", x.parks),
        Read::Skip(s) => panic!("skipped: {s:?}"),
    }
    // Ours carrying a park while the bot is another App.
    let mut by_us = item::item(&parked(), &f);
    let c = &mut by_us.blueprints[0].comments.items[0];
    if let Some(a) = c.author.as_mut() {
        a.kind = tehas_ports::AccountKind::Ours;
    }
    match facts::read(&by_us, &f, &BTreeSet::new()) {
        Read::Decide(x) => assert!(x.parks.is_empty(), "{:?}", x.parks),
        Read::Skip(s) => panic!("skipped: {s:?}"),
    }
    // The bot, by its id: its park.
    assert_eq!(decide(&parked()).parks.len(), 1);
    // With no id read, nothing is the bot's.
    let none = Factory {
        bot_id: None,
        ..factory()
    };
    match facts::read(&item::item(&parked(), &none), &none, &BTreeSet::new()) {
        Read::Decide(x) => assert!(x.parks.is_empty()),
        Read::Skip(s) => panic!("skipped: {s:?}"),
    }
}
