//! `GET /v1/annexes`: every annex the settings register, with what the
//! program needs to draw and serve its views (the design's 2.4 endpoint
//! 30). Each word is the one industry's own pages go by.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::State;
use axum::response::Response;
use interface_model::annexes::Annex;
use serde::Serialize;
use wire::view_list::{PlaceKind, SourceKind, View};

use super::{Inside, answer, as_browser};
use crate::web::App;

pub(super) async fn h_annexes(State(s): State<Arc<Inside>>) -> Response {
    answer(&of(&s.app))
}

/// The answer: the Interface's `Annexes`, each annex with one field more than
/// the pinned model has. The model's own takes its place when the pin has it.
#[derive(Serialize)]
struct Told {
    annexes: Vec<ToldAnnex>,
}

#[derive(Serialize)]
struct ToldAnnex {
    #[serde(flatten)]
    annex: Annex,
    /// The surfaces its own list puts in the menu, in the list's order, while
    /// the poll keeps the list. An embedded plugin's views are the vouched
    /// copy's to name, never a list's.
    menu: Vec<MenuView>,
}

/// One view of a list for the menu. `{factory}` in the path is not filled in:
/// which factory it is depends on the person who reads the menu.
#[derive(Serialize)]
struct MenuView {
    id: String,
    title: String,
    order: u64,
    path: String,
}

fn menu_view(v: View) -> Option<MenuView> {
    let drawn = v.place.kind == PlaceKind::Menu && v.source.kind == SourceKind::Surface;
    drawn.then_some(MenuView {
        id: v.id,
        title: v.title,
        order: v.place.order,
        path: v.source.path,
    })
}

/// The annexes in the registry's order. One with no origin registered is
/// left out: there is nowhere to send a browser. The pins are read once, so
/// they are all of the same settings.
fn of(app: &App) -> Told {
    let views = app.view_annexes.get();
    let mut pins = views.map(|(_, pins)| pins.all()).unwrap_or_default();
    let mut kept: BTreeMap<_, _> = app.view_lists.fresh(net::now()).into_iter().collect();
    let annexes = app.view_lists.annexes().iter().filter_map(|a| {
        let annex = Annex {
            name: a.name.clone(),
            origin: a.origin.clone()?,
            view_origin: app
                .view_site(&a.name)
                .and_then(|o| as_browser(&o))
                .map(|(origin, _)| origin),
            served: views.is_some_and(|(on, _)| on.contains(&a.name)),
            pinned: pins.remove(&a.name),
            factories: app
                .annex_factories(&a.name)
                .into_iter()
                .map(str::to_owned)
                .collect(),
        };
        let list = kept.remove(&a.name).map(|read| read.list.views);
        let menu = list.into_iter().flatten().filter_map(menu_view).collect();
        Some(ToldAnnex { annex, menu })
    });
    Told {
        annexes: annexes.collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use super::*;
    use crate::web::ViewListAnnexes;
    use workshop_sync::Store;

    /// One answer reads the settings' pins once, however many annexes there
    /// are: settings that move after the read are the next answer's.
    #[test]
    fn one_answer_is_of_one_read_of_the_pins() {
        let dir = testing::TestDir::new("inside-annexes-pins");
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        let none = std::iter::empty::<(&str, &Path)>();
        let (name, example) = settings::workshop_files(&example, none).unwrap().remove(0);
        let file = dir.path().join(name);
        let example = String::from_utf8(example).unwrap();
        let names = ["memo", "notes", "plans"];
        let pinning = move |n: usize| {
            let mut text = example.clone();
            for name in names {
                text.push_str(&format!(
                    "\n[annex.{name}]\nrepo = \"acme/{name}\"\nurl = \"http://{name}.example.org\"\n\
                     grants = [\"person\"]\n\n[annex.{name}.release]\ntag = \"v1.0.{n}\"\n\
                     key = \"release.pub\"\n"
                ));
            }
            std::fs::write(&file, text).unwrap();
        };
        pinning(0);
        let reads = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&reads);
        let moves = move || pinning(counted.fetch_add(1, SeqCst) + 1);
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = App::new(store, notify, Vec::new());
        app.view_list_annexes(ViewListAnnexes::read_from(dir.path(), &names, moves));
        for n in 0..2 {
            let told = of(&app).annexes;
            let pins: Vec<_> = told.iter().map(|a| a.annex.pinned.as_deref()).collect();
            let want = format!("v1.0.{n}");
            assert_eq!(pins, [Some(want.as_str()); 3]);
            assert_eq!(reads.load(SeqCst), n + 1);
        }
    }
}
