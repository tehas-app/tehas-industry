//! The page of a view an annex's embedded plugin opens as a page
//! (docs/specs/2026-12-01-ui-layer.md, section 5): `/v/<part>/<view>` on
//! the landing site, the part being the annex whose package embeds the
//! plugin. The page holds one frame the size of the page, from the copy
//! industry vouched for, told the factory it was opened for by the
//! `factory` query, when the annex is on for that factory (#2587). The
//! bar never frames such a view: it links to this page once for each
//! factory the annex is on for ([`App::page_links`]).

use super::*;

impl App {
    /// The factories annex `annex` is on for ([`App::annex_on_for`]), by
    /// name. None for an annex whose door is shut.
    pub(crate) fn annex_factories(&self, annex: &str) -> Vec<&str> {
        self.board
            .tabs
            .keys()
            .map(String::as_str)
            .filter(|f| self.annex_on_for(annex, f))
            .collect()
    }

    /// Whether annex `annex` is on for factory `f`: a factory this
    /// workshop runs that the annex, one whose door this run holds, serves.
    pub(super) fn annex_on_for(&self, annex: &str, f: &str) -> bool {
        self.board.tabs.contains_key(f) && self.door(annex).is_some_and(|d| d.access.serves(f))
    }
}
