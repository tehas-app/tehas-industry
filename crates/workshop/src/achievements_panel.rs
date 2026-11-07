//! The drawing of the Achievements panel: what the factories finished in the
//! last 7 days, as the landing page's panel and as each factory's own
//! (`docs/specs/2026-11-03-achievements.md`, "The panel"). The cards are
//! [`super::cards`]; this only draws them, per request, as
//! `activity::section` is drawn.
//!
//! Every value the panel shows goes through `pages::escape`: an issue's title
//! and body are text from GitHub, and must not become markup.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde_json::Value;

use super::{Card, Cards, Factory, Head, History, Kept, Lines, Mark, RATE_WHOLE};
use crate::pages::{self, escape};
use crate::usage::{self, ago};

/// The most cards one group draws. The rest are named in a line under it.
pub const GROUP_MAX: usize = 24;

/// The longest reason the page prints for a read that broke. The reason comes
/// from the gate's own words, and a page is not where a whole stack trace
/// belongs; the operator's log keeps the whole of it.
const MAX_FAILURE_REASON: usize = 120;

impl Mark {
    /// The class the medal is drawn with: a colour of its own in both themes,
    /// never the only thing that says which mark it is.
    pub fn class(self) -> &'static str {
        match self {
            Mark::Gold => "ach-gold",
            Mark::Silver => "ach-silver",
            Mark::Bronze => "ach-bronze",
            Mark::None => "ach-none-mark",
        }
    }
}

impl Factory {
    /// The history the cards are built from: `None` for a factory the gate
    /// says has none, which is not an empty list, and `None` before the first
    /// read.
    pub fn history_lines(&self) -> History<'_> {
        self.history
            .as_ref()
            .filter(|l| !l.none())
            .map(Lines::lines)
    }

    /// The closed issues the cards are built from: those of the last read that
    /// worked, or none before the first.
    pub fn closed_issues(&self) -> &[Value] {
        self.closed.as_ref().map_or(&[], |c| c.issues())
    }
}

/// What the panel has to draw.
pub enum Panel<'a> {
    /// No factory of the page has been read yet.
    Unread,
    Read {
        /// The cards of every factory the page shows, from [`super::cards`].
        cards: &'a Cards,
        /// The same set as it was read, for "read N ago" and the failures.
        kept: &'a Kept,
        /// Why a factory's `by_issue` rows would not read, by factory. The
        /// tokens line is then left out, and the note says why, so the
        /// omission is not read as a factory that spent nothing.
        tokens_failed: &'a BTreeMap<String, String>,
        /// Each factory's `owner/name`, so a card's title links to its issue.
        repos: &'a BTreeMap<String, String>,
        /// The page's factories, in order. The landing page passes all of
        /// them; a factory's page passes that one.
        factories: &'a [String],
        /// Whether the tabs are drawn: the landing page has them, a factory's
        /// page has none.
        tabs: bool,
        /// When the panel is drawn, in seconds since the epoch.
        now: i64,
    },
}

/// The panel as the landing page and a factory's page hold it. The id and the
/// heading are what `pages::tabs` puts in the menu.
pub fn section(v: &Panel<'_>) -> String {
    format!(
        "<section class=\"panel achievements\" id=\"achievements\"><div class=\"panel-head\">\
         <h2>Achievements</h2><span>What the factories finished in the last 7 days</span>\
         </div>\n{}</section>\n",
        body(v)
    )
}

/// What goes inside the panel's section.
pub fn body(v: &Panel<'_>) -> String {
    let Panel::Read {
        cards,
        kept,
        tokens_failed,
        repos,
        factories,
        tabs,
        now,
    } = v
    else {
        return "<p class=\"lede pad\">The achievements have not been read yet. Each \
                factory's closed issues and history are read every 10 minutes.</p>\n"
            .to_owned();
    };
    let mut out = String::new();
    if let Some(note) = notes(kept, tokens_failed, factories, *now) {
        let _ = writeln!(out, "<p class=\"usage-note\">{note}</p>");
    }
    out.push_str("<div class=\"ach-body\">\n");
    if *tabs && factories.len() > 1 {
        out.push_str(&switch(factories));
    }
    for tab in tabs_of(*tabs, factories) {
        out.push_str(&one(&tab, cards, kept, *now, *tabs, repos));
    }
    out.push_str("</div>\n");
    out
}

/// One tab of the panel: its key ("" is All) and its name.
struct Tab {
    key: String,
    name: String,
}

/// The tabs to draw: All and one per factory on the landing page, the factory
/// alone on its own page. With no factory to draw there is no tab: an unnamed
/// one would resolve to the All head and print the whole industry's numbers
/// under a blank name.
fn tabs_of(tabs: bool, factories: &[String]) -> Vec<Tab> {
    if !tabs {
        return factories
            .first()
            .cloned()
            .map(|only| {
                vec![Tab {
                    key: only.clone(),
                    name: only,
                }]
            })
            .unwrap_or_default();
    }
    let mut out = vec![Tab {
        key: String::new(),
        name: "All".to_owned(),
    }];
    out.extend(factories.iter().map(|f| Tab {
        key: f.clone(),
        name: f.clone(),
    }));
    out
}

/// The radio inputs: All checked, then each factory in its order. With no
/// script every tab's content is in the page and the radios switch it with CSS,
/// as the activity panel does.
fn switch(factories: &[String]) -> String {
    let mut out = String::from(
        "<fieldset class=\"usage-switch ach-switch\"><legend>Factory</legend>\
         <label><input type=\"radio\" name=\"achievements\" value=\"\" checked>All</label>",
    );
    for f in factories {
        let e = escape(f);
        let _ = write!(
            out,
            "<label><input type=\"radio\" name=\"achievements\" value=\"{e}\">{e}</label>"
        );
    }
    out.push_str("</fieldset>\n");
    out
}

/// One tab: its head line, then Epics and then Tickets. `repos` names the
/// repository of each factory, so a card's title links to its issue.
fn one(
    tab: &Tab,
    cards: &Cards,
    kept: &Kept,
    now: i64,
    tabs: bool,
    repos: &BTreeMap<String, String>,
) -> String {
    let mine = |c: &Card| tab.key.is_empty() || c.factory == tab.key;
    let epics: Vec<&Card> = cards.epics.iter().filter(|c| mine(c)).collect();
    let tickets: Vec<&Card> = cards.tickets.iter().filter(|c| mine(c)).collect();
    let head = cards
        .heads
        .iter()
        .find(|h| h.factory.as_deref().unwrap_or_default() == tab.key);
    format!(
        "<div class=\"ach-tab\" data-tab=\"{}\">{}{}{}</div>\n",
        escape(&tab.key),
        heading(&tab.name, tabs),
        head_line(head, &tab.name),
        groups(&epics, &tickets, kept, &tab.key, now, repos),
    )
}

/// A tab's own heading, which the script hides when it drew the tabs.
fn heading(name: &str, tabs: bool) -> String {
    if tabs {
        format!("<h3>{}</h3>\n", escape(name))
    } else {
        String::new()
    }
}

/// The head line of a tab: epics, tickets, active hours, tokens of the 7 days
/// and the share of cycles that went through. A factory with no history says so
/// in place of hours and success.
fn head_line(head: Option<&Head>, name: &str) -> String {
    let who = escape(name);
    let Some(head) = head else {
        return format!(
            "<p class=\"ach-head\">{who} has not been read yet: its closed issues and its \
             history are read every 10 minutes.</p>\n",
        );
    };
    let mut said = format!(
        "<b>{}</b> {} and <b>{}</b> {} finished",
        head.epics,
        if head.epics == 1 { "epic" } else { "epics" },
        head.tickets,
        if head.tickets == 1 {
            "ticket"
        } else {
            "tickets"
        }
    );
    // `hours` is `None` exactly when the history gave nothing to count, which
    // is not a factory that did nothing: the hours, the throughput and the
    // success are not known, and are not 0.
    let Some(h) = head.hours else {
        return format!(
            "<p class=\"ach-head\">{said}. {who} has no history, so its hours, its \
             throughput and its success are not known, and are not 0.</p>\n",
        );
    };
    let _ = write!(said, ", <b>{h:.1}</b> active hours");
    if let Some(t) = head.tokens {
        let _ = write!(
            said,
            ", <b>{}</b> tokens for the 7 days ({} output, {} input)",
            usage::full(t.output.saturating_add(t.input)),
            usage::full(t.output),
            usage::full(t.input)
        );
    }
    if let Some(p) = head.success {
        let _ = write!(said, ", <b>{p}%</b> of cycles went through");
    }
    if let Some(n) = head.unreadable.filter(|n| *n > 0) {
        let _ = write!(
            said,
            ", and the panel could not read <b>{n}</b> of its history lines"
        );
    }
    format!("<p class=\"ach-head\">{said}.</p>\n")
}

/// The two groups of one tab, Epics then Tickets.
fn groups(
    epics: &[&Card],
    tickets: &[&Card],
    kept: &Kept,
    tab: &str,
    now: i64,
    repos: &BTreeMap<String, String>,
) -> String {
    format!(
        "{}{}",
        group("Epic", "Epics", epics, kept, tab, now, repos),
        group("Ticket", "Tickets", tickets, kept, tab, now, repos)
    )
}

/// One group: its heading and count, its cards four on a row, and at most
/// [`GROUP_MAX`] of them, then a line naming the rest. A group with none says
/// so. `kept` says which factory's read failed, so a card's line can say when.
fn group(
    one: &str,
    name: &str,
    cards: &[&Card],
    kept: &Kept,
    tab: &str,
    now: i64,
    repos: &BTreeMap<String, String>,
) -> String {
    let many = format!("{}s", one.to_lowercase());
    if cards.is_empty() {
        return format!(
            "<div class=\"ach-group-wrap\"><h4 class=\"ach-group\">{name}</h4>\
             <p class=\"ach-none\">No {many} finished in the last 7 days.</p></div>\n"
        );
    }
    let head = format!(
        "<h4 class=\"ach-group\">{name} <span class=\"ach-count\">{}</span></h4>\n",
        cards.len()
    );
    let mut grid = String::new();
    for c in cards.iter().copied().take(GROUP_MAX) {
        grid.push_str(&card(
            c,
            kept,
            tab,
            now,
            repos.get(&c.factory).map(String::as_str),
        ));
    }
    // The rest, named only when there is one: a group that filled its 24 says
    // nothing, rather than "and 0 more tickets".
    let more = cards
        .len()
        .checked_sub(GROUP_MAX)
        .filter(|n| *n > 0)
        .map(|n| format!("<p class=\"ach-more\">and {n} more {many}</p>\n"))
        .unwrap_or_default();
    format!(
        "<div class=\"ach-group-wrap\">{head}<ul class=\"ach-grid\">\n{grid}</ul>{more}</div>\n"
    )
}

/// One card: its linked title, its description, and its numbers. `repo` is the
/// factory's `owner/name`, when the settings know one: the title links to the
/// issue only then, and never by a name made out of what GitHub printed.
fn card(c: &Card, kept: &Kept, tab: &str, now: i64, repo: Option<&str>) -> String {
    let title = c.title.trim();
    let title = if title.is_empty() {
        format!("#{}", c.issue)
    } else {
        title.to_owned()
    };
    let mut out = format!(
        "<li class=\"ach-card{}\"><p class=\"ach-title\">{}<b class=\"ach-name\">{}</b>",
        if c.epic { " is-epic" } else { "" },
        link_to(repo, c.issue),
        escape(&title),
    );
    if c.epic {
        let _ = write!(
            out,
            "<span class=\"ach-epic\">epic, {} of {} parts</span>",
            c.parts_done,
            c.parts.len()
        );
    }
    if tab.is_empty() {
        // The All tab names the factory; a factory's own tab never does.
        let _ = write!(
            out,
            "<span class=\"ach-factory\">{}</span>",
            escape(&c.factory)
        );
    }
    out.push_str("</p>\n");
    if !c.description.is_empty() {
        let _ = writeln!(out, "<p class=\"ach-desc\">{}</p>", escape(&c.description));
    }
    out.push_str(&figures(c, kept, now));
    out.push_str("</li>\n");
    out
}

/// A card's numbers, in the design's order: active hours, throughput with what
/// it is made of under it, success with its medal, tokens when they are
/// recorded, and how long ago it was closed. A number the factory's history
/// cannot give is left out, never drawn as 0.
fn figures(c: &Card, kept: &Kept, now: i64) -> String {
    let mut out = String::from("<dl class=\"ach-num\">");
    if let Some(h) = c.hours {
        let _ = write!(out, "<dt>Active</dt><dd><b>{h:.1} h</b></dd>");
    }
    // An epic's rate is its parts per active day, a ticket's its changed lines
    // per active hour. Both carry what they are made of underneath, so a
    // reader can check the rate.
    if let Some(p) = c.parts_per_day {
        let _ = write!(
            out,
            "<dt>Throughput</dt><dd><b>{}</b> parts/day <span class=\"quiet\">{}</span></dd>",
            written(p),
            under(c)
        );
    } else if let Some(t) = c.throughput {
        let _ = write!(
            out,
            "<dt>Throughput</dt><dd><b>{}</b> lines/h <span class=\"quiet\">{}</span></dd>",
            written(t),
            under(c)
        );
    }
    if let Some(p) = c.success {
        let _ = write!(
            out,
            "<dt>Success</dt><dd><b>{p}%</b><span class=\"ach-mark {}\"><i aria-hidden=\"true\"></i>{}</span></dd>",
            c.mark.class(),
            c.mark.word().unwrap_or("")
        );
    }
    if let Some(t) = c.tokens {
        let _ = write!(
            out,
            "<dt>Tokens</dt><dd>{} output, {} input</dd>",
            usage::full(t.output),
            usage::full(t.input)
        );
    }
    let _ = write!(
        out,
        "<dt>Closed</dt><dd>{}{}</dd>",
        pages::when(c.closed_at, now),
        failed(kept, c, now)
    );
    out.push_str("</dl>\n");
    out
}

/// What a throughput is made of: an epic names the parts it closed, a ticket
/// its changed lines, each in the active hours the rate is divided by.
fn under(c: &Card) -> String {
    let span = c.hours.map(|h| format!(" in {h:.1} h")).unwrap_or_default();
    if c.epic {
        format!("{} of {} parts{span}", c.parts_done, c.parts.len())
    } else {
        let lines = c.lines.map_or_else(
            || "no merged pull request".to_owned(),
            |l| usage::plural(l, "line"),
        );
        format!("{lines}{span}")
    }
}

/// When a card's read failed, beside the close time it was drawn from: the
/// panel keeps its last cards, so it must say which of them are not new. Only
/// when the card is older than the failure, since a card drawn after it is
/// already the newest the page has.
fn failed(kept: &Kept, c: &Card, now: i64) -> String {
    let Some(at) = kept
        .factories
        .get(&c.factory)
        .and_then(|f| f.closed.as_ref())
        .and_then(|closed| closed.failure())
        .map(|(_, at)| *at)
    else {
        return String::new();
    };
    if c.closed_at > at {
        return String::new();
    }
    format!(
        "<span class=\"ach-stale\">read failed {}</span>",
        ago(now.saturating_sub(at).max(0))
    )
}

/// A rate as the panel writes it: whole at or above [`RATE_WHOLE`], one decimal
/// below. The rule the token panel's own headline uses, at the cards' scale.
fn written(n: f64) -> String {
    if n >= RATE_WHOLE {
        usage::full(n.round() as u64)
    } else {
        format!("{n:.1}")
    }
}

/// A failure reason as the page may print it: the first `MAX_FAILURE_REASON`
/// characters, so one verb's error text cannot set the size of the landing page.
fn reason(why: &str) -> String {
    let cut: String = why.chars().take(MAX_FAILURE_REASON).collect();
    if cut.chars().count() < why.chars().count() {
        return format!("{cut}…");
    }
    cut
}

/// The oldest of the two reads of one factory, for "read N ago": neither
/// number is newer than this says.
fn read_at(f: &Factory) -> Option<i64> {
    match (f.closed_at, f.history_at) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The line at the head of the panel: how long ago the reads were made, and
/// which factory's read failed and when. `None` when there is nothing to say.
fn notes(
    kept: &Kept,
    tokens_failed: &BTreeMap<String, String>,
    factories: &[String],
    now: i64,
) -> Option<String> {
    let read: Vec<(&str, &Factory)> = factories
        .iter()
        .filter_map(|n| kept.factories.get(n).map(|f| (n.as_str(), f)))
        .collect();
    let mut out = String::new();
    // The oldest read of any factory shown: no number on the page is newer than
    // this says. `ago` carries no period, so the sentence adds its own.
    if let Some(at) = read.iter().filter_map(|(_, f)| read_at(f)).min() {
        let _ = write!(out, "Read {}.", ago(now.saturating_sub(at).max(0)));
    }
    for (name, f) in &read {
        let who = escape(name);
        if let Some((why, at)) = f.closed.as_ref().and_then(|c| c.failure()) {
            let _ = write!(
                out,
                " {who}'s closed issues did not read ({}): {}. Its cards are the last they gave.",
                ago(now.saturating_sub(*at).max(0)),
                escape(&reason(why))
            );
        }
        if let Some((why, at)) = f.history.as_ref().and_then(|l| l.failure()) {
            let _ = write!(
                out,
                " {who}'s history did not read ({}): {}.",
                ago(now.saturating_sub(*at).max(0)),
                escape(&reason(why))
            );
        }
    }
    for name in factories {
        if let Some(why) = tokens_failed.get(name) {
            let _ = write!(
                out,
                " {}'s tokens did not read: {}.",
                escape(name),
                escape(&reason(why))
            );
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A card's issue, linked where the settings know the factory's repository and
/// that repository is a plain `owner/name` the URL can carry. With neither
/// there is no link: the number stands alone, and the drawing never makes a URL
/// out of text that came out of GitHub.
fn link_to(repo: Option<&str>, issue: u64) -> String {
    pages::issue_link(
        "ach-issue",
        repo.and_then(|r| linkable(r).then_some(r)),
        issue,
    )
}

/// Whether `repo` may stand in a GitHub URL: `owner/name` as the settings check
/// it, and neither segment carrying a dot. `settings::is_repo` lets a dot into
/// a segment, so it accepts a host-shaped owner such as `evil.com/x` and a `..`
/// segment; both would walk a card's link off a GitHub repository. A real
/// `owner/name` has no dot in either segment.
fn linkable(repo: &str) -> bool {
    settings::is_repo(repo) && repo.split('/').all(|part| !part.contains('.'))
}
