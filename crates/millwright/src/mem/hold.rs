//! `hold`: a hold on the line (#307), what it covers, who set it and what
//! lifts it. Holds belong to the industry, so every factory's session of it
//! reads the one a session recorded and a lift reaches them all. A hold
//! names its factory unless it covers all of them; issues are stored as
//! ',12,34,' so one number matches whole.
//!
//! `list` and `free` print a hold a line, its eight fields a tab apart.

use rusqlite::{Connection, params};

use super::db::NOW;
use super::{Settings, Stop, lines, num, rows};

#[derive(Debug, PartialEq, Eq)]
pub enum Hold {
    Add {
        scope: Scope,
        who: String,
        lifts_when: String,
        text: String,
    },
    Lift {
        id: i64,
        who: String,
    },
    List {
        all: bool,
    },
    /// The issue as given: it is matched as the digits it was written with.
    Free {
        issue: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    /// This factory or another of the industry, by name.
    Factory(String),
    /// Issues of this factory, stored as ',12,34,'.
    Issues(String),
}

/// `^[A-Za-z0-9][A-Za-z0-9._-]*$`
fn factory_name(n: &str) -> bool {
    let mut b = n.bytes();
    b.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && b.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
}

/// `^[0-9]+(,[0-9]+)*$`
fn issue_list(l: &str) -> bool {
    l.split(',')
        .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn parse_scope(word: &str, s: &Settings) -> Result<Scope, Stop> {
    if word == "all" {
        return Ok(Scope::All);
    }
    if word == "factory" {
        return Ok(Scope::Factory(s.factory.clone()));
    }
    if let Some(name) = word.strip_prefix("factory:") {
        if !factory_name(name) {
            return Err(Stop::bad(format!("not a factory name: {name}")));
        }
        // A hold on a mistyped name would hold nothing, so the name must be
        // a factory this machine has settings for.
        let known = name == s.factory
            || s.config_dir
                .as_ref()
                .is_some_and(|d| d.join(format!("{name}.env")).is_file());
        if !known {
            let dir = s.config_dir.as_ref().map_or_else(
                || "$HOME/.config/millwright".to_owned(),
                |d| d.display().to_string(),
            );
            return Err(Stop::bad(format!("no factory {name} in {dir}")));
        }
        return Ok(Scope::Factory(name.into()));
    }
    if let Some(list) = word.strip_prefix("issues:") {
        if !issue_list(list) {
            return Err(Stop::bad(format!("not issue numbers: {list}")));
        }
        return Ok(Scope::Issues(format!(",{list},")));
    }
    Err(Stop::bad(format!(
        "not a hold scope: {word} (all, factory, factory:<name>, issues:<n>,...)"
    )))
}

/// Reads what follows `hold`. A factory a hold names is checked against the
/// settings this machine has, so the settings come too.
pub fn parse(args: &[String], s: &Settings) -> Result<Hold, Stop> {
    let arg = |i: usize| args.get(i).map_or("", String::as_str);
    match arg(0) {
        "add" => {
            if args.len() < 5 {
                return Err(Stop::usage());
            }
            if args[1..5].iter().any(|f| f.contains(['\t', '\n'])) {
                return Err(Stop::bad("a hold may not hold a tab or a line break"));
            }
            for (i, what) in [
                (2, "a hold names who set it"),
                (3, "a hold names what lifts it"),
                (4, "a hold says what it holds"),
            ] {
                if arg(i).is_empty() {
                    return Err(Stop::bad(what));
                }
            }
            Ok(Hold::Add {
                scope: parse_scope(arg(1), s)?,
                who: arg(2).into(),
                lifts_when: arg(3).into(),
                text: arg(4).into(),
            })
        }
        "lift" => {
            if args.len() < 3 {
                return Err(Stop::usage());
            }
            let id = num(arg(1))?;
            if arg(2).is_empty() {
                return Err(Stop::bad("a lift names who lifted it"));
            }
            Ok(Hold::Lift {
                id,
                who: arg(2).into(),
            })
        }
        "list" => match arg(1) {
            "" => Ok(Hold::List { all: false }),
            "all" => Ok(Hold::List { all: true }),
            _ => Err(Stop::usage()),
        },
        "free" => {
            if args.len() < 2 {
                return Err(Stop::usage());
            }
            num(arg(1))?;
            Ok(Hold::Free {
                issue: arg(1).into(),
            })
        }
        _ => Err(Stop::usage()),
    }
}

/// The live holds that cover this factory: ?1 the industry, ?2 the factory.
const COVERS: &str = "industry = ?1 AND lifted_at IS NULL AND (scope = 'all' OR target = ?2)";

fn hold_rows(db: &Connection, test: &str, p: impl rusqlite::Params) -> Result<String, Stop> {
    let found = rows(
        db,
        &format!(
            "SELECT id, substr(at, 1, 16), scope, coalesce(target, '-'),
                coalesce(trim(issues, ','), '-'), who, lifts_when, text
             FROM holds WHERE {test} ORDER BY id"
        ),
        p,
    )?;
    Ok(lines(&found, "\t"))
}

pub fn run(db: &Connection, s: &Settings, hold: Hold) -> Result<String, Stop> {
    match hold {
        Hold::Add {
            scope,
            who,
            lifts_when,
            text,
        } => {
            let (word, target, issues) = match scope {
                Scope::All => ("all", None, None),
                Scope::Factory(f) => ("factory", Some(f), None),
                Scope::Issues(l) => ("issues", Some(s.factory.clone()), Some(l)),
            };
            db.execute(
                &format!(
                    "INSERT INTO holds (at, industry, factory, scope, target, issues, who,
                       lifts_when, text)
                     VALUES ({NOW}, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
                ),
                params![
                    s.industry, s.factory, word, target, issues, who, lifts_when, text
                ],
            )
            .map_err(Stop::sql)?;
            Ok(format!("{}\n", db.last_insert_rowid()))
        }
        Hold::Lift { id, who } => {
            let changed = db
                .execute(
                    &format!(
                        "UPDATE holds SET lifted_at = {NOW}, lifted_by = ?1
                         WHERE id = ?2 AND industry = ?3 AND lifted_at IS NULL"
                    ),
                    params![who, id, s.industry],
                )
                .map_err(Stop::sql)?;
            if changed != 1 {
                return Err(Stop::failed(format!("no live hold {id} in {}", s.industry)));
            }
            Ok(String::new())
        }
        Hold::List { all: false } => hold_rows(db, COVERS, params![s.industry, s.factory]),
        Hold::List { all: true } => hold_rows(
            db,
            "industry = ?1 AND lifted_at IS NULL",
            params![s.industry],
        ),
        Hold::Free { issue } => {
            // A failed read is a 1 here, never 0: a hold that was not read
            // is not shown to be lifted.
            let out = hold_rows(
                db,
                &format!("{COVERS} AND (scope != 'issues' OR issues LIKE ?3)"),
                params![s.industry, s.factory, format!("%,{issue},%")],
            )?;
            if out.is_empty() {
                Ok(out)
            } else {
                Err(Stop::held(out))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    fn settings() -> Settings {
        Settings::read(|k| match k {
            "MW_INDUSTRY" => Some("i1".into()),
            "MW_FACTORY" => Some("f1".into()),
            "MW_MEMORY" => Some("/nonexistent/m.db".into()),
            "MW_CONFIG_DIR" => Some("/nonexistent".into()),
            _ => None,
        })
        .unwrap()
    }

    #[test]
    fn a_scope_is_all_a_factory_or_issues() {
        let s = settings();
        let add = |scope: &str| parse(&v(&["add", scope, "alice", "x", "y"]), &s);
        assert!(matches!(
            add("all"),
            Ok(Hold::Add {
                scope: Scope::All,
                ..
            })
        ));
        assert!(
            matches!(add("factory"), Ok(Hold::Add { scope: Scope::Factory(ref f), .. }) if f == "f1")
        );
        assert!(
            matches!(add("factory:f1"), Ok(Hold::Add { scope: Scope::Factory(ref f), .. }) if f == "f1")
        );
        assert!(
            matches!(add("issues:12,34"), Ok(Hold::Add { scope: Scope::Issues(ref l), .. }) if l == ",12,34,")
        );
        assert_eq!(
            add("factory:f9").unwrap_err().why,
            "millwright: no factory f9 in /nonexistent"
        );
        assert_eq!(add("factory:-x").unwrap_err().code, 64);
        assert_eq!(add("issues:1,,2").unwrap_err().code, 64);
        assert_eq!(add("issues:").unwrap_err().code, 64);
        assert_eq!(add("some").unwrap_err().code, 64);
    }

    #[test]
    fn a_hold_names_who_what_lifts_it_and_what_it_holds() {
        let s = settings();
        for (args, says) in [
            (&["add", "all", "", "x", "y"][..], "who set it"),
            (&["add", "all", "a", "", "y"], "what lifts it"),
            (&["add", "all", "a", "x", ""], "what it holds"),
            (&["add", "all", "a", "x\tz", "y"], "a tab or a line break"),
            (&["add", "all", "a", "x", "y\nz"], "a tab or a line break"),
            (&["lift", "1", ""], "who lifted it"),
        ] {
            let e = parse(&v(args), &s).unwrap_err();
            assert_eq!(e.code, 64, "{args:?}");
            assert!(e.why.contains(says), "{args:?}: {}", e.why);
        }
        assert_eq!(parse(&v(&["list", "some"]), &s), Err(Stop::usage()));
        assert_eq!(parse(&v(&["free"]), &s), Err(Stop::usage()));
        assert_eq!(parse(&v(&["free", "x"]), &s).unwrap_err().code, 64);
    }
}
