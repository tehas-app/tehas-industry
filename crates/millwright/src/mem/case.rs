//! `case`: a run that needed the millwright, and what came of it.
//!
//! `add` and `outcome` keep the script's rows: `add` stamps the factory's
//! traits and the skills commit, `outcome` closes a case by its number alone.

use rusqlite::{Connection, params};

use super::db::NOW;
use super::{Bound, Settings, Stop, columns, last_first, more_line, num, slot};

#[derive(Debug, PartialEq, Eq)]
pub enum Case {
    Add {
        issue: i64,
        signal: String,
        cause: String,
        action: String,
        evidence: String,
    },
    Outcome {
        id: i64,
        outcome: String,
        pr: Option<i64>,
        note: String,
    },
    Open(Bound),
}

const OUTCOMES: &[&str] = &["shipped", "parked-again", "abandoned", "moot"];

/// Reads what follows `case`.
pub fn parse(args: &[String]) -> Result<Case, Stop> {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    match arg(0) {
        "add" => {
            if args.len() < 5 {
                return Err(Stop::usage());
            }
            Ok(Case::Add {
                issue: num(arg(1))?,
                signal: arg(2).into(),
                cause: arg(3).into(),
                action: arg(4).into(),
                evidence: arg(5).into(),
            })
        }
        "outcome" => {
            if args.len() < 3 {
                return Err(Stop::usage());
            }
            let id = slot("case outcome", "id", arg(1))?;
            if !OUTCOMES.contains(&arg(2)) {
                return Err(Stop::usage());
            }
            let pr = match arg(3) {
                "" => None,
                p => Some(slot(
                    "case outcome",
                    "pr (the pull request's number, as 5)",
                    p,
                )?),
            };
            Ok(Case::Outcome {
                id,
                outcome: arg(2).into(),
                pr,
                note: arg(4).into(),
            })
        }
        "open" => match Bound::parse(&args[1..])? {
            (b, rest) if rest.is_empty() => Ok(Case::Open(b)),
            _ => Err(Stop::usage()),
        },
        _ => Err(Stop::usage()),
    }
}

pub fn run(db: &Connection, s: &Settings, case: Case) -> Result<String, Stop> {
    match case {
        Case::Add {
            issue,
            signal,
            cause,
            action,
            evidence,
        } => {
            db.execute(
                &format!(
                    "INSERT INTO cases (at, industry, factory, issue, signal, cause, action,
                       evidence, traits, skills)
                     VALUES ({NOW}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
                ),
                params![
                    s.industry,
                    s.factory,
                    issue,
                    signal,
                    cause,
                    action,
                    evidence,
                    s.case_traits(),
                    s.skills()
                ],
            )
            .map_err(Stop::sql)?;
            Ok(format!("{}\n", db.last_insert_rowid()))
        }
        Case::Outcome {
            id,
            outcome,
            pr,
            note,
        } => {
            let changed = db
                .execute(
                    &format!(
                        "UPDATE cases SET outcome = ?1, outcome_at = {NOW}, pr = ?2, note = ?3
                         WHERE id = ?4"
                    ),
                    params![outcome, pr, note, id],
                )
                .map_err(Stop::sql)?;
            if changed != 1 {
                return Err(Stop::failed(format!("no case {id}")));
            }
            Ok(String::new())
        }
        Case::Open(bound) => {
            let mut q = db
                .prepare(
                    "SELECT id, at, issue, signal, action FROM cases
                     WHERE outcome = 'pending' AND industry = ?1 AND factory = ?2 ORDER BY id",
                )
                .map_err(Stop::sql)?;
            let rows = q
                .query_map(params![s.industry, s.factory], |r| {
                    Ok(vec![
                        r.get::<_, i64>(0)?.to_string(),
                        r.get(1)?,
                        r.get::<_, i64>(2)?.to_string(),
                        r.get(3)?,
                        r.get(4)?,
                    ])
                })
                .and_then(Iterator::collect::<Result<Vec<_>, _>>)
                .map_err(Stop::sql)?;
            let order = last_first(rows.len());
            let (rows, left) = bound.apply(rows, &order, &[3, 4]);
            Ok(columns(&["id", "at", "issue", "signal", "action"], &rows)
                + &more_line(left.len(), "case open", ""))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn add_wants_four_words_and_a_number() {
        assert_eq!(parse(&v(&["add", "12", "cap", "c"])), Err(Stop::usage()));
        assert_eq!(
            parse(&v(&["add", "x", "cap", "c", "a"])).unwrap_err().code,
            64
        );
        assert!(matches!(
            parse(&v(&["add", "12", "cap", "c", "a"])),
            Ok(Case::Add { issue: 12, ref evidence, .. }) if evidence.is_empty()
        ));
    }

    #[test]
    fn outcome_names_the_slot_it_refuses() {
        let e = parse(&v(&["outcome", "3", "shipped", "owner/repo#5"])).unwrap_err();
        assert_eq!(
            e.why,
            "millwright: case outcome: <pr (the pull request's number, as 5)> wants an integer, not 'owner/repo#5'"
        );
        assert_eq!(parse(&v(&["outcome", "3", "merged"])), Err(Stop::usage()));
        assert_eq!(parse(&v(&["open", "x"])), Err(Stop::usage()));
        assert_eq!(parse(&v(&["open", "--limit", "0"])).unwrap_err().code, 64);
        assert_eq!(parse(&v(&["open", "--all"])), Ok(Case::Open(Bound::All)));
        assert_eq!(
            parse(&v(&["outcome", "3", "moot", ""])),
            Ok(Case::Outcome {
                id: 3,
                outcome: "moot".into(),
                pr: None,
                note: String::new()
            })
        );
    }
}
