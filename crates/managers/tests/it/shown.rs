//! What a page gets of the question that waits.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use managers::{
    About, Action, Asking, Audience, Manager, Matter, MatterNo, Question, QuestionNo, Reads,
    RecordNo, Shown, Subject, Unread, candidate, factories, shown, waiting,
};
use messages::{FactoryName, Id, TicketRef};
use tehas_ports::{At, KeyText, TicketKey};

use crate::support::{factory, matter, on_change, on_order, on_plan, on_ticket, project, ticket};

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

fn number(n: u64) -> QuestionNo {
    QuestionNo::new(n).unwrap()
}

fn names(names: &[&str]) -> BTreeSet<FactoryName> {
    names.iter().map(|n| factory(n)).collect()
}

fn reads(of: &[(&str, Reads)]) -> BTreeMap<FactoryName, Reads> {
    of.iter().map(|(n, r)| (factory(n), *r)).collect()
}

/// What one who may answer gets of `q`.
fn show(q: &Question, of: &[(&str, Reads)]) -> Result<Shown, Unread> {
    shown(&asking(q, Some(&of_web())), 3, true, &reads(of))
}

const KEPT: &str = "This question names a factory you may not read.";

#[test]
fn what_is_set_aside_does_not_wait() {
    let web = Audience::Factory(factory("web"));
    let mut open: Vec<Question> = (1..=5).map(question).collect();
    open[3].to = Audience::Industry;
    open[4].ended = Some(At::new(9));
    // The one that was shown is set aside too, as any other.
    open[0].shown = Some(At::new(6));
    let of = |aside: &[u64], to: &Audience| {
        let aside: HashSet<QuestionNo> = aside.iter().map(|n| number(*n)).collect();
        let first = candidate(open.clone(), to, &aside);
        let m = of_web();
        let open: Vec<Asking<'_>> = open.iter().map(|q| asking(q, Some(&m))).collect();
        let web = reads(&[("web", Reads::Yes)]);
        (first.map(|q| q.no.get()), waiting(&open, to, &aside, &web))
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

/// The ticket that refused is known, beside what the record names.
#[test]
fn a_refused_records_ticket_is_asked_too() {
    let also = names(&["web"]);
    let of = |q: &Question, matter: Option<&Matter>| {
        let asking = Asking {
            question: q,
            matter,
            also: Some(&also),
        };
        factories(&asking).unwrap()
    };
    let mut q = bare();
    let m = of_program(Subject::About(refused("port")));
    assert_eq!(of(&q, Some(&m)), names(&["port", "web"]));
    q.about = refused("port");
    assert_eq!(of(&q, None), names(&["port", "web"]));
}

/// What a question is about names factories that the question does not hold.
/// Without them nothing is shown, and with them each is asked.
#[test]
fn what_a_question_cannot_say_is_handed_over() {
    let program = of_program(on_plan());
    let told = of_program(Subject::About(refused("web")));
    for (about, matter) in [
        (About::Overdue(Id(1)), None),
        (About::Rounds(Id(1)), None),
        (refused("web"), None),
        (About::Matter(MatterNo::new(1).unwrap()), Some(&program)),
        (About::Matter(MatterNo::new(1).unwrap()), Some(&told)),
    ] {
        let mut q = question(1);
        q.about = about.clone();
        let web = reads(&[("web", Reads::Yes)]);
        let of = |also: Option<&BTreeSet<FactoryName>>, reads| {
            let asking = Asking {
                question: &q,
                matter,
                also,
            };
            shown(&asking, 1, true, reads)
        };
        assert_eq!(of(None, &web), Err(Unread), "{about:?}");
        // Each of them names one at least, so none is not read.
        assert_eq!(of(Some(&names(&[])), &web), Err(Unread), "{about:?}");
        let port = names(&["port"]);
        assert_eq!(of(Some(&port), &web), Err(Unread), "{about:?}");
        let no = reads(&[("web", Reads::Yes), ("port", Reads::No)]);
        let got = of(Some(&port), &no).unwrap();
        assert_eq!((got.question, got.kept_back), (None, Some(KEPT)));
        let yes = reads(&[("web", Reads::Yes), ("port", Reads::Yes)]);
        assert!(of(Some(&port), &yes).unwrap().question.is_some());
    }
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
    let got = shown(&asking(&q, Some(&m)), 1, true, &reads(&[]));
    assert_eq!(got, Err(Unread));
}

/// The count tells no more than the questions would.
#[test]
fn only_what_may_be_read_is_counted() {
    let web = Audience::Factory(factory("web"));
    let mut open: Vec<Question> = (1..=4).map(question).collect();
    open[1].blocks.insert(ticket("port", 1));
    open[2].blocks.insert(ticket("gone", 1));
    open[3].about = About::Overdue(Id(1));
    let m = of_web();
    let also = names(&["web"]);
    let mut asked: Vec<Asking<'_>> = open.iter().map(|q| asking(q, Some(&m))).collect();
    asked[3].matter = None;
    let count = |asked: &[Asking<'_>], port| {
        let reads = reads(&[("web", Reads::Yes), ("port", port), ("gone", Reads::Unread)]);
        waiting(asked, &web, &HashSet::new(), &reads)
    };
    assert_eq!(count(&asked, Reads::No), 1);
    assert_eq!(count(&asked, Reads::Yes), 2);
    asked[3].also = Some(&also);
    assert_eq!(count(&asked, Reads::Yes), 3);
    asked[0].matter = None;
    assert_eq!(count(&asked, Reads::Yes), 2);
}

/// The words, the names and their order are what a page reads.
#[test]
fn a_page_gets_the_question_in_its_words() {
    let mut q = question(12);
    let key = TicketRef {
        factory: factory("api"),
        ticket: TicketKey::Key(KeyText::new("ABC-12").unwrap()),
    };
    q.blocks.extend([key, ticket("api", 100)]);
    let got = show(&q, &[("web", Reads::Yes), ("api", Reads::Yes)]).unwrap();
    assert_eq!(got.kept_back, None);
    let got = toml::to_string(&got).unwrap();
    let want = r##"waiting = 3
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
    let got = show(&q, &[("web", Reads::Yes), ("api", Reads::Yes)]).unwrap();
    assert_eq!(got.question.unwrap().manager, None);
}

#[test]
fn a_question_on_an_unread_factory_is_kept_back() {
    let mut q = question(1);
    q.blocks.insert(ticket("port", 2));
    let both = |web, port| show(&q, &[("web", web), ("port", port)]);
    assert!(both(Reads::Yes, Reads::Yes).unwrap().question.is_some());
    for (web, port) in [
        (Reads::Yes, Reads::No),
        (Reads::No, Reads::Yes),
        (Reads::No, Reads::No),
    ] {
        let want = Shown {
            waiting: 3,
            // No choice is pressed on what is not shown.
            may_answer: false,
            question: None,
            kept_back: Some(KEPT),
        };
        assert_eq!(both(web, port), Ok(want));
    }
}

#[test]
fn an_unread_right_is_no_refusal() {
    let mut q = question(1);
    q.blocks.insert(ticket("port", 2));
    for of in [
        &[("web", Reads::Yes), ("port", Reads::Unread)][..],
        &[("web", Reads::No), ("port", Reads::Unread)],
        // One that nobody asked.
        &[("web", Reads::Yes)],
        &[],
    ] {
        assert_eq!(show(&q, of), Err(Unread), "{of:?}");
    }
}

/// Its subject can name a factory that nothing else does.
#[test]
fn a_matters_question_is_not_shown_without_its_matter() {
    let q = question(1);
    let of = reads(&[("web", Reads::Yes)]);
    let mut other = of_web();
    other.no = MatterNo::new(2).unwrap();
    for m in [None, Some(&other)] {
        assert_eq!(shown(&asking(&q, m), 1, true, &of), Err(Unread));
    }
    let mut port = of_web();
    if let Subject::Ticket { ticket: t, .. } = &mut port.on {
        *t = ticket("port", 1);
    }
    assert_eq!(shown(&asking(&q, Some(&port)), 1, true, &of), Err(Unread));
}

/// Only who may press it, and saw it, fixes which question comes first.
#[test]
fn a_look_does_not_show_a_question() {
    let q = question(4);
    let web = |right| reads(&[("web", right)]);
    let of = |may, right| shown(&asking(&q, Some(&of_web())), 1, may, &web(right)).unwrap();
    assert_eq!(of(true, Reads::Yes).seen(), Some(number(4)));
    let look = of(false, Reads::Yes);
    assert_eq!((look.seen(), look.may_answer), (None, false));
    assert!(look.question.is_some());
    assert_eq!(of(true, Reads::No).seen(), None);
    // When none waits.
    let none = Shown::default();
    assert_eq!((none.waiting, none.question.is_none()), (0, true));
    assert_eq!(none.seen(), None);
}
