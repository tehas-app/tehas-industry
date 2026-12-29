//! Every `/annex/obeya/` route of the surface's own route table answers 401
//! without its service key, and with a wrong one (#2189). The list comes
//! from the table's reader, not a copy: the document's side of the promise
//! is pinned in `crates/xtask/tests/it/openapi.rs`, so between the two
//! tests a route cannot be listed and left unkeyed. A control call with
//! Obeya's own key answers, so the refusals below are the key and not a
//! rig that 401s everything.

use std::sync::Arc;

use tokio::sync::broadcast;
use workshop::web::App;
use workshop_auth::{Auth, Sites};
use workshop_sessions::Sink;
use workshop_sync::Store;
use workshop_sync::obeya::{KEY_REFUSED, ObeyaAccess};

use crate::doors::{Answer, Doors};
use crate::support::{FACTORY, LANDING, OBEYA, OBEYA_KEY, Quiet};

/// Every `<placeholder>` segment filled with `1`. The table spells them
/// from the bindings' names, which the test does not and must not know.
fn fill(path: &str) -> String {
    let mut out = path.to_owned();
    while let Some(open) = out.find('<') {
        let Some(close) = out[open..].find('>') else {
            break;
        };
        out.replace_range(open..open + close + 1, "1");
    }
    out
}

/// The table's routes under Obeya's door, as `(METHOD, path)` with
/// every placeholder filled: the key gate answers before any handler
/// reads the path, so a placeholder's value cannot matter.
fn gated_routes() -> Vec<(String, String)> {
    let surface = xtask::surface::generate(&xtask::root()).expect("the surface reads");
    let mut routes: Vec<(String, String)> = surface
        .names
        .iter()
        .filter_map(|n| n.strip_prefix("route "))
        .filter_map(|r| {
            let (method, path) = r.split_once(' ')?;
            path.starts_with("/annex/obeya/")
                .then(|| (method.to_owned(), fill(path)))
        })
        .collect();
    routes.sort();
    routes
}

struct Rig {
    _dir: testing::TestDir,
    doors: Doors,
}

async fn rig() -> Rig {
    let dir = testing::TestDir::new("openapi-answers");
    let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
    let (notify, _) = broadcast::channel(8);
    let sink: Arc<dyn Sink> = Arc::new(Quiet);
    let app = App::new(store, notify, vec![(FACTORY.to_string(), sink)]);
    app.sign_in_with(Arc::new(Auth::new(Sites {
        origin: format!("http://{LANDING}"),
    })));
    app.obeya_with(
        ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_string()]),
    );
    app.annex_keys_with(crate::support::obeya_keys());
    let doors = Doors::of(&app, dir.path());
    Rig { _dir: dir, doors }
}

impl Rig {
    /// One request with `headers` on the landing host.
    async fn ask(&self, method: &str, path: &str, headers: &[(&str, &str)]) -> Answer {
        let ask = (method, LANDING, path);
        self.doors.ask(ask, None, headers, "").await
    }

    /// The same, which the door refuses for its key: with the key's own sentence,
    /// for a route that asks a session has a 401 of its own.
    async fn refused(&self, method: &str, path: &str, headers: &[(&str, &str)]) {
        let got = self.ask(method, path, headers).await;
        assert_eq!(got.status, 401, "{method} {path} {headers:?}: {got:?}");
        let title = got.json()["title"].clone();
        assert_eq!(title, KEY_REFUSED, "{method} {path} {headers:?}");
    }
}

#[tokio::test]
async fn every_gated_route_refuses_a_missing_key() {
    let routes = gated_routes();
    assert!(
        routes.iter().any(|(_, p)| p.starts_with("/annex/obeya/")),
        "the table lists Obeya routes to check: {routes:?}",
    );
    let r = rig().await;
    for (method, path) in &routes {
        r.refused(method, path, &[("x-industry-annex", "obeya")])
            .await;
    }
}

#[tokio::test]
async fn every_gated_route_refuses_a_wrong_key() {
    let routes = gated_routes();
    let r = rig().await;
    for (method, path) in &routes {
        // The door refuses a wrong key and an empty one.
        for key in ["not-obeyas-key", ""] {
            // An annex route needs its name at the door beside the key
            // (#2261), so the refusal tested here is the key's.
            let hs = [("x-industry-annex-key", key), ("x-industry-annex", "obeya")];
            r.refused(method, path, &hs).await;
        }
    }
}

#[tokio::test]
async fn a_key_its_own_answers_where_no_session_is_asked() {
    // The control: the same rig answers 200 with the right key where the
    // handler asks no session, so the tests above refuse because of the
    // key and not because the rig answers 401 to everything.
    let r = rig().await;
    let got = r
        .ask(
            "GET",
            "/annex/obeya/serves",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
        )
        .await;
    assert_eq!(got.status, 200, "Obeya's serves with its key: {got:?}");
}
