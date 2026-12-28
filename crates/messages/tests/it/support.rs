//! Samples the tests share.

use std::num::NonZeroU64;

use messages::{
    Asker, Body, DoneWhen, FactoryName, Id, Item, Key, Login, Put, Receiver, Request, Sender,
    State, TicketRef,
};
use tehas_ports::{ProjectName, TicketKey};

pub fn factory(name: &str) -> FactoryName {
    FactoryName::new(name).unwrap()
}

pub fn number(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

pub fn ticket(name: &str, n: u64) -> TicketRef {
    TicketRef {
        factory: factory(name),
        ticket: number(n),
    }
}

pub fn person() -> Sender {
    Sender::Person {
        login: Login::new("some-one").unwrap(),
        at: factory("web"),
    }
}

/// Every sort of sender, the person among them.
pub fn senders() -> Vec<Sender> {
    vec![
        Sender::Cycle(ticket("web", 1)),
        Sender::Millwright(factory("web")),
        Sender::ProjectManager(factory("web")),
        Sender::ProgramManager,
        person(),
        Sender::Operator,
        Sender::Industry,
    ]
}

pub fn note(by: Sender, to: &str, text: &str) -> Put {
    Put {
        by,
        to: Receiver::Factory(factory(to)),
        about: None,
        key: None,
        body: Body::Note { text: text.into() },
    }
}

/// A request of `asking` to the factory `to`.
pub fn request(by: Sender, asking: &TicketRef, to: &str) -> Put {
    Put {
        about: Some(asking.clone()),
        body: Body::Request {
            text: "a flag for the port".into(),
            done: DoneWhen::Released,
            express: false,
        },
        ..note(by, to, "")
    }
}

pub fn answer(by: Sender, asking: &TicketRef) -> Put {
    Put {
        to: Receiver::Ticket(asking.clone()),
        body: Body::Answer {
            request: Id(1),
            text: "it is in the next release".into(),
        },
        ..note(by, "web", "")
    }
}

pub fn keyed(put: Put, key: &str) -> Put {
    Put {
        key: Some(Key::new(key).unwrap()),
        ..put
    }
}

pub fn item(project: &str) -> Item {
    Item {
        project: ProjectName::new(project),
        project_id: None,
        id: None,
    }
}

/// A request of `asking` that was filed as `filed`, through `through`.
pub fn filed(id: u64, asking: &TicketRef, filed: &TicketRef, through: &[&str]) -> Request {
    Request {
        id: Id(id),
        asking: asking.clone(),
        asker: Asker {
            item: item("acme/web"),
            seen: 0,
        },
        to: filed.factory.clone(),
        issue: filed.ticket.clone(),
        item: item("acme/port"),
        done: DoneWhen::Released,
        through: through.iter().map(|f| factory(f)).collect(),
        state: State::Sent,
        since: 0,
        opened: 0,
        followed: false,
        told: false,
        unclear: 0,
    }
}
