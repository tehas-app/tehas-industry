//! An annex's view site, `<annex>-view` (tehas-app/tehas-industry#2528):
//! the annex's embedded plugin files, served read only from the copy
//! industry vouched for, on one exact origin per annex, so a later step
//! can frame them. Nothing frames them yet.
//!
//! `industry annex apply` pushes the copy into this container, root's and
//! read only, under [`FOLDER`], one folder per annex: the annex's vouched
//! set, the tag it was vouched at among it, and its `plugin/<name>/`
//! files. Beside each copy,
//! not in it, the apply writes the copy's set in the same swap, root's and
//! read only ([`SET_BESIDE`]). [`FOLDER`] is root's and outside the
//! workshop's state, so the workshop's user, who runs the sessions, can
//! neither change a copy or its set nor rename either aside. The copy is
//! never trusted on its own: every serve reads the set beside it, never
//! the one inside it, serves only while that set names the tag the
//! workshop's settings clone pins now, read from the clone's
//! `industry.toml` at serve time, not at boot ([`Pins`]), checks the
//! plugin's index against its package digest there and the file against
//! its line in the index, and refuses a link anywhere on the way. So once
//! the pin moves, the old copy is not served; once the apply has swapped
//! in the copy of the new tag and the clone pins that tag, that copy is
//! served at once, with no restart (the apply pulls the clone, reads its
//! pin and names one that is not its tag). A clone whose `industry.toml`
//! cannot be read or parsed serves nothing.
//!
//! The site reads no session and sets no cookie: it never reaches the
//! gate, the sign-in or a table. It answers `GET` alone, with
//! `default-src 'self'`, `nosniff`, a type from [`KINDS`] and a
//! `frame-ancestors` of the landing and factory sites. Anything else, an
//! annex this industry does not serve, one off or removed when the
//! workshop started, a copy of a release the clone's pin moved away from,
//! a clone that cannot be read, a path that is not plain, a path not in the index, a digest that does not match, a
//! link, a type not listed: 404, with the one body every other unknown
//! path has.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::*;

/// The folder that holds the annexes' view copies, one folder per annex
/// named for it, each with its set beside it: what service-containers'
/// `workshop::ANNEX_VIEWS` names in the container. Root's, and not under
/// the workshop's state.
pub(crate) const FOLDER: &str = "/var/lib/industry-annex-views";

/// The name of an annex's set beside its copy, after the annex's name:
/// the digests every serve checks against, as the apply wrote them
/// (service-containers' `workshop::ANNEX_VIEW_SET`).
const SET_BESIDE: &str = ".set.json";

/// The index of a plugin folder: every other file of it, one `sha256sum`
/// line each (plugin standard std4, section 3a).
const INDEX: &str = "tehas-package.sha256";

/// The first part of every path the site serves: the copy's layout,
/// `plugin/<name>/`.
const PLUGIN: &str = "plugin";

/// The types the site serves, by the file's extension; any other is not
/// served.
const KINDS: [(&str, &str); 17] = [
    ("html", "text/html; charset=utf-8"),
    ("htm", "text/html; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("json", "application/json"),
    ("map", "application/json"),
    ("svg", "image/svg+xml"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("ico", "image/x-icon"),
    ("woff2", "font/woff2"),
    ("woff", "font/woff"),
    ("txt", "text/plain; charset=utf-8"),
];

/// The annexes whose view files this workshop serves: those of the
/// registry the settings register with a release and turn on for at least
/// one factory, read when the workshop starts. One off or removed is not
/// among them. The tag each is pinned at is not taken from here but read
/// at serve time ([`Pins`], #2528).
pub(crate) fn served(s: &settings::Settings) -> BTreeSet<String> {
    settings::view::annex::REGISTRY
        .iter()
        .filter(|a| {
            s.factories.keys().any(|f| {
                settings::view::annex::listed(s, f)
                    .iter()
                    .any(|n| n == a.name)
            })
        })
        .filter(|a| {
            settings::view::annex::registered(s, a.name).is_some_and(|r| r.release.is_some())
        })
        .map(|a| a.name.to_owned())
        .collect()
}

/// The tags the settings clone pins the annexes at now (#2528): read from
/// the clone's `industry.toml` at serve time, not at boot, so a pin that
/// moves is seen by the next serve with no restart. The file is read on
/// every serve and parsed again only when its bytes change; no other file
/// of the clone is read, so the factories' and the models' files cannot
/// hold a pin back. A clone whose `industry.toml` cannot be read or
/// parsed pins nothing, so nothing is served, and nothing of it is kept.
pub(crate) struct Pins {
    /// The settings clone; None for fixed tags, which tests give.
    repo: Option<PathBuf>,
    /// The bytes of `industry.toml` last parsed, and the tags they pin.
    kept: Mutex<Option<(Vec<u8>, Tags)>>,
    /// What a test does to the clone just after the file is read.
    #[cfg(test)]
    between: Option<Box<dyn Fn() + Send + Sync>>,
}

/// Each annex's pinned tag, by its name.
type Tags = BTreeMap<String, String>;

impl Pins {
    /// The pins of the settings clone at `repo`.
    pub(crate) fn of(repo: PathBuf) -> Pins {
        Pins {
            repo: Some(repo),
            kept: Mutex::new(None),
            #[cfg(test)]
            between: None,
        }
    }

    /// Fixed pins, never read from a clone.
    #[cfg(test)]
    pub(crate) fn fixed(tags: Tags) -> Pins {
        Pins {
            repo: None,
            kept: Mutex::new(Some((Vec::new(), tags))),
            between: None,
        }
    }

    /// The tag the settings clone pins `annex` at now, or None when it
    /// pins none or cannot be read.
    ///
    /// The clone's `industry.toml` is read once, and the tags kept are
    /// parsed from those very bytes ([`settings::view::annex::pins`]), so
    /// what is kept under a key is always what that key pins, however the
    /// file moves meanwhile. A file that cannot be read or parsed serves
    /// nothing and is not kept: the next serve reads it again, so a fixed
    /// file is served with no restart. This runs in the door's async
    /// handler and the lock is a blocking one, so it is held only to
    /// compare the bytes and to keep the new tags; the read and the parse
    /// of the one small file run outside it.
    pub(crate) fn now(&self, annex: &str) -> Option<String> {
        let Some(repo) = &self.repo else {
            return super::lock(&self.kept).as_ref()?.1.get(annex).cloned();
        };
        // The industry file alone, as settings names and reads it.
        let bytes = settings::workshop_files(repo, std::iter::empty::<(&str, &Path)>())
            .ok()?
            .into_iter()
            .next()?
            .1;
        #[cfg(test)]
        if let Some(between) = &self.between {
            between();
        }
        if let Some((was, tags)) = super::lock(&self.kept).as_ref()
            && *was == bytes
        {
            return tags.get(annex).cloned();
        }
        let tags = settings::view::annex::pins(std::str::from_utf8(&bytes).ok()?).ok()?;
        let tag = tags.get(annex).cloned();
        *super::lock(&self.kept) = Some((bytes, tags));
        tag
    }
}

/// The annex of the registry whose view site `first`, a host's first
/// label, names: `<annex>-view` ([`settings::view::annex::VIEW_LABEL`]).
pub(crate) fn annex_of(first: &str) -> Option<String> {
    settings::view::annex::KNOWN
        .iter()
        .find(|a| first.strip_prefix(**a) == Some(settings::view::annex::VIEW_LABEL))
        .map(|a| (*a).to_owned())
}

/// The policy of every file the site serves: its own origin alone, no
/// connection at all (a view reaches nothing but its host, over its port),
/// and framed only by `ancestors`, the landing and factory sites, or by
/// none.
pub(crate) fn policy(ancestors: &[String]) -> String {
    let framed = if ancestors.is_empty() {
        "'none'".to_owned()
    } else {
        ancestors.join(" ")
    };
    format!("default-src 'self'; connect-src 'none'; frame-ancestors {framed}")
}

/// The answer to `method` on `path`, the raw path as it came, of the view
/// site of `annex`, whose copy and set are in `views` when this workshop
/// serves it, with the tag the settings clone pins it at now.
pub(crate) fn answer(
    views: Option<(&Path, &str)>,
    annex: &str,
    method: &Method,
    path: &str,
    ancestors: &[String],
) -> Response<Out> {
    match file(views, annex, method, path) {
        Some((kind, bytes)) => {
            let mut r = full(StatusCode::OK, kind, bytes);
            if let Ok(p) = HeaderValue::from_str(&policy(ancestors)) {
                r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, p);
            }
            // The shell frames a view opaque (`allow-scripts` alone), so
            // its module scripts are CORS fetches from origin `null`, and
            // without this none of them runs. The files are public bytes,
            // served with no session; no credentials header goes with it.
            r.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            );
            r
        }
        None => not_found(),
    }
}

/// What of the copy `path` names, with its type, once every check holds;
/// None for anything else.
fn file(
    views: Option<(&Path, &str)>,
    annex: &str,
    method: &Method,
    path: &str,
) -> Option<(&'static str, Vec<u8>)> {
    if *method != Method::GET {
        return None;
    }
    let (views, pinned) = views?;
    let parts = plain_parts(path)?;
    let [first, plugin, rest @ ..] = parts.as_slice() else {
        return None;
    };
    if *first != PLUGIN || rest.is_empty() {
        return None;
    }
    let kind = kind_of(rest.last()?)?;
    // The set beside the copy, which the workshop's user cannot write,
    // never the copy's own.
    let beside = format!("{annex}{SET_BESIDE}");
    let set: Set = serde_json::from_slice(&read_plain(views, &[&beside])?).ok()?;
    // A copy of a release the clone's pin moved away from is never
    // served, even one a clear missed (#2528).
    if set.annex != annex || set.tag != pinned {
        return None;
    }
    let copy = views.join(annex);
    let copy = copy.as_path();
    let digest = &set
        .plugins
        .iter()
        .find(|p| p.name == *plugin)?
        .package_sha256;
    let folder = [PLUGIN, plugin];
    let index = read_plain(copy, &[&folder[..], &[INDEX]].concat())?;
    if hex(&index) != *digest {
        return None;
    }
    let wanted = rest.join("/");
    let line = std::str::from_utf8(&index)
        .ok()?
        .lines()
        .filter_map(|l| l.split_once("  "))
        .find(|(_, p)| *p == wanted)?;
    let bytes = read_plain(copy, &[&folder[..], rest].concat())?;
    (hex(&bytes) == line.0).then_some((kind, bytes))
}

/// The set beside a copy as the apply writes it: the annex, the tag it
/// was vouched at and each plugin with its package digest.
#[derive(serde::Deserialize)]
struct Set {
    annex: String,
    tag: String,
    plugins: Vec<SetPlugin>,
}

#[derive(serde::Deserialize)]
struct SetPlugin {
    name: String,
    package_sha256: String,
}

/// The parts of `path`, the raw path as it came, when it is plain: no
/// percent at all (nothing the site serves is named with one, so nothing
/// encoded is decoded), no backslash, and no empty, `.` or `..` part.
fn plain_parts(path: &str) -> Option<Vec<&str>> {
    let rest = path.strip_prefix('/')?;
    if rest.contains(['%', '\\', '\0']) {
        return None;
    }
    let parts: Vec<&str> = rest.split('/').collect();
    parts
        .iter()
        .all(|p| !p.is_empty() && *p != "." && *p != "..")
        .then_some(parts)
}

/// The type of a file named `name`, by its extension in [`KINDS`].
fn kind_of(name: &str) -> Option<&'static str> {
    let (_, ext) = name.rsplit_once('.')?;
    KINDS
        .iter()
        .find(|(e, _)| e.eq_ignore_ascii_case(ext))
        .map(|(_, k)| *k)
}

/// The bytes of the regular file `parts` names under `copy`, when no part
/// of the way, `copy` itself included, is a link: each is looked at
/// without following it, a folder must be a folder and the file a
/// regular file.
fn read_plain(copy: &Path, parts: &[&str]) -> Option<Vec<u8>> {
    let (last, folders) = parts.split_last()?;
    let mut at = copy.to_path_buf();
    if !std::fs::symlink_metadata(&at).ok()?.is_dir() {
        return None;
    }
    for f in folders {
        at.push(f);
        if !std::fs::symlink_metadata(&at).ok()?.is_dir() {
            return None;
        }
    }
    at.push(last);
    if !std::fs::symlink_metadata(&at).ok()?.is_file() {
        return None;
    }
    std::fs::read(&at).ok()
}

/// The lowercase hex of the SHA-256 of `bytes`, as `sha256sum` writes it.
fn hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const ANNEX: &str = settings::view::annex::NAME;
    /// The tag the settings pin the annex at in these tests.
    const PINNED: &str = "v1.1.0-beta.2";
    const SCRIPT: &[u8] = b"export const room = 1;\n";
    /// The copy's own set, as the apply writes it in the copy.
    const SET: &str = "vouched.json";

    /// A copy as the apply writes it, in `dir`, with its set beside it as
    /// the swap copies it: one plugin, `room`, with a manifest, a script
    /// and an index naming both; a file `stray.js` in the folder that the
    /// index does not name.
    fn copy_in(dir: &Path) -> PathBuf {
        let copy = copy_alone(dir);
        std::fs::copy(copy.join(SET), beside(&copy)).unwrap();
        copy
    }

    /// The set beside `copy`.
    fn beside(copy: &Path) -> PathBuf {
        copy.with_file_name(format!("{ANNEX}{SET_BESIDE}"))
    }

    /// [`copy_in`]'s copy with no set beside it.
    fn copy_alone(dir: &Path) -> PathBuf {
        let copy = dir.join(ANNEX);
        let room = copy.join("plugin/room");
        std::fs::create_dir_all(room.join("dist")).unwrap();
        std::fs::write(room.join("tehas-plugin.json"), b"{}").unwrap();
        std::fs::write(room.join("dist/main.js"), SCRIPT).unwrap();
        std::fs::write(room.join("stray.js"), b"stray").unwrap();
        index(&copy);
        copy
    }

    /// The index of `room` over its manifest and its script, and the set
    /// naming its digest.
    fn index(copy: &Path) {
        let room = copy.join("plugin/room");
        let mut lines = Vec::new();
        for p in ["dist/main.js", "tehas-plugin.json"] {
            lines.push(format!(
                "{}  {p}\n",
                hex(&std::fs::read(room.join(p)).unwrap())
            ));
        }
        let index = lines.concat();
        std::fs::write(room.join(INDEX), &index).unwrap();
        let set = json!({
            "annex": ANNEX,
            "tag": PINNED,
            "annex_release": "1.1",
            "plugins": [{"name": "room", "package_sha256": hex(index.as_bytes())}],
        });
        std::fs::write(copy.join(SET), set.to_string()).unwrap();
    }

    fn ancestors() -> Vec<String> {
        vec![
            "http://industry.tehas".to_owned(),
            "http://acme-web.tehas".to_owned(),
        ]
    }

    /// `path` asked of the view site whose copy is `copy`.
    fn get(copy: Option<&Path>, path: &str) -> Response<Out> {
        answer(
            copy.and_then(Path::parent).map(|v| (v, PINNED)),
            ANNEX,
            &Method::GET,
            path,
            &ancestors(),
        )
    }

    async fn body(r: Response<Out>) -> Vec<u8> {
        r.into_body().collect().await.unwrap().to_bytes().to_vec()
    }

    /// The one refusal: a 404 with the body every unknown path has, and no
    /// cookie.
    async fn refused(r: Response<Out>, why: &str) {
        assert_eq!(r.status(), StatusCode::NOT_FOUND, "{why}");
        assert!(r.headers().get(header::SET_COOKIE).is_none(), "{why}");
        // Only a served file is open to other origins.
        assert!(
            r.headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
                .is_none(),
            "{why}"
        );
        let want = body(not_found()).await;
        assert_eq!(body(r).await, want, "{why}: not the one body");
    }

    #[tokio::test]
    async fn a_file_the_index_names_with_its_digest_is_served() {
        let d = testing::TestDir::new("workshop-annex-view-good");
        let copy = copy_in(d.path());
        let r = get(Some(&copy), "/plugin/room/dist/main.js");
        assert_eq!(r.status(), StatusCode::OK);
        let h = r.headers().clone();
        assert_eq!(h[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        let csp = h[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(
            csp.starts_with("default-src 'self'; connect-src 'none'"),
            "{csp}"
        );
        assert!(
            csp.contains("frame-ancestors http://industry.tehas http://acme-web.tehas"),
            "{csp}"
        );
        assert!(h.get(header::SET_COOKIE).is_none());
        // An opaque frame loads the view's modules only with this, and
        // never with credentials.
        assert_eq!(h[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
        assert!(h.get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS).is_none());
        assert_eq!(body(r).await, SCRIPT);
    }

    #[tokio::test]
    async fn a_tampered_byte_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-tampered");
        let copy = copy_in(d.path());
        let mut bytes = SCRIPT.to_vec();
        bytes[0] ^= 1;
        std::fs::write(copy.join("plugin/room/dist/main.js"), bytes).unwrap();
        refused(
            get(Some(&copy), "/plugin/room/dist/main.js"),
            "tampered file",
        )
        .await;
    }

    /// A whole copy as the workshop's user could build it, its own set,
    /// index and files agreeing, put where the copy was: the digest the
    /// serve checks comes from the set the apply wrote beside the copy,
    /// never from the copy, so nothing of it is served (#2528).
    #[tokio::test]
    async fn a_forged_copy_that_agrees_with_itself_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-forged");
        let copy = copy_in(d.path());
        std::fs::write(copy.join("plugin/room/dist/main.js"), b"alert(1);\n").unwrap();
        index(&copy);
        refused(get(Some(&copy), "/plugin/room/dist/main.js"), "forged copy").await;
        refused(
            get(Some(&copy), "/plugin/room/tehas-plugin.json"),
            "forged copy",
        )
        .await;
    }

    /// A copy whose set beside it names another tag than the one the
    /// settings clone pins now serves nothing, so a copy of a release the pin
    /// moved away from is never served, even one a clear missed (#2528).
    #[tokio::test]
    async fn a_copy_whose_set_names_another_tag_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-moved");
        let copy = copy_in(d.path());
        let mut set: serde_json::Value =
            serde_json::from_slice(&std::fs::read(beside(&copy)).unwrap()).unwrap();
        for other in [json!("v1.1.0-beta.1"), json!(""), serde_json::Value::Null] {
            set["tag"] = other.clone();
            std::fs::write(beside(&copy), set.to_string()).unwrap();
            refused(
                get(Some(&copy), "/plugin/room/dist/main.js"),
                &format!("a set of {other}"),
            )
            .await;
        }
        set.as_object_mut().unwrap().remove("tag");
        std::fs::write(beside(&copy), set.to_string()).unwrap();
        refused(get(Some(&copy), "/plugin/room/dist/main.js"), "no tag").await;
    }

    /// A copy with no set beside it, or a set beside it that is a link,
    /// serves nothing: its own set is never enough (#2528).
    #[tokio::test]
    async fn a_copy_with_no_set_beside_it_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-alone");
        let copy = copy_alone(d.path());
        refused(
            get(Some(&copy), "/plugin/room/dist/main.js"),
            "no set beside",
        )
        .await;
        let elsewhere = d.path().join("elsewhere.json");
        std::fs::copy(copy.join(SET), &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, beside(&copy)).unwrap();
        refused(
            get(Some(&copy), "/plugin/room/dist/main.js"),
            "a linked set",
        )
        .await;
    }

    #[tokio::test]
    async fn an_index_that_is_not_the_vouched_one_serves_nothing() {
        let d = testing::TestDir::new("workshop-annex-view-index");
        let copy = copy_in(d.path());
        let at = copy.join("plugin/room").join(INDEX);
        let mut index = std::fs::read(&at).unwrap();
        index.extend_from_slice(format!("{}  stray.js\n", hex(b"stray")).as_bytes());
        std::fs::write(&at, index).unwrap();
        refused(get(Some(&copy), "/plugin/room/stray.js"), "index changed").await;
        refused(
            get(Some(&copy), "/plugin/room/dist/main.js"),
            "index changed",
        )
        .await;
    }

    #[tokio::test]
    async fn a_path_not_in_the_index_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-unlisted");
        let copy = copy_in(d.path());
        for path in [
            "/plugin/room/stray.js",
            "/plugin/room/tehas-package.sha256",
            "/plugin/room/",
            "/plugin/room",
            "/plugin/",
            "/",
            "/vouched.json",
            "/plugin/other/dist/main.js",
            "/dist/main.js",
        ] {
            refused(get(Some(&copy), path), path).await;
        }
    }

    #[tokio::test]
    async fn a_path_that_climbs_or_hides_a_part_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-traversal");
        let copy = copy_in(d.path());
        for path in [
            "/plugin/room/../room/dist/main.js",
            "/plugin/room/./dist/main.js",
            "/plugin/room/dist/../dist/main.js",
            "/plugin/room//dist/main.js",
            "/plugin/room/%2e%2e/room/dist/main.js",
            "/plugin/room/%2E%2E/room/dist/main.js",
            "/plugin/room/dist%2fmain.js",
            "/plugin/room/dist/%6dain.js",
            "/plugin/room/dist\\main.js",
            "/plugin/room%2F..%2Fwall/dist/main.js",
            "/plugin/../vouched.json",
        ] {
            refused(get(Some(&copy), path), path).await;
        }
    }

    #[tokio::test]
    async fn an_annex_off_or_removed_serves_nothing() {
        let d = testing::TestDir::new("workshop-annex-view-off");
        let copy = copy_in(d.path());
        // Off: the workshop does not serve it, whatever the copy holds.
        refused(get(None, "/plugin/room/dist/main.js"), "annex off").await;
        // Removed: the apply took the copy away.
        std::fs::remove_dir_all(&copy).unwrap();
        refused(
            get(Some(&copy), "/plugin/room/dist/main.js"),
            "annex removed",
        )
        .await;
    }

    #[tokio::test]
    async fn a_link_in_the_copy_is_not_followed() {
        let d = testing::TestDir::new("workshop-annex-view-link");
        let copy = copy_in(d.path());
        let room = copy.join("plugin/room");
        // A file that is a link to bytes that match its line.
        let elsewhere = d.path().join("elsewhere.js");
        std::fs::write(&elsewhere, SCRIPT).unwrap();
        std::fs::remove_file(room.join("dist/main.js")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, room.join("dist/main.js")).unwrap();
        refused(
            get(Some(&copy), "/plugin/room/dist/main.js"),
            "a linked file",
        )
        .await;
        // A folder on the way that is a link.
        std::fs::remove_file(room.join("dist/main.js")).unwrap();
        let other = d.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("main.js"), SCRIPT).unwrap();
        std::fs::remove_dir_all(room.join("dist")).unwrap();
        std::os::unix::fs::symlink(&other, room.join("dist")).unwrap();
        refused(
            get(Some(&copy), "/plugin/room/dist/main.js"),
            "a linked folder",
        )
        .await;
        // The copy itself a link, its set beside it.
        let real = copy_in(&d.path().join("real"));
        let views = d.path().join("views");
        std::fs::create_dir_all(&views).unwrap();
        let linked = views.join(ANNEX);
        std::os::unix::fs::symlink(&real, &linked).unwrap();
        std::fs::copy(beside(&real), beside(&linked)).unwrap();
        refused(
            get(Some(&linked), "/plugin/room/dist/main.js"),
            "a linked copy",
        )
        .await;
    }

    #[tokio::test]
    async fn only_get_is_answered() {
        let d = testing::TestDir::new("workshop-annex-view-method");
        let copy = copy_in(d.path());
        for m in [Method::POST, Method::PUT, Method::DELETE, Method::HEAD] {
            let r = answer(
                copy.parent().map(|v| (v, PINNED)),
                ANNEX,
                &m,
                "/plugin/room/dist/main.js",
                &ancestors(),
            );
            refused(r, m.as_str()).await;
        }
    }

    #[tokio::test]
    async fn a_type_not_listed_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-kind");
        let copy = copy_in(d.path());
        let room = copy.join("plugin/room");
        std::fs::write(room.join("dist/run.sh"), b"echo").unwrap();
        let mut index = std::fs::read_to_string(room.join(INDEX)).unwrap();
        index.push_str(&format!("{}  dist/run.sh\n", hex(b"echo")));
        std::fs::write(room.join(INDEX), &index).unwrap();
        let set = json!({
            "annex": ANNEX,
            "tag": PINNED,
            "annex_release": "1.1",
            "plugins": [{"name": "room", "package_sha256": hex(index.as_bytes())}],
        });
        std::fs::write(beside(&copy), set.to_string()).unwrap();
        refused(get(Some(&copy), "/plugin/room/dist/run.sh"), "no type").await;
        assert_eq!(
            get(Some(&copy), "/plugin/room/dist/main.js").status(),
            StatusCode::OK
        );
    }

    #[test]
    fn the_view_site_is_the_registrys_annex_with_its_label() {
        let name = format!("{ANNEX}{}", settings::view::annex::VIEW_LABEL);
        assert_eq!(annex_of(&name).as_deref(), Some(ANNEX));
        assert_eq!(annex_of("acme-view"), None);
        assert_eq!(annex_of(ANNEX), None);
        assert_eq!(annex_of(&format!("x{name}")), None);
        assert_eq!(
            policy(&[]),
            "default-src 'self'; connect-src 'none'; frame-ancestors 'none'"
        );
    }

    /// The view site through the whole door: its exact name picks its
    /// arm, which reads no session and sets no cookie, the sign-in's
    /// routes and the landing's included, and a served file comes from
    /// the copy in the folder of the view copies, while its set names the
    /// pinned tag.
    #[tokio::test]
    async fn the_door_serves_the_view_site_with_no_session_and_no_cookie() {
        let d = testing::TestDir::new("workshop-annex-view-door");
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        app.view_lists_dir(d.path().to_path_buf());
        app.annex_views_in(d.path().join("views"));
        copy_in(&d.path().join("views"));
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        })));
        let host = format!("{ANNEX}{}.tehas", settings::view::annex::VIEW_LABEL);
        let ask = |path: &str, cookie: Option<&str>| {
            let mut b = Request::builder()
                .uri(path)
                .header(header::HOST, host.as_str());
            if let Some(c) = cookie {
                b = b.header(header::COOKIE, c);
            }
            b.body(axum::body::Body::empty()).unwrap()
        };
        let r = Arc::clone(&app)
            .ask_door(ask("/plugin/room/dist/main.js", Some("industry-session=x")))
            .await;
        assert_eq!(r.status(), StatusCode::OK);
        assert!(r.headers().get(header::SET_COOKIE).is_none());
        assert_eq!(body(r).await, SCRIPT);
        for path in [
            "/auth/signin",
            "/auth/take?code=x",
            "/",
            "/health",
            "/api/x/messages",
        ] {
            let r = Arc::clone(&app).ask_door(ask(path, None)).await;
            refused(r, path).await;
        }
        // Not served: the same site answers nothing.
        let store = Arc::new(Store::open(&d.path().join("off.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let off = App::new(store, notify, Vec::new());
        off.view_lists_dir(d.path().to_path_buf());
        off.view_list_annexes(ViewListAnnexes::serving(&[]));
        let r = Arc::clone(&off)
            .ask_door(ask("/plugin/room/dist/main.js", None))
            .await;
        refused(r, "annex off").await;
        // Pinned at another tag than the copy's: the same site answers
        // nothing (#2528).
        let store = Arc::new(Store::open(&d.path().join("moved.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let moved = App::new(store, notify, Vec::new());
        moved.annex_views_in(d.path().join("views"));
        moved.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, "v1.2.0")]));
        let r = moved.ask_door(ask("/plugin/room/dist/main.js", None)).await;
        refused(r, "pin moved").await;
    }

    /// A settings clone in `dir`, the example settings with the workshop
    /// on Obeya for `acme-web` and Obeya's release pinned at `tag`.
    fn clone_pinning(dir: &Path, tag: &str) -> PathBuf {
        fn copy_tree(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for entry in std::fs::read_dir(from).unwrap() {
                let entry = entry.unwrap();
                let target = to.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy_tree(&entry.path(), &target);
                } else {
                    std::fs::copy(entry.path(), target).unwrap();
                }
            }
        }
        let repo = dir.join("settings");
        if !repo.exists() {
            copy_tree(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
                &repo,
            );
            std::fs::write(repo.join("release.pub"), b"key").unwrap();
            std::fs::write(
                repo.join("factories/acme-web/millwright.env"),
                "MW_REPO=acme/acme-web\nMW_ADAPTER=tehas\nMW_MCP_URL=http://127.0.0.1:9/mcp\n",
            )
            .unwrap();
        }
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        let text = std::fs::read_to_string(industry_file(&example))
            .unwrap()
            .replace(
                "\nservers = []\n",
                "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
            );
        let text = format!(
            "{text}\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
             model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n\
             annexes = [\"{ANNEX}\"]\n\
             \n[annex.{ANNEX}]\nurl = \"https://plant.example.org\"\nlisten = \"127.0.0.1:8493\"\n\
             \n[annex.{ANNEX}.release]\ntag = \"{tag}\"\nkey = \"release.pub\"\n\
             \n[annex.{ANNEX}.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n"
        );
        std::fs::write(industry_file(&repo), text).unwrap();
        repo
    }

    /// The industry file of the settings at `repo`, by the name settings
    /// gives it.
    fn industry_file(repo: &Path) -> PathBuf {
        let files = settings::workshop_files(repo, std::iter::empty::<(&str, &Path)>()).unwrap();
        repo.join(&files[0].0)
    }

    /// The set beside `copy` naming `tag`, as an apply of that tag writes it.
    fn set_tag(copy: &Path, tag: &str) {
        let mut set: serde_json::Value =
            serde_json::from_slice(&std::fs::read(beside(copy)).unwrap()).unwrap();
        set["tag"] = json!(tag);
        std::fs::write(beside(copy), set.to_string()).unwrap();
    }

    /// The door of a workshop booted on the settings clone `repo`, serving
    /// the view copies in `views`.
    fn booted(d: &Path, repo: &Path, views: &Path) -> Arc<App> {
        let store = Arc::new(Store::open(&d.join("pins.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        app.annex_views_in(views.to_path_buf());
        let s = settings::load(repo).unwrap_or_else(|p| panic!("{:?}", p.0));
        app.view_list_annexes(ViewListAnnexes::of(&s, repo));
        app
    }

    fn ask_view(path: &str) -> AxumRequest {
        let host = format!("{ANNEX}{}.tehas", settings::view::annex::VIEW_LABEL);
        Request::builder()
            .uri(path)
            .header(header::HOST, host.as_str())
            .body(axum::body::Body::empty())
            .unwrap()
    }

    /// The pin is the one the settings clone holds now, read at serve
    /// time, not the one it held when the workshop started (#2528): once
    /// it moves, before the apply, the old copy is not served.
    #[tokio::test]
    async fn a_copy_of_the_tag_the_pin_moved_from_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-pin-moved");
        let repo = clone_pinning(d.path(), PINNED);
        let views = d.path().join("views");
        copy_in(&views);
        let app = booted(d.path(), &repo, &views);
        let main = "/plugin/room/dist/main.js";
        let r = Arc::clone(&app).ask_door(ask_view(main)).await;
        assert_eq!(r.status(), StatusCode::OK, "pinned at boot");
        clone_pinning(d.path(), "v1.2.0");
        refused(
            Arc::clone(&app).ask_door(ask_view(main)).await,
            "pin moved, old copy",
        )
        .await;
    }

    /// Once the apply has put in the copy of the tag the settings clone
    /// pins now, it is served at once, with no restart (#2528).
    #[tokio::test]
    async fn a_copy_applied_for_the_new_pin_is_served_with_no_restart() {
        let d = testing::TestDir::new("workshop-annex-view-pin-applied");
        let repo = clone_pinning(d.path(), PINNED);
        let views = d.path().join("views");
        let copy = copy_in(&views);
        let app = booted(d.path(), &repo, &views);
        let main = "/plugin/room/dist/main.js";
        clone_pinning(d.path(), "v1.2.0");
        set_tag(&copy, "v1.2.0");
        let r = Arc::clone(&app).ask_door(ask_view(main)).await;
        assert_eq!(r.status(), StatusCode::OK, "applied, no restart");
        assert_eq!(body(r).await, SCRIPT);
    }

    /// A settings clone that cannot be read serves nothing (#2528).
    #[tokio::test]
    async fn a_settings_clone_that_cannot_be_read_serves_nothing() {
        let d = testing::TestDir::new("workshop-annex-view-pin-unread");
        let repo = clone_pinning(d.path(), PINNED);
        let views = d.path().join("views");
        copy_in(&views);
        let app = booted(d.path(), &repo, &views);
        let main = "/plugin/room/dist/main.js";
        let r = Arc::clone(&app).ask_door(ask_view(main)).await;
        assert_eq!(r.status(), StatusCode::OK, "pinned at boot");
        let industry = industry_file(&repo);
        std::fs::remove_file(&industry).unwrap();
        refused(
            Arc::clone(&app).ask_door(ask_view(main)).await,
            "no industry.toml",
        )
        .await;
        std::fs::create_dir(&industry).unwrap();
        refused(
            Arc::clone(&app).ask_door(ask_view(main)).await,
            "industry.toml unreadable",
        )
        .await;
    }

    /// The pin moves just after the serve read the clone's industry file,
    /// then moves back: the tags kept are the ones the bytes read pin,
    /// never those of a later read, so the copy of the tag the pin moved
    /// away from is never served (#2528).
    #[tokio::test]
    async fn a_pin_that_moves_between_the_read_and_the_parse_and_back_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-pin-race");
        let repo = clone_pinning(d.path(), "v1.2.0");
        let views = d.path().join("views");
        copy_in(&views);
        let at = d.path().to_path_buf();
        let pins = Pins {
            between: Some(Box::new(move || {
                clone_pinning(&at, PINNED);
            })),
            ..Pins::of(repo.clone())
        };
        let serve = |pins: &Pins| {
            let tag = pins.now(ANNEX);
            answer(
                tag.as_deref().map(|t| (views.as_path(), t)),
                ANNEX,
                &Method::GET,
                "/plugin/room/dist/main.js",
                &ancestors(),
            )
        };
        refused(serve(&pins), "the bytes read pin v1.2.0").await;
        // The pin moves back to v1.2.0: the copy of PINNED is the copy of
        // the tag it moved away from.
        let pins = Pins {
            between: None,
            ..pins
        };
        clone_pinning(d.path(), "v1.2.0");
        refused(serve(&pins), "pin moved back, old copy").await;
        clone_pinning(d.path(), PINNED);
        assert_eq!(serve(&pins).status(), StatusCode::OK, "pinned again");
    }

    /// A broken industry file serves nothing and is not kept: the next
    /// serve reads it again, so once it is fixed the copy is served with
    /// no restart (#2528).
    #[tokio::test]
    async fn a_broken_industry_file_then_fixed_is_served_with_no_restart() {
        let d = testing::TestDir::new("workshop-annex-view-pin-broken");
        let repo = clone_pinning(d.path(), PINNED);
        let views = d.path().join("views");
        copy_in(&views);
        let app = booted(d.path(), &repo, &views);
        let main = "/plugin/room/dist/main.js";
        let industry = industry_file(&repo);
        let good = std::fs::read(&industry).unwrap();
        std::fs::write(&industry, b"[annex.obeya\ntag = ").unwrap();
        refused(
            Arc::clone(&app).ask_door(ask_view(main)).await,
            "industry.toml broken",
        )
        .await;
        std::fs::write(&industry, &good).unwrap();
        let r = Arc::clone(&app).ask_door(ask_view(main)).await;
        assert_eq!(r.status(), StatusCode::OK, "fixed, no restart");
    }

    /// The factories' and the models' files are not part of the pin read:
    /// a broken factory file while the pin moves does not keep the site at
    /// 404 once the copy of the new pin is in (#2528).
    #[tokio::test]
    async fn a_broken_factory_file_does_not_hold_the_pin() {
        let d = testing::TestDir::new("workshop-annex-view-pin-factory");
        let repo = clone_pinning(d.path(), PINNED);
        let views = d.path().join("views");
        let copy = copy_in(&views);
        let app = booted(d.path(), &repo, &views);
        let main = "/plugin/room/dist/main.js";
        let factory = repo.join(settings::factory_file("acme-web"));
        let good = std::fs::read(&factory).unwrap();
        std::fs::write(&factory, b"not = [toml").unwrap();
        clone_pinning(d.path(), "v1.2.0");
        set_tag(&copy, "v1.2.0");
        let r = Arc::clone(&app).ask_door(ask_view(main)).await;
        assert_eq!(r.status(), StatusCode::OK, "pin v1.2.0, copy v1.2.0");
        std::fs::write(&factory, &good).unwrap();
        let r = Arc::clone(&app).ask_door(ask_view(main)).await;
        assert_eq!(r.status(), StatusCode::OK, "factory fixed, still served");
    }

    /// The session cookie names no domain, so it stays on the one site
    /// that set it and never reaches a view site beside it.
    #[test]
    fn the_session_cookie_is_host_only() {
        for c in [
            auth::set_cookie("http://industry.tehas", "x"),
            auth::host_site_cookie("http://acme-web-host.tehas", "x"),
        ] {
            assert!(!c.to_ascii_lowercase().contains("domain"), "{c}");
        }
    }
}
