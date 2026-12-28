//! What people keep reversing goes back to propose.

use managers::{
    Action, By, Did, Manager, REVERSALS_WITHIN, Record, Refusal, Rights, Subject, may_restore,
    step_back_due, stepped_back,
};
use messages::Login;
use tehas_ports::At;

use crate::support::{all_rights, factory, no, on_ticket, person, project, record};

const DAY: i64 = 24 * 60 * 60;

/// The records of a store, each with the next number.
#[derive(Default)]
struct Story(Vec<Record>);

impl Story {
    fn add(&mut self, day: i64, by: By, did: Did, on: Subject) -> u64 {
        let n = self.0.len() as u64 + 1;
        let mut r = record(n, by, did, on);
        r.at = At::new(day * DAY);
        self.0.push(r);
        n
    }

    fn did(&mut self, day: i64, by: By, action: Action) -> u64 {
        let on = on_ticket("A title", "Words.");
        self.add(day, by, Did::Action(action), on)
    }

    fn undo(&mut self, day: i64, by: By, n: u64) {
        let on = on_ticket("A title", "Words.");
        self.add(day, by, Did::Undo(no(n)), on);
    }

    /// The project manager accepts, and `by` undoes it on `day`.
    fn reversed(&mut self, day: i64, by: By) {
        let n = self.did(day, web(), Action::AcceptRequest);
        self.undo(day, by, n);
    }

    fn mode(&mut self, by: By, did: Did) {
        let (manager, action) = accepting();
        self.add(40, by, did, Subject::Mode { manager, action });
    }
}

fn web() -> By {
    By::Manager(project("web"))
}

fn alice() -> By {
    person("alice")
}

fn accepting() -> (Manager, Action) {
    (project("web"), Action::AcceptRequest)
}

#[test]
fn two_in_30_days_step_back() {
    let mut s = Story::default();
    s.reversed(1, alice());
    assert_eq!(step_back_due(&s.0), []);
    s.reversed(31, person("bob"));
    assert_eq!(step_back_due(&s.0), [accepting()]);
    // The records may come in any order.
    s.0.reverse();
    assert_eq!(step_back_due(&s.0), [accepting()]);
}

#[test]
fn at_31_days_they_do_not() {
    let mut s = Story::default();
    s.reversed(1, alice());
    s.reversed(32, alice());
    assert_eq!(step_back_due(&s.0), []);
    // A third one meets the second, whatever came before.
    s.reversed(50, alice());
    assert_eq!(step_back_due(&s.0), [accepting()]);
    assert_eq!(REVERSALS_WITHIN, 30 * DAY);
}

#[test]
fn a_managers_own_undo_does_not_count() {
    let mut s = Story::default();
    s.reversed(1, web());
    s.reversed(2, web());
    s.reversed(3, person("helper[bot]"));
    s.reversed(4, alice());
    assert_eq!(step_back_due(&s.0), []);
}

#[test]
fn a_refused_proposal_does_not_count() {
    let mut s = Story::default();
    for day in 1..4 {
        let on = on_ticket("A title", "Words.");
        s.add(day, alice(), Did::Refuse(Action::AcceptRequest), on);
        // What a person agreed to is no decision of the manager's own.
        let n = s.did(day, alice(), Action::AcceptRequest);
        s.0.last_mut().unwrap().proposed_by = Some(project("web"));
        s.undo(day, alice(), n);
    }
    assert_eq!(step_back_due(&s.0), []);
}

#[test]
fn one_decision_reversed_twice_is_one() {
    let mut s = Story::default();
    let n = s.did(1, web(), Action::AcceptRequest);
    s.undo(1, alice(), n);
    s.undo(2, person("bob"), n);
    assert_eq!(step_back_due(&s.0), []);
}

#[test]
fn each_manager_and_action_counts_alone() {
    let mut s = Story::default();
    s.reversed(1, alice());
    let n = s.did(1, web(), Action::OrderFactory);
    s.undo(1, alice(), n);
    let n = s.did(1, By::Manager(project("port")), Action::AcceptRequest);
    s.undo(1, alice(), n);
    assert_eq!(step_back_due(&s.0), []);
}

#[test]
fn one_that_stepped_back_is_not_due_again() {
    let mut s = Story::default();
    s.reversed(1, alice());
    s.reversed(2, alice());
    s.mode(By::Industry, Did::StepBack);
    assert_eq!(stepped_back(&s.0), [accepting()].into());
    assert_eq!(step_back_due(&s.0), []);
}

#[test]
fn only_a_person_restores() {
    for (by, still) in [
        (web(), true),
        (By::Manager(Manager::Program), true),
        (By::Industry, true),
        (person("helper[bot]"), true),
        (alice(), false),
    ] {
        let mut s = Story::default();
        s.mode(By::Industry, Did::StepBack);
        s.mode(by.clone(), Did::Restore);
        let want = still.then(accepting).into_iter().collect();
        assert_eq!(stepped_back(&s.0), want, "{by:?}");
        // The last word counts, in whatever order the records come.
        s.0.reverse();
        assert_eq!(stepped_back(&s.0), want, "{by:?}");
    }
}

#[test]
fn who_answers_for_the_manager_restores() {
    let (web, accept) = accepting();
    let port = Rights {
        approves: [(factory("port"), true)].into(),
        industry: Some(true),
    };
    let mut s = Story::default();
    let may = |s: &Story, who: &str, rights: &Rights| {
        let who = Login::new(who).unwrap();
        may_restore(&who, rights, &web, accept, &s.0)
    };
    let nothing = Err(Refusal::NothingToRestore);
    assert_eq!(may(&s, "alice", &all_rights()), nothing);
    s.mode(By::Industry, Did::StepBack);
    assert_eq!(may(&s, "alice", &all_rights()), Ok(()));
    let not = Err(Refusal::MayNotUndo);
    assert_eq!(may(&s, "helper[bot]", &all_rights()), not);
    assert_eq!(may(&s, "alice", &port), not);
    assert_eq!(may(&s, "alice", &Rights::default()), not);
    s.mode(alice(), Did::Restore);
    assert_eq!(may(&s, "alice", &all_rights()), nothing);
}

#[test]
fn after_a_restore_one_reversal_is_one() {
    let mut s = Story::default();
    s.reversed(39, alice());
    s.reversed(40, alice());
    s.mode(By::Industry, Did::StepBack);
    s.mode(alice(), Did::Restore);
    assert_eq!(step_back_due(&s.0), []);
    s.reversed(41, alice());
    assert_eq!(step_back_due(&s.0), []);
    s.reversed(42, alice());
    assert_eq!(step_back_due(&s.0), [accepting()]);
}

#[test]
fn a_restore_by_no_person_starts_no_new_count() {
    let mut s = Story::default();
    s.reversed(39, alice());
    s.mode(web(), Did::Restore);
    s.reversed(41, alice());
    assert_eq!(step_back_due(&s.0), [accepting()]);
}
