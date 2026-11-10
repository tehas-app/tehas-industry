//! The issues a factory's millwright must leave alone, for
//! `scripts/reserved`: owner-only work, epics, issues held for another
//! session. `MW_RESERVED` in the settings, numbers and ranges a-b, space
//! separated, read by [`settings::reserved`].
//!
//! The settings are loaded by `scripts/mw-env.sh` before this runs, so
//! `MW_RESERVED` is the list that won: the local file's when it sets one,
//! else the shared `millwright.env`'s. `add` and `drop` write only the local
//! file, so the shared list stays as it is.

use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// The settings `reserved` reads, as `mw_load` left them in the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `MW_RESERVED` as loaded, its words as written.
    pub words: Vec<String>,
    /// The words expanded.
    pub list: BTreeSet<u64>,
    /// The local settings file: `MW_FACTORY_FILE`, or
    /// `${MW_CONFIG_DIR:-$HOME/.config/millwright}/$MW_FACTORY.env`.
    pub local: Option<PathBuf>,
    /// `MW_SETTINGS_DIR`, when set and not empty.
    pub shared_dir: Option<PathBuf>,
}

/// Reads [`Settings`] through `var`. An `Err` is the line to print before
/// exit 78: an unset `MW_RESERVED` is not "none reserved", since a factory
/// whose list was never written must not have its owner's issues queued.
pub fn settings(var: impl Fn(&str) -> Option<String>) -> Result<Settings, String> {
    let Some(raw) = var("MW_RESERVED") else {
        return Err("set MW_RESERVED in the settings (empty for none)".into());
    };
    let list = settings::reserved(&raw)?;
    let set = |k: &str| var(k).filter(|v| !v.is_empty());
    let local = match (set("MW_FACTORY_FILE"), set("MW_FACTORY")) {
        (Some(f), _) => Some(PathBuf::from(f)),
        (None, Some(name)) => {
            let dir = match (set("MW_CONFIG_DIR"), set("HOME")) {
                (Some(d), _) => Some(PathBuf::from(d)),
                (None, Some(h)) => Some(Path::new(&h).join(".config/millwright")),
                (None, None) => None,
            };
            dir.map(|d| d.join(format!("{name}.env")))
        }
        (None, None) => None,
    };
    Ok(Settings {
        words: raw.split_whitespace().map(str::to_owned).collect(),
        list,
        local,
        shared_dir: set("MW_SETTINGS_DIR").map(PathBuf::from),
    })
}

/// The list after `add` of `new`: the words as loaded, then each new number
/// not already covered, once.
pub fn added(s: &Settings, new: &[u64]) -> Vec<String> {
    let mut words = s.words.clone();
    let mut have = s.list.clone();
    for n in new {
        if have.insert(*n) {
            words.push(n.to_string());
        }
    }
    words
}

/// Why a number cannot be dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotDropped {
    /// It is not in the list. A hold on GitHub is its person's to lift.
    NotListed,
    /// Only a range covers it: splitting the range here would rewrite what
    /// the owner wrote.
    InRange,
}

/// The list after `drop` of `n`: the words as loaded, less the word `n`.
pub fn dropped(s: &Settings, n: u64) -> Result<Vec<String>, NotDropped> {
    if !s.list.contains(&n) {
        return Err(NotDropped::NotListed);
    }
    let want = n.to_string();
    let words: Vec<String> = s.words.iter().filter(|w| **w != want).cloned().collect();
    let still = settings::reserved(&words.join(" ")).map_or(true, |l| l.contains(&n));
    if still {
        return Err(NotDropped::InRange);
    }
    Ok(words)
}

/// `text` with every `MW_RESERVED=` line taken out and the new list
/// appended, as the settings file is written back.
pub fn rewritten(text: &str, words: &[String]) -> String {
    let mut out = String::new();
    for line in text.lines() {
        if !line.starts_with("MW_RESERVED=") {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str(&format!("MW_RESERVED=\"{}\"\n", words.join(" ")));
    out
}

/// Writes `words` into the local settings file at `path`: through a file
/// beside it, readable by its owner only, renamed into place, so a reader
/// never sees half a file.
pub fn write_local(path: &Path, words: &[String]) -> Result<(), String> {
    let at = path.display();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let name = path
        .file_name()
        .ok_or_else(|| format!("{at}: not a file"))?;
    let mut tmp_name = name.to_os_string();
    tmp_name.push(format!(".{}", std::process::id()));
    let tmp = path.with_file_name(tmp_name);
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .and_then(|mut f| {
            f.write_all(rewritten(&text, words).as_bytes())?;
            f.sync_all()
        })
        .and_then(|()| std::fs::rename(&tmp, path));
    wrote.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{at}: {e}")
    })
}

/// What a settings file's own `MW_RESERVED` holds: `None` when the file
/// sets none or cannot be read, an `Err` when its list does not read.
pub fn list_in(path: &Path) -> Option<Result<BTreeSet<u64>, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    settings::env_value(&text, "MW_RESERVED").map(|w| settings::reserved(&w))
}

/// Where `n`'s reservation in the settings comes from, one line a source:
/// `local <file>` when the local file's list holds it, or `shared <file>`
/// when the local file sets no list and the shared one holds it. A hold on
/// GitHub is the caller's to add.
pub fn sources(s: &Settings, n: u64) -> Vec<String> {
    let mut out = Vec::new();
    let local = s.local.as_deref().map(|f| (f, list_in(f)));
    match &local {
        Some((f, Some(Ok(list)))) if list.contains(&n) => {
            out.push(format!("local {}", f.display()));
        }
        Some((_, Some(_))) => {}
        _ => {
            if let Some(dir) = &s.shared_dir {
                let shared = dir.join("millwright.env");
                if matches!(list_in(&shared), Some(Ok(l)) if l.contains(&n)) {
                    out.push(format!("shared {}", shared.display()));
                }
            }
        }
    }
    out
}

const USAGE: &str = "usage: MW_FACTORY=<name> reserved <verb> [args]
  list        the reserved numbers, one a line
  is <n>      exit 0 when issue n is reserved or held, 1 when neither
  add <n>...  reserve more issues (another session builds them by hand, the
              owner holds them): written to the local settings file, which
              wins over the shared one, so the shared list stays as it is
  drop <n>    stop reserving issue n in the local settings file: the list
              loaded less n, written there. A number only a range covers is
              refused: edit the range where it is written. A hold on GitHub
              stays: only its person lifts it
  why <n>     where n's reservation comes from, one line a source: local
              (the local file's list), shared (millwright.env's list, when
              the local file sets none), the hold of a person on GitHub as
              industry-millwright held prints it, or none";

/// Exit codes, as `scripts/reserved` gives them.
pub const NOT_RESERVED: u8 = 1;
pub const NOT_READ: u8 = 2;
pub const USAGE_CODE: u8 = 64;
pub const SETTINGS: u8 = 78;

/// A person's hold on issue `n`, as `industry-millwright held` reads it:
/// `Ok(Some(line))` held, `Ok(None)` not held, `Err` not read.
pub type HoldRead<'a> = dyn Fn(&str, u64) -> Result<Option<String>, String> + 'a;

fn issue_number(n: &str) -> Result<u64, String> {
    match n.parse::<u64>() {
        Ok(v) if !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) => Ok(v),
        _ => Err(format!("millwright: not an issue number: {n}")),
    }
}

fn usage() -> u8 {
    eprintln!("{USAGE}");
    USAGE_CODE
}

fn repo(var: &dyn Fn(&str) -> Option<String>) -> Result<String, u8> {
    match var("MW_REPO").filter(|r| settings::is_repo(r)) {
        Some(r) => Ok(r),
        None => {
            eprintln!("millwright: MW_REPO is not set to owner/name");
            Err(SETTINGS)
        }
    }
}

/// `industry-millwright reserved <verb> [args]`, with the settings through
/// `var` and the hold on GitHub through `held`. Returns the exit code. The
/// settings are checked before the verb, so a factory with none stops with
/// 78 whatever it was asked (rule 2).
pub fn run(args: &[String], var: &dyn Fn(&str) -> Option<String>, held: &HoldRead) -> u8 {
    let s = match settings(var) {
        Ok(s) => s,
        Err(why) => {
            eprintln!("millwright: {why}");
            return SETTINGS;
        }
    };
    let [verb, rest @ ..] = args else {
        return usage();
    };
    match (verb.as_str(), rest) {
        ("list", []) => {
            for n in &s.list {
                println!("{n}");
            }
            0
        }
        ("is", [n]) => {
            let n = match issue_number(n) {
                Ok(n) => n,
                Err(why) => {
                    eprintln!("{why}");
                    return USAGE_CODE;
                }
            };
            if s.list.contains(&n) {
                return 0;
            }
            // Not listed: a person may hold it on GitHub, which stands
            // without the settings or industry. Anything but "not held"
            // keeps it reserved for the caller that checks for 1 (rule 2).
            let repo = match repo(var) {
                Ok(r) => r,
                Err(code) => return code,
            };
            match held(&repo, n) {
                Ok(Some(line)) => {
                    eprintln!("millwright: {line}");
                    0
                }
                Ok(None) => NOT_RESERVED,
                Err(why) => {
                    eprintln!("industry-millwright: {why}");
                    eprintln!("millwright: the hold of #{n} was not read");
                    NOT_READ
                }
            }
        }
        ("add", new) if !new.is_empty() => {
            let mut numbers = Vec::new();
            for n in new {
                match issue_number(n) {
                    Ok(v) => numbers.push(v),
                    Err(why) => {
                        eprintln!("{why}");
                        return USAGE_CODE;
                    }
                }
            }
            write(&s, &added(&s, &numbers))
        }
        ("drop", [n]) => {
            let n = match issue_number(n) {
                Ok(n) => n,
                Err(why) => {
                    eprintln!("{why}");
                    return USAGE_CODE;
                }
            };
            match dropped(&s, n) {
                Ok(words) => write(&s, &words),
                Err(NotDropped::NotListed) => {
                    eprintln!(
                        "millwright: #{n} is not in the list; a hold on GitHub is its person's to lift"
                    );
                    NOT_RESERVED
                }
                Err(NotDropped::InRange) => {
                    eprintln!(
                        "millwright: #{n} is inside a range of MW_RESERVED: edit the range where it is written"
                    );
                    USAGE_CODE
                }
            }
        }
        ("why", [n]) => {
            let n = match issue_number(n) {
                Ok(n) => n,
                Err(why) => {
                    eprintln!("{why}");
                    return USAGE_CODE;
                }
            };
            let repo = match repo(var) {
                Ok(r) => r,
                Err(code) => return code,
            };
            let mut lines = sources(&s, n);
            match held(&repo, n) {
                Ok(Some(line)) => lines.push(line),
                Ok(None) => {}
                Err(why) => {
                    eprintln!("industry-millwright: {why}");
                    eprintln!("millwright: the hold of #{n} was not read");
                    return NOT_READ;
                }
            }
            if lines.is_empty() {
                lines.push("none".into());
            }
            for l in lines {
                println!("{l}");
            }
            0
        }
        _ => usage(),
    }
}

fn write(s: &Settings, words: &[String]) -> u8 {
    let Some(path) = &s.local else {
        eprintln!("millwright: set MW_FACTORY (a name) or MW_FACTORY_FILE (a path)");
        return SETTINGS;
    };
    match write_local(path, words) {
        Ok(()) => {
            println!("reserved: {}", words.join(" "));
            0
        }
        Err(why) => {
            eprintln!("millwright: {why}");
            1
        }
    }
}
