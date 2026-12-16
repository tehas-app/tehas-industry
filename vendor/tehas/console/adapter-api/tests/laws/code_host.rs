//! The ports' laws of the code host, run against a component: the probe
//! answers the world's `code-host` resource from the ports' fakes, and the
//! shim reads it back as `tehas_ports::CodeHost`. Each law is the one
//! `console/ports/tests/laws.rs` runs on the fake, unchanged, with its
//! fixtures. Beside them, what the shim holds a code host answer to.

use std::num::NonZeroU32;

use crate::probe::{self, Lie};
use tehas_ports::fake::{FakeSite, World};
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
        let at = w.head("main").unwrap();
        let w = w.tag("v1.0.0", &at).release("v1.0.0", &[]);
        w.advance(60);
        let w = w.tag("v1.1.0", &at).release("v1.1.0", &[]);
        w.advance(60);
        let w = w.tag("v2.0.0", &at).release("v2.0.0", &[]);
        let (_a, mut h) = through(&w, Lie::None);
        ok(laws::code_host::recent_tags_and_releases_are_newest_first(
            h.as_mut(),
            n32(2),
            b(50),
            &TagName::new("v2.0.0").unwrap(),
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
            ok(laws::delta::changes_page_on(h.as_mut(), None, b(page)));
        }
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
        let head = w.head("work").unwrap();
        assert_eq!(through.compare(&base, &head), direct.compare(&base, &head));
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
        let token = direct.changed(None).unwrap().1;
        assert_eq!(through.changed(Some(&token)), direct.changed(Some(&token)));
        assert_eq!(through.delta(None, b(50)), direct.delta(None, b(50)));
        for cite in [
            Cite::Change(Ref::Here(cn(n))),
            Cite::Account(Login::new("carol")),
            Cite::Mark(Mark::State(State::Refreshing)),
        ] {
            assert_eq!(through.cite(&cite), direct.cite(&cite), "{cite:?}");
            assert_eq!(through.link(&cite), direct.link(&cite), "{cite:?}");
        }
        assert_eq!(through.take_reports(), direct.take_reports());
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
    assert_eq!(h.take_reports(), vec![want]);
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
