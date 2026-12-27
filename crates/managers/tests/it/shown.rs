//! What a page gets of the question that waits.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use managers::{
    About, Action, Audience, Manager, Matter, MatterNo, Question, QuestionNo, Reads, RecordNo,
    Shown, Subject, Unread, candidate, factories, shown, waiting,
};
use messages::{FactoryName, Id, TicketRef};
use tehas_ports::{At, KeyText, TicketKey};

use crate::support::{factory, matter, on_order, on_plan, on_ticket, project, ticket};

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
    shown(q, Some(&of_web()), 3, true, &reads(of))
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
        (first.map(|q| q.no.get()), waiting(&open, to, &aside))
    };
    assert_eq!(of(&[], &web), (Some(1), 3));
    assert_eq!(of(&[1], &web), (Some(2), 2));
    assert_eq!(of(&[1, 2, 4], &web), (Some(3), 1));
    assert_eq!(of(&[1, 2, 3], &web), (None, 0));
    assert_eq!(of(&[1], &Audience::Industry), (Some(4), 1));
    let port = Audience::Factory(factory("port"));
    assert_eq!(of(&[], &port), (None, 0));
}

#[test]
fn every_factory_a_question_names_is_asked() {
    let bare = || {
        let mut q = question(1);
        q.to = Audience::Industry;
        q.from = None;
        q.about = About::Overdue(Id(1));
        q.blocks.clear();
        q
    };
    let of = |change: &dyn Fn(&mut Question)| {
        let mut q = bare();
        change(&mut q);
        factories(&q, None)
    };
    assert_eq!(of(&|_| {}), names(&[]));
    assert_eq!(of(&|q| q.from = Some(Manager::Program)), names(&[]));
    assert_eq!(of(&|q| q.from = Some(project("a"))), names(&["a"]));
    let to = |q: &mut Question| q.to = Audience::Factory(factory("b"));
    assert_eq!(of(&to), names(&["b"]));
    let blocks = |q: &mut Question| q.blocks = [ticket("c", 1), ticket("d", 2)].into();
    assert_eq!(of(&blocks), names(&["c", "d"]));
    let refused = |n| About::Refused {
        by: ticket(n, 1),
        record: RecordNo::new(1).unwrap(),
    };
    assert_eq!(of(&|q| q.about = refused("e")), names(&["e"]));

    let on = |on: Subject| factories(&bare(), Some(&matter(Action::AcceptRequest, on)));
    assert_eq!(on(on_ticket("A title", "Words.")), names(&["web"]));
    assert_eq!(on(on_order()), names(&["web"]));
    assert_eq!(on(on_plan()), names(&["web"]), "its manager's");
    assert_eq!(on(Subject::About(refused("e"))), names(&["e", "web"]));
    let mode = Subject::Mode {
        manager: project("f"),
        action: Action::OrderFactory,
    };
    assert_eq!(on(mode), names(&["f", "web"]));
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
        assert_eq!(shown(&q, m, 1, true, &of), Err(Unread));
    }
    let mut port = of_web();
    if let Subject::Ticket { ticket: t, .. } = &mut port.on {
        *t = ticket("port", 1);
    }
    assert_eq!(shown(&q, Some(&port), 1, true, &of), Err(Unread));
    // Another question has none.
    let mut q = question(1);
    q.about = About::Overdue(Id(1));
    assert!(shown(&q, None, 1, true, &of).is_ok());
}

/// Only who may press it, and saw it, fixes which question comes first.
#[test]
fn a_look_does_not_show_a_question() {
    let q = question(4);
    let web = |right| reads(&[("web", right)]);
    let of = |may, right| shown(&q, Some(&of_web()), 1, may, &web(right)).unwrap();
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
