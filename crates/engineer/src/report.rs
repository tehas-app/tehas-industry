//! What people read of the store (spec, "Where scores are kept" and
//! "Failure, and what it does"): the trend `industry engineer scores`
//! prints, and the counts `industry status` shows. The store is opened read
//! only, and the trend and the counts are worked out by pure functions with
//! their own tests: the store gives rows, the caller gives the clock.

use std::collections::BTreeMap;
use std::path::Path;

use chrono::{DateTime, SecondsFormat};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::Value;

use crate::decide::TOO_OLD_REASON;
use crate::store::{SCHEMA_VERSION, Store, sqlerr};

/// One score as the trend reads it, with when its cycle merged.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreRow {
    pub factory: String,
    pub rubric: String,
    pub rubric_commit: String,
    pub merged_at: i64,
    /// `checked`, `disputed` or `unscored`.
    pub state: String,
    pub score: Option<f64>,
    pub passed: Option<bool>,
    /// The context the scoring kept: the tehas tag the cycle ran on, and the
    /// release and traits read when it was scored.
    pub context: BTreeMap<String, Value>,
}

/// The cycles of one state, or waiting on one factory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Merged, the factory not yet asked which cycle opened them.
    pub found: u64,
    /// Matched to their cycle, waiting to be scored.
    pub queued: u64,
    pub scored: u64,
    /// Unscored for any reason but age.
    pub unscored: u64,
    /// Unscored because they waited past [`crate::decide::TOO_OLD`].
    pub too_old: u64,
    /// Per factory with found cycles that wait on it: how many, since when
    /// the oldest has waited, and why the newest pass gave.
    pub waiting: Vec<Waiting>,
}

/// A factory whose found cycles wait on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub factory: String,
    pub cycles: u64,
    pub since: i64,
    pub why: String,
}

impl Store {
    /// The store at `path`, read only: nothing is made, written or
    /// migrated. A store of a newer schema than this build reads is refused,
    /// and one with no schema is not a store.
    pub fn open_read(path: &Path) -> Result<Store, String> {
        let at = path.display();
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
                "{at}: the store's schema is {version}, newer than this build's {SCHEMA_VERSION}; run the release that wrote it"
            ));
        }
        Ok(Store { db })
    }

    /// Every score, of `factory` and of the rubric named `rubric` (any
    /// case) when given, oldest cycle first.
    pub fn score_rows(
        &self,
        factory: Option<&str>,
        rubric: Option<&str>,
    ) -> Result<Vec<ScoreRow>, String> {
        let mut q = self
            .db
            .prepare(
                "SELECT s.factory, s.rubric, s.rubric_commit, c.merged_at, s.state, s.score,
                        s.passed, s.context
                 FROM scores s JOIN cycles c ON c.factory = s.factory AND c.pr = s.pr
                 WHERE (?1 IS NULL OR s.factory = ?1)
                   AND (?2 IS NULL OR lower(s.rubric) = lower(?2))
                 ORDER BY c.merged_at, s.factory, s.pr, s.rubric",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map(params![factory, rubric], |r| {
                Ok((
                    ScoreRow {
                        factory: r.get(0)?,
                        rubric: r.get(1)?,
                        rubric_commit: r.get(2)?,
                        merged_at: r.get(3)?,
                        state: r.get(4)?,
                        score: r.get(5)?,
                        passed: r.get::<_, Option<i64>>(6)?.map(|p| p == 1),
                        context: BTreeMap::new(),
                    },
                    r.get::<_, String>(7)?,
                ))
            })
            .map_err(sqlerr)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sqlerr)?;
        rows.into_iter()
            .map(|(mut row, context)| {
                row.context = match serde_json::from_str::<Value>(&context) {
                    Ok(Value::Object(m)) => m.into_iter().collect(),
                    _ => {
                        return Err(format!(
                            "store: the context of a {} score of {} is not a JSON object",
                            row.rubric, row.factory
                        ));
                    }
                };
                Ok(row)
            })
            .collect()
    }

    /// The cycles in each state, and the factories they wait on.
    pub fn status_counts(&self) -> Result<Counts, String> {
        let mut out = Counts::default();
        let mut q = self
            .db
            .prepare("SELECT state, reason, COUNT(*) FROM cycles GROUP BY state, reason")
            .map_err(sqlerr)?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
            .map_err(sqlerr)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(sqlerr)?;
        for (state, reason, n) in rows {
            let n = u64::try_from(n).unwrap_or(0);
            match state.as_str() {
                "found" => out.found += n,
                "queued" => out.queued += n,
                "scored" => out.scored += n,
                _ if reason.as_deref() == Some(TOO_OLD_REASON) => out.too_old += n,
                _ => out.unscored += n,
            }
        }
        let mut q = self
            .db
            .prepare(
                "SELECT factory, COUNT(*), MIN(waiting_since),
                        (SELECT why_waiting FROM cycles w
                         WHERE w.factory = c.factory AND w.state = 'found'
                           AND w.waiting_since IS NOT NULL
                         ORDER BY w.waiting_since DESC, w.pr DESC LIMIT 1)
                 FROM cycles c
                 WHERE state = 'found' AND waiting_since IS NOT NULL
                 GROUP BY factory ORDER BY factory",
            )
            .map_err(sqlerr)?;
        out.waiting = q
            .query_map([], |r| {
                Ok(Waiting {
                    factory: r.get(0)?,
                    cycles: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                    since: r.get(2)?,
                    why: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                })
            })
            .map_err(sqlerr)?
            .collect::<Result<_, _>>()
            .map_err(sqlerr)?;
        Ok(out)
    }
}

/// The lines `industry status` shows of the counts.
pub fn status_lines(c: &Counts) -> Vec<String> {
    let mut out = vec![format!(
        "scoring: {} waiting ({} for their factory, {} to be scored), {} scored, {} unscored, {} too old",
        c.found + c.queued,
        c.found,
        c.queued,
        c.scored,
        c.unscored,
        c.too_old
    )];
    for w in &c.waiting {
        out.push(format!(
            "  {}: {} waiting since {}: {}",
            w.factory,
            w.cycles,
            utc(w.since),
            w.why
        ));
    }
    out
}

/// The lines `industry status` shows of cycle findings: each factory's last
/// pass and why it held, and each factory of `factories` (those industry
/// runs) with no pass at all, so none loses the factory's improvement loop
/// without a sign. Pure.
pub fn findings_lines(passes: &[crate::store::FindingsPass], factories: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for p in passes {
        let line = match &p.held {
            Some(why) => format!("findings: {} held at {}: {why}", p.factory, utc(p.at)),
            None => format!(
                "findings: {} at {}: read {} filed {} commented {} dropped {}",
                p.factory,
                utc(p.at),
                p.read,
                p.filed,
                p.commented,
                p.dropped
            ),
        };
        out.push(line);
        if let Some(f) = &p.failed {
            out.push(format!("  failed: {f}"));
        }
    }
    for f in factories {
        if !passes.iter().any(|p| &p.factory == f) {
            out.push(format!(
                "findings: {f}: no cycle findings: not in [engineer].factories, or the engineer has not run"
            ));
        }
    }
    out
}

/// An instant as RFC 3339 UTC, to the second.
fn utc(t: i64) -> String {
    DateTime::from_timestamp(t, 0).map_or_else(
        || t.to_string(),
        |d| d.to_rfc3339_opts(SecondsFormat::Secs, true),
    )
}

/// The Monday, UTC, of the week of `t`, as days since the epoch. The epoch
/// was a Thursday, three days after its week's Monday.
pub fn week_of(t: i64) -> i64 {
    let day = t.div_euclid(86_400);
    day - (day + 3).rem_euclid(7)
}

/// One week of one series.
#[derive(Clone, Debug, PartialEq)]
pub struct Week {
    /// Its Monday, as days since the epoch.
    pub monday: i64,
    /// Checked scores: the ones the pass rate and the mean count.
    pub checked: u64,
    pub passed: u64,
    /// The mean of the checked scores; None with none.
    pub mean: Option<f64>,
    /// Disputed and unscored, shown but not counted.
    pub disputed: u64,
    pub unscored: u64,
    /// The context keys whose values differ from the week before, each
    /// with the values then and now.
    pub changed: Vec<(String, String, String)>,
}

/// The weeks of one factory, rubric and rubric commit. A changed rubric
/// starts a new series rather than bending the old one.
#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub factory: String,
    pub rubric: String,
    pub rubric_commit: String,
    pub weeks: Vec<Week>,
}

/// The trend of `rows`: per factory, rubric and rubric commit, a week per
/// week that holds a score, in order, with the context marked where it
/// changed from the week before. A disputed score is left out of the pass
/// rate and the mean until it is settled, as the spec says.
pub fn trend(rows: &[ScoreRow]) -> Vec<Series> {
    type Key<'a> = (&'a str, &'a str, &'a str);
    let mut by: BTreeMap<Key, BTreeMap<i64, Vec<&ScoreRow>>> = BTreeMap::new();
    for r in rows {
        by.entry((&r.factory, &r.rubric, &r.rubric_commit))
            .or_default()
            .entry(week_of(r.merged_at))
            .or_default()
            .push(r);
    }
    by.into_iter()
        .map(|((factory, rubric, commit), weeks)| {
            let mut before: Option<BTreeMap<&str, String>> = None;
            let weeks = weeks
                .into_iter()
                .map(|(monday, rows)| {
                    let now = context_of(&rows);
                    let changed = before.as_ref().map_or_else(Vec::new, |b| changes(b, &now));
                    let week = week(monday, &rows, changed);
                    before = Some(now);
                    week
                })
                .collect();
            Series {
                factory: factory.to_owned(),
                rubric: rubric.to_owned(),
                rubric_commit: commit.to_owned(),
                weeks,
            }
        })
        .collect()
}

fn week(monday: i64, rows: &[&ScoreRow], changed: Vec<(String, String, String)>) -> Week {
    let checked: Vec<&&ScoreRow> = rows.iter().filter(|r| r.state == "checked").collect();
    let scores: Vec<f64> = checked.iter().filter_map(|r| r.score).collect();
    Week {
        monday,
        checked: checked.len() as u64,
        passed: checked.iter().filter(|r| r.passed == Some(true)).count() as u64,
        mean: (!scores.is_empty()).then(|| scores.iter().sum::<f64>() / scores.len() as f64),
        disputed: rows.iter().filter(|r| r.state == "disputed").count() as u64,
        unscored: rows.iter().filter(|r| r.state == "unscored").count() as u64,
        changed,
    }
}

/// Each context key of a week's scores with its values, joined when the
/// week saw more than one.
fn context_of<'a>(rows: &[&'a ScoreRow]) -> BTreeMap<&'a str, String> {
    let mut seen: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for r in rows {
        for (k, v) in &r.context {
            let v = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let vs = seen.entry(k.as_str()).or_default();
            if !vs.contains(&v) {
                vs.push(v);
            }
        }
    }
    seen.into_iter()
        .map(|(k, mut vs)| {
            vs.sort();
            (k, vs.join(", "))
        })
        .collect()
}

fn changes(
    before: &BTreeMap<&str, String>,
    now: &BTreeMap<&str, String>,
) -> Vec<(String, String, String)> {
    let mut keys: Vec<&str> = before.keys().chain(now.keys()).copied().collect();
    keys.sort_unstable();
    keys.dedup();
    keys.into_iter()
        .filter_map(|k| {
            let (b, n) = (before.get(k), now.get(k));
            (b != n).then(|| {
                let show = |v: Option<&String>| v.cloned().unwrap_or_else(|| "none".to_owned());
                (k.to_owned(), show(b), show(n))
            })
        })
        .collect()
}

/// What `industry engineer scores` prints of the trend.
pub fn render(series: &[Series]) -> String {
    if series.is_empty() {
        return "no scores yet\n".to_owned();
    }
    let mut out = String::new();
    for s in series {
        let commit: String = s.rubric_commit.chars().take(12).collect();
        out.push_str(&format!("{}  {}  (rubric {commit})\n", s.factory, s.rubric));
        out.push_str("  week of     checked  pass rate  mean  disputed  unscored\n");
        for w in &s.weeks {
            let monday = DateTime::from_timestamp(w.monday * 86_400, 0).map_or_else(
                || w.monday.to_string(),
                |d| d.format("%Y-%m-%d").to_string(),
            );
            let rate = (w.passed * 100 + w.checked / 2)
                .checked_div(w.checked)
                .map_or_else(|| "-".to_owned(), |r| format!("{r}%"));
            let mean = w.mean.map_or_else(|| "-".to_owned(), |m| format!("{m:.2}"));
            out.push_str(&format!(
                "  {monday}  {:7}  {rate:>9}  {mean:>4}  {:8}  {:8}\n",
                w.checked, w.disputed, w.unscored
            ));
            for (k, b, n) in &w.changed {
                out.push_str(&format!("    changed {k}: {b} -> {n}\n"));
            }
        }
    }
    out
}
