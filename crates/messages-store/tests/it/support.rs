//! Samples the tests share.

use std::num::NonZeroU64;
use std::path::PathBuf;

use messages::{
    Asked, Asker, Body, DoneWhen, FactoryName, Id, Inbox, Issue, Item, Key, Kind, Landed, Login,
    Made, Press, Put, Reach, Reading, Receiver, Request, RequestLimits, Rights, Sender, Sending,
    Side, Sides, Start, Step, TextSum, TicketRef, Visibility, Write, reaches, step,
};
use messages_store::{Errand, Error, Lock, Placed, Store, Writing};
use tehas_ports::{
    AccountId, CloseReason, CommentId, CommitId, ProjectName, TicketKey, TicketState,
};
use testing::TestDir;

pub const LIMITS: RequestLimits = RequestLimits { open: 3, a_day: 5 };

pub const START: Start = Start {
    at: 50,
    site: Some(70_000),
};

pub fn number(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

pub fn ticket(factory: &str, n: u64) -> TicketRef {
    TicketRef {
        factory: FactoryName::new(factory).unwrap(),
        ticket: number(n),
    }
}

pub fn web() -> Sender {
    Sender::Millwright(FactoryName::new("web").unwrap())
}

pub fn person() -> Sender {
    Sender::Person {
        login: Login::new("some-one").unwrap(),
        at: FactoryName::new("web").unwrap(),
    }
}

pub fn to(factory: &str) -> Receiver {
    Receiver::Factory(FactoryName::new(factory).unwrap())
}

/// web asks port for a change, for its ticket `n`.
pub fn request(n: u64) -> Put {
    Put {
        by: web(),
        to: to("port"),
        about: Some(ticket("web", n)),
        key: None,
        body: Body::Request {
            text: "a flag for the port".into(),
            done: DoneWhen::Merged,
            express: false,
        },
    }
}

pub fn note(text: &str) -> Put {
    Put {
        about: None,
        body: Body::Note { text: text.into() },
        ..request(1)
    }
}

pub fn keyed(put: Put, key: &str) -> Put {
    Put {
        key: Some(Key::new(key).unwrap()),
        ..put
    }
}

pub fn press(sum: &str) -> Press {
    Press {
        by: Login::new("some-one").unwrap(),
        at: 20,
        sum: TextSum::of("a flag", sum),
        rights: Rights {
            approves_asking: Some(true),
            approves_asked: None,
            reads_asked: Some(false),
        },
        from: sides().from,
        to: Side::UNKNOWN,
    }
}

pub fn us() -> AccountId {
    AccountId::new("41")
}

pub fn project(name: &str) -> Item {
    Item {
        project: ProjectName::new(name),
        project_id: None,
        id: None,
    }
}

/// web is private, and port is public.
pub fn sides() -> Sides {
    let side = |name, seen| Side {
        project: Some(project(name)),
        seen: Some(seen),
    };
    Sides {
        from: side("acme/web", Visibility::Private),
        to: side("acme/port", Visibility::Public),
    }
}

/// Sides that let `put` through: a note goes only where both are read by the
/// same people.
pub fn between(put: &Put) -> Sides {
    let mut both = sides();
    if put.kind() == Kind::Note {
        both.from.seen = both.to.seen;
    }
    both
}

/// What `reaches` says of `put` where its receiver takes all of the sender.
pub fn reach(put: &Put, sides: &Sides) -> Reach {
    let inbox = Inbox {
        from: put.by.factory().into_iter().cloned().collect(),
        kinds: vec![Kind::Note, Kind::Request],
        express: false,
    };
    reaches(&Sending {
        put,
        inbox: Some(&inbox),
        request: None,
        put_in: sides,
        now: sides,
        same_repository: false,
        chain: &[],
        press: None,
        sum: &TextSum::of("", ""),
    })
}

/// Puts it where its receiver takes all of the sender.
pub fn try_put(s: &mut Store, put: &Put, sides: &Sides, at: i64) -> Result<Placed, Error> {
    s.put(put, sides, &reach(put, sides), &LIMITS, at)
}

/// The ticket that asks, as it was read.
pub fn asker() -> Asker {
    Asker {
        item: project("acme/web"),
        seen: 5,
    }
}

/// A file of one test.
pub struct File {
    dir: TestDir,
}

impl File {
    pub fn new() -> File {
        File {
            dir: TestDir::new("messages-store"),
        }
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join("messages.db")
    }

    pub fn open(&self) -> Store {
        Store::open(&self.path()).unwrap()
    }
}

pub fn placed(s: &mut Store, put: &Put, at: i64) -> Id {
    match try_put(s, put, &between(put), at).unwrap() {
        Placed::New(id) => {
            s.asked_by(id, &asker()).unwrap();
            id
        }
        other => panic!("{other:?}"),
    }
}

pub fn lock(s: &Store) -> Lock {
    s.lock().unwrap().expect("the lock")
}

/// The one write that is open for this errand.
pub fn writing(s: &Store, of: Id, errand: &Errand) -> Writing {
    let all = s.writes().unwrap().read.into_iter();
    let mut own = all.filter(|w| w.message == of && w.errand == *errand);
    let one = own.next().expect("a write");
    assert_eq!(own.next(), None);
    one
}

/// Sends the write and keeps what it made.
pub fn make(s: &mut Store, w: &Writing, made: Made) {
    let lock = lock(s);
    let begun = s
        .begin(&lock, w, START, &us(), &project("acme/port"))
        .unwrap();
    s.save(&lock, &begun, &Write::Made(made), false, 60)
        .unwrap();
}

/// The request of web's ticket `n`, filed as the issue `issue` of port.
pub fn filed(s: &mut Store, n: u64, issue: u64) -> Request {
    let id = placed(s, &request(n), 10);
    let w = writing(s, id, &Errand::Issue);
    make(s, &w, Made::Issue(number(issue)));
    the_request(s, id)
}

pub fn the_request(s: &Store, id: Id) -> Request {
    let all = s.requests().unwrap().read;
    all.into_iter().find(|r| r.id == id).expect("a request")
}

pub fn comment(n: u64) -> Made {
    Made::Comment(CommentId::new(format!("c{n}")))
}

/// Its issue is closed by a change that landed.
pub fn landed(r: &Request, opened: i64) -> Reading {
    Reading {
        at: opened + 10,
        waits: Some(true),
        asked: Some(Asked::Issue(Issue {
            key: r.issue.clone(),
            state: TicketState::Closed(CloseReason::Done),
            opened: Some(opened),
            approved: Some(true),
            running: Some(false),
            in_review: Some(false),
            landed: Some(Some(Landed {
                commit: CommitId::new("abcdef1").unwrap(),
                tag: None,
            })),
        })),
        room: Some(None),
        unclear: None,
    }
}

/// Its issue is open and approved.
pub fn open(r: &Request, opened: i64) -> Reading {
    let mut read = landed(r, opened);
    if let Some(Asked::Issue(issue)) = &mut read.asked {
        issue.state = TicketState::Open;
        issue.landed = Some(None);
    }
    read
}

/// Makes the step that `read` calls for.
pub fn go(s: &mut Store, r: &Request, read: &Reading) -> (Step, Request) {
    let step = step(r, read).expect("a step");
    let new = s.moved(r, &step, read).unwrap();
    (step, new)
}
