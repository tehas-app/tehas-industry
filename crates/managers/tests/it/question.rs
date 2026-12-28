//! What a person is asked, and who may answer.

use managers::{
    About, Action, Audience, By, Did, Holds, Manager, Matter, MatterNo, MatterState, Now, Press,
    Question, QuestionNo, Refusal, Rights, Subject, check_question, chosen, disputed, holds,
    may_answer, next,
};
use messages::{Id, Login};
use tehas_ports::At;

use crate::support::{factory, matter, no, on_ticket, person, project, record, ticket};

fn web() -> Audience {
    Audience::Factory(factory("web"))
}

fn about_matter() -> About {
    About::Matter(MatterNo::new(1).unwrap())
}

fn others() -> [About; 3] {
    let by = ticket("web", 1);
    let refused = About::Refused { by, record: no(7) };
    [About::Overdue(Id(1)), refused, About::Rounds(Id(1))]
}

/// A question of the factory `web` with three choices, the second of which
/// agrees, asked `n` seconds after the epoch.
fn question(n: u64) -> Question {
    Question {
        no: QuestionNo::new(n).unwrap(),
        about: about_matter(),
        to: web(),
        from: Some(project("web")),
        ask: "Accept the request for a port?".into(),
        choices: ["No", "Yes", "Send it back"].map(String::from).into(),
        recommend: 1,
        agrees: Some(1),
        reason: "Two tickets wait for it.".into(),
        blocks: Default::default(),
        asked: At::new(n as i64),
        shown: None,
        ended: None,
    }
}

/// [`question`] of no matter.
fn plain(about: About) -> Question {
    Question {
        about,
        agrees: None,
        ..question(1)
    }
}

/// [`question`] that `count` tickets wait for.
fn blocking(n: u64, count: u64) -> Question {
    let mut q = question(n);
    q.blocks = (1..=count).map(|t| ticket("web", t)).collect();
    q
}

/// A press on `choice` by alice, who may approve in the factory `web`.
fn pressed(q: &Question, m: Option<&Matter>, choice: usize) -> Result<Did, Refusal> {
    let now = Now::Read(on_ticket("A title", "Words."));
    let (who, rights) = (login("alice"), approves(&[("web", true)]));
    let press = Press {
        who: &who,
        rights: &rights,
        choice,
        now: &now,
    };
    chosen(q, m, &press)
}

fn number(q: Option<&Question>) -> Option<u64> {
    q.map(|q| q.no.get())
}

#[test]
fn a_question_needs_a_recommendation_and_a_reason() {
    let check = |edit: fn(&mut Question)| {
        let mut q = question(1);
        edit(&mut q);
        check_question(&q)
    };
    assert_eq!(check(|_| ()), Ok(()));
    let no = Err(Refusal::NoRecommendation);
    assert_eq!(check(|q| q.recommend = 3), no);
    assert_eq!(check(|q| q.reason = " \n".into()), Err(Refusal::Empty));
    assert_eq!(check(|q| q.ask = String::new()), Err(Refusal::Empty));
}

#[test]
fn a_question_has_2_to_4_choices() {
    for count in 0..7 {
        let mut q = plain(About::Overdue(Id(1)));
        q.choices = (0..count).map(|n| format!("choice {n}")).collect();
        q.recommend = 0;
        let want = if (2..=4).contains(&count) {
            Ok(())
        } else {
            Err(Refusal::BadChoices)
        };
        assert_eq!(check_question(&q), want, "{count}");
    }
    for bad in ["", " ", "No", " No "] {
        let mut q = question(1);
        q.choices[2] = bad.into();
        assert_eq!(check_question(&q), Err(Refusal::BadChoices), "{bad:?}");
    }
}

#[test]
fn a_matters_question_says_which_choice_agrees() {
    let bad = Err(Refusal::BadAgreement);
    for (agrees, want) in [
        (None, bad),
        (Some(0), Ok(())),
        (Some(2), Ok(())),
        (Some(3), bad),
    ] {
        let mut q = question(1);
        q.agrees = agrees;
        assert_eq!(check_question(&q), want, "{agrees:?}");
    }
    for about in others() {
        let mut q = plain(about);
        assert_eq!(check_question(&q), Ok(()));
        q.agrees = Some(1);
        assert_eq!(check_question(&q), bad);
    }
}

#[test]
fn a_shown_question_is_not_overtaken() {
    let mut shown = blocking(5, 1);
    shown.shown = Some(At::new(6));
    let mut open = [blocking(1, 1), shown, blocking(9, 7)];
    assert_eq!(number(next(&open, &web())), Some(5));
    open[1].ended = Some(At::new(10));
    assert_eq!(number(next(&open, &web())), Some(9));
    // Of two that were shown, the first one shown stays.
    open[0].shown = Some(At::new(12));
    open[2].shown = Some(At::new(11));
    assert_eq!(number(next(&open, &web())), Some(9));
}

#[test]
fn the_one_that_blocks_most_is_first() {
    let open = [blocking(1, 1), blocking(2, 3), blocking(3, 2)];
    assert_eq!(number(next(&open, &web())), Some(2));
    // Then the oldest, whatever its number.
    let mut open = [blocking(1, 2), blocking(2, 2), blocking(3, 2)];
    open[0].asked = At::new(9);
    assert_eq!(number(next(&open, &web())), Some(2));
    // Then the lowest number, wherever it stands.
    open.iter_mut().for_each(|q| q.asked = At::new(1));
    open.reverse();
    assert_eq!(number(next(&open, &web())), Some(1));
}

#[test]
fn each_audience_has_its_own_question() {
    let mut other = blocking(2, 9);
    other.to = Audience::Industry;
    other.shown = Some(At::new(2));
    let open = [question(1), other];
    assert_eq!(number(next(&open, &web())), Some(1));
    assert_eq!(number(next(&open, &Audience::Industry)), Some(2));
    let port = Audience::Factory(factory("port"));
    assert_eq!(number(next(&open, &port)), None);
    assert_eq!(Audience::of(&project("web")), web());
    assert_eq!(Audience::of(&Manager::Program), Audience::Industry);
}

fn login(text: &str) -> Login {
    Login::new(text).unwrap()
}

fn approves(factories: &[(&str, bool)]) -> Rights {
    Rights {
        approves: factories
            .iter()
            .map(|(f, yes)| (factory(f), *yes))
            .collect(),
        industry: None,
    }
}

fn of_industry(industry: Option<bool>) -> Rights {
    Rights {
        industry,
        ..Rights::default()
    }
}

#[test]
fn a_right_not_read_is_no_right() {
    let alice = login("alice");
    let factorys = question(1);
    let mut industrys = question(1);
    (industrys.to, industrys.from) = (Audience::Industry, Some(Manager::Program));
    for q in [&factorys, &industrys] {
        assert!(!may_answer(q, &alice, &Rights::default()));
    }
    assert!(!may_answer(&factorys, &alice, &approves(&[("web", false)])));
    assert!(may_answer(&factorys, &alice, &approves(&[("web", true)])));
    assert!(!may_answer(&industrys, &alice, &of_industry(Some(false))));
    assert!(may_answer(&industrys, &alice, &of_industry(Some(true))));
}

#[test]
fn one_factorys_person_does_not_answer_anothers() {
    let alice = login("alice");
    let port = approves(&[("port", true), ("web", false)]);
    assert!(!may_answer(&question(1), &alice, &port));
    // Nor does a person of the industry, or a factory's the industry's.
    assert!(!may_answer(&question(1), &alice, &of_industry(Some(true))));
    let mut q = question(1);
    (q.to, q.from) = (Audience::Industry, Some(Manager::Program));
    assert!(!may_answer(&q, &alice, &port));
}

#[test]
fn an_app_answers_nothing() {
    let app = login("alice[bot]");
    assert!(!may_answer(&question(1), &app, &approves(&[("web", true)])));
}

#[test]
fn only_the_agreeing_choice_decides() {
    let on = on_ticket("A title", "Words.");
    let m = matter(Action::AcceptRequest, on.clone());
    for agrees in 0..3 {
        let mut q = question(1);
        q.agrees = Some(agrees);
        // The recommendation says nothing of what a choice does.
        q.recommend = 0;
        for choice in 0..3 {
            let did = pressed(&q, Some(&m), choice).unwrap();
            let want = if choice == agrees {
                Did::Action(Action::AcceptRequest)
            } else {
                Did::Refuse(Action::AcceptRequest)
            };
            assert_eq!(did, want, "{agrees} {choice}");
            let r = record(7, person("alice"), did, on.clone());
            let yes = holds(&r, &[], &Now::Read(on.clone())) == Holds::Yes;
            assert_eq!(yes, choice == agrees);
        }
        assert_eq!(pressed(&q, Some(&m), 3), Err(Refusal::NoSuchChoice));
    }
}

#[test]
fn a_choice_belongs_to_its_question() {
    let m = matter(Action::AcceptRequest, on_ticket("A title", "Words."));
    let mut other = m.clone();
    other.no = MatterNo::new(2).unwrap();
    let not = Err(Refusal::NotItsMatter);
    assert_eq!(pressed(&question(1), Some(&other), 1), not);
    // Another question about the same matter.
    assert_eq!(pressed(&question(2), Some(&m), 1), not);
    assert_eq!(pressed(&question(1), None, 1), not);
    for about in others() {
        let q = plain(about);
        assert_eq!(pressed(&q, Some(&m), 1), not);
        assert_eq!(pressed(&q, None, 1), Ok(Did::Answer(1)));
        assert_eq!(pressed(&q, None, 3), Err(Refusal::NoSuchChoice));
    }
}

/// Every state, person, right, reading and choice: one alone decides.
#[test]
fn only_a_good_press_on_an_open_matter_decides() {
    let on = on_ticket("A title", "Words.");
    let states = [
        MatterState::Proposed,
        MatterState::Decided(no(7)),
        MatterState::Refused(no(7)),
        MatterState::Stale,
        MatterState::Withdrawn,
        MatterState::Undone(no(8)),
    ];
    let people = [
        ("alice", approves(&[("web", true)])),
        ("alice", approves(&[("web", false), ("port", true)])),
        ("alice", of_industry(Some(true))),
        ("alice", Rights::default()),
        ("alice[bot]", approves(&[("web", true)])),
    ];
    let nows = [
        Now::Read(on.clone()),
        Now::Read(on_ticket("A title", "Other words.")),
        Now::Gone,
        Now::NotRead,
    ];
    let mut did = Vec::new();
    for state in states {
        for ended in [None, Some(At::new(9))] {
            for (i, (who, rights)) in people.iter().enumerate() {
                for now in &nows {
                    for choice in 0..4 {
                        let mut m = matter(Action::AcceptRequest, on.clone());
                        m.state = state;
                        let mut q = question(1);
                        q.ended = ended;
                        let who = login(who);
                        let press = Press {
                            who: &who,
                            rights,
                            choice,
                            now,
                        };
                        if let Ok(d) = chosen(&q, Some(&m), &press) {
                            assert!(state == MatterState::Proposed && ended.is_none());
                            assert!(i == 0 && *now == nows[0]);
                            did.push(d);
                        }
                    }
                }
            }
        }
    }
    let no = Did::Refuse(Action::AcceptRequest);
    assert_eq!(did, [no, Did::Action(Action::AcceptRequest), no]);
}

#[test]
fn an_ended_question_takes_no_answer() {
    let rights = approves(&[("web", true)]);
    for mut q in [question(1), plain(About::Overdue(Id(1)))] {
        assert!(may_answer(&q, &login("alice"), &rights));
        q.ended = Some(At::new(9));
        assert!(!may_answer(&q, &login("alice"), &rights));
        let m = matter(Action::AcceptRequest, on_ticket("A title", "Words."));
        let m = q.agrees.map(|_| m);
        assert_eq!(pressed(&q, m.as_ref(), 1), Err(Refusal::Ended));
    }
}

#[test]
fn a_question_goes_to_those_who_answer_its_manager() {
    let wrong = Err(Refusal::WrongAudience);
    let port = Audience::Factory(factory("port"));
    for (from, to, want) in [
        (Some(project("web")), web(), Ok(())),
        (Some(Manager::Program), Audience::Industry, Ok(())),
        (Some(Manager::Program), web(), wrong),
        (Some(project("web")), Audience::Industry, wrong),
        (Some(project("web")), port, wrong),
        (None, web(), wrong),
    ] {
        let mut q = question(1);
        (q.from, q.to) = (from.clone(), to.clone());
        assert_eq!(check_question(&q), want, "{from:?} {to:?}");
        // The industry itself may ask what is no matter.
        let mut q = plain(About::Overdue(Id(1)));
        (q.from, q.to) = (from.clone(), to);
        assert_eq!(
            check_question(&q),
            if from.is_none() { Ok(()) } else { want }
        );
    }
}

/// The question may be right and the matter another manager's, or on what is
/// not its manager's.
#[test]
fn a_matter_belongs_to_the_manager_that_asks() {
    let good = matter(Action::AcceptRequest, on_ticket("A title", "Words."));
    let not = Err(Refusal::NotItsMatter);
    for (manager, action) in [
        (Manager::Program, Action::OrderBetween),
        (Manager::Program, Action::AnswerFact),
        (project("port"), Action::AcceptRequest),
        (project("web"), Action::OrderBetween),
        (project("web"), Action::OrderFactory),
    ] {
        let mut m = good.clone();
        (m.manager, m.action) = (manager, action);
        assert_eq!(pressed(&question(1), Some(&m), 1), not, "{m:?}");
    }
    let mut m = good;
    if let Subject::Ticket { ticket: t, .. } = &mut m.on {
        *t = ticket("port", 1);
    }
    assert_eq!(pressed(&question(1), Some(&m), 1), not);
}

#[test]
fn a_refused_instruction_reaches_a_person() {
    let on = on_ticket("A title", "Words.");
    let did = Did::Action(Action::AnswerFact);
    let told = record(7, By::Manager(project("web")), did, on.clone());
    let by = ticket("web", 1);
    let asked = Some(About::Refused {
        by: by.clone(),
        record: no(7),
    });
    assert_eq!(disputed(&by, &told, &[]), asked);
    let undo = |n| record(9, By::Manager(project("web")), Did::Undo(no(n)), on.clone());
    assert_eq!(disputed(&by, &told, &[undo(6)]), asked);
    // The manager took its word back.
    assert_eq!(disputed(&by, &told, &[undo(7)]), None);
}
