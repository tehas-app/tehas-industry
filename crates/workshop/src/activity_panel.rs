//! The drawing of millwright's activity panel on the landing page, from
//! what `activity` read. Pure: the clock is passed in.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::pages::{self, escape};
use workshop_sync::{Act, ActivityKept as Kept, latest};

/// How long a row's why may run before it is cut, in characters. Every row
/// reads as one short line; the whole text stays in the row's title.
pub const LINE: usize = 160;

/// `detail` as one line of at most `LINE` characters: its first line, its
/// spaces run together, cut at a word with an ellipsis when it is longer.
/// The second is true when something was left out. The cut is the one the
/// achievements cards make too, through [`pages::cut_to_words`], so the two
/// panels round the same words the same way.
pub fn line(detail: &str) -> (String, bool) {
    let first = detail.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let words: Vec<&str> = first.split_whitespace().collect();
    let joined = words.join(" ");
    // The row carries the whole detail in its title attribute whenever the
    // detail is not exactly what it prints, so `more` answers that question
    // rather than the cut's.
    let more = detail.trim() != joined;
    if joined.chars().count() <= LINE {
        return (joined, more);
    }
    let (out, _) = pages::cut_to_words(&words, LINE, true);
    (out, true)
}

/// A moment as a `<time>`, with how long ago it was: the achievements cards
/// print theirs through the same [`pages::when`].
fn when(at: i64, now: i64) -> String {
    pages::when(at, now)
}

fn row(a: &Act, links: &pages::TicketLinks<'_>, now: i64) -> String {
    // The activity row's own ticket, with no issue as `0`: a row of the factory
    // itself names nothing and is drawn as the factory, so it never links.
    let ticket = match a.issue {
        0 => "<span class=\"act-ticket quiet\">factory</span>".to_owned(),
        n => pages::issue_link("act-ticket", links.href(&a.factory, n).as_deref(), n),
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
fn tab(name: &str, key: &str, acts: &[&Act], links: &pages::TicketLinks<'_>, now: i64) -> String {
    let rows: String = acts.iter().map(|a| row(a, links, now)).collect();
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
/// `links` says where a ticket links: its ticket page on the factory's site.
pub fn section(
    kept: &Kept,
    factories: &BTreeSet<String>,
    links: &pages::TicketLinks<'_>,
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
    out.push_str(&tab("All", "", &latest(acts, None), links, now));
    for f in factories {
        out.push_str(&tab(f, f, &latest(acts, Some(f)), links, now));
    }
    out.push_str("</div></section>\n");
    out
}
