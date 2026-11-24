//! `ask`: a decision only the owner can make, which holds its issue until it
//! is answered.
//!
//! `open` and `stale` print one ask a line, its five fields (id, time,
//! issue, question, options) a tab apart, so the workshop reads a row back
//! whole: it asks `open --all`, since the default is the newest few, cut. A
//! tab is refused at `add` for that reason; a '|' is free, being only the
//! options' separator.
//!
//! Those rows are only the asks still live (#1287): before it prints, each
//! reads its asks' issues and named pull requests on GitHub, and an ask
//! whose issue closed or whose pull request merged is named on a line of its
//! own instead of shown. An ask that could not be read is named the same
//! way and the verb exits 1, so a read that failed never shows a dead row as
//! live. `add` reads the same before it records, and refuses an ask on a
//! closed issue. [`super::subject`] decides; this module reads and prints.

use rusqlite::{Connection, OptionalExtension, params};

use super::db::NOW;
use super::subject::{self, Admit, Settled, Standing, Subjects};
use super::{Bound, Settings, Stop, last_first, lines, more_line, num, rows, slot};

#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    Add {
        issue: i64,
        question: String,
        options: String,
        /// The pull request the ask is about, whose merge retires it.
        pr: Option<i64>,
    },
    Open(Bound),
    Stale,
    Answer {
        id: i64,
        answer: String,
    },
    /// The same decision asked better: the ask stays open (#1098).
    Restate {
        id: i64,
        question: String,
        options: String,
    },
}

/// Refuses a tab in any stored field: it separates the fields of a row.
fn no_tab(issue: &str, fields: &[&str]) -> Result<(), Stop> {
    if fields.iter().any(|f| f.contains('\t')) {
        return Err(Stop::bad(format!(
            "an issue, a question or an option may not hold a tab: issue {issue}"
        )));
    }
    Ok(())
}

/// Reads what follows `ask`.
pub fn parse(args: &[String]) -> Result<Ask, Stop> {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    match arg(0) {
        "add" => {
            let mut pr = None;
            let mut words = Vec::new();
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                if a == "--pr" {
                    let v = it.next().map_or("", String::as_str);
                    if pr.replace(slot("ask add", "pr", v)?).is_some() {
                        return Err(Stop::bad("ask add: --pr once"));
                    }
                } else {
                    words.push(a.as_str());
                }
            }
            if words.len() < 2 {
                return Err(Stop::usage());
            }
            let issue = num(words[0])?;
            let options = words.get(2).copied().unwrap_or("");
            // Every stored field is refused, not just the two arguments.
            no_tab(words[0], &[words[0], words[1], options])?;
            Ok(Ask::Add {
                issue,
                question: words[1].into(),
                options: options.into(),
                pr,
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
            let id = num(arg(1))?;
            if let Some(why) = asks_back(arg(2)) {
                return Err(Stop::bad(format!(
                    "ask answer {id}: {why}, so it is not the owner's answer. Restate the ask with `mw-mem ask restate {id} <question> [options]`; it stays open"
                )));
            }
            Ok(Ask::Answer {
                id,
                answer: arg(2).into(),
            })
        }
        "restate" => {
            if args.len() < 3 {
                return Err(Stop::usage());
            }
            let id = num(arg(1))?;
            no_tab(arg(1), &[arg(2), arg(3)])?;
            Ok(Ask::Restate {
                id,
                question: arg(2).into(),
                options: arg(3).into(),
            })
        }
        _ => Err(Stop::usage()),
    }
}

/// Why `answer` reads as the question asked again rather than answered
/// (#1098), or `None`. A restatement that was stored as an answer took the
/// ask off the deck while the owner had decided nothing.
fn asks_back(answer: &str) -> Option<&'static str> {
    let a = answer.trim();
    if a.ends_with('?') {
        Some("the answer ends in a question")
    } else if a.contains(" | ") {
        Some("the answer is a list of choices")
    } else if a.to_lowercase().starts_with("restate") {
        Some("the answer is a restatement")
    } else {
        None
    }
}

/// MW_REPO, the repository an ask's numbers are of. `mw_load` requires it;
/// without it nothing can say whether an ask is live, so the verb stops.
fn repo(s: &Settings) -> Result<&str, Stop> {
    s.repo.as_deref().ok_or_else(|| {
        Stop::setting("MW_REPO is not set; an ask's issue is read on GitHub before it is shown")
    })
}

pub fn run(
    db: &Connection,
    s: &Settings,
    gh: &dyn Subjects,
    ask: Ask,
    err: &mut dyn std::io::Write,
) -> Result<String, Stop> {
    match ask {
        Ask::Add {
            issue,
            question,
            options,
            pr,
        } => {
            let repo = repo(s)?;
            let subject = u64::try_from(issue).unwrap_or(0);
            let pull = pr.and_then(|p| u64::try_from(p).ok());
            let mut numbers: Vec<u64> = [subject].into_iter().filter(|n| *n > 0).collect();
            numbers.extend(pull);
            let read = if numbers.is_empty() {
                Vec::new()
            } else {
                gh.subjects(repo, &numbers)
            };
            let warn = match subject::admit(subject, pull, &read) {
                Admit::No(why) => {
                    return Err(Stop::failed(format!("ask add: {why}; nothing recorded")));
                }
                Admit::Warn(why) => Some(why),
                Admit::Yes => None,
            };
            db.execute(
                &format!(
                    "INSERT INTO asks (at, industry, factory, issue, question, options, pr)
                     VALUES ({NOW}, ?1, ?2, ?3, ?4, ?5, ?6)"
                ),
                params![s.industry, s.factory, issue, question, options, pr],
            )
            .map_err(Stop::sql)?;
            if let Some(why) = warn {
                let _ = writeln!(err, "millwright: ask add: {why}");
            }
            Ok(format!("{}\n", db.last_insert_rowid()))
        }
        Ask::Open(bound) => {
            let repo = repo(s)?;
            let sorted = sort(open_rows(db, s, "")?, repo, gh);
            let order = last_first(sorted.live.len());
            let (kept, left) = bound.apply(sorted.live.clone(), &order, &[3, 4]);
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
            let out = lines(&kept, "\t")
                + &sorted.notes.concat()
                + &more_line(left.len(), "ask open", &about);
            sorted.result(out)
        }
        Ask::Stale => {
            let repo = repo(s)?;
            let sorted = sort(stale_rows(db, s)?, repo, gh);
            let settled = settled(db, s)?;
            let numbers: Vec<u64> = settled.iter().map(|a| a.issue).collect();
            let read = if numbers.is_empty() {
                Vec::new()
            } else {
                gh.subjects(repo, &numbers)
            };
            let waits: String = settled
                .iter()
                .filter_map(|a| subject::unasked(a, &subject::find(&read, a.issue)))
                .map(|w| format!("({w})\n"))
                .collect();
            sorted.result(lines(&sorted.live, "\t") + &sorted.notes.concat() + &waits)
        }
        Ask::Answer { id, answer } => {
            mine(db, s, id)?;
            db.execute(
                &format!("UPDATE asks SET answer = ?1, answered_at = {NOW} WHERE id = ?2"),
                params![answer, id],
            )
            .map_err(Stop::sql)?;
            Ok(String::new())
        }
        Ask::Restate {
            id,
            question,
            options,
        } => {
            if mine(db, s, id)?.is_some() {
                return Err(Stop::failed(format!(
                    "ask {id} is answered; a decision asked again is a new ask (`mw-mem ask add`)"
                )));
            }
            db.execute(
                &format!(
                    "UPDATE asks SET question = ?1, options = ?2, restated_at = {NOW} WHERE id = ?3"
                ),
                params![question, options, id],
            )
            .map_err(Stop::sql)?;
            Ok(String::new())
        }
    }
}

/// The ask `id` of this factory: its answer, if it has one. No such ask is
/// a failure.
fn mine(db: &Connection, s: &Settings, id: i64) -> Result<Option<String>, Stop> {
    db.query_row(
        "SELECT answer FROM asks WHERE id = ?1 AND industry = ?2 AND factory = ?3",
        params![id, s.industry, s.factory],
        |r| r.get::<_, Option<String>>(0),
    )
    .optional()
    .map_err(Stop::sql)?
    .ok_or_else(|| Stop::failed(format!("no ask {id} for {}", s.factory)))
}

/// Open asks split by what GitHub says of them.
struct Sorted {
    /// The rows still live, five fields each.
    live: Vec<Vec<String>>,
    /// A line for each ask left out, saying why.
    notes: Vec<String>,
    /// How many of those were not read.
    unread: usize,
}

impl Sorted {
    /// What the verb prints; exit 1 when an ask was not read, with the
    /// listing still printed, so the pass sees both.
    fn result(&self, out: String) -> Result<String, Stop> {
        if self.unread == 0 {
            return Ok(out);
        }
        let mut stop = Stop::failed(format!(
            "{} of the asks could not be read on GitHub, so they are named, not shown as live",
            self.unread
        ));
        stop.out = out;
        Err(stop)
    }
}

/// Reads every row's issue and pull request in one go, and sorts the rows.
/// Rows come as [`open_rows`] gives them: the five printed fields, then the
/// pull request.
fn sort(rows: Vec<Vec<String>>, repo: &str, gh: &dyn Subjects) -> Sorted {
    let number = |c: &str| c.parse::<u64>().ok();
    let mut numbers: Vec<u64> = rows
        .iter()
        .flat_map(|r| [number(&r[2]), number(&r[5])])
        .flatten()
        .filter(|n| *n > 0)
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    let read = if numbers.is_empty() {
        Vec::new()
    } else {
        gh.subjects(repo, &numbers)
    };
    let mut sorted = Sorted {
        live: Vec::new(),
        notes: Vec::new(),
        unread: 0,
    };
    for mut r in rows {
        let (id, issue) = (r[0].clone(), r[2].clone());
        match subject::standing(number(&issue).unwrap_or(0), number(&r[5]), &read) {
            Standing::Live => {
                r.truncate(5);
                sorted.live.push(r);
            }
            Standing::Retired(why) => sorted.notes.push(format!(
                "(not shown: ask {id} on #{issue} is retired, {why}; settle it with `mw-mem ask answer {id} \"retired: {why}\"`)\n"
            )),
            Standing::Unread(why) => {
                sorted.unread += 1;
                sorted.notes.push(format!(
                    "(not shown: ask {id} on #{issue} was not read, so it is not known to be live, and it still holds #{issue}: {why})\n"
                ));
            }
        }
    }
    sorted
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

fn older(column: &str, s: &Settings) -> String {
    format!(
        "{column} < strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-{} hours')",
        s.stale_hours
    )
}

fn stale_rows(db: &Connection, s: &Settings) -> Result<Vec<Vec<String>>, Stop> {
    open_rows(db, s, &format!("AND {}", older("at", s)))
}

/// This factory's unanswered asks, with `more` added to the test: the five
/// fields `open` prints, then the pull request, empty when none is named.
fn open_rows(db: &Connection, s: &Settings, more: &str) -> Result<Vec<Vec<String>>, Stop> {
    rows(
        db,
        &format!(
            "SELECT id, substr(at, 1, 16), issue, question, options, pr
             FROM asks WHERE industry = ?1 AND factory = ?2 AND answer IS NULL {more} ORDER BY id"
        ),
        params![s.industry, s.factory],
    )
}

/// The last ask of each issue of this factory, where it is answered, longer
/// ago than MW_STALE_HOURS, and no ask on the issue is open (#1262).
fn settled(db: &Connection, s: &Settings) -> Result<Vec<Settled>, Stop> {
    let found = rows(
        db,
        &format!(
            "SELECT a.id, a.issue, a.answered_at, a.answer FROM asks a
             WHERE a.industry = ?1 AND a.factory = ?2 AND a.issue > 0
               AND a.answer IS NOT NULL AND {}
               AND a.id = (SELECT max(b.id) FROM asks b
                 WHERE b.industry = a.industry AND b.factory = a.factory AND b.issue = a.issue)
               AND NOT EXISTS (SELECT 1 FROM asks c
                 WHERE c.industry = a.industry AND c.factory = a.factory AND c.issue = a.issue
                   AND c.answer IS NULL)
             ORDER BY a.id",
            older("a.answered_at", s)
        ),
        params![s.industry, s.factory],
    )?;
    Ok(found
        .into_iter()
        .filter_map(|r| {
            Some(Settled {
                id: r[0].parse().ok()?,
                issue: r[1].parse().ok()?,
                answered_at: r[2].clone(),
                answer: r[3].clone(),
            })
        })
        .collect())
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
                options: String::new(),
                pr: None,
            })
        );
    }

    #[test]
    fn add_takes_the_pull_request_it_is_about() {
        assert_eq!(
            parse(&v(&["add", "12", "q?", "a | b", "--pr", "40"])),
            Ok(Ask::Add {
                issue: 12,
                question: "q?".into(),
                options: "a | b".into(),
                pr: Some(40),
            })
        );
        assert!(matches!(
            parse(&v(&["add", "--pr", "40", "12", "q?"])),
            Ok(Ask::Add { pr: Some(40), .. })
        ));
        assert_eq!(
            parse(&v(&["add", "12", "q?", "--pr", "x"]))
                .unwrap_err()
                .why,
            "millwright: ask add: <pr> wants an integer, not 'x'"
        );
        assert_eq!(
            parse(&v(&["add", "12", "q?", "--pr"])).unwrap_err().code,
            64
        );
        assert_eq!(
            parse(&v(&["add", "12", "q?", "--pr", "1", "--pr", "2"]))
                .unwrap_err()
                .code,
            64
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

    #[test]
    fn an_answer_that_asks_back_is_refused() {
        for back in [
            "Restated with this pass's reading, case 488: merge, restart or leave?",
            "Merge now | Restart | Leave it",
            "restated: same three choices",
            "Which one?  ",
        ] {
            let stop = parse(&v(&["answer", "88", back])).unwrap_err();
            assert_eq!(stop.code, 64, "{back}");
            assert!(stop.why.contains("mw-mem ask restate 88"), "{}", stop.why);
        }
        for real in [
            "Merge now",
            "Leave it (owner, 2026-11-02)",
            "retired: issue #4 is CLOSED",
            "Rust? No: bash",
            "a|b",
        ] {
            assert!(parse(&v(&["answer", "88", real])).is_ok(), "{real}");
        }
    }

    #[test]
    fn restate_takes_an_id_a_question_and_options() {
        assert_eq!(
            parse(&v(&["restate", "7", "Merge or wait?", "Merge | Wait"])),
            Ok(Ask::Restate {
                id: 7,
                question: "Merge or wait?".into(),
                options: "Merge | Wait".into()
            })
        );
        assert_eq!(parse(&v(&["restate", "7"])), Err(Stop::usage()));
        assert_eq!(parse(&v(&["restate", "x", "q"])).unwrap_err().code, 64);
        assert_eq!(parse(&v(&["restate", "7", "a\tb"])).unwrap_err().code, 64);
    }
}
