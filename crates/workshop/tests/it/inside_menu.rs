//! The menu of the landing page, as the workshop draws it and as the
//! Interface's program does, where annexes name views in lists of their own.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::Full;
use hyper::{Request, Response, header};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use testing::TestDir;
use tokio::net::TcpListener;
use workshop::web::ViewListAnnexes;

use crate::annex_door::settings_with;
use crate::inside::{Program, Workshop};
use crate::inside_reads::{Rig, rig_of};
use crate::route_snapshots::raw;
use crate::support::{FACTORY, LANDING};

/// The door in front of the annexes: each host has one list, or none.
pub(crate) async fn door(lists: BTreeMap<String, String>) -> SocketAddr {
    let lists = Arc::new(lists);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let lists = Arc::clone(&lists);
            let answer = move |asked: Request<hyper::body::Incoming>| {
                let host = asked.headers()[header::HOST].to_str().unwrap();
                let list = lists.get(host).filter(|_| asked.uri() == "/view-list");
                let (status, body) = list.map_or((404, String::new()), |l| (200, l.clone()));
                let answer = Response::builder().status(status);
                let answer = answer.body(Full::new(Bytes::from(body))).unwrap();
                async { Ok::<_, std::convert::Infallible>(answer) }
            };
            let service = hyper::service::service_fn(answer);
            let http = hyper::server::conn::http1::Builder::new();
            tokio::spawn(http.serve_connection(TokioIo::new(stream), service));
        }
    });
    at
}

fn view(id: &str, title: &str, order: u64, path: &str) -> Value {
    json!({"id": id, "title": title, "place": {"kind": "menu", "order": order},
        "source": {"kind": "surface", "path": path}, "for": "signed-in"})
}

fn list(part: &str, views: Vec<Value>) -> String {
    json!({"list": 1, "part": part, "version": "1.0.0", "views": views}).to_string()
}

/// The links of the menu on the page at `addr`, each as the page has it.
async fn menu(addr: SocketAddr, cookie: &str) -> Vec<String> {
    let with = [("cookie", cookie)];
    let (status, _, body) = raw(addr, "GET", LANDING, "/", &with, None).await;
    assert_eq!(status, 200);
    let page = String::from_utf8(body.to_vec()).unwrap();
    let links = page.lines().filter(|l| l.contains("shell-nav-btn"));
    links.map(|l| l.trim().to_owned()).collect()
}

/// Two annexes with lists: entries before, between and after the menu's own,
/// two at one number, one of a factory, one that is a factory's Releases, and
/// some that no menu draws.
pub(crate) fn lists() -> BTreeMap<String, String> {
    let mut tab = view("tab", "A tab", 10, "/tab");
    tab["place"]["kind"] = json!("factory-tab");
    let mut plugin = view("plugin", "A plugin", 10, "/plugin");
    plugin["source"]["kind"] = json!("plugin");
    let memo = vec![
        view("last", "Archive", 9000, "/memo/archive"),
        view("first", "Memos & <b>more</b>", 50, "/memo"),
        view("tie", "Tie of memo", 300, "/memo/tie"),
        view("of", "Of a factory", 450, "/memo/{factory}/list"),
        view("room", "Room", 1, "/room"),
        view(
            "versions",
            "Versions",
            7,
            &format!("/factory/{FACTORY}/releases"),
        ),
        view("off", "Elsewhere", 8, "//elsewhere.example"),
        view("off2", "Elsewhere too", 8, "https://elsewhere.example/"),
        tab,
        plugin,
    ];
    let notes = vec![
        view("a", "Archive", 20, "/memo/archive"),
        view("tie", "Tie of notes", 300, "/notes/tie"),
        view(
            "versions",
            "Notes of versions",
            6,
            "/factory/{factory}/releases",
        ),
    ];
    let hides = vec![view("a", "Hid\u{202e}den", 5, "/plans")];
    BTreeMap::from([
        ("memo.tehas".to_owned(), list("memo", memo)),
        ("notes.tehas".to_owned(), list("notes", notes)),
        ("plans.tehas".to_owned(), list("plans", hides)),
    ])
}

/// A workshop that has read those lists once, whose person may read the
/// repository of [`FACTORY`].
async fn with_lists(dir: &TestDir) -> Rig {
    let settings = settings_with(dir, &["memo", "notes", "plans"], None);
    let annexes = ViewListAnnexes::of(&settings, &dir.join("repo"));
    let r = Workshop::read_with_lists(&[FACTORY], annexes, door(lists()).await).await;
    let r = rig_of(r, false).await;
    read_once(&r.w.app, dir).await;
    r
}

/// Has `app` read those lists, which its annexes were given, once.
pub(crate) async fn read_once(app: &Arc<workshop::web::App>, dir: &TestDir) {
    app.annexes_with(BTreeMap::from(["memo", "notes"].map(|n| {
        let access = workshop::AnnexAccess::new(format!("http://{n}.tehas"), [FACTORY.to_owned()]);
        (n.to_owned(), access)
    })));
    let state = dir.join("state");
    std::fs::create_dir_all(&state).unwrap();
    app.view_lists_dir(state.clone());
    tokio::spawn(Arc::clone(app).keep_view_lists());
    let written = state.join(wire::view_list::FILE);
    let round = async {
        while !written.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let ended = tokio::time::timeout(Duration::from_secs(20), round).await;
    ended.expect("a round of the poll");
}

/// The same entries, in the same places, order and words, with the annex that
/// each is from.
#[tokio::test]
async fn the_menu_with_the_annexes_own_views_is_the_same_from_both() {
    let dir = TestDir::new("inside-menu");
    let r = with_lists(&dir).await;
    let program = Program::start(&r.w).await;
    let ours = menu(r.w.addr, &r.cookie).await;
    let theirs = menu(program.addr, &program.sign_in().await).await;
    program.stop().await;
    let words = ours
        .iter()
        .map(|l| l.split(['<', '>']).nth(2).unwrap().trim_end());
    let drawn = [
        "Archive",
        "Memos &amp; &lt;b&gt;more&lt;/b&gt;",
        "Industry",
        "Chat",
        "Tie of memo",
        "Tie of notes",
        FACTORY,
        "Of a factory",
        "Room",
        "Notes of versions",
    ];
    assert_eq!(words.collect::<Vec<_>>(), drawn);
    // Industry stands before all in the program's.
    let mut ours = ours;
    ours[..3].rotate_right(1);
    assert_eq!(ours, theirs);
    let of: Vec<_> = theirs.iter().map(|l| its_annex(l)).collect();
    // An annex that is on for no factory names no factory's Releases there.
    let (memo, notes) = (Some("memo"), Some("notes"));
    let want = [
        None, notes, memo, None, memo, notes, None, memo, None, notes,
    ];
    assert_eq!(of, want);
}

/// The annex that the link of a menu says it is from.
fn its_annex(link: &str) -> Option<&str> {
    let (_, rest) = link.split_once(" <small class=\"shell-nav-of\">from ")?;
    rest.split_once("</small>").map(|(annex, _)| annex)
}
