//! Whether a message goes, waits for a person or is refused.

use messages::{
    Agents, Body, DoneWhen, FactoryName, Id, Inbox, Item, Kind, Login, OnDone, Policy, Press,
    PrivateLine, Put, Receiver, Refusal, Request, RequestLimits, Rights, Sender, Sending, Side,
    Sides, TextSum, Verdict, Visibility, Why, may_cross, may_put, reaches, way,
};

use std::sync::LazyLock;

use tehas_ports::ProjectName;

use crate::support::{answer, factory, filed, note, person, request, senders, ticket};

const SIDES: [Option<Visibility>; 3] = [Some(Visibility::Public), Some(Visibility::Private), None];
const PUBLIC: Option<Visibility> = Some(Visibility::Public);
const PRIVATE: Option<Visibility> = Some(Visibility::Private);

/// All that `way` is given, held so that a test can change one thing. As it
/// is, everything is allowed: web may ask port, both are public, and a person
/// with every right pressed for this very text.
#[derive(Clone)]
struct Case {
    put: Put,
    inbox: Option<Inbox>,
    request: Option<Request>,
    from: Option<Visibility>,
    to: Option<Visibility>,
    /// The sender's when it was put. None: as it is now.
    was: Option<Option<Visibility>>,
    same_repository: bool,
    chain: Vec<FactoryName>,
    press: Option<Press>,
    sum: TextSum,
}

impl Case {
    fn sending(&self) -> Sending<'_> {
        Sending {
            put: &self.put,
            inbox: self.inbox.as_ref(),
            request: self.request.as_ref(),
            put_in: sides(self.was.unwrap_or(self.from), self.to),
            now: sides(self.from, self.to),
            same_repository: self.same_repository,
            chain: &self.chain,
            press: self.press.as_ref(),
            sum: &self.sum,
        }
    }

    fn way(&self, policy: &Policy) -> Verdict {
        way(&self.sending(), policy)
    }
}

fn side(project: &str, seen: Option<Visibility>) -> Side {
    Side {
        project: Some(Item {
            project: ProjectName::new(project),
            project_id: None,
            id: None,
        }),
        seen,
    }
}

/// web's side and port's, for each pair of what is seen of them.
fn sides(from: Option<Visibility>, to: Option<Visibility>) -> &'static Sides {
    static ALL: LazyLock<Vec<Sides>> = LazyLock::new(|| {
        let pair = |from, to| Sides {
            from: side("acme/web", from),
            to: side("acme/port", to),
        };
        let all = SIDES.into_iter();
        all.flat_map(|from| SIDES.map(|to| pair(from, to)))
            .collect()
    });
    let mut all = ALL.iter();
    all.find(|s| (s.from.seen, s.to.seen) == (from, to))
        .unwrap()
}

fn sum() -> TextSum {
    TextSum::of("A flag", "for the port")
}

fn press() -> Press {
    Press {
        by: Login::new("some-one").unwrap(),
        at: 1,
        sum: sum(),
        rights: Rights {
            approves_asking: Some(true),
            approves_asked: Some(true),
            reads_asked: Some(true),
        },
        // Of private words, to be read by everybody: it covers every pair.
        from: side("acme/web", PRIVATE),
        to: side("acme/port", PUBLIC),
    }
}

fn case(put: Put) -> Case {
    Case {
        put,
        inbox: Some(Inbox {
            from: vec![factory("web")],
            kinds: vec![Kind::Note, Kind::Request],
            express: false,
        }),
        request: Some(filed(1, &ticket("web", 1), &ticket("port", 5), &["web"])),
        from: PUBLIC,
        to: PUBLIC,
        was: None,
        same_repository: false,
        chain: vec![factory("web")],
        press: Some(press()),
        sum: sum(),
    }
}

/// `by` asks port for a change, for web's first ticket, and nobody pressed.
fn asks(by: Sender) -> Case {
    let mut request = request(by, &ticket("web", 1), "port");
    if let Body::Request { done, .. } = &mut request.body {
        *done = DoneWhen::Merged;
    }
    Case {
        press: None,
        ..case(request)
    }
}

fn agents() -> [Sender; 3] {
    [
        Sender::Cycle(ticket("web", 1)),
        Sender::Millwright(factory("web")),
        Sender::ProjectManager(factory("web")),
    ]
}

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
                all.push(Policy {
                    agents,
                    private,
                    done,
                    limits: RequestLimits { open: 3, a_day: 5 },
                });
            }
        }
    }
    all
}

/// The policy that asks a person for nothing it can go without.
const LOOSEST: Policy = Policy {
    agents: Agents::Alone,
    private: PrivateLine::AsWritten,
    done: OnDone::Release,
    limits: RequestLimits { open: 3, a_day: 5 },
};

/// The policy that asks a person for all it can.
const STRICTEST: Policy = Policy {
    agents: Agents::AfterPress,
    private: PrivateLine::EveryCrossingAsks,
    done: OnDone::Comment,
    limits: RequestLimits { open: 1, a_day: 1 },
};

/// Every message of these senders, kinds and receivers.
fn puts() -> Vec<Put> {
    let mut by = senders();
    by.push(Sender::ProjectManager(factory("port")));
    let to = [
        Receiver::Factory(factory("port")),
        Receiver::Factory(factory("web")),
        Receiver::Ticket(ticket("web", 1)),
        Receiver::Ticket(ticket("port", 5)),
        Receiver::ProgramManager,
        Receiver::Operator,
    ];
    let mut all = Vec::new();
    for by in by {
        for to in &to {
            for put in [
                note(by.clone(), "port", "the disk is at 99%"),
                asks(by.clone()).put,
                answer(by.clone(), &ticket("web", 1)),
            ] {
                all.push(Put {
                    to: to.clone(),
                    ..put
                });
            }
        }
    }
    all
}

/// The table of the rules, written out: who may say what to whom, when the
/// receiver lists web and every right is there. All else is refused.
fn in_the_table(put: &Put) -> bool {
    let port = factory("port");
    let to_port = put.to == Receiver::Factory(port.clone());
    let to_web = put.to == Receiver::Factory(factory("web"));
    let to_asking = put.to == Receiver::Ticket(ticket("web", 1));
    let to_operator = put.to == Receiver::Operator;
    let to_program = put.to == Receiver::ProgramManager;
    match (put.kind(), &put.by) {
        (Kind::Note, Sender::Cycle(_)) => to_port,
        (Kind::Note, Sender::Millwright(_)) => to_port || to_operator,
        // port's own manager: web lists nobody in this table.
        (Kind::Note, Sender::ProjectManager(f)) if *f == port => {
            to_port || to_operator || to_program
        }
        (Kind::Note, Sender::ProjectManager(_)) => to_port || to_web || to_operator || to_program,
        (Kind::Note, Sender::ProgramManager | Sender::Industry) => to_port || to_web || to_operator,
        (Kind::Note, Sender::Person { .. } | Sender::Operator) => to_port || to_web,
        (Kind::Request, Sender::ProjectManager(f)) if *f == port => false,
        (
            Kind::Request,
            Sender::Cycle(_)
            | Sender::Millwright(_)
            | Sender::ProjectManager(_)
            | Sender::Person { .. },
        ) => to_port,
        (Kind::Request, _) => false,
        (Kind::Answer, Sender::ProjectManager(f)) => to_asking && *f == port,
        (Kind::Answer, Sender::Person { .. } | Sender::Industry) => to_asking,
        (Kind::Answer, _) => false,
    }
}

#[test]
fn every_sender_kind_and_receiver_has_its_verdict() {
    let mut taken = 0;
    for put in puts() {
        let got = may_put(&case(put.clone()).sending());
        assert_eq!(got.is_ok(), in_the_table(&put), "{put:?}: {got:?}");
        taken += usize::from(got.is_ok());
    }
    assert_eq!(taken, 27);
}

#[test]
fn with_nothing_set_only_the_named_notes_and_answers_pass() {
    for put in puts() {
        let mut unset = case(put.clone());
        unset.inbox = None;
        let to_factory = matches!(put.to, Receiver::Factory(_));
        let named = matches!(
            put.by,
            Sender::Operator | Sender::Industry | Sender::ProgramManager
        );
        let want = in_the_table(&put) && (!to_factory || (named && put.kind() == Kind::Note));
        assert_eq!(may_put(&unset.sending()).is_ok(), want, "{put:?}");
    }
}

#[test]
fn a_factory_not_in_from_is_refused() {
    for by in agents().into_iter().chain([person()]) {
        let mut other = asks(by);
        other.press = Some(press());
        other.inbox.as_mut().unwrap().from = vec![factory("kit")];
        assert_eq!(may_put(&other.sending()), Err(Refusal::NotTaken));
    }
}

#[test]
fn a_kind_not_taken_is_refused() {
    for by in agents() {
        let mut no_requests = asks(by.clone());
        no_requests.inbox.as_mut().unwrap().kinds = vec![Kind::Note];
        assert_eq!(may_put(&no_requests.sending()), Err(Refusal::NotTaken));
        no_requests.put = note(by.clone(), "port", "the disk is at 99%");
        assert_eq!(may_put(&no_requests.sending()), Ok(()));
        no_requests.inbox.as_mut().unwrap().kinds = vec![Kind::Request];
        assert_eq!(may_put(&no_requests.sending()), Err(Refusal::NotTaken));
    }
}

#[test]
fn a_request_is_for_a_ticket_of_its_senders_own() {
    for by in agents().into_iter().chain([person()]) {
        for about in [None, Some(ticket("kit", 1)), Some(ticket("port", 1))] {
            let mut other = asks(by.clone());
            other.press = Some(press());
            other.put.about = about;
            assert_eq!(may_put(&other.sending()), Err(Refusal::NotTaken), "{by:?}");
        }
    }
    // A cycle's own ticket is the one it works on.
    let mut other = asks(Sender::Cycle(ticket("web", 2)));
    assert_eq!(may_put(&other.sending()), Err(Refusal::NotTaken));
    other.put.about = Some(ticket("web", 2));
    assert_eq!(may_put(&other.sending()), Ok(()));
}

#[test]
fn a_factory_does_not_ask_itself() {
    for by in agents().into_iter().chain([person()]) {
        let mut own = asks(by.clone());
        own.press = Some(press());
        own.put.to = Receiver::Factory(factory("web"));
        assert_eq!(may_put(&own.sending()), Err(Refusal::OwnFactory));
        // By another name, on the same repository.
        let mut same = asks(by);
        same.press = Some(press());
        same.same_repository = true;
        assert_eq!(may_put(&same.sending()), Err(Refusal::OwnFactory));
    }
}

#[test]
fn an_answer_for_another_request_is_refused() {
    let from_port = answer(Sender::ProjectManager(factory("port")), &ticket("web", 1));
    let answered = case(from_port);
    assert_eq!(may_put(&answered.sending()), Ok(()));
    let mut none = answered.clone();
    none.request = None;
    let mut other_id = answered.clone();
    other_id.request.as_mut().unwrap().id = Id(2);
    let mut other_ticket = answered.clone();
    other_ticket.request.as_mut().unwrap().asking = ticket("web", 2);
    let mut other_factory = answered.clone();
    other_factory.request.as_mut().unwrap().to = factory("kit");
    let mut over = answered;
    over.request.as_mut().unwrap().state = messages::State::Declined;
    for refused in [none, other_id, other_ticket, other_factory, over] {
        assert_eq!(may_put(&refused.sending()), Err(Refusal::NotTaken));
    }
}

#[test]
fn a_request_done_when_released_has_nothing_to_read_it_yet() {
    let mut released = asks(Sender::Millwright(factory("web")));
    released.put = request(released.put.by.clone(), &ticket("web", 1), "port");
    assert_eq!(may_put(&released.sending()), Err(Refusal::NoReleaseYet));
}

/// Each right that a person's message or press hangs on, false or not read.
#[test]
fn a_right_not_read_is_no_right() {
    type Right = fn(&mut Rights) -> &mut Option<bool>;
    let approves_asking: Right = |r| &mut r.approves_asking;
    let approves_asked: Right = |r| &mut r.approves_asked;
    let reads_asked: Right = |r| &mut r.reads_asked;
    let their_note = note(person(), "port", "the disk is at 99%");
    let their_answer = answer(person(), &ticket("web", 1));
    let agent = Sender::Millwright(factory("web"));
    for (put, needs) in [
        (asks(person()).put, vec![approves_asking, reads_asked]),
        (their_note, vec![approves_asked]),
        (their_answer, vec![approves_asked]),
        (asks(agent).put, vec![approves_asking, reads_asked]),
    ] {
        let by_agent = put.by != person();
        for right in [approves_asking, approves_asked, reads_asked] {
            for value in [Some(false), None] {
                let mut less = case(put.clone());
                *right(&mut less.press.as_mut().unwrap().rights) = value;
                let got = less.way(&STRICTEST);
                let needed = needs.iter().any(|n| {
                    let mut probe = Rights::default();
                    *n(&mut probe) = Some(true);
                    *right(&mut probe) == Some(true)
                });
                let want = match (needed, by_agent) {
                    (false, _) => Verdict::Take,
                    (true, true) => Verdict::AskPerson(Why::AgentsAsk),
                    (true, false) => Verdict::Refuse(Refusal::NotTaken),
                };
                assert_eq!(got, want, "{put:?} {value:?}");
            }
        }
    }
}

#[test]
fn a_persons_message_needs_their_own_press() {
    let mut other = case(asks(person()).put);
    assert_eq!(other.way(&LOOSEST), Verdict::Take);
    other.press.as_mut().unwrap().by = Login::new("some-two").unwrap();
    assert_eq!(other.way(&LOOSEST), Verdict::Refuse(Refusal::NotTaken));
    other.press = None;
    assert_eq!(other.way(&LOOSEST), Verdict::Refuse(Refusal::NotTaken));
}

/// `some-one[bot]` is an app, and `some-one` a person.
#[test]
fn an_app_has_nothing_of_the_person_of_its_name() {
    let app = || Login::new("some-one[bot]").unwrap();
    let no = Verdict::Refuse(Refusal::NotTaken);
    let by_app = Sender::Person {
        login: app(),
        at: factory("web"),
    };
    for put in [
        asks(person()).put,
        note(person(), "port", "x"),
        answer(person(), &ticket("web", 1)),
    ] {
        // It presses for what the person put, or puts it itself.
        let mut pressed = case(put.clone());
        assert_eq!(pressed.way(&LOOSEST), Verdict::Take, "{put:?}");
        pressed.press.as_mut().unwrap().by = app();
        assert_eq!(pressed.way(&LOOSEST), no, "{put:?}");
        let mut own = case(Put {
            by: by_app.clone(),
            ..put
        });
        assert_eq!(reaches(&own.sending()).said(), &Err(Refusal::NotTaken));
        assert_eq!(own.way(&LOOSEST), no);
        own.press.as_mut().unwrap().by = app();
        assert_eq!(own.way(&LOOSEST), no);
    }
    // Nor does its press let an agent's request go.
    let mut agents = case(asks(Sender::Millwright(factory("web"))).put);
    assert_eq!(agents.way(&STRICTEST), Verdict::Take);
    agents.press.as_mut().unwrap().by = app();
    let ask = Verdict::AskPerson(Why::AgentsAsk);
    assert_eq!(agents.way(&STRICTEST), ask);
}

#[test]
fn each_pair_of_visibilities_has_its_verdict() {
    let agent = Sender::Millwright(factory("web"));
    let ask = Verdict::AskPerson(Why::PrivateToPublic);
    let no = Verdict::Refuse(Refusal::NotTaken);
    let unread = Verdict::Refuse(Refusal::SideNotRead);
    let go = Verdict::Take;
    // By the sender's side and then the receiver's: public, private, not read.
    let requests = [
        [&go, &no, &unread],
        [&ask, &go, &ask],
        [&ask, &unread, &unread],
    ];
    let notes = [
        [&go, &no, &unread],
        [&no, &go, &unread],
        [&unread, &unread, &unread],
    ];
    let answers = [
        [&go, &go, &go],
        [&no, &go, &unread],
        [&unread, &go, &unread],
    ];
    let their_answers = [[&go, &go, &go], [&ask, &go, &ask], [&ask, &go, &ask]];
    for (kind, by, table) in [
        (Kind::Request, &agent, requests),
        (Kind::Request, &person(), requests),
        (Kind::Note, &agent, notes),
        (Kind::Note, &person(), requests),
        (Kind::Answer, &agent, answers),
        (Kind::Answer, &person(), their_answers),
        (Kind::Note, &Sender::ProgramManager, notes),
        (Kind::Note, &Sender::Industry, [[&go; 3]; 3]),
        (Kind::Answer, &Sender::Industry, [[&go; 3]; 3]),
        (Kind::Note, &Sender::Operator, [[&go; 3]; 3]),
    ] {
        for (from, row) in SIDES.iter().zip(table) {
            for (to, want) in SIDES.iter().zip(row) {
                assert_eq!(
                    may_cross(kind, by, *from, *to),
                    *want,
                    "{kind:?} {by:?} {from:?} {to:?}"
                );
            }
        }
    }
}

fn strictness(v: &Verdict) -> u8 {
    match v {
        Verdict::Take => 0,
        Verdict::AskPerson(_) => 1,
        Verdict::Refuse(_) => 2,
    }
}

/// Over every message, press, policy and side: with a side not read the
/// verdict is as strict as the strictest that side could bring.
#[test]
fn an_unknown_side_never_loosens() {
    let both = |side: Option<Visibility>| match side {
        None => vec![PUBLIC, PRIVATE],
        read => vec![read],
    };
    for put in puts() {
        let mut presses = vec![None];
        for (from, to) in SIDES.into_iter().flat_map(|f| SIDES.map(|t| (f, t))) {
            presses.push(Some(Press {
                from: side("acme/web", from),
                to: side("acme/port", to),
                ..press()
            }));
        }
        for press in presses {
            for policy in policies() {
                for from in SIDES {
                    for to in SIDES {
                        let at = |from, to| {
                            let one = Case {
                                from,
                                to,
                                press: press.clone(),
                                ..case(put.clone())
                            };
                            one.way(&policy)
                        };
                        let got = at(from, to);
                        let could: Vec<_> = both(from)
                            .into_iter()
                            .flat_map(|f| both(to).into_iter().map(move |t| (f, t)))
                            .map(|(f, t)| at(f, t))
                            .collect();
                        let most = could.iter().map(strictness).max().unwrap();
                        assert!(strictness(&got) >= most, "{put:?} {from:?} {to:?}: {got:?}");
                        // What a second reading may turn is not called refused.
                        if got == Verdict::Refuse(Refusal::NotTaken) {
                            assert_eq!(could.iter().map(strictness).min(), Some(2), "{put:?}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn private_to_public_asks_under_every_policy() {
    for policy in policies() {
        for by in agents() {
            let mut crossing = asks(by);
            crossing.from = PRIVATE;
            let asked = Verdict::AskPerson(Why::PrivateToPublic);
            assert_eq!(crossing.way(&policy), asked);
            crossing.press = Some(press());
            assert_eq!(crossing.way(&policy), Verdict::Take);
        }
    }
}

#[test]
fn a_press_does_not_open_public_to_private() {
    for policy in policies() {
        for by in agents().into_iter().chain([person()]) {
            let mut crossing = asks(by);
            crossing.press = Some(press());
            crossing.to = PRIVATE;
            assert_eq!(crossing.way(&policy), Verdict::Refuse(Refusal::NotTaken));
        }
    }
}

/// A person's own message among them: what they pressed for is what goes.
#[test]
fn a_changed_text_needs_a_new_press() {
    for by in agents().into_iter().chain([person()]) {
        for from in [PUBLIC, PRIVATE] {
            let mut changed = asks(by.clone());
            changed.from = from;
            changed.press = Some(press());
            assert_eq!(changed.way(&STRICTEST), Verdict::Take, "{by:?}");
            changed.sum = TextSum::of("A flag", "for the port, and one more");
            let got = changed.way(&STRICTEST);
            assert!(matches!(got, Verdict::AskPerson(_)), "{by:?}: {got:?}");
        }
    }
}

/// Every pair of sides at the press and now, for a person's note and for
/// every sender's request. A side not known now could be the worse one, and
/// a receiver that was shown as not known was pressed for as a public one.
#[test]
fn a_press_counts_only_for_the_visibility_it_was_given_for() {
    let mut puts = vec![note(person(), "port", "the disk is at 99%")];
    puts.extend(agents().map(|by| asks(by).put));
    puts.push(asks(person()).put);
    for put in puts {
        for from in SIDES {
            for to in SIDES {
                for shown_from in SIDES {
                    for shown_to in SIDES {
                        let one = Case {
                            from,
                            to,
                            press: Some(Press {
                                from: side("acme/web", shown_from),
                                to: side("acme/port", shown_to),
                                ..press()
                            }),
                            ..case(put.clone())
                        };
                        let got = one.way(&STRICTEST);
                        if matches!(may_cross(put.kind(), &put.by, from, to), Verdict::Refuse(_)) {
                            assert!(matches!(got, Verdict::Refuse(_)));
                            continue;
                        }
                        let words = from == PUBLIC || shown_from == PRIVATE;
                        let readers = to == PRIVATE || shown_to != PRIVATE;
                        assert_eq!(
                            got == Verdict::Take,
                            words && readers,
                            "{put:?} {shown_from:?} {shown_to:?}, now {from:?} {to:?}: {got:?}"
                        );
                    }
                }
            }
        }
    }
    // The one that was found: private to private, and then it is public.
    let mut opened = case(note(person(), "port", "the disk is at 99%"));
    (opened.from, opened.to) = (PRIVATE, PRIVATE);
    opened.press.as_mut().unwrap().to.seen = PRIVATE;
    assert_eq!(opened.way(&LOOSEST), Verdict::Take);
    opened.to = PUBLIC;
    let asked = Verdict::AskPerson(Why::PrivateToPublic);
    assert_eq!(opened.way(&LOOSEST), asked);
}

/// What stays in one factory is shown to nobody else.
#[test]
fn a_note_in_ones_own_factory_asks_nothing_of_its_sides() {
    let mut own = case(note(person(), "web", "the disk is at 99%"));
    (own.from, own.to) = (None, None);
    let press = own.press.as_mut().unwrap();
    (press.from.seen, press.to.seen) = (None, PRIVATE);
    assert_eq!(own.way(&STRICTEST), Verdict::Take);
}

#[test]
fn an_agents_request_waits_for_a_press_where_the_policy_says_so() {
    for by in agents() {
        let mut asked = asks(by.clone());
        let waits = Verdict::AskPerson(Why::AgentsAsk);
        assert_eq!(asked.way(&STRICTEST), waits);
        assert_eq!(asked.way(&LOOSEST), Verdict::Take);
        // The owner's answer opens nothing that is not listed.
        asked.inbox = None;
        assert_eq!(asked.way(&LOOSEST), Verdict::Refuse(Refusal::NotTaken));
        // A note asks for no work.
        let noted = Case {
            press: None,
            ..case(note(by, "port", "the disk is at 99%"))
        };
        assert_eq!(noted.way(&STRICTEST), Verdict::Take);
    }
}

#[test]
fn a_private_side_asks_where_the_policy_says_so() {
    let asks_too = Policy {
        agents: Agents::Alone,
        ..STRICTEST
    };
    for put in [
        asks(agents()[1].clone()).put,
        note(agents()[1].clone(), "port", "the disk is at 99%"),
    ] {
        let mut private = Case {
            press: None,
            from: PRIVATE,
            to: PRIVATE,
            was: None,
            ..case(put)
        };
        let waits = Verdict::AskPerson(Why::PrivateSide);
        assert_eq!(private.way(&asks_too), waits);
        assert_eq!(private.way(&LOOSEST), Verdict::Take);
        private.press = Some(press());
        assert_eq!(private.way(&asks_too), Verdict::Take);
    }
    // What stays in its own factory crosses nothing.
    let own = Case {
        press: None,
        from: None,
        to: None,
        was: None,
        ..case(note(agents()[2].clone(), "web", "a note to myself"))
    };
    assert_eq!(own.way(&STRICTEST), Verdict::Take);
}

#[test]
fn a_request_that_comes_back_waits_for_a_press() {
    let mut back = asks(agents()[1].clone());
    back.chain = vec![factory("port"), factory("web")];
    assert_eq!(back.way(&LOOSEST), Verdict::AskPerson(Why::ComesBack));
    back.press = Some(press());
    assert_eq!(back.way(&LOOSEST), Verdict::Take);
    // A note has no chain.
    back.put = note(agents()[1].clone(), "port", "the disk is at 99%");
    back.press = None;
    assert_eq!(back.way(&LOOSEST), Verdict::Take);
}

#[test]
fn no_policy_is_stricter_than_the_strictest() {
    for put in puts() {
        for from in SIDES {
            for to in SIDES {
                for press in [None, Some(press())] {
                    let one = Case {
                        from,
                        to,
                        press,
                        ..case(put.clone())
                    };
                    let strictest = strictness(&one.way(&STRICTEST));
                    for policy in policies() {
                        assert!(strictness(&one.way(&policy)) <= strictest, "{put:?}");
                    }
                }
            }
        }
    }
}

#[test]
fn a_sum_is_of_one_title_and_one_body() {
    let sum = TextSum::of("A flag", "for the port");
    assert_eq!(sum, TextSum::of("A flag", "for the port"));
    for (title, body) in [
        ("A flag", "for the port."),
        ("A flag.", "for the port"),
        ("A flagf", "or the port"),
        ("A flag\nfor the port", ""),
        ("", "A flag\nfor the port"),
    ] {
        assert_ne!(sum, TextSum::of(title, body), "{title:?} {body:?}");
    }
    // The end of a title is never the start of a body.
    assert_ne!(TextSum::of("a", "b\nc"), TextSum::of("a\nb", "c"));
    assert_eq!(TextSum::kept(sum.sha256().clone()), sum);
}

/// Each answer that the owner gave, and the careful value of the others.
#[test]
fn the_owners_answers_are_these() {
    let answers = Policy {
        agents: Agents::Alone,
        private: PrivateLine::RequestsAsWritten,
        done: OnDone::Comment,
        limits: RequestLimits { open: 1, a_day: 1 },
    };
    assert_eq!(Policy::OWNER_ANSWERS, answers);
}

/// By the sender's side and then the receiver's: public, private, not read.
#[test]
fn by_the_owners_answers_only_a_private_request_to_a_public_side_waits() {
    let ask = Verdict::AskPerson(Why::PrivateToPublic);
    let no = Verdict::Refuse(Refusal::NotTaken);
    let unread = Verdict::Refuse(Refusal::SideNotRead);
    let go = Verdict::Take;
    let table = [
        [&go, &no, &unread],
        [&ask, &go, &ask],
        [&ask, &unread, &unread],
    ];
    for by in agents() {
        for (from, row) in SIDES.iter().zip(table) {
            for (to, want) in SIDES.iter().zip(row) {
                let mut one = asks(by.clone());
                (one.from, one.to) = (*from, *to);
                let got = one.way(&Policy::OWNER_ANSWERS);
                assert_eq!(got, *want, "{by:?} {from:?} {to:?}");
            }
        }
    }
}

/// The owner answered for requests. Between two private sides an agent's
/// note or answer still asks.
#[test]
fn the_owners_answer_opens_no_note() {
    let waits = Verdict::AskPerson(Why::PrivateSide);
    let port = Sender::ProjectManager(factory("port"));
    let mut puts = vec![answer(port, &ticket("web", 1))];
    puts.extend(agents().map(|by| note(by, "port", "the disk is at 99%")));
    for put in puts {
        let mut one = Case {
            press: None,
            from: PRIVATE,
            to: PRIVATE,
            was: None,
            ..case(put)
        };
        assert_eq!(one.way(&Policy::OWNER_ANSWERS), waits, "{:?}", one.put);
        (one.from, one.to) = (PUBLIC, PUBLIC);
        assert_eq!(one.way(&Policy::OWNER_ANSWERS), Verdict::Take);
    }
}

/// What holds for a request that goes alone, whatever the policy.
#[test]
fn no_policy_lets_a_request_past_the_rules() {
    let not_taken = Verdict::Refuse(Refusal::NotTaken);
    for policy in policies() {
        for by in agents() {
            // Who may send, and what.
            let mut other = asks(by.clone());
            other.inbox.as_mut().unwrap().from.clear();
            assert_eq!(other.way(&policy), not_taken);
            let mut other = asks(by.clone());
            other.inbox.as_mut().unwrap().kinds = vec![Kind::Note];
            assert_eq!(other.way(&policy), not_taken);
            // A circle, and a chain that is too long.
            let mut back = asks(by.clone());
            back.chain = vec![factory("port"), factory("web")];
            assert_eq!(back.way(&policy), Verdict::AskPerson(Why::ComesBack));
            back.chain = ["a", "b", "web"].map(factory).to_vec();
            assert_eq!(back.way(&policy), Verdict::AskPerson(Why::LongChain));
            // A receiver that may be public, and words that may be private.
            for from in [PRIVATE, None] {
                for to in [PUBLIC, None] {
                    let mut crossing = asks(by.clone());
                    (crossing.from, crossing.to) = (from, to);
                    assert_ne!(crossing.way(&policy), Verdict::Take);
                    // The person saw another text.
                    crossing.press = Some(Press {
                        sum: TextSum::of("A flag", "for something else"),
                        ..press()
                    });
                    assert_ne!(crossing.way(&policy), Verdict::Take);
                }
            }
        }
        for by in agents().into_iter().chain([person()]) {
            let mut crossing = asks(by);
            crossing.to = PRIVATE;
            crossing.press = Some(press());
            assert_eq!(crossing.way(&policy), not_taken);
        }
    }
}

/// Every side at the put, now and at the press: words that were not public at
/// the put, or that nobody knew to be, stand on a public one after a press
/// for a private side only.
#[test]
fn words_keep_the_side_they_were_put_in() {
    for by in agents().into_iter().chain([person()]) {
        for (was, from) in SIDES.into_iter().flat_map(|w| SIDES.map(|f| (w, f))) {
            for to in [PUBLIC, None] {
                let mut one = Case {
                    was: Some(was),
                    from,
                    to,
                    press: None,
                    ..asks(by.clone())
                };
                let open = (was, from, to) == (PUBLIC, PUBLIC, PUBLIC);
                let agent = !matches!(by, Sender::Person { .. });
                let alone = one.way(&LOOSEST) == Verdict::Take;
                assert_eq!(alone, open && agent, "{by:?} {was:?} {from:?} {to:?}");
                if to != PUBLIC {
                    continue;
                }
                let words_public = (was, from) == (PUBLIC, PUBLIC);
                for shown in SIDES {
                    let mut given = press();
                    given.from.seen = shown;
                    one.press = Some(given);
                    let goes = one.way(&LOOSEST) == Verdict::Take;
                    let want = shown == PRIVATE || words_public;
                    assert_eq!(goes, want, "{by:?} {was:?} {from:?}, shown {shown:?}");
                }
            }
        }
    }
}

/// A factory that works on another repository now than at the put waits for a
/// person, and a press counts for the two repositories it was given for.
#[test]
fn another_repository_waits_for_a_press_of_its_own() {
    let was = sides(PUBLIC, PUBLIC);
    let asks_person = Verdict::AskPerson(Why::OtherRepository);
    let of = |put_in: &Sides, now: &Sides, press: Option<Press>| {
        let one = Case {
            press,
            ..asks(agents()[0].clone())
        };
        let sending = Sending {
            put_in,
            now,
            ..one.sending()
        };
        way(&sending, &LOOSEST)
    };
    assert_eq!(of(was, was, None), Verdict::Take);
    let other = |project| {
        [
            side(project, PUBLIC),
            Side {
                project: None,
                seen: PUBLIC,
            },
        ]
    };
    let changed = |from: Side, to: Side| Sides { from, to };
    let mut all: Vec<Sides> = other("acme/pier")
        .map(|to| changed(was.from.clone(), to))
        .into();
    all.extend(other("acme/pages").map(|from| changed(from, was.to.clone())));
    // The two changed places.
    all.push(changed(was.to.clone(), was.from.clone()));
    for now in &all {
        assert_eq!(of(was, now, None), asks_person, "{now:?}");
        assert_eq!(of(now, was, None), asks_person, "{now:?}");
        // It was given for the two that were there before.
        assert_eq!(of(was, now, Some(press())), asks_person, "{now:?}");
        let mut own = press();
        own.from.project.clone_from(&now.from.project);
        own.to.project.clone_from(&now.to.project);
        let known = now.from.project.is_some() && now.to.project.is_some();
        let goes = of(was, now, Some(own)) == Verdict::Take;
        assert_eq!(goes, known, "{now:?}");
    }
}
