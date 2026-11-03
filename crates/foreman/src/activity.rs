//! Millwright's activity for the landing page: what it did to each
//! factory's tickets, as it logged it with `mw-mem act` (a label, a body
//! edit, a block, a comment, a decision), read from its memory. The chat's
//! own lines are not here: talk is not an action.
//!
//! Reading touches the file; drawing is pure, with the clock passed in.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, params};

use crate::pages::escape;
use crate::usage::ago;

/// How many actions each view shows: the whole industry's and each
/// factory's.
pub const LATEST: u32 = 20;

/// Verbs that log no change to a ticket: a pass's own notes and its
/// checks that found nothing to do. The panel leaves them out, so it reads
/// as what millwright did, not what it looked at.
pub const NOT_ACTIONS: [&str; 7] = ["note", "check", "checked", "ok", "pass", "idle", "nothing"];

/// How long a row's why may run before it is cut, in characters. Every row
/// reads as one short line; the whole text stays in the row's title.
pub const LINE: usize = 160;

/// One action millwright logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    /// Its row in the memory, which orders actions logged in one second.
    pub seq: i64,
    /// When, in seconds since the epoch.
    pub at: i64,
    pub factory: String,
    /// 0 when the action was on the factory, not on one ticket.
    pub issue: u64,
    pub verb: String,
    /// Why and what, in millwright's words.
    pub detail: String,
}

/// The memory the chat's sessions write: pi gets the chat's `HOME` and not
/// its `MW_MEMORY`, so `mw-mem` in a session uses its default under `home`.
pub fn memory_path(home: &Path) -> PathBuf {
    home.join(".local/share/millwright/memory.db")
}

/// The last `LATEST` actions of each of `factories` in the memory at `path`.
/// A memory that is not there yet, or has no actions table yet, has no
/// actions. Factories not in `factories` are left out: one memory serves
/// every factory millwright has worked on, here or by hand elsewhere.
pub fn read(path: &Path, factories: &BTreeSet<String>) -> Result<Vec<Act>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let err = |e: rusqlite::Error| format!("{}: {e}", path.display());
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(err)?;
    // mw-mem writes while the page reads; it waits 5 s for a lock too.
    db.busy_timeout(Duration::from_secs(5)).map_err(err)?;
    let tables: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'actions'",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    if tables == 0 {
        return Ok(Vec::new());
    }
    // `at` is mw-mem's ISO time in UTC; a row whose time does not read is
    // left out rather than shown at the epoch.
    let mut q = db
        .prepare(&format!(
            "SELECT rowid, CAST(strftime('%s', at) AS INTEGER) AS t, factory, issue, verb, detail
             FROM actions WHERE factory = ?1 AND t IS NOT NULL AND lower(verb) NOT IN ({})
             ORDER BY t DESC, rowid DESC LIMIT ?2",
            NOT_ACTIONS.map(|v| format!("'{v}'")).join(", ")
        ))
        .map_err(err)?;
    let mut out = Vec::new();
    for f in factories {
        let rows = q
            .query_map(params![f, LATEST], |r| {
                Ok(Act {
                    seq: r.get(0)?,
                    at: r.get(1)?,
                    factory: r.get(2)?,
                    issue: u64::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
                    verb: r.get(4)?,
                    detail: r.get(5)?,
                })
            })
            .map_err(err)?;
        for row in rows {
            out.push(row.map_err(err)?);
        }
    }
    Ok(out)
}

/// Whether `a` changed something, and so belongs on the panel.
pub fn is_action(a: &Act) -> bool {
    !NOT_ACTIONS.contains(&a.verb.to_lowercase().as_str())
}

/// `detail` as one line of at most `LINE` characters: its first line, its
/// spaces run together, cut at a word with an ellipsis when it is longer.
/// The second is true when something was left out.
pub fn line(detail: &str) -> (String, bool) {
    let first = detail.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let words: Vec<&str> = first.split_whitespace().collect();
    let joined = words.join(" ");
    let more = detail.trim() != joined;
    if joined.chars().count() <= LINE {
        return (joined, more);
    }
    let mut out = String::new();
    for w in words {
        let n = out.chars().count() + usize::from(!out.is_empty()) + w.chars().count();
        if n > LINE - 1 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        out = joined.chars().take(LINE - 1).collect();
    }
    out.push('…');
    (out, true)
}

/// The newest `LATEST` of `acts`, of `factory` alone when given, newest
/// first.
pub fn latest<'a>(acts: &'a [Act], factory: Option<&str>) -> Vec<&'a Act> {
    let mut picked: Vec<&Act> = acts
        .iter()
        .filter(|a| is_action(a) && factory.is_none_or(|f| a.factory == f))
        .collect();
    picked.sort_by_key(|a| std::cmp::Reverse((a.at, a.seq)));
    picked.truncate(LATEST as usize);
    picked
}

/// What the page has of the memory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// The last read that worked; None before the first.
    pub acts: Option<Vec<Act>>,
    /// Why the last read failed, when it did. The last good one stays.
    pub failed: Option<String>,
}

fn when(at: i64, now: i64) -> String {
    let t = chrono::DateTime::from_timestamp(at, 0);
    let iso = t.map_or_else(String::new, |t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string());
    let shown = t.map_or_else(String::new, |t| t.format("%Y-%m-%d %H:%M UTC").to_string());
    format!(
        "<time datetime=\"{}\" title=\"{}\">{}</time>",
        escape(&iso),
        escape(&shown),
        ago(now.saturating_sub(at))
    )
}

fn row(a: &Act, repos: &BTreeMap<String, String>, now: i64) -> String {
    let ticket = match (a.issue, repos.get(&a.factory)) {
        (0, _) => "<span class=\"act-ticket quiet\">factory</span>".to_owned(),
        (n, Some(repo)) => format!(
            "<a class=\"act-ticket\" href=\"https://github.com/{}/issues/{n}\" \
             target=\"_blank\" rel=\"noopener\">#{n}</a>",
            escape(repo)
        ),
        (n, None) => format!("<span class=\"act-ticket\">#{n}</span>"),
    };
    let (why, cut) = line(&a.detail);
    let title = if cut {
        format!(" title=\"{}\"", escape(a.detail.trim()))
    } else {
        String::new()
    };
    format!(
        "<li>{}<span class=\"act-factory\">{}</span>{ticket}<b class=\"act-verb\">{}</b>\
         <p class=\"act-why\"{title}>{}</p></li>\n",
        when(a.at, now),
        escape(&a.factory),
        escape(&a.verb),
        escape(&why),
    )
}

/// One view: its name for a person, its key for the switch, and its rows.
fn tab(name: &str, key: &str, acts: &[&Act], repos: &BTreeMap<String, String>, now: i64) -> String {
    let rows: String = acts.iter().map(|a| row(a, repos, now)).collect();
    let rows = if rows.is_empty() {
        "<p class=\"lede\">No actions logged yet.</p>\n".to_owned()
    } else {
        format!("<ol class=\"act-list\">\n{rows}</ol>\n")
    };
    format!(
        "<div class=\"act-tab\" data-tab=\"{}\"><h3>{}</h3>\n{rows}</div>\n",
        escape(key),
        escape(name)
    )
}

/// The activity panel: a view of the whole industry and one of each of
/// `factories`, each with its latest `LATEST` actions. The script shows one
/// view at a time; without it every view shows, one under the other.
/// `repos` links a ticket to GitHub when its factory's repository is known.
pub fn section(
    kept: &Kept,
    factories: &BTreeSet<String>,
    repos: &BTreeMap<String, String>,
    now: i64,
) -> String {
    let mut out = String::from(
        "<section class=\"panel activity\" id=\"activity\"><div class=\"panel-head\">\
         <h2>Millwright activity</h2><span>What it did to the factories' tickets, \
         and why</span></div>\n",
    );
    if let Some(e) = &kept.failed {
        let _ = writeln!(
            out,
            "<p class=\"usage-note\">Millwright's memory did not read: {}</p>",
            escape(e)
        );
    }
    let Some(acts) = &kept.acts else {
        out.push_str(
            "<p class=\"lede pad\">Millwright's memory has not been read yet. \
             It is read every 30 seconds.</p></section>\n",
        );
        return out;
    };
    out.push_str(
        "<div class=\"act-body\">\n<fieldset class=\"usage-switch act-switch\"><legend>Factory</legend>\
         <label><input type=\"radio\" name=\"activity\" value=\"\" checked>All</label>",
    );
    for f in factories {
        let e = escape(f);
        let _ = write!(
            out,
            "<label><input type=\"radio\" name=\"activity\" value=\"{e}\">{e}</label>"
        );
    }
    out.push_str("</fieldset>\n");
    out.push_str(&tab("All", "", &latest(acts, None), repos, now));
    for f in factories {
        out.push_str(&tab(f, f, &latest(acts, Some(f)), repos, now));
    }
    out.push_str("</div></section>\n");
    out
}
