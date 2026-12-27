//! `industry-millwright mem`: the millwright's memory, every verb of `mw-mem`
//! (#850). The script loads the factory's settings and hands its arguments
//! here, against the same file and tables it kept.
//!
//! [`db`] holds the file and its tables, one module per verb group holds the
//! verbs, and this one the settings they share and how a verb stops. Each
//! verb keeps the script's arguments, output lines and exit codes: 0 done, 1
//! a failed query or no such row, 2 held (`hold free`), 64 a bad command, 78
//! a setting missing or malformed, said before anything is read or written.

pub(crate) mod ask;
pub(crate) mod audit;
pub(crate) mod case;
pub(crate) mod db;
pub(crate) mod hold;
pub(crate) mod lesson;
pub(crate) mod log;
mod part;
pub(crate) mod recall;
pub(crate) mod stats;
pub(crate) mod strays;
pub(crate) mod subject;
pub(crate) mod triage;

// What a subject is, which the workshop's ask tool and the tests name through
// the memory.
pub use part::{give as give_part, standing as standing_holds, take as take_part};
pub use subject::{Is, Read, SiteSubjects, Subject, Subjects};

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::PathBuf;

use rusqlite::Connection;
use rusqlite::types::Value;

/// The `shape` values of the millwright's trait vocabulary. The same list
/// as `mw_trait_shapes` in `skills/millwright/scripts/mw-env.sh`; a test
/// keeps the two in step.
pub const SHAPES: &[&str] = &[
    "hello",
    "api",
    "monolith",
    "fullstack",
    "cli",
    "library",
    "platform",
];

/// Whether a word is `key=value` from the millwright's trait vocabulary
/// (`skills/millwright/traits/README.md`), by the same rules as
/// `mw_trait_ok` in `mw-env.sh`.
pub fn trait_ok(word: &str) -> bool {
    let Some((key, value)) = word.split_once('=') else {
        return false;
    };
    let mut chars = value.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let lower_digit = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    match key {
        "lang" => {
            first.is_ascii_lowercase()
                && chars.all(|c| lower_digit(c) || matches!(c, '+' | '#' | '_' | '-'))
        }
        "shape" => SHAPES.contains(&value),
        "tests" => lower_digit(first) && chars.all(|c| lower_digit(c) || matches!(c, '_' | '-')),
        "gate" => matches!(value, "short" | "long"),
        "ui" => matches!(value, "yes" | "no"),
        _ => false,
    }
}

/// The verbs here, as `mw-mem`'s usage says them.
pub const USAGE: &str = queue::fill!(
    "Usage: MW_FACTORY=<name> mw-mem <command> [args]
  init                                    create the tables (safe to repeat)
  case add <issue> <signal> <cause> <action> [evidence]
                                          a run that needed you; prints its id
  case outcome <id> <shipped|parked-again|abandoned|moot> [pr] [note]
                                          id: the case's number; pr: the
                                          pull request's number (5, not
                                          owner/repo#5)
  case open [--all|--limit <n>]           cases still waiting for an outcome:
                                          the newest 20, text cut to a short
                                          line, and a last line saying how
                                          many more; --all every one whole
  lesson add [--under <setting>] [--source <file>:<KEY>|observed]
             <scope> <topic> <rule> <why> [case-id]
                                          scope: global, industry, factory
                                          or trait:<key>=<value>; prints
                                          its id. --under records the
                                          setting's value now (MW_REACH):
                                          recall leaves the lesson out
                                          once it changes. A lesson that
                                          names a setting (MW_*, TEHAS_*)
                                          or is --under one needs
                                          --source, the settings file and
                                          key it read;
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
  recall [signal] [words]                 the settings it read and where
                                          from, the lessons in scope
                                          (factory, trait, industry,
                                          global) that hold under them, then
                                          past cases and how each action ended
  recall <issue>                          every case of the issue on this
                                          factory, pending ones too
  act <issue> <verb> <detail>             log a change you made (label,
                                          body, block, comment, ...), one
                                          short line; not checks or notes;
                                          prints the row it recorded
  ask add <issue> <question> [options] [--pr <n>]
                                          a decision only the owner can make,
                                          which holds the issue; prints its id.
                                          options is the choices separated by
                                          ' | ' - as few as a person can answer
                                          and each a thing the pass can then do,
                                          so the workshop offers them as buttons.
                                          --pr names the pull request it is
                                          about. The issue and the pull request
                                          are read first: a closed
                                          issue, or one not read, is refused
                                          (1); a merged pull request is said
  ask open [--all|--limit <n>]            this factory's unanswered asks whose
                                          work is not done, one a line: id,
                                          time, issue, question and options,
                                          separated by a tab. Each ask's issue
                                          and pull request are read:
                                          one whose issue is closed or whose
                                          pull request is merged is not shown
                                          but named on a line in brackets, and
                                          so is one not read, which exits 1.
                                          The newest 20, text cut, and a last
                                          line naming the issues of the rest;
                                          --all every one whole, as the
                                          workshop reads them
  ask stale                               those older than MW_STALE_HOURS, read
                                          as open reads them; then, in
                                          brackets, each open issue whose last
                                          ask was answered that long ago and
                                          which still carries
                                          {label::NEEDS_PERSON} or
                                          {label::QUESTION}, or has not changed
                                          since the answer
  ask answer <id> <answer>                record the owner's answer. An answer
                                          that ends in '?', lists choices
                                          (' | ') or says it restates is
                                          refused (64): restate the ask instead
  ask restate <id> <question> [options]   the same decision asked again in
                                          better words: the ask stays open,
                                          with its id and its time
  hold add <scope> <who> <lifts-when> <text>
                                          a hold on the line: no ready, no
                                          label or body change on what it
                                          covers until it is lifted; prints
                                          its id. scope: all (every factory
                                          of the industry), factory (this
                                          one), factory:<name>, or
                                          issues:<n>[,<n>...] of this factory
  hold lift <id> <who>                    lifted, by a person or by the
                                          condition met (a pull request merged)
  hold list [all]                         the live holds on this factory, or
                                          every live hold of the industry, one
                                          a line: id, time, scope, factory,
                                          issues, who, lifts-when, text,
                                          separated by a tab
  hold free <issue>                       exits 0 when no live hold covers the
                                          issue; 2 when one does, printed as in
                                          list; any other exit is not read, so
                                          held too
  triage add <item> <verdict> <source> <filed-at> <planned> [security]
                                          one backlog item's verdict
                                          (millwright-triage); prints its id
  triage apply <id> [ticket]              carried out, and the ticket it
                                          became (tehas#931)
  triage outcome <id> <shipped|dropped|merged> [note]
  triage open                             items not ended yet
  triage stats                            verdicts, sources, tickets, hours
  audit next <target>                     the lens to audit next: none
                                          running, oldest last run first;
                                          exits 1 when every lens runs
  audit start <target> <lens> <commit>    begin one; prints its id; exits 1
                                          when that lens already runs
  audit end <id> <done|abandoned> [findings]
  audit list [target] [--all|--limit <n>]
                                          each lens: last run, running. The
                                          20 rows run most lately, findings
                                          cut, and a last line saying how
                                          many more; --all every one whole
  observe <key> <value>                   a measurement worth comparing later
  observed <key> [n]                      this factory's last n values of
                                          key, newest first (default 1)
  stats [--by-trait|--by-skills]          outcomes per signal and per
                                          action; or per trait, industry-wide;
                                          or per skills commit of this factory
  widen                                   factory lessons that held in
                                          another factory, with the traits
                                          the two share
  export [min-seen]                       lessons as markdown, to fold into
                                          the skill (default: seen >= 2)
  adopt <industry>                        this factory's rows stamped with
                                          that industry's name take
                                          MW_INDUSTRY; one line per table.
                                          Only once a person says the rows
                                          are this factory's
case open, ask open, ask stale, hold list and hold free exit 1, after what
they read and a line `unread <n> rows under another industry name`, when
this factory has such rows under another industry name: adopt moves them."
);

/// Why a verb stopped: its exit code, the line it says on stderr, and what
/// it still prints on standard output (`hold free`'s holds).
#[derive(Debug, PartialEq, Eq)]
pub struct Stop {
    pub code: u8,
    pub why: String,
    pub out: String,
}

impl Stop {
    fn new(code: u8, why: String) -> Stop {
        Stop {
            code,
            why,
            out: String::new(),
        }
    }

    /// A bad command: the usage, 64.
    pub fn usage() -> Stop {
        Stop::new(64, USAGE.into())
    }

    /// A bad argument the message names, 64.
    pub fn bad(why: impl Into<String>) -> Stop {
        Stop::new(64, format!("millwright: {}", why.into()))
    }

    /// A setting missing or malformed, 78.
    pub fn setting(why: impl Into<String>) -> Stop {
        Stop::new(78, format!("millwright: {}", why.into()))
    }

    /// A query that failed, or found no row to change, 1.
    pub fn failed(why: impl Into<String>) -> Stop {
        Stop::new(1, format!("millwright: {}", why.into()))
    }

    pub fn sql(e: rusqlite::Error) -> Stop {
        Stop::failed(e.to_string())
    }

    /// Held: what holds it on standard output, 2.
    pub fn held(out: String) -> Stop {
        Stop {
            code: 2,
            why: String::new(),
            out,
        }
    }
}

/// The settings a lesson can be written under, each with its value when
/// unset and the values it may take.
pub const LESSON_SETTINGS: &[(&str, &str, &[&str])] = &[("MW_REACH", "ssh", &["ssh", "mcp"])];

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
    /// Each of them as `KEY=value (where it was read)`, as recall says it.
    pub read_from: Vec<String>,
    /// MW_STALE_HOURS, the window `ask stale` reads.
    pub stale_hours: u32,
    /// MW_REPO, whose issues an ask's numbers are: `ask` reads them there.
    pub repo: Option<String>,
    pub memory: PathBuf,
    /// Where each factory's settings file is, so a hold names only a
    /// factory this machine has (MW_CONFIG_DIR).
    pub config_dir: Option<PathBuf>,
    /// The chat's store, whose shifts `stats --by-skills` counts.
    pub chat_db: Option<PathBuf>,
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
        if let Some(w) = traits.iter().find(|w| !trait_ok(w)) {
            return Err(Stop::setting(format!(
                "MW_TRAITS has a word outside traits/README.md: {w}"
            )));
        }
        // MW_FROM_ENV is what `mw-mem` saw of these before it loaded the
        // settings files, ` KEY=value` each: a value it did not see came
        // from the files.
        let from_env = format!("{} ", get("MW_FROM_ENV").unwrap_or_default());
        let mut now = Vec::new();
        let mut read_from = Vec::new();
        for (key, default, allowed) in LESSON_SETTINGS {
            let v = set(key).unwrap_or_else(|| (*default).to_owned());
            if !allowed.contains(&v.as_str()) {
                return Err(Stop::setting(format!(
                    "{key} is {}, not {v}",
                    allowed.join(" or ")
                )));
            }
            let from = if set(key).is_none() {
                format!("unset, so {default}")
            } else if from_env.contains(&format!(" {key}={v} ")) {
                "the environment".to_owned()
            } else {
                "the factory's settings files".to_owned()
            };
            read_from.push(format!("{key}={v} ({from})"));
            now.push(format!("{key}={v}"));
        }
        let hours = set("MW_STALE_HOURS").unwrap_or_else(|| STALE_HOURS.into());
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
        let repo = set("MW_REPO");
        if let Some(r) = repo.as_deref().filter(|r| !queue::login::is_repo(r)) {
            return Err(Stop::setting(format!("MW_REPO is owner/name, not {r}")));
        }
        let config_dir = set("MW_CONFIG_DIR")
            .map(PathBuf::from)
            .or_else(|| set("HOME").map(|h| PathBuf::from(h).join(".config/millwright")));
        Ok(Settings {
            industry,
            factory,
            traits,
            now,
            read_from,
            stale_hours: hours.parse().unwrap_or(12),
            repo,
            memory,
            config_dir,
            chat_db: set("MW_CHAT_DB").map(PathBuf::from),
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
        let words = argv_owners::git_argv(&[
            OsStr::new("-C"),
            dir.as_os_str(),
            OsStr::new("rev-parse"),
            OsStr::new("HEAD"),
        ]);
        std::process::Command::new(words[0])
            .args(&words[1..])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .unwrap_or_default()
    }
}

/// The hours a ticket goes untouched before it is abandoned when
/// `MW_STALE_HOURS` is unset, as `mw_load` defaults it.
pub const STALE_HOURS: &str = "12";

/// `mw_load`'s rule: 1 to 720, no leading zero.
pub fn stale_hours_ok(h: &str) -> bool {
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

/// How many rows `case open`, `ask open` and `audit list` print unless told
/// otherwise (#875): a pass reads them every time, and a whole list of
/// hundreds is most of its context.
pub const BOUND: usize = 20;

/// How many characters of a text cell a bounded reader keeps.
pub const CELL: usize = 120;

/// How many rows a reader prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    /// Every row, each cell whole: what a program that reads them back wants.
    All,
    /// The newest n, each text cell cut to one short line.
    Newest(usize),
}

impl Bound {
    /// Reads `[--all | --limit <n>]` from what follows a reader, and returns
    /// the words that are not the flag. Without either, [`BOUND`].
    pub fn parse(args: &[String]) -> Result<(Bound, Vec<String>), Stop> {
        let mut bound = None;
        let mut rest = Vec::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let b = match a.as_str() {
                "--all" => Bound::All,
                "--limit" => {
                    let n = it.next().map_or("", String::as_str);
                    match digits(n) {
                        Some(n) if n > 0 => Bound::Newest(usize::try_from(n).unwrap_or(usize::MAX)),
                        _ => {
                            return Err(Stop::bad(format!(
                                "--limit wants a count of rows, not '{n}'"
                            )));
                        }
                    }
                }
                _ => {
                    rest.push(a.clone());
                    continue;
                }
            };
            if bound.replace(b).is_some() {
                return Err(Stop::bad("one of --all or --limit <n>, once"));
            }
        }
        Ok((bound.unwrap_or(Bound::Newest(BOUND)), rest))
    }

    /// The rows kept, oldest first as given, unless `keep` says which: the
    /// indices of the rows newest first. Text cells (`text`) are cut under a
    /// bound. Also returns the rows left out.
    pub fn apply(
        self,
        rows: Vec<Vec<String>>,
        newest_first: &[usize],
        text: &[usize],
    ) -> (Vec<Vec<String>>, Vec<Vec<String>>) {
        let Bound::Newest(n) = self else {
            return (rows, Vec::new());
        };
        let kept: Vec<usize> = newest_first.iter().copied().take(n).collect();
        let (mut keep, mut left) = (Vec::new(), Vec::new());
        for (i, mut r) in rows.into_iter().enumerate() {
            if kept.contains(&i) {
                for &c in text {
                    if let Some(v) = r.get_mut(c) {
                        *v = cut(v);
                    }
                }
                keep.push(r);
            } else {
                left.push(r);
            }
        }
        (keep, left)
    }
}

/// The indices of `n` rows newest first, for rows given oldest first.
pub fn last_first(n: usize) -> Vec<usize> {
    (0..n).rev().collect()
}

/// A cell as a bounded reader prints it: its first line, at most [`CELL`]
/// characters, and an ellipsis where anything was cut.
pub fn cut(v: &str) -> String {
    let line = v.lines().next().unwrap_or("");
    let mut out: String = line.chars().take(CELL).collect();
    if out.len() < v.len() {
        out.push('…');
    }
    out
}

/// The last line of a bounded reader: how many rows it left out, `about`
/// them where that helps, and the flags that show them.
pub fn more_line(left: usize, command: &str, about: &str) -> String {
    if left == 0 {
        return String::new();
    }
    format!(
        "({left} more not shown{about}; `mw-mem {command} --all` prints every row whole, `--limit <n>` the newest n)\n"
    )
}

/// A cell as `sqlite3` prints it: NULL as nothing, a real with its point.
pub fn cell(v: Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::Integer(n) => n.to_string(),
        Value::Real(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.1}"),
        Value::Real(f) => f.to_string(),
        Value::Text(t) => t,
        Value::Blob(b) => String::from_utf8_lossy(&b).into_owned(),
    }
}

/// Every row of a query, each cell as [`cell`] reads it.
pub fn rows(
    db: &Connection,
    sql: &str,
    p: impl rusqlite::Params,
) -> Result<Vec<Vec<String>>, Stop> {
    let mut q = db.prepare(sql).map_err(Stop::sql)?;
    let n = q.column_count();
    q.query_map(p, |r| {
        (0..n)
            .map(|i| r.get::<_, Value>(i).map(cell))
            .collect::<Result<Vec<_>, _>>()
    })
    .and_then(Iterator::collect::<Result<Vec<_>, _>>)
    .map_err(Stop::sql)
}

/// Rows a line each, their cells `sep` apart, as `sqlite3 -separator` prints
/// them.
pub fn lines(rows: &[Vec<String>], sep: &str) -> String {
    rows.iter().map(|r| format!("{}\n", r.join(sep))).collect()
}

/// Rows as `sqlite3 -header -column` prints them: each column as wide as its
/// widest cell or header, two spaces apart, a line of dashes under the
/// header. No rows prints nothing.
pub fn columns(header: &[&str], rows: &[Vec<String>]) -> String {
    table(header, rows, true)
}

/// Rows as `sqlite3 -column` prints them without `-header`: the columns as
/// wide as with it, since the header still counts, but not printed.
pub fn columns_bare(header: &[&str], rows: &[Vec<String>]) -> String {
    table(header, rows, false)
}

fn table(header: &[&str], rows: &[Vec<String>], show: bool) -> String {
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
    let mut out = String::new();
    if show {
        out.push_str(&line(header.to_vec()));
        let dashes: Vec<String> = widths.iter().map(|w| "-".repeat(*w)).collect();
        out.push_str(&line(dashes.iter().map(String::as_str).collect()));
    }
    for r in rows {
        out.push_str(&line(r.iter().map(String::as_str).collect()));
    }
    out
}

/// Runs one verb: `args` are what follows `mem`, and `github` what `ask`
/// reads an ask's issue and pull request through. Returns what it prints on
/// standard output; a warning of a verb that goes on goes to `err`.
pub fn run(
    args: &[String],
    settings: &Settings,
    github: &dyn subject::Subjects,
    err: &mut dyn std::io::Write,
) -> Result<String, Stop> {
    let Some((verb, rest)) = args.split_first() else {
        return Err(Stop::usage());
    };
    // Every argument is checked before the memory is opened, so a refused
    // command changes nothing.
    let verb = match verb.as_str() {
        "init" => Verb::Init,
        "case" => Verb::Case(case::parse(rest)?),
        "lesson" => Verb::Lesson(lesson::parse(rest)?),
        "recall" => Verb::Recall(recall::parse(rest)),
        "export" => Verb::Export(recall::parse_export(rest)?),
        "ask" => Verb::Ask(ask::parse(rest)?),
        "hold" => Verb::Hold(hold::parse(rest, settings)?),
        "triage" => Verb::Triage(triage::parse(rest)?),
        "audit" => Verb::Audit(audit::parse(rest)?),
        "act" | "observe" | "observed" => Verb::Log(log::parse(verb, rest)?),
        "stats" => Verb::Stats(stats::parse(rest)?),
        "widen" => Verb::Widen,
        "adopt" => match rest {
            [name] if is_industry_name(name) => Verb::Adopt(name.clone()),
            [name] => {
                return Err(Stop::bad(format!(
                    "adopt: {name:?} is not an industry name"
                )));
            }
            _ => return Err(Stop::usage()),
        },
        _ => return Err(Stop::usage()),
    };
    let db = db::open(&settings.memory)?;
    // The reads a pass acts on say what they could not see (#1346).
    let strays = match &verb {
        Verb::Case(case::Case::Open(_)) => Some(strays::CASES),
        Verb::Ask(ask::Ask::Open(_) | ask::Ask::Stale) => Some(strays::ASKS),
        Verb::Hold(hold::Hold::Free { .. } | hold::Hold::List { all: false }) => {
            Some(strays::HOLDS)
        }
        _ => None,
    };
    let out = run_verb(&db, settings, github, verb, err)?;
    match strays {
        Some(read) => strays::checked(&db, settings, &read, out),
        None => Ok(out),
    }
}

/// An industry's name as the settings take one: lowercase letters, digits
/// and dashes.
fn is_industry_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn run_verb(
    db: &Connection,
    settings: &Settings,
    github: &dyn subject::Subjects,
    verb: Verb,
    err: &mut dyn std::io::Write,
) -> Result<String, Stop> {
    match verb {
        Verb::Init => Ok(String::new()),
        Verb::Case(c) => case::run(db, settings, c),
        Verb::Lesson(l) => lesson::run(db, settings, l),
        Verb::Recall(r) => recall::run(db, settings, &r),
        Verb::Export(min) => recall::export(db, settings, min),
        Verb::Ask(a) => ask::run(db, settings, github, a, err),
        Verb::Hold(h) => {
            // Every other factory has a memory of its own, which this one
            // does not reach.
            let on_all = matches!(
                &h,
                hold::Hold::Add {
                    scope: hold::Scope::All,
                    ..
                }
            );
            if on_all && part::of_one(db) {
                let _ = writeln!(
                    err,
                    "millwright: this memory is of one factory: the hold is on {} alone. Set it \
                     in the chat of every other factory too",
                    settings.factory
                );
            }
            hold::run(db, settings, h)
        }
        Verb::Triage(t) => triage::run(db, settings, t),
        Verb::Audit(a) => audit::run(db, settings, a),
        Verb::Log(l) => log::run(db, settings, l),
        Verb::Stats(s) => stats::run(db, settings, s),
        Verb::Widen => stats::widen(db),
        Verb::Adopt(name) => strays::adopt(db, settings, &name),
    }
}

enum Verb {
    Init,
    Case(case::Case),
    Lesson(lesson::Lesson),
    Recall(recall::Recall),
    Export(i64),
    Ask(ask::Ask),
    Hold(hold::Hold),
    Triage(triage::Triage),
    Audit(audit::Audit),
    Log(log::Log),
    Stats(stats::Stats),
    Widen,
    /// This factory's rows stamped with another industry's name take
    /// MW_INDUSTRY.
    Adopt(String),
}

/// The scope test, with ?1 the industry, ?2 the factory and ?3 its traits
/// one space apart: a lesson applies here when it is global, of this
/// industry, of this factory, or of a trait this factory has.
pub const IN_SCOPE: &str = "(scope = 'global' OR (scope = 'industry' AND industry = ?1)
  OR (scope = 'factory' AND industry = ?1 AND factory = ?2)
  OR (scope = 'trait' AND instr(' ' || ?3 || ' ', ' ' || trait || ' ') > 0))";

/// A lesson's scope as `lesson add` takes it.
pub const SCOPE_NAME: &str = "CASE scope WHEN 'trait' THEN 'trait:' || trait ELSE scope END";

/// Whether a lesson holds under the settings now, with the values of
/// [`LESSON_SETTINGS`] as `KEY=value` from parameter `?first` on: one written
/// under another value does not.
pub fn holds_now(first: usize) -> String {
    let now_in = (0..LESSON_SETTINGS.len())
        .map(|i| format!("?{}", first + i))
        .collect::<Vec<_>>()
        .join(", ");
    format!("(setting IS NULL OR setting IN ({now_in}))")
}

/// The parameters [`IN_SCOPE`] and [`holds_now`] (from ?4) read.
pub fn scope_params(s: &Settings) -> Vec<Value> {
    let mut v: Vec<Value> = vec![
        s.industry.clone().into(),
        s.factory.clone().into(),
        s.case_traits().into(),
    ];
    v.extend(s.now.iter().cloned().map(Value::from));
    v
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
    fn a_bounded_cell_is_one_short_line() {
        assert_eq!(cut("short"), "short");
        assert_eq!(cut("one\ntwo"), "one…");
        assert_eq!(cut(&"é".repeat(CELL)), "é".repeat(CELL));
        assert_eq!(cut(&"é".repeat(CELL + 1)), format!("{}…", "é".repeat(CELL)));
        assert_eq!(more_line(0, "case open", ""), "");
    }

    #[test]
    fn a_reader_takes_all_or_a_limit_once() {
        let v = |a: &[&str]| a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(Bound::parse(&[]), Ok((Bound::Newest(BOUND), vec![])));
        assert_eq!(
            Bound::parse(&v(&["t", "--limit", "3"])),
            Ok((Bound::Newest(3), v(&["t"])))
        );
        assert_eq!(Bound::parse(&v(&["--all"])), Ok((Bound::All, vec![])));
        for bad in [
            &["--limit"][..],
            &["--limit", "0"],
            &["--limit", "x"],
            &["--all", "--all"],
        ] {
            assert_eq!(Bound::parse(&v(bad)).unwrap_err().code, 64, "{bad:?}");
        }
        let rows = vec![v(&["1", "old"]), v(&["2", "new\nline"])];
        let (kept, left) = Bound::Newest(1).apply(rows.clone(), &last_first(2), &[1]);
        assert_eq!(
            (kept, left),
            (vec![v(&["2", "new…"])], vec![v(&["1", "old"])])
        );
        assert_eq!(Bound::All.apply(rows.clone(), &[], &[1]), (rows, vec![]));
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
