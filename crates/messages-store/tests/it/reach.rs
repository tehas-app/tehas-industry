//! What a sender hears of a factory that it may not reach.

use messages::{
    Body, DoneWhen, FactoryName, Inbox, Kind, Put, Receiver, Refusal, Sender, Sending, Side, Sides,
    TextSum, Visibility, reaches, says,
};
use messages_store::{Error, Placed, Store};

use crate::support::{
    File, LIMITS, filed, go, keyed, note, open, placed, reach, request, sides, ticket, web,
};

const HIDDEN: &str = "That factory takes no messages from here.";
const PUBLIC: Option<Visibility> = Some(Visibility::Public);
const PRIVATE: Option<Visibility> = Some(Visibility::Private);

fn seen(from: Option<Visibility>, to: Option<Visibility>) -> Sides {
    let side = |seen| Side {
        project: None,
        seen,
    };
    Sides {
        from: side(from),
        to: side(to),
    }
}

/// Whatever is true of port, by its settings and by its repository.
fn receivers() -> Vec<(Option<Inbox>, Option<Visibility>, bool)> {
    let web = vec![FactoryName::new("web").unwrap()];
    let takes = |from: &[FactoryName], kinds: &[Kind]| {
        Some(Inbox {
            from: from.to_vec(),
            kinds: kinds.to_vec(),
            express: false,
        })
    };
    let mut all = Vec::new();
    for inbox in [
        None,
        takes(&[], &[Kind::Note, Kind::Request]),
        takes(&web, &[]),
        takes(&web, &[Kind::Note]),
        takes(&web, &[Kind::Request]),
        takes(&web, &[Kind::Note, Kind::Request]),
    ] {
        for to in [PUBLIC, PRIVATE, None] {
            for same_repository in [false, true] {
                all.push((inbox.clone(), to, same_repository));
            }
        }
    }
    all
}

/// Whatever was sent to port before, by anybody.
fn pasts() -> Vec<(File, Store)> {
    let new = || {
        let file = File::new();
        let store = file.open();
        (file, store)
    };
    let (empty, mut full, mut asked, mut said_no) = (new(), new(), new(), new());
    for n in 0..50_i64 {
        let by = Sender::Millwright(FactoryName::new(&format!("web-{n}")).unwrap());
        placed(&mut full.1, &Put { by, ..note("x") }, n);
    }
    for n in 0..10 {
        placed(&mut asked.1, &keyed(note("x"), &format!("n{n}")), 89_000);
    }
    for n in 1..=3 {
        placed(&mut asked.1, &keyed(request(n), &format!("k{n}")), 89_000);
    }
    let one = filed(&mut said_no.1, 1, 5);
    let mut read = open(&one, 100);
    if let Some(messages::Asked::Issue(issue)) = &mut read.asked {
        issue.state = tehas_ports::TicketState::Closed(tehas_ports::CloseReason::NotPlanned);
    }
    go(&mut said_no.1, &one, &read);
    vec![empty, full, asked, said_no]
}

#[test]
fn a_factory_that_may_not_be_reached_says_one_thing() {
    let mut released = request(2);
    if let Body::Request { done, .. } = &mut released.body {
        *done = DoneWhen::Released;
    }
    let person = Put {
        by: crate::support::person(),
        ..request(1)
    };
    let puts = [
        note("x"),
        keyed(note("y"), "n1"),
        request(1),
        request(4),
        keyed(request(1), "k1"),
        keyed(request(4), "k1"),
        released,
        person,
    ];
    let sum = TextSum::of("", "");
    let (mut reached, mut hidden) = (0, 0);
    for (_file, mut store) in pasts() {
        for put in &puts {
            for from in [PUBLIC, None] {
                for (inbox, to, same_repository) in receivers() {
                    let now = seen(from, to);
                    let reach = reaches(&Sending {
                        put,
                        inbox: inbox.as_ref(),
                        request: None,
                        put_in: &now,
                        now: &now,
                        same_repository,
                        chain: &[],
                        press: None,
                        sum: &sum,
                    });
                    let lists = inbox.as_ref().is_some_and(|i| {
                        i.from == [FactoryName::new("web").unwrap()]
                            && i.kinds.contains(&put.kind())
                    });
                    // Only a request can go where the one side was not read:
                    // a person looks at it first.
                    let crosses = to == PUBLIC && (from == PUBLIC || put.kind() == Kind::Request);
                    if lists && crosses {
                        reached += 1;
                        assert_ne!(*reach.said(), Err(Refusal::NotTaken));
                        continue;
                    }
                    hidden += 1;
                    let got = store.put(put, &now, reach, &LIMITS, 90_000).unwrap();
                    let Placed::Refused { why, tell: true } = got else {
                        panic!("{put:?} {inbox:?} {from:?} {to:?}: {got:?}");
                    };
                    let case = format!("{put:?} {inbox:?} {from:?} {to:?} {why:?}");
                    assert_eq!(says(&why, from), HIDDEN, "{case}");
                }
            }
        }
    }
    assert!(reached > 50 && hidden > 500, "{reached} {hidden}");
}

/// One that is not in the settings at all sounds the same.
#[test]
fn a_factory_that_is_not_there_says_the_same() {
    let nobody = Put {
        to: Receiver::Factory(FactoryName::new("nobody").unwrap()),
        about: Some(ticket("web", 1)),
        by: web(),
        ..request(1)
    };
    let sum = TextSum::of("", "");
    let now = seen(PUBLIC, None);
    let reach = reaches(&Sending {
        put: &nobody,
        inbox: None,
        request: None,
        put_in: &now,
        now: &now,
        same_repository: false,
        chain: &[],
        press: None,
        sum: &sum,
    });
    assert_eq!(says(reach.said().as_ref().unwrap_err(), PUBLIC), HIDDEN);
}

/// What was said of one message says nothing of another, and nothing of the
/// same one between other sides.
#[test]
fn what_was_said_counts_for_its_own_message() {
    let asked = keyed(request(1), "k");
    assert_eq!(*reach(&asked, &sides()).said(), Ok(()));
    let sender = |by| Put {
        by,
        ..asked.clone()
    };
    let mut elsewhere = sides();
    elsewhere.to.seen = PRIVATE;
    let mut other_repository = sides();
    other_repository.from.project = None;
    for (put, between) in [
        (
            sender(Sender::ProjectManager(FactoryName::new("web").unwrap())),
            sides(),
        ),
        (
            sender(Sender::Millwright(FactoryName::new("kit").unwrap())),
            sides(),
        ),
        (sender(crate::support::person()), sides()),
        (
            Put {
                to: Receiver::Factory(FactoryName::new("kit").unwrap()),
                ..asked.clone()
            },
            sides(),
        ),
        (keyed(request(2), "k"), sides()),
        (keyed(note("x"), "k"), sides()),
        (request(1), sides()),
        (asked.clone(), elsewhere),
        (asked.clone(), other_repository),
    ] {
        let file = File::new();
        let mut store = file.open();
        let said = reach(&asked, &sides());
        let got = store.put(&put, &between, said, &LIMITS, 1);
        assert!(matches!(got, Err(Error::NotAsked)), "{put:?}: {got:?}");
        assert_eq!(store.undecided().unwrap().read, []);
        // Nor does what was said of it stand for this one.
        let said = reach(&put, &between);
        let got = store.put(&asked, &sides(), said, &LIMITS, 1);
        assert!(matches!(got, Err(Error::NotAsked)), "{put:?}: {got:?}");
        assert!(matches!(
            store.put(&asked, &sides(), reach(&asked, &sides()), &LIMITS, 1),
            Ok(Placed::New(_))
        ));
    }
}
