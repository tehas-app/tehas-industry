//! What is filed, and what has to wait for a person or never goes.

use messages::{
    Agents, Body, FactoryName, OnDone, Policy, PrivateLine, Put, Refusal, RequestLimits, Sender,
    Stop, Why, Write,
};
use messages_pass::Unread;
use messages_store::{Fate, Notice, Placed};
use rusqlite::Connection;
use tehas_ports::fake::{CodeHostOp, Fault, IdentityOp, Op, TicketsOp, World as Site};
use tehas_ports::{AccountKind, CloseReason, Priority, Standing, TicketState};

use crate::support::{Industry, LOOSEST, PERSON, Side, another, request, saying};

const DAY: i64 = 24 * 60 * 60;

/// Every policy there can be, but for the numbers.
fn policies() -> Vec<Policy> {
    let mut all = Vec::new();
    for agents in [Agents::AfterPress, Agents::Alone] {
        for private in [
            PrivateLine::EveryCrossingAsks,
            PrivateLine::RequestsAsWritten,
            PrivateLine::AsWritten,
        ] {
            for done in [OnDone::Comment, OnDone::Release] {
                let limits = RequestLimits { open: 1, a_day: 2 };
                all.push(Policy {
                    agents,
                    private,
                    done,
                    limits,
                });
            }
        }
    }
    all
}

/// The issue waits for approval as any other: no label, no type, no parent,
/// and its text tells the factory nothing it acts on.
#[test]
fn a_request_is_filed_and_starts_nothing() {
    let mut all = Industry::new();
    all.policy = Policy::OWNER_ANSWERS;
    let id = all.put(&request(1));
    let report = all.pass();
    let filed = all.port.filed();
    assert_eq!(filed.len(), 1);
    let issue = &filed[0];
    assert_eq!(report.filed, [(id, issue.digest.key.clone())]);
    assert_eq!(issue.digest.title, "Add a flag for the port");
    assert_eq!(issue.digest.state, TicketState::Open);
    assert_eq!(
        (&issue.digest.marks, &issue.digest.labels),
        (&vec![], &vec![])
    );
    assert_eq!((&issue.digest.parent, &issue.digest.kind), (&None, &None));
    assert_eq!(issue.digest.priority, Priority::Normal);
    assert_eq!((&issue.markers, &issue.digest.target), (&vec![], &None));
    let r = &all.requests()[0];
    assert_eq!((r.id, &r.issue), (id, &issue.digest.key));
    assert_eq!(all.fate(id), Fate::Taken);
    // And once.
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
}

#[test]
fn only_one_issue_goes_to_a_factory_in_a_pass() {
    let mut all = Industry::new();
    all.put(&request(1));
    all.put(&request(2));
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
    all.pass();
    assert_eq!(all.port.filed().len(), 2);
    assert_eq!(all.notices(), []);
}

/// From private to public, under every policy: never alone, and with a press
/// only for the text that is filed.
#[test]
fn private_to_public_is_filed_only_after_a_person_saw_it() {
    for policy in policies() {
        let mut all = Industry::of(Site::private, |port| port);
        all.policy = policy;
        let id = all.put(&request(1));
        all.pass();
        assert_eq!(all.port.filed(), []);
        assert_eq!(all.fate(id), Fate::Asks(Why::PrivateToPublic));
        all.press(id, all.person());
        all.pass();
        let filed = all.port.filed();
        assert_eq!(filed.len(), 1);
        assert!(filed[0].text.contains("Asked by another factory."));
        assert!(!filed[0].text.contains("acme/web"), "{}", filed[0].text);
    }
}

#[test]
fn a_press_for_another_text_files_nothing() {
    let mut all = Industry::of(Site::private, |port| port);
    let one = all.put(&request(1));
    let two = all.put(&saying(request(2), "something else"));
    let mut store = all.store();
    all.press(one, all.person());
    let other = store.pressed(one).unwrap().unwrap();
    store.press(two, &other.press, &other.account).unwrap();
    all.pass();
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
    assert_eq!(all.fate(two), Fate::Asks(Why::PrivateToPublic));
}

/// What no answer of the owner's opens, for a request that goes alone.
#[test]
fn no_policy_files_past_the_rules() {
    let unlisted = |all: &mut Industry| all.inbox.as_mut().unwrap().from.clear();
    let unset = |all: &mut Industry| all.inbox = None;
    let nothing = |_: &mut Industry| {};
    type Change = fn(&mut Industry);
    let cases: [(&str, Put, Change); 3] = [
        ("not listed", request(1), unlisted),
        ("nothing set", request(1), unset),
        (
            "a secret",
            saying(request(1), &format!("use ghp_{}", "a1B2".repeat(9))),
            nothing,
        ),
    ];
    let own = Put {
        to: messages::Receiver::Factory(FactoryName::new("web").unwrap()),
        ..request(1)
    };
    let refused = |why| Placed::Refused { why, tell: true };
    for policy in policies() {
        for (what, put, change) in &cases {
            let mut all = Industry::new();
            all.policy = policy;
            change(&mut all);
            let id = all.put(put);
            all.pass();
            assert_eq!(all.port.filed(), [], "{what}");
            assert_eq!(all.web.filed(), [], "{what}");
            assert!(matches!(all.fate(id), Fate::Refused(_)), "{what}");
            // That is told on its ticket, once.
            for _ in 0..2 {
                all.pass();
                assert!(all.writes().is_empty(), "{what}");
                let own = all.web.comments(1);
                assert_eq!(own.len(), 1, "{what}");
                assert!(own[0].contains("The request was not filed."), "{own:?}");
            }
        }
        // What the put already refuses is not kept.
        let all = Industry::of(|web| web, Site::private);
        let known = [true; 2];
        assert_eq!(all.try_put(&own, known), refused(Refusal::OwnFactory));
        assert_eq!(all.try_put(&request(1), known), refused(Refusal::NotTaken));
        // Public to private since the put, for a person who pressed too.
        let mut all = Industry::new();
        all.policy = policy;
        let id = all.put(&request(1));
        all.port.world = all.port.world.clone().private();
        all.press(id, all.person());
        all.pass();
        assert_eq!(all.port.filed(), []);
        assert_eq!(all.fate(id), Fate::Refused(Refusal::NotTaken));
        // The numbers.
        let all = {
            let mut all = Industry::new();
            all.policy = policy;
            all
        };
        all.put(&request(1));
        let got = all.try_put(&request(2), [true; 2]);
        assert!(matches!(got, Placed::Refused { .. }), "{got:?}");
    }
}

/// A chain that comes back needs a person, under every policy.
#[test]
fn a_request_that_comes_back_is_not_filed_alone() {
    for policy in policies() {
        let mut all = Industry::new();
        all.policy = Policy {
            limits: LOOSEST.limits,
            ..policy
        };
        let id = all.put(&request(1));
        if policy.agents == Agents::AfterPress {
            all.press(id, all.person());
        }
        all.pass();
        let issue = all.requests()[0].filed();
        // port's cycle on that issue asks web.
        let back = Put {
            by: Sender::Cycle(issue.clone()),
            to: messages::Receiver::Factory(FactoryName::new("web").unwrap()),
            about: Some(issue),
            ..request(1)
        };
        let id = all.put(&back);
        all.web_takes = Some(messages::Inbox {
            from: vec![FactoryName::new("port").unwrap()],
            kinds: vec![messages::Kind::Request],
            express: false,
        });
        all.pass();
        assert_eq!(all.web.filed(), []);
        assert_eq!(all.fate(id), Fate::Asks(Why::ComesBack));
    }
}

/// A side whose visibility the site does not tell may be the worse one.
#[test]
fn a_side_that_was_not_read_is_never_taken_as_the_better_one() {
    for policy in policies() {
        for (web_private, web_reads, port_reads) in [
            (true, true, false),
            (false, true, false),
            (true, false, true),
            (false, false, true),
            (true, false, false),
        ] {
            let site = |site: Site| if web_private { site.private() } else { site };
            let mut all = Industry::of(site, |port| port);
            all.policy = policy;
            let facts = Op::CodeHost(CodeHostOp::Facts);
            if !web_reads {
                all.web.faulty(|f| f.on(facts, Fault::Forbidden));
            }
            if !port_reads {
                all.port.faulty(|f| f.on(facts, Fault::Forbidden));
            }
            all.put(&request(1));
            all.pass();
            let case = (web_private, web_reads, port_reads);
            assert_eq!(all.port.filed(), [], "{case:?} {policy:?}");
        }
    }
}

/// Another factory's private name, and one that is not known to be public.
#[test]
fn a_public_issue_names_no_private_repository() {
    let words = "as in https://code.example/Acme/Web/pull/3";
    for policy in policies() {
        let mut all = Industry::of(Site::private, |port| port);
        all.policy = policy;
        let id = all.put(&saying(request(1), words));
        all.press(id, all.person());
        all.pass();
        assert_eq!(all.port.filed(), []);
        assert_eq!(all.fate(id), Fate::Refused(Refusal::NamesPrivate));
    }
    // Between two private ones it may stand.
    let mut all = Industry::of(Site::private, Site::private);
    all.put(&saying(request(1), words));
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
}

#[test]
fn a_draft_of_a_closed_ticket_is_dropped() {
    let close = |web: Site| web.ticket(1, |t| t.closed(CloseReason::Done));
    let mut all = Industry::new();
    let id = all.put(&request(1));
    all.web.world = close(all.web.world.clone());
    all.pass();
    assert_eq!(all.port.filed(), []);
    assert_eq!(all.fate(id), Fate::Dropped);
    all.pass();
    assert!(all.writes().is_empty());
    let own = all.web.comments(1);
    assert!(own.len() == 1 && own[0].contains("closed first"), "{own:?}");
}

/// An app may have a person's name, and a login may change hands.
#[test]
fn a_press_by_an_app_gives_nothing() {
    let pressed = |all: &mut Industry, account| {
        let id = all.put(&request(1));
        all.press(id, account);
        all.pass();
        (all.port.filed().len(), all.fate(id))
    };
    let asks = Fate::Asks(Why::PrivateToPublic);
    let app = |web: Site| {
        web.private()
            .with_account(PERSON, AccountKind::Bot, Standing::Write)
    };
    let mut all = Industry::of(app, |port| port);
    let account = all.person();
    assert_eq!(pressed(&mut all, account), (0, asks.clone()));
    let mut all = Industry::of(Site::private, |port| port);
    let other = tehas_ports::AccountId::new("another");
    assert_eq!(pressed(&mut all, other), (0, asks));
    let mut all = Industry::of(Site::private, |port| port);
    let account = all.person();
    assert_eq!(pressed(&mut all, account), (1, Fate::Taken));
}

/// A person's own request is not refused for good because their account could
/// not be read.
#[test]
fn a_person_that_was_not_read_is_asked_again() {
    let mut all = Industry::new();
    let put = Put {
        by: Sender::Person {
            login: messages::Login::new(PERSON).unwrap(),
            at: FactoryName::new("web").unwrap(),
        },
        ..request(1)
    };
    let id = all.put(&put);
    all.press(id, all.person());
    let by_login = Op::Identity(IdentityOp::AccountByLogin);
    all.web.faulty(|f| f.on(by_login, Fault::Timeout).times(1));
    all.pass();
    assert_eq!((all.port.filed().len(), all.fate(id)), (0, Fate::Open));
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
}

#[test]
fn an_account_not_read_sends_nothing() {
    let reads = [
        (true, Op::Identity(IdentityOp::Me)),
        (true, Op::Tickets(TicketsOp::Recent)),
        (true, Op::CodeHost(CodeHostOp::Facts)),
        (false, Op::CodeHost(CodeHostOp::Facts)),
        (false, Op::Tickets(TicketsOp::Several)),
    ];
    for (at_port, op) in reads {
        let mut all = Industry::new();
        let side = if at_port { &mut all.port } else { &mut all.web };
        side.faulty(|f| f.on(op, Fault::Timeout));
        all.put(&request(1));
        all.pass();
        assert_eq!(all.port.filed(), [], "{op:?}");
        let Write::Waiting { since: Some(_), .. } = all.writes()[0].write else {
            panic!("{op:?}: {:?}", all.writes());
        };
        // And that does not go on unsaid.
        all.later(DAY);
        all.pass();
        let no = all.store().notices().unwrap().read[0].what;
        assert!(matches!(no, Notice::Stopped(_, Stop::NotSent)), "{op:?}");
    }
}

/// While a person has it, no time is counted.
#[test]
fn a_draft_that_waits_for_a_person_does_not_run_out() {
    let mut all = Industry::of(Site::private, |port| port);
    let facts = Op::CodeHost(CodeHostOp::Facts);
    all.port.faulty(|f| f.on(facts, Fault::Timeout).times(1));
    let id = all.put(&request(1));
    all.pass();
    for _ in 0..3 {
        all.later(DAY);
        all.pass();
        assert_eq!(all.fate(id), Fate::Asks(Why::PrivateToPublic));
    }
    all.press(id, all.person());
    all.port.faulty(|f| f.on(facts, Fault::Timeout).times(1));
    all.pass();
    // They were told once that it waits.
    let told = [Notice::Press(Why::PrivateToPublic)];
    assert_eq!((all.port.filed().len(), &all.notices()[..]), (0, &told[..]));
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
}

/// The asking side turned private while the rest was read.
#[test]
fn visibility_is_read_last() {
    let mut all = Industry::new();
    let web = all.web.world.clone();
    let recent = Op::Tickets(TicketsOp::Recent);
    all.port.faulty(|f| {
        f.when(recent, 1, move |_| {
            let _ = web.clone().private();
        })
    });
    let id = all.put(&request(1));
    all.pass();
    assert_eq!(all.port.filed(), []);
    assert_eq!(all.fate(id), Fate::Asks(Why::PrivateToPublic));
}

#[test]
fn a_site_whose_budget_is_spent_is_left_alone() {
    let mut all = Industry::new();
    let until = tehas_ports::At::new(crate::support::NOW + 600);
    let spent = Fault::Spent {
        pool: tehas_ports::Pool::Calls,
        until,
    };
    let me = Op::Identity(IdentityOp::Me);
    all.port.faulty(|f| f.on(me, spent).times(1));
    all.put(&request(1));
    all.pass();
    let asked = all.port.site.requests();
    all.later(120);
    all.pass();
    assert_eq!(all.port.site.requests(), asked);
    all.later(600);
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
}

#[test]
fn a_site_that_takes_no_issue_is_told_once() {
    let mut all = Industry::new();
    let file = Op::Tickets(TicketsOp::File);
    all.port.faulty(|f| f.on(file, Fault::Forbidden));
    all.put(&request(1));
    all.pass();
    all.pass();
    assert_eq!(all.port.site.calls(file), 1);
    let [Notice::Stopped(_, Stop::Refused)] = all.notices()[..] else {
        panic!("{:?}", all.notices());
    };
}

/// A note is none of this pass's.
#[test]
fn a_note_is_no_issue() {
    let mut all = Industry::new();
    all.put(&Put {
        about: None,
        body: Body::Note {
            text: "hello".into(),
        },
        ..request(1)
    });
    all.pass();
    assert_eq!(all.port.filed(), []);
}

/// Two factories on one repository are one another's own.
#[test]
fn a_factory_on_the_same_repository_is_not_asked() {
    let mut all = Industry::of(|web| web, |port| port.named("Acme/Web"));
    let id = all.put(&request(1));
    all.pass();
    assert_eq!(all.port.filed(), []);
    assert_eq!(all.fate(id), Fate::Refused(Refusal::OwnFactory));
}

#[test]
fn a_draft_of_a_factory_that_is_gone_is_dropped() {
    let mut all = Industry::new();
    let id = all.put(&request(1));
    all.web_gone = true;
    all.pass();
    assert_eq!((all.port.filed().len(), all.fate(id)), (0, Fate::Dropped));
}

/// A third repository that is named in the text and was not read may be a
/// private one. That refuses nothing for good.
#[test]
fn a_name_that_was_not_read_waits() {
    let mut all = Industry::new();
    let mut kit = Side::new(Site::same_item().named("acme/kit"));
    kit.faulty(|f| {
        let facts = Op::CodeHost(CodeHostOp::Facts);
        f.on(facts, Fault::Timeout).times(1)
    });
    all.kit = Some(kit);
    let id = all.put(&saying(request(1), "as acme/kit does it"));
    all.pass();
    assert_eq!((all.port.filed().len(), all.fate(id)), (0, Fate::Open));
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
}

/// A side that was not read is asked again, and decides nothing for good.
#[test]
fn a_side_that_is_read_later_lets_it_go() {
    let mut all = Industry::new();
    let facts = Op::CodeHost(CodeHostOp::Facts);
    all.port.faulty(|f| f.on(facts, Fault::Forbidden).times(1));
    let id = all.put(&request(1));
    all.pass();
    assert_eq!((all.port.filed().len(), all.fate(id)), (0, Fate::Open));
    all.pass();
    assert_eq!((all.port.filed().len(), all.fate(id)), (1, Fate::Taken));
}

/// The site would read a mark of the factory's in it. That is said, and
/// nothing is filed.
#[test]
fn a_text_with_a_marker_is_not_filed() {
    let mut all = Industry::new();
    all.put(&saying(request(1), "what does Blocked { mean?"));
    all.pass();
    all.later(DAY);
    all.pass();
    assert_eq!(all.port.filed(), []);
    let [Notice::Stopped(_, Stop::NotSent)] = all.notices()[..] else {
        panic!("{:?}", all.notices());
    };
}

/// A side that the site never tells of: a person hears of it.
#[test]
fn a_side_that_is_never_told_does_not_wait_unsaid() {
    let mut all = Industry::new();
    let facts = Op::CodeHost(CodeHostOp::Facts);
    all.port.faulty(|f| f.on(facts, Fault::Forbidden));
    all.put(&request(1));
    all.pass();
    all.later(DAY);
    all.pass();
    let [Notice::Stopped(_, Stop::NotSent)] = all.notices()[..] else {
        panic!("{:?}", all.notices());
    };
}

/// It is not taken for a request that is not there, and it ends no pass.
#[test]
fn a_message_that_does_not_read_holds_up_no_other() {
    for begun in [false, true] {
        let mut all = Industry::new();
        all.put(&request(1));
        if begun {
            let lost = Fault::TimeoutMaybe { applied: true };
            let file = Op::Tickets(TicketsOp::File);
            all.port.faulty(|f| f.on(file, lost).times(1));
            all.pass();
        }
        all.put(&request(2));
        let db = Connection::open(all.path()).unwrap();
        db.execute_batch("UPDATE message_puts SET fate = '\"new-word\"' WHERE id = 1")
            .unwrap();
        for _ in 0..3 {
            assert_eq!(all.pass().unread, [Unread::Write(1)]);
            all.later(1);
        }
        let filed = all.port.filed();
        let titles: Vec<_> = all
            .requests()
            .iter()
            .map(|r| r.asking.ticket.clone())
            .collect();
        assert_eq!(titles, [all.web.world.key(2)]);
        assert_eq!(filed.len(), 1 + usize::from(begun));
    }
}

/// It was refused before its ticket was read, and could not be told yet. Then
/// web was pointed at another repository: its ticket 1 asked nothing.
#[test]
fn a_refusal_is_told_to_the_ticket_that_asked_or_to_a_person() {
    let mut all = Industry::new();
    all.put(&request(1));
    all.inbox = None;
    let note = Op::Tickets(TicketsOp::Note);
    all.web.faulty(|f| f.on(note, Fault::Timeout));
    all.pass();
    all.pass();
    assert_eq!(all.web.site.calls(note), 1);
    all.web.world = another("acme/web");
    all.web.faulty(|f| f);
    for _ in 0..2 {
        all.later(DAY);
        all.pass();
    }
    assert_eq!(all.web.comments(1), Vec::<String>::new());
    let [Notice::Stopped(_, Stop::NotSent)] = all.notices()[..] else {
        panic!("{:?}", all.notices());
    };
}

/// Nothing was filed or written, and a person knows that it is over.
fn over_untouched(all: &Industry, id: messages::Id) {
    assert_eq!(all.port.filed(), []);
    assert_eq!(all.web.filed(), []);
    for side in [&all.web, &all.port] {
        assert_eq!(side.comments(1), Vec::<String>::new());
    }
    assert_eq!(all.fate(id), Fate::Dropped);
    assert_eq!(all.writes(), []);
    let notices = all.notices();
    assert_eq!(notices.last(), Some(&Notice::NoTicket), "{notices:?}");
}

/// web was private when it asked, and works on a public repository before
/// anybody read its ticket. The ticket that has the number there did not ask.
#[test]
fn a_factory_pointed_elsewhere_before_the_first_read_asks_nothing() {
    for policy in policies() {
        let mut all = Industry::of(Site::private, |port| port);
        all.policy = policy;
        let id = all.put(&request(1));
        all.web.world = another("acme/web");
        all.web.faulty(|f| f);
        all.pass();
        over_untouched(&all, id);
        // Also where no ticket has that number.
        let id = all.put(&request(2));
        all.web.world = Site::same_item().named("acme/pages");
        all.web.faulty(|f| f);
        all.pass();
        assert_eq!(all.port.filed(), []);
        assert_eq!(all.fate(id), Fate::Dropped);
        assert_eq!(all.writes(), []);
    }
}

/// Another ticket got the number while the request waited for its press.
#[test]
fn a_ticket_that_took_the_number_is_told_nothing() {
    let mut all = Industry::of(Site::private, |port| port);
    let id = all.put(&request(1));
    all.pass();
    assert_eq!(all.fate(id), Fate::Asks(Why::PrivateToPublic));
    let world = all.web.world.clone();
    assert!(world.move_ticket(&world.key(1), world.key(90)));
    let _ = world.ticket(1, |t| t.title("Of others"));
    all.later(DAY);
    all.pass();
    over_untouched(&all, id);
}

/// The sites could not be asked at the put. What is not known counts as
/// private, and only the person who presses says which ticket asked.
#[test]
fn a_side_unknown_at_the_put_waits_for_a_press() {
    // Of a receiver that was not read it is not known whether it may be told.
    for known in [[true, false], [false, false]] {
        let got = Industry::new().try_put(&request(1), known);
        let why = Refusal::SideNotRead;
        assert_eq!(got, Placed::Refused { why, tell: true }, "{known:?}");
    }
    let mut all = Industry::new();
    let Placed::New(id) = all.try_put(&request(1), [false, true]) else {
        panic!("it was not kept");
    };
    all.pass();
    assert_eq!(all.port.filed(), []);
    assert_eq!(all.fate(id), Fate::Asks(Why::PrivateToPublic));
    // It is pointed elsewhere after the press: that one did not ask.
    all.press(id, all.person());
    let web = std::mem::replace(&mut all.web.world, another("acme/pages"));
    all.web.faulty(|f| f);
    all.pass();
    assert_eq!(all.port.filed(), []);
    assert_eq!(all.web.comments(1), Vec::<String>::new());
    all.web.world = web;
    all.web.faulty(|f| f);
    all.later(DAY);
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
    assert_eq!(all.fate(id), Fate::Taken);
}

/// port works on another repository after the put, and again after the press.
#[test]
fn a_press_is_for_the_repository_that_was_shown() {
    let mut all = Industry::new();
    let id = all.put(&request(1));
    let point = |all: &mut Industry, to| {
        let was = std::mem::replace(&mut all.port.world, to);
        all.port.faulty(|f| f);
        was
    };
    let first = point(&mut all, another("acme/pier"));
    all.pass();
    assert_eq!(all.fate(id), Fate::Asks(Why::OtherRepository));
    all.press(id, all.person());
    let dock = another("acme/dock");
    dock.made_again();
    dock.made_again();
    point(&mut all, dock);
    all.pass();
    assert_eq!(all.port.filed(), []);
    assert_eq!(all.fate(id), Fate::Asks(Why::OtherRepository));
    // The one that it was put for needs nobody.
    point(&mut all, first);
    all.pass();
    assert_eq!(all.port.filed().len(), 1);
}

/// web and port change places, before anybody read the ticket, and between
/// the press and the write.
#[test]
fn two_factories_that_change_places_ask_nothing() {
    for pressed in [false, true] {
        let mut all = Industry::of(Site::private, |port| port);
        let id = all.put(&request(1));
        if pressed {
            all.pass();
            assert_eq!(all.fate(id), Fate::Asks(Why::PrivateToPublic));
            all.press(id, all.person());
        }
        std::mem::swap(&mut all.web.world, &mut all.port.world);
        all.web.faulty(|f| f);
        all.port.faulty(|f| f);
        all.pass();
        over_untouched(&all, id);
    }
}
