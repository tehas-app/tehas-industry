//! The store as `industry-mcp failing-scores` reads it. `mcp` cannot depend
//! on this crate (this crate depends on it), so it reads the store with its
//! own SQL: these tests write scores with the engineer's own store and read
//! them back with `mcp::scores`, so a change to the schema shows here.

use std::path::Path;

use engineer::decide::Pull;
use engineer::store::{NewScore, SCHEMA_VERSION, Store};
use engineer::tally::{Outcome, State};
use serde_json::json;
use testing::TestDir;

#[test]
fn the_reader_knows_where_the_store_is_and_its_schema() {
    assert_eq!(
        Path::new(mcp::scores::ENGINEER_STORE),
        Path::new(engineer::STATE).join(engineer::STORE)
    );
    assert_eq!(mcp::scores::SCHEMA_VERSION, SCHEMA_VERSION);
}

fn outcome(label: &str, passed: bool, state: State) -> Outcome {
    Outcome::Scored {
        label: label.to_owned(),
        score: if passed { 1.0 } else { 0.2 },
        passed,
        state,
        reason: format!("Verbosity: {label}."),
        evidence: Vec::new(),
    }
}

#[test]
fn what_the_engineer_writes_reads_back_as_failing_groups() {
    let dir = TestDir::new("engineer-programme");
    let path = dir.join(engineer::STORE);
    let mut s = Store::open(&path).unwrap();
    let kept: Vec<(Pull, u64)> = (1..=5)
        .map(|n| {
            (
                Pull {
                    number: n,
                    url: format!("https://github.com/acme/web/pull/{n}"),
                    head: format!("tehas/issue-{}", n + 100),
                    author: "tehas-bot[bot]".to_owned(),
                    merged_at: 1_793_577_600 + n as i64,
                },
                n + 100,
            )
        })
        .collect();
    s.record_read("tehas", &kept, 1_793_577_700, 1_793_577_700)
        .unwrap();
    let context = json!({});
    for n in 1..=5u64 {
        s.queue("tehas", n, &format!("s-{n}")).unwrap();
        let o = match n {
            4 => outcome("verbose", false, State::Disputed),
            5 => outcome("proportionate", true, State::Checked),
            _ => outcome("verbose", false, State::Checked),
        };
        let score = NewScore {
            rubric: "Verbosity",
            rubric_commit: "abc",
            outcome: &o,
            score_model: "arex-2",
            check_model: "qwen3.8-flash-next",
            context: &context,
            run_seconds: Some(n * 60),
            tokens: Some(n * 1000),
        };
        s.record_scores("tehas", n, &[score], 1_793_577_800)
            .unwrap();
    }
    drop(s);

    let rows = mcp::scores::read(&path, &["tehas".to_owned()]).unwrap();
    assert_eq!(rows.len(), 5);
    let groups = mcp::scores::groups(&rows, mcp::scores::GROUP_MIN);
    assert_eq!(groups.len(), 1);
    let g = &groups[0];
    assert_eq!(
        (g.rubric.as_str(), g.label.as_str()),
        ("Verbosity", "verbose")
    );
    let prs: Vec<u64> = g.cycles.iter().map(|c| c.pr).collect();
    assert_eq!(prs, [3, 2, 1]);
    assert_eq!(g.cycles[0].issue, 103);
    assert_eq!(g.cycles[0].reason, "Verbosity: verbose.");
    assert_eq!((g.run_seconds, g.tokens), (360, 6000));

    assert!(
        mcp::scores::read(&path, &["other".to_owned()])
            .unwrap()
            .is_empty()
    );
}
