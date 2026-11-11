//! `audit`: one row per audit of a component (millwright-audit), one lens
//! each, the commit it read, and the findings it filed. Audits belong to the
//! industry: two factories of one industry share a component's record.
//!
//! A patrol (night guard) is a row too, only as its lock: its target is the
//! repository as industry-patrol names it, its rev the copy's date, and its
//! record is industry-patrol's own. It is not a lens, so `next` never names
//! it.

use rusqlite::{Connection, OptionalExtension, params};

use super::db::NOW;
use super::{Bound, Settings, Stop, lines, more_line, num, rows};

/// The lenses, in the order `next` breaks ties in.
pub const LENSES: &[&str] = &[
    "security",
    "error-handling",
    "type-safety",
    "performance",
    "architecture",
    "simplicity",
];

#[derive(Debug, PartialEq, Eq)]
pub enum Audit {
    Next {
        target: String,
    },
    /// A lens audit, or a patrol's lock when the lens is `patrol`.
    Start {
        target: String,
        lens: String,
        rev: String,
    },
    End {
        id: i64,
        status: String,
        findings: String,
    },
    List {
        target: Option<String>,
        bound: Bound,
    },
}

/// A component's word: `^[a-z0-9][a-z0-9._-]*$`.
fn word(t: &str) -> Result<(), Stop> {
    let mut b = t.bytes();
    let ok = b
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && b.all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'.' | b'_' | b'-')
        });
    if ok {
        Ok(())
    } else {
        Err(Stop::bad(format!("not a target: {t}")))
    }
}

/// A repository as industry-patrol names it: `owner/name`, each of
/// `[A-Za-z0-9._-]+`.
fn repository(t: &str) -> bool {
    let part = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
    };
    t.split_once('/')
        .is_some_and(|(owner, name)| part(owner) && part(name))
}

/// Reads what follows `audit`.
pub fn parse(args: &[String]) -> Result<Audit, Stop> {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    match arg(0) {
        "next" => {
            word(arg(1))?;
            Ok(Audit::Next {
                target: arg(1).into(),
            })
        }
        "start" => {
            if args.len() < 4 {
                return Err(Stop::usage());
            }
            let (target, lens) = (arg(1), arg(2));
            if lens == "patrol" {
                // One key per repository, whatever word a factory gives it.
                if !repository(target) {
                    return Err(Stop::bad(format!(
                        "a patrol's target is owner/name, as industry-patrol names it: {target}"
                    )));
                }
            } else {
                word(target)?;
                if !LENSES.contains(&lens) {
                    return Err(Stop::bad(format!(
                        "not a lens: {lens} ({})",
                        LENSES.join(" ")
                    )));
                }
            }
            if arg(3).is_empty() {
                return Err(Stop::usage());
            }
            Ok(Audit::Start {
                target: target.into(),
                lens: lens.into(),
                rev: arg(3).into(),
            })
        }
        "end" => {
            if args.len() < 3 {
                return Err(Stop::usage());
            }
            let id = num(arg(1))?;
            if !matches!(arg(2), "done" | "abandoned") {
                return Err(Stop::bad(format!("not an end: {}", arg(2))));
            }
            Ok(Audit::End {
                id,
                status: arg(2).into(),
                findings: arg(3).into(),
            })
        }
        "list" => {
            let (bound, rest) = Bound::parse(&args[1..])?;
            let t = match rest.as_slice() {
                [] => {
                    return Ok(Audit::List {
                        target: None,
                        bound,
                    });
                }
                [t] => t.as_str(),
                _ => return Err(Stop::usage()),
            };
            if !repository(t) {
                word(t)?;
            }
            Ok(Audit::List {
                target: Some(t.into()),
                bound,
            })
        }
        _ => Err(Stop::usage()),
    }
}

pub fn run(db: &Connection, s: &Settings, a: Audit) -> Result<String, Stop> {
    match a {
        Audit::Next { target } => next(db, s, &target),
        Audit::Start { target, lens, rev } => start(db, s, &target, &lens, &rev),
        Audit::End {
            id,
            status,
            findings,
        } => {
            let running: Option<i64> = db
                .query_row(
                    "SELECT id FROM audits WHERE id = ?1 AND industry = ?2 AND status = 'running'",
                    params![id, s.industry],
                    |r| r.get(0),
                )
                .optional()
                .map_err(Stop::sql)?;
            if running.is_none() {
                return Err(Stop::failed(format!("no running audit {id}")));
            }
            db.execute(
                &format!(
                    "UPDATE audits SET status = ?1, ended_at = {NOW}, findings = ?2 WHERE id = ?3"
                ),
                params![status, findings, id],
            )
            .map_err(Stop::sql)?;
            Ok(String::new())
        }
        Audit::List { target, bound } => {
            let (test, p): (&str, Vec<String>) = match target {
                None => ("industry = ?1", vec![s.industry.clone()]),
                Some(t) => ("industry = ?1 AND target = ?2", vec![s.industry.clone(), t]),
            };
            let found = rows(
                db,
                &format!(
                    "SELECT target, lens,
                        coalesce(max(CASE WHEN status = 'done' THEN ended_at END), 'never'),
                        coalesce((SELECT a2.rev || ' ' || a2.findings FROM audits a2
                          WHERE a2.industry = a.industry AND a2.target = a.target
                            AND a2.lens = a.lens AND a2.status = 'done'
                          ORDER BY a2.ended_at DESC LIMIT 1), '-'),
                        sum(status = 'running') || ' running',
                        max(coalesce(ended_at, at))
                     FROM audits a WHERE {test} GROUP BY target, lens ORDER BY target, lens"
                ),
                rusqlite::params_from_iter(&p),
            )?;
            // The rows run or ended most lately are the ones kept; the list
            // stays in its target and lens order.
            let mut order: Vec<usize> = (0..found.len()).collect();
            order.sort_by(|&i, &j| found[j][5].cmp(&found[i][5]).then(i.cmp(&j)));
            let found = found
                .into_iter()
                .map(|mut r| {
                    r.truncate(5);
                    r
                })
                .collect();
            let (kept, left) = bound.apply(found, &order, &[3]);
            Ok(lines(&kept, " | ") + &more_line(left.len(), "audit list", ""))
        }
    }
}

/// Never run first, then the oldest last end, ties in [`LENSES`]' order; a
/// lens that runs is skipped.
fn next(db: &Connection, s: &Settings, target: &str) -> Result<String, Stop> {
    let mut pick: Option<(String, usize, &str)> = None;
    for (i, lens) in LENSES.iter().enumerate() {
        let (running, last): (i64, String) = db
            .query_row(
                "SELECT
                   (SELECT count(*) FROM audits WHERE industry = ?1 AND target = ?2
                      AND lens = ?3 AND status = 'running'),
                   coalesce((SELECT max(ended_at) FROM audits WHERE industry = ?1 AND target = ?2
                      AND lens = ?3 AND status = 'done'), '0')",
                params![s.industry, target, lens],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(Stop::sql)?;
        if running > 0 {
            continue;
        }
        if pick.as_ref().is_none_or(|(l, j, _)| (&last, i) < (l, *j)) {
            pick = Some((last, i, lens));
        }
    }
    match pick {
        Some((_, _, lens)) => Ok(format!("{lens}\n")),
        None => Err(Stop::failed(format!("every lens of {target} is running"))),
    }
}

/// Begins one, unless one of that lens (or a patrol of that repository)
/// already runs in the industry: the check and the row in one write.
fn start(
    db: &Connection,
    s: &Settings,
    target: &str,
    lens: &str,
    rev: &str,
) -> Result<String, Stop> {
    db.execute_batch("BEGIN IMMEDIATE").map_err(Stop::sql)?;
    let added = db
        .execute(
            &format!(
                "INSERT INTO audits (at, industry, factory, target, lens, rev)
                 SELECT {NOW}, ?1, ?2, ?3, ?4, ?5
                 WHERE NOT EXISTS (SELECT 1 FROM audits WHERE industry = ?1 AND target = ?3
                   AND lens = ?4 AND status = 'running')"
            ),
            params![s.industry, s.factory, target, lens, rev],
        )
        .and_then(|n| db.execute_batch("COMMIT").map(|()| n));
    let added = match added {
        Ok(n) => n,
        Err(e) => {
            let _ = db.execute_batch("ROLLBACK");
            return Err(Stop::sql(e));
        }
    };
    if added == 1 {
        return Ok(format!("{}\n", db.last_insert_rowid()));
    }
    Err(Stop::failed(if lens == "patrol" {
        format!("a patrol of {target} is running already")
    } else {
        format!("a {lens} audit of {target} is running already")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_lens_audit_takes_a_word_and_a_patrol_a_repository() {
        assert!(parse(&v(&["start", "comp-a", "security", "abc"])).is_ok());
        assert!(parse(&v(&["start", "o/tools", "patrol", "2026-11-08T12:00:00Z"])).is_ok());
        assert_eq!(
            parse(&v(&["start", "comp-a", "speed", "abc"]))
                .unwrap_err()
                .why,
            "millwright: not a lens: speed (security error-handling type-safety performance architecture simplicity)"
        );
        assert_eq!(
            parse(&v(&["start", "Comp A", "security", "abc"]))
                .unwrap_err()
                .why,
            "millwright: not a target: Comp A"
        );
        assert_eq!(
            parse(&v(&["start", "comp-a", "patrol", "d"]))
                .unwrap_err()
                .code,
            64
        );
        assert_eq!(
            parse(&v(&["start", "o/tools", "security", "abc"]))
                .unwrap_err()
                .code,
            64
        );
        assert_eq!(
            parse(&v(&["start", "comp-a", "security", ""])),
            Err(Stop::usage())
        );
        assert_eq!(parse(&v(&["next"])).unwrap_err().code, 64);
    }

    #[test]
    fn end_takes_done_or_abandoned_and_list_either_target() {
        assert_eq!(
            parse(&v(&["end", "1", "finished"])).unwrap_err().why,
            "millwright: not an end: finished"
        );
        assert!(parse(&v(&["end", "1", "abandoned"])).is_ok());
        assert!(parse(&v(&["list", "o/tools"])).is_ok());
        assert!(parse(&v(&["list", "comp-a"])).is_ok());
        assert_eq!(parse(&v(&["list", "Comp"])).unwrap_err().code, 64);
        assert_eq!(
            parse(&v(&["list"])),
            Ok(Audit::List {
                target: None,
                bound: Bound::Newest(20)
            })
        );
        assert_eq!(
            parse(&v(&["list", "--all", "comp-a"])),
            Ok(Audit::List {
                target: Some("comp-a".into()),
                bound: Bound::All
            })
        );
        assert_eq!(parse(&v(&["list", "a", "b"])), Err(Stop::usage()));
    }

    #[test]
    fn a_repository_is_two_parts() {
        assert!(repository("o/tools"));
        for bad in ["tools", "o/", "/t", "o/t/x", "o t/x"] {
            assert!(!repository(bad), "{bad}");
        }
    }
}
