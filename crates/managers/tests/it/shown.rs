//! What a page gets of the question that waits.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use managers::{
    About, Action, Also, Asking, Audience, By, Did, Manager, Matter, MatterNo, Question,
    QuestionNo, Reads, Record, RecordNo, Rights, Shown, Subject, Unread, factories, may_read,
    readable, readable_record, shown,
};
use messages::{Asker, DoneWhen, FactoryName, Id, Item, Login, Request, TicketRef};
use tehas_ports::{At, KeyText, ProjectName, TicketKey};

use crate::support::{
    factory, matter, on_change, on_order, on_plan, on_ticket, person, project, record, ticket,
};

/// The question `n` of the manager of `web`, about [`of_web`], which two
/// tickets of `web` wait for.
fn question(n: u64) -> Question {
    Question {
        no: number(n),
        about: About::Matter(MatterNo::new(1).unwrap()),
        to: Audience::Factory(factory("web")),
        from: Some(project("web")),
        ask: "Accept the request in #41?".into(),
        choices: ["Yes", "No"].map(String::from).into(),
        recommend: 1,
        agrees: Some(0),
        reason: "Two tickets wait for it.".into(),
        blocks: [ticket("web", 41), ticket("web", 7)].into(),
        asked: At::new(n as i64),
        shown: None,
        ended: None,
    }
}

fn asking<'a>(q: &'a Question, matter: Option<&'a Matter>) -> Asking<'a> {
    Asking {
        question: q,
        matter,
        also: None,
    }
}

fn of_web() -> Matter {
    matter(Action::AcceptRequest, on_ticket("A title", "Words."))
}

fn login(text: &str) -> Login {
    Login::new(text).unwrap()
}

fn number(n: u64) -> QuestionNo {
    QuestionNo::new(n).unwrap()
}

fn names(names: &[&str]) -> BTreeSet<FactoryName> {
    names.iter().map(|n| factory(n)).collect()
}

fn reads(of: &[(&str, Reads)]) -> BTreeMap<FactoryName, Reads> {
    of.iter().map(|(n, r)| (factory(n), *r)).collect()
}

/// What alice, who approves the work of web, gets of web's questions.
fn see(open: &[Asking<'_>], of: &[(&str, Reads)]) -> Shown {
    let web = Audience::Factory(factory("web"));
    see_as(open, &web, &[], of, true)
}

fn see_as(
    open: &[Asking<'_>],
    to: &Audience,
    aside: &[u64],
    of: &[(&str, Reads)],
    approves: bool,
) -> Shown {
    let aside: HashSet<QuestionNo> = aside.iter().map(|n| number(*n)).collect();
    let rights = Rights {
        approves: [(factory("web"), approves)].into(),
        industry: Some(approves),
    };
    let alice = Login::new("alice").unwrap();
    shown(open, to, &aside, &reads(of), &alice, &rights)
}

/// The number of the question and the count.
fn first(of: &Shown) -> (Option<u64>, usize) {
    (of.question.as_ref().map(|q| q.no), of.waiting)
}

#[test]
fn what_is_set_aside_does_not_wait() {
    let web = Audience::Factory(factory("web"));
    let mut open: Vec<Question> = (1..=5).map(question).collect();
    open[3].to = Audience::Industry;
    open[4].ended = Some(At::new(9));
    // The one that was shown is set aside too, as any other.
    open[0].shown = Some(At::new(6));
    let m = of_web();
    let open: Vec<Asking<'_>> = open.iter().map(|q| asking(q, Some(&m))).collect();
    let of = |aside: &[u64], to: &Audience| {
        first(&see_as(&open, to, aside, &[("web", Reads::Yes)], true))
    };
    assert_eq!(of(&[], &web), (Some(1), 3));
    assert_eq!(of(&[1], &web), (Some(2), 2));
    assert_eq!(of(&[1, 2, 4], &web), (Some(3), 1));
    assert_eq!(of(&[1, 2, 3], &web), (None, 0));
    assert_eq!(of(&[1], &Audience::Industry), (Some(4), 1));
    let port = Audience::Factory(factory("port"));
    assert_eq!(of(&[], &port), (None, 0));
}

/// A question that names no factory by itself.
fn bare() -> Question {
    let mut q = question(1);
    q.to = Audience::Industry;
    q.from = None;
    q.blocks.clear();
    q
}

/// A matter of the program manager on `on`: it has no factory of its own.
fn of_program(on: Subject) -> Matter {
    let mut m = matter(Action::OrderBetween, on);
    m.manager = Manager::Program;
    m
}

fn refused(by: &str) -> About {
    About::Refused {
        by: ticket(by, 1),
        record: RecordNo::new(1).unwrap(),
    }
}

#[test]
fn every_factory_a_question_names_is_asked() {
    let m = of_program(on_ticket("A title", "Words."));
    let of = |change: &dyn Fn(&mut Question)| {
        let mut q = bare();
        change(&mut q);
        factories(&asking(&q, Some(&m))).unwrap()
    };
    assert_eq!(of(&|_| {}), names(&["web"]));
    assert_eq!(of(&|q| q.from = Some(Manager::Program)), names(&["web"]));
    let from = |q: &mut Question| q.from = Some(project("a"));
    assert_eq!(of(&from), names(&["a", "web"]));
    let to = |q: &mut Question| q.to = Audience::Factory(factory("b"));
    assert_eq!(of(&to), names(&["b", "web"]));
    let blocks = |q: &mut Question| q.blocks = [ticket("c", 1), ticket("d", 2)].into();
    assert_eq!(of(&blocks), names(&["c", "d", "web"]));

    // Each subject's own factory, under a manager that has none.
    let q = bare();
    let on = |on: Subject| factories(&asking(&q, Some(&of_program(on)))).unwrap();
    let mut order = on_order();
    if let Subject::Order { factory: f, .. } = &mut order {
        *f = factory("port");
    }
    assert_eq!(on(order), names(&["port"]));
    let mut change = on_change("abcdef1");
    if let Subject::Change { factory: f, .. } = &mut change {
        *f = factory("port");
    }
    assert_eq!(on(change), names(&["port"]));
    let mode = Subject::Mode {
        manager: project("port"),
        action: Action::OrderFactory,
    };
    assert_eq!(on(mode), names(&["port"]));
    let mut other = of_program(on_ticket("A title", "Words."));
    other.manager = project("port");
    let got = factories(&asking(&q, Some(&other))).unwrap();
    assert_eq!(got, names(&["port", "web"]));
}

/// The request 1, for which `api` asks `port`, after `app` asked `api`.
fn request() -> Request {
    Request {
        id: Id(1),
        asking: ticket("api", 3),
        asker: Asker {
            item: item("acme/api"),
            seen: 0,
        },
        to: factory("port"),
        issue: ticket("port", 9).ticket,
        item: item("acme/port"),
        done: DoneWhen::Merged,
        through: ["app", "api"].map(factory).into(),
        state: messages::State::Sent,
        since: 0,
        opened: 0,
        followed: false,
        told: false,
        unclear: 0,
    }
}

/// The site's item for `project`, with no lasting id read.
fn item(project: &str) -> Item {
    Item {
        project: ProjectName::new(project),
        project_id: None,
        id: None,
    }
}

/// The record 1 of a person, on a ticket of `web`, which the manager of `port`
/// proposed.
fn told(on: Subject) -> Record {
    let did = Did::Action(Action::AcceptRequest);
    let mut r = record(1, person("alice"), did, on);
    r.proposed_by = Some(project("port"));
    r
}

/// The factories of a bare question about `about`.
fn of(about: &About, matter: Option<&Matter>, also: Option<Also<'_>>) -> Named {
    let mut q = bare();
    q.about = about.clone();
    factories(&Asking {
        question: &q,
        matter,
        also,
    })
}

type Named = Result<BTreeSet<FactoryName>, Unread>;

fn the_matter() -> About {
    About::Matter(MatterNo::new(1).unwrap())
}

#[test]
fn a_request_names_all_it_came_through() {
    let about = About::Overdue(Id(1));
    let mut r = request();
    let got = of(&about, None, Some(Also::Request(&r)));
    assert_eq!(got, Ok(names(&["api", "app", "port"])));
    // The way it came may be left out, and who asks not.
    r.through.clear();
    let got = of(&about, None, Some(Also::Request(&r)));
    assert_eq!(got, Ok(names(&["api", "port"])));
    // Another one's factories say nothing of this one.
    r.id = Id(2);
    assert_eq!(of(&about, None, Some(Also::Request(&r))), Err(Unread));
}

#[test]
fn a_record_names_its_subject_and_its_managers() {
    let on = || on_ticket("A title", "Words.");
    let about = refused("api");
    let mut r = told(on());
    let got = of(&about, None, Some(Also::Record(&r)));
    assert_eq!(got, Ok(names(&["api", "port", "web"])));
    r.proposed_by = None;
    r.by = By::Manager(project("app"));
    let got = of(&about, None, Some(Also::Record(&r)));
    assert_eq!(got, Ok(names(&["api", "app", "web"])));
    r.no = RecordNo::new(2).unwrap();
    assert_eq!(of(&about, None, Some(Also::Record(&r))), Err(Unread));
}

/// The record holds only a sum of a plan, and a number of another question.
#[test]
fn a_record_on_a_plan_needs_the_plans_factories() {
    let about = refused("api");
    let (plan, none) = (names(&["shop"]), names(&[]));
    for on in [on_plan(), Subject::About(About::Rounds(Id(4)))] {
        let mut r = told(on);
        assert_eq!(of(&about, None, Some(Also::Record(&r))), Err(Unread));
        let got = of(&about, None, Some(Also::RecordOn(&r, &none)));
        assert_eq!(got, Err(Unread));
        let got = of(&about, None, Some(Also::RecordOn(&r, &plan)));
        assert_eq!(got, Ok(names(&["api", "port", "shop"])));
        r.no = RecordNo::new(2).unwrap();
        let got = of(&about, None, Some(Also::RecordOn(&r, &plan)));
        assert_eq!(got, Err(Unread));
    }
    let r = told(Subject::About(refused("app")));
    let got = of(&about, None, Some(Also::RecordOn(&r, &plan)));
    assert_eq!(got, Ok(names(&["api", "app", "port", "shop"])));
}

/// Each question with each thing: only its own kind says what it names.
#[test]
fn a_thing_of_another_kind_is_not_taken() {
    let ticket_matter = of_program(on_ticket("A title", "Words."));
    // It has a factory of its own, which does not make up for the plan's.
    let mut plan_matter = of_program(on_plan());
    plan_matter.manager = project("web");
    let (r, on_web, on_a_plan) = (
        request(),
        told(on_ticket("A title", "Words.")),
        told(on_plan()),
    );
    let set = names(&["port"]);
    let things = [
        None,
        Some(Also::Request(&r)),
        Some(Also::Record(&on_web)),
        Some(Also::RecordOn(&on_a_plan, &set)),
        Some(Also::RecordOn(&on_web, &set)),
        Some(Also::Named(&set)),
    ];
    for (about, matter, own) in [
        (the_matter(), Some(&ticket_matter), &[0][..]),
        (the_matter(), Some(&plan_matter), &[5]),
        (About::Overdue(Id(1)), None, &[1]),
        (refused("web"), None, &[2, 3]),
        (About::Rounds(Id(1)), None, &[5]),
        // A matter that the question is not about.
        (About::Overdue(Id(1)), Some(&ticket_matter), &[]),
        (refused("web"), Some(&ticket_matter), &[]),
        (About::Rounds(Id(1)), Some(&ticket_matter), &[]),
    ] {
        for (n, also) in things.into_iter().enumerate() {
            let got = of(&about, matter, also);
            assert_eq!(got.is_ok(), own.contains(&n), "{about:?} {also:?}");
        }
    }
    let none = names(&[]);
    let named = Some(Also::Named(&none));
    assert_eq!(of(&About::Rounds(Id(1)), None, named), Err(Unread));
    assert_eq!(of(&the_matter(), Some(&plan_matter), named), Err(Unread));
}

/// `port` asks `web`, and the question stands on `web`'s list.
#[test]
fn a_request_of_another_factory_needs_both() {
    let mut q = question(1);
    q.about = About::Overdue(Id(1));
    let mut r = request();
    (r.asking, r.to) = (ticket("port", 3), factory("web"));
    r.through = vec![factory("port")];
    let asking = Asking {
        question: &q,
        matter: None,
        also: Some(Also::Request(&r)),
    };
    let of = |port| may_read(&asking, &reads(&[("web", Reads::Yes), ("port", port)]));
    assert!(of(Reads::Yes) && !of(Reads::No) && !of(Reads::Unread));
}

/// A question that names no factory is one the caller read too little of.
#[test]
fn a_question_of_no_known_factory_is_not_shown() {
    let q = bare();
    let on = Subject::Mode {
        manager: Manager::Program,
        action: Action::OrderBetween,
    };
    let m = of_program(on);
    assert_eq!(factories(&asking(&q, Some(&m))), Err(Unread));
    assert!(!may_read(&asking(&q, Some(&m)), &reads(&[])));
}

/// The count tells no more than the questions would.
#[test]
fn only_what_may_be_read_is_counted() {
    let mut open: Vec<Question> = (1..=4).map(question).collect();
    open[1].blocks.insert(ticket("port", 1));
    open[2].blocks.insert(ticket("gone", 1));
    open[3].about = About::Overdue(Id(1));
    let m = of_web();
    let mut request = request();
    (request.asking, request.to) = (ticket("web", 3), factory("web"));
    request.through.clear();
    let mut asked: Vec<Asking<'_>> = open.iter().map(|q| asking(q, Some(&m))).collect();
    asked[3].matter = None;
    let count = |asked: &[Asking<'_>], port| {
        let of = [("web", Reads::Yes), ("port", port), ("gone", Reads::Unread)];
        see(asked, &of).waiting
    };
    assert_eq!(count(&asked, Reads::No), 1);
    assert_eq!(count(&asked, Reads::Yes), 2);
    asked[3].also = Some(Also::Request(&request));
    assert_eq!(count(&asked, Reads::Yes), 3);
    asked[0].matter = None;
    assert_eq!(count(&asked, Reads::Yes), 2);
}

/// The words, the names and their order are what a page reads.
#[test]
fn a_page_gets_the_question_in_its_words() {
    let mut q = question(12);
    let m = of_web();
    let key = TicketRef {
        factory: factory("api"),
        ticket: TicketKey::Key(KeyText::new("ABC-12").unwrap()),
    };
    q.blocks.extend([key, ticket("api", 100)]);
    let got = see(
        &[asking(&q, Some(&m))],
        &[("web", Reads::Yes), ("api", Reads::Yes)],
    );
    let got = toml::to_string(&got).unwrap();
    let want = r##"waiting = 1
may_answer = true

[question]
no = 12
ask = "Accept the request in #41?"
choices = ["Yes", "No"]
recommend = 1
reason = "Two tickets wait for it."
blocks = ["api#100", "api#ABC-12", "web#7", "web#41"]
manager = "project:web"
"##;
    assert_eq!(got, want);
    // The industry asks this one, and no manager is named.
    q.from = None;
    let got = see(
        &[asking(&q, Some(&m))],
        &[("web", Reads::Yes), ("api", Reads::Yes)],
    );
    assert_eq!(got.question.unwrap().manager, None);
}

/// Three questions that the person may not read, or of which that is not
/// known, stand before the one that they may.
#[test]
fn a_question_that_may_not_be_read_is_passed_over() {
    let mut open: Vec<Question> = (1..=5).map(question).collect();
    // The first was shown to somebody else, and most tickets wait for the
    // next two.
    open[0].shown = Some(At::new(6));
    open[0].blocks.insert(ticket("port", 1));
    open[1]
        .blocks
        .extend([ticket("gone", 1), ticket("gone", 2)]);
    open[2]
        .blocks
        .extend((1..=9).map(|n| ticket("web", 100 + n)));
    let m = of_web();
    let mut all: Vec<Asking<'_>> = open.iter().map(|q| asking(q, Some(&m))).collect();
    // What the third is about is missing.
    all[2].matter = None;
    let of = [
        ("web", Reads::Yes),
        ("port", Reads::No),
        ("gone", Reads::Unread),
    ];
    for approves in [true, false] {
        let web = Audience::Factory(factory("web"));
        let of = |open: &[Asking<'_>]| see_as(open, &web, &[], &of, approves);
        let got = of(&all);
        assert_eq!(first(&got), (Some(4), 2));
        assert_eq!(got.may_answer, approves);
        // Nothing tells that they are there: not the words, nor the count,
        // nor a refusal.
        assert_eq!(got, of(&all[3..]));
        assert_eq!(of(&all[..3]), of(&[]));
        assert_eq!(first(&of(&[])), (None, 0));
        assert_eq!(of(&[]).may_answer, approves);
    }
    // Who may read port too gets the one that was shown first.
    let of = [("web", Reads::Yes), ("port", Reads::Yes)];
    assert_eq!(first(&see(&all, &of)), (Some(1), 3));
}

#[test]
fn a_question_is_read_by_who_may_read_all_it_names() {
    let mut q = question(1);
    q.blocks.insert(ticket("port", 2));
    let m = of_web();
    let of = |of: &[(&str, Reads)]| may_read(&asking(&q, Some(&m)), &reads(of));
    assert!(of(&[("web", Reads::Yes), ("port", Reads::Yes)]));
    for no in [Reads::No, Reads::Unread] {
        assert!(!of(&[("web", Reads::Yes), ("port", no)]));
        assert!(!of(&[("web", no), ("port", Reads::Yes)]));
    }
    // One that nobody asked.
    assert!(!of(&[("web", Reads::Yes)]));
}

/// A press needs the same right, for this question and this person.
#[test]
fn what_lets_a_person_press_is_of_one_question_and_one_person() {
    let mut q = question(1);
    q.blocks.insert(ticket("port", 2));
    let m = of_web();
    let (alice, bob) = (login("alice"), login("bob"));
    let of = |port| {
        let of = reads(&[("web", Reads::Yes), ("port", port)]);
        readable(&asking(&q, Some(&m)), &of, &alice)
    };
    assert!(of(Reads::No).is_none() && of(Reads::Unread).is_none());
    let read = of(Reads::Yes).unwrap();
    assert!(read.is_of(number(1), &alice));
    assert!(!read.is_of(number(2), &alice) && !read.is_of(number(1), &bob));
}

/// An undoing needs the same right, for this record.
#[test]
fn what_lets_a_person_undo_is_of_one_record() {
    let r = told(on_ticket("A title", "Words."));
    let (alice, bob) = (login("alice"), login("bob"));
    let of = |port| {
        let of = reads(&[("web", Reads::Yes), ("port", port)]);
        readable_record(Also::Record(&r), &of, &alice)
    };
    assert!(of(Reads::No).is_none() && of(Reads::Unread).is_none());
    let read = of(Reads::Yes).unwrap();
    assert!(read.is_of_record(r.no, &alice) && !read.is_of_record(r.no, &bob));
    assert!(!read.is_of_record(RecordNo::new(77).unwrap(), &alice));
    // The question of the same number is another thing.
    assert!(!read.is_of(number(r.no.get()), &alice));
    // What names no record, or a plan without its factories, lets nobody.
    let (set, plan) = (names(&["web"]), told(on_plan()));
    let web = reads(&[("web", Reads::Yes), ("port", Reads::Yes)]);
    for also in [Also::Named(&set), Also::Record(&plan)] {
        assert!(readable_record(also, &web, &alice).is_none());
    }
}

/// Its subject can name a factory that nothing else does.
#[test]
fn a_matters_question_is_not_read_without_its_matter() {
    let q = question(1);
    let of = reads(&[("web", Reads::Yes)]);
    let mut other = of_web();
    other.no = MatterNo::new(2).unwrap();
    for m in [None, Some(&other)] {
        assert!(!may_read(&asking(&q, m), &of));
    }
    let mut port = of_web();
    if let Subject::Ticket { ticket: t, .. } = &mut port.on {
        *t = ticket("port", 1);
    }
    assert!(!may_read(&asking(&q, Some(&port)), &of));
    assert!(may_read(&asking(&q, Some(&of_web())), &of));
}

/// Only who may press it, and saw it, fixes which question comes first.
#[test]
fn a_look_does_not_show_a_question() {
    let q = question(4);
    let m = of_web();
    let web = Audience::Factory(factory("web"));
    let of = |may, right| see_as(&[asking(&q, Some(&m))], &web, &[], &[("web", right)], may);
    assert_eq!(of(true, Reads::Yes).seen(), Some(number(4)));
    let look = of(false, Reads::Yes);
    assert_eq!((look.seen(), look.may_answer), (None, false));
    assert!(look.question.is_some());
    assert_eq!(of(true, Reads::No).seen(), None);
}
