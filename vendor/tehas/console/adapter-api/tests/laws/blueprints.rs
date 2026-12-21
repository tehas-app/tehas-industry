//! The ports' laws of the blueprints port, its reads and its writes, run
//! against a component: the probe answers the world's `blueprints` and
//! `blueprint-writes` resources from the ports' fakes, and the shim reads
//! them back as `tehas_ports::Blueprints` and `BlueprintWrites`. Each law
//! is the one `console/ports/tests/laws.rs` runs on the fake, unchanged,
//! with its fixtures. The write handle stands beside the read handle the
//! site opened for the same actor and caller, so a law that writes and
//! reads back proves the pairing too. `fetch` is a sink: the component
//! answers the request, and the shim sends it through the store's `http`
//! and writes the answer into the caller's writer.

use std::sync::Arc;

use crate::probe::{self, Lie};
use tehas_adapter_api::bindings::tehas::adapter::http::{Error as HttpError, Rule};
use tehas_adapter_api::bindings::tehas::adapter::outcome::Sent as WSent;
use tehas_ports::fake::{BlueprintsOp, FakeSite, Fault, Faulty, Op, World, FACTORY, OPERATOR};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter.blueprints");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

fn b(n: u32) -> Bound {
    Bound::new(n).unwrap()
}

fn bp(n: u64) -> BlueprintNo {
    BlueprintNo::new(n).unwrap()
}

fn cn(n: u64) -> ChangeNo {
    ChangeNo::new(n).unwrap()
}

/// Each law that reads an item runs in both setups.
fn both() -> [World; 2] {
    [World::same_item(), World::split()]
}

fn first_blueprint(w: &World) -> u64 {
    match w.key(1) {
        TicketKey::Number(_) => 1,
        TicketKey::Key(_) => 101,
    }
}

fn first_change(w: &World) -> u64 {
    match w.key(1) {
        TicketKey::Number(_) => 50,
        TicketKey::Key(_) => 501,
    }
}

type Adapter = tehas_adapter_api::Adapter<probe::Host>;

/// A blueprints read handle through the probe, over the fake of `w`.
fn reads(w: &World, lie: Lie) -> (Adapter, Box<dyn Blueprints + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), lie);
    let h = adapter.blueprints(&full(), C).unwrap();
    (adapter, h)
}

/// A blueprints write handle through the probe, over the fake of `w`, as
/// `by`.
fn writes(w: &World, by: &Actor) -> (Adapter, Box<dyn BlueprintWrites + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), Lie::None);
    let h = adapter.blueprint_writes(by, C).unwrap();
    (adapter, h)
}

#[test]
fn blueprints_a_changes_number_is_no_blueprint() {
    let w = World::same_item();
    let n = first_change(&w);
    let w = w
        .blueprint(1, |b| b.title("plan"))
        .change(n, "work", |c| c.title("a change"));
    let (_a, mut h) = reads(&w, Lie::None);
    ok(laws::blueprints::a_changes_number_is_no_blueprint(
        h.as_mut(),
        bp(n),
    ));
}

#[test]
fn blueprints_an_edit_moves_the_revision() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| b.title("a plan").body("Do it."));
        let (_a, mut h) = writes(&w, &full());
        ok(laws::blueprints::an_edit_moves_the_revision(
            h.as_mut(),
            bp(no),
        ));
    }
}

#[test]
fn blueprints_several_edits_are_each_ones() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w
            .blueprint(no, |b| b.title("a plan").body("Do it."))
            .blueprint(no + 1, |b| b.title("another").body("As is."));
        let (_a, mut h) = writes(&w, &full());
        for body in ["Do it now.", "Do it today."] {
            let rev = h.blueprint(bp(no), Depth::All).unwrap().revision;
            h.edit(bp(no), None, Some(body), &MarkerEdit::default(), &rev)
                .unwrap();
        }
        let one = b(1);
        assert_eq!(
            h.body_edits(bp(no), ALL_MAX).map(|e| e.into_items().len()),
            Ok(2)
        );
        assert_eq!(
            h.body_edits(bp(no), one).map(drop),
            Err(Outcome::Unread(Unread::Cut))
        );
        let nos = [bp(no), bp(no + 1), bp(9999), bp(no)];
        for bound in [ALL_MAX, one] {
            ok(laws::blueprints::several_edits_are_each_ones(
                h.as_mut(),
                &nos,
                bound,
            ));
        }
    }
}

#[test]
fn blueprints_an_attachment_has_a_link_and_a_pasted_one_no_name() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| {
            b.attachment("plan.pdf", b"%PDF")
                .pasted(b"png")
                .attachment("notes.txt", b"n")
        });
        let (_a, mut h) = reads(&w, Lie::None);
        ok(
            laws::blueprints::an_attachment_has_a_link_and_a_pasted_one_no_name(
                h.as_mut(),
                bp(no),
                &["plan.pdf", "notes.txt"],
                1,
            ),
        );
    }
}

#[test]
fn blueprints_attachments_in_a_text_are_the_blueprints() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| {
            b.body("The plan, with files.")
                .attachment("plan.pdf", b"%PDF")
                .pasted(b"png")
        });
        let (_a, mut h) = reads(&w, Lie::None);
        ok(laws::blueprints::attachments_in_a_text_are_the_blueprints(
            h.as_mut(),
            bp(no),
        ));
        // A link in an older text names the same file, with no request.
        let held = h.attachments(bp(no)).unwrap().into_items();
        let sent = w.sent();
        let quoted = format!("> approved with ({})", held[0].link.as_str());
        assert_eq!(h.attachments_in(&quoted).unwrap(), held[..1]);
        assert_eq!(w.sent(), sent);
    }
}

#[test]
fn blueprints_an_authors_relation_is_given() {
    for w in both() {
        let no = first_blueprint(&w);
        let change = first_change(&w);
        let w = w
            .relation("carol", Relation::Collaborator)
            .blueprint(no, |b| b.title("a plan").author("carol"))
            .change(change, "carols-work", |c| c.title("work").author("carol"));
        let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
        let mut bl = adapter.blueprints(&full(), C).unwrap();
        let mut c = adapter.code_host(&full(), C).unwrap();
        ok(laws::blueprints::an_authors_relation_is_given(
            bl.as_mut(),
            bp(no),
            c.as_mut(),
            cn(change),
            Relation::Collaborator,
        ));
    }
}

#[test]
fn blueprints_only_its_own_comment_is_edited_at_every_standing() {
    let people = [
        ("bob", Some(Standing::Admin)),
        ("max", Some(Standing::Maintain)),
        ("wes", Some(Standing::Write)),
        ("tia", Some(Standing::Triage)),
        ("ned", None),
    ];
    let mut actors = vec![(Actor::Operator, OPERATOR)];
    for (login, _) in people {
        actors.push((Actor::Person(PersonKey::new(format!("{login}-key"))), login));
    }
    for (by, login) in &actors {
        for mut world in both() {
            let no = first_blueprint(&world);
            let mut impostor = world.account(FACTORY, Realm::CodeHost);
            impostor.id = Some(AccountId::new("id-factory-before"));
            impostor.kind = AccountKind::Bot;
            for (person, standing) in people {
                world = world.person(&format!("{person}-key"), person);
                if let Some(standing) = standing {
                    world = world.with_account(person, AccountKind::Person, standing);
                }
            }
            let world = world
                .with_account("helper", AccountKind::Bot, Standing::Write)
                .blueprint(no, |b| {
                    b.title("a plan")
                        .author("alice")
                        .comment(FACTORY, "the factory's")
                        .comment(login, "the handle's")
                        .comment("alice", "a person's")
                        .comment("helper", "another bot's")
                        .comment_as(impostor.clone(), "the factory's login's")
                });
            let adapter = probe::adapter(FakeSite::new(&world), Lie::None);
            let mut h = adapter.blueprint_writes(&full(), C).unwrap();
            let mut other = adapter.blueprint_writes(by, C).unwrap();
            let all = h.comments(bp(no), b(10)).unwrap().into_items();
            let id = |body: &str| all.iter().find(|c| c.body == body).unwrap().id.clone();
            let theirs = [
                id("the handle's"),
                id("a person's"),
                id("another bot's"),
                id("the factory's login's"),
            ];
            ok(laws::blueprints::only_its_own_comment_is_edited(
                h.as_mut(),
                other.as_mut(),
                bp(no),
                &id("the factory's"),
                &theirs,
            ));
            let edits: Vec<_> = world
                .wrote()
                .into_iter()
                .filter_map(|r| match r.what {
                    Write::EditComment { id, .. } => Some(id),
                    _ => None,
                })
                .collect();
            assert_eq!(
                edits,
                [id("the factory's")],
                "{login}: the factory's own comment alone is written"
            );
        }
    }
}

#[test]
fn cites_a_link_is_the_items_own() {
    for w in both() {
        let no = first_blueprint(&w);
        let change = first_change(&w);
        let w = w
            .ticket(1, |t| t.title("a ticket"))
            .blueprint(no, |b| b.title("a plan"))
            .change(change, "work", |c| c.title("work"));
        let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
        let mut t = adapter.tickets(&full(), C).unwrap();
        let mut bl = adapter.blueprints(&full(), C).unwrap();
        let mut c = adapter.code_host(&full(), C).unwrap();
        ok(laws::cites::a_link_is_the_items_own(
            t.as_mut(),
            &w.key(1),
            bl.as_mut(),
            bp(no),
            c.as_mut(),
            cn(change),
            Ref::Elsewhere {
                project: ProjectName::new("other/project"),
                item: ItemName::new("other/project 3"),
            },
        ));
    }
}

fn park(no: u64) -> Marker {
    Marker::Park({
        let sha = Sha256::new("b".repeat(64)).unwrap();
        let mut park_marker = ParkMarker::new(bp(no), sha);
        park_marker.step = MarkerWord::new("build").unwrap();
        park_marker.kind = MarkerWord::new("tests").unwrap();
        park_marker
    })
}

/// An unreadable marker is kept across an edit through the write
/// resource, and a cited marker written through it reads back as text.
#[test]
fn markers_an_unreadable_marker_is_kept() {
    let unreadable = Marker::Unreadable {
        kind: MarkerKind::LastAttempt,
    };
    let w = World::split()
        .blueprint(101, |b| b.title("a"))
        .blueprint(111, |b| {
            b.marker(Marker::HoldCleared).marker(unreadable.clone())
        });
    let (_a, mut h) = writes(&w, &full());
    ok(laws::markers::an_unreadable_marker_is_kept(
        h.as_mut(),
        bp(111),
    ));
    for marker in [
        park(101),
        Marker::HoldCleared,
        Marker::Millwright(MillwrightMarker::new(bp(101), MillwrightAction::Finish)),
    ] {
        let typed = tehas_ports::fake::marker_text(&marker);
        ok(laws::markers::a_cited_marker_is_no_marker(
            h.as_mut(),
            bp(101),
            &marker,
            &typed,
        ));
    }
    // A body with no marker that reads is no fixture of the law.
    let w = World::split().blueprint(102, |b| b.marker(unreadable.clone()));
    let (_a, mut h) = writes(&w, &full());
    let e = laws::markers::an_unreadable_marker_is_kept(h.as_mut(), bp(102)).unwrap_err();
    assert!(e.what.contains("no marker that reads"), "{}", e.what);
}

#[test]
fn delta_blueprints_page_on() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w
            .blueprint(no, |b| b.comment("alice", "a").comment("bob", "b"))
            .blueprint(no + 1, |b| b.title("two"))
            .blueprint(no + 2, |b| b.title("three").comment("carol", "c"));
        let (_a, mut h) = reads(&w, Lie::None);
        for page in [1, 2] {
            ok(laws::delta::blueprints_page_on(h.as_mut(), None, b(page)));
        }
        let first = h.delta(None, b(1)).unwrap();
        assert!(first.more);
        ok(laws::delta::blueprints_page_on(
            h.as_mut(),
            Some(&first.next),
            b(1),
        ));
        // A page past the bound the host asked for is cut, never taken.
        let (_a, mut lying) = reads(&w, Lie::Page([3, 3]));
        assert_eq!(
            lying.delta(None, b(2)).map(drop),
            Err(Outcome::Unread(Unread::Cut))
        );
    }
}

/// A list read through the component holds no more than was asked.
#[test]
fn a_blueprints_list_is_held_to_what_was_asked() {
    let w = World::split().blueprint(101, |b| {
        b.title("a plan")
            .comment("alice", "a")
            .comment("bob", "b")
            .comment("carol", "c")
    });
    let fake = FakeSite::new(&w);
    probe::held_to_what_was_asked(
        "comments",
        |n| probe::of_whole(fake.blueprints(&full(), C).unwrap().comments(bp(101), b(n))),
        |n| probe::of_whole(reads(&w, Lie::Twice).1.comments(bp(101), b(n))),
    );
    let n32 = |n: u32| std::num::NonZeroU32::new(n).unwrap();
    probe::held_to_what_was_asked(
        "search",
        |n| {
            probe::of_took(fake.blueprints(&full(), C).unwrap().search(
                "plan",
                Within::Everything,
                None,
                n32(n),
            ))
        },
        |n| {
            probe::of_took(
                reads(&w, Lie::Twice)
                    .1
                    .search("plan", Within::Everything, None, n32(n)),
            )
        },
    );
}

/// What a blueprint with these files is, and each file's bytes.
fn with_files(w: World) -> (World, u64) {
    let no = first_blueprint(&w);
    let w = w.blueprint(no, |b| {
        b.attachment("plan.pdf", b"%PDF-1.7 the plan")
            .pasted(b"\x89PNG a picture")
    });
    (w, no)
}

/// The sink's round trip: the component answers the request for the
/// attachment, the shim sends it through the store's `http`, and the bytes
/// the caller's writer holds are the fake's own, each file's, at most
/// `limit` of them.
#[test]
fn fetch_crosses_as_a_request_the_host_sends() {
    for w in both() {
        let (w, no) = with_files(w);
        let fake = FakeSite::new(&w);
        let mut direct = fake.blueprints(&full(), C).unwrap();
        let (_a, mut h) = reads(&w, Lie::None);
        let files = h.attachments(bp(no)).unwrap().into_items();
        assert_eq!(files.len(), 2);
        for file in &files {
            let mut want = Vec::new();
            direct.fetch(&file.id, 1 << 20, &mut want).unwrap();
            assert!(!want.is_empty());
            let mut have = Vec::new();
            h.fetch(&file.id, 1 << 20, &mut have).unwrap();
            assert_eq!(have, want, "{:?}", file.id);
            // At the file's own length it is whole; one byte less is too
            // large, and nothing is written.
            let len = want.len() as u64;
            let mut exact = Vec::new();
            h.fetch(&file.id, len, &mut exact).unwrap();
            assert_eq!(exact, want);
            // One byte less is refused by the host holding the file,
            // which answers the ports' too large and writes nothing.
            let mut short = Vec::new();
            assert_eq!(
                h.fetch(&file.id, len - 1, &mut short),
                Err(Outcome::Unread(Unread::TooLarge))
            );
            assert!(short.is_empty());
        }
        let mut none = Vec::new();
        assert_eq!(
            h.fetch(&AttachmentId::new("no-such-file"), 1 << 20, &mut none),
            Err(Outcome::NotFound),
            "the component's own refusal is its answer, and nothing is sent"
        );
        assert!(none.is_empty());
        // The write handle fetches through its reads.
        let (_a, mut wr) = writes(&w, &full());
        let mut have = Vec::new();
        wr.fetch(&files[0].id, 1 << 20, &mut have).unwrap();
        let mut want = Vec::new();
        direct.fetch(&files[0].id, 1 << 20, &mut want).unwrap();
        assert_eq!(have, want);
    }
}

/// The host holds the answer to the caller's limit, and reads the status
/// and the gate's error in the ports' words.
#[test]
fn a_sinks_answer_is_read_by_the_host() {
    let (w, no) = with_files(World::split());
    let id = {
        let (_a, mut h) = reads(&w, Lie::None);
        h.attachments(bp(no)).unwrap().into_items()[0].id.clone()
    };
    let fetch = |lie: Lie, limit: u64| {
        let (_a, mut h) = reads(&w, lie);
        let mut into = Vec::new();
        let answer = h.fetch(&id, limit, &mut into);
        (answer, into)
    };
    // The host's own answer of more than the limit is too large, though
    // the adapter was asked for no more.
    let over = Outcome::Unread(Unread::TooLarge);
    let (answer, into) = fetch(Lie::Sink(200, vec![7; 64]), 1 << 20);
    assert_eq!((answer, into), (Ok(()), vec![7; 64]));
    let (answer, into) = fetch(Lie::Sink(200, vec![7; 64]), 63);
    assert_eq!(answer, Err(over.clone()));
    assert!(into.is_empty());
    for (status, want) in [
        (404, Outcome::NotFound),
        (410, Outcome::NotFound),
        (401, Outcome::SignedOut),
        (403, Outcome::Forbidden),
        (
            503,
            Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::Maybe,
            },
        ),
        (
            599,
            Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::Maybe,
            },
        ),
        (302, Outcome::Unread(Unread::Malformed)),
    ] {
        let (answer, into) = fetch(Lie::Sink(status, b"no file".to_vec()), 1 << 20);
        assert_eq!(answer, Err(want), "{status}");
        assert!(into.is_empty(), "{status} wrote its body");
    }
    for (e, want) in [
        (
            HttpError::Refused(Rule::Route),
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            HttpError::RefusedAfterSend(Rule::Writes),
            Outcome::Refused(Refusal::Invalid),
        ),
        (
            HttpError::Timeout(WSent::Maybe),
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            },
        ),
        (
            HttpError::Unavailable(WSent::No),
            Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::No,
            },
        ),
        (HttpError::TooLarge, over.clone()),
        (HttpError::Cut, Outcome::Unread(Unread::Cut)),
        (HttpError::Spent, Outcome::Unread(Unread::Cut)),
    ] {
        let (answer, _) = fetch(Lie::SinkError(e), 1 << 20);
        assert_eq!(answer, Err(want), "{e:?}");
    }
    // A writer that will not take the bytes: what it holds is not whole.
    struct Full;
    impl std::io::Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let (_a, mut h) = reads(&w, Lie::None);
    assert_eq!(
        h.fetch(&id, 1 << 20, &mut Full),
        Err(Outcome::Unread(Unread::Malformed))
    );
}

/// Only a 200 answer is the whole file. A 204 has no file and a 206 holds
/// part of one, so each, as any other 2xx, is malformed and writes nothing.
#[test]
fn only_a_200_answer_is_a_sinks_whole_file() {
    let (w, no) = with_files(World::split());
    let id = {
        let (_a, mut h) = reads(&w, Lie::None);
        h.attachments(bp(no)).unwrap().into_items()[0].id.clone()
    };
    let fetch = |status: u16| {
        let (_a, mut h) = reads(&w, Lie::Sink(status, b"part of a file".to_vec()));
        let mut into = Vec::new();
        let answer = h.fetch(&id, 1 << 20, &mut into);
        (answer, into)
    };
    assert_eq!(fetch(200), (Ok(()), b"part of a file".to_vec()));
    for status in [204, 206, 201, 299] {
        let (answer, into) = fetch(status);
        assert_eq!(answer, Err(Outcome::Unread(Unread::Malformed)), "{status}");
        assert!(into.is_empty(), "{status} wrote its body");
    }
}

/// Past its view's deadline a fetch is not asked and not sent.
#[test]
fn a_fetch_past_its_deadline_sends_nothing() {
    let (w, no) = with_files(World::split());
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Sink(200, b"bytes".to_vec()));
    let id = adapter
        .blueprints(&full(), C)
        .unwrap()
        .attachments(bp(no))
        .unwrap()
        .into_items()[0]
        .id
        .clone();
    let view = adapter.until(At::new(1));
    let mut h = view.blueprints(&full(), C).unwrap();
    let mut into = Vec::new();
    assert_eq!(
        h.fetch(&id, 1 << 20, &mut into),
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No,
        })
    );
    assert!(into.is_empty());
}

/// A port's report of `calls` calls that answered `outcome`.
fn report(outcome: Outcome, calls: u32) -> Report {
    let mut r = Report::new(PortName::Blueprints, outcome);
    r.calls = calls;
    r
}

/// What the fake recorded of the last write it applied.
fn last_write(w: &World) -> Write {
    w.wrote().pop().expect("a write was applied").what
}

/// A marker and the drop that takes it off.
fn dropped(marker: &Marker) -> (MarkerKind, Option<MarkerKey>) {
    (marker.kind(), marker.key())
}

#[test]
fn the_blueprint_write_and_its_read_handle_are_opened_for_the_same_actor_and_caller() {
    const PAIRED: Caller = Caller::new("test.adapter.paired");
    let by = Actor::Ours(Scope::Cycle);
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| b.title("a plan"));
        let site = FakeSite::new(&w);
        let adapter = probe::adapter(site.clone(), Lie::None);
        let mut h = adapter.blueprint_writes(&by, PAIRED).unwrap();
        let sent = w.sent();
        assert!(h.comments(bp(no), b(10)).is_ok());
        // A cycle comments with no marker.
        assert!(h.comment(bp(no), "a comment", &[]).is_ok());
        assert_eq!(w.sent() - sent, 2, "one read and one write sent");
        assert_eq!(w.sent_by(&by), 2, "both as the cycle");
        let rows: Vec<_> = site
            .meter()
            .into_iter()
            .map(|r| (r.caller, r.port, r.pool, r.calls))
            .collect();
        assert_eq!(
            rows,
            vec![
                (PAIRED, PortName::Blueprints, Pool::Calls, 1),
                (PAIRED, PortName::Blueprints, Pool::Writes, 1),
            ]
        );
    }
}

#[test]
fn the_blueprint_reports_of_the_reads_come_first_then_the_writes() {
    let by = Actor::Ours(Scope::Cycle);
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| b.title("a plan"));
        let (_a, mut h) = writes(&w, &by);
        let read = h.blueprint(bp(9999), Depth::All).map(drop).unwrap_err();
        // A cycle's comment that carries a marker is refused, but the
        // request is sent.
        let wrote = h
            .comment(bp(no), "more", &[Marker::HoldCleared])
            .map(drop)
            .unwrap_err();
        assert_ne!(read, wrote, "the two reports tell apart");
        assert_eq!(
            h.take_reports().unwrap(),
            vec![report(read, 1), report(wrote, 1)]
        );
        assert_eq!(h.take_reports().unwrap(), vec![], "a report is taken once");
    }
}

/// Each write that traps is the port's failure, writes nothing, and is
/// counted under the blueprints port: the read's by the read handle,
/// first, and the writes' by the write resource, after it.
#[test]
fn a_trap_through_the_blueprint_writes_is_the_ports_failure() {
    let trapped = tehas_adapter_api::shim::TRAPPED;
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| b.title("a plan").comment(FACTORY, "ours"));
        let adapter = probe::adapter(FakeSite::new(&w), Lie::Trap);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        let rev = Revision::new("r1");
        let new = NewBlueprint {
            title: "another".into(),
            body: Body::Text("Do it.".into()),
            markers: vec![],
        };
        let edit = MarkerEdit::default();
        let id = CommentId::new("a-comment");
        assert_eq!(h.open(&new).map(drop), Err(trapped.clone()));
        assert_eq!(
            h.edit(bp(no), Some("t"), None, &edit, &rev).map(drop),
            Err(trapped.clone())
        );
        assert_eq!(
            h.comment(bp(no), "a comment", &[]).map(drop),
            Err(trapped.clone())
        );
        assert_eq!(
            h.edit_comment(&id, "edited", &edit, &rev).map(drop),
            Err(trapped.clone())
        );
        assert_eq!(
            h.blueprint(bp(no), Depth::All).map(drop),
            Err(trapped.clone())
        );
        // The edit of a comment reads its author first, on the read
        // handle, and that read traps: two traps there, three on writes.
        assert_eq!(
            h.take_reports().unwrap(),
            vec![report(trapped.clone(), 2), report(trapped.clone(), 3)]
        );
        assert_eq!(h.take_reports().unwrap(), vec![], "a report is taken once");
        assert!(w.wrote().is_empty(), "a trap writes nothing");
    }
}

/// The fake can be armed to fail the take itself: with
/// `on_take_reports` the take answers the fault's own outcome and
/// invents no rows, so no caller can read a broken take as the site
/// having met nothing.
#[test]
fn the_armed_take_of_the_met_outcomes_answers_the_fault_and_invents_no_rows() {
    let w = World::same_item();
    let site = Faulty::new(FakeSite::new(&w)).on_take_reports(Fault::Unreachable);
    let mut h = site.blueprint_writes(&full(), C).unwrap();
    assert_eq!(
        h.take_reports().err(),
        Some(Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::No,
        }),
        "the take answers the fault the fake was armed with"
    );
}

#[test]
fn an_opened_blueprint_is_written_as_asked() {
    for w in both() {
        let (_a, mut h) = writes(&w, &full());
        let new = NewBlueprint {
            title: "a plan".into(),
            body: Body::Text("Do it.".into()),
            markers: vec![Marker::HoldCleared],
        };
        let posted = h.open(&new).unwrap();
        assert_eq!(last_write(&w), Write::OpenBlueprint(new));
        let held = h.blueprint(posted.id, Depth::All).unwrap();
        assert_eq!(
            (held.title.as_str(), held.body.as_str(), held.markers),
            ("a plan", "Do it.", vec![Marker::HoldCleared])
        );
    }
}

#[test]
fn a_blueprint_edit_is_written_as_asked() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| {
            b.title("a plan").body("Do it.").marker(Marker::HoldCleared)
        });
        let (_a, mut h) = writes(&w, &full());
        let since = h.blueprint(bp(no), Depth::All).unwrap().revision;
        let markers = MarkerEdit {
            set: vec![park(no)],
            drop: vec![dropped(&Marker::HoldCleared)],
        };
        h.edit(
            bp(no),
            Some("the plan"),
            Some("Do it now."),
            &markers,
            &since,
        )
        .unwrap();
        assert_eq!(
            last_write(&w),
            Write::EditBlueprint {
                no: bp(no),
                title: Some("the plan".into()),
                body: Some(Body::Text("Do it now.".into())),
                markers,
                since,
            }
        );
        let held = h.blueprint(bp(no), Depth::All).unwrap();
        assert_eq!(held.markers, vec![park(no)]);
        // Neither title nor body: each is sent as not asked.
        let since = held.revision;
        h.edit(bp(no), None, None, &MarkerEdit::default(), &since)
            .unwrap();
        assert_eq!(
            last_write(&w),
            Write::EditBlueprint {
                no: bp(no),
                title: None,
                body: None,
                markers: MarkerEdit::default(),
                since,
            }
        );
    }
}

#[test]
fn a_blueprint_comment_is_written_with_its_markers() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| b.title("a plan"));
        let (_a, mut h) = writes(&w, &full());
        let markers = vec![park(no), Marker::HoldCleared];
        let posted = h.comment(bp(no), "with markers", &markers).unwrap();
        assert_eq!(
            last_write(&w),
            Write::Comment {
                on: bp(no),
                body: Body::Text("with markers".into()),
                markers: markers.clone(),
            }
        );
        let held = h.comments_by_id(std::slice::from_ref(&posted.id));
        assert_eq!(held[0].1.clone().map(|c| c.markers), Ok(markers));
    }
}

#[test]
fn a_comment_edit_is_written_with_its_marker_edit() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| b.title("a plan"));
        let (_a, mut h) = writes(&w, &full());
        let id = h.comment(bp(no), "first", &[park(no)]).unwrap().id;
        let since = h.comments_by_id(std::slice::from_ref(&id))[0]
            .1
            .clone()
            .unwrap()
            .revision;
        let markers = MarkerEdit {
            set: vec![Marker::HoldCleared],
            drop: vec![dropped(&park(no))],
        };
        h.edit_comment(&id, "first, edited", &markers, &since)
            .unwrap();
        assert_eq!(
            last_write(&w),
            Write::EditComment {
                id: id.clone(),
                body: Body::Text("first, edited".into()),
                markers,
                since,
            }
        );
        let held = h.comments_by_id(std::slice::from_ref(&id));
        assert_eq!(
            held[0].1.clone().map(|c| c.markers),
            Ok(vec![Marker::HoldCleared])
        );
    }
}

/// A blueprint read through the component is the fake's own, its editor
/// with it.
#[test]
fn a_blueprints_editor_is_read() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| b.title("a plan").body("Do it."));
        let (_a, mut h) = writes(&w, &full());
        let since = h.blueprint(bp(no), Depth::All).unwrap().revision;
        h.edit(
            bp(no),
            None,
            Some("Do it now."),
            &MarkerEdit::default(),
            &since,
        )
        .unwrap();
        let direct = FakeSite::new(&w)
            .blueprints(&full(), C)
            .unwrap()
            .blueprint(bp(no), Depth::All)
            .unwrap();
        assert!(direct.editor.is_some(), "the fake names the editor");
        assert_eq!(h.blueprint(bp(no), Depth::All), Ok(direct));
    }
}

/// A blueprint's comments read through the component are held to the
/// depth's window: more than the window is cut, never taken, and a whole
/// window that says more waits is cut too.
#[test]
fn a_blueprints_comments_are_held_to_the_depths_window() {
    let w = World::split().blueprint(101, |b| {
        b.title("a plan")
            .comment("alice", "a")
            .comment("bob", "b")
            .comment("carol", "c")
    });
    let fake = FakeSite::new(&w);
    let last = |n: u32| Depth::Last {
        notes: std::num::NonZeroU32::new(n).unwrap(),
    };
    probe::held_to_what_was_asked(
        "a blueprint's comments",
        |n| {
            probe::of_took(
                fake.blueprints(&full(), C)
                    .unwrap()
                    .blueprint(bp(101), last(n))
                    .map(|b| b.comments),
            )
        },
        |n| {
            probe::of_took(
                reads(&w, Lie::Twice)
                    .1
                    .blueprint(bp(101), last(n))
                    .map(|b| b.comments),
            )
        },
    );
    assert_eq!(
        reads(&w, Lie::More)
            .1
            .blueprint(bp(101), Depth::All)
            .map(drop),
        Err(Outcome::Unread(Unread::Cut))
    );
}

/// What an edit of a comment reaches the adapter with: the fake behind a
/// `Faulty` that counts the calls the probe hands it, a read of the
/// comments by id answering `read` where given, each handle's bot id
/// `bot`.
fn edit_rig(w: &World, read: Option<Fault>, bot: Option<u64>) -> (Arc<Faulty<FakeSite>>, Adapter) {
    rig(w, Lie::None, read, bot, None)
}

/// `edit_rig` through a probe that lies with `lie`, its writes pinned to
/// `pin`.
fn rig(
    w: &World,
    lie: Lie,
    read: Option<Fault>,
    bot: Option<u64>,
    pin: Option<ProjectId>,
) -> (Arc<Faulty<FakeSite>>, Adapter) {
    let mut site = Faulty::new(FakeSite::new(w));
    if let Some(fault) = read {
        site = site.on(Op::Blueprints(BlueprintsOp::CommentsById), fault);
    }
    let site = Arc::new(site);
    let gives = probe::HostGives {
        bot: Arc::new(bot.and_then(std::num::NonZeroU64::new)),
        pin,
        ..probe::HostGives::new(Arc::new(SameItem))
    };
    let adapter = probe::made_linked(
        Arc::clone(&site),
        lie,
        Arc::default(),
        probe::MEMORY,
        probe::Kind::Forward,
        gives,
    )
    .expect("the probe answers the world");
    (site, adapter)
}

/// A blueprint with a comment by each of the factory, a person and
/// another bot, and the id of the one whose body is `body`.
fn commented(w: &World) -> (World, impl Fn(&str) -> CommentId) {
    let no = first_blueprint(w);
    let w = w
        .clone()
        .with_account("helper", AccountKind::Bot, Standing::Write)
        .blueprint(no, |b| {
            b.title("a plan")
                .comment(FACTORY, "the factory's")
                .comment("alice", "a person's")
                .comment("helper", "another bot's")
        });
    let all = FakeSite::new(&w)
        .blueprints(&full(), C)
        .unwrap()
        .comments(bp(no), b(10))
        .unwrap()
        .into_items();
    let id = move |body: &str| all.iter().find(|c| c.body == body).unwrap().id.clone();
    (w, id)
}

const EDITS: Op = Op::Blueprints(BlueprintsOp::EditComment);

/// An edit of comment `id` at the revision the handle reads, or at one
/// that reads nothing where it reads none.
fn edit(h: &mut (dyn BlueprintWrites + Send), id: &CommentId) -> Got<WebLink> {
    let none = MarkerEdit {
        set: vec![],
        drop: vec![],
    };
    let since = h.comments_by_id(std::slice::from_ref(id))[0]
        .1
        .as_ref()
        .map_or(Revision::new("r"), |c| c.revision.clone());
    h.edit_comment(id, "edited", &none, &since)
}

const FACTORY_BOT: Option<u64> = Some(tehas_ports::fake::FACTORY_ID);

#[test]
fn edit_comment_of_another_author_is_forbidden_and_sends_nothing() {
    for w in both() {
        let (w, id) = commented(&w);
        let (site, adapter) = edit_rig(&w, None, FACTORY_BOT);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        for body in ["a person's", "another bot's"] {
            assert_eq!(
                edit(h.as_mut(), &id(body)),
                Err(Outcome::Forbidden),
                "{body}"
            );
        }
        assert_eq!(site.calls(EDITS), 0, "no edit reached the adapter");
    }
}

#[test]
fn edit_comment_whose_author_is_not_read_sends_nothing() {
    for w in both() {
        let (w, id) = commented(&w);
        let (site, adapter) = edit_rig(&w, Some(Fault::Timeout), FACTORY_BOT);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        let got = edit(h.as_mut(), &id("the factory's"));
        assert!(
            matches!(got, Err(Outcome::Unavailable { .. })),
            "the read's own failure: {got:?}"
        );
        assert_eq!(site.calls(EDITS), 0, "no edit reached the adapter");
    }
}

#[test]
fn edit_comment_of_a_handle_not_the_factorys_is_forbidden() {
    for w in both() {
        let (w, id) = commented(&w);
        let (site, adapter) = edit_rig(&w, None, FACTORY_BOT);
        let mut h = adapter.blueprint_writes(&Actor::Operator, C).unwrap();
        assert_eq!(
            edit(h.as_mut(), &id("the factory's")),
            Err(Outcome::Forbidden)
        );
        assert_eq!(site.calls(EDITS), 0, "no edit reached the adapter");
    }
}

#[test]
fn edit_comment_with_no_bot_id_is_forbidden() {
    for w in both() {
        let (w, id) = commented(&w);
        let (site, adapter) = edit_rig(&w, None, None);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        assert_eq!(
            edit(h.as_mut(), &id("the factory's")),
            Err(Outcome::Forbidden)
        );
        assert_eq!(site.calls(EDITS), 0, "no edit reached the adapter");
    }
}

#[test]
fn edit_comment_of_its_own_comment_is_sent_once() {
    for w in both() {
        let (w, id) = commented(&w);
        let (site, adapter) = edit_rig(&w, None, FACTORY_BOT);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        assert!(edit(h.as_mut(), &id("the factory's")).is_ok());
        assert_eq!(site.calls(EDITS), 1, "one edit reached the adapter");
    }
}

/// The gate's rule of the comment edit runs on what the entry brings:
/// the edit entry alone names the factory's own account id, and every
/// other entry, the author read among it, enters with none.
#[test]
fn only_the_edit_entry_names_the_bot() {
    for w in both() {
        let (w, id) = commented(&w);
        let entered: probe::Entered = Arc::new(std::sync::Mutex::new(Vec::new()));
        let site = Arc::new(Faulty::new(FakeSite::new(&w)));
        let gives = probe::HostGives {
            bot: Arc::new(std::num::NonZeroU64::new(tehas_ports::fake::FACTORY_ID)),
            entered: entered.clone(),
            ..probe::HostGives::new(Arc::new(SameItem))
        };
        let adapter = probe::made_linked(
            Arc::clone(&site),
            Lie::None,
            Arc::default(),
            probe::MEMORY,
            probe::Kind::Forward,
            gives,
        )
        .expect("the probe answers the world");
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        let got = edit(h.as_mut(), &id("the factory's"));
        assert!(got.is_ok(), "the own edit goes through: {got:?}");
        let log = entered.lock().unwrap_or_else(|p| p.into_inner()).clone();
        let bot = std::num::NonZeroU64::new(tehas_ports::fake::FACTORY_ID);
        let edits: Vec<_> = log
            .iter()
            .filter(|(m, _)| m.as_deref() == Some("blueprint-writes.edit_comment"))
            .collect();
        assert_eq!(edits.len(), 1, "the write entered once: {log:?}");
        assert_eq!(
            *edits[0],
            (Some("blueprint-writes.edit_comment".to_string()), bot),
            "the edit entry names the factory's id"
        );
        for (method, with) in log
            .iter()
            .filter(|(m, _)| m.as_deref() != Some("blueprint-writes.edit_comment"))
        {
            assert_eq!(*with, None, "{method:?} entered with no bot");
        }
        assert!(
            log.iter()
                .any(|(m, _)| m.as_deref() == Some("blueprints.comments_by_id")),
            "the author read entered: {log:?}"
        );
    }
}

/// A component that names one author of a batch `ours` fails the whole
/// answer: no key reads, not even one whose author is the factory's by
/// the bot id.
#[test]
fn a_components_ours_fails_every_comment_of_the_batch() {
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| {
            b.title("a plan")
                .comment(FACTORY, "first")
                .comment(FACTORY, "second")
        });
        let (_a, mut h) = reads(&w, Lie::None);
        let all = h.comments(bp(no), b(10)).unwrap().into_items();
        let ids: Vec<CommentId> = all.into_iter().map(|c| c.id).collect();
        let read = h.comments_by_id(&ids);
        assert!(read.iter().all(|(_, c)| c.is_ok()), "honest: {read:?}");
        let (_a, mut h) = reads(&w, Lie::Ours);
        let read = h.comments_by_id(&ids);
        assert_eq!(read.len(), 2);
        for (id, c) in read {
            assert_eq!(c, Err(Outcome::Unread(Unread::Malformed)), "{id:?}");
        }
    }
}

const READS: Op = Op::Blueprints(BlueprintsOp::CommentsById);

#[test]
fn edit_comment_of_a_comment_with_no_author_is_forbidden() {
    for w in both() {
        let (w, id) = commented(&w);
        let (site, adapter) = rig(&w, Lie::NoAuthor, None, FACTORY_BOT, None);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        let got = edit(h.as_mut(), &id("the factory's"));
        assert_eq!(got, Err(Outcome::Forbidden));
        assert_eq!(site.calls(EDITS), 0, "no edit reached the adapter");
    }
}

/// Another bot with an id in canonical decimal, and a person who holds
/// the bot's id: neither is the factory, and nothing is sent.
#[test]
fn edit_comment_of_another_id_or_a_person_with_the_bot_id_is_forbidden() {
    let as_ = |kind, id: u64| {
        let mut a = Account::new(Realm::CodeHost, Login::new("tehas-bot"), kind);
        a.id = Some(AccountId::new(id.to_string()));
        a
    };
    let factory = tehas_ports::fake::FACTORY_ID;
    for w in both() {
        let no = first_blueprint(&w);
        let w = w.blueprint(no, |b| {
            b.title("a plan")
                .comment_as(as_(AccountKind::Bot, factory + 1), "another id")
                .comment_as(as_(AccountKind::Person, factory), "a person")
        });
        let (site, adapter) = edit_rig(&w, None, FACTORY_BOT);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        let all = h.comments(bp(no), b(10)).unwrap().into_items();
        assert_eq!(all.len(), 2);
        for c in all {
            assert_eq!(
                edit(h.as_mut(), &c.id),
                Err(Outcome::Forbidden),
                "{}",
                c.body
            );
        }
        assert_eq!(site.calls(EDITS), 0, "no edit reached the adapter");
    }
}

/// A wrong pin refuses the edit as it refuses every write, before the
/// author is read.
#[test]
fn edit_comment_under_a_wrong_pin_reads_no_author() {
    for w in both() {
        let (w, id) = commented(&w);
        let pin = Some(ProjectId::new("another"));
        let (site, adapter) = rig(&w, Lie::None, None, FACTORY_BOT, pin);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        let none = MarkerEdit {
            set: vec![],
            drop: vec![],
        };
        let got = h.edit_comment(&id("the factory's"), "x", &none, &Revision::new("r1"));
        assert_eq!(got, Err(Outcome::Unread(Unread::Inconsistent)));
        assert_eq!(site.calls(READS), 0, "no author read");
        assert_eq!(site.calls(EDITS), 0, "no edit reached the adapter");
    }
}

/// Where every part of a batched read that answers as one read fails,
/// the read's own failure is the read's: the first failure the parts
/// met, so the poll ends as it does today when the supplier is down,
/// and no part beside the failed one is asked (tehas-app/tehas-factory#5604).
#[test]
fn body_edits_together_whose_parts_all_fail_is_the_first_failure() {
    let w = World::same_item();
    let of = Op::Blueprints(BlueprintsOp::BodyEditsOf);
    let site = Arc::new(
        Faulty::new(FakeSite::new(&w))
            .on(of, Fault::Timeout)
            .times(1)
            .on(of, Fault::Unreachable),
    );
    let adapter = probe::adapter(Arc::clone(&site), Lie::None);
    let mut h = adapter.blueprints(&full(), C).unwrap();
    let nos: Vec<BlueprintNo> = (1..=23).filter_map(BlueprintNo::new).collect();
    assert_eq!(
        h.body_edits_together(&nos, b(50)),
        Err(Fault::Timeout.outcome()),
        "the read is the first failure"
    );
    assert_eq!(site.calls(of), 1, "no part beside the failed one was asked");
}

/// Three numbers of the aliased document and a site that is away: the
/// failure names no one number, so it fails the read itself, at the one
/// part asked (tehas-app/tehas-factory#5604).
#[test]
fn body_edits_together_of_three_numbers_at_an_away_site_is_the_failure() {
    let w = World::same_item();
    let of = Op::Blueprints(BlueprintsOp::BodyEditsOf);
    let site = Arc::new(Faulty::new(FakeSite::new(&w)).on(of, Fault::Unreachable));
    let adapter = probe::adapter(Arc::clone(&site), Lie::None);
    let mut h = adapter.blueprints(&full(), C).unwrap();
    let nos: Vec<BlueprintNo> = (1..=3).filter_map(BlueprintNo::new).collect();
    assert_eq!(
        h.body_edits_together(&nos, b(50)),
        Err(Fault::Unreachable.outcome()),
        "the read is the failure the site names no one number for"
    );
    assert_eq!(site.calls(of), 1, "the one part was asked");
}

/// Twenty-three numbers whose second part times out: the read fails with
/// the Timeout, as the whole of the aliased document stands no higher
/// than the part the site could not answer (tehas-app/tehas-factory#5604).
#[test]
fn body_edits_together_whose_second_part_times_out_is_the_timeout() {
    let w = World::same_item();
    let of = Op::Blueprints(BlueprintsOp::BodyEditsOf);
    let site = Arc::new(
        Faulty::new(FakeSite::new(&w))
            .on(of, Fault::Timeout)
            .after(1)
            .times(1),
    );
    let adapter = probe::adapter(Arc::clone(&site), Lie::None);
    let mut h = adapter.blueprints(&full(), C).unwrap();
    let nos: Vec<BlueprintNo> = (1..=23).filter_map(BlueprintNo::new).collect();
    assert_eq!(
        h.body_edits_together(&nos, b(50)),
        Err(Fault::Timeout.outcome()),
        "the failed part fails the read with its word"
    );
    assert_eq!(site.calls(of), 2, "no part is asked past the failed one");
}

/// An adapter on `w` whose writes are pinned and whose every port call takes
/// over a second, and the ends the shim gave those calls since last asked.
fn slow(w: &World) -> (Adapter, impl Fn() -> Vec<At>) {
    let ends = probe::Ends::default();
    let gives = probe::HostGives {
        bot: Arc::new(FACTORY_BOT.and_then(std::num::NonZeroU64::new)),
        pin: Some(w.project_id()),
        slow: Some(Arc::clone(&ends)),
        ..probe::HostGives::new(Arc::new(SameItem))
    };
    let adapter = probe::made_linked(
        FakeSite::new(w),
        Lie::None,
        Arc::default(),
        probe::MEMORY,
        probe::Kind::Forward,
        gives,
    )
    .expect("the probe answers the world");
    (adapter, move || std::mem::take(&mut *ends.lock().unwrap()))
}

/// The parts of a read of many keys share the one bound of a served call,
/// which is what the caller waits for.
#[test]
fn the_parts_of_a_read_end_together() {
    let (adapter, ends) = slow(&World::same_item());
    let mut h = adapter.blueprints(&full(), C).unwrap();
    let nos: Vec<BlueprintNo> = (1..=23).filter_map(BlueprintNo::new).collect();
    ends();
    assert_eq!(h.several(&nos, Depth::Cut { notes: 0 }).len(), 23);
    let got = ends();
    assert_eq!(got.len(), 3, "ten numbers to a part");
    assert!(got.iter().all(|e| *e == got[0]), "{got:?}");

    let mut h = adapter.code_host(&full(), C).unwrap();
    let filter = ChangeFilter {
        numbers: (1..=23).filter_map(ChangeNo::new).collect(),
        ..Default::default()
    };
    ends();
    h.changes(&filter, b(50)).expect("the changes are read");
    let got = ends();
    assert_eq!(got.len(), 3, "ten numbers to a part");
    assert!(got.iter().all(|e| *e == got[0]), "{got:?}");
}

/// A second from now, by the host's clock, taken at the start of a fresh
/// second: the bound a slow call, which takes over one, will pass, while
/// what is asked at once begins before it, however late in its second the
/// law began.
pub(crate) fn soon() -> At {
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
    };
    let late = now().subsec_nanos();
    std::thread::sleep(std::time::Duration::from_nanos(u64::from(
        1_000_000_000 - late,
    )));
    At::new(i64::try_from(now().as_secs()).unwrap() + 1)
}

/// What a call at or past its deadline answers: never entered, so nothing
/// was sent.
const TIMEOUT: Outcome = Outcome::Unavailable {
    why: Passing::Timeout,
    sent: Sent::No,
};

/// The parts of a batched read share the one bound of the served call:
/// a part that would begin after it is not asked, and its keys answer
/// the timeout with nothing sent, while the part read before the bound
/// keeps its answers.
#[test]
fn a_part_of_a_batched_read_that_begins_past_the_bound_is_not_asked() {
    let (adapter, ends) = slow(&World::same_item());
    let view = adapter.until(soon());
    let mut h = view.blueprints(&full(), C).unwrap();
    let nos: Vec<BlueprintNo> = (1..=23).filter_map(BlueprintNo::new).collect();
    ends();
    let got = h.several(&nos, Depth::Cut { notes: 0 });
    let asked = ends();
    assert_eq!(
        asked.len(),
        1,
        "the two parts that begin past the bound are not asked"
    );
    assert_eq!(got.len(), 23, "every key is answered");
    for (i, (_, d)) in got.iter().enumerate() {
        if i < 10 {
            if let Err(o) = d {
                assert_ne!(
                    *o, TIMEOUT,
                    "the part asked before the bound keeps its answers"
                );
            }
        } else {
            assert_eq!(*d, Err(TIMEOUT), "key {i} of a part never asked");
        }
    }
}

/// A write shares the bound with what is asked before it, the pin's question
/// and the author of a comment: with one of its own it could go out after the
/// caller gave it up, looked for it and sent it again.
#[test]
fn a_write_ends_with_the_questions_before_it() {
    let (w, id) = commented(&World::same_item());
    let (adapter, ends) = slow(&w);
    let mut h = adapter.blueprint_writes(&full(), C).unwrap();
    ends();
    h.comment(bp(first_blueprint(&w)), "a note", &[])
        .expect("the note is made");
    let got = ends();
    assert_eq!(got.len(), 2, "the pin's question, then the write");
    assert_eq!(got[0], got[1], "the write ends with its question");

    let mut h = adapter.blueprint_writes(&full(), C).unwrap();
    ends();
    edit(h.as_mut(), &id("the factory's")).expect("the comment is edited");
    let got = ends();
    assert_eq!(
        got.len(),
        4,
        "the law's own read, the pin, the author, the edit"
    );
    assert_eq!(got[1], got[3], "the edit ends with the whole call");
}

/// The write's end is the end of its question too: when the question is
/// answered past the bound they share, the call ends there and the write
/// is not asked: the caller has given the call up, and a retry of it
/// could make the write twice.
#[test]
fn a_write_answered_past_the_bound_of_its_pin_question_is_not_asked() {
    let (w, _id) = commented(&World::same_item());
    let (adapter, ends) = slow(&w);
    let view = adapter.until(soon());
    let mut h = view.blueprint_writes(&full(), C).unwrap();
    ends();
    let got = h.comment(bp(first_blueprint(&w)), "a note", &[]);
    let asked = ends();
    assert_eq!(
        got,
        Err(TIMEOUT),
        "the call ends where its question went past the bound"
    );
    assert_eq!(
        asked.len(),
        1,
        "the pin's question is asked, the write past the bound is not"
    );
}
