//! The seam to the Interface (tehas-app/tehas-interface), which draws the
//! pages: this is the one module of the workshop that names its crates. The
//! page functions, the panels, the ticket page's parts and the served files
//! pass through it under their own names, and what they are drawn from is
//! converted here from industry's own types to the page models.
//!
//! A status and the gate's usage are public JSON documents, which the models
//! read as any reader does, so those go through their JSON. What only
//! industry holds (the activity, the cards, what the settings say) is
//! converted field by field. The usage and the line of seconds are converted
//! once as they arrive ([`Kept`]), since a page draws them every second.

use std::sync::{Arc, Mutex, MutexGuard};

use interface_model::achievements as cards;
use interface_model::status::View;
use interface_model::usage::{LiveLine, Usage};
use interface_model::{Endpoint, Known, LineRows, activity as acts};

use workshop_sync::{AchievementsKept, ActivityKept, Card, Cards, Head, Mark, Tokens};

pub use interface_model::{ObeyaLinks, TicketLinks, hello};
pub use interface_pages::{
    ASSETS_DIR, achievements_panel, activity_panel, assets, pages, ticket_parts, usage,
};

/// Names the release the pages belong to, which their foot writes: the
/// industry crate's version, which is what the release is tagged with.
/// `build.rs` reads it. It names the adapter too, the shipped entry's label
/// and web host: the pages say the label where a person reads the adapter's
/// name, and link a ticket only to that host. Without it they say "the
/// adapter" and link nothing.
pub fn name_release() {
    pages::set_version(env!("INDUSTRY_VERSION"));
    pages::set_adapter(port_site::entry::label(), port_site::entry::web_host());
}

/// The tag the Interface's crates are pinned at. `build.rs` reads it from the
/// root's `Cargo.toml`, the one place that names it.
pub const INTERFACE_TAG: &str = env!("INTERFACE_TAG");

/// `from` as the page model that reads the same JSON document, or why it is
/// not one.
fn reread<T: serde::de::DeserializeOwned>(
    what: &str,
    from: &impl serde::Serialize,
) -> Result<T, String> {
    serde_json::to_value(from)
        .and_then(serde_json::from_value)
        .map_err(|e| format!("{what} is not as the pages read it: {e}"))
}

/// The status as the pages read `industry status --json`.
pub fn status(v: &wire::View) -> Result<View, String> {
    reread("the status", v)
}

/// An alert's kind as a person reads it, the words of the landing page's
/// banner, for the chat's line of the same alert.
pub fn kind_word(kind: wire::alerts::Kind) -> &'static str {
    use interface_model::alerts::Kind;
    use wire::alerts::Kind as Ours;
    interface_pages::alerts::kind_word(match kind {
        Ours::Paused => Kind::Paused,
        Ours::Frozen => Kind::Frozen,
        Ours::HeldByOne => Kind::HeldByOne,
        Ours::Liveness => Kind::Liveness,
    })
}

/// The line's table at `now`, from the records `v` carries: which rows it
/// has and which record is stale are the queue's to say (`queue::line`).
pub fn line_rows(v: &wire::View, now: i64) -> LineRows {
    let columns = crate::record::columns(v);
    let is_stale = |r: &queue::line::Record| queue::line::stale(r, now);
    let stale = columns
        .iter()
        .filter(|(_, r)| r.as_ref().is_ok_and(is_stale))
        .count();
    let missing = columns.iter().filter(|(_, r)| r.is_err()).count();
    let head = match (stale, missing) {
        (0, 0) => "as of each factory's last pass".to_owned(),
        (s, m) => format!("{s} stale, {m} missing"),
    };
    let rows = queue::line::rows(&columns, now)
        .into_iter()
        .map(|(label, cells)| {
            let problem = |r: &Result<queue::line::Record, String>| match r {
                Err(_) => true,
                Ok(r) => label == "Recorded" && is_stale(r),
            };
            let cells = cells.into_iter().zip(&columns);
            let cells = cells.map(|(c, (_, r))| (c, problem(r))).collect();
            (label.to_owned(), cells)
        })
        .collect();
    LineRows {
        head,
        columns: columns.into_iter().map(|(name, _)| name).collect(),
        rows,
    }
}

/// What the settings say of the factories.
pub fn known(k: &workshop_sync::Known) -> Known {
    Known {
        factories: k.factories.clone(),
        repos: k.repos.clone(),
        endpoints: k
            .endpoints
            .iter()
            .map(|e| Endpoint {
                pool: e.pool.clone(),
                url: e.url.clone(),
                models: e.models.clone(),
            })
            .collect(),
    }
}

/// Where the panels' tickets link: the landing site's origin, once the
/// sign-in is set up, and the factories that have ticket pages.
pub fn ticket_links(landing: Option<String>, known: &workshop_sync::Known) -> TicketLinks {
    TicketLinks {
        landing,
        repos: known.repos.clone(),
    }
}

/// What millwright did, as its memory was last read.
pub fn activity(k: &ActivityKept) -> acts::Kept {
    let act = |a: &workshop_sync::Act| acts::Act {
        seq: a.seq,
        at: a.at,
        factory: a.factory.clone(),
        issue: a.issue,
        verb: a.verb.clone(),
        detail: a.detail.clone(),
    };
    acts::Kept {
        acts: k.acts.as_ref().map(|acts| acts.iter().map(act).collect()),
        failed: k.failed.clone(),
    }
}

fn tokens(t: Option<Tokens>) -> Option<cards::Tokens> {
    t.map(|t| cards::Tokens {
        input: t.input,
        output: t.output,
    })
}

fn card(c: Card) -> cards::Card {
    cards::Card {
        factory: c.factory,
        issue: c.issue,
        title: c.title,
        description: c.description,
        closed_at: c.closed_at,
        epic: c.epic,
        parts: c.parts,
        parts_done: c.parts_done,
        hours: c.hours,
        seconds: c.seconds,
        throughput: c.throughput,
        lines: c.lines,
        parts_per_day: c.parts_per_day,
        success: c.success,
        mark: match c.mark {
            Mark::Gold => cards::Mark::Gold,
            Mark::Silver => cards::Mark::Silver,
            Mark::Bronze => cards::Mark::Bronze,
            Mark::None => cards::Mark::None,
        },
        tokens: tokens(c.tokens),
    }
}

fn head(h: Head) -> cards::Head {
    cards::Head {
        factory: h.factory,
        epics: h.epics,
        tickets: h.tickets,
        uncredited: h.uncredited,
        hours: h.hours,
        tokens: tokens(h.tokens),
        success: h.success,
        unreadable: h.unreadable,
    }
}

/// The cards of the Achievements panel.
pub fn achievements(c: Cards) -> cards::Cards {
    cards::Cards {
        epics: c.epics.into_iter().map(card).collect(),
        tickets: c.tickets.into_iter().map(card).collect(),
        heads: c.heads.into_iter().map(head).collect(),
    }
}

/// When the reads behind the cards were made and why one failed, without
/// what they gave.
pub fn achievements_read(k: &AchievementsKept) -> cards::Kept {
    let factory = |f: &workshop_sync::Factory| cards::Factory {
        closed_at: f.closed_at,
        closed_failed: f.closed.as_ref().and_then(|c| c.failure().cloned()),
        history_at: f.history_at,
        history_failed: f.history.as_ref().and_then(|l| l.failure().cloned()),
    };
    cards::Kept {
        factories: k
            .factories
            .iter()
            .map(|(name, f)| (name.clone(), factory(f)))
            .collect(),
        history_off: k.history_off,
    }
}

/// The gate's answer as the token panel reads it.
pub fn usage_read(answer: &wire::Answer) -> Result<Usage, String> {
    Usage::read(reread("the gate's usage", answer)?)
}

/// What the token panel draws, converted once as it arrives. The board
/// keeps industry's own of both.
#[derive(Default)]
pub struct Kept {
    usage: Mutex<Option<Arc<Usage>>>,
    live: Mutex<Option<Seconds>>,
}

/// The last line of seconds a page drew.
struct Seconds {
    /// The line it was made from, which says whether a newer one came.
    from: Arc<wire::LiveLine>,
    /// None when that line did not read.
    drawn: Option<Arc<LiveLine>>,
}

impl Kept {
    /// Keeps `usage`, the answer the board keeps from now on.
    pub fn set_usage(&self, usage: Arc<Usage>) {
        *lock(&self.usage) = Some(usage);
    }

    /// The last answer kept.
    pub fn usage(&self) -> Option<Arc<Usage>> {
        lock(&self.usage).clone()
    }

    /// `line`, the one the board keeps, as the panel draws it: converted the
    /// first time it is asked for, and kept until another comes. One that
    /// does not read is logged once and draws no line.
    pub fn live(&self, line: &Arc<wire::LiveLine>) -> Option<Arc<LiveLine>> {
        let mut kept = lock(&self.live);
        if let Some(k) = &*kept
            && Arc::ptr_eq(&k.from, line)
        {
            return k.drawn.clone();
        }
        let drawn = reread("the gate's live line", &**line)
            .map_err(|e| eprintln!("industry-workshop: {e}"))
            .ok()
            .map(Arc::new);
        *kept = Some(Seconds {
            from: Arc::clone(line),
            drawn: drawn.clone(),
        });
        drawn
    }
}

/// A std mutex's guard, poison or not: every value behind one here is whole
/// between statements.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The document industry publishes is one the pages read, with each part
    /// they draw in it.
    #[test]
    fn the_published_status_reads_as_the_pages_model() {
        let sample = include_str!("../../../api/status.sample.json");
        let wire: wire::View = serde_json::from_str(sample).unwrap();
        let drawn = status(&wire).unwrap();
        assert_eq!(drawn, serde_json::from_str(sample).unwrap());
        assert_eq!(drawn.pools.len(), wire.pools.len());
        assert_eq!(drawn.lines.len(), wire.lines.len());
    }

    /// Each kind of an alert, the one word of the status that both sides read
    /// as an enum: a status with a kind the pages do not know reads as none,
    /// and the page then draws no pool. The list and the match that holds it
    /// whole are written from the same names, so a kind that is not here does
    /// not compile.
    #[test]
    fn every_kind_of_alert_converts() {
        macro_rules! every {
            ($($kind:ident),+) => {{
                let _whole = |k: wire::alerts::Kind| match k {
                    $(wire::alerts::Kind::$kind => (),)+
                };
                [$(wire::alerts::Kind::$kind),+]
            }};
        }
        let kinds = every![Paused, Frozen, HeldByOne, Liveness];
        let sample = include_str!("../../../api/status.sample.json");
        let mut wire: wire::View = serde_json::from_str(sample).unwrap();
        wire.pools[0].factories[0].alerts = kinds
            .map(|kind| wire::alerts::Alert {
                kind,
                since: 1,
                text: "Text.".to_owned(),
                link: String::new(),
            })
            .into();
        let drawn = status(&wire).unwrap();
        let words: Vec<&str> = drawn.pools[0].factories[0]
            .alerts
            .iter()
            .map(|a| a.kind.word())
            .collect();
        assert_eq!(words, kinds.map(wire::alerts::Kind::word));
    }

    /// A line of seconds is converted once, and a newer one takes its place.
    #[test]
    fn a_live_line_is_converted_once_until_another_comes() {
        let line = |at: &str| {
            let v =
                serde_json::json!({"at": at, "live_at": null, "in_flight": [], "seconds": null});
            Arc::new(serde_json::from_value::<wire::LiveLine>(v).unwrap())
        };
        let (one, same_words) = (line("2026-11-03T12:00:00Z"), line("2026-11-03T12:00:00Z"));
        let kept = Kept::default();
        let first = kept.live(&one).unwrap();
        assert!(Arc::ptr_eq(&first, &kept.live(&one).unwrap()));
        assert!(!Arc::ptr_eq(&first, &kept.live(&same_words).unwrap()));
        let next = kept.live(&line("2026-11-03T12:00:01Z")).unwrap();
        assert_eq!(next.at, "2026-11-03T12:00:01Z");
    }
}
