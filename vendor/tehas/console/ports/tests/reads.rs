//! The laws of `parts-since`, `label-names`, `untold`, `work-items` and of
//! `link` and `page` against the fake, `Faulty` over them, the answer of an
//! implementer that does not have them, and a broken fake each law catches.

use std::num::NonZeroU32;

use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, Op, TicketsOp, World, OPERATOR};
use tehas_ports::laws::{self, Law};
use tehas_ports::*;

const C: Caller = Caller::new("test.reads");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn ok(law: Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

/// The name of the law that caught it.
fn caught(law: Law) -> String {
    law.expect_err("the law caught nothing").law
}

fn both() -> [World; 2] {
    [World::same_item(), World::split()]
}

fn tickets(w: &World) -> Box<dyn TicketWrites + Send> {
    FakeSite::new(w).ticket_writes(&full(), C).unwrap()
}

/// The realm of the accounts the tickets port names.
fn realm(w: &World) -> Realm {
    match w.key(1) {
        TicketKey::Number(_) => Realm::CodeHost,
        TicketKey::Key(_) => Realm::Tickets,
    }
}

fn id(w: &World, login: &str) -> AccountId {
    w.account(login, realm(w)).id.unwrap()
}

/// What `since_the_newest_link` wants of a ticket.
type Want = (TicketKey, Option<At>, Option<AccountId>);

/// Tickets 1 and 2 as parents; 3 to 9 as `since_the_newest_link` names
/// them, and what each is to answer.
fn parts_world(w: World) -> (World, Vec<Want>) {
    let mut w = w;
    for n in 1..=9 {
        w = w.ticket(n, |t| t.title("a ticket"));
    }
    let k = |n: u64| w.key(n);
    let at = |w: &World, secs: i64| {
        w.advance(secs);
        w.now()
    };
    let mut want = Vec::new();
    // Linked, taken off, linked again: since the last time.
    w.link_part(&k(1), &k(3), "alice");
    at(&w, 10);
    w.unlink_part(&k(3), "alice");
    let again = at(&w, 10);
    w.link_part(&k(1), &k(3), OPERATOR);
    want.push((k(3), Some(again), Some(id(&w, OPERATOR))));
    // Another parent between: since the link to the one it has now.
    let there = at(&w, 10);
    w.link_part(&k(1), &k(4), "alice");
    w.link_part(&k(2), &k(4), "alice");
    let back = at(&w, 10);
    assert!(back > there);
    w.link_part(&k(1), &k(4), "alice");
    want.push((k(4), Some(back), Some(id(&w, "alice"))));
    // The newest event the site shows is a removal: none.
    w.link_part(&k(1), &k(5), "alice");
    w.unlink_part(&k(5), "alice");
    w.link_part(&k(1), &k(5), "alice");
    w.part_event_late(&k(5));
    want.push((k(5), None, None));
    // The newest event the site shows links another parent: none.
    w.link_part(&k(2), &k(6), "alice");
    w.link_part(&k(1), &k(6), "alice");
    w.part_event_late(&k(6));
    w.part_event_late(&k(6));
    want.push((k(6), None, None));
    // Moved into the project after its link: since the move.
    w.link_part(&k(1), &k(7), "alice");
    let moved = at(&w, 10);
    w.moved_in(&k(7), OPERATOR);
    want.push((k(7), Some(moved), Some(id(&w, OPERATOR))));
    // No event shown yet: none, and no failure.
    w.moved_in(&k(8), OPERATOR);
    w.link_part(&k(1), &k(8), "alice");
    w.part_event_late(&k(8));
    want.push((k(8), None, None));
    // A part of none.
    want.push((k(9), None, None));
    (w, want)
}

#[test]
fn a_part_is_one_since_its_newest_link() {
    for w in both() {
        let (w, want) = parts_world(w);
        ok(laws::parts::since_the_newest_link(
            tickets(&w).as_mut(),
            &want,
        ));
        let keys: Vec<TicketKey> = want.iter().map(|(k, _, _)| k.clone()).collect();
        ok(laws::parts::one_answer_for_each_key(
            tickets(&w).as_mut(),
            &keys,
            &w.key(77),
        ));
        // The law catches the time of an older link.
        let mut older = want.clone();
        older[0].1 = Some(At::new(1));
        let law = laws::parts::since_the_newest_link(tickets(&w).as_mut(), &older);
        assert_eq!(caught(law), "parts::since_the_newest_link");
    }
}

#[test]
fn a_part_linked_through_a_handle_is_one_since_then() {
    for w in both() {
        let w = w.ticket(1, |t| t.title("the parent")).ticket(2, |t| t);
        w.advance(30);
        let since = w.now();
        let mut h = tickets(&w);
        h.add_part(&w.key(1), &w.key(2)).unwrap();
        w.advance(30);
        // A part linked again changes nothing.
        h.add_part(&w.key(1), &w.key(2)).unwrap();
        let new = NewTicket {
            title: "a part".into(),
            text: Body::Text("text".into()),
            markers: vec![],
            marks: vec![],
            kind: None,
            priority: Priority::Normal,
            target: None,
            parent: Some(w.key(1)),
        };
        let filed = h.file(&new).unwrap().id;
        let us = w.account(tehas_ports::fake::FACTORY, realm(&w)).id;
        let want = [
            (w.key(2), Some(since), us.clone()),
            (filed, Some(w.now()), us),
        ];
        ok(laws::parts::since_the_newest_link(h.as_mut(), &want));
    }
}

#[test]
fn an_event_the_site_may_have_left_out_is_cut() {
    for w in both() {
        let (w, _) = parts_world(w);
        w.part_events_cut(&w.key(3));
        let mut h = tickets(&w);
        ok(laws::parts::an_unseen_event_is_cut(
            h.as_mut(),
            &w.key(3),
            &w.key(4),
        ));
        let law = laws::parts::an_unseen_event_is_cut(h.as_mut(), &w.key(4), &w.key(3));
        assert_eq!(caught(law), "parts::an_unseen_event_is_cut");
    }
}

#[test]
fn a_site_without_a_record_of_links_refuses_each_key_unasked() {
    let (w, _) = parts_world(World::new().without_part_events());
    let keys = [w.key(3), w.key(3), w.key(77)];
    let sent = || w.sent();
    let mut h = tickets(&w);
    ok(laws::parts::a_site_without_a_record_refuses_each(
        h.as_mut(),
        &keys,
        &mut { sent },
    ));
    let (w, _) = parts_world(World::new());
    let mut h = tickets(&w);
    let law = laws::parts::a_site_without_a_record_refuses_each(h.as_mut(), &keys, &mut || 0);
    assert_eq!(caught(law), "parts::a_site_without_a_record_refuses_each");
}

#[test]
fn a_move_into_the_project_is_in_the_history() {
    for w in both() {
        let w = w.ticket(1, |t| t.marked(Mark::Epic, "alice"));
        w.label(&w.key(1), "won't fix");
        w.advance(5);
        w.moved_in(&w.key(1), "alice");
        let moved = w.now();
        let mut h = tickets(&w);
        ok(laws::parts::a_move_is_in_the_history(
            h.as_mut(),
            &w.key(1),
            moved,
        ));
        let law = laws::parts::a_move_is_in_the_history(h.as_mut(), &w.key(1), At::new(1));
        assert_eq!(caught(law), "parts::a_move_is_in_the_history");
    }
}

/// Labels of every kind: a mark of ours, one of a ticket no mark can be,
/// the project's own, and one bad name of each reason, one of them twice.
fn labels_world(w: World) -> (World, Vec<String>) {
    let long = "x".repeat(257);
    let w = w
        .ticket(1, |t| t.mark(Mark::Epic))
        .project_label("\u{e4}rger, gro\u{df}")
        .project_label("")
        .project_label(&long)
        .project_label("two\nlines")
        .project_label("tab\tbed")
        .project_label(&"y".repeat(256));
    w.label(&w.key(1), "won't fix");
    let epic = FakeSite::new(&w).mark_name(&Mark::Epic);
    let mut held = vec![epic, "won't fix".to_string()];
    held.extend(["\u{e4}rger, gro\u{df}", "", &long, "two\nlines", "tab\tbed"].map(String::from));
    held.push("y".repeat(256));
    (w, held)
}

#[test]
fn every_label_is_named_or_counted() {
    for w in both() {
        let (w, held) = labels_world(w);
        let mut h = tickets(&w);
        ok(laws::labels::every_label_is_named_or_counted(
            h.as_mut(),
            &held,
            ALL_MAX,
        ));
        ok(laws::labels::past_the_bound_is_cut(
            h.as_mut(),
            held.len() as u32,
        ));
        ok(laws::labels::a_tickets_labels_are_in_the_list(
            h.as_mut(),
            &[w.key(1)],
            ALL_MAX,
        ));
        let have = h.label_names(ALL_MAX).unwrap();
        let controls = have
            .left_out
            .iter()
            .find(|r| r.why == LabelUnfit::Control)
            .map(|r| r.count);
        assert_eq!(controls, Some(2));
        // The laws catch a label the list does not tell.
        let mut more = held.clone();
        more.push(String::new());
        let law = laws::labels::every_label_is_named_or_counted(h.as_mut(), &more, ALL_MAX);
        assert_eq!(caught(law), "labels::every_label_is_named_or_counted");
        let law = laws::labels::past_the_bound_is_cut(h.as_mut(), held.len() as u32 + 1);
        assert_eq!(caught(law), "labels::past_the_bound_is_cut");
    }
}

#[test]
fn a_project_with_no_label_has_two_empty_lists() {
    let mut h = tickets(&World::new());
    assert_eq!(h.label_names(ALL_MAX), Ok(LabelNames::new()));
    ok(laws::labels::every_label_is_named_or_counted(
        h.as_mut(),
        &[],
        ALL_MAX,
    ));
}

#[test]
fn a_label_name_is_1_to_256_characters_with_no_control() {
    assert!(LabelName::new("won't fix, \u{1f600}").is_ok());
    assert!(LabelName::new("\u{e4}".repeat(256)).is_ok());
    assert_eq!(
        LabelName::unfit(&"\u{e4}".repeat(257)),
        Some(LabelUnfit::TooLong)
    );
    assert_eq!(LabelName::unfit(""), Some(LabelUnfit::Empty));
    for bad in ["a\nb", "\u{7f}", "a\u{85}"] {
        assert_eq!(LabelName::unfit(bad), Some(LabelUnfit::Control), "{bad:?}");
        assert!(LabelName::new(bad).is_err());
    }
}

/// Alice signed in, blueprint 1 edited, and a change that closes it, edited
/// too, both with an address of another host in their texts.
fn told_world(w: World) -> (World, BlueprintNo, ChangeNo) {
    const TEXT: &str = "see https://evil.test/x";
    let split = matches!(w.key(1), TicketKey::Key(_));
    let (b, c) = if split { (101, 501) } else { (1, 50) };
    let w = w
        .with_account("alice", AccountKind::Person, Standing::Write)
        .person("p", "alice");
    let w = if split {
        w.ticket(1, |t| t.text(TEXT)).blueprint(b, |x| x.title("b"))
    } else {
        w.ticket(1, |t| t.text(TEXT))
    };
    let w = w.change(c, "work", |x| x.title("work").closes(b));
    w.advance(5);
    let no = BlueprintNo::new(b).unwrap();
    let mut h = FakeSite::new(&w).blueprint_writes(&full(), C).unwrap();
    let since = h.blueprint(no, Depth::Cut { notes: 0 }).unwrap().revision;
    h.edit(no, None, Some(TEXT), &MarkerEdit::default(), &since)
        .unwrap();
    let change = ChangeNo::new(c).unwrap();
    let mut h = FakeSite::new(&w).code_host_writes(&full(), C).unwrap();
    h.edit_change(change, None, Some(TEXT), &MarkerEdit::default())
        .unwrap();
    (w, no, change)
}

type Reads = (Box<dyn Blueprints + Send>, Box<dyn CodeHost + Send>);

fn reads(w: &World, by: &Actor) -> Reads {
    let site = FakeSite::new(w);
    (
        site.blueprints(by, C).unwrap(),
        site.code_host(by, C).unwrap(),
    )
}

fn person() -> Actor {
    Actor::Person(PersonKey::new("p"))
}

#[test]
fn a_field_is_told_or_untold_names_it() {
    let sets: [&[Untold]; 4] = [
        &[],
        &[Untold::TextEdits],
        &[Untold::Closes],
        &[Untold::TextEdits, Untold::Closes],
    ];
    for parts in sets {
        for w in both() {
            let (w, no, change) = told_world(w.untold(parts));
            for by in [person(), full()] {
                let (mut b, mut c) = reads(&w, &by);
                ok(laws::untold::untold_asks_nothing_and_stays(
                    b.as_mut(),
                    no,
                    c.as_mut(),
                    change,
                    &mut || w.sent(),
                ));
                ok(laws::untold::a_field_is_told_or_named(
                    b.as_mut(),
                    no,
                    c.as_mut(),
                    change,
                ));
            }
            let (b, c) = reads(&w, &person());
            assert_eq!(b.untold(), parts);
            assert_eq!(c.untold(), parts);
            let (b, c) = reads(&w, &full());
            ok(laws::untold::our_own_handles_tell_all(
                b.as_ref(),
                c.as_ref(),
            ));
        }
    }
}

#[test]
fn a_given_handle_tells_all() {
    let (w, _, _) = told_world(World::new().untold(&[Untold::Closes]));
    let w = w.given(
        "g",
        Scope::Agent,
        Token::new(Secret::new("t"), At::new(1 << 40)),
    );
    let (b, c) = reads(&w, &Actor::Given(PersonKey::new("g")));
    ok(laws::untold::our_own_handles_tell_all(
        b.as_ref(),
        c.as_ref(),
    ));
    let w = w.untold_ours(&[Untold::Closes]);
    for by in [Actor::Given(PersonKey::new("g")), full()] {
        let (b, c) = reads(&w, &by);
        let law = laws::untold::our_own_handles_tell_all(b.as_ref(), c.as_ref());
        assert_eq!(caught(law), "untold::our_own_handles_tell_all");
    }
}

/// A handle that keeps the defaults of the new methods.
struct Old(Box<dyn Blueprints + Send>);

impl Reports for Old {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.0.take_reports()
    }
}

impl Cites for Old {
    fn cite(&self, what: &Cite) -> String {
        self.0.cite(what)
    }
    fn link(&self, what: &Cite) -> Option<WebLink> {
        self.0.link(what)
    }
}

impl Blueprints for Old {
    fn blueprint(&mut self, no: BlueprintNo, depth: Depth) -> Got<Blueprint> {
        self.0.blueprint(no, depth)
    }
    fn several(&mut self, nos: &[BlueprintNo], depth: Depth) -> Vec<(BlueprintNo, Got<Blueprint>)> {
        self.0.several(nos, depth)
    }
    fn comments(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Comment>> {
        self.0.comments(no, bound)
    }
    fn comments_by_id(&mut self, ids: &[CommentId]) -> Vec<(CommentId, Got<Comment>)> {
        self.0.comments_by_id(ids)
    }
    fn body_edits(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Edit>> {
        self.0.body_edits(no, bound)
    }
    fn search(
        &mut self,
        words: &str,
        within: Within,
        open: Option<bool>,
        first: NonZeroU32,
    ) -> Got<Took<BlueprintHit>> {
        self.0.search(words, within, open, first)
    }
    fn attachments(&mut self, no: BlueprintNo) -> Got<Whole<Attachment>> {
        self.0.attachments(no)
    }
    fn attachments_in(&self, text: &str) -> Got<Vec<Attachment>> {
        self.0.attachments_in(text)
    }
    fn fetch(&mut self, a: &AttachmentId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        self.0.fetch(a, limit, into)
    }
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<BlueprintDelta> {
        self.0.delta(from, bound)
    }
}

/// An implementer that does not answer `untold` counts as one that tells
/// neither field, and the law catches it where it does tell them.
#[test]
fn a_handle_that_does_not_answer_untold_names_both() {
    let (w, no, change) = told_world(World::new());
    let (b, mut c) = reads(&w, &person());
    let mut old = Old(b);
    assert_eq!(old.untold(), [Untold::TextEdits, Untold::Closes]);
    let law = laws::untold::a_field_is_told_or_named(&mut old, no, c.as_mut(), change);
    assert_eq!(caught(law), "untold::a_field_is_told_or_named");
}

#[test]
fn a_link_asks_nothing_and_is_the_projects_own() {
    for w in both() {
        let (w, no, change) = told_world(w);
        let site = FakeSite::new(&w);
        let mut t = site.tickets(&full(), C).unwrap();
        let (mut b, mut c) = reads(&w, &full());
        ok(laws::untold::a_link_asks_nothing(
            &site,
            (t.as_mut(), &w.key(1)),
            (b.as_mut(), no),
            (c.as_mut(), change),
            "https://evil.test/",
            &mut || w.sent(),
        ));
        // Requests made meanwhile are caught.
        let mut n = 0;
        let law = laws::untold::a_link_asks_nothing(
            &site,
            (t.as_mut(), &w.key(1)),
            (b.as_mut(), no),
            (c.as_mut(), change),
            "https://evil.test/",
            &mut || {
                n += 1;
                n
            },
        );
        assert_eq!(caught(law), "untold::a_link_asks_nothing");
        // A site set to another project links there.
        let other = World::new().named("other/project");
        let there = FakeSite::new(&other).page(&SitePage::Project);
        assert_ne!(there, site.page(&SitePage::Project));
    }
}

/// Open tickets 1 and 2, ticket 3 closed, ticket 1 named by a change.
fn items_world(w: World) -> World {
    let split = matches!(w.key(1), TicketKey::Key(_));
    let w = w
        .ticket(1, |t| t.title("one").marked(Mark::Epic, "alice"))
        .ticket(2, |t| t.title("two"))
        .ticket(3, |t| t.title("three"));
    let w = if split {
        w.blueprint(101, |b| b.title("b")).link(1, 101)
    } else {
        w
    };
    let mut h = tickets(&w);
    h.close(&w.key(3), &CloseReason::Done).unwrap();
    for _ in 0..3 {
        h.mark(&w.key(2), &Mark::Epic).unwrap();
        h.unmark(&w.key(2), &Mark::Epic).unwrap();
    }
    w
}

fn ask(depth: Depth) -> BoardAsk {
    BoardAsk::new(depth)
}

#[test]
fn work_items_are_each_ones_work_item() {
    for w in both() {
        let w = items_world(w);
        let mut b = FakeSite::new(&w).board(&full(), C).unwrap();
        let keys = [w.key(1), w.key(3), w.key(77), w.key(2)];
        // A filter that takes none of them is not applied.
        let mut ask = ask(Depth::All);
        ask.filter.carrying = vec![Mark::Project(MarkName::new("none has it").unwrap())];
        ok(laws::items::each_is_its_work_item(b.as_mut(), &keys, &ask));
        let law = laws::items::each_is_its_work_item(b.as_mut(), &keys[..1], &ask);
        assert_eq!(caught(law), "items::each_is_its_work_item");
        ask.history = Some(Window::Whole(Bound::new(4).unwrap()));
        ok(laws::items::one_past_a_bound_fails_alone(
            b.as_mut(),
            &ask,
            &w.key(2),
            &[w.key(1), w.key(3)],
        ));
        let law =
            laws::items::one_past_a_bound_fails_alone(b.as_mut(), &ask, &w.key(1), &[w.key(3)]);
        assert_eq!(caught(law), "items::one_past_a_bound_fails_alone");
    }
}

#[test]
fn faulty_answers_its_fault_for_the_new_reads() {
    let w = items_world(World::new());
    let site = Faulty::new(FakeSite::new(&w))
        .on(Op::Tickets(TicketsOp::PartsSince), Fault::Forbidden)
        .on(Op::Tickets(TicketsOp::LabelNames), Fault::Forbidden)
        .on(Op::Board(BoardOp::WorkItems), Fault::Forbidden);
    for op in [
        Op::Tickets(TicketsOp::PartsSince),
        Op::Tickets(TicketsOp::LabelNames),
        Op::Board(BoardOp::WorkItems),
    ] {
        assert!(!op.is_write(), "{op:?}");
    }
    let mut t = site.tickets(&full(), C).unwrap();
    let keys = [w.key(1), w.key(2)];
    let no = |k: &TicketKey| (k.clone(), Err(Outcome::Forbidden));
    assert_eq!(t.parts_since(&keys), [no(&keys[0]), no(&keys[1])]);
    assert_eq!(t.label_names(ALL_MAX), Err(Outcome::Forbidden));
    let mut b = site.board(&full(), C).unwrap();
    let all = b.work_items(&keys, &ask(Depth::All));
    assert!(all.iter().all(|(_, a)| *a == Err(Outcome::Forbidden)));
    // What a handle does not tell passes through.
    let w = World::new().untold(&[Untold::Closes]);
    let w = w
        .with_account("alice", AccountKind::Person, Standing::Write)
        .person("p", "alice");
    let site = Faulty::new(FakeSite::new(&w));
    let b = site.blueprints(&person(), C).unwrap();
    let c = site.code_host(&person(), C).unwrap();
    assert_eq!(
        (b.untold(), c.untold()),
        (vec![Untold::Closes], vec![Untold::Closes])
    );
}
