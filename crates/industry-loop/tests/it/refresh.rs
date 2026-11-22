//! Which pull requests industry asks a factory to refresh, and what the
//! answers make of the records.

use std::collections::BTreeSet;

use factory_api::RefreshAsk;
use industry_loop::control::refresh::{
    Answer, Ask, Busy, By, Closing, Held, Line, Mergeable, Outcome, Pull, RECHECK, RETRIES,
    RETRY_AFTER, Record, Records, decide, hold, settle,
};

const HEAD: &str = "abc1234def5678";

/// The time of each decision, unless a test says otherwise. A [`record`] is
/// from 100.
const NOW: i64 = 200;

fn labels(l: &[&str]) -> BTreeSet<String> {
    l.iter().map(|n| (*n).to_owned()).collect()
}

/// The bot's conflicting pull request `n`, closing issue `n`.
fn pull(n: u64) -> Pull {
    Pull {
        number: n,
        head_sha: HEAD.to_owned(),
        by_bot: true,
        cross_repo: false,
        draft: false,
        mergeable: Mergeable::Conflicting,
        labels: labels(&["tehas:awaiting-merge"]),
        closes: vec![Closing {
            number: n,
            labels: labels(&["tehas:awaiting-merge"]),
            paths: Vec::new(),
        }],
        files: Vec::new(),
        all_files: true,
    }
}

fn asked_at(pulls: &[Pull], records: &Records, now: i64) -> Vec<u64> {
    decide(pulls, records, &Line::default(), now)
        .asks
        .iter()
        .map(|a| a.pr)
        .collect()
}

fn asked(pulls: &[Pull], records: &Records) -> Vec<u64> {
    asked_at(pulls, records, NOW)
}

/// A record of [`pull`] `n` at `head`, from 100.
fn record(n: u64, head: &str, outcome: Outcome) -> Record {
    Record {
        head_sha: head.to_owned(),
        seen: pull(n).seen(),
        at: 100,
        since: Some(100),
        outcome,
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
                    paths: Vec::new(),
                });
            }),
            false,
        ),
        (
            "a finish/issue-1 draft after a stop: tehas checks it",
            other(pull(1), |p| {
                p.draft = true;
                p.closes[0].labels = labels(&["needs-human-attention"]);
            }),
            true,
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
            "its issue is planned: tehas would drop it",
            other(pull(1), |p| {
                p.closes[0].labels.insert("tehas:plan".to_owned());
            }),
            false,
        ),
        (
            "a draft: tehas checks it",
            other(pull(1), |p| p.draft = true),
            true,
        ),
        (
            "its issue awaits no merge",
            other(pull(1), |p| p.closes[0].labels.clear()),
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
    takeover.by_bot = false;
    takeover.closes[0].number = 1;
    assert!(asked(&[pull(1), takeover], &Records::new()).is_empty());
    assert_eq!(asked(&[pull(1), pull(2)], &Records::new()), [1, 2]);
}

#[test]
fn each_head_is_asked_for_once_within_recheck() {
    let d = decide(&[pull(1)], &Records::new(), &Line::default(), NOW);
    assert_eq!(
        d.asks,
        [Ask {
            pr: 1,
            head_sha: HEAD.to_owned(),
            seen: pull(1).seen(),
        }]
    );
    let (records, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Written), 100);
    assert!(warnings.is_empty());
    assert_eq!(records[&1], record(1, HEAD, Outcome::Asked));
    assert!(asked(&[pull(1)], &records).is_empty());
    assert!(asked_at(&[pull(1)], &records, 100 + RECHECK - 1).is_empty());

    // Still conflicting once RECHECK has passed: asked again, as the
    // factory's own scan looked again.
    assert_eq!(asked_at(&[pull(1)], &records, 100 + RECHECK), [1]);

    // A new head clears the old record and asks again.
    let moved = Pull {
        head_sha: "fff0000".to_owned(),
        ..pull(1)
    };
    let d = decide(
        std::slice::from_ref(&moved),
        &records,
        &Line::default(),
        NOW,
    );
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
fn a_decline_is_kept_with_its_reason_until_recheck() {
    let d = decide(&[pull(1)], &Records::new(), &Line::default(), NOW);
    let (records, warnings) = settle(
        &d.records,
        &answers(
            &d.asks,
            RefreshAsk::Declined("it does not conflict".to_owned()),
        ),
        100,
    );
    assert!(warnings.is_empty());
    assert_eq!(
        records[&1].outcome,
        Outcome::Declined {
            why: "it does not conflict".to_owned()
        }
    );
    assert!(asked(&[pull(1)], &records).is_empty());
    // GitHub had not caught up: asked again once RECHECK has passed.
    assert_eq!(asked_at(&[pull(1)], &records, 100 + RECHECK), [1]);
}

/// The factory declined because a cycle had started on the issue after the
/// read. The next read sees it run; once it parks with no push, the head is
/// the same but the labels changed, and the pull request is asked for again.
#[test]
fn a_decline_for_a_reason_that_clears_is_asked_again_at_the_same_head() {
    let d = decide(&[pull(1)], &Records::new(), &Line::default(), NOW);
    let (records, _) = settle(
        &d.records,
        &answers(
            &d.asks,
            RefreshAsk::Declined("#1 carries tehas:running".to_owned()),
        ),
        NOW,
    );

    let mut running = pull(1);
    running.closes[0].labels.insert("tehas:running".to_owned());
    let d = decide(
        std::slice::from_ref(&running),
        &records,
        &Line::default(),
        NOW + 120,
    );
    assert!(d.asks.is_empty());
    assert_eq!(d.records[&1].seen, running.seen());

    assert_eq!(asked_at(&[pull(1)], &d.records, NOW + 240), [1]);

    // A label changed with no read in between that saw it: the record of
    // other labels does not hold either.
    let mut handed = pull(1);
    handed.closes[0].labels = labels(&["needs-human-attention"]);
    assert_eq!(asked_at(&[handed], &records, NOW + 1), [1]);
}

#[test]
fn a_failed_ask_is_made_again_and_after_three_hourly() {
    let mut records = Records::new();
    for turn in 1..=RETRIES {
        let d = decide(&[pull(1)], &records, &Line::default(), 100);
        assert_eq!(d.asks.len(), 1, "turn {turn}");
        let (next, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Retry), 100);
        records = next;
        assert_eq!(
            records[&1].outcome,
            Outcome::Retry {
                times: turn,
                why: "said".to_owned()
            }
        );
        if turn < RETRIES {
            assert!(warnings.is_empty(), "turn {turn}");
        } else {
            assert_eq!(warnings.len(), 1);
            assert!(warnings[0].contains("#1 at abc1234"), "{}", warnings[0]);
            assert!(warnings[0].contains("every 60 min"), "{}", warnings[0]);
        }
    }
    // Never given up: asked again once RETRY_AFTER has passed.
    assert!(asked_at(&[pull(1)], &records, 100 + RETRY_AFTER - 1).is_empty());
    let later = 100 + RETRY_AFTER;
    let d = decide(&[pull(1)], &records, &Line::default(), later);
    assert_eq!(d.asks.len(), 1);
    // A fourth failure does not warn again.
    let (records, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Retry), later);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(matches!(
        records[&1].outcome,
        Outcome::Retry { times: 4, .. }
    ));
    assert!(asked_at(&[pull(1)], &records, later + 120).is_empty());

    // An answer in between starts the count again.
    let mut records = Records::from([(
        1,
        record(
            1,
            HEAD,
            Outcome::Retry {
                times: 2,
                why: "x".to_owned(),
            },
        ),
    )]);
    let d = decide(&[pull(1)], &records, &Line::default(), NOW);
    records = settle(&d.records, &answers(&d.asks, RefreshAsk::Written), NOW).0;
    assert_eq!(records[&1].outcome, Outcome::Asked);
}

#[test]
fn a_clock_set_back_does_not_stop_the_asks() {
    let records = Records::from([(1, record(1, HEAD, Outcome::Asked))]);
    assert_eq!(asked_at(&[pull(1)], &records, 50), [1]);
}

#[test]
fn a_broken_command_warns_and_records_nothing() {
    let d = decide(&[pull(1)], &Records::new(), &Line::default(), NOW);
    let (records, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Broken(78)), NOW);
    assert!(records.is_empty());
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("exits 78"), "{}", warnings[0]);
    // Asked again on a later turn, not in a loop within this one.
    assert_eq!(asked(&[pull(1)], &records), [1]);
}

#[test]
fn records_of_closed_pull_requests_are_dropped() {
    let records = Records::from([
        (1, record(1, HEAD, Outcome::Asked)),
        (7, record(7, HEAD, Outcome::Asked)),
    ]);
    let d = decide(&[pull(1)], &records, &Line::default(), NOW);
    assert_eq!(d.records.keys().copied().collect::<Vec<_>>(), [1]);
}

/// The takeover reads how long industry has asked at one head: `since`
/// holds across the asks at that head, whatever the labels did, and a new
/// head starts it again.
#[test]
fn since_is_the_first_ask_at_the_head() {
    let d = decide(&[pull(1)], &Records::new(), &Line::default(), NOW);
    let (records, _) = settle(&d.records, &answers(&d.asks, RefreshAsk::Written), NOW);
    assert_eq!(records[&1].since(), NOW);

    let later = NOW + RECHECK;
    let d = decide(&[pull(1)], &records, &Line::default(), later);
    let (records, _) = settle(
        &d.records,
        &answers(&d.asks, RefreshAsk::Declined("its cap".to_owned())),
        later,
    );
    assert_eq!(records[&1].at, later);
    assert_eq!(records[&1].since(), NOW);

    let mut handed = pull(1);
    handed.closes[0].labels = labels(&["needs-human-attention"]);
    let d = decide(
        std::slice::from_ref(&handed),
        &records,
        &Line::default(),
        later + 1,
    );
    let (records, _) = settle(
        &d.records,
        &answers(&d.asks, RefreshAsk::Written),
        later + 1,
    );
    assert_eq!(records[&1].since(), NOW);

    let moved = Pull {
        head_sha: "fff0000".to_owned(),
        ..handed
    };
    let d = decide(
        std::slice::from_ref(&moved),
        &records,
        &Line::default(),
        later + 2,
    );
    let (records, _) = settle(
        &d.records,
        &answers(&d.asks, RefreshAsk::Written),
        later + 2,
    );
    assert_eq!(records[&1].since(), later + 2);

    // A record saved before `since` was kept reads as its last ask.
    let old: Record =
        serde_json::from_str(r#"{"head_sha":"abc","at":5,"outcome":"asked"}"#).unwrap();
    assert_eq!(old.since(), 5);
}

/// A failed ask never reached the factory, so it does not start the clock
/// the takeover reads: the first answer after failures does.
#[test]
fn since_starts_at_the_first_answer_after_failures() {
    let d = decide(&[pull(1)], &Records::new(), &Line::default(), NOW);
    let (records, _) = settle(&d.records, &answers(&d.asks, RefreshAsk::Retry), NOW);
    assert_eq!(records[&1].since(), NOW);

    let later = NOW + 13 * 3600;
    let d = decide(&[pull(1)], &records, &Line::default(), later);
    let (records, _) = settle(&d.records, &answers(&d.asks, RefreshAsk::Written), later);
    assert_eq!(records[&1].outcome, Outcome::Asked);
    assert_eq!(records[&1].since(), later);
}

/// Failed asks count in a row only while what was read stays the same: a
/// label change at the same head starts the count again, and the warning
/// waits for RETRIES failures at the new labels.
#[test]
fn a_label_change_starts_the_failed_count_again() {
    let mut records = Records::new();
    for _ in 1..RETRIES {
        let d = decide(&[pull(1)], &records, &Line::default(), NOW);
        let (next, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Retry), NOW);
        assert!(warnings.is_empty());
        records = next;
    }
    let since = records[&1].since();

    let mut handed = pull(1);
    handed.closes[0].labels = labels(&["needs-human-attention"]);
    let d = decide(
        std::slice::from_ref(&handed),
        &records,
        &Line::default(),
        NOW + 1,
    );
    assert_eq!(d.asks.len(), 1);
    let (records, warnings) = settle(&d.records, &answers(&d.asks, RefreshAsk::Retry), NOW + 1);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(
        records[&1].outcome,
        Outcome::Retry {
            times: 1,
            why: "said".to_owned()
        }
    );
    assert_eq!(records[&1].since(), since);
}

#[test]
fn a_record_survives_a_restart() {
    let records = Records::from([
        (1, record(1, HEAD, Outcome::Asked)),
        (
            2,
            record(
                2,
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

/// [`pull`] `n`, changing `files`.
fn changing(n: u64, files: &[&str]) -> Pull {
    Pull {
        files: files.iter().map(|f| (*f).to_owned()).collect(),
        ..pull(n)
    }
}

fn busy(issue: u64, ordered: bool, paths: &[&str]) -> Busy {
    Busy {
        issue,
        ordered,
        paths: Some(paths.iter().map(|p| (*p).to_owned()).collect()),
    }
}

fn line(busy: Vec<Busy>) -> Line {
    Line {
        busy,
        ordered: true,
    }
}

/// #824: no refresh is asked for a pull request whose paths meet those of
/// an issue that runs, or one the start order lets start, and it is said
/// why.
#[test]
fn a_refresh_is_held_while_an_issue_it_meets_runs_or_may_start() {
    let p = changing(1, &["src/q.rs", "README.md"]);
    for ordered in [false, true] {
        let l = line(vec![busy(7, ordered, &["src/"])]);
        let d = decide(std::slice::from_ref(&p), &Records::new(), &l, NOW);
        assert!(d.asks.is_empty(), "{ordered}");
        let held = Held {
            pr: 1,
            by: By::Meets {
                issue: 7,
                ordered,
                shared: vec!["src/q.rs".to_owned()],
            },
        };
        assert_eq!(d.held, std::slice::from_ref(&held));
        let why = if ordered {
            "the start order lets it start"
        } else {
            "it runs"
        };
        assert_eq!(
            held.says(),
            format!("refresh of #1 held: it changes src/q.rs too, and #7: {why}")
        );
    }
}

/// The paths of the issue a pull request closes count as its own, and the
/// files of a busy issue's own pull request count as that issue's.
#[test]
fn bodies_and_the_other_pull_requests_files_count() {
    let mut p = pull(1);
    p.closes[0].paths = vec!["lib/".to_owned()];
    let l = line(vec![busy(7, false, &["lib/a.sh"])]);
    assert!(matches!(
        hold(&p, &[], &l),
        Some(By::Meets { issue: 7, .. })
    ));

    let theirs = Pull {
        closes: vec![Closing {
            number: 8,
            labels: BTreeSet::new(),
            paths: Vec::new(),
        }],
        ..changing(2, &["web/x.js"])
    };
    let p = changing(1, &["web/"]);
    let l = line(vec![busy(8, false, &[])]);
    let pulls = [p.clone(), theirs];
    assert!(matches!(
        hold(&p, &pulls, &l),
        Some(By::Meets { issue: 8, .. })
    ));
}

#[test]
fn a_refresh_that_meets_nothing_is_asked_for() {
    let p = changing(1, &["src/q.rs"]);
    // Another path, an issue that names none, and the pull request's own
    // issue: none of them hold it.
    let l = line(vec![
        busy(7, false, &["docs/"]),
        busy(8, true, &[]),
        busy(1, false, &["src/q.rs"]),
    ]);
    let d = decide(std::slice::from_ref(&p), &Records::new(), &l, NOW);
    assert_eq!(d.asks.iter().map(|a| a.pr).collect::<Vec<_>>(), [1]);
    assert!(d.held.is_empty());
}

/// What is not known is held: a body not read, files past one read, or no
/// start order, while any ready issue may start. A pull request with no
/// paths at all is never held.
#[test]
fn what_is_not_read_holds_and_no_paths_never_does() {
    let p = changing(1, &["src/q.rs"]);
    let unread = Line {
        busy: vec![Busy {
            issue: 7,
            ordered: true,
            paths: None,
        }],
        ordered: true,
    };
    assert_eq!(
        hold(&p, &[], &unread),
        Some(By::Unread {
            issue: 7,
            ordered: true
        })
    );
    let many = Pull {
        all_files: false,
        ..changing(1, &[])
    };
    assert!(matches!(
        hold(&many, &[], &line(vec![busy(7, false, &["a"])])),
        Some(By::Unread { issue: 7, .. })
    ));
    assert_eq!(hold(&p, &[], &Line::default()), Some(By::NoOrder));
    assert_eq!(hold(&pull(1), &[], &Line::default()), None);
    assert_eq!(hold(&pull(1), &[], &unread), None);
}

/// A held pull request keeps its record, and is asked for once the issue
/// it meets no longer runs.
#[test]
fn a_held_refresh_is_asked_once_the_issue_is_done() {
    let p = changing(1, &["src/q.rs"]);
    let records = Records::from([(1, record(1, HEAD, Outcome::Asked))]);
    let held = line(vec![busy(7, false, &["src/q.rs"])]);
    let d = decide(std::slice::from_ref(&p), &records, &held, NOW + RECHECK);
    assert!(d.asks.is_empty());
    assert!(d.records.contains_key(&1));
    let d = decide(
        std::slice::from_ref(&p),
        &d.records,
        &line(vec![]),
        NOW + RECHECK,
    );
    assert_eq!(d.asks.iter().map(|a| a.pr).collect::<Vec<_>>(), [1]);
}
