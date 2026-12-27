//! The ports' laws of the code host, run against a component: the probe
//! answers the world's `code-host` resource from the ports' fakes, and the
//! shim reads it back as `tehas_ports::CodeHost`. Each law is the one
//! `console/ports/tests/laws.rs` runs on the fake, unchanged, with its
//! fixtures. Beside them, what the shim holds a code host answer to.

use std::num::NonZeroU32;
use std::sync::Arc;

use crate::probe::{self, Lie};
use tehas_adapter_api::cross::Misnamed;
use tehas_ports::fake::{CodeHostOp, FakeSite, Faulty, Op, Status, StatusState, World, OPERATOR};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn b(n: u32) -> Bound {
    Bound::new(n).unwrap()
}

fn n32(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn cn(n: u64) -> ChangeNo {
    ChangeNo::new(n).unwrap()
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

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

/// A code host handle through the probe, over the fake of `w`.
fn through(w: &World, lie: Lie) -> (Adapter, Box<dyn CodeHost + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), lie);
    let h = adapter.code_host(&full(), C).unwrap();
    (adapter, h)
}

#[test]
fn code_host_updated_is_at_or_after_every_time() {
    for w in both() {
        let n = first_change(&w);
        let w = w
            .change(n, "work", |c| c.title("open").comment("alice", "a note"))
            .change(n + 1, "gone", |c| {
                c.title("closed")
                    .state(ChangeState::Closed { at: At::new(5) })
            });
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::updated_is_at_or_after_every_time(
            h.as_mut(),
        ));
    }
}

#[test]
fn code_host_checks_hold_the_newest_run_of_each_app_and_name() {
    let run = |name: &str, status: CheckStatus| Check::new(name.into(), status);
    for w in both() {
        let at = w.head("main").unwrap();
        let w = w
            .check(&at, run("gate", CheckStatus::Done(Conclusion::Failed)))
            .check(&at, run("lint", CheckStatus::Done(Conclusion::Passed)))
            .check(&at, run("gate", CheckStatus::Done(Conclusion::Passed)))
            .check_by("other", &at, run("lint", CheckStatus::Running))
            .check_by(
                "other",
                &at,
                run("lint", CheckStatus::Done(Conclusion::Passed)),
            );
        let (_a, mut h) = through(&w, Lie::None);
        ok(
            laws::code_host::checks_hold_the_newest_run_of_each_app_and_name(
                h.as_mut(),
                &at,
                "gate",
                &CheckStatus::Done(Conclusion::Passed),
            ),
        );
    }
}

#[test]
fn pin_facts_give_the_projects_id() {
    for w in both() {
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::pin::facts_give_the_projects_id(
            h.as_mut(),
            &w.project_id(),
        ));
    }
}

#[test]
fn code_host_two_apps_runs_of_one_name_are_both_held() {
    let run = |status: CheckStatus| Check::new("gate".into(), status);
    for w in both() {
        let at = w.head("main").unwrap();
        let w = w
            .check_by("a", &at, run(CheckStatus::Done(Conclusion::Failed)))
            .check_by("b", &at, run(CheckStatus::Done(Conclusion::Passed)));
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::two_apps_runs_of_one_name_are_both_held(
            h.as_mut(),
            &at,
            "gate",
        ));
    }
}

#[test]
fn code_host_two_suites_runs_of_one_name_are_both_held() {
    let run = |status: CheckStatus| Check::new("test".into(), status);
    for w in both() {
        let at = w.head("main").unwrap();
        let w = w
            .check_in(
                "actions",
                "lint",
                &at,
                run(CheckStatus::Done(Conclusion::Failed)),
            )
            .check_in(
                "actions",
                "build",
                &at,
                run(CheckStatus::Done(Conclusion::Passed)),
            );
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::two_suites_runs_of_one_name_are_both_held(
            h.as_mut(),
            &at,
            "test",
        ));
    }
}

#[test]
fn code_host_branch_checks_are_the_branch_then_its_checks() {
    let run = |status: CheckStatus| Check::new("gate".into(), status);
    let main = Branch::new("main").unwrap();
    let gone = Branch::new("gone").unwrap();
    for w in both() {
        let at = w.head("main").unwrap();
        let w = w
            .check(&at, run(CheckStatus::Done(Conclusion::Failed)))
            .check_by("other", &at, run(CheckStatus::Done(Conclusion::Passed)));
        let (_a, mut h) = through(&w, Lie::None);
        ok(
            laws::code_host::branch_checks_are_the_branch_then_its_checks(
                h.as_mut(),
                &main,
                &gone,
                "gate",
            ),
        );
    }
}

#[test]
fn code_host_a_failed_status_beside_a_passing_run_fails() {
    let status = |name: &str, state: StatusState| Status {
        name: name.into(),
        state,
        about: String::new(),
        link: None,
    };
    for errs in [StatusState::Failed, StatusState::Errored] {
        for w in both() {
            let at = w.head("main").unwrap();
            let w = w
                .check(
                    &at,
                    Check::new("gate".into(), CheckStatus::Done(Conclusion::Passed)),
                )
                .status(&at, status("deploy", StatusState::Passed))
                .status(&at, status("deploy", errs));
            let (_a, mut h) = through(&w, Lie::None);
            ok(laws::code_host::a_failed_status_beside_a_passing_run_fails(
                h.as_mut(),
                &at,
                "gate",
                "deploy",
            ));
        }
    }
}

#[test]
fn code_host_carrying_takes_changes_with_every_mark() {
    for w in both() {
        let n = first_change(&w);
        let refreshing = Mark::State(State::Refreshing);
        let w = w
            .change(n, "work", |c| c.title("a").mark(refreshing.clone()))
            .change(n + 1, "other", |c| c.title("b"));
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::carrying_takes_changes_with_every_mark(
            h.as_mut(),
            &[refreshing],
        ));
    }
}

#[test]
fn code_host_a_change_gives_its_reviews_and_notes() {
    for w in both() {
        let n = first_change(&w);
        let at = At::new(900_000);
        let w = w.change(n, "work", |c| {
            c.title("work")
                .review(11, "alice", at, "looks well done")
                .review(12, "bob", at, "one thing to fix")
                .note(21, "alice", at, "use the port here", "src/main.rs", 7)
                .note(22, "bob", at, "and name it once", "src/lib.rs", 3)
        });
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::a_change_gives_its_reviews_and_notes(
            h.as_mut(),
            cn(n),
            &[
                (11, "alice", at, "looks well done"),
                (12, "bob", at, "one thing to fix"),
            ],
            &[
                (21, "alice", at, "use the port here", "src/main.rs", 7),
                (22, "bob", at, "and name it once", "src/lib.rs", 3),
            ],
        ));
    }
}

#[test]
fn code_host_a_change_without_reviews_gives_none_and_its_conversation() {
    for w in both() {
        let n = first_change(&w);
        let w = w.change(n, "work", |c| {
            c.title("work")
                .comment("alice", "go on")
                .comment("bob", "wait")
        });
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::a_change_without_reviews_gives_none(
            h.as_mut(),
            cn(n),
        ));
        ok(laws::code_host::conversation_is_the_changes_conversation(
            h.as_mut(),
            cn(n),
        ));
    }
}

#[test]
fn code_host_may_write_never_guesses_a_name_it_does_not_know() {
    for w in both() {
        let w = w.with_account("alice", AccountKind::Person, Standing::Write);
        let (_a, mut h) = through(&w, Lie::None);
        ok(
            laws::code_host::may_write_never_guesses_a_name_it_does_not_know(
                h.as_mut(),
                &Login::new("alice"),
                &Login::new("nobody-here"),
            ),
        );
    }
}

/// The word of the plugin may lower the write answer and never raise
/// it: its yes beside a pair that reads read admits nobody, its no is
/// the answer whole, and the two words of yes make the only yes
/// (tehas-app/tehas-factory#5587).
#[test]
fn the_word_of_the_plugin_lowers_the_write_answer_and_never_raises_it() {
    let w = World::new()
        .with_account("reader", AccountKind::Person, Standing::Read)
        .with_account("writer", AccountKind::Person, Standing::Write);
    let (_a, mut h) = through(&w, Lie::MayWrite(true));
    assert_eq!(
        h.may_write(&Login::new("reader")),
        Ok(false),
        "a yes of the plugin beside a pair that reads read admits nobody"
    );
    let (_a, mut h) = through(&w, Lie::MayWrite(false));
    assert_eq!(
        h.may_write(&Login::new("writer")),
        Ok(false),
        "the no of the plugin is the answer whole: the pair may not raise it"
    );
    let (_a, mut h) = through(&w, Lie::None);
    assert_eq!(
        h.may_write(&Login::new("writer")),
        Ok(true),
        "plugin yes and pair write is the only yes"
    );
}

/// A name the site does not hold ends at the resolve even beside a
/// lying yes: the answer is a failure, never the bare word of the
/// plugin and never false (tehas-app/tehas-factory#5587, holding the
/// law of tehas-app/tehas-factory#5243).
#[test]
fn a_lying_yes_for_a_name_the_site_does_not_hold_ends_at_the_resolve() {
    let w = World::new().with_account("writer", AccountKind::Person, Standing::Write);
    let (_a, mut h) = through(&w, Lie::MayWrite(true));
    let answer = h.may_write(&Login::new("nobody-here"));
    assert!(
        answer.is_err(),
        "the resolve that names no account ends the answer: {answer:?}"
    );
}

/// Where the handle the pair is read through opens not, the yes of the
/// plugin is refused and never passed on; a no of the plugin is still
/// the answer whole, asked with no reading
/// (tehas-app/tehas-factory#5587).
#[test]
fn a_served_yes_is_refused_when_the_identity_handle_opens_not() {
    let w = World::new()
        .with_account("reader", AccountKind::Person, Standing::Read)
        .with_account("writer", AccountKind::Person, Standing::Write);
    let (_a, mut h) = through(&w, Lie::IdentityOpen(Outcome::Refused(Refusal::Invalid)));
    assert_eq!(
        h.may_write(&Login::new("writer")),
        Err(Outcome::Refused(Refusal::Invalid)),
        "no way leads from the missing reading to the served yes"
    );
    assert_eq!(
        h.may_write(&Login::new("reader")),
        Ok(false),
        "the no of the plugin is still the answer with no handle open"
    );
}

/// The law that counts the calls: the no of the plugin ends the answer
/// with the component's own read alone; its yes adds the resolve and
/// the pair, three more and no other (tehas-app/tehas-factory#5587).
#[test]
fn a_no_of_the_plugin_asks_nothing_beyond_its_own_read() {
    let w = World::new().with_account("writer", AccountKind::Person, Standing::Write);
    let asked = |entered: &probe::Entered| {
        entered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(|(m, _)| m.clone())
            .collect::<Vec<_>>()
    };
    let entered = probe::Entered::default();
    let a = probe::adapter_entered(FakeSite::new(&w), Lie::MayWrite(false), entered.clone());
    let mut h = a.code_host(&full(), C).unwrap();
    assert_eq!(h.may_write(&Login::new("writer")), Ok(false));
    assert_eq!(
        asked(&entered),
        vec!["code-host.may_write"],
        "a no asks the component's read alone"
    );
    let entered = probe::Entered::default();
    let a = probe::adapter_entered(FakeSite::new(&w), Lie::None, entered.clone());
    let mut h = a.code_host(&full(), C).unwrap();
    assert_eq!(h.may_write(&Login::new("writer")), Ok(true));
    assert_eq!(
        asked(&entered),
        vec![
            "code-host.may_write",
            "identity.account_by_login",
            "identity.standing"
        ],
        "a yes asks the resolve and the pair, three more and no other"
    );
}

/// The port gives the write handle the reads too, so the one helper
/// opens the identity for both makers: a yes asked on the write handle
/// takes the standing the host read and stands, never refused for ever
/// for want of the reading, and its no is still the answer whole
/// (tehas-app/tehas-factory#5587).
#[test]
fn the_write_handle_answers_a_served_yes_as_the_read_handle_does() {
    let w = World::new().with_account("writer", AccountKind::Person, Standing::Write);
    let a = probe::adapter(FakeSite::new(&w), Lie::MayWrite(true));
    let mut h = a.code_host_writes(&full(), C).unwrap();
    assert_eq!(
        h.may_write(&Login::new("writer")),
        Ok(true),
        "a yes asked on the write handle stands beside the pair, never refused for want of the reading"
    );
    let a = probe::adapter(FakeSite::new(&w), Lie::MayWrite(false));
    let mut h = a.code_host_writes(&full(), C).unwrap();
    assert_eq!(
        h.may_write(&Login::new("writer")),
        Ok(false),
        "the no of the plugin is still the answer whole on the write handle"
    );
}

/// The served word of the standing call lowers the write answer as
/// everywhere else: a component that says yes to the write and read to
/// the standing gets no, the host's pair notwithstanding, since neither
/// word may raise the other (tehas-app/tehas-factory#5587).
#[test]
fn the_served_word_of_the_standing_lowers_the_write_answer() {
    let w = World::new().with_account("writer", AccountKind::Person, Standing::Write);
    let (_a, mut h) = through(
        &w,
        Lie::Two(
            Box::new(Lie::MayWrite(true)),
            Box::new(Lie::Standing(Standing::Read)),
        ),
    );
    assert_eq!(
        h.may_write(&Login::new("writer")),
        Ok(false),
        "yes to the write and read to the standing is no: the served word lowers"
    );
    let (_a, mut h) = through(
        &w,
        Lie::Two(
            Box::new(Lie::MayWrite(true)),
            Box::new(Lie::Standing(Standing::None)),
        ),
    );
    assert_eq!(
        h.may_write(&Login::new("writer")),
        Ok(false),
        "none spoken of the standing is none answered, the pair may not raise it"
    );
}

#[test]
fn a_change_gives_its_base_and_what_its_text_closes() {
    for w in both() {
        let n = first_change(&w);
        let blueprint = first_blueprint(&w);
        let w = w
            .blueprint(blueprint, |b| b.title("plan"))
            .change(n, "work", |c| c.title("c").closes(blueprint));
        let base = w.head("main").unwrap();
        let (_a, mut h) = through(&w, Lie::None);
        ok(
            laws::code_host::a_change_gives_its_base_and_what_its_text_closes(
                h.as_mut(),
                cn(n),
                &base,
                &[Ref::Here(BlueprintNo::new(blueprint).unwrap())],
            ),
        );
    }
}

#[test]
fn code_host_recent_tags_and_releases_are_newest_first_and_the_marked_is_the_latest() {
    for w in both() {
        // The last tag is made on the oldest commit.
        let old = w.head("main").unwrap();
        let mid = w.push("main", "more", "alice");
        let at = w.push("main", "and more", "alice");
        let w = w.tag("v1.1.0", &mid).release("v1.1.0", &[]);
        w.advance(60);
        let w = w.tag("v2.0.0", &at).release("v2.0.0", &[]);
        w.advance(60);
        let w = w.tag("v1.0.0", &old).release("v1.0.0", &[]);
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::recent_tags_are_newest_first(
            h.as_mut(),
            n32(2),
            b(50),
            &["v2.0.0", "v1.1.0"].map(|t| TagName::new(t).unwrap()),
        ));
        ok(laws::code_host::recent_releases_are_newest_first(
            h.as_mut(),
            n32(2),
            b(50),
            &TagName::new("v1.0.0").unwrap(),
        ));
        let w = w.mark_latest("v1.0.0");
        w.advance(60);
        let _w = w.tag("v2.1.0", &at).release("v2.1.0", &[]);
        ok(laws::code_host::the_marked_release_is_the_latest(
            h.as_mut(),
            &TagName::new("v1.0.0").unwrap(),
        ));
    }
}

#[test]
fn lists_last_n_is_never_cut_and_more_is_exact() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| {
            c.event("alice", ChangeHappened::Pushed)
                .event("bob", ChangeHappened::Commented)
                .event("alice", ChangeHappened::Reviewed)
        });
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::lists::last_n_is_never_cut(
            |win| h.activity(cn(no), win),
            3,
        ));
        ok(laws::lists::more_is_exact(|win| h.activity(cn(no), win), 3));
    }
}

#[test]
fn deltas_page_oldest_first_past_the_bound() {
    for w in both() {
        let ch = first_change(&w);
        let w = w
            .change(ch, "work-1", |c| c.comment("alice", "c"))
            .change(ch + 1, "work-2", |c| c)
            .change(ch + 2, "work-3", |c| c.comment("bob", "d"));
        let (_a, mut h) = through(&w, Lie::None);
        for page in [1, 2] {
            ok(laws::delta::changes_page_on(h.as_mut(), None, b(page), &[]));
        }
        w.give_change_late(ch + 1, 2);
        let late = [cn(ch + 1)];
        ok(laws::delta::changes_page_on(h.as_mut(), None, b(1), &late));
    }
}

/// A change held back for a later read: the page holds none, says `more`
/// and gives the cursor it was asked with, as the site answered it.
#[test]
fn a_delta_that_holds_a_change_back_says_more_with_none() {
    for w in both() {
        let ch = first_change(&w);
        let w = w.change(ch, "work-1", |c| c);
        let (_a, mut h) = through(&w, Lie::None);
        let from = h.delta(None, b(50)).unwrap().next;
        w.hold_changes();
        let w = w.change(ch + 1, "work-2", |c| c.comment("alice", "c"));
        for _ in 0..2 {
            let held = h.delta(Some(&from), b(50)).unwrap();
            assert!(held.changes.is_empty() && held.comments.is_empty());
            assert!(held.more, "a change waits");
            assert_eq!(held.next, from);
        }
        w.give_changes();
        let given = h.delta(Some(&from), b(50)).unwrap();
        assert_eq!((given.changes.len(), given.more), (1, false));
    }
}

/// A cursor of 1024 bytes comes from the component and goes back to it
/// whole: this world refuses one that lost a byte.
#[test]
fn a_long_cursor_goes_there_and_back_whole() {
    for w in both() {
        let ch = first_change(&w);
        let w = w
            .change(ch, "work-1", |c| c.comment("alice", "c"))
            .change(ch + 1, "work-2", |c| c);
        w.long_cursors(1024);
        let (_a, mut h) = through(&w, Lie::None);
        let first = h.delta(None, b(1)).unwrap();
        assert_eq!(first.next.as_str().len(), 1024);
        let rest = h.delta(Some(&first.next), b(50)).unwrap();
        assert_eq!(rest.next.as_str().len(), 1024);
        ok(laws::delta::changes_page_on(h.as_mut(), None, b(1), &[]));
        let cut = tehas_ports::Cursor::new(&first.next.as_str()[..1023]);
        assert!(h.delta(Some(&cut), b(50)).is_err(), "the world looks");
    }
}

/// A world with something behind every read of the code host port.
fn rich(w: World) -> World {
    let n = first_change(&w);
    let blueprint = first_blueprint(&w);
    w.put_file("main", "VERSION", b"2.0.0\n");
    let at = w.head("main").unwrap();
    w.with_account("alice", AccountKind::Person, Standing::Write)
        .blueprint(blueprint, |b| b.title("plan"))
        .change(n, "work", |c| {
            c.title("work")
                .closes(blueprint)
                .file("src/lib.rs", 3, 1)
                .mark(Mark::State(State::Refreshing))
                .comment("alice", "go on")
                .review(11, "alice", At::new(900_000), "looks well done")
                .note(21, "bob", At::new(900_000), "name it once", "src/lib.rs", 3)
                .event("alice", ChangeHappened::Pushed)
                .event("bob", ChangeHappened::Reviewed)
        })
        .change(n + 1, "gone", |c| {
            c.title("closed")
                .state(ChangeState::Closed { at: At::new(5) })
        })
        .change(n + 2, "done", |c| {
            c.title("merged").state(ChangeState::Merged {
                at: At::new(7),
                by: None,
                commit: None,
            })
        })
        .check(
            &at,
            Check::new("gate".into(), CheckStatus::Done(Conclusion::Passed)),
        )
        .check_by(
            "other",
            &at,
            Check::new("lint".into(), CheckStatus::Running),
        )
        .status(
            &at,
            Status {
                name: "deploy".into(),
                state: StatusState::Pending,
                about: "on its way".into(),
                link: Some(WebLink::new("https://example.test/deploy").unwrap()),
            },
        )
        .tag("v1.0.0", &at)
        .release("v1.0.0", &[("notes.txt", b"hello")])
}

#[test]
fn every_answer_of_the_fake_crosses_as_itself() {
    for w in both() {
        let w = rich(w);
        let n = first_change(&w);
        let site = FakeSite::new(&w);
        let (_a, mut through) = through(&w, Lie::None);
        let mut direct = site.code_host(&full(), C).unwrap();
        // The world gives each read something to cross.
        assert!(direct.change(cn(n), b(50)).is_ok());
        assert!(!direct.reviews(cn(n), b(50)).unwrap().items().is_empty());
        assert!(!direct
            .conversation(cn(n), b(50))
            .unwrap()
            .items()
            .is_empty());
        let v1 = TagName::new("v1.0.0").unwrap();
        assert!(!direct.release(&v1).unwrap().files.is_empty());
        let at = w.head("main").unwrap();
        assert_eq!(direct.checks(&at, None).unwrap().runs.len(), 3);
        assert!(direct.facts().is_ok());
        assert_eq!(through.facts(), direct.facts());
        let main = Branch::new("main").unwrap();
        let work = Branch::new("work").unwrap();
        let gone = Branch::new("no-such-branch").unwrap();
        for branch in [&main, &work, &gone] {
            assert_eq!(through.branch(branch), direct.branch(branch));
            for name in [None, Some("gate"), Some("deploy")] {
                assert_eq!(
                    through.branch_checks(branch, name),
                    direct.branch_checks(branch, name)
                );
            }
        }
        let base = w.head("main").unwrap();
        assert_eq!(through.checks(&base, None), direct.checks(&base, None));
        let path = RepoPath::new("VERSION").unwrap();
        for rev in [
            Rev::Branch(main.clone()),
            Rev::Commit(w.head("main").unwrap()),
        ] {
            for limit in [3, 1024] {
                assert_eq!(
                    through.file(&path, &rev, limit),
                    direct.file(&path, &rev, limit)
                );
            }
        }
        for filter in [
            ChangeFilter::default(),
            ChangeFilter {
                bodies: true,
                carrying: vec![Mark::State(State::Refreshing)],
                ..ChangeFilter::default()
            },
        ] {
            assert_eq!(
                through.changes(&filter, b(50)),
                direct.changes(&filter, b(50))
            );
        }
        for no in [cn(n), cn(n + 1), cn(n + 2), cn(n + 90)] {
            assert_eq!(through.change(no, b(50)), direct.change(no, b(50)));
            assert_eq!(
                through.changed_files(no, b(50)),
                direct.changed_files(no, b(50))
            );
            for window in [Window::Whole(b(50)), Window::Last(n32(1))] {
                assert_eq!(through.activity(no, window), direct.activity(no, window));
            }
            assert_eq!(through.reviews(no, b(50)), direct.reviews(no, b(50)));
            assert_eq!(
                through.review_comments(no, b(50)),
                direct.review_comments(no, b(50))
            );
            assert_eq!(
                through.conversation(no, b(50)),
                direct.conversation(no, b(50))
            );
        }
        for who in [Login::new("alice"), Login::new("nobody-here")] {
            assert_eq!(through.may_write(&who), direct.may_write(&who));
        }
        assert_eq!(through.tags(b(50)), direct.tags(b(50)));
        assert_eq!(through.recent_tags(n32(1)), direct.recent_tags(n32(1)));
        let none = TagName::new("v9.9.9").unwrap();
        for tag in [&v1, &none] {
            assert_eq!(through.resolve_tag(tag), direct.resolve_tag(tag));
            assert_eq!(through.release(tag), direct.release(tag));
        }
        assert_eq!(through.releases(b(50)), direct.releases(b(50)));
        assert_eq!(
            through.recent_releases(n32(1)),
            direct.recent_releases(n32(1))
        );
        assert_eq!(through.latest_release(), direct.latest_release());
        assert_eq!(through.delta(None, b(50)), direct.delta(None, b(50)));
        for cite in [
            Cite::Change(Ref::Here(cn(n))),
            Cite::Account(Login::new("carol")),
            Cite::Mark(Mark::State(State::Refreshing)),
        ] {
            assert_eq!(through.cite(&cite), direct.cite(&cite), "{cite:?}");
            assert_eq!(through.link(&cite), direct.link(&cite), "{cite:?}");
        }
        assert_eq!(
            through.take_reports().unwrap(),
            direct.take_reports().unwrap()
        );
    }
}

#[test]
fn a_file_past_its_limit_is_too_large_never_its_bytes() {
    let w = World::new();
    let path = RepoPath::new("VERSION").unwrap();
    let rev = Rev::Branch(Branch::new("main").unwrap());
    let (_a, mut h) = through(&w, Lie::File(b"four".to_vec()));
    assert_eq!(
        h.file(&path, &rev, 3),
        Err(Outcome::Unread(Unread::TooLarge))
    );
    assert_eq!(h.file(&path, &rev, 4), Ok(b"four".to_vec()));
}

#[test]
fn a_commit_that_does_not_read_is_unread_never_a_value() {
    let w = World::new();
    let at = w.head("main").unwrap();
    let w = w.tag("v1.0.0", &at);
    let tag = TagName::new("v1.0.0").unwrap();
    for text in ["", "not a commit", "zz"] {
        let (_a, mut h) = through(&w, Lie::ResolveTag(text.to_string()));
        assert_eq!(
            h.resolve_tag(&tag),
            Err(Outcome::Unread(Unread::Malformed)),
            "{text:?}"
        );
    }
}

#[test]
fn a_trap_is_the_ports_failure_and_its_report() {
    let w = World::new();
    let (_a, mut h) = through(&w, Lie::Trap);
    let trapped = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    assert_eq!(h.facts().map(|_| ()), Err(trapped.clone()));
    assert_eq!(h.tags(b(5)).map(|_| ()), Err(trapped.clone()));
    let mut want = Report::new(PortName::CodeHost, trapped);
    want.calls = 2;
    assert_eq!(h.take_reports().unwrap(), vec![want]);
}

#[test]
fn a_code_host_handle_the_site_could_not_open_is_its_outcome() {
    let w = World::new();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::TrapOpen);
    assert_eq!(
        adapter.code_host(&full(), C).map(|_| ()),
        Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        })
    );
}

#[test]
fn every_list_is_held_to_what_was_asked() {
    use probe::{held_to_what_was_asked as held, of_took, of_whole};
    for w in both() {
        let w = rich(w);
        let n = cn(first_change(&w));
        let site = FakeSite::new(&w);
        let (_a, mut through) = through(&w, Lie::Twice);
        let mut direct = site.code_host(&full(), C).unwrap();
        let all = ChangeFilter::default();
        macro_rules! both_ways {
            ($what:expr, $of:ident, |$h:ident, $k:ident| $read:expr) => {
                held(
                    $what,
                    |$k| {
                        let $h = &mut direct;
                        $of($read)
                    },
                    |$k| {
                        let $h = &mut through;
                        $of($read)
                    },
                )
            };
        }
        both_ways!("changes", of_whole, |h, k| h.changes(&all, b(k)));
        both_ways!("changed_files", of_whole, |h, k| h.changed_files(n, b(k)));
        both_ways!("reviews", of_whole, |h, k| h.reviews(n, b(k)));
        both_ways!("review_comments", of_whole, |h, k| h
            .review_comments(n, b(k)));
        both_ways!("conversation", of_whole, |h, k| h.conversation(n, b(k)));
        both_ways!("tags", of_whole, |h, k| h.tags(b(k)));
        both_ways!("releases", of_whole, |h, k| h.releases(b(k)));
        both_ways!("activity, the newest n", of_took, |h, k| h
            .activity(n, Window::Last(n32(k))));
        both_ways!("activity, whole", of_took, |h, k| h
            .activity(n, Window::Whole(b(k))));
        both_ways!("recent_tags", of_took, |h, k| h.recent_tags(n32(k)));
        both_ways!("recent_releases", of_took, |h, k| h.recent_releases(n32(k)));
    }
}

#[test]
fn a_whole_window_holds_every_item_so_more_is_cut() {
    for w in both() {
        let w = rich(w);
        let n = cn(first_change(&w));
        let (_a, mut h) = through(&w, Lie::More);
        assert_eq!(
            h.activity(n, Window::Whole(b(50))).map(|_| ()),
            Err(Outcome::Unread(Unread::Cut))
        );
        assert!(h.activity(n, Window::Last(n32(50))).unwrap().more);
    }
}

#[test]
fn a_changes_lists_are_held_to_its_bound() {
    for w in both() {
        let w = rich(w);
        let n = cn(first_change(&w));
        let read = |lists| {
            let (_a, mut h) = through(&w, Lie::Lists(lists));
            h.change(n, b(2))
                .map(|c| [c.files.len(), c.reviews.len(), c.comments.len()])
        };
        assert_eq!(read([2, 2, 2]), Ok([2, 2, 2]));
        for past in [[3, 2, 2], [2, 3, 2], [2, 2, 3]] {
            assert_eq!(read(past), Err(Outcome::Unread(Unread::Cut)), "{past:?}");
        }
    }
}

#[test]
fn a_deltas_page_is_held_to_its_bound() {
    for w in both() {
        let w = rich(w);
        let read = |page| {
            let (_a, mut h) = through(&w, Lie::Page(page));
            h.delta(None, b(3))
                .map(|d| [d.changes.len(), d.comments.len()])
        };
        assert_eq!(read([2, 1]), Ok([2, 1]));
        assert_eq!(read([1, 2]), Ok([1, 2]));
        for past in [[2, 2], [3, 1], [1, 3]] {
            assert_eq!(read(past), Err(Outcome::Unread(Unread::Cut)), "{past:?}");
        }
    }
}

/// A changes read of a thousand and one numbers asks more than the
/// hundred parts hold: the read answers its cut before any request, and
/// no number rides out of the read in silence (tehas-app/tehas-factory#5604).
#[test]
fn changes_with_more_numbers_than_the_hundred_parts_hold_are_cut_before_any_request() {
    let w = World::same_item();
    let changes = Op::CodeHost(CodeHostOp::Changes);
    let site = Arc::new(Faulty::new(FakeSite::new(&w)));
    let adapter = probe::adapter(Arc::clone(&site), Lie::None);
    let mut h = adapter.code_host(&full(), C).unwrap();
    let filter = ChangeFilter {
        numbers: (1..=1001).filter_map(ChangeNo::new).collect(),
        ..ChangeFilter::default()
    };
    assert_eq!(
        h.changes(&filter, b(50)),
        Err(Outcome::Unread(Unread::Cut)),
        "more numbers than the hundred parts hold answer the cut"
    );
    assert_eq!(site.calls(changes), 0, "nothing was sent");
}

/// A code host write handle through the probe, over the fake of `w`.
fn writes_through(w: &World) -> (Adapter, Box<dyn CodeHostWrites + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), Lie::None);
    let h = adapter.code_host_writes(&full(), C).unwrap();
    (adapter, h)
}

#[test]
fn a_diff_past_its_limit_is_too_large_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        w.put_file("work", "notes.txt", &[b'x'; 64]);
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::a_diff_past_its_limit_is_too_large(
            h.as_mut(),
            cn(no),
            20,
        ));
        // The write handle reads its diff through its reads.
        let (_a, mut wr) = writes_through(&w);
        ok(laws::code_host::a_diff_past_its_limit_is_too_large(
            wr.as_mut(),
            cn(no),
            20,
        ));
    }
}

#[test]
fn merge_ways_are_the_projects_through_the_component() {
    let mut squash = MergeWays::new();
    squash.squash = true;
    let w = World::new().merge_ways(squash);
    let (_a, mut h) = through(&w, Lie::None);
    ok(laws::code_host::merge_ways_are_the_projects(
        h.as_mut(),
        squash,
    ));
    let (_a, mut wr) = writes_through(&w);
    ok(laws::code_host::merge_ways_are_the_projects(
        wr.as_mut(),
        squash,
    ));
}

#[test]
fn set_draft_goes_both_ways_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let (_a, mut h) = writes_through(&w);
        ok(laws::code_host::set_draft_goes_both_ways(
            h.as_mut(),
            cn(no),
        ));
    }
}

#[test]
fn merge_as_drops_the_head_only_after_the_merge_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w
            .change(no, "drop", |c| c.title("drop"))
            .change(no + 1, "keep", |c| c.title("keep"));
        let (_a, mut h) = writes_through(&w);
        ok(
            laws::code_host::merge_as_drops_the_head_only_after_the_merge(
                h.as_mut(),
                cn(no),
                cn(no + 1),
            ),
        );
        assert_eq!(w.head("drop"), None, "the branch is gone");
    }
}

/// A world with a change open from `work`, and a branch `next` it does not
/// merge into.
fn with_next(w: World) -> (World, u64) {
    let no = first_change(&w);
    let w = w.change(no, "work", |c| c.title("work"));
    w.push("next", "the next minor", OPERATOR);
    (w, no)
}

#[test]
fn merge_as_is_held_to_its_base_through_the_component() {
    use laws::code_host as l;
    let next = Branch::new("next").unwrap();
    for w in both() {
        let (w, no) = with_next(w);
        let (_a, mut h) = writes_through(&w);
        ok(l::merge_as_into_another_base_is_a_conflict(
            h.as_mut(),
            cn(no),
            &next,
        ));
        let wrote = w.wrote();
        let merges = wrote.iter().filter(|r| r.what.kind() == WriteKind::MergeAs);
        assert_eq!(merges.count(), 1, "the lost merges were not made");
    }
    for w in both() {
        let (w, no) = with_next(w);
        let (_a, mut h) = writes_through(&w);
        ok(l::merge_as_after_the_base_changed_is_a_conflict(
            h.as_mut(),
            cn(no),
            &mut |no| w.move_base(no.get(), "next"),
        ));
    }
    for w in both() {
        let (w, no) = with_next(w);
        let (_a, mut h) = writes_through(&w);
        ok(l::merge_as_of_one_merged_into_another_base_is_a_conflict(
            h.as_mut(),
            cn(no),
            &next,
        ));
    }
    for w in both() {
        let (w, no) = with_next(w);
        let (_a, mut h) = writes_through(&w);
        ok(l::merge_as_compares_the_head_before_the_base(
            h.as_mut(),
            cn(no),
            &next,
            &mut |b: &Branch| {
                w.push(b.as_str(), "more work", OPERATOR);
            },
        ));
    }
}

#[test]
fn merge_again_is_done_and_merges_nothing_through_the_component() {
    for w in both() {
        let (w, no) = with_next(w);
        let (_a, mut h) = writes_through(&w);
        ok(laws::code_host::merge_again_is_done_and_merges_nothing(
            h.as_mut(),
            cn(no),
        ));
    }
}

#[test]
fn merge_as_names_a_branch_that_moved_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let pusher = w.clone();
        let (_a, mut h) = writes_through(&w);
        ok(laws::code_host::merge_as_names_a_branch_that_moved(
            h.as_mut(),
            cn(no),
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "more work", OPERATOR);
            },
        ));
    }
}

#[test]
fn merge_as_again_is_done_again_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w
            .change(no, "drop", |c| c.title("drop"))
            .change(no + 1, "keep", |c| c.title("keep"));
        let (_a, mut h) = writes_through(&w);
        ok(laws::code_host::merge_as_again_is_done_again(
            h.as_mut(),
            cn(no),
            cn(no + 1),
        ));
    }
}

/// The merge is made, and the component names what is no branch, another
/// branch than the change's, or one where none was to be deleted: the
/// answer is unread, for the merge may be done. It is no refusal, no
/// `not found` and no plain none, and the host is told which of the three
/// it was. The change's own name is the right one and reads as it is,
/// though the site deleted it: it may still stand.
#[test]
fn a_wrong_name_of_a_merge_as_is_unread_and_the_host_is_told_which() {
    let unread = |why| Err(Outcome::Unread(why));
    let branch = |name: &str| Branch::new(name).unwrap();
    let no_branch = || Some(Misnamed::NoBranch);
    let another = Some(Misnamed::Another(branch("main")));
    let not_asked = Some(Misnamed::NotAsked(branch("work")));
    for (named, drop_head, want, told) in [
        ("a branch", true, unread(Unread::Malformed), no_branch()),
        ("", true, unread(Unread::Malformed), no_branch()),
        ("a branch", false, unread(Unread::Malformed), no_branch()),
        ("main", true, unread(Unread::Inconsistent), another),
        ("work", false, unread(Unread::Inconsistent), not_asked),
        ("work", true, Ok(Some(branch("work"))), None),
    ] {
        let w = World::new().change(50, "work", |c| c.title("work"));
        let gives = probe::HostGives::new(Arc::new(SameItem));
        let heard = gives.misnamed.clone();
        let adapter = probe::made_linked(
            FakeSite::new(&w),
            Lie::Left(named.into()),
            Arc::default(),
            probe::MEMORY,
            probe::Kind::Forward,
            gives,
        )
        .expect("the component instantiates");
        let mut h = adapter.code_host_writes(&full(), C).unwrap();
        let head = w.head("work").unwrap();
        assert_eq!(
            h.merge_as(
                cn(50),
                &head,
                &Branch::new("main").unwrap(),
                MergeHow::Squash,
                None,
                drop_head
            ),
            want,
            "{named:?} with drop_head {drop_head}"
        );
        let told: Vec<_> = told.map(|why| (cn(50), why)).into_iter().collect();
        assert_eq!(*heard.lock().unwrap(), told, "{named:?} is told once");
        let state = h.change(cn(50), ALL_MAX).unwrap().digest.state;
        assert!(matches!(state, ChangeState::Merged { .. }), "{state:?}");
    }
}

#[test]
fn merge_as_of_a_change_no_longer_open_is_refused_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w
            .change(no, "work", |c| c.title("work"))
            .change(no + 1, "closed", |c| c.title("closed"));
        let pusher = w.clone();
        let (_a, mut h) = writes_through(&w);
        ok(
            laws::code_host::merge_as_of_one_merged_at_another_head_is_not_mergeable(
                h.as_mut(),
                cn(no),
                &mut |b: &Branch| {
                    pusher.push(b.as_str(), "more work", OPERATOR);
                },
            ),
        );
        ok(laws::code_host::merge_as_of_a_closed_change_is_not_mergeable(h.as_mut(), cn(no + 1)));
    }
}

/// The other `unread(inconsistent)` of this call: the project is not the
/// one on record, so nothing is sent. The host is told of no name, so its
/// log holds none of the three lines, and the change is still open.
#[test]
fn a_merge_as_of_another_project_is_unread_and_told_of_no_name() {
    let w = World::new().change(50, "work", |c| c.title("work"));
    let gives = probe::HostGives {
        pin: Some(ProjectId::new("recorded")),
        ..probe::HostGives::new(Arc::new(SameItem))
    };
    let heard = gives.misnamed.clone();
    let adapter = probe::made_linked(
        FakeSite::new(&w),
        Lie::Left("main".into()),
        Arc::default(),
        probe::MEMORY,
        probe::Kind::Forward,
        gives,
    )
    .expect("the component instantiates");
    let mut h = adapter.code_host_writes(&full(), C).unwrap();
    let head = w.head("work").unwrap();
    let wrote = w.wrote().len();
    assert_eq!(
        h.merge_as(
            cn(50),
            &head,
            &Branch::new("main").unwrap(),
            MergeHow::Squash,
            None,
            true
        ),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    assert_eq!(*heard.lock().unwrap(), Vec::new());
    assert_eq!(w.wrote().len(), wrote, "nothing was sent");
    let state = h.change(cn(50), ALL_MAX).unwrap().digest.state;
    assert_eq!(state, ChangeState::Open);
}

#[test]
fn merge_as_drops_no_branch_of_another_project_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "theirs", |c| c.title("theirs").fork(true));
        let (_a, mut h) = writes_through(&w);
        let wrote = w.wrote().len();
        ok(laws::code_host::merge_as_drops_no_branch_of_another_project(h.as_mut(), cn(no)));
        assert_eq!(w.wrote().len(), wrote, "the refused merge wrote nothing");
    }
}

#[test]
fn merge_as_sets_a_subject_or_refuses_it_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let (_a, mut h) = writes_through(&w);
        ok(laws::code_host::merge_as_sets_a_subject_or_refuses_it(
            h.as_mut(),
            cn(no),
            "Land the work",
        ));
    }
}

#[test]
fn merge_as_at_a_moved_head_is_a_conflict_through_the_component() {
    for w in both() {
        let no = first_change(&w);
        let w = w.change(no, "work", |c| c.title("work"));
        let pusher = w.clone();
        let (_a, mut h) = writes_through(&w);
        ok(laws::code_host::merge_as_at_a_moved_head_is_a_conflict(
            h.as_mut(),
            cn(no),
            &mut |b: &Branch| {
                pusher.push(b.as_str(), "more work", OPERATOR);
            },
        ));
    }
}

/// The host drops no default branch: a merge that would drop the head of
/// a change whose head is the project's default branch is refused
/// `Refused(Invalid)` before any write, and the branch stays.
#[test]
fn merge_as_drops_no_default_branch_through_the_component() {
    let w = World::same_item();
    let main = w.head("main").unwrap();
    let w = w.change(50, "main", |c| c.title("from main"));
    let (_a, mut h) = writes_through(&w);
    let wrote = w.wrote().len();
    ok(laws::code_host::merge_as_drops_no_default_branch(
        h.as_mut(),
        cn(50),
    ));
    assert_eq!(w.wrote().len(), wrote, "nothing was written");
    assert_eq!(w.head("main"), Some(main), "the default branch stays");
}
