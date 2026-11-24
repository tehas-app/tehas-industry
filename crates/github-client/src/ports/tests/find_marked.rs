//! `Tickets::find_marked` over played answers (I4 slice 21): the issues
//! carrying a mark, listed whole to a bound, each read whole as its
//! blueprint, and kept when a body or a comment of ours holds the marker
//! asked for. The marker is the literal text industry 1.0 filed
//! (`samples/om-1.0-body.md`), so these tests fail if the reader stops
//! reading it.

use std::num::NonZeroU64;

use tehas_ports::{Filter, Mark, MarkName, Marker, MarkerKey, Outcome, TicketKey, Tickets, Unread};

use super::super::blueprints::{Take, blueprint_question};
use super::super::replay::{Exchange, Heard, Step};
use super::super::site::GitHub;
use super::super::tickets::{FIND_MARKED_MAX, list_question, narrow};
use super::REPO_PATH;
use super::issues::*;

/// An om issue's body as industry 1.0 filed it, its marker last.
const FILED: &str = include_str!("samples/om-1.0-body.md");
const PRINT: &str = "0123456789abcdef";
/// The user id of the App's bot account.
const BOT: u64 = 900;

fn om() -> Mark {
    Mark::Project(MarkName::new("om").unwrap())
}

/// om's marker, as `industry om` asks for it.
fn marker() -> Marker {
    Marker::Project {
        name: MarkName::new(queue::ticket::OM).unwrap(),
        key: Some(MarkerKey::new(format!("fingerprint={PRINT}")).unwrap()),
        fields: vec![("fingerprint".to_owned(), PRINT.to_owned())],
    }
}

/// The filed body's marker line alone, for `print`.
fn line_of(print: &str) -> String {
    let line = FILED.lines().last().unwrap();
    assert!(line.contains(PRINT), "the sample holds the marker last");
    line.replace(PRINT, print)
}

fn ours() -> String {
    bot("acme-industry", BOT)
}

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

/// Issue `n` carrying `om`, written by the App's bot.
fn labelled(n: u64, body: &str, comments: &[Note]) -> Issue {
    let mut i = Issue::new(n);
    i.body = body.to_owned();
    i.author = ours();
    i.labels = vec![("LA_om".to_owned(), "om".to_owned())];
    i.comments = notes_page(comments.len() as u64, comments, info(None, None));
    i
}

fn note_by(id: u64, on: u64, body: &str, author: String) -> Note {
    let mut n = Note::new(id, on, body);
    n.author = author;
    n
}

#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn filter(open: Option<bool>) -> Filter {
    let mut f = Filter::default();
    f.open = open;
    f.carrying = vec![om()];
    f
}

/// A page of the list, `total` in all, its cursor `at` and the next's.
fn list_page(
    open: Option<bool>,
    total: usize,
    issues: &[Issue],
    at: Option<&str>,
    next: Option<&str>,
) -> Step {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    let answer = data(format!(
        r#"{{"issues":{{"totalCount":{total},"pageInfo":{},"nodes":[{}]}}}}"#,
        info(next, None),
        nodes.join(",")
    ));
    let narrow = narrow(&filter(open)).unwrap();
    let mut v = vars(None, Some(at));
    v.extend(narrow.vars());
    step(body(&list_question(&narrow), &v), ok(answer))
}

fn list_step(issues: &[Issue]) -> Step {
    list_page(None, issues.len(), issues, None, None)
}

fn blueprint_step(i: &Issue) -> Step {
    step(
        body(
            &blueprint_question(Take::All { bound: 1000 }),
            &vars(Some(i.number), None),
        ),
        ok(one(i.json())),
    )
}

/// A played site that knows the App's bot account, as `Identity::me`
/// leaves it.
fn site(
    steps: Vec<Step>,
) -> (
    std::sync::Arc<GitHub>,
    std::sync::Arc<super::super::replay::Player>,
) {
    let (site, player) = played(steps);
    site.shared().learn_bot(BOT);
    (site, player)
}

fn find(site: &GitHub, open: Option<bool>) -> tehas_ports::Got<Vec<TicketKey>> {
    let m = marker();
    items(site)
        .find_marked(&om(), &m.kind(), &m.key().unwrap(), open)
        .map(|w| w.items().to_vec())
}

#[test]
fn a_marker_of_ours_in_the_text_or_a_comment_finds_its_issue_and_only_those() {
    let line = line_of(PRINT);
    let all = [
        // 1.0's filing, whole.
        labelled(3, FILED, &[]),
        // A raise: the marker in a comment of ours.
        labelled(
            4,
            "Filed by hand.",
            &[note_by(41, 4, &format!("Raised.\n\n{line}"), ours())],
        ),
        // Quoted: no marker.
        labelled(5, &format!("> {line}"), &[]),
        // Another fingerprint.
        labelled(6, &line_of("ffffffffffffffff"), &[]),
        // A stranger's comment holding the marker.
        labelled(
            7,
            "Filed by hand.",
            &[note_by(71, 7, &line, user("stranger", 31))],
        ),
    ];
    let mut steps = vec![list_step(&all)];
    steps.extend(all.iter().map(blueprint_step));
    let (site, player) = site(steps);
    assert_eq!(find(&site, None), Ok(vec![key(3), key(4)]));
    all_played(&player);
}

#[test]
fn a_marker_in_a_strangers_body_or_another_bots_is_not_ours() {
    let mut strangers = labelled(3, FILED, &[]);
    strangers.author = user("stranger", 31);
    let mut by_a_bot = labelled(5, FILED, &[]);
    by_a_bot.author = bot("acme-industry", 901);
    let all = [strangers, by_a_bot];
    let mut steps = vec![list_step(&all)];
    steps.extend(all.iter().map(blueprint_step));
    let (site, player) = site(steps);
    assert_eq!(find(&site, None), Ok(vec![]));
    all_played(&player);
}

/// A REST read and GitHub's answer.
fn get(path: String, answer: Heard) -> Step {
    Step::Asked(Exchange {
        method: "GET".to_owned(),
        path,
        body: None,
        tag: None,
        bearer: None,
        answer,
    })
}

/// The reads of `login`'s standing (id `id`): the account, then its
/// permission on the project, `role` and `word` as GitHub gives them.
fn standing_steps(login: &str, id: u64, role: &str, word: &str) -> [Step; 2] {
    [
        get(
            format!("/user/{id}"),
            ok(format!(r#"{{"login":"{login}","id":{id},"type":"User"}}"#)),
        ),
        get(
            format!("{REPO_PATH}/collaborators/{login}/permission"),
            ok(format!(
                r#"{{"permission":"{word}","role_name":"{role}","user":{{"login":"{login}","id":{id},"type":"User"}}}}"#
            )),
        ),
    ]
}

/// The lead's ruling: an issue whose body our bot wrote, its marker still
/// standing, is ours when its last editor stands at Triage or higher, and
/// not ours after anyone else's edit, even one that keeps the marker.
#[test]
fn an_edit_keeps_it_ours_only_by_an_account_of_triage_or_higher() {
    let edited_by = |n: u64, login: &str, id: u64| {
        let mut i = labelled(n, FILED, &[]);
        i.editor = Some((T1.to_owned(), Some(user(login, id))));
        i
    };
    let triager = edited_by(3, "triager", 7);
    let reader = edited_by(4, "reader", 8);
    let stranger = edited_by(5, "stranger", 31);
    let maintainer_comment = labelled(
        6,
        "Filed by hand.",
        &[{
            let mut n = note_by(61, 6, &format!("Raised.\n\n{}", line_of(PRINT)), ours());
            n.edited = Some((T1.to_owned(), Some(user("maintainer", 9))));
            n
        }],
    );
    let mut steps = vec![list_step(&[
        triager.clone(),
        reader.clone(),
        stranger.clone(),
        maintainer_comment.clone(),
    ])];
    steps.push(blueprint_step(&triager));
    steps.extend(standing_steps("triager", 7, "triage", "read"));
    steps.push(blueprint_step(&reader));
    steps.extend(standing_steps("reader", 8, "read", "read"));
    steps.push(blueprint_step(&stranger));
    steps.push(get(
        "/user/31".to_owned(),
        ok(r#"{"login":"stranger","id":31,"type":"User"}"#.to_owned()),
    ));
    steps.push(get(
        format!("{REPO_PATH}/collaborators/stranger/permission"),
        status(404, "{}"),
    ));
    steps.push(get(
        "/user/31".to_owned(),
        ok(r#"{"login":"stranger","id":31,"type":"User"}"#.to_owned()),
    ));
    steps.push(blueprint_step(&maintainer_comment));
    steps.extend(standing_steps("maintainer", 9, "maintain", "write"));
    let (site, player) = site(steps);
    assert_eq!(find(&site, None), Ok(vec![key(3), key(6)]));
    all_played(&player);
}

#[test]
fn with_no_bot_account_known_nothing_is_ours() {
    let all = [labelled(3, FILED, &[])];
    let mut steps = vec![list_step(&all)];
    steps.extend(all.iter().map(blueprint_step));
    let (site, player) = played(steps);
    assert_eq!(find(&site, None), Ok(vec![]));
    all_played(&player);
}

#[test]
fn the_list_is_read_over_every_page_and_open_is_asked_of_github() {
    let closed_one = |n: u64, body: &str| labelled(n, body, &[]).closed("COMPLETED", Vec::new());
    let first = closed_one(3, "no marker");
    let closed = closed_one(4, FILED);
    let (site, player) = site(vec![
        list_page(
            Some(false),
            2,
            std::slice::from_ref(&first),
            None,
            Some("c1"),
        ),
        list_page(
            Some(false),
            2,
            std::slice::from_ref(&closed),
            Some("c1"),
            None,
        ),
        blueprint_step(&first),
        blueprint_step(&closed),
    ]);
    assert_eq!(find(&site, Some(false)), Ok(vec![key(4)]));
    all_played(&player);
}

#[test]
fn more_issues_than_the_bound_is_cut_with_none_read() {
    let n = FIND_MARKED_MAX as usize + 1;
    let all: Vec<Issue> = (1..=n as u64).map(|i| labelled(i, "x", &[])).collect();
    let pages: Vec<&[Issue]> = all.chunks(100).collect();
    let mut steps = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        let at = (i > 0).then(|| format!("c{i}"));
        let next = (i + 1 < pages.len()).then(|| format!("c{}", i + 1));
        steps.push(list_page(None, n, page, at.as_deref(), next.as_deref()));
    }
    let (site, player) = site(steps);
    assert_eq!(find(&site, None), Err(Outcome::Unread(Unread::Cut)));
    all_played(&player);
}

#[test]
fn past_the_comments_bound_the_body_of_ours_still_vouches_else_it_is_cut() {
    let many = |n: u64, body: &str| {
        let mut i = labelled(n, body, &[]);
        i.comments = notes_page(1001, &[], info(None, None));
        i
    };
    let body_only = |i: &Issue| {
        step(
            body(
                &blueprint_question(Take::Last { n: 0, cut: true }),
                &vars(Some(i.number), None),
            ),
            ok(one(i.json())),
        )
    };
    let vouched = many(3, FILED);
    let (s, player) = site(vec![
        list_step(std::slice::from_ref(&vouched)),
        blueprint_step(&vouched),
        body_only(&vouched),
    ]);
    assert_eq!(find(&s, None), Ok(vec![key(3)]));
    all_played(&player);

    let unknown = many(3, "no marker");
    let (s, player) = site(vec![
        list_step(std::slice::from_ref(&unknown)),
        blueprint_step(&unknown),
        body_only(&unknown),
    ]);
    assert_eq!(find(&s, None), Err(Outcome::Unread(Unread::Cut)));
    all_played(&player);
}

#[test]
fn a_failed_read_of_one_issue_is_the_answer_never_a_shorter_list() {
    let one_issue = labelled(3, "no marker", &[]);
    let (site, player) = site(vec![
        list_step(std::slice::from_ref(&one_issue)),
        step(
            body(
                &blueprint_question(Take::All { bound: 1000 }),
                &vars(Some(3), None),
            ),
            status(502, "{}"),
        ),
    ]);
    assert!(
        matches!(find(&site, None), Err(Outcome::Unavailable { .. })),
        "a 502 is no answer"
    );
    all_played(&player);
}
