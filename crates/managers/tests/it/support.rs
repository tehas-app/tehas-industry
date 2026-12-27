//! Samples the tests share.

use std::collections::BTreeMap;
use std::num::NonZeroU64;

use managers::{
    About, Action, By, Charter, Did, Grounds, Manager, Matter, MatterNo, MatterState, QuestionNo,
    RawManagers, RawSeat, Reason, Record, RecordNo, Rights, Subject, ticket_sums,
};
use messages::{FactoryName, Login, TicketRef};
use queue::{Epic, Item, Move, Order, Pin, State, View};
use tehas_ports::{At, ChangeNo, CommitId, Sha256, TicketKey};

pub fn factory(name: &str) -> FactoryName {
    FactoryName::new(name)
}

pub fn project(name: &str) -> Manager {
    Manager::Project(factory(name))
}

pub fn raw_seat(charter: &[(&str, &str)]) -> RawSeat {
    let line = |(a, m): &(&str, &str)| ((*a).to_owned(), (*m).to_owned());
    RawSeat {
        pool: "managers".into(),
        model: "coder".into(),
        tokens_per_day: 200_000,
        charter: charter.iter().map(line).collect(),
    }
}

/// A program manager and the manager of the factory `web`, with these lines.
pub fn raw(program: &[(&str, &str)], web: &[(&str, &str)]) -> RawManagers {
    RawManagers {
        people: vec!["alice".into()],
        program: Some(raw_seat(program)),
        projects: BTreeMap::from([(factory("web"), raw_seat(web))]),
    }
}

pub fn ticket(name: &str, n: u64) -> TicketRef {
    TicketRef {
        factory: factory(name),
        ticket: TicketKey::Number(NonZeroU64::new(n).unwrap()),
    }
}

pub fn person(login: &str) -> By {
    By::Person(Login::new(login).unwrap())
}

pub fn no(n: u64) -> RecordNo {
    RecordNo::new(n).unwrap()
}

/// The ticket 1 of the factory `web` with this text.
pub fn on_ticket(title: &str, body: &str) -> Subject {
    let (title, body) = ticket_sums(title, body);
    Subject::Ticket {
        ticket: ticket("web", 1),
        title,
        body,
    }
}

pub fn on_change(commit: &str) -> Subject {
    Subject::Change {
        factory: factory("web"),
        change: ChangeNo::new(5).unwrap(),
        commit: CommitId::new(commit).unwrap(),
    }
}

pub fn order(priority: &[u64], epics: &[u64], loose: &[u64]) -> Order {
    Order {
        priority: priority.iter().map(|n| Pin::Issue(*n)).collect(),
        epics: epics.to_vec(),
        loose: loose.to_vec(),
    }
}

/// The open work: these loose tickets, and these epics with one part each,
/// numbered 100 above its epic. All of it can start.
pub fn view(epics: &[u64], loose: &[u64]) -> View {
    let item = |issue: u64| Item {
        issue,
        title: format!("ticket {issue}"),
        state: State::CanStart,
    };
    let epic = |n: u64| Epic {
        epic: n,
        title: format!("epic {n}"),
        parts: vec![item(n + 100)],
    };
    View {
        epics: epics.iter().map(|n| (*n, epic(*n))).collect(),
        loose: loose.iter().map(|n| (*n, item(*n))).collect(),
        ..View::default()
    }
}

/// The move of ticket 3 to the top of 1, 2 and 3.
pub fn on_order() -> Subject {
    Subject::Order {
        factory: factory("web"),
        before: order(&[], &[], &[1, 2, 3]),
        moved: Move::Loose { issue: 3, at: 0 },
        after: order(&[], &[], &[3, 1, 2]),
    }
}

pub fn on_plan() -> Subject {
    Subject::Between {
        text: Sha256::new("a".repeat(64)).unwrap(),
    }
}

/// One subject of each sort.
pub fn subjects() -> Vec<Subject> {
    vec![
        on_ticket("A title", "Words."),
        on_change("abcdef1"),
        on_order(),
        on_plan(),
        Subject::Mode {
            manager: project("web"),
            action: Action::OrderFactory,
        },
        Subject::About(About::Matter(MatterNo::new(1).unwrap())),
    ]
}

/// The manager an action of these tests is of.
pub fn manager_of(action: Action) -> Manager {
    match action {
        Action::OrderBetween | Action::PlanMachine => Manager::Program,
        _ => project("web"),
    }
}

/// An action that `on` can be the subject of. None for what no action is on.
pub fn action_on(on: &Subject) -> Option<Action> {
    match on {
        Subject::Ticket { .. } => Some(Action::AcceptRequest),
        Subject::Change { .. } => Some(Action::AnswerFact),
        Subject::Order { .. } => Some(Action::OrderFactory),
        Subject::Between { .. } => Some(Action::PlanMachine),
        Subject::Mode { .. } | Subject::About(_) => None,
    }
}

fn grounds(by: &By, did: Did) -> Grounds {
    match (by, did) {
        (By::Manager(who), Did::Action(action)) => Grounds::Charter {
            line: Charter::line(who, action),
            version: Charter::default().version(),
        },
        (By::Person(login), Did::Undo(_) | Did::Restore) => Grounds::Press {
            login: login.clone(),
            question: None,
        },
        (By::Person(login), _) => Grounds::Press {
            login: login.clone(),
            question: QuestionNo::new(1),
        },
        _ => Grounds::Rule,
    }
}

fn proposer(by: &By, did: Did) -> Option<Manager> {
    match (by, did) {
        (By::Person(_), Did::Action(a) | Did::Refuse(a)) => Some(manager_of(a)),
        _ => None,
    }
}

/// The rights of one who answers for every manager of these tests.
pub fn all_rights() -> Rights {
    Rights {
        approves: ["web", "port"].map(|f| (factory(f), true)).into(),
        industry: Some(true),
    }
}

/// A record made `n` seconds after the epoch, `n` being its number too.
pub fn record(n: u64, by: By, did: Did, on: Subject) -> Record {
    Record {
        no: no(n),
        at: At::new(n as i64),
        grounds: grounds(&by, did),
        proposed_by: proposer(&by, did),
        by,
        did,
        on,
        why: Reason::new("the port waits for it").unwrap(),
    }
}

/// A matter of the factory `web`'s manager, proposed.
pub fn matter(action: Action, on: Subject) -> Matter {
    Matter {
        no: MatterNo::new(1).unwrap(),
        manager: project("web"),
        action,
        on,
        why: Reason::new("the port waits for it").unwrap(),
        question: QuestionNo::new(1),
        state: MatterState::Proposed,
    }
}
