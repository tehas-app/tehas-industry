//! `GET /v1/annexes` on the program's socket (`src/inside/annexes.rs`), of a
//! workshop started on settings that register four annexes beside the
//! example's: what the program is told of each, and what it is not.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use interface_model::annexes::{Annex, Annexes};
use serde_json::{Value, json};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use workshop::web::{App, ViewListAnnexes};
use workshop_auth::{Auth, Person, Sites};
use workshop_sync::obeya::ObeyaAccess;

use crate::annex_door::settings_with;
use crate::inside::{Workshop, own_uid};
use crate::support::{FACTORY, OBEYA, OFF, REPO};

const KEYS: [(&str, &str); 3] = [
    ("obeya", "obeya-key-made-up"),
    ("memo", "memo-key-made-up"),
    ("notes", "notes-key-made-up"),
];

struct Rig {
    dir: TestDir,
    w: Workshop,
}

/// A workshop with two factories, `FACTORY` on for Obeya, `memo` and
/// `plans`, and `OFF` for none. Beside the first annex, whose door is where
/// `door` says:
///
/// - `memo` has a release, a key, and no address industry could ask it at;
/// - `plans` has a release and no key, so its door is shut;
/// - `notes` has a release and a key, and is on for no factory;
/// - `third` has neither a release nor a key nor a factory.
async fn rig(door: Option<std::net::SocketAddr>) -> Rig {
    rig_where(door, true).await
}

/// The same, where anybody may read `both` factories or the first alone.
async fn rig_where(door: Option<std::net::SocketAddr>, both: bool) -> Rig {
    let dir = TestDir::new("inside-annexes");
    let own = ["obeya", "memo", "plans"];
    settings_with(&dir, &["memo", "plans", "notes", "third"], Some(&own));
    let repo = dir.join("repo");
    std::fs::write(repo.join("release.pub"), b"key").unwrap();
    let file = repo.join("industry.toml");
    let mut text = std::fs::read_to_string(&file).unwrap();
    for (slot, annex) in ["memo", "plans", "notes"].into_iter().enumerate() {
        let (entry, slot) = (format!("[annex.{annex}]\n"), slot + 1);
        text = text.replace(
            &entry,
            &format!("{entry}slot = {slot}\nlisten = \"0.0.0.0:850{slot}\"\n"),
        );
        text.push_str(&format!(
            "\n[annex.{annex}.release]\ntag = \"v1.0.0\"\nkey = \"release.pub\"\n"
        ));
    }
    std::fs::write(&file, text).unwrap();
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("{:?}", p.0));
    let secrets = dir.join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    for (name, key) in KEYS {
        let at = secrets.join(settings::view::annex::key_env(name));
        std::fs::write(&at, key).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let mut problems = Vec::new();
    let obeya = workshop::obeya_boot(&s, &secrets, &mut problems);
    assert_eq!(problems, Vec::<String>::new());
    let (doors, keys) = workshop::annex_doors(&s, &secrets, obeya.key.as_deref(), obeya.keys);

    let w = Workshop::bare_of(own_uid(), &[FACTORY, OFF]).await;
    // Beside a factory its reader may not read, the annex is on for that one
    // too.
    let on = [FACTORY, OFF].into_iter().take(if both { 1 } else { 2 });
    let mut access = ObeyaAccess::new(OBEYA.into(), KEYS[0].1.into())
        .with_factories(on.map(str::to_owned).collect::<Vec<_>>());
    if let Some(door) = door {
        access = access.with_door(door);
    }
    w.app.obeya_with(access);
    w.app.annex_keys_with(keys);
    w.app.annexes_with(doors.access);
    w.app.view_list_annexes(ViewListAnnexes::of(&s, &repo));
    let repos = [(FACTORY, REPO), (OFF, "acme/acme-api")];
    let repos = repos.map(|(f, r)| (f.to_owned(), r.to_owned()));
    w.app.set_known(workshop_sync::Known {
        factories: repos.iter().map(|(f, _)| f.clone()).collect(),
        repos: repos.into(),
        endpoints: Vec::new(),
    });
    // With no site for the second, nobody can say who reads it.
    let public = [(FACTORY, REPO), (OFF, "acme/acme-api")];
    let public = &public[..if both { 2 } else { 1 }];
    crate::ports_fake::all_public(&w.app, public, &[&its_reader()]).await;
    Rig { dir, w }
}

/// Who the bar is drawn for.
fn its_reader() -> Person {
    static READER: std::sync::LazyLock<Person> =
        std::sync::LazyLock::new(|| Person::new("person-1".into(), "made-up".into()));
    READER.clone()
}

fn sign_in(app: &App) -> Arc<Auth> {
    sign_in_at(app, "http://industry.tehas")
}

fn sign_in_at(app: &App, landing: &str) -> Arc<Auth> {
    let auth = Arc::new(Auth::new(Sites {
        origin: landing.to_owned(),
    }));
    app.sign_in_with(Arc::clone(&auth));
    auth
}

impl Rig {
    fn industry_file(&self) -> PathBuf {
        self.dir.join("repo").join("industry.toml")
    }

    /// The answer as it came, and as the Interface's model reads it, which
    /// says all that is in it: no field goes over that the model has not.
    async fn ask(&self) -> (String, Annexes) {
        let (status, body) = self.w.call("GET", "/v1/annexes").await;
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert_eq!(status, 200, "{body}");
        let read: Annexes = serde_json::from_str(&body).unwrap();
        let told: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), told);
        (body, read)
    }

    /// The bar of the landing page, for somebody signed in by `auth`.
    async fn bar(&self, auth: &Auth) -> String {
        let id = auth.session_for(its_reader(), net::now()).unwrap();
        let head = format!(
            "GET / HTTP/1.1\r\nhost: industry.tehas\r\n\
             cookie: industry_session={id}\r\nconnection: close\r\n\r\n"
        );
        let mut stream = TcpStream::connect(self.w.addr).await.unwrap();
        stream.write_all(head.as_bytes()).await.unwrap();
        let mut got = Vec::new();
        stream.read_to_end(&mut got).await.unwrap();
        let page = String::from_utf8_lossy(&got).into_owned();
        assert!(page.starts_with("HTTP/1.1 200 "), "{page}");
        let (_, bar) = page.split_once("<header class=\"shell-bar\"").unwrap();
        bar.split_once("</header>").unwrap().0.to_owned()
    }

    async fn annex(&self, name: &str) -> Annex {
        let (body, all) = self.ask().await;
        let found = all.annexes.into_iter().find(|a| a.name == name);
        found.unwrap_or_else(|| panic!("no {name}: {body}"))
    }
}

fn annex(name: &str, served: bool, pinned: Option<&str>, factories: &[&str]) -> Annex {
    Annex {
        name: name.to_owned(),
        origin: format!("http://{name}.tehas"),
        view_origin: Some(format!("http://{name}-view.tehas")),
        served,
        pinned: pinned.map(str::to_owned),
        factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        menu: Vec::new(),
        page: None,
    }
}

/// Every annex is told, not the first alone: one with no address to ask it
/// at as any other, one whose door is shut with no factory, one that is on
/// for no factory as not served, and one with no release with no pin. None
/// is on for the second factory. They come in the registry's order:
/// Obeya, then the others by name.
#[tokio::test]
async fn every_registered_annex_is_told_with_its_factories() {
    let r = rig(None).await;
    sign_in(&r.w.app);
    let tag = Some("v1.0.0");
    let want = [
        annex("obeya", false, None, &[FACTORY]),
        annex("memo", true, tag, &[FACTORY]),
        annex("notes", false, tag, &[]),
        annex("plans", true, tag, &[]),
        annex("third", false, None, &[]),
    ];
    assert_eq!(r.ask().await.1.annexes, want);
}

/// No key, no address of a plant and nothing of an entry but its url and its
/// tag goes over.
#[tokio::test]
async fn no_key_and_no_inside_address_is_told() {
    let door = "127.0.0.1:8493".parse().unwrap();
    let r = rig(Some(door)).await;
    sign_in(&r.w.app);
    let (body, _) = r.ask().await;
    let inside = [
        "127.0.0.1",
        "8493",
        "8490",
        "release.pub",
        "acme/",
        "person",
    ];
    let keys = KEYS.iter().map(|(_, key)| *key);
    for word in inside.into_iter().chain(keys) {
        assert!(!body.contains(word), "{word}: {body}");
    }
}

/// A view site is told as a browser writes its origin, without the port that
/// is the scheme's own.
#[tokio::test]
async fn a_view_site_is_told_as_a_browser_writes_it() {
    for (landing, port) in [
        ("http://industry.tehas:80", ""),
        ("http://industry.tehas:8490", ":8490"),
    ] {
        let r = rig(None).await;
        sign_in_at(&r.w.app, landing);
        let told = r.annex("memo").await.view_origin.unwrap();
        assert_eq!(told, format!("http://memo-view.tehas{port}"), "{landing}");
    }
}

/// With no sign-in there is no landing site a view site could be beside.
#[tokio::test]
async fn with_no_sign_in_no_view_site_is_named() {
    let r = rig(None).await;
    let (body, all) = r.ask().await;
    assert_eq!(all.annexes.len(), 5, "{body}");
    assert!(all.annexes.iter().all(|a| a.view_origin.is_none()));
    assert_eq!(r.annex("memo").await.factories, [FACTORY]);
}

/// The pin is the settings' of this moment, as the view site itself reads
/// it. Settings that do not read pin nothing, and leave the rest as it was.
#[tokio::test]
async fn the_pin_is_read_at_each_ask() {
    let r = rig(None).await;
    sign_in(&r.w.app);
    let text = std::fs::read_to_string(r.industry_file()).unwrap();
    std::fs::write(r.industry_file(), text.replace("v1.0.0", "v1.0.1")).unwrap();
    let moved = annex("memo", true, Some("v1.0.1"), &[FACTORY]);
    assert_eq!(r.annex("memo").await, moved);
    std::fs::write(r.industry_file(), "no settings [").unwrap();
    assert_eq!(r.annex("memo").await, annex("memo", true, None, &[FACTORY]));
}

/// The annexes' door, where each has the list `lists` names by its host, and
/// 404 with none.
async fn door(lists: BTreeMap<&'static str, String>) -> std::net::SocketAddr {
    let plant = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = plant.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = plant.accept().await {
            let mut asked = [0; 1024];
            let read = stream.read(&mut asked).await.unwrap_or(0);
            let asked = String::from_utf8_lossy(&asked[..read]).to_lowercase();
            let of = |(host, _): &(&&str, &String)| asked.contains(&format!("host: {host}\r\n"));
            let (status, body) = match lists.iter().find(of) {
                Some((_, list)) => ("200 OK", list.as_str()),
                None => ("404 Not Found", ""),
            };
            let said = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(said.as_bytes()).await;
        }
    });
    at
}

/// Starts the poll of the lists, and gives back what it wrote after one round.
async fn polled(r: &Rig) -> String {
    let state = r.dir.join("state");
    std::fs::create_dir_all(&state).unwrap();
    r.w.app.view_lists_dir(state.clone());
    tokio::spawn(Arc::clone(&r.w.app).keep_view_lists());
    let written = state.join(wire::view_list::FILE);
    let round = async {
        while !written.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let ended = tokio::time::timeout(Duration::from_secs(20), round).await;
    ended.expect("a round of the poll");
    std::fs::read_to_string(&written).unwrap()
}

/// A view list that does not read is the menu's matter. The annex is told as
/// before: its views come from the copy industry vouched for.
#[tokio::test]
async fn an_annex_whose_list_does_not_read_is_told_all_the_same() {
    let lists = BTreeMap::from([("obeya.tehas", "no list".to_owned())]);
    let r = rig(Some(door(lists).await)).await;
    sign_in(&r.w.app);
    let before = r.ask().await;
    let lists = polled(&r).await;
    assert!(lists.contains("\"malformed\""), "{lists}");
    assert_eq!(r.ask().await, before);
}

/// Each annex is told with the surfaces its own list puts in the menu, as the
/// list has them, and with nothing else of it. A list with text that hides is
/// none, and so is one that is not kept yet.
#[tokio::test]
async fn an_annex_is_told_with_what_its_list_puts_in_the_menu() {
    let view = |id: &str, title: &str, place: &str, source: &str| {
        json!({"id": id, "title": title, "place": {"kind": place, "order": 350},
            "source": {"kind": source, "path": "/memo/{factory}"}, "for": "admins"})
    };
    let list = |part: &str, views: &[Value]| {
        json!({"list": 1, "part": part, "version": "1.0.0", "views": views}).to_string()
    };
    let memo = [
        view("b", "<b>Memos</b>", "menu", "surface"),
        view("tab", "Tab", "factory-tab", "surface"),
        view("plugin", "Plugin", "menu", "plugin"),
        view("a", "More", "menu", "surface"),
    ];
    let hides = [view("a", "Pl\u{202e}ans", "menu", "surface")];
    let lists = BTreeMap::from([
        ("memo.tehas", list("another name", &memo)),
        ("plans.tehas", list("plans", &hides)),
    ]);
    let r = rig(Some(door(lists).await)).await;
    sign_in(&r.w.app);
    let menus = async || {
        let told: Value = serde_json::from_str(&r.ask().await.0).unwrap();
        let annexes = told["annexes"].as_array().unwrap().iter();
        let menus = annexes.filter(|a| a["menu"] != json!([]));
        menus
            .map(|a| (a["name"].clone(), a["menu"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(menus().await, []);
    polled(&r).await;
    let drawn = |id: &str, title: &str| json!({"id": id, "title": title, "order": 350, "path": "/memo/{factory}"});
    let want = json!([drawn("b", "<b>Memos</b>"), drawn("a", "More")]);
    assert_eq!(menus().await, [(json!("memo"), want)]);
}

/// An entry whose address names a factory its reader may not read, plainly or
/// encoded, is not told, and does not stand in the bar of the workshop's own
/// pages. A title is the annex's own word.
#[tokio::test]
async fn a_menu_leads_to_no_factory_its_reader_may_not_read() {
    let view = |id: &str, path: &str| {
        json!({"id": id, "title": format!("The {id} beside {OFF}"),
            "place": {"kind": "menu", "order": 1},
            "source": {"kind": "surface", "path": path}, "for": "signed-in"})
    };
    let views = [
        view("own", "/v/memo/wall?factory=acme-web"),
        view("any", "/memo/{factory}"),
        view("page", "/factory/acme-api"),
        view("view", "/v/memo/wall?factory=acme-api"),
        view("coded", "/v/memo/wall?factory=acme%2Dapi"),
        view("twice", "/v/memo/wall?factory=acme%252Dapi"),
        view("repo", "/memo/acme/acme-api/7"),
    ];
    let list = json!({"list": 1, "part": "memo", "version": "1.0.0", "views": views});
    for (both, want) in [
        (
            true,
            &["own", "any", "page", "view", "coded", "twice", "repo"][..],
        ),
        (false, &["own", "any"]),
    ] {
        let lists = BTreeMap::from([("memo.tehas", list.to_string())]);
        let r = rig_where(Some(door(lists).await), both).await;
        let auth = sign_in(&r.w.app);
        polled(&r).await;
        let bar = r.bar(&auth).await;
        let drawn = ["own", "any", "page", "view", "coded", "twice", "repo"];
        let drawn = drawn.map(|id| (id, bar.contains(&format!("The {id} beside "))));
        let drawn: Vec<&str> = drawn.iter().filter(|d| d.1).map(|d| d.0).collect();
        assert_eq!(drawn, want, "{bar}");
        let told: Value = serde_json::from_str(&r.ask().await.0).unwrap();
        let annexes = told["annexes"].as_array().unwrap().iter();
        let obeya = annexes.clone().find(|a| a["name"] == "obeya").unwrap();
        assert_eq!(obeya["factories"], json!([FACTORY]), "{told}");
        let menu = annexes.flat_map(|a| a["menu"].as_array().unwrap());
        let ids: Vec<&str> = menu.map(|m| m["id"].as_str().unwrap()).collect();
        assert_eq!(ids, want, "{told}");
    }
}

/// A workshop whose settings register none says so, and not that it could
/// not tell.
#[tokio::test]
async fn no_annexes_are_an_empty_list() {
    let w = Workshop::bare_of(own_uid(), &[FACTORY]).await;
    let (status, body) = w.call("GET", "/v1/annexes").await;
    assert_eq!((status, &body[..]), (200, &br#"{"annexes":[]}"#[..]));
}
