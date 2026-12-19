//! Abandoned work: the pure rules of `stale`, and `stale::read` against
//! tehas's fake site, as the operator reads it (I4 slice 16).

use std::sync::Arc;

use millwright::Said;
use millwright::{
    Ask, AskOutcome, Item, LIST_MAX, QUESTION, REFRESHING, RUNNING, STOPPED, StaleKind, Touch,
    asks, hours, stale, stale_read,
};
use serde_json::json;
use tehas_ports::fake::{BoardOp, FakeSite, Fault, Faulty, IdentityOp, Op, World};
use tehas_ports::{
    Account, AccountId, AccountKind, At, ChangeHappened, CloseReason, Login, Mark, Mergeable,
    NotMergeable, Pool, Realm, Site, Standing,
};

// 2026-11-02T12:00:00Z
const NOW: i64 = 1_793_620_800;
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;
const HEAD: &str = "abc1234def";
/// The millwright's own account, an App's.
const MW: &str = "to-millwright";

/// Industry's ask for pull request `pr` at `head`, first answered `ago`
/// seconds before [`NOW`].
fn ask(pr: u64, head: &str, outcome: AskOutcome, ago: i64) -> Ask {
    Ask {
        pr,
        head_sha: head.into(),
        since: NOW - ago,
        at: NOW - 60,
        outcome,
        why: None,
    }
}

/// An account of the code host with an id of its own login: the
/// millwright's an App's, any other a person's.
fn account(login: &str) -> Account {
    let kind = if login == MW {
        AccountKind::Bot
    } else {
        AccountKind::Person
    };
    let mut a = Account::new(Realm::CodeHost, Login::new(login), kind);
    a.id = Some(AccountId::new(format!("id-{login}")));
    a
}

fn t(who: &str, at: &str) -> Touch {
    Touch {
        who: who.into(),
        by: Some(account(who)),
        at: at.into(),
    }
}

fn issue(n: u64, touches: Vec<Touch>) -> Item {
    Item {
        kind: StaleKind::Issue,
        number: n,
        title: format!("issue {n}"),
        opened: t("someone", "2026-10-01T00:00:00Z"),
        touches,
        cut: false,
        marks: vec![STOPPED],
        issue: None,
        head: String::new(),
        draft: false,
        conflicting: false,
        mergeable_unknown: false,
        issue_open: None,
        others: Vec::new(),
    }
}

fn pull(n: u64, draft: bool, conflicting: bool, marks: &[Mark]) -> Item {
    Item {
        kind: StaleKind::Pull,
        issue: Some(n - 100),
        head: HEAD.into(),
        draft,
        conflicting,
        issue_open: Some(true),
        marks: marks.to_vec(),
        ..issue(n, vec![t("bot", "2026-11-01T00:00:00Z")])
    }
}

fn mw() -> Vec<Account> {
    vec![account(MW)]
}

#[test]
fn now_is_the_time_the_tests_say() {
    assert_eq!(
        stale(
            &[issue(1, vec![t("a", "2026-11-02T00:00:00Z")])],
            &[],
            &[],
            12,
            NOW
        )
        .len(),
        1
    );
    assert!(
        stale(
            &[issue(1, vec![t("a", "2026-11-02T00:00:01Z")])],
            &[],
            &[],
            12,
            NOW
        )
        .is_empty()
    );
}

#[test]
fn a_ticket_touched_within_the_hours_is_not_stale() {
    let fresh = issue(1, vec![t("owner", "2026-11-02T06:00:00Z")]);
    assert!(stale(&[fresh], &[], &mw(), 12, NOW).is_empty());
}

#[test]
fn a_ticket_untouched_for_the_hours_is_stale_with_who_and_how_long() {
    let old = issue(7, vec![t("owner", "2026-11-01T10:00:00Z")]);
    assert_eq!(
        stale(&[old], &[], &mw(), 12, NOW),
        ["stale issue #7 last=2026-11-01T10:00:00Z by=owner for=1d2h mw=- issue 7"]
    );
}

#[test]
fn the_millwrights_own_touches_do_not_reset_the_clock() {
    let touched = issue(
        7,
        vec![
            t("owner", "2026-11-01T10:00:00Z"),
            t(MW, "2026-11-02T11:00:00Z"),
            t(MW, "2026-11-02T11:30:00Z"),
        ],
    );
    let lines = stale(&[touched], &[], &mw(), 12, NOW);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("by=owner"), "{lines:?}");
    // It has acted since: the line says when, so a pass does not act again.
    assert!(lines[0].contains(" mw=2026-11-02T11:30:00Z "), "{lines:?}");
}

/// The ignored are told by account, never by login: a person's account
/// of the same name as the millwright's, or one with no id, is not it.
#[test]
fn the_ignored_are_told_by_account_not_by_login() {
    let mut namesake = t(MW, "2026-11-02T11:00:00Z");
    if let Some(a) = namesake.by.as_mut() {
        a.kind = AccountKind::Person;
    }
    let mut no_id = t(MW, "2026-11-02T11:00:00Z");
    if let Some(a) = no_id.by.as_mut() {
        a.id = None;
    }
    for touch in [namesake, no_id] {
        let it = issue(7, vec![t("owner", "2026-11-01T10:00:00Z"), touch]);
        assert!(stale(&[it], &[], &mw(), 12, NOW).is_empty());
    }
}

#[test]
fn the_millwrights_touch_before_the_last_other_one_is_not_an_act_since() {
    let answered = issue(
        7,
        vec![
            t(MW, "2026-10-31T10:00:00Z"),
            t("owner", "2026-11-01T10:00:00Z"),
        ],
    );
    let lines = stale(&[answered], &[], &mw(), 12, NOW);
    assert!(lines[0].contains(" mw=- "), "{lines:?}");
}

#[test]
fn a_factorys_or_a_persons_touch_does_reset_it() {
    let run = issue(7, vec![t("tehas-bot", "2026-11-02T11:00:00Z")]);
    assert!(stale(&[run], &[], &mw(), 12, NOW).is_empty());
}

#[test]
fn a_cut_timeline_of_only_the_millwrights_touches_is_not_known_so_left_out() {
    let mut cut = issue(7, vec![t(MW, "2026-11-02T11:00:00Z")]);
    cut.cut = true;
    assert!(stale(&[cut.clone()], &[], &mw(), 12, NOW).is_empty());
    // Not cut: the opening is the last touch that counts.
    cut.cut = false;
    assert_eq!(stale(&[cut], &[], &mw(), 12, NOW).len(), 1);
}

#[test]
fn an_issue_a_run_owns_is_never_stale() {
    let mut owned = issue(7, vec![]);
    owned.marks.push(RUNNING);
    assert!(stale(&[owned], &[], &mw(), 12, NOW).is_empty());
}

#[test]
fn takeover_for_a_conflict_the_refresh_did_not_resolve_draft_or_not() {
    // The refresh takes drafts and handed-off pull requests (tehas#821), so
    // neither decides: an ask answered hours ago at this head, and the
    // conflict still there, say the refresh did not resolve it.
    let mut taken = pull(206, false, true, &[]);
    taken.others = vec![300];
    let cases = [
        (pull(201, true, true, &[]), "also=- closed=no takeover=yes"),
        (pull(202, false, true, &[QUESTION]), "takeover=yes"),
        (pull(203, false, true, &[]), "takeover=yes"),
        (pull(204, true, false, &[]), "takeover=no"),
        (pull(205, true, true, &[REFRESHING]), "takeover=no"),
        // Taken over already, or a person's pull request carries it.
        (taken, "also=300 closed=no takeover=no"),
    ];
    let asks: Vec<Ask> = (201..=206)
        .map(|n| ask(n, HEAD, AskOutcome::Asked, 12 * HOUR))
        .collect();
    for (p, want) in cases {
        let lines = stale(std::slice::from_ref(&p), &asks, &mw(), 12, NOW);
        assert_eq!(lines.len(), 1, "{}", p.number);
        assert!(lines[0].contains(want), "{}: {}", p.number, lines[0]);
    }
}

/// The ask decides: it is at this head, the factory took or declined it,
/// and it is `MW_STALE_HOURS` old.
#[test]
fn takeover_reads_industry_s_ask_at_this_head() {
    let p = pull(201, false, true, &[]);
    let old = 12 * HOUR;
    for (asks, want) in [
        (vec![ask(201, HEAD, AskOutcome::Asked, old)], true),
        (vec![ask(201, HEAD, AskOutcome::Declined, old)], true),
        (vec![], false),
        (vec![ask(201, HEAD, AskOutcome::Asked, old - 1)], false),
        (vec![ask(201, "fff0000", AskOutcome::Asked, old)], false),
        (vec![ask(202, HEAD, AskOutcome::Asked, old)], false),
        // The factory never answered: industry's part is not done.
        (vec![ask(201, HEAD, AskOutcome::Retry, old)], false),
        // Hours of failed asks, then one the factory took just now: its
        // refresh is only queued, and the clock starts at the answer.
        (vec![ask(201, HEAD, AskOutcome::Asked, 0)], false),
    ] {
        assert_eq!(p.takeover(&asks, 12, NOW), want, "{asks:?}");
    }
    // A pull request whose head was not read is never one.
    let headless = Item {
        head: String::new(),
        ..p.clone()
    };
    assert!(!headless.takeover(&[ask(201, "", AskOutcome::Asked, old)], 12, NOW));
}

#[test]
fn asks_come_from_industry_status_json() {
    let snapshot =
        json!({"api": 2, "at": NOW, "pools": [{"name": "main", "ceiling": 2, "max_wait": 0, "factories": [{
        "name": "web", "priority": "normal", "tag": "v0.29.0", "installed": null, "running": 0,
        "cycles": null, "plan": null, "why": null, "held": 0, "problem": null, "limit_at": null,
        "refreshes": {"asks": [{"pr": 201, "head_sha": HEAD, "since": NOW - 100, "at": NOW,
                                "outcome": "declined", "why": "its cap"}],
                      "hold": null}}]}]})
        .to_string();
    let asks = asks(&snapshot, "web").unwrap();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].pr, 201);
    assert_eq!(asks[0].since, NOW - 100);
    assert!(asks[0].answered());
    let failed = Ask {
        outcome: AskOutcome::Retry,
        ..asks[0].clone()
    };
    assert!(!failed.answered());
    assert!(
        millwright::asks(&snapshot, "api")
            .unwrap_err()
            .contains("\"api\"")
    );
    assert!(millwright::asks("", "web").is_err());
    assert!(millwright::asks("{}", "web").is_err());
}

#[test]
fn oldest_first() {
    let lines = stale(
        &[
            issue(2, vec![t("a", "2026-11-01T09:00:00Z")]),
            issue(1, vec![t("a", "2026-10-30T09:00:00Z")]),
        ],
        &[],
        &[],
        12,
        NOW,
    );
    assert!(lines[0].starts_with("stale issue #1 "), "{lines:?}");
}

#[test]
fn hours_are_whole_and_bounded() {
    assert_eq!(hours("12"), Ok(12));
    assert_eq!(hours("720"), Ok(720));
    for bad in ["0", "721", "012", "-1", "1.5", "", "twelve"] {
        assert!(hours(bad).is_err(), "{bad}");
    }
}

/// Work whose issue is closed landed another way, or is not wanted: the
/// line says so and offers no takeover (tehas-industry#1114). Nor does a
/// pull request whose issue's state was not read, since it does not close
/// it.
#[test]
fn a_pull_request_whose_issue_is_closed_is_no_takeover() {
    let asks = [ask(201, HEAD, AskOutcome::Asked, 12 * HOUR)];
    for (open, want) in [
        (Some(true), "closed=no takeover=yes"),
        (Some(false), "closed=yes takeover=no"),
        (None, "closed=- takeover=no"),
    ] {
        let p = Item {
            issue_open: open,
            ..pull(201, false, true, &[STOPPED])
        };
        let lines = stale(std::slice::from_ref(&p), &asks, &mw(), 12, NOW);
        assert!(lines[0].contains(want), "{open:?}: {}", lines[0]);
    }
}

// `stale::read` on tehas's fake site, as the operator. The world's
// `factory` is the factory's own account, an App's.

const FACTORY: &str = "factory[bot]";

/// acme/web three days before [`NOW`]: alice a person, the millwright an
/// App beside the factory's.
fn world() -> World {
    let w = World::new()
        .named("acme/web")
        .with_account("alice", AccountKind::Person, Standing::Write)
        .with_account(MW, AccountKind::Bot, Standing::Write);
    w.set_now(At::new(NOW - 3 * DAY));
    w
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

fn faulty(w: &World, op: Op, fault: Fault) -> Arc<dyn Site> {
    Arc::new(Faulty::new(FakeSite::new(w)).on(op, fault))
}

async fn read(site: &Arc<dyn Site>, ignore: &[&str]) -> Result<(Vec<Item>, Vec<Account>), String> {
    let ignore: Vec<String> = ignore.iter().map(|l| (*l).to_owned()).collect();
    stale_read(site, &Said::default(), FACTORY, &ignore).await
}

fn numbers(items: &[Item], kind: StaleKind) -> Vec<u64> {
    let mut n: Vec<u64> = items
        .iter()
        .filter(|i| i.kind == kind)
        .map(|i| i.number)
        .collect();
    n.sort_unstable();
    n
}

/// A factory's pull request from issue 34's cycle branch, closing it,
/// opened and pushed to by the factory two days before [`NOW`]; issue 34
/// stopped.
fn cycle_pull(w: World, merge: Mergeable) -> World {
    w.set_now(At::new(NOW - 2 * DAY));
    w.ticket(34, |t| t.title("thirty-four").mark(STOPPED))
        .change(10, "feature/issue-34-x", |c| {
            c.title("t")
                .closes(34)
                .merge_state(merge)
                .event("factory", ChangeHappened::Pushed)
        })
}

#[tokio::test(flavor = "current_thread")]
async fn read_takes_stopped_and_questioned_issues_and_not_one_in_review() {
    let w = world()
        .ticket(5, |t| t.title("parked").author("alice").mark(STOPPED))
        .ticket(6, |t| t.title("asked").mark(QUESTION))
        .ticket(8, |t| t.title("in review").mark(STOPPED))
        .ticket(9, |t| t.title("unmarked"))
        // A person's open pull request closes #8: it is in review.
        .change(20, "fix-8", |c| c.author("alice").closes(8));
    let (items, _) = read(&site(&w), &[]).await.unwrap();
    assert_eq!(numbers(&items, StaleKind::Issue), [5, 6]);
    assert!(numbers(&items, StaleKind::Pull).is_empty(), "{items:?}");
    let five = items.iter().find(|i| i.number == 5).unwrap();
    assert_eq!(five.opened.who, "alice");
    assert_eq!(five.marks, [STOPPED]);
    assert!(!five.cut);
}

#[tokio::test(flavor = "current_thread")]
async fn an_issue_in_review_is_not_stale() {
    let w = world()
        .ticket(8, |t| t.title("in review").author("alice").mark(STOPPED))
        .change(20, "fix-8", |c| c.author("alice").closes(8));
    let (items, ignore) = read(&site(&w), &[MW]).await.unwrap();
    assert!(stale(&items, &[], &ignore, 12, NOW).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn the_body_s_last_edit_counts_as_a_touch() {
    let w = world().ticket(5, |t| t.title("parked").author("alice").mark(STOPPED));
    w.set_now(At::new(NOW - DAY));
    w.edit_elsewhere(&w.key(5), "A new body.", "alice");
    let (items, _) = read(&site(&w), &[]).await.unwrap();
    let last = items[0].last(&[]).unwrap();
    assert_eq!(last.at, "2026-11-01T12:00:00Z");
    assert_eq!(last.who, "alice");
}

/// The millwright's own comment on a stopped issue, an hour ago, does
/// not make it fresh: the read tells its account, and the line says when
/// it acted.
#[tokio::test(flavor = "current_thread")]
async fn the_millwrights_own_touches_do_not_reset_staleness() {
    let w = world().ticket(5, |t| t.title("parked").author("alice").mark(STOPPED));
    w.set_now(At::new(NOW - HOUR));
    let w = w.ticket(5, |t| t.comment(MW, "Asked the owner."));
    let s = site(&w);
    let (items, ignore) = read(&s, &[&format!("{MW}[bot]"), "nobody"]).await.unwrap();
    assert_eq!(ignore.len(), 1, "a login of no account ignores nothing");
    assert_eq!(ignore[0].login.as_str(), MW);
    assert_eq!(
        stale(&items, &[], &ignore, 12, NOW),
        [
            "stale issue #5 last=2026-10-30T12:00:00Z by=alice for=3d0h mw=2026-11-02T11:00:00Z parked"
        ]
    );
    // Not ignored, the same comment is a touch an hour old.
    let (items, ignore) = read(&s, &[]).await.unwrap();
    assert!(ignore.is_empty());
    assert!(stale(&items, &[], &ignore, 12, NOW).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn read_takes_only_the_factorys_cycle_pull_requests() {
    let w = cycle_pull(world(), Mergeable::No(NotMergeable::Conflict))
        .ticket(35, |t| t.mark(STOPPED))
        // A person's, from a cycle's branch, and the factory's from
        // another branch.
        .change(11, "feature/issue-35-y", |c| c.author("alice").closes(35))
        .change(12, "my-branch", |c| c.closes(35));
    let head = w.head("feature/issue-34-x").unwrap();
    let (items, ignore) = read(&site(&w), &[MW]).await.unwrap();
    assert_eq!(numbers(&items, StaleKind::Pull), [10]);
    let p = items.iter().find(|i| i.kind == StaleKind::Pull).unwrap();
    assert_eq!(p.issue, Some(34));
    assert_eq!(p.head, head.as_str());
    assert!(p.conflicting && !p.mergeable_unknown);
    assert_eq!(p.issue_open, Some(true));
    assert!(p.others.is_empty());
    assert!(
        p.marks.contains(&STOPPED),
        "its issue's marks: {:?}",
        p.marks
    );
    assert_eq!(p.last(&ignore).unwrap().at, "2026-10-31T12:00:00Z");
    let asks = [ask(10, head.as_str(), AskOutcome::Asked, 12 * HOUR)];
    assert!(p.takeover(&asks, 12, NOW));
    let lines = stale(&items, &asks, &ignore, 12, NOW);
    assert!(
        lines.contains(
            &"stale pull #10 issue=34 last=2026-10-31T12:00:00Z by=factory for=2d0h mw=- draft=no conflict=yes also=- closed=no takeover=yes t"
                .to_owned()
        ),
        "{lines:?}"
    );
}

/// The skill's verbs write as the operator's login: `titles` an hour ago,
/// its mark and its title, is the millwright's touch when that login is
/// ignored, and the factory's push two days ago stays the last activity.
#[tokio::test(flavor = "current_thread")]
async fn the_millwrights_touch_on_a_pull_request_is_not_activity() {
    let w = world();
    w.set_now(At::new(NOW - 2 * DAY));
    let w = w
        .ticket(34, |t| t.mark(STOPPED))
        .change(10, "feature/issue-34-x", |c| {
            c.title("WIP: t")
                .closes(34)
                .event("factory", ChangeHappened::Pushed)
        });
    w.set_now(At::new(NOW - HOUR));
    let s = site(&w);
    let said = Said::default();
    let f = millwright::factorys(&s, &said, FACTORY).await.unwrap();
    let wrote = millwright::keep(&s, &said, &f).await;
    assert_eq!(wrote.len(), 2, "{wrote:?}");
    let (items, ignore) = read(&s, &["operator"]).await.unwrap();
    assert_eq!(
        stale(&items, &[], &ignore, 12, NOW),
        [
            "stale pull #10 issue=34 last=2026-10-31T12:00:00Z by=factory for=2d0h mw=2026-11-02T11:00:00Z draft=no conflict=no also=- closed=no takeover=no t"
        ]
    );
    // Not ignored, the operator's writes are an hour old.
    let (items, ignore) = read(&s, &[]).await.unwrap();
    assert!(stale(&items, &[], &ignore, 12, NOW).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn conflict_is_unknown_while_the_host_has_not_worked_it_out() {
    let w = cycle_pull(world(), Mergeable::Unknown);
    let (items, ignore) = read(&site(&w), &[]).await.unwrap();
    let p = items.iter().find(|i| i.kind == StaleKind::Pull).unwrap();
    assert!(p.mergeable_unknown && !p.conflicting);
    let asks = [ask(10, &p.head, AskOutcome::Declined, 12 * HOUR)];
    assert!(!p.takeover(&asks, 12, NOW));
    let lines = stale(&items, &asks, &ignore, 12, NOW);
    let line = lines.iter().find(|l| l.contains("pull #10")).unwrap();
    assert!(line.contains(" conflict=unknown "), "{line}");
    assert!(line.contains(" takeover=no "), "{line}");
}

#[tokio::test(flavor = "current_thread")]
async fn also_names_the_other_open_pull_requests_of_the_issue() {
    let w = cycle_pull(world(), Mergeable::No(NotMergeable::Conflict)).change(
        41,
        "takeover/issue-34",
        |c| c.author("alice").closes(34),
    );
    let (items, ignore) = read(&site(&w), &[]).await.unwrap();
    let p = items.iter().find(|i| i.kind == StaleKind::Pull).unwrap();
    assert_eq!(p.others, [41]);
    let asks = [ask(10, &p.head, AskOutcome::Asked, 12 * HOUR)];
    let lines = stale(&items, &asks, &ignore, 12, NOW);
    let line = lines.iter().find(|l| l.contains("pull #10")).unwrap();
    assert!(line.contains(" also=41 closed=no takeover=no "), "{line}");
}

#[tokio::test(flavor = "current_thread")]
async fn closed_says_whether_the_closing_issue_is_closed() {
    let w = cycle_pull(world(), Mergeable::No(NotMergeable::Conflict))
        .ticket(34, |t| t.closed(CloseReason::Done));
    let (items, ignore) = read(&site(&w), &[]).await.unwrap();
    let p = items.iter().find(|i| i.kind == StaleKind::Pull).unwrap();
    assert_eq!(p.issue_open, Some(false));
    let asks = [ask(10, &p.head, AskOutcome::Asked, 12 * HOUR)];
    let lines = stale(&items, &asks, &ignore, 12, NOW);
    let line = lines.iter().find(|l| l.contains("pull #10")).unwrap();
    assert!(line.contains(" closed=yes takeover=no "), "{line}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_factory_login_of_no_account_of_its_kind_fails_the_read() {
    let w = cycle_pull(world(), Mergeable::Yes);
    let s = site(&w);
    for login in ["nobody", "factory", "alice[bot]"] {
        let got = stale_read(&s, &Said::default(), login, &[]).await;
        assert!(got.is_err(), "{login}: {got:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_list_past_its_bound_fails_the_read() {
    let mut w = world();
    for n in 1..=u64::from(LIST_MAX) + 1 {
        w = w.change(100 + n, &format!("feature/issue-{n}"), |c| c);
    }
    assert!(read(&site(&w), &[]).await.is_err());
}

/// A read the budget or the clock stopped fails closed: no half a list,
/// which would hide what is stale.
#[tokio::test(flavor = "current_thread")]
async fn a_read_that_fails_fails_closed() {
    let w = cycle_pull(world(), Mergeable::Yes).ticket(5, |t| t.mark(STOPPED));
    let spent = Fault::Spent {
        pool: Pool::Priced,
        until: At::new(NOW + HOUR),
    };
    for (op, fault) in [
        (Op::Board(BoardOp::OpenWork), spent),
        (Op::Board(BoardOp::OpenChanges), Fault::Timeout),
        (Op::Identity(IdentityOp::AccountByLogin), Fault::Timeout),
    ] {
        let got = read(&faulty(&w, op, fault), &[MW]).await;
        assert!(got.is_err(), "{op:?}: {got:?}");
    }
}

/// A busy project: the board cuts the one call for the open changes,
/// and the read asks again for less and walks the changes one by one,
/// reading each change's events and its issue by themselves, so the
/// stale line still says all it said when the list read whole. A second
/// cut stops the read with the counting line (tehas-industry#3097).
#[tokio::test(flavor = "current_thread")]
async fn a_cut_open_changes_read_goes_on_in_smaller_asks() {
    let w = cycle_pull(world(), Mergeable::No(NotMergeable::Conflict));
    let head = w.head("feature/issue-34-x").unwrap();
    let s: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&w))
            .on(Op::Board(BoardOp::OpenChanges), Fault::Cut)
            .times(1),
    );
    let (items, ignore) = read(&s, &[MW]).await.unwrap();
    assert_eq!(numbers(&items, StaleKind::Pull), [10]);
    let asks = [ask(10, head.as_str(), AskOutcome::Asked, 12 * HOUR)];
    let lines = stale(&items, &asks, &ignore, 12, NOW);
    assert!(
        lines.contains(
            &"stale pull #10 issue=34 last=2026-10-31T12:00:00Z by=factory for=2d0h mw=- draft=no conflict=yes also=- closed=no takeover=yes t".to_owned()
        ),
        "{lines:?}"
    );
    let w = cycle_pull(world(), Mergeable::Yes);
    let s: Arc<dyn Site> =
        Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::Board(BoardOp::OpenChanges), Fault::Cut));
    let e = read(&s, &[MW]).await.unwrap_err();
    assert!(e.contains("none read") && e.contains("said stale"), "{e}");
}
