//! The failing scores of the engineer's store, shaped into what the
//! `failing-scores` verb prints (spec `2026-11-09-cycle-scoring.md`,
//! "Output"): programme input for the millwright's triage and improve
//! passes, beside the stopped runs.
//!
//! Like `millwright-decisions`, the verb reads industry's own records and
//! asks no factory. The store is the engineer's (crate `engineer`, `store`),
//! which depends on this crate, so the store is read here with its own SQL
//! and the engineer's tests check that what it writes reads back here.
//!
//! [`groups`] is pure, with its own tests: the store gives rows, it gives
//! the groups. Only a score that is `checked` and failed counts; `disputed`
//! and `unscored` ones are left out. A cycle scored against two commits of
//! one rubric counts by its newest score. Scores are grouped by rubric and
//! by the label the reason names, ranked by the run time and then the tokens
//! their cycles cost, not by how many there are, and a group is given only
//! once it holds [`GROUP_MIN`] cycles.
//!
//! Reasons quote cycle records ("Cycle records stay internal"): the lines
//! are for the passes and the private backlog, never a public place.

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, params_from_iter};
use serde_json::{Value, json};

/// Where the engineer keeps its store (`engineer::STATE` and
/// `engineer::STORE`), when `MW_ENGINEER_DB` does not say.
pub const ENGINEER_STORE: &str = "/var/lib/industry-engineer/engineer.db";
/// The newest schema of the store this reads (`engineer::store::SCHEMA_VERSION`).
pub const SCHEMA_VERSION: i64 = 1;
/// The fewest cycles a group holds before it is input: one score is no
/// evidence about a cycle, let alone about a skill.
pub const GROUP_MIN: usize = 3;
/// The most cycles a group lists, its costliest first. The totals count
/// every cycle.
pub const CYCLES_SHOWN: usize = 10;

/// One score as the store holds it, with its cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreRow {
    pub factory: String,
    pub pr: u64,
    pub issue: u64,
    pub merged_at: i64,
    pub rubric: String,
    pub label: Option<String>,
    pub passed: Option<bool>,
    /// `checked`, `disputed` or `unscored`.
    pub state: String,
    pub reason: String,
    pub run_seconds: Option<u64>,
    pub tokens: Option<u64>,
    pub scored_at: i64,
}

/// A failing cycle of a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failing {
    pub factory: String,
    pub pr: u64,
    pub issue: u64,
    pub merged_at: i64,
    pub run_seconds: Option<u64>,
    pub tokens: Option<u64>,
    pub reason: String,
}

/// Failing, checked scores of one rubric and label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub rubric: String,
    pub label: String,
    /// Every cycle of the group, its costliest first.
    pub cycles: Vec<Failing>,
    /// The run time of the cycles that have one.
    pub run_seconds: u64,
    /// The tokens of the cycles that have them.
    pub tokens: u64,
    /// The cycles whose run time or tokens the store does not have.
    pub without_cost: usize,
}

/// The groups of failing, checked scores that hold at least `min` cycles,
/// the costliest first.
pub fn groups(rows: &[ScoreRow], min: usize) -> Vec<Group> {
    // The newest score of each cycle and rubric: an older rubric commit
    // that failed does not outvote a newer one.
    let mut newest: BTreeMap<(&str, u64, &str), &ScoreRow> = BTreeMap::new();
    for r in rows {
        let key = (r.factory.as_str(), r.pr, r.rubric.as_str());
        match newest.get(&key) {
            Some(had) if had.scored_at >= r.scored_at => {}
            _ => {
                newest.insert(key, r);
            }
        }
    }
    let mut by: BTreeMap<(&str, &str), Vec<Failing>> = BTreeMap::new();
    for r in newest.values() {
        let Some(label) = r.label.as_deref() else {
            continue;
        };
        if r.state != "checked" || r.passed != Some(false) {
            continue;
        }
        by.entry((r.rubric.as_str(), label))
            .or_default()
            .push(Failing {
                factory: r.factory.clone(),
                pr: r.pr,
                issue: r.issue,
                merged_at: r.merged_at,
                run_seconds: r.run_seconds,
                tokens: r.tokens,
                reason: r.reason.clone(),
            });
    }
    let cost = |f: &Failing| (f.run_seconds.unwrap_or(0), f.tokens.unwrap_or(0));
    let mut out: Vec<Group> = by
        .into_iter()
        .filter(|(_, cycles)| cycles.len() >= min.max(1))
        .map(|((rubric, label), mut cycles)| {
            cycles.sort_by(|a, b| {
                cost(b)
                    .cmp(&cost(a))
                    .then(b.merged_at.cmp(&a.merged_at))
                    .then(a.factory.cmp(&b.factory))
                    .then(a.pr.cmp(&b.pr))
            });
            Group {
                rubric: rubric.to_owned(),
                label: label.to_owned(),
                run_seconds: cycles.iter().filter_map(|c| c.run_seconds).sum(),
                tokens: cycles.iter().filter_map(|c| c.tokens).sum(),
                without_cost: cycles
                    .iter()
                    .filter(|c| c.run_seconds.is_none() || c.tokens.is_none())
                    .count(),
                cycles,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        (b.run_seconds, b.tokens, b.cycles.len())
            .cmp(&(a.run_seconds, a.tokens, a.cycles.len()))
            .then(a.rubric.cmp(&b.rubric))
            .then(a.label.cmp(&b.label))
    });
    out
}

fn time(at: i64) -> Value {
    chrono::DateTime::from_timestamp(at, 0).map_or(Value::Null, |t| {
        json!(t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    })
}

/// One line of JSON a group: the rubric, the label, the totals, the
/// factories, and the costliest [`CYCLES_SHOWN`] cycles with their reasons.
pub fn line(g: &Group) -> String {
    let mut factories: Vec<&str> = g.cycles.iter().map(|c| c.factory.as_str()).collect();
    factories.sort_unstable();
    factories.dedup();
    let shown: Vec<Value> = g
        .cycles
        .iter()
        .take(CYCLES_SHOWN)
        .map(|c| {
            json!({
                "factory": c.factory,
                "pr": c.pr,
                "issue": c.issue,
                "merged_at": time(c.merged_at),
                "run_seconds": c.run_seconds,
                "tokens": c.tokens,
                "reason": c.reason,
            })
        })
        .collect();
    json!({
        "rubric": g.rubric,
        "label": g.label,
        "cycles": g.cycles.len(),
        "run_seconds": g.run_seconds,
        "tokens": g.tokens,
        "without_cost": g.without_cost,
        "factories": factories,
        "shown": shown,
    })
    .to_string()
}

fn sqlerr(e: rusqlite::Error) -> String {
    format!("engineer store: {e}")
}

/// `n`, the `field` of `row` as SQLite kept it, as the score's number.
/// SQLite keeps integers as i64, and every unsigned number read goes through
/// here, so one below zero refuses its row by field and row.
fn unsigned(n: i64, field: &str, row: &str) -> Result<u64, String> {
    u64::try_from(n).map_err(|_| format!("engineer store: {field} {n} of {row} is below zero"))
}

/// The columns of a score as SQLite keeps them, in the statement's order.
type Stored = (
    String,
    i64,
    i64,
    i64,
    String,
    Option<String>,
    Option<i64>,
    String,
    String,
    Option<i64>,
    Option<i64>,
    i64,
);

/// A score as `read` gives it, its numbers checked.
fn score_row(stored: Stored) -> Result<ScoreRow, String> {
    let (factory, pr, issue, merged_at, rubric, label, passed, state, reason, secs, tokens, at) =
        stored;
    let row = format!("score {rubric} of cycle {factory} #{pr}");
    Ok(ScoreRow {
        pr: unsigned(pr, "pr", &row)?,
        issue: unsigned(issue, "issue", &row)?,
        merged_at,
        label,
        passed: passed.map(|p| p == 1),
        state,
        reason,
        run_seconds: secs.map(|n| unsigned(n, "run_seconds", &row)).transpose()?,
        tokens: tokens.map(|n| unsigned(n, "tokens", &row)).transpose()?,
        scored_at: at,
        factory,
        rubric,
    })
}

/// Every score of `factories` in the store at `path`, opened read only:
/// nothing is made, written or migrated. A store that is not there, has no
/// schema, or has a newer one than this build reads is refused.
pub fn read(path: &Path, factories: &[String]) -> Result<Vec<ScoreRow>, String> {
    let at = path.display();
    if !path.exists() {
        return Err(format!("{at} is not there: has industry-engineer run?"));
    }
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("{at}: {e}"))?;
    db.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(sqlerr)?;
    let version: i64 = db
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .map_err(|e| format!("{at}: {e}"))?;
    if version == 0 {
        return Err(format!("{at}: not the engineer's store: it has no schema"));
    }
    if version > SCHEMA_VERSION {
        return Err(format!(
            "{at}: the store's schema is {version}, newer than this build's {SCHEMA_VERSION}"
        ));
    }
    if factories.is_empty() {
        return Ok(Vec::new());
    }
    let marks = vec!["?"; factories.len()].join(", ");
    let sql = format!(
        "SELECT s.factory, s.pr, c.issue, c.merged_at, s.rubric, s.label, s.passed, s.state,
                s.reason, s.run_seconds, s.tokens, s.scored_at
         FROM scores s JOIN cycles c ON c.factory = s.factory AND c.pr = s.pr
         WHERE s.factory IN ({marks})"
    );
    let mut q = db.prepare(&sql).map_err(sqlerr)?;
    let rows: Vec<Stored> = q
        .query_map(params_from_iter(factories), |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
                r.get(11)?,
            ))
        })
        .map_err(sqlerr)?
        .collect::<Result<_, _>>()
        .map_err(sqlerr)?;
    rows.into_iter().map(score_row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(factory: &str, pr: u64, rubric: &str, label: &str, passed: bool) -> ScoreRow {
        ScoreRow {
            factory: factory.to_owned(),
            pr,
            issue: pr + 100,
            merged_at: 1_000 + pr as i64,
            rubric: rubric.to_owned(),
            label: Some(label.to_owned()),
            passed: Some(passed),
            state: "checked".to_owned(),
            reason: format!("{rubric}: {label}. Cycle {pr}."),
            run_seconds: Some(60 * pr),
            tokens: Some(1_000 * pr),
            scored_at: 2_000,
        }
    }

    fn failing(factory: &str, pr: u64, rubric: &str, label: &str) -> ScoreRow {
        row(factory, pr, rubric, label, false)
    }

    fn keys(gs: &[Group]) -> Vec<(&str, &str, usize)> {
        gs.iter()
            .map(|g| (g.rubric.as_str(), g.label.as_str(), g.cycles.len()))
            .collect()
    }

    #[test]
    fn a_number_below_zero_in_the_store_refuses_its_row() {
        let dir = testing::TestDir::new("mcp-scores-below-zero");
        let path = dir.join("engineer.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "PRAGMA user_version = 1;
             CREATE TABLE cycles (factory TEXT, pr INTEGER, issue INTEGER, merged_at INTEGER);
             CREATE TABLE scores (factory TEXT, pr INTEGER, rubric TEXT, label TEXT,
               passed INTEGER, state TEXT, reason TEXT, run_seconds INTEGER, tokens INTEGER,
               scored_at INTEGER);
             INSERT INTO cycles VALUES ('acme-web', 1, 101, 1000);
             INSERT INTO scores VALUES ('acme-web', 1, 'Verbosity', 'verbose', 0, 'checked',
               'Too long.', 60, -1, 2000);",
        )
        .unwrap();
        drop(db);
        let factories = ["acme-web".to_owned()];
        let err = read(&path, &factories).unwrap_err();
        assert!(
            err.contains("tokens -1 of score Verbosity of cycle acme-web #1 is below zero"),
            "{err}"
        );
        Connection::open(&path)
            .unwrap()
            .execute("UPDATE scores SET tokens = 1000", [])
            .unwrap();
        let rows = read(&path, &factories).unwrap();
        assert_eq!(
            (rows[0].pr, rows[0].issue, rows[0].tokens),
            (1, 101, Some(1000))
        );
    }

    #[test]
    fn a_group_needs_three_cycles() {
        let rows = vec![
            failing("acme-web", 1, "Verbosity", "verbose"),
            failing("acme-web", 2, "Verbosity", "verbose"),
        ];
        assert!(groups(&rows, GROUP_MIN).is_empty());
        let mut rows = rows;
        rows.push(failing("acme-api", 3, "Verbosity", "verbose"));
        let gs = groups(&rows, GROUP_MIN);
        assert_eq!(keys(&gs), [("Verbosity", "verbose", 3)]);
        assert_eq!(gs[0].run_seconds, 360);
        assert_eq!(gs[0].tokens, 6_000);
        assert_eq!(gs[0].without_cost, 0);
    }

    #[test]
    fn only_failing_checked_scores_count() {
        let mut disputed = failing("acme-web", 3, "Verbosity", "verbose");
        disputed.state = "disputed".to_owned();
        let unscored = ScoreRow {
            label: None,
            passed: None,
            state: "unscored".to_owned(),
            reason: "no label".to_owned(),
            ..failing("acme-web", 4, "Verbosity", "verbose")
        };
        let rows = vec![
            failing("acme-web", 1, "Verbosity", "verbose"),
            failing("acme-web", 2, "Verbosity", "verbose"),
            disputed,
            unscored,
            row("acme-web", 5, "Verbosity", "verbose", true),
        ];
        assert!(groups(&rows, GROUP_MIN).is_empty());
    }

    #[test]
    fn groups_are_by_rubric_and_label() {
        let rows = vec![
            failing("acme-web", 1, "Verbosity", "verbose"),
            failing("acme-web", 2, "Verbosity", "verbose"),
            failing("acme-web", 3, "Efficiency", "verbose"),
            failing("acme-web", 4, "Redundant tests", "mostly_redundant"),
            failing("acme-web", 5, "Redundant tests", "dominated"),
            failing("acme-web", 6, "Redundant tests", "dominated"),
        ];
        assert!(groups(&rows, GROUP_MIN).is_empty());
        assert_eq!(groups(&rows, 2).len(), 2);
    }

    #[test]
    fn the_costliest_group_comes_first_not_the_largest() {
        let mut rows: Vec<ScoreRow> = (1..=5)
            .map(|n| failing("acme-web", n, "Verbosity", "verbose"))
            .collect();
        // Three cycles that each ran ten hours outweigh five short ones.
        for n in 11..=13 {
            let mut r = failing("acme-web", n, "Efficiency", "flailing");
            r.run_seconds = Some(36_000);
            rows.push(r);
        }
        let gs = groups(&rows, GROUP_MIN);
        assert_eq!(
            keys(&gs),
            [("Efficiency", "flailing", 3), ("Verbosity", "verbose", 5)]
        );
    }

    #[test]
    fn equal_run_time_is_ranked_by_tokens() {
        let mut rows = Vec::new();
        for n in 1..=3 {
            let mut a = failing("acme-web", n, "Verbosity", "verbose");
            a.run_seconds = Some(60);
            rows.push(a);
            let mut b = failing("acme-web", n, "Efficiency", "flailing");
            b.run_seconds = Some(60);
            b.tokens = Some(1_000_000);
            rows.push(b);
        }
        let gs = groups(&rows, GROUP_MIN);
        assert_eq!(gs[0].rubric, "Efficiency");
    }

    #[test]
    fn a_cycle_counts_once_by_its_newest_score() {
        let mut old = failing("acme-web", 3, "Verbosity", "verbose");
        old.scored_at = 1_000;
        let mut new = row("acme-web", 3, "Verbosity", "proportionate", true);
        new.scored_at = 3_000;
        let rows = vec![
            failing("acme-web", 1, "Verbosity", "verbose"),
            failing("acme-web", 2, "Verbosity", "verbose"),
            old,
            new,
        ];
        assert!(groups(&rows, GROUP_MIN).is_empty());
    }

    #[test]
    fn a_cycle_without_cost_is_counted_and_listed_last() {
        let mut rows = vec![
            failing("acme-web", 1, "Verbosity", "verbose"),
            failing("acme-web", 2, "Verbosity", "verbose"),
        ];
        let mut bare = failing("acme-web", 9, "Verbosity", "verbose");
        bare.run_seconds = None;
        bare.tokens = None;
        rows.push(bare);
        let gs = groups(&rows, GROUP_MIN);
        assert_eq!(gs[0].without_cost, 1);
        assert_eq!(gs[0].run_seconds, 180);
        let prs: Vec<u64> = gs[0].cycles.iter().map(|c| c.pr).collect();
        assert_eq!(prs, [2, 1, 9]);
    }

    #[test]
    fn a_line_lists_the_costliest_cycles_and_every_factory() {
        let rows: Vec<ScoreRow> = (1..=12)
            .map(|n| {
                let f = if n % 2 == 0 { "acme-web" } else { "acme-api" };
                failing(f, n, "Verbosity", "verbose")
            })
            .collect();
        let gs = groups(&rows, GROUP_MIN);
        let v: Value = serde_json::from_str(&line(&gs[0])).unwrap();
        assert_eq!(v["cycles"], 12);
        assert_eq!(v["factories"], json!(["acme-api", "acme-web"]));
        let shown = v["shown"].as_array().unwrap();
        assert_eq!(shown.len(), CYCLES_SHOWN);
        assert_eq!(shown[0]["pr"], 12);
        assert_eq!(shown[0]["issue"], 112);
        assert_eq!(shown[0]["reason"], "Verbosity: verbose. Cycle 12.");
        assert_eq!(shown[0]["merged_at"], "1970-01-01T00:16:52Z");
    }
}
