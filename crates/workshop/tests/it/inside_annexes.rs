//! `GET /v1/annexes` on the program's socket (`src/inside/annexes.rs`), of a
//! workshop started on settings that register four annexes beside the
//! example's: what the program is told of each, and what it is not.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use interface_model::annexes::{Annex, Annexes};
use testing::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use workshop::web::{App, ViewListAnnexes};
use workshop_auth::{Auth, Sites};
use workshop_sync::obeya::ObeyaAccess;

use crate::annex_door::settings_with;
use crate::inside::{Workshop, own_uid};
use crate::support::{FACTORY, OBEYA, OFF};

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
    let mut access =
        ObeyaAccess::new(OBEYA.into(), KEYS[0].1.into()).with_factories([FACTORY.to_owned()]);
    if let Some(door) = door {
        access = access.with_door(door);
    }
    w.app.obeya_with(access);
    w.app.annex_keys_with(keys);
    w.app.annexes_with(doors.access);
    w.app.view_list_annexes(ViewListAnnexes::of(&s, &repo));
    Rig { dir, w }
}

fn sign_in(app: &App) {
    sign_in_at(app, "http://industry.tehas");
}

fn sign_in_at(app: &App, landing: &str) {
    app.sign_in_with(Arc::new(Auth::new(Sites {
        origin: landing.to_owned(),
    })));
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

/// A view list that does not read is the menu's matter. The annex is told as
/// before: its views come from the copy industry vouched for.
#[tokio::test]
async fn an_annex_whose_list_does_not_read_is_told_all_the_same() {
    let plant = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let r = rig(Some(plant.local_addr().unwrap())).await;
    sign_in(&r.w.app);
    let (_, before) = r.ask().await;
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = plant.accept().await {
            let mut asked = [0; 1024];
            let _ = stream.read(&mut asked).await;
            let said = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                        content-length: 7\r\nconnection: close\r\n\r\nno list";
            let _ = stream.write_all(said.as_bytes()).await;
        }
    });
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
    let lists = std::fs::read_to_string(&written).unwrap();
    assert!(lists.contains("\"malformed\""), "{lists}");
    assert_eq!(r.ask().await.1, before);
}

/// A workshop whose settings register none says so, and not that it could
/// not tell.
#[tokio::test]
async fn no_annexes_are_an_empty_list() {
    let w = Workshop::bare_of(own_uid(), &[FACTORY]).await;
    let (status, body) = w.call("GET", "/v1/annexes").await;
    assert_eq!((status, &body[..]), (200, &br#"{"annexes":[]}"#[..]));
}
