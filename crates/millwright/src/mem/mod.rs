//! `industry-millwright mem`: the millwright's memory, the verbs of `mw-mem`
//! that have moved here (#850). `init`, `case` and `lesson` so far; the rest
//! still run in the script, against the same file and tables.
//!
//! [`db`] holds the file and its tables, one module per verb group holds the
//! verbs, and this one the settings they share and how a verb stops. Each
//! verb keeps the script's arguments, output lines and exit codes: 0 done, 1
//! a failed query or no such row, 64 a bad command, 78 a setting missing or
//! malformed, said before anything is read or written.

pub mod case;
pub mod db;
pub mod lesson;

use std::fmt::Write as _;
use std::path::PathBuf;

/// The verbs here, as `mw-mem`'s usage says them.
pub const USAGE: &str = "Usage: MW_FACTORY=<name> mw-mem <command> [args]
  init                                    create the tables (safe to repeat)
  case add <issue> <signal> <cause> <action> [evidence]
                                          a run that needed you; prints its id
  case outcome <id> <shipped|parked-again|abandoned|moot> [pr] [note]
                                          id: the case's number; pr: the
                                          pull request's number (5, not
                                          owner/repo#5)
  case open                               cases still waiting for an outcome
  lesson add [--under <setting>] [--source <file>:<KEY>|observed]
             <scope> <topic> <rule> <why> [case-id]
                                          scope: global, industry, factory
                                          or trait:<key>=<value>; prints
                                          its id. --under records the
                                          setting's value now (MW_FEED,
                                          MW_GRANT or MW_REACH): recall
                                          leaves the lesson out once it
                                          changes. A lesson that names a
                                          setting (MW_*, TEHAS_*) or is
                                          --under one needs --source, the
                                          settings file and key it read;
                                          'observed' is refused for it
  lesson seen <id|topic> [case-id]        the lesson held again; prints it
  lesson set <id> <candidate|adopted>
  lesson set <id> retired <who> <evidence>
                                          retired, by whom and why; also
                                          logged as an act on issue 0
  lesson stale <days>                     this factory's own lessons neither
                                          seen nor kept in that many days,
                                          and those written under a setting
                                          that has changed since; and any
                                          lesson in scope that names a
                                          setting with no source. Oldest
                                          first, at most 20; a row that is
                                          not only old ends with why
  lesson keep <id>                        reviewed and kept: off that list
                                          until it ages again
The other commands are mw-mem's own: mw-mem with no command lists them.";

/// Why a verb stopped: its exit code and the line it says on stderr.
#[derive(Debug, PartialEq, Eq)]
pub struct Stop {
    pub code: u8,
    pub why: String,
}

impl Stop {
    /// A bad command: the usage, 64.
    pub fn usage() -> Stop {
        Stop {
            code: 64,
            why: USAGE.into(),
        }
    }

    /// A bad argument the message names, 64.
    pub fn bad(why: impl Into<String>) -> Stop {
        Stop {
            code: 64,
            why: format!("millwright: {}", why.into()),
        }
    }

    /// A setting missing or malformed, 78.
    pub fn setting(why: impl Into<String>) -> Stop {
        Stop {
            code: 78,
            why: format!("millwright: {}", why.into()),
        }
    }

    /// A query that failed, or found no row to change, 1.
    pub fn failed(why: impl Into<String>) -> Stop {
        Stop {
            code: 1,
            why: format!("millwright: {}", why.into()),
        }
    }

    pub fn sql(e: rusqlite::Error) -> Stop {
        Stop::failed(e.to_string())
    }
}

/// The settings a lesson can be written under, each with its value when
/// unset and the values it may take.
pub const LESSON_SETTINGS: &[(&str, &str, &[&str])] = &[
    ("MW_FEED", "0", &["0", "1"]),
    ("MW_GRANT", "owner", &["owner", "millwright"]),
    ("MW_REACH", "ssh", &["ssh", "mcp"]),
];

/// What the memory verbs read of the factory's settings, as `mw_load` left
/// them in the environment.
#[derive(Debug, Clone)]
pub struct Settings {
    pub industry: String,
    pub factory: String,
    /// The words of MW_TRAITS, each from the vocabulary.
    pub traits: Vec<String>,
    /// Each of [`LESSON_SETTINGS`] as `KEY=value` now, in that order.
    pub now: Vec<String>,
    pub memory: PathBuf,
    /// The skills commit the chat names (MW_SKILLS_COMMIT).
    pub skills_commit: Option<String>,
    /// The folder of the `mw-mem` that called, whose checkout's commit a
    /// hand-run session records when the chat names none.
    pub scripts_dir: Option<PathBuf>,
}

impl Settings {
    /// Reads and checks them; any missing or malformed is a 78 (rule 2).
    pub fn read(get: impl Fn(&str) -> Option<String>) -> Result<Settings, Stop> {
        let set = |k: &str| get(k).filter(|v| !v.is_empty());
        let required = |k: &str| {
            set(k).ok_or_else(|| {
                Stop::setting(format!(
                    "{k} is not set; mw-mem loads it from the factory's settings"
                ))
            })
        };
        let industry = required("MW_INDUSTRY")?;
        let factory = required("MW_FACTORY")?;
        let traits = set("MW_TRAITS").unwrap_or_default();
        let traits: Vec<String> = traits.split_whitespace().map(str::to_owned).collect();
        if let Some(w) = traits.iter().find(|w| !rubrics::trait_ok(w)) {
            return Err(Stop::setting(format!(
                "MW_TRAITS has a word outside traits/README.md: {w}"
            )));
        }
        let mut now = Vec::new();
        for (key, default, allowed) in LESSON_SETTINGS {
            let v = set(key).unwrap_or_else(|| (*default).to_owned());
            if !allowed.contains(&v.as_str()) {
                return Err(Stop::setting(format!(
                    "{key} is {}, not {v}",
                    allowed.join(" or ")
                )));
            }
            now.push(format!("{key}={v}"));
        }
        let hours = set("MW_STALE_HOURS").unwrap_or_else(|| "12".into());
        if !stale_hours_ok(&hours) {
            return Err(Stop::setting(format!(
                "MW_STALE_HOURS is whole hours, 1 to 720, not {hours}"
            )));
        }
        let memory = match (set("MW_MEMORY"), set("HOME")) {
            (Some(m), _) => PathBuf::from(m),
            (None, Some(h)) => PathBuf::from(h).join(".local/share/millwright/memory.db"),
            (None, None) => return Err(Stop::setting("neither MW_MEMORY nor HOME is set")),
        };
        Ok(Settings {
            industry,
            factory,
            traits,
            now,
            memory,
            skills_commit: set("MW_SKILLS_COMMIT"),
            scripts_dir: set("MW_SCRIPTS_DIR").map(PathBuf::from),
        })
    }

    /// The traits as a case stores them, one space apart.
    pub fn case_traits(&self) -> String {
        self.traits.join(" ")
    }

    /// The skills this run is on: what the chat says, else the commit of a
    /// hand-run session's checkout, else nothing known.
    pub fn skills(&self) -> String {
        if let Some(c) = &self.skills_commit {
            return c.clone();
        }
        let Some(dir) = &self.scripts_dir else {
            return String::new();
        };
        std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["rev-parse", "HEAD"])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default()
    }
}

/// `mw_load`'s rule: 1 to 720, no leading zero.
fn stale_hours_ok(h: &str) -> bool {
    !h.starts_with('0')
        && (1..=3).contains(&h.len())
        && h.bytes().all(|b| b.is_ascii_digit())
        && h.parse::<u32>().is_ok_and(|n| (1..=720).contains(&n))
}

/// Digits only, as the script's `num`.
pub fn num(v: &str) -> Result<i64, Stop> {
    digits(v).ok_or_else(|| Stop::bad(format!("not a number: {v}")))
}

/// [`num`] for a command with more than one number: the message names the
/// slot, so a person can fix the call without reading the code.
pub fn slot(command: &str, slot: &str, v: &str) -> Result<i64, Stop> {
    digits(v).ok_or_else(|| Stop::bad(format!("{command}: <{slot}> wants an integer, not '{v}'")))
}

fn digits(v: &str) -> Option<i64> {
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    v.parse().ok()
}

/// Rows as `sqlite3 -header -column` prints them: each column as wide as its
/// widest cell or header, two spaces apart, a line of dashes under the
/// header. No rows prints nothing.
pub fn columns(header: &[&str], rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let width = |i: usize| {
        rows.iter()
            .map(|r| r[i].chars().count())
            .chain([header[i].chars().count()])
            .max()
            .unwrap_or(0)
    };
    let widths: Vec<usize> = (0..header.len()).map(width).collect();
    let line = |cells: Vec<&str>| {
        let mut s = String::new();
        for (i, c) in cells.iter().enumerate() {
            if i > 0 {
                s.push_str("  ");
            }
            let _ = write!(s, "{c:<w$}", w = widths[i]);
        }
        s.push('\n');
        s
    };
    let mut out = line(header.to_vec());
    let dashes: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
    out.push_str(&line(dashes.iter().map(String::as_str).collect()));
    for r in rows {
        out.push_str(&line(r.iter().map(String::as_str).collect()));
    }
    out
}

/// Runs one verb: `args` are what follows `mem`. Returns what it prints on
/// standard output.
pub fn run(args: &[String], settings: &Settings) -> Result<String, Stop> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(Stop::usage());
    };
    // Every argument is checked before the memory is opened, so a refused
    // command changes nothing.
    let verb = match verb.as_str() {
        "init" => None,
        "case" => Some(Verb::Case(case::parse(rest)?)),
        "lesson" => Some(Verb::Lesson(lesson::parse(rest)?)),
        _ => return Err(Stop::usage()),
    };
    let db = db::open(&settings.memory)?;
    match verb {
        None => Ok(String::new()),
        Some(Verb::Case(c)) => case::run(&db, settings, c),
        Some(Verb::Lesson(l)) => lesson::run(&db, settings, l),
    }
}

enum Verb {
    Case(case::Case),
    Lesson(lesson::Lesson),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_pads_every_column_as_sqlite_does() {
        let rows = vec![
            vec!["1".into(), "12".into(), "blocked by=9".into()],
            vec!["10".into(), "7".into(), "y".into()],
        ];
        assert_eq!(
            columns(&["id", "issue", "action"], &rows),
            "id  issue  action      \n--  -----  ------------\n1   12     blocked by=9\n10  7      y           \n"
        );
        assert_eq!(columns(&["id"], &[]), "");
    }

    #[test]
    fn numbers_are_digits_only() {
        assert_eq!(num("007"), Ok(7));
        assert_eq!(num("x").unwrap_err().code, 64);
        assert_eq!(num("").unwrap_err().code, 64);
        assert_eq!(num("-1").unwrap_err().code, 64);
        assert_eq!(
            slot("case outcome", "id", "a").unwrap_err().why,
            "millwright: case outcome: <id> wants an integer, not 'a'"
        );
    }

    #[test]
    fn stale_hours_keep_the_loaders_range() {
        for ok in ["1", "12", "720"] {
            assert!(stale_hours_ok(ok), "{ok}");
        }
        for bad in ["0", "012", "721", "1000", "x", ""] {
            assert!(!stale_hours_ok(bad), "{bad}");
        }
    }
}
