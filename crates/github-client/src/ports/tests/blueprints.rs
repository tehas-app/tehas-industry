//! The blueprints port's reads over played answers: a blueprint and its
//! comments, paged and held to the issue's count, editors, and failures.

use std::num::NonZeroU32;

use tehas_ports::{
    BlueprintNo, Blueprints, Bound, CommentId, Depth, Outcome, Passing, Sent, Unread,
};

use super::super::blueprints::{
    Take, again_question, blueprint_question, body_question, comments_first_question,
    comments_question,
};
use super::issues::*;
use tehas_ports::Site as _;

fn no(n: u64) -> BlueprintNo {
    BlueprintNo::new(n).unwrap()
}

fn notes(from: u64, count: u64) -> Vec<Note> {
    (from..from + count)
        .map(|id| Note::new(id, 7, &format!("comment {id}")))
        .collect()
}

/// Issue 7 with `total` comments, of which `page` is the first page asked.
fn with_comments(total: u64, page: &[Note], info: String) -> Issue {
    let mut i = Issue::new(7);
    i.comments = format!(r#""updatedAt":"{T1}",{}"#, notes_page(total, page, info));
    i
}

fn blueprint_ask(take: Take) -> String {
    body(&blueprint_question(take), &vars(Some(7), None))
}

fn page_ask(take: Take, cursor: &str) -> String {
    body(&comments_question(take), &vars(Some(7), Some(Some(cursor))))
}

fn again_ask() -> String {
    body(&again_question(), &vars(Some(7), None))
}

/// A page of comments past the first, as its own question answers it.
fn page_answer(total: u64, page: &[Note], info: String) -> String {
    one(format!(
        r#"{{"__typename":"Issue","number":7,"repository":{{"nameWithOwner":"{}"}},"updatedAt":"{T1}",{}}}"#,
        super::REPO,
        notes_page(total, page, info)
    ))
}

fn again_answer(total: u64, updated: &str) -> String {
    one(format!(
        r#"{{"__typename":"Issue","number":7,"repository":{{"nameWithOwner":"{}"}},"updatedAt":"{updated}","comments":{{"totalCount":{total}}}}}"#,
        super::REPO
    ))
}

const ALL: Take = Take::All { bound: 1000 };

#[test]
fn a_whole_read_pages_by_a_hundred_and_reads_again_after_more_than_one() {
    for total in [0u64, 1, 100, 101, 201] {
        let all = notes(1, total);
        let pages: Vec<&[Note]> = if total == 0 {
            vec![&all[..]]
        } else {
            all.chunks(100).collect()
        };
        let mut steps = Vec::new();
        for (i, page) in pages.iter().enumerate() {
            let next = (i + 1 < pages.len()).then(|| format!("c{}", i + 1));
            let info = info(next.as_deref(), None);
            if i == 0 {
                steps.push(step(
                    blueprint_ask(ALL),
                    ok(one(with_comments(total, page, info).json())),
                ));
            } else {
                steps.push(step(
                    page_ask(ALL, &format!("c{i}")),
                    ok(page_answer(total, page, info)),
                ));
            }
        }
        if pages.len() > 1 {
            steps.push(step(again_ask(), ok(again_answer(total, T1))));
        }
        let asked = steps.len();
        let (site, player) = played(steps);
        let b = items(&site)
            .blueprint(no(7), Depth::All)
            .expect("the blueprint");
        all_played(&player);
        assert_eq!(b.comments.items.len() as u64, total, "{total}");
        assert!(!b.comments.more);
        assert_eq!(site.meter()[0].calls as usize, asked, "{total} comments");
        let want = match total {
            0..=100 => 1,
            101 => 3,
            _ => 4,
        };
        assert_eq!(asked, want);
    }
}

#[test]
fn a_comment_deleted_and_one_posted_between_pages_is_read_again_once() {
    let first = notes(1, 100);
    let moved = || {
        // Page two: comment 50 went and 201 came, so the count holds but
        // the issue moved: its update time is later on the read again.
        vec![
            step(
                blueprint_ask(ALL),
                ok(one(
                    with_comments(101, &first, info(Some("c1"), None)).json()
                )),
            ),
            step(
                page_ask(ALL, "c1"),
                ok(page_answer(
                    101,
                    &[Note::new(201, 7, "new")],
                    info(None, None),
                )),
            ),
            step(again_ask(), ok(again_answer(101, T2))),
        ]
    };
    // Inconsistent twice: the answer.
    let (site, player) = played([moved(), moved()].concat());
    let got = items(&site).blueprint(no(7), Depth::All);
    assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Inconsistent)));
    all_played(&player);
    // Inconsistent once, then whole: read again once.
    let second = notes(101, 1);
    let mut steps = moved();
    steps.push(step(
        blueprint_ask(ALL),
        ok(one(
            with_comments(101, &first, info(Some("c1"), None)).json()
        )),
    ));
    steps.push(step(
        page_ask(ALL, "c1"),
        ok(page_answer(101, &second, info(None, None))),
    ));
    steps.push(step(again_ask(), ok(again_answer(101, T1))));
    let (site, player) = played(steps);
    let got = items(&site)
        .blueprint(no(7), Depth::All)
        .expect("read again once");
    all_played(&player);
    assert_eq!(got.comments.items.len(), 101);
}

#[test]
fn a_count_that_changes_between_pages_is_inconsistent() {
    let first = notes(1, 100);
    let page = |total| {
        vec![
            step(
                blueprint_ask(ALL),
                ok(one(
                    with_comments(101, &first, info(Some("c1"), None)).json()
                )),
            ),
            step(
                page_ask(ALL, "c1"),
                ok(page_answer(total, &notes(101, 1), info(None, None))),
            ),
        ]
    };
    let (site, player) = played([page(102), page(100)].concat());
    let got = items(&site).blueprint(no(7), Depth::All);
    assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Inconsistent)));
    all_played(&player);
}

#[test]
fn ids_out_of_order_or_twice_are_inconsistent() {
    let mut swapped = notes(1, 3);
    swapped.swap(0, 1);
    let twice = vec![Note::new(1, 7, "a"), Note::new(1, 7, "a")];
    let elsewhere = vec![Note::new(1, 8, "a")];
    for page in [swapped, twice, elsewhere] {
        let total = page.len() as u64;
        let answer = ok(one(with_comments(total, &page, info(None, None)).json()));
        let (site, _) = played(vec![
            step(blueprint_ask(ALL), answer.clone()),
            step(blueprint_ask(ALL), answer),
        ]);
        let got = items(&site).blueprint(no(7), Depth::All);
        assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Inconsistent)));
    }
}

#[test]
fn a_page_short_of_the_count_is_inconsistent_never_whole() {
    let page = notes(1, 3);
    let answer = ok(one(with_comments(5, &page, info(None, None)).json()));
    let (site, _) = played(vec![
        step(blueprint_ask(ALL), answer.clone()),
        step(blueprint_ask(ALL), answer),
    ]);
    let got = items(&site).blueprint(no(7), Depth::All);
    assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Inconsistent)));
}

#[test]
fn the_newest_n_go_back_from_the_newest_page() {
    let take = Take::Last { n: 150, cut: false };
    let newest = notes(101, 100);
    let steps = vec![
        step(
            blueprint_ask(take),
            ok(one(
                with_comments(200, &newest, info(None, Some("p1"))).json()
            )),
        ),
        step(
            page_ask(take, "p1"),
            ok(page_answer(200, &notes(1, 100)[..], info(None, None))),
        ),
        step(again_ask(), ok(again_answer(200, T1))),
    ];
    let (site, player) = played(steps);
    let depth = Depth::Last {
        notes: NonZeroU32::new(150).unwrap(),
    };
    let b = items(&site).blueprint(no(7), depth).unwrap();
    all_played(&player);
    assert_eq!(b.comments.items.len(), 150);
    assert!(b.comments.more);
    assert_eq!(b.comments.items[0].id, CommentId::new("51"));
    assert_eq!(b.comments.items[149].id, CommentId::new("200"));
}

#[test]
fn cut_takes_the_last_few_with_their_texts_cut() {
    let take = Take::Last { n: 2, cut: true };
    let mut last = notes(9, 2);
    last[1].body = "\u{e4}".repeat(300);
    let (site, player) = played(vec![step(
        blueprint_ask(take),
        ok(one(with_comments(10, &last, info(None, Some("p"))).json())),
    )]);
    let b = items(&site)
        .blueprint(no(7), Depth::Cut { notes: 2 })
        .unwrap();
    all_played(&player);
    assert_eq!(b.comments.items.len(), 2);
    assert!(b.comments.more);
    assert_eq!(b.comments.items[1].body.chars().count(), 200);
    // The comment's revision is its text as GitHub holds it.
    assert_ne!(b.comments.items[0].revision, b.comments.items[1].revision);
}

#[test]
fn the_comment_id_keeps_githubs_database_id() {
    let (site, _) = played(vec![step(
        blueprint_ask(ALL),
        ok(one(with_comments(
            1,
            &[Note::new(4_000_123_456, 7, "x")],
            info(None, None),
        )
        .json())),
    )]);
    let b = items(&site).blueprint(no(7), Depth::All).unwrap();
    assert_eq!(b.comments.items[0].id, CommentId::new("4000123456"));
}

#[test]
fn an_editor_is_none_only_when_unedited() {
    let mut edited = Note::new(1, 7, "x");
    edited.edited = Some((T2.to_owned(), Some(user("fixer", 31))));
    let unedited = Note::new(3, 7, "z");
    let mut issue = with_comments(2, &[edited, unedited.clone()], info(None, None));
    issue.editor = Some((T1.to_owned(), Some(user("editor", 41))));
    let (site, _) = played(vec![step(blueprint_ask(ALL), ok(one(issue.json())))]);
    let b = items(&site).blueprint(no(7), Depth::All).unwrap();
    assert_eq!(b.editor.as_ref().map(|a| a.login.as_str()), Some("editor"));
    assert!(b.edited.is_some());
    let c = &b.comments.items;
    assert_eq!(
        c[0].editor.as_ref().map(|a| a.login.as_str()),
        Some("fixer")
    );
    assert_eq!((c[1].editor.clone(), c[1].edited), (None, None));
}

#[test]
fn a_deleted_editor_is_ghost_never_unedited_or_ours() {
    let mut gone = Note::new(2, 7, "y");
    gone.edited = Some((T2.to_owned(), None));
    let mut issue = with_comments(1, &[gone], info(None, None));
    issue.editor = Some((T1.to_owned(), None));
    let (site, _) = played(vec![step(blueprint_ask(ALL), ok(one(issue.json())))]);
    let b = items(&site).blueprint(no(7), Depth::All).unwrap();
    for (editor, edited) in [
        (&b.editor, b.edited),
        (&b.comments.items[0].editor, b.comments.items[0].edited),
    ] {
        let editor = editor.as_ref().expect("an editor");
        assert_eq!(editor.login.as_str(), "ghost");
        assert_eq!(editor.kind, tehas_ports::AccountKind::Unknown);
        assert_eq!(editor.id, None);
        assert!(edited.is_some());
    }
}

#[test]
fn a_pull_requests_number_is_no_blueprint() {
    let ask = body(&blueprint_question(ALL), &vars(Some(40), None));
    let (site, player) = played(vec![step(ask, ok(one(pull(40))))]);
    let got = items(&site).blueprint(no(40), Depth::All);
    assert_eq!(got.map(|_| ()), Err(Outcome::NotFound));
    all_played(&player);
}

#[test]
fn a_failure_on_a_later_page_of_comments_is_its_outcome() {
    let first = notes(1, 100);
    for (heard, want) in [
        (status(403, r#"{"message":"no"}"#), Outcome::Forbidden),
        (
            fault(super::super::wire::Fault::Late),
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            },
        ),
        (
            ok(
                r#"{"data":{"repository":null},"errors":[{"type":"INTERNAL","message":"x"}]}"#
                    .to_owned(),
            ),
            Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::Maybe,
            },
        ),
    ] {
        let (site, player) = played(vec![
            step(
                blueprint_ask(ALL),
                ok(one(
                    with_comments(101, &first, info(Some("c1"), None)).json()
                )),
            ),
            step(page_ask(ALL, "c1"), heard),
        ]);
        let got = items(&site).blueprint(no(7), Depth::All);
        assert_eq!(got.map(|_| ()), Err(want));
        all_played(&player);
    }
}

#[test]
fn comments_past_their_bound_are_cut_from_the_first_page() {
    let doc = comments_first_question(Take::All { bound: 2 });
    let (site, player) = played(vec![step(
        body(&doc, &vars(Some(7), None)),
        ok(one(with_comments(3, &notes(1, 3), info(None, None)).json())),
    )]);
    let got = items(&site).comments(no(7), Bound::new(2).unwrap());
    assert_eq!(got.map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
    all_played(&player);
}

#[test]
fn attachments_are_read_from_the_body_by_githubs_rule() {
    let mut i = Issue::new(7);
    i.body = "See [log](https://github.com/user-attachments/files/123/run.log) and ![shot](https://github.com/user-attachments/assets/0b6e-41) and again https://github.com/user-attachments/files/123/run.log".to_owned();
    let (site, player) = played(vec![step(
        body(&body_question(), &vars(Some(7), None)),
        ok(one(i.json())),
    )]);
    let all = items(&site).attachments(no(7)).unwrap().into_items();
    all_played(&player);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].name.as_deref(), Some("run.log"));
    assert_eq!(all[1].name, None);
}

/// tehas's law of the plural edit reads (Decided 119). The adapter
/// answers each singular `Refused(Unsupported)` with no request, so the
/// provided plurals give that for every item, in the order asked.
#[test]
fn law_several_edits_are_each_ones() {
    let (site, player) = played(Vec::new());
    let nos = [no(7), no(8), no(7)];
    let ids = [CommentId::new("IC_1"), CommentId::new("IC_2")];
    let law = tehas_ports::laws::blueprints::several_edits_are_each_ones(
        &mut items(&site),
        &nos,
        &ids,
        Bound::new(1).unwrap(),
    );
    assert_eq!(law, Ok(()));
    let mut h = items(&site);
    let unsupported = Outcome::Refused(tehas_ports::Refusal::Unsupported);
    let got = h.body_edits_of(&nos, Bound::new(1).unwrap());
    assert_eq!(got.iter().map(|(n, _)| *n).collect::<Vec<_>>(), nos);
    assert!(
        got.iter()
            .all(|(_, g)| g.as_ref().err() == Some(&unsupported))
    );
    let got = h.comment_edits_of(&ids, Bound::new(1).unwrap());
    assert_eq!(got.iter().map(|(i, _)| i.clone()).collect::<Vec<_>>(), ids);
    assert!(
        got.iter()
            .all(|(_, g)| g.as_ref().err() == Some(&unsupported))
    );
    all_played(&player);
}
