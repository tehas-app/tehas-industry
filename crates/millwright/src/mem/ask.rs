//! `ask`: a decision only the owner can make, which holds its issue until it
//! is answered.
//!
//! `open` and `stale` print one ask a line, its five fields (id, time,
//! issue, question, options) a tab apart, so the workshop reads a row back
//! whole: it asks `open --all`, since the default is the newest few, cut. A tab is refused at `add` for that reason; a '|' is free, being
//! only the options' separator.

use rusqlite::{Connection, OptionalExtension, params};

use super::db::NOW;
use super::{Bound, Settings, Stop, last_first, lines, more_line, num, rows};

#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    Add {
        issue: i64,
        question: String,
        options: String,
    },
    Open(Bound),
    Stale,
    Answer {
        id: i64,
        answer: String,
    },
}

/// Reads what follows `ask`.
pub fn parse(args: &[String]) -> Result<Ask, Stop> {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    match arg(0) {
        "add" => {
            if args.len() < 3 {
                return Err(Stop::usage());
            }
            let issue = num(arg(1))?;
            // Every stored field is refused, not just the two arguments.
            if [arg(1), arg(2), arg(3)].iter().any(|f| f.contains('\t')) {
                return Err(Stop::bad(format!(
                    "an issue, a question or an option may not hold a tab: issue {}",
                    arg(1)
                )));
            }
            Ok(Ask::Add {
                issue,
                question: arg(2).into(),
                options: arg(3).into(),
            })
        }
        "open" => match Bound::parse(&args[1..])? {
            (b, rest) if rest.is_empty() => Ok(Ask::Open(b)),
            _ => Err(Stop::usage()),
        },
        "stale" => Ok(Ask::Stale),
        "answer" => {
            if args.len() < 3 {
                return Err(Stop::usage());
            }
            Ok(Ask::Answer {
                id: num(arg(1))?,
                answer: arg(2).into(),
            })
        }
        _ => Err(Stop::usage()),
    }
}

pub fn run(db: &Connection, s: &Settings, ask: Ask) -> Result<String, Stop> {
    match ask {
        Ask::Add {
            issue,
            question,
            options,
        } => {
            db.execute(
                &format!(
                    "INSERT INTO asks (at, industry, factory, issue, question, options)
                     VALUES ({NOW}, ?1, ?2, ?3, ?4, ?5)"
                ),
                params![s.industry, s.factory, issue, question, options],
            )
            .map_err(Stop::sql)?;
            Ok(format!("{}\n", db.last_insert_rowid()))
        }
        Ask::Open(bound) => {
            let found = open_rows(db, s, "")?;
            let order = last_first(found.len());
            let (kept, left) = bound.apply(found, &order, &[3, 4]);
            // An open ask holds its issue, so the issues left out are named:
            // a pass must not requeue them, whatever it did not read.
            let mut held: Vec<i64> = left.iter().filter_map(|r| r[2].parse().ok()).collect();
            held.sort_unstable();
            held.dedup();
            let about = if held.is_empty() {
                String::new()
            } else {
                let list: Vec<String> = held.iter().map(|n| format!("#{n}")).collect();
                format!(", holding {}", list.join(" "))
            };
            Ok(lines(&kept, "\t") + &more_line(left.len(), "ask open", &about))
        }
        Ask::Stale => stale_rows(db, s).map(|found| lines(&found, "\t")),
        Ask::Answer { id, answer } => {
            let mine: Option<i64> = db
                .query_row(
                    "SELECT id FROM asks WHERE id = ?1 AND industry = ?2 AND factory = ?3",
                    params![id, s.industry, s.factory],
                    |r| r.get(0),
                )
                .optional()
                .map_err(Stop::sql)?;
            if mine.is_none() {
                return Err(Stop::failed(format!("no ask {id} for {}", s.factory)));
            }
            db.execute(
                &format!("UPDATE asks SET answer = ?1, answered_at = {NOW} WHERE id = ?2"),
                params![answer, id],
            )
            .map_err(Stop::sql)?;
            Ok(String::new())
        }
    }
}

/// The issues this factory's unanswered asks hold, every one, in the order
/// `open --all` lists them.
pub fn open_issues(db: &Connection, s: &Settings) -> Result<Vec<String>, Stop> {
    Ok(open_rows(db, s, "")?
        .into_iter()
        .map(|mut r| r.swap_remove(2))
        .collect())
}

/// The ids of the unanswered asks older than MW_STALE_HOURS, as `stale`
/// lists them.
pub fn stale_ids(db: &Connection, s: &Settings) -> Result<Vec<String>, Stop> {
    Ok(stale_rows(db, s)?
        .into_iter()
        .map(|mut r| r.swap_remove(0))
        .collect())
}

fn stale_rows(db: &Connection, s: &Settings) -> Result<Vec<Vec<String>>, Stop> {
    open_rows(
        db,
        s,
        &format!(
            "AND at < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{} hours')",
            s.stale_hours
        ),
    )
}

/// This factory's unanswered asks, with `more` added to the test.
fn open_rows(db: &Connection, s: &Settings, more: &str) -> Result<Vec<Vec<String>>, Stop> {
    rows(
        db,
        &format!(
            "SELECT id, substr(at, 1, 16), issue, question, options
             FROM asks WHERE industry = ?1 AND factory = ?2 AND answer IS NULL {more} ORDER BY id"
        ),
        params![s.industry, s.factory],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn add_refuses_a_tab_in_any_field() {
        assert_eq!(parse(&v(&["add", "12", "a\tb?"])).unwrap_err().code, 64);
        assert_eq!(
            parse(&v(&["add", "12", "q", "x\ty"])).unwrap_err().why,
            "millwright: an issue, a question or an option may not hold a tab: issue 12"
        );
        assert_eq!(
            parse(&v(&["add", "12", "a | b?"])),
            Ok(Ask::Add {
                issue: 12,
                question: "a | b?".into(),
                options: String::new()
            })
        );
    }

    #[test]
    fn answer_wants_an_id_and_an_answer() {
        assert_eq!(parse(&v(&["answer", "3"])), Err(Stop::usage()));
        assert_eq!(parse(&v(&["answer", "x", "y"])).unwrap_err().code, 64);
        assert_eq!(parse(&v(&["nosuch"])), Err(Stop::usage()));
        assert_eq!(
            parse(&v(&["open", "--limit", "5"])),
            Ok(Ask::Open(Bound::Newest(5)))
        );
        assert_eq!(
            parse(&v(&["open", "--all", "--limit", "5"]))
                .unwrap_err()
                .code,
            64
        );
    }
}
