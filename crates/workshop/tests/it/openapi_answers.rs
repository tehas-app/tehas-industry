//! Every `/wizard/` and `/annex/obeya/` route of the surface's own route table
//! answers 401 without its service key, and with the other seat's key
//! (#2189). The list comes from the table's reader, not a copy: the
//! document's side of the promise is pinned in
//! `crates/xtask/tests/it/openapi.rs`, so between the two tests a route
//! cannot be listed and left unkeyed. A control call with each seat's
//! own key answers, so the refusals below are the key and not a rig
//! that 401s everything.

use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
use tokio::sync::broadcast;
use workshop::web::App;
use workshop_auth::WizardAccess;
use workshop_auth::{Auth, Sites};
use workshop_sessions::Sink;
use workshop_sync::Store;
use workshop_sync::obeya::{AnnexKeys, ObeyaAccess};

use crate::support::{FACTORY, LANDING, OBEYA, OBEYA_KEY, Quiet, WIZARD, WIZARD_KEY};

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

/// The table's routes under the two prefixes, as `(METHOD, path)` with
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
            (path.starts_with("/wizard/") || path.starts_with("/annex/obeya/"))
                .then(|| (method.to_owned(), fill(path)))
        })
        .collect();
    routes.sort();
    routes
}

struct Rig {
    _dir: testing::TestDir,
    addr: std::net::SocketAddr,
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
    app.wizard_with(
        WizardAccess::new(WIZARD.into(), WIZARD_KEY.into()).with_factories([FACTORY.to_string()]),
    );
    app.obeya_with(
        ObeyaAccess::new(OBEYA.into(), OBEYA_KEY.into()).with_factories([FACTORY.to_string()]),
    );
    app.annex_keys_with(AnnexKeys::new().with_key("obeya".into(), OBEYA_KEY.into()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(app.serve(listener));
    Rig { _dir: dir, addr }
}

impl Rig {
    /// One request with `headers` on the landing host; the answer's status.
    async fn ask(&self, method: &str, path: &str, headers: &[(&str, &str)]) -> u16 {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = http1::handshake(TokioIo::new(stream)).await.unwrap();
        tokio::spawn(conn);
        let mut req = Request::builder()
            .method(method)
            .uri(path)
            .header("host", LANDING);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let resp = tx
            .send_request(req.body(Full::new(Bytes::new())).unwrap())
            .await
            .unwrap();
        let status = resp.status().as_u16();
        resp.into_body().collect().await.unwrap();
        status
    }
}

#[tokio::test]
async fn every_gated_route_refuses_a_missing_key() {
    let routes = gated_routes();
    assert!(
        routes.iter().any(|(_, p)| p.starts_with("/wizard/"))
            && routes.iter().any(|(_, p)| p.starts_with("/annex/obeya/")),
        "the table lists wizard and Obeya routes to check: {routes:?}",
    );
    let r = rig().await;
    for (method, path) in &routes {
        let status = r.ask(method, path, &[]).await;
        assert_eq!(
            status, 401,
            "{method} {path} without a key answered {status}"
        );
    }
}

#[tokio::test]
async fn every_gated_route_refuses_a_wrong_key() {
    let routes = gated_routes();
    let r = rig().await;
    for (method, path) in &routes {
        // The seat whose door the route is behind refuses the other
        // seat's key and an empty one.
        let foreign = if path.starts_with("/wizard/") {
            ("x-industry-wizard", OBEYA_KEY)
        } else {
            ("x-industry-annex-key", WIZARD_KEY)
        };
        for (name, key) in [foreign, (foreign.0, "")] {
            // An annex route needs its name at the door beside the key
            // (#2261), so the refusal tested here is the key's.
            let mut hs = vec![(name, key)];
            if path.starts_with("/annex/obeya/") {
                hs.push(("x-industry-annex", "obeya"));
            }
            let status = r.ask(method, path, &hs).await;
            assert_eq!(
                status, 401,
                "{method} {path} with key {key:?} answered {status}"
            );
        }
    }
}

#[tokio::test]
async fn a_key_its_own_answers_where_no_session_is_asked() {
    // The control: the same rig answers 200 with the right key where the
    // handler asks no session, so the tests above refuse because of the
    // key and not because the rig answers 401 to everything.
    let r = rig().await;
    let status = r
        .ask(
            "GET",
            "/wizard/serves",
            &[("x-industry-wizard", WIZARD_KEY)],
        )
        .await;
    assert_eq!(status, 200, "the wizard's serves with its key");
    let status = r
        .ask(
            "GET",
            "/annex/obeya/serves",
            &[
                ("x-industry-annex", "obeya"),
                ("x-industry-annex-key", OBEYA_KEY),
            ],
        )
        .await;
    assert_eq!(status, 200, "Obeya's serves with its key");
}
