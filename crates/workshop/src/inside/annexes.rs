//! `GET /v1/annexes`: every annex the settings register, with what the
//! program needs to draw and serve its views (the design's 2.4 endpoint
//! 30). Each word is the one industry's own pages go by.

use axum::response::Response;
use interface_model::annexes::{Annex, Annexes, MenuView};
use wire::view_list::View;

use super::{answer, as_browser};
use crate::web::Seen;

pub(super) fn answered(seen: &Seen) -> Response {
    answer(&of(seen))
}

fn menu_view(v: View) -> MenuView {
    MenuView {
        id: v.id,
        title: v.title,
        order: v.place.order,
        path: v.source.path,
    }
}

/// The annexes in the registry's order, each with the factories the reader may
/// read. One with no origin registered is left out: there is nowhere to send a
/// browser.
fn of(seen: &Seen) -> Annexes {
    let annexes = seen.annexes().into_iter().filter_map(|a| {
        let view_origin = a.view_origin.and_then(|o| as_browser(&o));
        Some(Annex {
            name: a.name,
            origin: a.origin?,
            view_origin: view_origin.map(|(origin, _)| origin),
            served: a.served,
            pinned: a.pinned,
            factories: a.factories,
            menu: a.menu.into_iter().map(menu_view).collect(),
            // Obeya's room is a view in the shell, and no annex has a page of
            // its own.
            page: None,
        })
    });
    Annexes {
        annexes: annexes.collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use std::sync::Arc;

    use super::*;
    use crate::web::{App, ViewListAnnexes};
    use workshop_sync::Store;

    /// One answer reads the settings' pins once, however many annexes there
    /// are: settings that move after the read are the next answer's.
    #[tokio::test]
    async fn one_answer_is_of_one_read_of_the_pins() {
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
            let told = of(&app.seen(None).await.unwrap()).annexes;
            let pins: Vec<_> = told.iter().map(|a| a.pinned.as_deref()).collect();
            let want = format!("v1.0.{n}");
            assert_eq!(pins, [Some(want.as_str()); 3]);
            assert_eq!(reads.load(SeqCst), n + 1);
        }
    }
}
