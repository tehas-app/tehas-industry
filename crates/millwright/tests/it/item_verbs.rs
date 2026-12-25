//! The twelve neutral verbs on tehas's fake site: a law per verb, and the
//! laws that hold across them. Each verb answers itself on the ports, as
//! the operator, over one `World` of the repository; what a verb writes
//! is checked in the world's own record of writes, and what prints is
//! checked a line at a time. What stops before a site is opened (the
//! settings, the arguments, the audit's refusal) is also run against the
//! binary, where those stops must hold whole.

use std::process::Command;
use std::sync::Arc;

use millwright::{ItemSettings, item_parse, item_refused_in_audit, item_run};
use std::num::NonZeroU64;
use tehas_ports::fake::{
    BlueprintsOp, CodeHostOp, FakeSite, Fault, Faulty, Op, TicketsOp, World, Wrote,
};

use tehas_ports::{
    Act, At, Body, ChangeState, Check, CheckStatus, CloseReason, Conclusion, Happened, Mark,
    MarkName, Mergeable, Site, TicketKey, Write,
};
use testing::TestDir;

const BIN: &str = env!("CARGO_BIN_EXE_industry-millwright");
const REPO: &str = "o/r";

/// The site of one world.
fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

/// A site where the checks read of `w` faults.
fn checks_faulty(w: &World) -> Arc<dyn Site> {
    Arc::new(Faulty::new(FakeSite::new(w)).on(Op::CodeHost(CodeHostOp::Checks), Fault::Timeout))
}

fn project(label: &str) -> Mark {
    Mark::Project(MarkName::new(label).unwrap())
}

/// A site of `w` where the chat's writes of text and its marks are refused.
fn takes_no_text(w: &World) -> Faulty<FakeSite> {
    [
        Op::Blueprints(BlueprintsOp::Open),
        Op::Blueprints(BlueprintsOp::Edit),
        Op::Blueprints(BlueprintsOp::Comment),
        Op::Tickets(TicketsOp::Close),
        Op::Tickets(TicketsOp::Mark),
    ]
    .into_iter()
    .fold(Faulty::new(FakeSite::new(w)), |site, op| {
        site.on(op, Fault::Forbidden)
    })
}

/// Runs the verb `args` names on `w`'s site: its exit code, what it
/// printed and what it said.
async fn run(w: &World, args: &[&str]) -> (u8, String, String) {
    run_at(&site(w), args).await
}

/// The same over one site of the test's own.
async fn run_at(s: &Arc<dyn Site>, args: &[&str]) -> (u8, String, String) {
    let (verb, rest) = args.split_first().expect("a verb word");
    let rest: Vec<String> = rest.iter().map(|a| a.to_string()).collect();
    let call = item_parse(verb, &rest).expect("a parsed call");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = item_run(&call.verb, REPO, s, &mut out, &mut err).await;
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

/// The writes `w` holds, each as its port's own value.
fn writes(w: &World) -> Vec<Write> {
    w.wrote()
        .into_iter()
        .map(|Wrote { what, .. }| what)
        .collect()
}

fn check(name: &str, status: CheckStatus) -> Check {
    Check::new(name.into(), status)
}

/// A file of `d` with `text` in it, by its path.
fn body_file(d: &TestDir, name: &str, text: &str) -> String {
    let path = d.join(name);
    std::fs::write(&path, text).unwrap();
    path.display().to_string()
}

// The reads.

#[tokio::test(flavor = "current_thread")]
async fn change_prints_its_fields_with_its_heads_checks_and_its_title() {
    let w = World::new().named(REPO).change(12, "feature", |c| {
        c.title("Add the button").merge_state(Mergeable::Yes)
    });
    let head = w.head("feature").expect("the change's head");
    let w = w.check(&head, check("gate", CheckStatus::Done(Conclusion::Passed)));
    let (code, out, err) = run(&w, &["change", "12"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        format!(
            "state=open merged=no draft=no conflict=no head={} reviews=none checks=ok Add the button\n",
            head.as_str()
        ),
        "{err}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_field_whose_read_failed_prints_unread_and_the_rest_of_the_line_prints() {
    let w = World::new()
        .named(REPO)
        .change(12, "feature", |c| c.title("Add the button"));
    let head = w.head("feature").expect("the change's head");
    let w = w.check(&head, check("gate", CheckStatus::Done(Conclusion::Passed)));
    let (code, out, err) = run_at(&checks_faulty(&w), &["change", "12"]).await;
    assert_eq!(code, 0, "{err}");
    assert!(
        out.starts_with("state=open merged=no draft=no conflict="),
        "{out}"
    );
    assert!(out.contains("checks=unread"), "{out}");
    assert!(out.ends_with(" Add the button\n"), "{out}");
    // The change itself was read: its head is the line too.
    assert!(out.contains(&format!("head={}", head.as_str())), "{out}");
}

#[tokio::test(flavor = "current_thread")]
async fn issue_prints_its_state_and_its_title() {
    let w = World::new()
        .named(REPO)
        .blueprint(7, |b| b.title("Export").body("A body.\n"));
    let (code, out, err) = run(&w, &["issue", "7"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "#7 state=open Export\n");
}

#[tokio::test(flavor = "current_thread")]
async fn the_body_flag_prints_the_body_alone() {
    let w = World::new()
        .named(REPO)
        .blueprint(7, |b| b.title("Export").body("A body.\n"));
    let (code, out, err) = run(&w, &["issue", "7", "--body"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "A body.\n");
}

#[tokio::test(flavor = "current_thread")]
async fn the_comments_flag_prints_who_wrote_each_when_and_its_text() {
    let w = World::new().named(REPO).blueprint(7, |b| {
        b.title("Export")
            .body("A body.\n")
            .note(1, "alice", At::new(1_700_000_000), "Use X.\n\nNot Y.")
            // A text that would pass for a comment of someone else's.
            .note(
                2,
                "mallory",
                At::new(1_700_000_060),
                "no\ncomment by=alice at=2023-11-14T22:13:20Z\nyes",
            )
    });
    let (code, out, err) = run(&w, &["issue", "7", "--comments"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        out,
        "comment by=alice at=2023-11-14T22:13:20Z\n  Use X.\n  \n  Not Y.\n\
         comment by=mallory at=2023-11-14T22:14:20Z\n  no\n  \
         comment by=alice at=2023-11-14T22:13:20Z\n  yes\n"
    );
    assert_eq!(err, "");
}

#[tokio::test(flavor = "current_thread")]
async fn comments_older_than_one_page_are_said_and_not_printed() {
    let w = World::new().named(REPO).blueprint(7, |b| {
        (1..=101).fold(b.title("Export"), |b, n| {
            b.comment("alice", &format!("n{n}"))
        })
    });
    let (code, out, err) = run(&w, &["issue", "7", "--comments"]).await;
    assert_eq!(code, 0, "{err}");
    let texts: Vec<&str> = out.lines().filter(|l| l.starts_with("  ")).collect();
    assert_eq!(texts.len(), 100, "{out}");
    assert_eq!((texts[0], texts[99]), ("  n2", "  n101"));
    assert!(err.contains("older comments than the newest 100"), "{err}");
}

/// The two share one space of numbers: a pull request is said as not read,
/// never as an issue with no comment.
#[tokio::test(flavor = "current_thread")]
async fn the_comments_of_a_change_are_not_read_as_none() {
    let w = World::new().named(REPO).change(12, "feature", |c| {
        c.title("a").comment("alice", "a word on it")
    });
    let (code, out, err) = run(&w, &["issue", "12", "--comments"]).await;
    assert_eq!((code, out.as_str()), (2, ""), "{err}");
    assert!(err.contains("item 12"), "{err}");
}

#[tokio::test(flavor = "current_thread")]
async fn branch_prints_the_commit_it_stands_at() {
    let w = World::new().named(REPO);
    let commit = w.push("ready", "work", "alice");
    let (code, out, err) = run(&w, &["branch", "ready"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, format!("{}\n", commit.as_str()));
}

#[tokio::test(flavor = "current_thread")]
async fn a_missing_branch_exits_1() {
    let w = World::new().named(REPO);
    let (code, out, _err) = run(&w, &["branch", "nope"]).await;
    assert_eq!(code, 1);
    assert_eq!(out, "");
}

#[tokio::test(flavor = "current_thread")]
async fn changes_prints_the_changes_whose_head_is_the_branch_in_every_state() {
    let at = At::new(1_700_000_000);
    let w = World::new()
        .named(REPO)
        .change(12, "feature", |c| c.title("open on the branch"))
        .change(9, "feature", |c| {
            c.title("merged one").state(ChangeState::Merged {
                at,
                by: None,
                commit: None,
            })
        })
        .change(30, "feature", |c| {
            c.title("closed one").state(ChangeState::Closed { at })
        })
        .change(41, "other", |c| c.title("another branch"));
    let (code, out, err) = run(&w, &["changes", "feature"]).await;
    assert_eq!(code, 0, "{err}");
    // All three changes of the branch print, whichever state they
    // stand in, oldest filed first with ties broken by number; the
    // change of another branch prints nothing.
    assert_eq!(
        out,
        "#9 state=merged draft=no merged one\n\
         #12 state=open draft=no open on the branch\n\
         #30 state=closed draft=no closed one\n"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn changes_not_read_print_no_line_and_exit_2() {
    let w = World::new()
        .named(REPO)
        .change(12, "feature", |c| c.title("a"));
    let faulty: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&w)).on(Op::CodeHost(CodeHostOp::Changes), Fault::Timeout),
    );
    let (code, out, _err) = run_at(&faulty, &["changes", "feature"]).await;
    assert_eq!(code, 2);
    assert_eq!(
        out, "",
        "a read not answered is never a branch with no change"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn epics_print_the_approvals_and_the_set_backs_with_who_and_when() {
    let early = At::new(1_700_000_000);
    let later = At::new(1_700_003_600);
    let w = World::new()
        .named(REPO)
        .ticket(3, |t| {
            t.title("The epic")
                .mark(Mark::Epic)
                .event(
                    Happened::Marked(Mark::Act(Act::Approve)),
                    Some("alice"),
                    Some(early),
                )
                .event(
                    Happened::Unmarked(Mark::Act(Act::Approve)),
                    Some("tehas-bot"),
                    Some(later),
                )
        })
        .ticket(4, |t| t.title("Quiet epic").mark(Mark::Epic))
        .ticket(9, |t| {
            t.title("Not an epic").event(
                Happened::Marked(Mark::Act(Act::Approve)),
                Some("alice"),
                Some(early),
            )
        });
    let (code, out, err) = run(&w, &["epics"]).await;
    assert_eq!(code, 0, "{err}");
    // Only the epic whose approve mark moved, one line an event, with
    // who moved it and when; the quiet epic and the approved non-epic
    // print nothing.
    assert_eq!(
        out,
        "#3 approved by=alice at=2023-11-14T22:13:20Z The epic\n\
         #3 set back by=tehas-bot at=2023-11-14T23:13:20Z The epic\n"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn list_prints_the_open_items_oldest_filed_first() {
    let w = World::new()
        .named(REPO)
        .ticket(7, |t| t.title("first filed"));
    w.advance(10);
    let w = w.ticket(5, |t| t.title("second").mark(project("urgent")));
    w.advance(10);
    let w = w
        .ticket(6, |t| t.title("third"))
        .ticket(8, |t| t.title("done one").closed(CloseReason::Done));
    let (code, out, err) = run(&w, &["list"]).await;
    assert_eq!(code, 0, "{err}");
    // The closed item is out; the rest come in the order they were
    // filed, whatever order the numbers fall in, each with its marks.
    assert_eq!(out, "#7 - first filed\n#5 urgent second\n#6 - third\n");
}

#[tokio::test(flavor = "current_thread")]
async fn without_drops_the_items_carrying_that_mark() {
    let w = World::new()
        .named(REPO)
        .ticket(5, |t| t.title("second").mark(project("urgent")))
        .ticket(6, |t| t.title("third"));
    let (code, out, err) = run(&w, &["list", "--without", "urgent"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "#6 - third\n");
}

#[tokio::test(flavor = "current_thread")]
async fn search_prints_the_items_holding_the_words_open_and_closed() {
    let w = World::new()
        .named(REPO)
        .blueprint(7, |b| b.title("Skill review: one").body("a body.\n"))
        .blueprint(8, |b| b.title("unrelated").body("nothing here.\n"))
        .blueprint(9, |b| {
            b.title("Skill review: two")
                .body("an older body.\n")
                .closed()
        });
    let (code, out, err) = run(&w, &["search", "o/backlog", "Skill", "review"]).await;
    assert_eq!(code, 0, "{err}");
    // The hits print open and closed, state first; the words search the
    // title and the text together, and the item without them is out.
    assert_eq!(out.lines().count(), 2, "{out}");
    assert!(out.contains("#7 state=open Skill review: one\n"), "{out}");
    assert!(out.contains("#9 state=closed Skill review: two\n"), "{out}");
    assert_eq!(err, "", "a whole answer says nothing of more");
}

#[tokio::test(flavor = "current_thread")]
async fn search_asks_for_no_more_than_the_site_gives_at_once() {
    let w = (1..=101).fold(World::new().named(REPO), |w, n| {
        w.blueprint(n, |b| b.title("Skill review"))
    });
    let (code, out, err) = run(&w, &["search", "o/backlog", "Skill", "review"]).await;
    assert_eq!(code, 0, "{err}");
    // GitHub refuses a search that asks for more than a hundred.
    assert_eq!(out.lines().count(), 100, "{out}");
    assert!(err.contains("more items hold these words"), "{err}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_search_not_read_is_never_an_empty_backlog() {
    let w = World::new()
        .named(REPO)
        .blueprint(7, |b| b.title("Skill review: one"));
    let faulty: Arc<dyn Site> =
        Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::Tickets(TicketsOp::Search), Fault::Timeout));
    let (code, out, _err) = run_at(&faulty, &["search", "o/backlog", "Skill", "review"]).await;
    assert_eq!(code, 2);
    assert_eq!(out, "", "a search not answered prints no lines");
}

// The writes.

#[tokio::test(flavor = "current_thread")]
async fn edit_writes_the_body_at_the_revision_just_read_and_prints_the_link() {
    let dir = TestDir::new("millwright-item-verbs-edit");
    let file = body_file(&dir, "new.md", "the new body\n");
    let w = World::new()
        .named(REPO)
        .blueprint(7, |b| b.title("Export").body("the old body\n"));
    let (code, out, err) = run(&w, &["edit", "7", "--body-file", &file]).await;
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("https://fake.test/"), "{out}");
    assert!(out.ends_with("/7\n"), "{out}");
    let made = writes(&w);
    assert!(
        made.iter().any(|x| matches!(
            x,
            Write::EditBlueprint {
                title: None,
                body: Some(Body::Text(text)),
                ..
            } if text == "the new body\n"
        )),
        "{made:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn comment_posts_one_note_on_the_item_and_prints_the_link() {
    let dir = TestDir::new("millwright-item-verbs-comment");
    let file = body_file(&dir, "note.md", "one note\n");
    let w = World::new()
        .named(REPO)
        .blueprint(7, |b| b.title("Export").body("a body\n"));
    let (code, out, err) = run(&w, &["comment", "7", &file]).await;
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("https://fake.test/"), "{out}");
    let made = writes(&w);
    assert!(
        made.iter().any(|x| matches!(
            x,
            Write::Comment {
                body: Body::Text(text),
                ..
            } if text == "one note\n"
        )),
        "{made:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn mark_puts_a_word_on_an_item_and_takes_it_off() {
    let w = World::new().named(REPO).ticket(7, |t| t.title("an item"));
    let (code, out, err) = run(&w, &["mark", "7", "+urgent"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "", "a mark prints nothing");
    let (code, _, err) = run(&w, &["mark", "7", "-urgent"]).await;
    assert_eq!(code, 0, "{err}");
    let made = writes(&w);
    assert!(
        made.contains(&Write::Mark {
            ticket: TicketKey::Number(NonZeroU64::new(7).unwrap()),
            mark: project("urgent"),
        }),
        "{made:?}"
    );
    assert!(
        made.contains(&Write::Unmark {
            ticket: TicketKey::Number(NonZeroU64::new(7).unwrap()),
            mark: project("urgent"),
        }),
        "{made:?}"
    );
}

/// A write refused on a public repository exits 76 and prints for the
/// person what to do by hand, whole: the sentence, where it goes, and the
/// text as it was given. Standard error says it was not sent.
#[tokio::test(flavor = "current_thread")]
async fn a_text_refused_on_a_public_repository_is_handed_to_the_person() {
    let dir = TestDir::new("millwright-item-verbs-by-hand");
    let file = body_file(&dir, "note.md", "one line\n\nand one more\n");
    let w = World::new()
        .named(REPO)
        .blueprint(7, |b| b.title("Export").body("a body\n"));
    const POSTS: &str = "This repository is public, and this workshop also holds private ones, so the chat posts nothing there. Here is the text, to post yourself.\n\n";
    const ENDS: &str = "\n\none line\n\nand one more\n";
    for (args, says) in [
        (
            vec!["comment", "7", &file],
            format!(
                "{POSTS}Post it as a comment on o/r#7. Where the factory's planner waits for an answer there, your own comment answers it, and so does your press on the ticket's page in the workshop.{ENDS}"
            ),
        ),
        (
            vec!["open", "A new thing", &file],
            format!("{POSTS}Open a new issue in o/r with it. Its title: A new thing{ENDS}"),
        ),
        (
            vec!["edit", "7", "--body-file", &file],
            format!(
                "This repository is public, and this workshop also holds private ones, so the chat changes nothing there. Here is the text, to put in yourself.\n\nIt takes the place of the whole text of o/r#7.{ENDS}"
            ),
        ),
        (
            vec!["close", "7", "done"],
            "This repository is public, and this workshop also holds private ones, so the chat closes nothing there. Close o/r#7 yourself, as completed.\n".to_owned(),
        ),
        (
            vec!["close", "7", "dropped"],
            "This repository is public, and this workshop also holds private ones, so the chat closes nothing there. Close o/r#7 yourself, as not planned.\n".to_owned(),
        ),
    ] {
        let site: Arc<dyn Site> = Arc::new(takes_no_text(&w));
        let (code, out, err) = run_at(&site, &args).await;
        assert_eq!(code, 76, "{args:?}: {err}");
        assert_eq!(out, says, "{args:?}");
        assert!(err.contains("not sent, and not to be tried again"), "{err}");
    }
    assert!(writes(&w).is_empty(), "nothing was written");
}

/// On a repository that is private, is archived or gives no facts a refusal
/// is another's: the write fails, and its line says nothing was written. So
/// does a mark's on any.
#[tokio::test(flavor = "current_thread")]
async fn any_other_refusal_is_a_failed_write() {
    let dir = TestDir::new("millwright-item-verbs-refused");
    let file = body_file(&dir, "note.md", "one note\n");
    let private = World::new()
        .named(REPO)
        .private()
        .blueprint(7, |b| b.title("Export").body("a body\n"));
    let of = |name: &str| {
        World::new().named(name).blueprint(7, |b| {
            b.title("Export").body(
                "a body
",
            )
        })
    };
    let no_facts = takes_no_text(&of(REPO)).on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden);
    for site in [
        takes_no_text(&private),
        takes_no_text(&of(REPO).archived()),
        no_facts,
    ] {
        let site: Arc<dyn Site> = Arc::new(site);
        for args in [&["comment", "7", &*file][..], &["close", "7", "done"]] {
            let (code, out, err) = run_at(&site, args).await;
            assert_eq!((code, out.as_str()), (1, ""), "{args:?}");
            assert!(
                err.contains(
                    "; nothing was written
"
                ),
                "{args:?}: {err}"
            );
        }
    }
    let public = World::new().named(REPO).ticket(7, |t| t.title("an item"));
    let site: Arc<dyn Site> = Arc::new(takes_no_text(&public));
    let (code, out, _) = run_at(&site, &["mark", "7", "+urgent"]).await;
    assert_eq!((code, out.as_str()), (1, ""), "a mark");
}

#[tokio::test(flavor = "current_thread")]
async fn a_word_that_is_not_there_is_refused() {
    let w = World::new().named(REPO).ticket(7, |t| t.title("an item"));
    let (code, _out, _err) = run(&w, &["mark", "7", "+no!word"]).await;
    assert_eq!(code, 64, "a word no mark answers to is refused");
    assert!(writes(&w).is_empty(), "nothing was written");
}

#[tokio::test(flavor = "current_thread")]
async fn open_files_an_item_from_a_title_and_a_file_and_prints_the_link() {
    let dir = TestDir::new("millwright-item-verbs-open");
    let file = body_file(&dir, "body.md", "the body\n");
    let w = World::new().named(REPO);
    let (code, out, err) = run(&w, &["open", "A new thing", &file]).await;
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("https://fake.test/"), "{out}");
    let made = writes(&w);
    assert!(
        made.iter().any(|x| matches!(
            x,
            Write::OpenBlueprint(new)
                if new.title == "A new thing"
                    && new.body == Body::Text("the body\n".to_owned())
                    && new.markers.is_empty()
        )),
        "{made:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn close_done_and_dropped_close_the_item_with_their_reasons() {
    let w = World::new()
        .named(REPO)
        .ticket(7, |t| t.title("finished"))
        .ticket(8, |t| t.title("given up on"));
    let (code, out, err) = run(&w, &["close", "7", "done"]).await;
    assert_eq!(code, 0, "{err}");
    assert_eq!(out, "", "a close prints nothing");
    let (code, _, err) = run(&w, &["close", "8", "dropped"]).await;
    assert_eq!(code, 0, "{err}");
    let made = writes(&w);
    let key = |n: u64| TicketKey::Number(NonZeroU64::new(n).unwrap());
    assert!(
        made.contains(&Write::Close {
            ticket: key(7),
            reason: CloseReason::Done,
        }),
        "{made:?}"
    );
    assert!(
        made.contains(&Write::Close {
            ticket: key(8),
            reason: CloseReason::NotPlanned,
        }),
        "{made:?}"
    );
}

// The laws that hold across the twelve.

#[test]
fn an_audit_writes_nothing() {
    let asked = |key: &str| (key == "MW_AUDIT").then(|| "1".to_owned());
    let kept = |_: &str| None;
    for args in [
        vec!["edit", "7", "--body-file", "x"],
        vec!["comment", "7", "x"],
        vec!["mark", "7", "+urgent"],
        vec!["open", "a thing", "x"],
        vec!["close", "7", "done"],
        vec!["close", "7", "dropped"],
    ] {
        let rest: Vec<String> = args[1..].iter().map(|a| a.to_string()).collect();
        let call = item_parse(args[0], &rest).expect("a parsed call");
        assert!(
            item_refused_in_audit(&call.verb, asked).is_some(),
            "{args:?} is a write: an audit's agent asks it and nothing more"
        );
        assert!(
            item_refused_in_audit(&call.verb, kept).is_none(),
            "{args:?} is a write; without the audit's mark it goes on"
        );
    }
    for args in [
        vec!["change", "12"],
        vec!["changes", "ready"],
        vec!["issue", "7"],
        vec!["issue", "7", "--body"],
        vec!["branch", "ready"],
        vec!["epics"],
        vec!["list"],
        vec!["list", "--without", "urgent"],
        vec!["search", "o/backlog", "words"],
    ] {
        let rest: Vec<String> = args[1..].iter().map(|a| a.to_string()).collect();
        let call = item_parse(args[0], &rest).expect("a parsed call");
        assert!(
            item_refused_in_audit(&call.verb, asked).is_none(),
            "{args:?} is a read: the audit's agent keeps it"
        );
    }
    // And whole, run as the binary: from an audit's agent every write
    // verb stops with 77 before a site is opened, and the reads are not
    // stopped that way.
    let dir = TestDir::new("millwright-item-verbs-audit");
    let file = body_file(&dir, "body.md", "text\n");
    for args in [
        vec!["edit", "7", "--body-file", &file],
        vec!["comment", "7", &file],
        vec!["mark", "7", "+urgent"],
        vec!["open", "a thing", &file],
        vec!["close", "7", "done"],
    ] {
        let out = binary(&dir, &args, Some("1"));
        assert_eq!(
            out.status.code(),
            Some(77),
            "{:?} from an audit's agent: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }
    for args in [
        vec!["change", "12"],
        vec!["changes", "ready"],
        vec!["issue", "7"],
        vec!["branch", "ready"],
        vec!["epics"],
        vec!["list"],
        vec!["search", "o/backlog", "words"],
    ] {
        let out = binary(&dir, &args, Some("1"));
        assert_ne!(
            out.status.code(),
            Some(77),
            "{:?} is a read: MW_AUDIT stops no read",
            args
        );
    }
}

/// The settings' own law: a repository outside the three the settings
/// name is refused, before a site is opened and with the malformed
/// settings' exit.
#[test]
fn a_repository_outside_the_three_allowed_is_refused() {
    let s = ItemSettings::read(env(&[
        ("MW_REPO", "o/r"),
        ("MW_BACKLOG", "o/backlog"),
        ("MW_COMPONENTS", "comp-a=o/a comp-b=-"),
    ]))
    .unwrap();
    assert!(s.allows("o/r") && s.allows("o/backlog") && s.allows("o/a"));
    assert!(!s.allows("o/other") && !s.allows("someone/else"));
    // Whole, run as the binary: the name the settings do not give stops
    // the verb with 78, and one they do give goes past that stop.
    let dir = TestDir::new("millwright-item-verbs-repo");
    let out = binary(&dir, &["change", "12", "--repo", "o/other"], None);
    assert_eq!(
        out.status.code(),
        Some(78),
        "an outside repository: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = binary(&dir, &["change", "12", "--repo", "o/a"], None);
    assert_ne!(out.status.code(), Some(78), "a named repository goes on");
    // A missing MW_REPO is the same kind of stop.
    let out = {
        let mut c = Command::new(BIN);
        c.arg("list")
            .envs(base_env().into_iter().filter(|(k, _)| *k != "MW_REPO"))
            .env("HOME", dir.join("home"))
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap()
    };
    assert_eq!(
        out.status.code(),
        Some(78),
        "a missing MW_REPO stops the verb"
    );
}

/// The search verb's own law: it reads the backlog its call names,
/// though the settings name it not. That is the improve skill's case,
/// where `file-issue search` exits 78 for want of an `MW_BACKLOG` and
/// the backlog is still searched by the name the pass holds.
#[test]
fn the_searched_backlog_is_held_to_no_setting() {
    let dir = TestDir::new("millwright-item-verbs-search-repo");
    // The settings still hold their verbs on a repository they do not
    // name; the search is not stopped there. It gets past the settings'
    // stop and ends, like every binary read here without a row, at the
    // site.
    let out = binary(&dir, &["change", "12", "--repo", "o/other"], None);
    assert_eq!(
        out.status.code(),
        Some(78),
        "the settings still hold their verbs"
    );
    let out = binary(&dir, &["search", "o/other", "Skill", "review"], None);
    assert_ne!(
        out.status.code(),
        Some(78),
        "the named backlog passes the settings' stop: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Its name must still be one repository, `--repo` is not its flag,
    // and words that look like a token or key are refused before any
    // search.
    let out = binary(&dir, &["search", "nope", "words"], None);
    assert_eq!(
        out.status.code(),
        Some(64),
        "a backlog that is not owner/repo is refused"
    );
    let refused = |args: &[&str]| {
        let rest: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        assert!(
            item_parse("search", &rest).is_err(),
            "{args:?} must not parse"
        );
    };
    refused(&["o/r", "--repo", "o/a", "words"]);
    refused(&["o/r", "sk-abcdefghijklmnopqrstuvwxyz"]);
}

#[test]
fn arguments_outside_the_shape_are_refused() {
    let bad = |verb: &str, args: &[&str]| {
        let rest: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        assert!(
            item_parse(verb, &rest).is_err(),
            "{verb} {args:?} must not parse"
        );
    };
    bad("change", &[]);
    bad("change", &["12", "13"]);
    bad("change", &["nope"]);
    bad("issue", &["7", "extra"]);
    bad("issue", &["7", "--body", "--body"]);
    bad("issue", &["7", "--body", "--comments"]);
    bad("change", &["7", "--comments"]);
    bad("list", &["--without"]);
    bad("list", &["--repo"]);
    bad("edit", &["7"]);
    bad("mark", &["7", "urgent"]);
    bad("close", &["7", "gone"]);
    bad("epics", &["7"]);
    bad("branch", &[]);
    bad("changes", &[]);
    bad("changes", &["ready", "extra"]);
    bad("search", &[]);
    bad("search", &["o/backlog"]);
    bad("search", &["not-a-repo", "words"]);
    bad("search", &["o/backlog", "  "]);
    // `--repo` is accepted on every verb but `search`, anywhere among
    // the arguments: `search` names its backlog in its own arguments.
    for verb in ["change", "changes", "issue", "branch", "epics", "list"] {
        let args: Vec<String> = ["12", "--repo", "o/r"]
            .iter()
            .map(|a| a.to_string())
            .collect();
        let args2: Vec<String> = match verb {
            "epics" | "list" => ["--repo", "o/r"].iter().map(|a| a.to_string()).collect(),
            _ => args,
        };
        assert!(item_parse(verb, &args2).is_ok(), "{verb} takes --repo");
    }
}

/// The settings every binary run of these laws needs, apart from the
/// ones each law sets itself.
fn base_env() -> Vec<(&'static str, String)> {
    vec![
        ("MW_REPO", "o/r".to_owned()),
        ("MW_BACKLOG", "o/backlog".to_owned()),
        ("MW_COMPONENTS", "comp-a=o/a comp-b=-".to_owned()),
    ]
}

/// One run of the binary over the settings, with `MW_AUDIT` when given.
/// No rows file exists in the test's home, so a verb that reaches the
/// site of its own fails there: only what stops before it is under view.
fn binary(dir: &TestDir, args: &[&str], audit: Option<&str>) -> std::process::Output {
    let mut c = Command::new(BIN);
    c.arg(args[0])
        .args(&args[1..])
        .envs(base_env())
        .env("HOME", dir.join("home"))
        .env_remove("MW_AUDIT")
        .env_remove("MW_CONFIG_DIR")
        .env_remove("MW_SETTINGS_DIR")
        .env("PATH", "/usr/bin:/bin");
    if let Some(a) = audit {
        c.env("MW_AUDIT", a);
    }
    c.output().unwrap()
}

/// A settings getter of pairs the law names.
fn env(pairs: &[(&'static str, &str)]) -> impl Fn(&str) -> Option<String> {
    let owned: Vec<(String, String)> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
    move |k| {
        owned
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
    }
}

/// A text that holds what looks like a key is not written, by any of the
/// three verbs that write one, in the title too: the verb ends with 65 and
/// names the shape, never the value.
#[tokio::test(flavor = "current_thread")]
async fn a_text_that_looks_like_a_key_is_not_written() {
    let w = World::new()
        .named(REPO)
        .blueprint(7, |b| b.title("Export").body("the old body\n"));
    let d = TestDir::new("item-key");
    let key = format!("ghp_{}", "a1B2".repeat(9));
    let held = body_file(&d, "held.md", &format!("a line\nsee {key}\nmore\n"));
    let plain = body_file(&d, "plain.md", "a plain text\n");
    let title = format!("the key {key}");
    for args in [
        ["edit", "7", "--body-file", held.as_str()].as_slice(),
        &["comment", "7", &held],
        &["open", "a title", &held],
        &["open", &title, &plain],
    ] {
        let (code, out, err) = run(&w, args).await;
        assert_eq!(code, 65, "{args:?}: {err}");
        assert!(out.is_empty(), "{out}");
        assert!(err.contains("looks like a token or key"), "{err}");
        assert!(!err.contains(&key), "{err}");
        let line = if args[1] == title { 1 } else { 2 };
        assert!(err.contains(&format!(", line {line}: ")), "{err}");
    }
    assert!(writes(&w).is_empty(), "{:?}", writes(&w));
}

/// An edit is refused for what it brings in alone: a line that the item held
/// before, whatever it looks like, does not stand in the way of the rest.
#[tokio::test(flavor = "current_thread")]
async fn an_edit_is_refused_only_for_a_line_the_item_did_not_hold() {
    let pem = |body: &str| {
        let edge = |w: &str| format!("-----{w} PRIVATE KEY-----");
        format!("{}\n{body}\n{}\n", edge("BEGIN"), edge("END"))
    };
    let had = "cache key: v2-linux-x64-node22\r\nAPI_KEY=changeme1\r\n";
    let old = format!("{had}{}", pem(&"QUJD".repeat(12)));
    let d = TestDir::new("item-key-edit");
    for (n, (text, line)) in [
        (format!("a new line\n{old}and one more\n"), None),
        (format!("{old}token: a1B2c3D4e5\n"), Some(6)),
        (format!("{had}{}", pem(&"WFla".repeat(12))), Some(3)),
    ]
    .into_iter()
    .enumerate()
    {
        let w = World::new()
            .named(REPO)
            .blueprint(7, |b| b.title("Export").body(&old));
        let file = body_file(&d, &format!("{n}.md"), &text);
        let (code, _, err) = run(&w, &["edit", "7", "--body-file", &file]).await;
        match line {
            None => assert_eq!(code, 0, "{err}"),
            Some(line) => {
                assert_eq!(code, 65, "{err}");
                assert!(err.contains(&format!("the body, line {line}: ")), "{err}");
                assert!(writes(&w).is_empty());
            }
        }
    }
}
