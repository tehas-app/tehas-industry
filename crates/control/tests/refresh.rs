//! Which pull requests industry asks a factory to refresh, and what the
//! answers make of the records.

use std::collections::BTreeSet;

use control::refresh::{
    Answer, Ask, Closing, Mergeable, Outcome, Pull, RETRIES, Record, Records, by_industry, decide,
    settle,
};
use factory_api::RefreshAsk;

const HEAD: &str = "abc1234def5678";

fn features(list: &[&str]) -> Vec<String> {
    list.iter().map(|f| (*f).to_owned()).collect()
}

fn v029() -> Vec<String> {
    features(&["status", "limit", "refresh-pr", "refresh-pr-starts"])
}

fn labels(l: &[&str]) -> BTreeSet<String> {
    l.iter().map(|n| (*n).to_owned()).collect()
}

/// The bot's conflicting pull request `n` from `feature/issue-<n>-x`,
/// closing issue `n`.
fn pull(n: u64) -> Pull {
    Pull {
        number: n,
        head_ref: format!("feature/issue-{n}-x"),
        head_sha: HEAD.to_owned(),
        by_bot: true,
        cross_repo: false,
        mergeable: Mergeable::Conflicting,
        labels: labels(&["tehas:awaiting-merge"]),
        closes: vec![Closing {
            number: n,
            labels: labels(&["tehas:awaiting-merge"]),
        }],
    }
}

fn asked(pulls: &[Pull], records: &Records) -> Vec<u64> {
    decide(pulls, &v029(), records)
        .asks
        .iter()
        .map(|a| a.pr)
        .collect()
}

fn record(head: &str, outcome: Outcome) -> Record {
    Record {
        head_sha: head.to_owned(),
        at: 100,
        outcome,
    }
}

#[test]
fn only_a_factory_with_both_features_is_asked() {
    assert!(by_industry(&v029()));
    for list in [
        features(&["status", "limit", "refresh-conflicts"]),
        features(&["refresh-pr"]),
        features(&["refresh-pr-starts"]),
    ] {
        assert!(!by_industry(&list), "{list:?}");
        assert!(decide(&[pull(1)], &list, &Records::new()).asks.is_empty());
    }
}

#[test]
fn only_a_conflicting_pull_request_is_asked_for() {
    for (mergeable, asks) in [
        (Mergeable::Conflicting, true),
        (Mergeable::Mergeable, false),
        (Mergeable::Unknown, false),
    ] {
        let p = Pull {
            mergeable,
            ..pull(1)
        };
        assert_eq!(
            !asked(&[p], &Records::new()).is_empty(),
            asks,
            "{mergeable:?}"
        );
    }
    assert_eq!(
        Mergeable::from_github("CONFLICTING"),
        Mergeable::Conflicting
    );
    assert_eq!(Mergeable::from_github("MERGEABLE"), Mergeable::Mergeable);
    assert_eq!(Mergeable::from_github("UNKNOWN"), Mergeable::Unknown);
    assert_eq!(Mergeable::from_github(""), Mergeable::Unknown);
}

/// Each case is the bot's conflicting pull request with one thing changed.
#[test]
fn only_the_bot_s_own_pull_request_of_one_issue_is_asked_for() {
    let other = |mut p: Pull, f: fn(&mut Pull)| {
        f(&mut p);
        p
    };
    let cases: Vec<(&str, Pull, bool)> = vec![
        ("the bot's own", pull(1), true),
        ("a person's", other(pull(1), |p| p.by_bot = false), false),
        (
            "from a fork",
            other(pull(1), |p| p.cross_repo = true),
            false,
        ),
        ("no head", other(pull(1), |p| p.head_sha.clear()), false),
        (
            "closes nothing",
            other(pull(1), |p| p.closes.clear()),
            false,
        ),
        (
            "closes two",
            other(pull(1), |p| {
                p.closes.push(Closing {
                    number: 2,
                    labels: BTreeSet::new(),
                });
            }),
            false,
        ),
        (
            "branch names another issue",
            other(pull(1), |p| p.head_ref = "feature/issue-9-x".to_owned()),
            false,
        ),
        (
            "not a cycle's branch",
            other(pull(1), |p| p.head_ref = "fix/x".to_owned()),
            false,
        ),
        (
            "a refresh works on it",
            other(pull(1), |p| {
                p.labels.insert("tehas:refreshing".to_owned());
            }),
            false,
        ),
        (
            "its issue runs",
            other(pull(1), |p| {
                p.closes[0].labels.insert("tehas:running".to_owned());
            }),
            false,
        ),
        (
            "its issue is escalated",
            other(pull(1), |p| {
                p.closes[0]
                    .labels
                    .insert("tehas:millwright-escalated".to_owned());
            }),
            false,
        ),
        (
            "its issue is planned",
            other(pull(1), |p| {
                p.closes[0].labels.insert("tehas:plan".to_owned());
            }),
            false,
        ),
        (
            "handed off: tehas checks the rest",
            other(pull(1), |p| {
                p.closes[0].labels = labels(&["needs-human-attention", "tehas:question"]);
            }),
            true,
        ),
    ];
    for (case, p, asks) in cases {
        assert_eq!(!asked(&[p], &Records::new()).is_empty(), asks, "{case}");
    }
}

#[test]
fn a_second_open_pull_request_for_the_issue_holds_both() {
    let mut takeover = pull(2);
    takeover.head_ref = "unblock/pr-1".to_owned();
    takeover.by_bot = false;
    takeover.closes[0].number = 1;
    assert!(asked(&[pull(1), takeover], &Records::new()).is_empty());
    assert_eq!(asked(&[pull(1), pull(2)], &Records::new()), [1, 2]);
}

#[test]
fn each_head_is_asked_for_once() {
    let d = decide(&[pull(1)], &v029(), &Records::new());
    assert_eq!(
        d.asks,
        [Ask {
            pr: 1,
            head_sha: HEAD.to_owned()
        }]
    );
    let (records, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Written), 200);
    assert!(warnings.is_empty());
    assert_eq!(
        records[&1],
        Record {
            at: 200,
            ..record(HEAD, Outcome::Asked)
        }
    );
    assert!(asked(&[pull(1)], &records).is_empty());

    // A new head clears the old record and asks again.
    let moved = Pull {
        head_sha: "fff0000".to_owned(),
        ..pull(1)
    };
    let d = decide(std::slice::from_ref(&moved), &v029(), &records);
    assert!(d.records.is_empty());
    assert_eq!(d.asks[0].head_sha, "fff0000");
}

fn answers(asks: &[Ask], result: RefreshAsk) -> Vec<Answer> {
    asks.iter()
        .map(|a| Answer {
            ask: a.clone(),
            result: result.clone(),
            said: "said".to_owned(),
        })
        .collect()
}

#[test]
fn a_decline_is_kept_with_its_reason_and_not_asked_again() {
    let d = decide(&[pull(1)], &v029(), &Records::new());
    let (records, warnings) = settle(
        &d.records,
        &answers(
            &d.asks,
            RefreshAsk::Declined("it does not conflict".to_owned()),
        ),
        200,
    );
    assert!(warnings.is_empty());
    assert_eq!(
        records[&1].outcome,
        Outcome::Declined {
            why: "it does not conflict".to_owned()
        }
    );
    assert!(asked(&[pull(1)], &records).is_empty());
}

#[test]
fn a_failed_ask_is_made_again_until_it_fails_three_times() {
    let mut records = Records::new();
    for turn in 1..=RETRIES {
        let d = decide(&[pull(1)], &v029(), &records);
        assert_eq!(d.asks.len(), 1, "turn {turn}");
        let (next, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Retry), 100);
        records = next;
        if turn < RETRIES {
            assert!(warnings.is_empty(), "turn {turn}");
            assert_eq!(
                records[&1].outcome,
                Outcome::Retry {
                    times: turn,
                    why: "said".to_owned()
                }
            );
        } else {
            assert_eq!(warnings.len(), 1);
            assert!(warnings[0].contains("#1 at abc1234"), "{}", warnings[0]);
            assert!(matches!(records[&1].outcome, Outcome::GaveUp { .. }));
        }
    }
    assert!(asked(&[pull(1)], &records).is_empty());

    // An answer in between starts the count again.
    let mut records = Records::from([(
        1,
        record(
            HEAD,
            Outcome::Retry {
                times: 2,
                why: "x".to_owned(),
            },
        ),
    )]);
    let d = decide(&[pull(1)], &v029(), &records);
    records = settle(&d.records, &answers(&d.asks, RefreshAsk::Written), 100).0;
    assert_eq!(records[&1].outcome, Outcome::Asked);
}

#[test]
fn a_broken_command_warns_and_records_nothing() {
    let d = decide(&[pull(1)], &v029(), &Records::new());
    let (records, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Broken(78)), 100);
    assert!(records.is_empty());
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("exits 78"), "{}", warnings[0]);
    // Asked again on a later turn, not in a loop within this one.
    assert_eq!(asked(&[pull(1)], &records), [1]);
}

#[test]
fn records_of_closed_pull_requests_are_dropped() {
    let records = Records::from([
        (1, record(HEAD, Outcome::Asked)),
        (7, record(HEAD, Outcome::Asked)),
    ]);
    let d = decide(&[pull(1)], &v029(), &records);
    assert_eq!(d.records.keys().copied().collect::<Vec<_>>(), [1]);
    // Kept too where industry does not ask, so a factory that loses the
    // feature for a turn keeps what it was asked.
    let d = decide(&[pull(1)], &features(&["status"]), &records);
    assert_eq!(d.records.keys().copied().collect::<Vec<_>>(), [1]);
}

#[test]
fn a_record_survives_a_restart() {
    let records = Records::from([
        (1, record(HEAD, Outcome::Asked)),
        (
            2,
            record(
                HEAD,
                Outcome::Declined {
                    why: "its issue is closed".to_owned(),
                },
            ),
        ),
    ]);
    let text = serde_json::to_string(&records).unwrap();
    assert!(text.contains(r#""outcome":"declined""#), "{text}");
    let back: Records = serde_json::from_str(&text).unwrap();
    assert_eq!(back, records);
}
