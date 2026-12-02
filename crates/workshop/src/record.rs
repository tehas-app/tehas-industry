//! The line's record (`queue::line`), as the workshop keeps and shows it. Each
//! pass that settles writes its factory's record whole to
//! `<state>/line/<factory>.json`, which the loop reads into
//! `industry status`, and adds it as one line to `<state>/line/<factory>.jsonl`.
//! The landing page draws the records the status carries, as
//! `industry status --line` does.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use queue::line::{Column, Record};
use tokio::sync::mpsc;
use wire::status::View;

use crate::pages::escape;
use crate::web::App;
use workshop_sessions::session::Passed;

/// What the workshop knows of one factory for its record, from the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    /// Its pass max age, in seconds: a record older than this is stale.
    pub fresh_for: i64,
    /// Its size's concurrency.
    pub lanes: u32,
}

/// The directory under the workshop's `state` the records are kept in.
pub fn dir(state: &Path) -> PathBuf {
    state.join("line")
}

/// The record as the line keeps it: one compact JSON line, the same bytes
/// in the factory's latest file and in its history. The pure half of
/// [`write`], so the format reads and tests without a filesystem.
fn text(r: &Record) -> io::Result<String> {
    serde_json::to_string(r).map_err(io::Error::other)
}

/// Writes `r` as its factory's latest record, moved into place whole, and
/// adds it to the factory's history. The io half of the keeping: [`text`]
/// makes the line, and it is written whole and appended.
pub fn write(state: &Path, r: &Record) -> io::Result<()> {
    let dir = dir(state);
    std::fs::create_dir_all(&dir)?;
    let text = text(r)?;
    let path = dir.join(format!("{}.json", r.factory));
    settings::write_atomic(&path, format!("{text}\n").as_bytes(), 0o666)?;
    let mut history = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(format!("{}.jsonl", r.factory)))?;
    writeln!(history, "{text}")
}

/// Writes a record for each pass `passed` tells of, until every session is
/// gone. A pass of a factory not in `setups` writes nothing.
pub async fn keep(
    app: Arc<App>,
    state: PathBuf,
    setups: BTreeMap<String, Setup>,
    mut passed: mpsc::UnboundedReceiver<Passed>,
) {
    while let Some(p) = passed.recv().await {
        let Some(s) = setups.get(&p.factory) else {
            continue;
        };
        let r = queue::line::Record {
            holds: p.holds,
            ..app.line_record(&p.factory, p.at, s.fresh_for, s.lanes, p.shift)
        };
        if let Err(e) = write(&state, &r) {
            eprintln!("industry-workshop: {}: line record: {e}", p.factory);
        }
    }
}

/// The columns the status carries in `lines`: each factory with its record,
/// or why it has none.
pub fn columns(status: &View) -> Vec<Column> {
    status
        .lines
        .iter()
        .map(|l| {
            let record = match (&l.record, &l.problem) {
                (_, Some(why)) => Err(why.clone()),
                (Some(r), None) => Ok(r.clone()),
                (None, None) => Err("it has no record".to_owned()),
            };
            (l.factory.clone(), record)
        })
        .collect()
}

/// The landing page's panel of the line, from the status read at `now`.
/// Nothing when the status carries no records.
pub fn panel(status: Option<&View>, now: i64) -> String {
    let columns = status.map(columns).unwrap_or_default();
    if columns.is_empty() {
        return String::new();
    }
    let stale = columns
        .iter()
        .filter(|(_, r)| r.as_ref().is_ok_and(|r| queue::line::stale(r, now)))
        .count();
    let missing = columns.iter().filter(|(_, r)| r.is_err()).count();
    let head = match (stale, missing) {
        (0, 0) => "as of each factory's last pass".to_owned(),
        (s, m) => format!("{s} stale, {m} missing"),
    };
    let mut head_row = String::from("<th></th>");
    for (name, _) in &columns {
        let _ = write!(head_row, "<th>{}</th>", escape(name));
    }
    let mut rows = String::new();
    for (label, cells) in queue::line::rows(&columns, now) {
        let _ = write!(rows, "<tr><th>{label}</th>");
        for (c, (_, r)) in cells.iter().zip(&columns) {
            let problem = match r {
                Err(_) => true,
                Ok(r) => label == "Recorded" && queue::line::stale(r, now),
            };
            if problem {
                let _ = write!(
                    rows,
                    "<td><span class=\"problem\">{}</span></td>",
                    escape(c)
                );
            } else {
                let _ = write!(rows, "<td>{}</td>", escape(c));
            }
        }
        rows.push_str("</tr>\n");
    }
    format!(
        "<section class=\"panel\" id=\"line\">\n<div class=\"panel-head\"><h2>Line</h2>\
         <span>{head}</span></div>\n<div class=\"table-wrap\"><table>\n\
         <thead><tr>{head_row}</tr></thead>\n<tbody>\n{rows}</tbody></table></div>\n</section>\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pure half: one compact line, the same bytes the latest file gets
    /// with a newline after it and the history gets as its own line.
    #[test]
    fn text_is_one_compact_line_of_the_record() {
        let r = Record {
            factory: "tehas".to_owned(),
            at: 1_793_815_200,
            fresh_for: 1800,
            queue: None,
            shift: None,
            holds: None,
        };
        let line = text(&r).unwrap();
        assert_eq!(
            line,
            r#"{"factory":"tehas","at":1793815200,"fresh_for":1800,"queue":null,"shift":null}"#
        );
        assert!(!line.contains('\n'), "{line}");
    }
}
