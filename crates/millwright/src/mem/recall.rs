//! `recall` and `export`: what the memory holds for a pass, and the lessons
//! as markdown to fold into the skill.
//!
//! Recall keeps the script's order and bounds: the settings read, then at
//! most 30 lessons (factory, trait, industry, global; adopted first, then
//! the most seen), then for a signal at most 15 past cases (this industry
//! first) and 15 action and outcome counts. An issue's cases are at most 30.

use rusqlite::Connection;

use super::{IN_SCOPE, SCOPE_NAME, Settings, Stop, holds_now, lines, num, rows, scope_params};

#[derive(Debug, PartialEq, Eq)]
pub enum Recall {
    /// Every case of one issue on this factory.
    Issue(i64),
    /// Lessons and cases for a signal, words, both or neither.
    Lessons { signal: String, words: Vec<String> },
}

/// An issue number as recall takes one: 1 to 9 digits, no leading zero.
fn issue(v: &str) -> Option<i64> {
    let ok =
        !v.starts_with('0') && (1..=9).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| v.parse().ok()).flatten()
}

/// Reads what follows `recall`. A lone issue number is an issue; anything
/// else is a signal and words, so any call reads.
pub fn parse(args: &[String]) -> Recall {
    if let [one] = args
        && let Some(n) = issue(one)
    {
        return Recall::Issue(n);
    }
    Recall::Lessons {
        signal: args.first().cloned().unwrap_or_default(),
        words: args
            .get(1)
            .map(|w| w.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default(),
    }
}

/// Reads what follows `export`: the fewest times seen, 2 unset.
pub fn parse_export(args: &[String]) -> Result<i64, Stop> {
    match args.first() {
        None => Ok(2),
        Some(m) => num(m),
    }
}

pub fn run(db: &Connection, s: &Settings, r: &Recall) -> Result<String, Stop> {
    match r {
        Recall::Issue(n) => {
            let found = rows(
                db,
                "SELECT '#' || id, at, signal, outcome, cause, action
                 FROM cases WHERE industry = ?1 AND factory = ?2 AND issue = ?3
                 ORDER BY id DESC LIMIT 30",
                rusqlite::params![s.industry, s.factory, n],
            )?;
            Ok(format!(
                "== cases of issue {n} on this factory, newest first\n{}",
                lines(&found, " | ")
            ))
        }
        Recall::Lessons { signal, words } => lessons(db, s, signal, words),
    }
}

/// Whether a case is of the signal at ?`at`, or of it with a step after a
/// colon at ?`at + 1`: a bare cap also matches the cases stored with a step,
/// verify-failed finds verify-failed:develop.
fn is_sig(signal: &str, at: usize) -> String {
    let len = signal.chars().count() + 1;
    format!("(signal = ?{at} OR substr(signal, 1, {len}) = ?{})", at + 1)
}

fn lessons(db: &Connection, s: &Settings, signal: &str, words: &[String]) -> Result<String, Stop> {
    let mut params = scope_params(s);
    let mut matched = String::from("1");
    if !signal.is_empty() || !words.is_empty() {
        matched = String::from("0");
        // A lesson matches a signal by its words or by a case it was drawn
        // from.
        if !signal.is_empty() {
            let at = params.len() + 1;
            params.push(signal.to_owned().into());
            params.push(format!("{signal}:").into());
            matched.push_str(&format!(
                " OR topic LIKE '%' || ?{at} || '%' OR rule LIKE '%' || ?{at} || '%'
                 OR id IN (SELECT lesson FROM lesson_cases JOIN cases ON cases.id = case_id
                   WHERE {})",
                is_sig(signal, at)
            ));
        }
        for w in words {
            params.push(w.clone().into());
            let i = params.len();
            matched.push_str(&format!(
                " OR topic LIKE '%' || ?{i} || '%' OR rule LIKE '%' || ?{i} || '%'
                 OR why LIKE '%' || ?{i} || '%'"
            ));
        }
    }
    let mut out =
        String::from("== settings read (a lesson written under another value is left out)\n");
    for l in &s.read_from {
        out.push_str(l);
        out.push('\n');
    }
    out.push_str("== lessons (factory, then trait, then industry, then global)\n");
    let found = rows(
        db,
        &format!(
            "SELECT '#' || id, {SCOPE_NAME}, status, 'seen ' || seen, topic, rule
             FROM lessons WHERE status != 'retired' AND {IN_SCOPE} AND {} AND ({matched})
             ORDER BY CASE scope WHEN 'factory' THEN 0 WHEN 'trait' THEN 1
                 WHEN 'industry' THEN 2 ELSE 3 END,
               status = 'adopted' DESC, seen DESC LIMIT 30",
            holds_now(4)
        ),
        rusqlite::params_from_iter(&params),
    )?;
    out.push_str(&lines(&found, " | "));
    if signal.is_empty() {
        return Ok(out);
    }
    let sig = is_sig(signal, 3);
    let colon = format!("{signal}:");
    out.push_str(&format!(
        "== past cases with signal {signal} (this industry first)\n"
    ));
    let found = rows(
        db,
        &format!(
            "SELECT '#' || id, factory, 'issue ' || issue, outcome, cause, action
             FROM cases WHERE {sig}
             ORDER BY industry = ?1 DESC, factory = ?2 DESC, id DESC LIMIT 15"
        ),
        rusqlite::params![s.industry, s.factory, signal, colon],
    )?;
    out.push_str(&lines(&found, " | "));
    out.push_str(&format!("== how each action ended for {signal}\n"));
    let sig = is_sig(signal, 1);
    let found = rows(
        db,
        &format!(
            "SELECT action, outcome, count(*) FROM cases
             WHERE {sig} AND outcome != 'pending'
             GROUP BY action, outcome ORDER BY count(*) DESC LIMIT 15"
        ),
        rusqlite::params![signal, colon],
    )?;
    out.push_str(&lines(&found, " | "));
    Ok(out)
}

/// The lessons in scope that hold now and were seen `min` times or more, a
/// markdown line each.
pub fn export(db: &Connection, s: &Settings, min: i64) -> Result<String, Stop> {
    let mut params = scope_params(s);
    params.push(min.into());
    let found = rows(
        db,
        &format!(
            "SELECT '- **' || topic || '** (' || {SCOPE_NAME} ||
                coalesce(' ' || industry, '') || coalesce('/' || factory, '') ||
                ', seen ' || seen || ', ' || status || '): ' || rule || ' Why: ' || why
             FROM lessons WHERE status != 'retired' AND seen >= ?{} AND {IN_SCOPE} AND {}
             ORDER BY scope, topic",
            params.len(),
            holds_now(4)
        ),
        rusqlite::params_from_iter(&params),
    )?;
    Ok(lines(&found, ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_lone_issue_number_is_an_issue() {
        assert_eq!(parse(&v(&["12"])), Recall::Issue(12));
        for not in [&["012"][..], &["1234567890"], &["12", "x"], &["cap-a"]] {
            assert!(matches!(parse(&v(not)), Recall::Lessons { .. }), "{not:?}");
        }
        assert_eq!(
            parse(&v(&["", "two  words"])),
            Recall::Lessons {
                signal: String::new(),
                words: v(&["two", "words"])
            }
        );
    }

    #[test]
    fn export_takes_a_number_and_defaults_to_two() {
        assert_eq!(parse_export(&[]), Ok(2));
        assert_eq!(parse_export(&v(&["5"])), Ok(5));
        assert_eq!(parse_export(&v(&["x"])).unwrap_err().code, 64);
    }
}
