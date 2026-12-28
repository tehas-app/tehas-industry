//! Samples the tests share.

use std::num::NonZeroU64;
use std::path::PathBuf;

use managers::{
    About, Action, Also, Asking, Audience, Charter, Manager, MatterNo, MatterState, Now, Press,
    Question, QuestionNo, RawManagers, RawSeat, Readable, Reads, Reason, RecordNo, Rights, Subject,
    charter, factories, readable, readable_record, record_factories, ticket_sums,
};
use managers_store::{Error, NewMatter, NewQuestion, Opened, Proposal, Store};
use messages::{FactoryName, Id, Login, TicketRef};
use queue::{Item, Move, Order, State, View};
use tehas_ports::{At, TicketKey};
use testing::TestDir;

pub fn at(secs: i64) -> At {
    At::new(secs)
}

pub fn web() -> Manager {
    Manager::Project(FactoryName::new("web").unwrap())
}

pub fn ticket(factory: &str, n: u64) -> TicketRef {
    TicketRef {
        factory: FactoryName::new(factory).unwrap(),
        ticket: TicketKey::Number(NonZeroU64::new(n).unwrap()),
    }
}

/// The ticket `n` of the factory `web`.
pub fn on_ticket(n: u64, body: &str) -> Subject {
    let (title, body) = ticket_sums("A title", body);
    let ticket = ticket("web", n);
    Subject::Ticket {
        ticket,
        title,
        body,
    }
}

pub fn order(loose: &[u64]) -> Order {
    Order {
        priority: Vec::new(),
        epics: Vec::new(),
        loose: loose.to_vec(),
    }
}

/// The move of ticket 3 to the top of 1, 2 and 3.
pub fn on_order() -> Subject {
    Subject::Order {
        factory: FactoryName::new("web").unwrap(),
        before: order(&[1, 2, 3]),
        moved: Move::Loose { issue: 3, at: 0 },
        after: order(&[3, 1, 2]),
    }
}

/// A charter with both managers, and these lines for the factory `web`.
pub fn lets(lines: &[(&str, &str)]) -> Charter {
    lets_both(&[], lines)
}

/// The same, with lines for the program manager too.
pub fn lets_both(program: &[(&str, &str)], lines: &[(&str, &str)]) -> Charter {
    let seat = |lines: &[(&str, &str)]| RawSeat {
        pool: "managers".into(),
        model: "coder".into(),
        tokens_per_day: 1,
        charter: lines
            .iter()
            .map(|(a, m)| ((*a).into(), (*m).into()))
            .collect(),
    };
    let raw = RawManagers {
        people: vec!["alice".into()],
        program: Some(seat(program)),
        projects: [(FactoryName::new("web").unwrap(), seat(lines))].into(),
    };
    charter(&raw).unwrap()
}

pub fn why() -> Reason {
    Reason::new("the port waits for it").unwrap()
}

pub fn wish(action: Action, on: Subject) -> NewMatter {
    NewMatter {
        manager: web(),
        action,
        on,
        why: why(),
    }
}

/// Three choices, the second of which agrees.
pub fn proposal() -> Proposal {
    Proposal {
        ask: "Accept the request for a port?".into(),
        choices: ["No", "Yes", "Send it back"].map(String::from).into(),
        recommend: 1,
        agrees: 1,
        reason: "Two tickets wait for it.".into(),
        blocks: [ticket("web", 1), ticket("port", 2)].into(),
    }
}

pub fn overdue(message: u64) -> NewQuestion {
    NewQuestion {
        about: About::Overdue(Id(message)),
        to: Audience::Factory(FactoryName::new("web").unwrap()),
        from: None,
        ask: "Nobody answered the request. Accept it?".into(),
        choices: ["Yes", "No"].map(String::from).into(),
        recommend: 0,
        reason: "It is four hours old.".into(),
        blocks: Default::default(),
    }
}

pub fn login(text: &str) -> Login {
    Login::new(text).unwrap()
}

/// The rights of one who may approve in the factory `web`.
pub fn rights() -> Rights {
    Rights {
        approves: [(FactoryName::new("web").unwrap(), true)].into(),
        industry: None,
    }
}

/// A file of one test.
pub struct File {
    dir: TestDir,
}

impl File {
    pub fn new() -> File {
        File {
            dir: TestDir::new("managers-store"),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("managers.db")
    }

    pub fn open(&self) -> Store {
        Store::open(&self.path()).unwrap()
    }
}

/// Asks about accepting the ticket `n`: the matter and its question.
pub fn proposed(s: &mut Store, n: u64) -> (MatterNo, QuestionNo) {
    let m = wish(Action::AcceptRequest, on_ticket(n, "Words."));
    let now = Now::Read(on_ticket(n, "Words."));
    let m = s.propose(m, proposal(), &lets(&[]), &now, at(10)).unwrap();
    assert!(m.new);
    let m = m.matter;
    (m, s.matter(m).unwrap().unwrap().question.unwrap())
}

/// The tickets 1, 2 and 3 are open, in this order.
pub fn in_order(loose: &[u64]) -> Now {
    let item = |issue| Item {
        issue,
        title: String::new(),
        state: State::CanStart,
    };
    let view = View {
        loose: (1..=3).map(|n| (n, item(n))).collect(),
        ..View::default()
    };
    Now::Order(order(loose), view)
}

/// The record of what was decided now.
pub fn decided(m: Opened) -> RecordNo {
    assert!(m.new);
    match m.state {
        MatterState::Decided(no) => no,
        other => panic!("{other:?}"),
    }
}

/// What lets `who` press on `q`: they may read every factory that it names.
/// A page reads the request of an overdue one. Here a name stands for it.
pub fn read(s: &Store, q: QuestionNo, who: &str) -> Option<Readable> {
    let mut question: Question = s.question(q).unwrap()?;
    let web = [FactoryName::new("web").unwrap()].into();
    let (mut matter, mut also) = (None, None);
    match question.about {
        About::Matter(no) => matter = s.matter(no).unwrap(),
        _ => {
            question.about = About::Rounds(Id(1));
            also = Some(Also::Named(&web));
        }
    }
    let asking = Asking {
        question: &question,
        matter: matter.as_ref(),
        also,
    };
    let all = factories(&asking).unwrap();
    let all = all.into_iter().map(|f| (f, Reads::Yes)).collect();
    readable(&asking, &all, &login(who))
}

/// What lets `who` undo `r`: they may read every factory that it names.
pub fn read_record(s: &Store, r: RecordNo, who: &str) -> Option<Readable> {
    let record = s.record(r).unwrap()?;
    let record = Also::Record(&record);
    let all = record_factories(record).unwrap();
    let all = all.into_iter().map(|f| (f, Reads::Yes)).collect();
    readable_record(record, &all, &login(who))
}

/// Alice's press on `choice`, with the ticket `n` as it was.
pub fn press(s: &mut Store, q: QuestionNo, n: u64, choice: usize) -> Result<RecordNo, Error> {
    let press = Press {
        who: &login("alice"),
        rights: &rights(),
        choice,
        now: &Now::Read(on_ticket(n, "Words.")),
    };
    let read = read(s, q, "alice");
    s.answer(q, read, &press, at(20))
}
