//! `Tickets::search` over played answers (slice 12): the query each search
//! sends, the hits held to the words, `more` exact over pages, the ports'
//! search laws, and what fails the read; and `Actor::Operator`, the
//! credential of an operator's tool, which the millwright's `file-issue`
//! files with.

use std::num::NonZeroU32;
use std::sync::Arc;

use tehas_ports::laws::search;
use tehas_ports::{
    AccountId, Actor, Filter, Holder, Outcome, Pool, Refusal, Secret, TicketDigest, Tickets, Took,
    Unread, Within,
};
use testing::fake_github;

use super::super::issue_reads::Var;
use super::super::search::{query, search_question, words_of};
use super::issues::*;
use super::writes::{issue_path, writer_as};

fn n(k: u32) -> NonZeroU32 {
    NonZeroU32::new(k).unwrap()
}

/// The question of one page of hits for `q`, `first` of them, after
/// `cursor`.
fn ask(q: &str, first: u64, cursor: Option<&str>) -> String {
    body(
        &search_question(),
        &[
            ("q", Var::Text(q.to_owned())),
            ("first", Var::Int(first)),
            (
                "cursor",
                cursor.map_or(Var::Null, |c| Var::Text(c.to_owned())),
            ),
        ],
    )
}

/// A page of hits, the issues as GitHub answers them.
fn hits(issues: &[Issue], next: Option<&str>) -> String {
    let nodes: Vec<String> = issues.iter().map(Issue::json).collect();
    format!(
        r#"{{"data":{{"search":{{"pageInfo":{},"nodes":[{}]}}}}}}"#,
        info(next, None),
        nodes.join(",")
    )
}

fn titled(number: u64, title: &str, body: &str) -> Issue {
    let mut i = Issue::new(number);
    i.title = title.to_owned();
    i.body = body.to_owned();
    i
}

fn numbers(took: &Took<TicketDigest>) -> Vec<String> {
    took.items.iter().map(|d| format!("{:?}", d.key)).collect()
}

#[test]
fn the_words_are_words_and_the_query_names_this_project_alone() {
    let q = |w: &str, within, open| query("acme/web", &words_of(w), within, open);
    assert_eq!(
        q("docker pull", Within::Titles, Some(true)).as_deref(),
        Some("repo:acme/web is:issue in:title is:open docker pull")
    );
    assert_eq!(
        q("docker", Within::Everything, Some(false)).as_deref(),
        Some("repo:acme/web is:issue in:title,body is:closed docker")
    );
    assert_eq!(
        q("docker", Within::Everything, None).as_deref(),
        Some("repo:acme/web is:issue in:title,body docker")
    );
    // A qualifier, an exclusion, an operator or a group is quoted; a quote
    // of the caller's is dropped.
    assert_eq!(
        q(
            r##"repo:other/x -label "a phrase" OR not (x) is:pr @me #3 a\b"##,
            Within::Titles,
            None
        )
        .as_deref(),
        Some(
            r##"repo:acme/web is:issue in:title "repo:other/x" "-label" a phrase "OR" "not" "(x)" "is:pr" "@me" "#3" "a\b""##
        )
    );
    // No word is no search.
    assert_eq!(q("  \"\" ", Within::Titles, None), None);
}

#[test]
fn a_search_of_titles_holds_each_hit_to_its_title() {
    let q = "repo:acme/web is:issue in:title is:open Docker PULL";
    let (site, player) = played(vec![step(
        ask(q, 3, None),
        ok(hits(
            &[
                titled(4, "Docker pull times out", ""),
                titled(5, "Docker images", "docker pull, in the text alone"),
                titled(6, "docker: pull it", ""),
            ],
            None,
        )),
    )]);
    let took = items(&site)
        .search("Docker  PULL", Within::Titles, Some(true), n(2))
        .expect("the hits");
    all_played(&player);
    assert_eq!(numbers(&took), ["Number(4)", "Number(6)"]);
    assert!(!took.more);
    assert_eq!(took.items[0].title, "Docker pull times out");
}

#[test]
fn a_search_of_everything_reads_pages_until_one_more_is_kept() {
    let q = "repo:acme/web is:issue in:title,body flaky";
    let mut first: Vec<Issue> = vec![titled(1, "Flaky test", "")];
    first.push(titled(2, "Unrelated", "nothing here"));
    let (site, player) = played(vec![
        step(ask(q, 3, None), ok(hits(&first, Some("c1")))),
        step(
            ask(q, 100, Some("c1")),
            ok(hits(
                &[
                    titled(3, "Other", "a flaky step"),
                    titled(4, "More", "flaky again"),
                ],
                Some("c2"),
            )),
        ),
    ]);
    let took = items(&site)
        .search("flaky", Within::Everything, None, n(2))
        .expect("the hits");
    all_played(&player);
    assert_eq!(numbers(&took), ["Number(1)", "Number(3)"]);
    assert!(took.more, "a third was kept");
}

#[test]
fn past_the_pages_read_there_may_be_more() {
    let q = "repo:acme/web is:issue in:title rare";
    let none = || titled(9, "Nothing", "");
    let mut steps = vec![step(ask(q, 2, None), ok(hits(&[none()], Some("c0"))))];
    for page in 1..super::super::search::PAGES {
        let mut i = none();
        i.number = 10 + page as u64;
        let next = format!("c{page}");
        let after = format!("c{}", page - 1);
        steps.push(step(ask(q, 100, Some(&after)), ok(hits(&[i], Some(&next)))));
    }
    let (site, player) = played(steps);
    let took = items(&site)
        .search("rare", Within::Titles, None, n(1))
        .expect("the hits");
    all_played(&player);
    assert!(took.items.is_empty() && took.more);
}

#[test]
fn a_hit_of_another_project_or_a_hit_twice_fails_the_read() {
    let q = "repo:acme/web is:issue in:title,body x";
    let mut other = titled(4, "x", "");
    other.repo = "acme/other".to_owned();
    // Read again once, as any read that moves under it.
    let (site, player) = played(vec![
        step(ask(q, 3, None), ok(hits(&[other.clone()], None))),
        step(ask(q, 3, None), ok(hits(&[other], None))),
    ]);
    let got = items(&site).search("x", Within::Everything, None, n(2));
    all_played(&player);
    assert_eq!(got.unwrap_err(), Outcome::Unread(Unread::Inconsistent));
    let twice = titled(4, "x", "");
    let (site, player) = played(vec![
        step(
            ask(q, 3, None),
            ok(hits(std::slice::from_ref(&twice), Some("c1"))),
        ),
        step(
            ask(q, 100, Some("c1")),
            ok(hits(std::slice::from_ref(&twice), None)),
        ),
        step(
            ask(q, 3, None),
            ok(hits(std::slice::from_ref(&twice), Some("c1"))),
        ),
        step(ask(q, 100, Some("c1")), ok(hits(&[twice], None))),
    ]);
    let got = items(&site).search("x", Within::Everything, None, n(2));
    all_played(&player);
    assert_eq!(got.unwrap_err(), Outcome::Unread(Unread::Inconsistent));
}

#[test]
fn a_pull_request_is_no_hit_and_no_word_sends_nothing() {
    let q = "repo:acme/web is:issue in:title x";
    let answer = format!(
        r#"{{"data":{{"search":{{"pageInfo":{},"nodes":[{},{}]}}}}}}"#,
        info(None, None),
        pull(8),
        titled(4, "x", "").json()
    );
    let (site, player) = played(vec![step(ask(q, 3, None), ok(answer))]);
    let took = items(&site)
        .search("x", Within::Titles, None, n(2))
        .expect("the hits");
    all_played(&player);
    assert_eq!(numbers(&took), ["Number(4)"]);
    let (site, player) = played(vec![]);
    let got = items(&site).search(" \"\" ", Within::Titles, None, n(2));
    all_played(&player);
    assert_eq!(got.unwrap_err(), Outcome::Refused(Refusal::Invalid));
}

#[test]
fn githubs_error_or_an_odd_answer_fails_the_read() {
    let q = "repo:acme/web is:issue in:title x";
    let (site, player) = played(vec![step(ask(q, 3, None), status(502, "{}"))]);
    let got = items(&site).search("x", Within::Titles, None, n(2));
    all_played(&player);
    assert!(matches!(got, Err(Outcome::Unavailable { .. })), "{got:?}");
    let (site, player) = played(vec![step(ask(q, 3, None), ok(r#"{"data":{}}"#.to_owned()))]);
    let got = items(&site).search("x", Within::Titles, None, n(2));
    all_played(&player);
    assert_eq!(got.unwrap_err(), Outcome::Unread(Unread::Malformed));
}

#[test]
fn the_search_laws_hold() {
    // first_n_by_relevance: two hits, asked for three, then one, then two.
    let q = "repo:acme/web is:issue in:title,body flaky";
    let two = || hits(&[titled(1, "Flaky", ""), titled(2, "flaky too", "")], None);
    let (site, player) = played(vec![
        step(ask(q, 4, None), ok(two())),
        step(ask(q, 2, None), ok(two())),
        step(ask(q, 3, None), ok(two())),
    ]);
    let mut t = items(&site);
    search::first_n_by_relevance(|k| t.search("flaky", Within::Everything, None, k), 2)
        .expect("first n by relevance");
    all_played(&player);

    // titles_only_matches_titles: one hit by its title, one by its text.
    let both = || {
        hits(
            &[
                titled(1, "Docker pull", ""),
                titled(2, "Images", "docker pull, in the text"),
            ],
            None,
        )
    };
    let (site, player) = played(vec![
        step(
            ask("repo:acme/web is:issue in:title docker pull", 11, None),
            ok(both()),
        ),
        step(
            ask("repo:acme/web is:issue in:title,body docker pull", 11, None),
            ok(both()),
        ),
    ]);
    let mut t = items(&site);
    search::titles_only_matches_titles(
        |within| t.search("docker pull", within, None, n(10)),
        |d: &TicketDigest| d.title.as_str(),
        "docker pull",
    )
    .expect("titles only matches titles");
    all_played(&player);

    // words_never_widen: a qualifier's spelling is a word, and GitHub's
    // hits that do not hold it are not kept.
    let word = "label:bug";
    let answer = || {
        hits(
            &[
                titled(1, "label:bug in a title", ""),
                titled(2, "Other", "says label:bug"),
                titled(3, "A bug", "labelled"),
            ],
            None,
        )
    };
    let (site, player) = played(vec![
        step(
            ask(r#"repo:acme/web is:issue in:title "label:bug""#, 11, None),
            ok(answer()),
        ),
        step(
            ask(
                r#"repo:acme/web is:issue in:title,body "label:bug""#,
                11,
                None,
            ),
            ok(answer()),
        ),
    ]);
    let mut t = items(&site);
    search::words_never_widen(
        |w, within| t.search(w, within, None, n(10)),
        |d: &TicketDigest| d.title.as_str(),
        |d: &TicketDigest| {
            let body = match d.title.as_str() {
                "Other" => "says label:bug",
                "A bug" => "labelled",
                _ => "",
            };
            format!("{}\n{body}", d.title)
        },
        &[word],
    )
    .expect("words never widen");
    all_played(&player);
}

/// The operator's tool writes with the operator's own credential: never
/// the factory's, and nothing minted. A site built without it refuses the
/// actor before any request.
#[tokio::test]
async fn the_operators_writes_carry_the_operators_credential() {
    let r = super::rig(|o| o.operator = Some(Secret::new("gho_theoperators")));
    let site = Arc::clone(&r.site);
    let sent = tokio::task::spawn_blocking(move || {
        let _pass = super::super::wire::InPass::enter();
        let mut h = writer_as(&site, &Actor::Operator).expect("a write handle");
        let path = format!("{}/comments", issue_path(7));
        let body = serde_json::json!({ "body": "x" });
        let _ = h.send_write(crate::Method::POST, path, Some(&body));
        // The operator's standing on GitHub decides, as a person's.
        h.may(super::super::ticket_writes::Grant::Factory, false)
    })
    .await
    .expect("the pass");
    assert_eq!(sent, Ok(()));
    let auth: Vec<String> = r
        .fake
        .calls()
        .into_iter()
        .filter(|c| c.1.ends_with("/issues/7/comments"))
        .map(|c| c.2)
        .collect();
    assert_eq!(auth, ["Bearer gho_theoperators"]);
    assert_eq!(r.fake.mints(), 0, "the factory's token is never minted");

    let r = super::rig(|_| {});
    let site = Arc::clone(&r.site);
    let refused = tokio::task::spawn_blocking(move || {
        let _pass = super::super::wire::InPass::enter();
        writer_as(&site, &Actor::Operator).map(|_| ())
    })
    .await
    .expect("the pass");
    assert_eq!(refused, Err(Outcome::Refused(Refusal::Unsupported)));
    assert_eq!(r.requests(), 0);
}

/// The operator's tool reads with the operator's own credential too: a
/// search and the newest issues are GraphQL questions sent with it, which
/// spend the operator's budget (`Person(operator)`), never the factory's,
/// and mint nothing. The fake answers every question as a spent budget, so
/// the hold shows whose budget it was. The fake takes one token, its own,
/// which the operator's tool holds here; nothing is minted, so it is the
/// operator's that went.
#[tokio::test(flavor = "current_thread")]
async fn the_operators_reads_carry_the_operators_credential_and_spend_their_budget() {
    let script = fake_github::Script {
        limited: Some(fake_github::Limited {
            graphql: true,
            reset: 4_000_000_000,
        }),
        ..fake_github::Script::default()
    };
    let r = super::rig_on(script, |o| {
        o.operator = Some(Secret::new(fake_github::TOKEN));
    });
    let site = Arc::clone(&r.site);
    let (searched, recent) = tokio::task::spawn_blocking(move || {
        let _pass = super::super::wire::InPass::enter();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut t = site
            .tickets_until(&Actor::Operator, tehas_ports::Caller::new("test"), deadline)
            .expect("a read handle");
        let searched = t
            .search("docker", Within::Everything, None, n(3))
            .map(|_| ());
        let mut t = site
            .tickets_until(&Actor::Operator, tehas_ports::Caller::new("test"), deadline)
            .expect("a read handle");
        let recent = t.recent(&Filter::default(), n(3)).map(|_| ());
        (searched, recent)
    })
    .await
    .expect("the pass");
    assert!(
        matches!(
            searched,
            Err(Outcome::Spent {
                pool: Pool::Priced,
                ..
            })
        ),
        "{searched:?}"
    );
    // Held on the operator's budget: the next question is not sent.
    assert!(matches!(recent, Err(Outcome::Spent { .. })), "{recent:?}");
    // One request in all, the search's question; the next was held.
    let auth: Vec<String> = r.fake.calls().into_iter().map(|c| c.2).collect();
    assert_eq!(auth, [format!("Bearer {}", fake_github::TOKEN)]);
    assert_eq!(r.fake.mints(), 0, "the factory's token is never minted");
    let operator = Holder::Person(AccountId::new("operator"));
    let holders = r.site.shared().holders();
    assert!(!holders.is_empty());
    assert!(holders.iter().all(|(h, _)| *h == operator), "{holders:?}");
}

/// The operator's code host writes are a change's title and marks (slice
/// 16, the millwright's `titles`) and a new change (slice 22b, the fleet's
/// pull request) alone: a body, a marker, or any other write of the code
/// host is `Forbidden` before any request.
#[tokio::test]
async fn the_operator_writes_a_changes_title_and_marks_alone() {
    let r = super::rig(|o| o.operator = Some(Secret::new("gho_theoperators")));
    let site = Arc::clone(&r.site);
    let refused = tokio::task::spawn_blocking(move || {
        let _pass = super::super::wire::InPass::enter();
        let mut w = tehas_ports::Site::code_host_writes(&*site, &Actor::Operator, super::C)
            .expect("a write handle");
        let no = tehas_ports::ChangeNo::new(7).expect("a change");
        let none = tehas_ports::MarkerEdit::default();
        [
            w.edit_change(no, Some("t"), Some("a body"), &none)
                .map(|_| ()),
            w.close_change(no).map(|_| ()),
            w.comment_change(no, "x", &[]).map(|_| ()),
        ]
    })
    .await
    .expect("the pass");
    for got in refused {
        assert_eq!(got, Err(Outcome::Forbidden));
    }
    assert_eq!(r.requests(), 0);
}
