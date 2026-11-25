//! `Tickets::filed_by` on GitHub (I4 slice 20b), over replays: the
//! account's login by its id, then REST's list of the issues it opened,
//! newest first, page by page until one older than the time asked. The
//! ticket wizard asks it when a press's answer was lost, to find the issue
//! that press made. tehas-ports holds no law of `filed_by` itself, so the
//! list's law runs over it: `lists::past_the_bound_is_unread`.

use std::time::{Duration, Instant};

use serde_json::json;
use tehas_ports::{AccountId, At, Bound, Outcome, Tickets, Unread, laws};

use super::super::filed_by::filed_path;
use super::C;
use super::reads::{self, Played, Q, Read, every_failure, ok, ours};

const ID: u64 = 583_231;
const LOGIN: &str = "octo-person";

fn id() -> AccountId {
    AccountId::new(ID.to_string())
}

fn ok_law(law: laws::Law) {
    if let Err(broken) = law {
        panic!("{}: {}", broken.law, broken.what);
    }
}

/// The read of account `ID`'s login.
fn user_q() -> Q {
    Q::Get(format!("/user/{ID}"))
}

fn user_answer() -> String {
    json!({"login": LOGIN, "id": ID, "type": "User"}).to_string()
}

fn list_q(page: u32) -> Q {
    Q::Get(filed_path("acme", "web", LOGIN, page))
}

/// An issue of the list, opened by `by` at `at` (seconds), a pull request
/// when `pull`.
fn listed(n: u64, at: i64, by: u64, pull: bool) -> serde_json::Value {
    let created = stamp(at);
    let mut v = json!({
        "number": n,
        "title": format!("Issue {n}"),
        "body": format!("Shaped with the ticket wizard.\n\nText of {n}"),
        "html_url": format!("https://github.com/acme/web/issues/{n}"),
        "created_at": created,
        "user": {"login": LOGIN, "id": by, "type": "User"},
    });
    if pull {
        v["pull_request"] = json!({"url": "x"});
    }
    v
}

/// `at` seconds as GitHub writes a time, within the day of `SINCE`.
fn stamp(at: i64) -> String {
    let day = at - DAY;
    assert!((0..86_400).contains(&day), "the tests stay in one day");
    format!(
        "2026-11-20T{:02}:{:02}:{:02}Z",
        day / 3600,
        day / 60 % 60,
        day % 60
    )
}

fn page(items: &[serde_json::Value]) -> String {
    serde_json::Value::Array(items.to_vec()).to_string()
}

fn tickets(p: &Played) -> Box<dyn Tickets + Send> {
    p.site
        .tickets_until(&ours(), C, Instant::now() + Duration::from_secs(60))
        .expect("a tickets handle")
}

/// 2026-11-20T00:00:00Z.
const DAY: i64 = 1_795_132_800;
const SINCE: i64 = DAY + 3600;

#[test]
fn filed_by_reads_the_login_then_the_list_newest_first_and_answers_oldest_first() {
    // Newest first: two of the account's issues since the time, a pull
    // request among them, then one older, where the read stops.
    let first = page(&[
        listed(12, SINCE + 30, ID, false),
        listed(11, SINCE + 20, ID, true),
        listed(10, SINCE, ID, false),
        listed(9, SINCE - 1, ID, false),
    ]);
    let p = reads::played(vec![
        user_q().step(ok(&user_answer())),
        list_q(1).step(ok(&first)),
    ]);
    let got = tickets(&p)
        .filed_by(&id(), At::new(SINCE), Bound::new(30).unwrap())
        .unwrap()
        .into_items();
    p.all_asked();
    let numbers: Vec<String> = got.iter().map(|f| format!("{:?}", f.key)).collect();
    assert_eq!(got.len(), 2, "{numbers:?}");
    assert_eq!(got[0].title, "Issue 10");
    assert_eq!(got[1].title, "Issue 12");
    assert_eq!(got[1].first_line, "Shaped with the ticket wizard.");
    assert_eq!(
        got[1].link.as_str(),
        "https://github.com/acme/web/issues/12"
    );
}

#[test]
fn filed_by_reads_page_after_page_until_one_older() {
    let full: Vec<serde_json::Value> = (0..100)
        .map(|i| listed(300 - i, SINCE + 1000 - i as i64, ID, false))
        .collect();
    let p = reads::played(vec![
        user_q().step(ok(&user_answer())),
        list_q(1).step(ok(&page(&full))),
        list_q(2).step(ok(&page(&[listed(100, SINCE - 5, ID, false)]))),
    ]);
    let got = tickets(&p)
        .filed_by(&id(), At::new(SINCE), Bound::new(200).unwrap())
        .unwrap();
    assert_eq!(got.items().len(), 100);
    p.all_asked();
}

#[test]
fn filed_by_past_the_bound_is_unread() {
    let three = page(&[
        listed(3, SINCE + 3, ID, false),
        listed(2, SINCE + 2, ID, false),
        listed(1, SINCE + 1, ID, false),
    ]);
    let p = reads::played(vec![
        user_q().step(ok(&user_answer())),
        list_q(1).step(ok(&three)),
        user_q().step(ok(&user_answer())),
        list_q(1).step(ok(&three)),
    ]);
    let mut h = tickets(&p);
    ok_law(laws::lists::past_the_bound_is_unread(
        |b| h.filed_by(&id(), At::new(SINCE), b),
        3,
    ));
    p.all_asked();
}

#[test]
fn an_issue_of_another_account_in_the_list_is_inconsistent() {
    let p = reads::played(vec![
        user_q().step(ok(&user_answer())),
        list_q(1).step(ok(&page(&[listed(4, SINCE + 1, ID + 1, false)]))),
    ]);
    assert_eq!(
        tickets(&p)
            .filed_by(&id(), At::new(SINCE), Bound::new(30).unwrap())
            .map(|_| ()),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    p.all_asked();
}

#[test]
fn an_id_github_never_gives_is_refused_with_no_request() {
    let p = reads::played(vec![]);
    let got = tickets(&p).filed_by(
        &AccountId::new("0"),
        At::new(SINCE),
        Bound::new(30).unwrap(),
    );
    assert!(matches!(got, Err(Outcome::Refused(_))), "{got:?}");
    p.all_asked();
}

#[test]
fn every_failure_of_filed_by_is_its_outcome() {
    every_failure(&Read {
        name: "filed_by",
        steps: vec![
            (user_q(), ok(&user_answer())),
            (list_q(1), ok(&page(&[listed(5, SINCE + 1, ID, false)]))),
        ],
        run: |p| {
            tickets(p)
                .filed_by(&id(), At::new(SINCE), Bound::new(30).unwrap())
                .map(|_| ())
        },
        unlike: Vec::new(),
    });
}
