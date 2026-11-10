//! `triage`: one row per backlog item and triage (millwright-triage): the
//! verdict, where the item came from, when it was filed, what was planned,
//! and what became of it. A factory reads and changes only its own rows.

use rusqlite::{Connection, OptionalExtension, params};

use super::db::NOW;
use super::{Settings, Stop, columns_bare, lines, num, rows};

const VERDICTS: &[&str] = &[
    "fixed",
    "moot",
    "duplicate",
    "batch",
    "factory",
    "by-hand",
    "other-team",
    "split",
    "owner",
    "security",
];
const SOURCES: &[&str] = &["millwright", "loop", "other"];
const OUTCOMES: &[&str] = &["shipped", "dropped", "merged"];

#[derive(Debug, PartialEq, Eq)]
pub enum Triage {
    Add {
        item: i64,
        verdict: String,
        source: String,
        filed_at: String,
        planned: String,
        security: bool,
    },
    Apply {
        id: i64,
        ticket: Option<String>,
    },
    Outcome {
        id: i64,
        outcome: String,
        note: String,
    },
    Open,
    Stats,
}

/// `^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$`
fn utc(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() == 20
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b'T',
            13 | 16 => *c == b':',
            19 => *c == b'Z',
            _ => c.is_ascii_digit(),
        })
}

/// Reads what follows `triage`.
pub fn parse(args: &[String]) -> Result<Triage, Stop> {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    let at_least = |n: usize| {
        if args.len() < n {
            Err(Stop::usage())
        } else {
            Ok(())
        }
    };
    match arg(0) {
        "add" => {
            at_least(6)?;
            let item = num(arg(1))?;
            if !VERDICTS.contains(&arg(2)) {
                return Err(Stop::bad(format!("not a verdict: {}", arg(2))));
            }
            if !SOURCES.contains(&arg(3)) {
                return Err(Stop::bad(format!("not a source: {}", arg(3))));
            }
            if !utc(arg(4)) {
                return Err(Stop::bad(format!("not a UTC time: {}", arg(4))));
            }
            Ok(Triage::Add {
                item,
                verdict: arg(2).into(),
                source: arg(3).into(),
                filed_at: arg(4).into(),
                planned: arg(5).into(),
                security: arg(6) == "security" || arg(2) == "security",
            })
        }
        "apply" => {
            at_least(2)?;
            Ok(Triage::Apply {
                id: num(arg(1))?,
                ticket: Some(arg(2).to_owned()).filter(|t| !t.is_empty()),
            })
        }
        "outcome" => {
            at_least(3)?;
            let id = num(arg(1))?;
            if !OUTCOMES.contains(&arg(2)) {
                return Err(Stop::bad(format!("not an outcome: {}", arg(2))));
            }
            Ok(Triage::Outcome {
                id,
                outcome: arg(2).into(),
                note: arg(3).into(),
            })
        }
        "open" => Ok(Triage::Open),
        "stats" => Ok(Triage::Stats),
        _ => Err(Stop::usage()),
    }
}

/// The row `id` is this factory's, or the verb stops with 1.
fn mine(db: &Connection, s: &Settings, id: i64) -> Result<(), Stop> {
    let found: Option<i64> = db
        .query_row(
            "SELECT id FROM triage WHERE id = ?1 AND industry = ?2 AND factory = ?3",
            params![id, s.industry, s.factory],
            |r| r.get(0),
        )
        .optional()
        .map_err(Stop::sql)?;
    found
        .map(|_| ())
        .ok_or_else(|| Stop::failed(format!("no triage row {id} for {}", s.factory)))
}

pub fn run(db: &Connection, s: &Settings, t: Triage) -> Result<String, Stop> {
    match t {
        Triage::Add {
            item,
            verdict,
            source,
            filed_at,
            planned,
            security,
        } => {
            db.execute(
                &format!(
                    "INSERT INTO triage (at, industry, factory, item, verdict, source, filed_at,
                       planned, security)
                     VALUES ({NOW}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
                ),
                params![
                    s.industry,
                    s.factory,
                    item,
                    verdict,
                    source,
                    filed_at,
                    planned,
                    i64::from(security)
                ],
            )
            .map_err(Stop::sql)?;
            Ok(format!("{}\n", db.last_insert_rowid()))
        }
        Triage::Apply { id, ticket } => {
            mine(db, s, id)?;
            db.execute(
                &format!("UPDATE triage SET applied_at = {NOW}, ticket = ?1 WHERE id = ?2"),
                params![ticket, id],
            )
            .map_err(Stop::sql)?;
            Ok(String::new())
        }
        Triage::Outcome { id, outcome, note } => {
            mine(db, s, id)?;
            db.execute(
                &format!(
                    "UPDATE triage SET outcome = ?1, outcome_at = {NOW}, note = ?2 WHERE id = ?3"
                ),
                params![outcome, note, id],
            )
            .map_err(Stop::sql)?;
            Ok(String::new())
        }
        Triage::Open => {
            let found = rows(
                db,
                "SELECT '#' || id, 'backlog#' || item, verdict, coalesce(ticket, '-'),
                    CASE WHEN applied_at IS NULL THEN 'planned' ELSE 'applied' END, planned
                 FROM triage WHERE industry = ?1 AND factory = ?2 AND outcome IS NULL
                 ORDER BY id",
                params![s.industry, s.factory],
            )?;
            Ok(lines(&found, " "))
        }
        Triage::Stats => stats(db, s),
    }
}

fn stats(db: &Connection, s: &Settings) -> Result<String, Stop> {
    let mine = "industry = ?1 AND factory = ?2";
    let p = params![s.industry, s.factory];
    let mut out = String::from("== verdicts\n");
    let found = rows(
        db,
        &format!(
            "SELECT verdict, count(*) FROM triage WHERE {mine}
             GROUP BY verdict ORDER BY count(*) DESC, verdict"
        ),
        p,
    )?;
    out.push_str(&columns_bare(&["verdict", "count(*)"], &found));
    out.push_str("== sources: items, became a ticket, shipped\n");
    let found = rows(
        db,
        &format!(
            "SELECT source, count(*), sum(ticket IS NOT NULL),
                coalesce(sum(outcome = 'shipped'), 0)
             FROM triage WHERE {mine} GROUP BY source ORDER BY count(*) DESC"
        ),
        p,
    )?;
    out.push_str(&columns_bare(
        &[
            "source",
            "count(*)",
            "sum(ticket IS NOT NULL)",
            "coalesce(sum(outcome = 'shipped'), 0)",
        ],
        &found,
    ));
    out.push_str("== totals\n");
    let hours = |a: &str, b: &str| format!("(julianday({a}) - julianday({b})) * 24");
    let found = rows(
        db,
        &format!(
            "SELECT count(*), sum(security), sum(ticket IS NOT NULL), sum(outcome = 'shipped'),
                sum(outcome IS NULL),
                round(avg({}), 1),
                round(avg(CASE WHEN applied_at IS NOT NULL THEN {} END), 1)
             FROM triage WHERE {mine}",
            hours("at", "filed_at"),
            hours("applied_at", "at")
        ),
        p,
    )?;
    let t = found.first().cloned().unwrap_or_default();
    let or = |i: usize, empty: &str| {
        t.get(i)
            .filter(|v| !v.is_empty())
            .map_or_else(|| empty.to_owned(), Clone::clone)
    };
    for (name, value) in [
        ("items", or(0, "")),
        ("security items", or(1, "0")),
        ("became a ticket", or(2, "0")),
        ("shipped", or(3, "0")),
        ("open", or(4, "0")),
        ("hours filed to triaged", or(5, "-")),
        ("hours triaged to applied", or(6, "-")),
    ] {
        out.push_str(&format!("{name:<26} {value}\n"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn add_checks_the_verdict_the_source_and_the_time() {
        let add = |verdict: &str, source: &str, at: &str| {
            parse(&v(&["add", "8", verdict, source, at, "x"]))
        };
        assert_eq!(
            add("maybe", "loop", "2026-10-27T09:00:00Z")
                .unwrap_err()
                .why,
            "millwright: not a verdict: maybe"
        );
        assert_eq!(
            add("fixed", "robot", "2026-10-27T09:00:00Z")
                .unwrap_err()
                .why,
            "millwright: not a source: robot"
        );
        assert_eq!(
            add("fixed", "loop", "yesterday").unwrap_err().why,
            "millwright: not a UTC time: yesterday"
        );
        assert!(matches!(
            add("security", "loop", "2026-10-27T09:00:00Z"),
            Ok(Triage::Add { security: true, .. })
        ));
        assert!(matches!(
            parse(&v(&[
                "add",
                "8",
                "fixed",
                "loop",
                "2026-10-27T09:00:00Z",
                "x",
                "security"
            ])),
            Ok(Triage::Add { security: true, .. })
        ));
        assert!(matches!(
            add("fixed", "loop", "2026-10-27T09:00:00Z"),
            Ok(Triage::Add {
                security: false,
                ..
            })
        ));
    }

    #[test]
    fn a_utc_time_is_exactly_the_iso_form() {
        assert!(utc("2026-10-27T09:00:00Z"));
        for bad in [
            "2026-10-27 09:00:00Z",
            "2026-10-27T09:00:00",
            "2026-1-27T09:00:00Z",
            "",
        ] {
            assert!(!utc(bad), "{bad}");
        }
    }

    #[test]
    fn outcome_names_a_wrong_outcome() {
        assert_eq!(
            parse(&v(&["outcome", "2", "lost"])).unwrap_err().why,
            "millwright: not an outcome: lost"
        );
        assert_eq!(parse(&v(&["outcome", "2"])), Err(Stop::usage()));
    }
}
