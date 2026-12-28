//! What the settings let each manager do.

use std::collections::BTreeSet;

use managers::{
    Action, Charter, Manager, Mode, NoAction, PersonOnly, Pool, RawManagers, RawSeat, Wrong,
    belongs, charter, check_pools, in_force,
};
use tehas_ports::Sha256;

use crate::support::{factory, project, raw, raw_seat};

fn wrongs(raw: &RawManagers) -> Vec<(String, Wrong)> {
    let problems = charter(raw).expect_err("nothing is wrong");
    problems.into_iter().map(|p| (p.line, p.wrong)).collect()
}

#[test]
fn a_seat_with_no_lines_proposes() {
    let c = charter(&raw(&[], &[])).unwrap();
    for who in [Manager::Program, project("web")] {
        for action in Action::ALL {
            let want = if belongs(action, &who) {
                Mode::Propose
            } else {
                Mode::Off
            };
            assert_eq!(c.written(&who, action), want, "{who:?} {action:?}");
        }
    }
}

#[test]
fn a_seat_not_set_is_off() {
    let c = charter(&raw(&[], &[])).unwrap();
    let none = charter(&RawManagers::default()).unwrap();
    for action in Action::ALL {
        assert_eq!(c.written(&project("port"), action), Mode::Off);
        assert_eq!(none.written(&Manager::Program, action), Mode::Off);
    }
}

#[test]
fn a_line_gives_its_action_its_mode_and_no_other() {
    let web = [("order-factory", "decide"), ("answer-fact", "off")];
    let c = charter(&raw(&[("order-between", "decide")], &web)).unwrap();
    let web = project("web");
    assert_eq!(c.written(&web, Action::OrderFactory), Mode::Decide);
    assert_eq!(c.written(&web, Action::AnswerFact), Mode::Off);
    assert_eq!(c.written(&web, Action::AskDetails), Mode::Propose);
    let program = Manager::Program;
    assert_eq!(c.written(&program, Action::OrderBetween), Mode::Decide);
    assert_eq!(c.written(&program, Action::AnswerFact), Mode::Propose);
}

#[test]
fn each_bad_line_is_its_own_problem() {
    let mut bad = raw(
        &[
            ("merge", "propose"),
            ("order-factory", "propose"),
            ("order-between", "Decide"),
            ("fly", "off"),
        ],
        &[("plan-machine", "off"), ("decline-request", "decide")],
    );
    bad.people = vec!["alice".into(), "a b".into(), "helper[bot]".into()];
    let port = RawSeat {
        pool: String::new(),
        model: " ".into(),
        tokens_per_day: 0,
        ..raw_seat(&[])
    };
    bad.projects.insert(factory("port"), port);
    let mut got = wrongs(&bad);
    got.sort_by(|a, b| a.0.cmp(&b.0));
    let want = [
        ("factories.port.manager.model", Wrong::Empty),
        ("factories.port.manager.pool", Wrong::Empty),
        ("factories.port.manager.tokens_per_day", Wrong::NoTokens),
        (
            "factories.web.manager.decline-request",
            Wrong::AtMost(Mode::Propose),
        ),
        ("factories.web.manager.plan-machine", Wrong::NotTheirs),
        ("managers.people", Wrong::NoPerson),
        ("managers.people", Wrong::NoPerson),
        ("managers.program.fly", Wrong::NoAction(NoAction::Unknown)),
        (
            "managers.program.merge",
            Wrong::NoAction(NoAction::PersonOnly(PersonOnly::Merge)),
        ),
        ("managers.program.order-between", Wrong::NoMode),
        ("managers.program.order-factory", Wrong::NotTheirs),
    ];
    assert_eq!(got, want.map(|(line, wrong)| (line.to_owned(), wrong)));
}

#[test]
fn a_problem_says_where_and_what() {
    let problems = charter(&raw(&[("merge", "decide")], &[])).unwrap_err();
    let said: Vec<String> = problems.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        ["managers.program.merge: merge always goes to a person"]
    );
}

#[test]
fn the_program_manager_needs_a_person() {
    let mut nobody = raw(&[], &[]);
    nobody.people.clear();
    assert_eq!(
        wrongs(&nobody),
        [("managers.people".to_owned(), Wrong::NoPeople)]
    );
    // A factory's manager asks those who may approve in that factory.
    nobody.program = None;
    assert!(charter(&nobody).is_ok());
}

#[test]
fn the_tables_read_as_they_are_written() {
    let industry = r#"
        people = ["alice"]
        [program]
        pool = "managers"
        model = "coder"
        tokens_per_day = 300000
        charter = { order-between = "propose" }
    "#;
    let mut raw: RawManagers = toml::from_str(industry).unwrap();
    let seat = r#"
        pool = "managers"
        model = "coder"
        tokens_per_day = 200000
    "#;
    raw.projects
        .insert(factory("web"), toml::from_str(seat).unwrap());
    let c = charter(&raw).unwrap();
    assert_eq!(c.seats[&Manager::Program].tokens_per_day, 300_000);
    assert_eq!(c.seats[&project("web")].pool, "managers");
    assert_eq!(c.people[0].as_str(), "alice");
    // An unknown key stops the load, and so does a limit that is not there.
    assert!(toml::from_str::<RawManagers>("peple = []").is_err());
    assert!(toml::from_str::<RawSeat>(&format!("{seat}\nmode = 1")).is_err());
    assert!(toml::from_str::<RawSeat>("pool = \"a\"\nmodel = \"b\"").is_err());
}

/// Every mode, for every action of every manager, stepped back or not.
#[test]
fn in_force_never_rises() {
    for who in [Manager::Program, project("web"), project("port")] {
        for action in Action::ALL {
            for mode in Mode::ALL {
                let mut c = charter(&raw(&[], &[])).unwrap();
                if let Some(seat) = c.seats.get_mut(&who) {
                    seat.modes.insert(action, mode);
                }
                let written = c.written(&who, action);
                for back in Action::ALL {
                    let stepped = BTreeSet::from([(who.clone(), back)]);
                    let now = in_force(&c, &stepped, &who, action);
                    assert!(now <= written, "{who:?} {action:?} {mode:?} {back:?}");
                    assert!(back != action || now <= Mode::Propose);
                    assert!(back == action || now == written);
                }
                assert_eq!(in_force(&c, &BTreeSet::new(), &who, action), written);
            }
        }
    }
}

#[test]
fn a_step_back_is_one_managers_own() {
    let decides = [("answer-fact", "decide")];
    let c = charter(&raw(&decides, &decides)).unwrap();
    let stepped = BTreeSet::from([(project("web"), Action::AnswerFact)]);
    let now = |who: &Manager| in_force(&c, &stepped, who, Action::AnswerFact);
    assert_eq!(now(&project("web")), Mode::Propose);
    assert_eq!(now(&Manager::Program), Mode::Decide);
}

#[test]
fn the_version_changes_with_what_the_charter_says() {
    let version = |raw: &RawManagers| charter(raw).unwrap().version();
    let first = version(&raw(&[], &[]));
    // The default, written out, says the same.
    assert_eq!(version(&raw(&[], &[("ask-details", "propose")])), first);
    let mut same = raw(&[], &[]);
    same.people = vec!["ALICE".into(), "alice".into()];
    assert_eq!(version(&same), first);

    let mut others: Vec<RawManagers> = vec![
        raw(&[("answer-fact", "off")], &[]),
        raw(&[], &[("answer-fact", "off")]),
        raw(&[], &[("answer-fact", "decide")]),
        raw(&[], &[("ask-details", "off")]),
        RawManagers::default(),
    ];
    let mut change = |edit: fn(&mut RawManagers)| {
        let mut other = raw(&[], &[]);
        edit(&mut other);
        others.push(other);
    };
    change(|r| r.people.push("bob".into()));
    change(|r| r.projects.clear());
    change(|r| {
        r.projects.insert(factory("port"), raw_seat(&[]));
    });
    change(|r| r.program.as_mut().unwrap().tokens_per_day += 1);
    change(|r| r.program.as_mut().unwrap().pool = "managersc".into());
    change(|r| r.program.as_mut().unwrap().model = "scoder".into());
    // The same letters, on the other side of the line between two fields.
    change(|r| {
        let seat = r.program.as_mut().unwrap();
        (seat.pool, seat.model) = ("managersc".into(), "oder".into());
    });
    let versions: BTreeSet<Sha256> = others.iter().map(&version).collect();
    assert_eq!(versions.len(), others.len());
    assert!(!versions.contains(&first));
}

/// A record names a version for good, so a later release must give the same
/// one for the same charter.
#[test]
fn the_version_stays_the_same_from_release_to_release() {
    let sum = |c: Charter| c.version().as_str().to_owned();
    // printf 'managers 1\n' | sha256sum
    let empty = "0756419d02ac84aa5d9702821e1b78de0f2087a3d7b01db5db460256d3621a8b";
    assert_eq!(sum(Charter::default()), empty);
    // The same of `person 5 alice`, then each seat with its fields: a name,
    // the length of the value and the value on each line.
    let two = "f2cffa89f816144fbeaa3bb6b6b658eb16588fb1e93223af54893f9311279231";
    assert_eq!(sum(charter(&raw(&[], &[])).unwrap()), two);
}

#[test]
fn a_manager_cannot_spend_a_factorys_pool() {
    let c = charter(&raw(&[], &[])).unwrap();
    let wrong = |budget, factories| -> Vec<(String, Wrong)> {
        let pools = [("managers".to_owned(), Pool { budget, factories })];
        let problems = check_pools(&c, &pools.into());
        problems.into_iter().map(|p| (p.line, p.wrong)).collect()
    };
    for (budget, factories) in [(false, false), (true, false), (false, true)] {
        assert_eq!(wrong(budget, factories), []);
    }
    let each = |wrong| {
        ["managers.program.pool", "factories.web.manager.pool"].map(|l| (l.to_owned(), wrong))
    };
    let mut got = wrong(true, true);
    got.sort_by(|a, b| b.0.cmp(&a.0));
    assert_eq!(got, each(Wrong::FactorysPool));
    // A pool the settings do not have says nothing of its budget.
    let mut got: Vec<_> = check_pools(&c, &Default::default());
    got.sort_by(|a, b| b.line.cmp(&a.line));
    let got: Vec<_> = got.into_iter().map(|p| (p.line, p.wrong)).collect();
    assert_eq!(got, each(Wrong::NoPool));
}
