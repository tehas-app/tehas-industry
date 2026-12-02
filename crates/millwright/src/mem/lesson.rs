//! `lesson`: the rules the millwright drew from its cases, scoped to the
//! world, an industry, a factory or a trait, and kept honest about the
//! settings they rest on.

use rusqlite::{Connection, OptionalExtension, params};

use super::db::NOW;
use super::{LESSON_SETTINGS, Settings, Stop, num};

#[derive(Debug, PartialEq, Eq)]
pub enum Lesson {
    Add(Add),
    Seen { lesson: String, case: Option<i64> },
    Set { id: i64, status: Status },
    Stale { days: i64 },
    Keep { id: i64 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Candidate,
    Adopted,
    Retired { who: String, evidence: String },
}

#[derive(Debug, PartialEq, Eq)]
pub struct Add {
    /// The setting it is written under, by key: its value is read in
    /// [`run`], never named by the caller.
    pub under: Option<&'static str>,
    pub source: Option<String>,
    pub scope: Scope,
    pub topic: String,
    pub rule: String,
    pub why: String,
    pub case: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Scope {
    Global,
    Industry,
    Factory,
    Trait(String),
}

/// `<file>:<KEY>`: a settings file and the key read in it.
fn settings_read(source: &str) -> bool {
    let Some((file, key)) = source.rsplit_once(':') else {
        return false;
    };
    let mut k = key.bytes();
    !file.is_empty()
        && !file.contains(':')
        && !file.chars().any(char::is_whitespace)
        && k.next().is_some_and(|b| b.is_ascii_uppercase())
        && k.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

/// Whether the text names a setting: MW_ or TEHAS_ before a capital.
fn names_setting(text: &str) -> bool {
    [crate::environment::OURS, "TEHAS_"].iter().any(|p| {
        text.match_indices(p).any(|(i, _)| {
            text.as_bytes()
                .get(i + p.len())
                .is_some_and(u8::is_ascii_uppercase)
        })
    })
}

fn parse_add(mut args: &[String]) -> Result<Add, Stop> {
    let (mut under, mut source) = (String::new(), String::new());
    loop {
        match args {
            [flag, value, rest @ ..] if flag == "--under" => {
                under = value.clone();
                args = rest;
            }
            [flag, value, rest @ ..] if flag == "--source" => {
                source = value.clone();
                args = rest;
            }
            [flag] if flag == "--under" || flag == "--source" => return Err(Stop::usage()),
            _ => break,
        }
    }
    if args.len() < 4 {
        return Err(Stop::usage());
    }
    let under = if under.is_empty() {
        None
    } else {
        let keys: Vec<&str> = LESSON_SETTINGS.iter().map(|(k, ..)| *k).collect();
        Some(*keys.iter().find(|k| **k == under).ok_or_else(|| {
            Stop::bad(format!(
                "--under takes one of {}, not {under}",
                keys.join(", ")
            ))
        })?)
    };
    let (topic, rule, why) = (&args[1], &args[2], &args[3]);
    if under.is_some() || names_setting(&format!("{topic} {rule} {why}")) {
        if !settings_read(&source) {
            return Err(Stop::bad(
                "a lesson that names a setting or is --under one needs --source <file>:<KEY>, the settings read it rests on; behaviour (who wrote a label, what a bot did) is not a source",
            ));
        }
    } else if !source.is_empty() && source != "observed" && !settings_read(&source) {
        return Err(Stop::bad(format!(
            "--source is <file>:<KEY> or observed, not {source}"
        )));
    }
    let scope = match args[0].as_str() {
        "global" => Scope::Global,
        "industry" => Scope::Industry,
        "factory" => Scope::Factory,
        s => match s.strip_prefix("trait:") {
            Some(t) if super::trait_ok(t) => Scope::Trait(t.into()),
            Some(t) => return Err(Stop::bad(format!("not a trait in traits/README.md: {t}"))),
            None => return Err(Stop::usage()),
        },
    };
    let case = match args.get(4).map(String::as_str) {
        None | Some("") => None,
        Some(c) => Some(num(c)?),
    };
    Ok(Add {
        under,
        source: Some(source).filter(|s| !s.is_empty()),
        scope,
        topic: topic.clone(),
        rule: rule.clone(),
        why: why.clone(),
        case,
    })
}

/// Reads what follows `lesson`.
pub fn parse(args: &[String]) -> Result<Lesson, Stop> {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    let at_least = |n: usize| {
        if args.len() < n {
            Err(Stop::usage())
        } else {
            Ok(())
        }
    };
    match arg(0) {
        "add" => Ok(Lesson::Add(parse_add(&args[1..])?)),
        "seen" => {
            at_least(2)?;
            Ok(Lesson::Seen {
                lesson: arg(1).into(),
                case: match arg(2) {
                    "" => None,
                    c => Some(num(c)?),
                },
            })
        }
        "set" => {
            at_least(3)?;
            let id = num(arg(1))?;
            let status = match arg(2) {
                "candidate" => Status::Candidate,
                "adopted" => Status::Adopted,
                "retired" if arg(3).is_empty() || arg(4).is_empty() => {
                    return Err(Stop::bad("lesson set <id> retired <who> <evidence>"));
                }
                "retired" => Status::Retired {
                    who: arg(3).into(),
                    evidence: arg(4).into(),
                },
                _ => return Err(Stop::usage()),
            };
            Ok(Lesson::Set { id, status })
        }
        "stale" => {
            at_least(2)?;
            Ok(Lesson::Stale { days: num(arg(1))? })
        }
        "keep" => {
            at_least(2)?;
            Ok(Lesson::Keep { id: num(arg(1))? })
        }
        _ => Err(Stop::usage()),
    }
}

pub fn run(db: &Connection, s: &Settings, lesson: Lesson) -> Result<String, Stop> {
    match lesson {
        Lesson::Add(a) => add(db, s, a),
        Lesson::Seen { lesson, case } => seen(db, &lesson, case),
        Lesson::Set { id, status } => set(db, s, id, status),
        Lesson::Stale { days } => stale(db, s, days),
        Lesson::Keep { id } => {
            let changed = db
                .execute(
                    &format!(
                        "UPDATE lessons SET reviewed_at = {NOW}
                         WHERE id = ?1 AND scope = 'factory' AND industry = ?2 AND factory = ?3"
                    ),
                    params![id, s.industry, s.factory],
                )
                .map_err(Stop::sql)?;
            if changed != 1 {
                return Err(Stop::failed(format!("no lesson {id} of this factory")));
            }
            Ok(String::new())
        }
    }
}

fn add(db: &Connection, s: &Settings, a: Add) -> Result<String, Stop> {
    // The value now, never one the caller names: a lesson is written under
    // the setting as the factory has it.
    let setting = a.under.and_then(|k| {
        s.now
            .iter()
            .find(|kv| kv.split_once('=').is_some_and(|(key, _)| key == k))
            .cloned()
    });
    let (scope, industry, factory, tr) = match a.scope {
        Scope::Global => ("global", None, None, None),
        Scope::Industry => ("industry", Some(&s.industry), None, None),
        Scope::Factory => ("factory", Some(&s.industry), Some(&s.factory), None),
        Scope::Trait(t) => ("trait", None, None, Some(t)),
    };
    let tx = db.unchecked_transaction().map_err(Stop::sql)?;
    tx.execute(
        &format!(
            "INSERT INTO lessons (at, scope, industry, factory, trait, topic, rule, why, last_seen,
               setting, source)
             VALUES ({NOW}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, {NOW}, ?8, ?9)"
        ),
        params![
            scope, industry, factory, tr, a.topic, a.rule, a.why, setting, a.source
        ],
    )
    .map_err(Stop::sql)?;
    let id = tx.last_insert_rowid();
    if let Some(c) = a.case {
        tx.execute("INSERT INTO lesson_cases VALUES (?1, ?2)", params![id, c])
            .map_err(Stop::sql)?;
    }
    tx.commit().map_err(Stop::sql)?;
    Ok(format!("{id}\n"))
}

/// By topic or by id. Either way it prints the lesson it counted: a mistyped
/// id is seen at once, not found later in the counts.
fn seen(db: &Connection, lesson: &str, case: Option<i64>) -> Result<String, Stop> {
    let found: Option<i64> = match super::digits(lesson) {
        Some(id) => db.query_row("SELECT id FROM lessons WHERE id = ?1", [id], |r| r.get(0)),
        None => db.query_row(
            "SELECT id FROM lessons WHERE topic = ?1 AND status != 'retired'
             ORDER BY id DESC LIMIT 1",
            [lesson],
            |r| r.get(0),
        ),
    }
    .optional()
    .map_err(Stop::sql)?;
    let id = found.ok_or_else(|| Stop::failed(format!("no lesson {lesson}")))?;
    let tx = db.unchecked_transaction().map_err(Stop::sql)?;
    tx.execute(
        &format!("UPDATE lessons SET seen = seen + 1, last_seen = {NOW} WHERE id = ?1"),
        [id],
    )
    .map_err(Stop::sql)?;
    if let Some(c) = case {
        tx.execute(
            "INSERT OR IGNORE INTO lesson_cases VALUES (?1, ?2)",
            params![id, c],
        )
        .map_err(Stop::sql)?;
    }
    tx.commit().map_err(Stop::sql)?;
    let (topic, count): (String, i64) = db
        .query_row("SELECT topic, seen FROM lessons WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(Stop::sql)?;
    Ok(format!("seen #{id} {topic} (now {count})\n"))
}

fn set(db: &Connection, s: &Settings, id: i64, status: Status) -> Result<String, Stop> {
    let (who, evidence) = match status {
        Status::Candidate | Status::Adopted => {
            let word = if status == Status::Candidate {
                "candidate"
            } else {
                "adopted"
            };
            let changed = db
                .execute(
                    "UPDATE lessons SET status = ?1 WHERE id = ?2",
                    params![word, id],
                )
                .map_err(Stop::sql)?;
            if changed != 1 {
                return Err(Stop::failed(format!("no lesson {id}")));
            }
            return Ok(String::new());
        }
        Status::Retired { who, evidence } => (who, evidence),
    };
    // A retired rule stops steering passes, so who retired it and on what
    // evidence is kept with it and in the actions.
    let tx = db.unchecked_transaction().map_err(Stop::sql)?;
    let changed = tx
        .execute(
            &format!(
                "UPDATE lessons SET status = 'retired', retired_at = {NOW}, retired_by = ?1
                 WHERE id = ?2"
            ),
            params![who, id],
        )
        .map_err(Stop::sql)?;
    if changed != 1 {
        return Err(Stop::failed(format!("no lesson {id}")));
    }
    tx.execute(
        &format!(
            "INSERT INTO actions (at, industry, factory, issue, verb, detail, skills)
             VALUES ({NOW}, ?1, ?2, 0, 'lesson-retired', ?3, ?4)"
        ),
        params![
            s.industry,
            s.factory,
            format!("#{id} by {who}: {evidence}"),
            s.skills()
        ],
    )
    .map_err(Stop::sql)?;
    tx.commit().map_err(Stop::sql)?;
    Ok(format!("retired #{id} by {who}\n"))
}

/// This factory's own lessons neither seen nor kept in `days`, and those
/// written under a setting value the factory no longer has; and any lesson
/// in scope that names a setting with no source. Only this factory's are
/// listed for age: one factory must not retire what another, or a trait's
/// other factories, rely on. A lesson that names a setting with no source is
/// listed in every scope: inferred, it is wrong wherever it is read.
fn stale(db: &Connection, s: &Settings, days: i64) -> Result<String, Stop> {
    // ?1 industry, ?2 factory, ?3 the traits one space apart, ?4.. each
    // lesson setting as KEY=value now, then the cutoff's modifier.
    let n = LESSON_SETTINGS.len();
    let now_in = (0..n)
        .map(|i| format!("?{}", i + 4))
        .collect::<Vec<_>>()
        .join(", ");
    let now_case = LESSON_SETTINGS
        .iter()
        .enumerate()
        .map(|(i, (k, ..))| format!(" WHEN '{k}' THEN ?{}", i + 4))
        .collect::<String>();
    let cutoff = format!("strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?{})", n + 4);
    let holds_now = format!("(setting IS NULL OR setting IN ({now_in}))");
    let ours = crate::environment::OURS;
    let names_setting = format!(
        "((topic || ' ' || rule || ' ' || why) GLOB '*{ours}[A-Z]*'
        OR (topic || ' ' || rule || ' ' || why) GLOB '*TEHAS_[A-Z]*')"
    );
    let in_scope = "(scope = 'global' OR (scope = 'industry' AND industry = ?1)
        OR (scope = 'factory' AND industry = ?1 AND factory = ?2)
        OR (scope = 'trait' AND instr(' ' || ?3 || ' ', ' ' || trait || ' ') > 0))";
    let mine = "scope = 'factory' AND industry = ?1 AND factory = ?2";
    let sql = format!(
        "SELECT '#' || id, last_seen, topic, rule,
            why || CASE
              WHEN NOT {holds_now} THEN ' | written under ' || setting || ', now '
                || CASE substr(setting, 1, instr(setting, '=') - 1){now_case} ELSE 'gone' END
              WHEN source IS NULL AND {names_setting} THEN ' | names a setting with no source'
              ELSE '' END
          FROM lessons
          WHERE status != 'retired' AND (reviewed_at IS NULL OR reviewed_at < {cutoff})
            AND (({mine} AND (last_seen < {cutoff} OR NOT {holds_now}))
              OR ({in_scope} AND source IS NULL AND {names_setting}))
          ORDER BY last_seen, id LIMIT 20"
    );
    let mut values: Vec<String> = vec![s.industry.clone(), s.factory.clone(), s.case_traits()];
    values.extend(s.now.iter().cloned());
    values.push(format!("-{days} days"));
    let mut q = db.prepare(&sql).map_err(Stop::sql)?;
    let rows = q
        .query_map(rusqlite::params_from_iter(&values), |r| {
            let cell = |i| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
            Ok([cell(0)?, cell(1)?, cell(2)?, cell(3)?, cell(4)?].join(" | "))
        })
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(Stop::sql)?;
    Ok(rows.iter().map(|r| format!("{r}\n")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_source_is_a_file_and_a_key() {
        assert!(settings_read("instance.env:TEHAS_MILLWRIGHT_EPICS"));
        assert!(settings_read("a/b.env:X1_Y"));
        for bad in [
            "no colon", "a.env:x", ":KEY", "a b:KEY", "a:b:KEY", "a.env:", "observed",
        ] {
            assert!(!settings_read(bad), "{bad}");
        }
    }

    #[test]
    fn a_setting_is_named_by_its_prefix_and_a_capital() {
        assert!(names_setting("treat MW_REACH as ssh"));
        assert!(names_setting("xTEHAS_BOT"));
        assert!(!names_setting("MW_ alone"));
        assert!(!names_setting("mw_reach"));
    }

    #[test]
    fn a_lesson_that_names_a_setting_needs_a_settings_read() {
        let refused = |a: &[&str]| parse(&v(a)).unwrap_err().code;
        assert_eq!(
            refused(&["add", "factory", "t", "treat MW_REACH as ssh", "w"]),
            64
        );
        assert_eq!(
            refused(&[
                "add", "--source", "observed", "factory", "t", "MW_REACH", "w"
            ]),
            64
        );
        assert_eq!(
            refused(&["add", "--under", "MW_REACH", "factory", "t", "r", "w"]),
            64
        );
        assert_eq!(
            refused(&[
                "add",
                "--under",
                "MW_NOSUCH",
                "--source",
                "a.env:X",
                "factory",
                "t",
                "r",
                "w"
            ]),
            64
        );
        assert_eq!(
            refused(&["add", "--source", "no colon", "factory", "t", "r", "w"]),
            64
        );
        assert_eq!(refused(&["add", "trait:color=red", "t", "r", "w"]), 64);
        assert_eq!(refused(&["add", "--under"]), 64);
        assert_eq!(refused(&["add", "world", "t", "r", "w"]), 64);
        let ok = parse(&v(&[
            "add",
            "--under",
            "MW_REACH",
            "--source",
            "i.env:K",
            "trait:lang=rust",
            "t",
            "r",
            "w",
            "7",
        ]));
        assert_eq!(
            ok,
            Ok(Lesson::Add(Add {
                under: Some("MW_REACH"),
                source: Some("i.env:K".into()),
                scope: Scope::Trait("lang=rust".into()),
                topic: "t".into(),
                rule: "r".into(),
                why: "w".into(),
                case: Some(7),
            }))
        );
    }

    #[test]
    fn retiring_needs_who_and_the_evidence() {
        assert_eq!(
            parse(&v(&["set", "3", "retired", "tester"]))
                .unwrap_err()
                .why,
            "millwright: lesson set <id> retired <who> <evidence>"
        );
        assert_eq!(parse(&v(&["set", "3", "gone"])), Err(Stop::usage()));
        assert_eq!(parse(&v(&["set", "x", "adopted"])).unwrap_err().code, 64);
    }
}
