//! `act`, `observe` and `observed`: a change the millwright made, one short
//! line each, and measurements worth comparing later.

use rusqlite::{Connection, params};

use super::db::NOW;
use super::{Settings, Stop, lines, num, rows};

#[derive(Debug, PartialEq, Eq)]
pub enum Log {
    Act {
        issue: i64,
        verb: String,
        detail: String,
    },
    Observe {
        key: String,
        value: String,
    },
    Observed {
        key: String,
        n: i64,
    },
}

/// Reads what follows `act`, `observe` or `observed`, which `verb` names.
pub fn parse(verb: &str, args: &[String]) -> Result<Log, Stop> {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    match verb {
        "act" if args.len() >= 3 => Ok(Log::Act {
            issue: num(arg(0))?,
            verb: arg(1).into(),
            detail: arg(2).into(),
        }),
        "observe" if args.len() >= 2 => Ok(Log::Observe {
            key: arg(0).into(),
            value: arg(1).into(),
        }),
        "observed" if !args.is_empty() => Ok(Log::Observed {
            key: arg(0).into(),
            n: match arg(1) {
                "" => 1,
                n => num(n)?,
            },
        }),
        _ => Err(Stop::usage()),
    }
}

pub fn run(db: &Connection, s: &Settings, log: Log) -> Result<String, Stop> {
    match log {
        Log::Act {
            issue,
            verb,
            detail,
        } => {
            db.execute(
                &format!(
                    "INSERT INTO actions (at, industry, factory, issue, verb, detail, skills)
                     VALUES ({NOW}, ?1, ?2, ?3, ?4, ?5, ?6)"
                ),
                params![s.industry, s.factory, issue, verb, detail, s.skills()],
            )
            .map_err(Stop::sql)?;
            let found = rows(
                db,
                "SELECT 'acted', at, '#' || issue, verb, detail FROM actions WHERE rowid = ?1",
                [db.last_insert_rowid()],
            )?;
            Ok(lines(&found, " "))
        }
        Log::Observe { key, value } => {
            observe(db, s, &key, &value)?;
            Ok(String::new())
        }
        Log::Observed { key, n } => {
            let found = rows(
                db,
                "SELECT at, value FROM observations
                 WHERE industry = ?1 AND factory = ?2 AND key = ?3 ORDER BY rowid DESC LIMIT ?4",
                params![s.industry, s.factory, key, n],
            )?;
            Ok(lines(&found, " "))
        }
    }
}

/// Records one measurement of this factory under `key`.
pub fn observe(db: &Connection, s: &Settings, key: &str, value: &str) -> Result<(), Stop> {
    db.execute(
        &format!("INSERT INTO observations VALUES ({NOW}, ?1, ?2, ?3, ?4)"),
        params![s.industry, s.factory, key, value],
    )
    .map_err(Stop::sql)?;
    Ok(())
}

/// The value last recorded for this factory under `key`, if any.
pub fn last(db: &Connection, s: &Settings, key: &str) -> Result<Option<String>, Stop> {
    let found = rows(
        db,
        "SELECT value FROM observations
         WHERE industry = ?1 AND factory = ?2 AND key = ?3 ORDER BY rowid DESC LIMIT 1",
        params![s.industry, s.factory, key],
    )?;
    Ok(found.into_iter().next().and_then(|mut r| r.pop()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn each_wants_its_arguments() {
        assert_eq!(parse("act", &v(&["12", "label"])), Err(Stop::usage()));
        assert_eq!(parse("act", &v(&["x", "label", "y"])).unwrap_err().code, 64);
        assert_eq!(parse("observe", &v(&["k"])), Err(Stop::usage()));
        assert_eq!(parse("observed", &[]), Err(Stop::usage()));
        assert_eq!(
            parse("observed", &v(&["k"])),
            Ok(Log::Observed {
                key: "k".into(),
                n: 1
            })
        );
        assert_eq!(parse("observed", &v(&["k", "x"])).unwrap_err().code, 64);
    }
}
