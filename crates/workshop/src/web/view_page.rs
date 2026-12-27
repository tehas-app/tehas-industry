//! The page of a view an annex's embedded plugin opens as a page
//! (docs/specs/2026-12-01-ui-layer.md, section 5): `/v/<part>/<view>` on
//! the landing site, the part being the annex whose package embeds the
//! plugin. The page holds one frame the size of the page, from the copy
//! industry vouched for, told the factory it was opened for by the
//! `factory` query, when the annex is on for that factory (#2587). The
//! bar never frames such a view: it links to this page once for each
//! factory the annex is on for ([`App::page_links`]).

use super::view_lists::PluginView;
use super::*;

/// The view Obeya's package has its room as.
const ROOM: &str = "room";

/// The address of view `view` of annex `part` for factory `f`.
fn opened_for(part: &str, view: &str, f: &str) -> String {
    let at = P_VIEW_PAGE.replace("{part}", part).replace("{view}", view);
    format!("{at}?factory={f}")
}

/// The address of Obeya's room for factory `f`.
pub(super) fn room_of(f: &str) -> String {
    opened_for(settings::view::annex::NAME, ROOM, f)
}

/// The one view of `views` that `part` and `view` name and that its
/// manifest opens as a page: the annex's, by the view's id. None when no
/// view is one, and when two plugins of the annex both give one by that
/// id, so an address never picks one of two.
pub(crate) fn page_view<'v>(
    views: &'v [PluginView],
    part: &str,
    view: &str,
) -> Option<&'v PluginView> {
    let mut named = views
        .iter()
        .filter(|v| v.page && v.annex == part && v.id == view);
    let one = named.next()?;
    named.next().is_none().then_some(one)
}

impl App {
    /// The page of view `view` of annex `part` for the person signed in
    /// as `who`, or 404: a view that is not one the bar frames now or
    /// that its manifest does not open as a page, one of an annex whose door
    /// is shut, which none of its calls would reach, and a `factory` that is
    /// empty, not known here, not one they may read or not one the annex is
    /// on for.
    pub(super) fn view_page(
        &self,
        part: &str,
        view: &str,
        query: &str,
        who: &Reader,
    ) -> Response<Out> {
        let views = self.plugin_views();
        let Some(v) = page_view(&views, part, view) else {
            return not_found();
        };
        if self.door(part).is_none() {
            return not_found();
        }
        let factory = match param(query, "factory") {
            None => None,
            Some(f) if who.may.has(f) && self.annex_on_for(part, f) => Some(f.to_owned()),
            Some(_) => return not_found(),
        };
        let frame = pages::PluginFrame {
            name: v.plugin.clone(),
            origin: v.origin.clone(),
            version: v.version.clone(),
            src: v.src(),
            annex: v.annex.clone(),
            view: v.id.clone(),
        };
        let path = P_VIEW_PAGE.replace("{part}", part).replace("{view}", view);
        let shell = self.shell_bar(&path, who, "");
        let frames = shell
            .entries
            .iter()
            .filter_map(|e| e.view.as_ref())
            .chain(std::iter::once(&frame));
        page_under(
            &framing_policy(frames),
            pages::view_page(&frame, &v.label, factory.as_deref(), Some(&shell)),
        )
    }

    /// `entries`, the bar's, with each frame of a view that its manifest
    /// opens as a page, one of `plugins`, put as links to its own route
    /// in its place: one for each factory the annex is on for and `who` may
    /// read, which the link names, so the page tells the view its factory. A
    /// page view is never drawn inline in the bar, and with no factory it has
    /// no link.
    pub(super) fn page_links(
        &self,
        entries: Vec<pages::MenuEntry>,
        plugins: &[PluginView],
        path: &str,
        prefix: &str,
        who: &Reader,
    ) -> Vec<pages::MenuEntry> {
        let mut out = Vec::with_capacity(entries.len());
        for e in entries {
            let page = e.view.as_ref().filter(|f| {
                plugins
                    .iter()
                    .any(|p| p.page && p.annex == f.annex && p.plugin == f.name && p.id == f.view)
            });
            let Some(frame) = page else {
                out.push(e);
                continue;
            };
            let at = P_VIEW_PAGE
                .replace("{part}", &frame.annex)
                .replace("{view}", &frame.view);
            let mut on = self.annex_factories(&frame.annex);
            on.retain(|f| who.may.has(f));
            let several = on.len() > 1;
            for f in on {
                let label = if several {
                    format!("{f} · {}", e.label)
                } else {
                    e.label.clone()
                };
                out.push(pages::MenuEntry {
                    label,
                    href: format!("{prefix}{}", opened_for(&frame.annex, &frame.view, f)),
                    current: !several && path == at,
                    annex: e.annex.clone(),
                    view: None,
                });
            }
        }
        out
    }

    /// The factories for which [`App::view_page`] answers `who` with Obeya's
    /// room: none while no copy of its view is vouched for or its door is shut.
    pub(super) fn obeya_rooms(&self, who: &Reader) -> BTreeSet<String> {
        let obeya = settings::view::annex::NAME;
        if page_view(&self.plugin_views(), obeya, ROOM).is_none() {
            return BTreeSet::new();
        }
        let on = self.annex_factories(obeya).into_iter();
        on.filter(|f| who.may.has(f)).map(str::to_owned).collect()
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    fn view(annex: &str, plugin: &str, id: &str, page: bool) -> PluginView {
        PluginView {
            annex: annex.to_owned(),
            plugin: plugin.to_owned(),
            id: id.to_owned(),
            entry: "dist/view/index.html".to_owned(),
            label: "Room".to_owned(),
            order: 450,
            origin: "http://plant-a-view.tehas".to_owned(),
            version: String::new(),
            page,
        }
    }

    #[test]
    fn an_address_names_one_page_view_of_its_annex_or_none() {
        let views = [
            view("plant-a", "room", "room", true),
            view("plant-a", "room", "wall", false),
            view("plant-b", "room", "room", true),
            view("plant-a", "till", "main", true),
            view("plant-a", "pin", "main", true),
        ];
        let got = |part: &str, id: &str| {
            page_view(&views, part, id).map(|v| (v.annex.as_str(), v.plugin.as_str()))
        };
        assert_eq!(got("plant-a", "room"), Some(("plant-a", "room")));
        assert_eq!(got("plant-b", "room"), Some(("plant-b", "room")));
        // Not a page, not this annex's, or two plugins giving one id.
        assert_eq!(got("plant-a", "wall"), None);
        assert_eq!(got("plant-c", "room"), None);
        assert_eq!(got("plant-a", "main"), None);
        assert_eq!(got("plant-a", "ghost"), None);
    }
}
