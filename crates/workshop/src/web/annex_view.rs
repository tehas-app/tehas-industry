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
//! a policy of its own origin alone ([`policy`]), `nosniff`, a type from
//! [`KINDS`] and a `frame-ancestors` of the landing site alone. Anything else, an
//! annex this industry does not serve, one off or removed when the
//! workshop started, a copy of a release the clone's pin moved away from,
//! a clone that cannot be read, a path that is not plain, a path not in the index, a digest that does not match, a
//! link, a type not listed, a file larger than [`LARGEST`]: 404, with the
//! one body every other unknown path has.
//!
//! Each file is served at `/plugin/<name>/<path>` and under its version,
//! `/_v/<version>/plugin/<name>/<path>` (#2582), the scheme the factory's
//! plugin gate has (tehas-app/tehas-factory#4617). The version is the
//! first 16 hex digits of the plugin's package digest in the set beside
//! the copy, so it changes whenever a byte of the plugin does. A file
//! that is not a page, under that version, is kept for good; a page and
//! a file on a plain path are `no-store`, and a refusal keeps
//! `no-cache`; no answer has an `ETag`. Another version
//! is the one 404, never the bytes installed now, so a room left open
//! across an apply fails where it shows and a reload gets the new version
//! whole. A navigation to a plain path is a 303 to the same path and
//! query under the version, and the view's relative URLs then resolve
//! under it by themselves. A plugin whose vouched manifest declares view
//! modules may compile WebAssembly; no other may.
//!
//! The site serves no kit. If it comes to serve one for a 2.x view, it
//! serves it at `/_kit/_v/<kit version>/<file>`, the version being the
//! first 16 hex digits of the sha256 of the kit's `MANIFEST`, and the
//! page's import map names the kit there, as the factory does
//! (tehas-app/tehas-factory#4618).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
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
const KINDS: [(&str, &str); 18] = [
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
    // A view's modules, under `dist/view/wasm/` (#2582).
    ("wasm", "application/wasm"),
];

/// The first part of a path under a version, `/_v/<version>/` (#2582).
const VERSIONED: &str = "_v";

/// How long a file under its version is kept: for good, by anyone. Public,
/// as the site reads no session and sets no cookie, so every person gets
/// the same bytes (#2582).
const KEPT: &str = "public, max-age=31536000, immutable";

/// A page, a plain path and a redirect: never kept (#2582).
const NOT_KEPT: &str = "no-store";

/// The most bytes the site reads of one file of a copy, its set or an
/// index (#2557). Every serve reads and hashes the file it answers with,
/// so this bounds the cost of one; a larger file is refused, with its
/// reason in the workshop's log, and never read whole.
const LARGEST: u64 = 16 * 1024 * 1024;

/// The most answers of the view sites under way at once, far under the
/// workshop's connections ([`net::WORKSHOP_MOST`]), so the pages and the
/// sign-in always have the rest; as much fewer where it takes fewer of those
/// ([`App::fit`]). A file that fits in the system's buffers is
/// under way for a moment only, however slowly it is read.
pub(crate) const UNDER_WAY: usize = 64;

/// A file's bytes with their place among [`UNDER_WAY`], which is free again
/// when the last of them is written or the connection has ended.
struct Placed(
    Vec<u8>,
    #[expect(dead_code, reason = "held, not read")] Option<OwnedSemaphorePermit>,
);

impl AsRef<[u8]> for Placed {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

/// The annexes whose view files this workshop serves: those of the
/// registry the settings register with a release and turn on for at least
/// one factory, read when the workshop starts. One off or removed is not
/// among them. The tag each is pinned at is not taken from here but read
/// at serve time ([`Pins`], #2528).
pub(crate) fn served(s: &settings::Settings) -> BTreeSet<String> {
    s.registry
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

    /// These, with `between` done just after each read of the clone.
    #[cfg(test)]
    pub(crate) fn with_between(self, between: impl Fn() + Send + Sync + 'static) -> Pins {
        Pins {
            between: Some(Box::new(between)),
            ..self
        }
    }

    /// The tag the settings clone pins `annex` at now, or None when it
    /// pins none or cannot be read ([`Pins::all`]).
    pub(crate) fn now(&self, annex: &str) -> Option<String> {
        self.all().remove(annex)
    }

    /// The tag the settings clone pins each annex at now, by its name: all
    /// of one moment. Empty when the clone cannot be read.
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
    pub(crate) fn all(&self) -> Tags {
        self.read().unwrap_or_default()
    }

    fn read(&self) -> Option<Tags> {
        let Some(repo) = &self.repo else {
            return super::lock(&self.kept).as_ref().map(|k| k.1.clone());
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
            return Some(tags.clone());
        }
        let tags = settings::view::annex::pins(std::str::from_utf8(&bytes).ok()?).ok()?;
        *super::lock(&self.kept) = Some((bytes, tags.clone()));
        Some(tags)
    }
}

/// The annex whose view site `first`, a host's first label, names:
/// `<annex>-view` ([`settings::view::annex::VIEW_LABEL`]), of the built-in
/// registry or one `registered` says the settings' registry holds.
pub(crate) fn annex_of(first: &str, registered: impl Fn(&str) -> bool) -> Option<String> {
    let name = first.strip_suffix(settings::view::annex::VIEW_LABEL)?;
    let built_in = settings::view::annex::Registry::default();
    (built_in.iter().any(|a| a.name == name) || registered(name)).then(|| name.to_owned())
}

/// The two sites that the header of a view's files names, both from the
/// settings and never from a request. None where there is no sign-in set up.
#[derive(Clone, Copy, Default)]
pub(crate) struct Named<'a> {
    /// The annex's own view site ([`App::view_site`]), which a page's frame is
    /// written with too.
    pub(crate) own: Option<&'a str>,
    /// The landing site.
    pub(crate) landing: Option<&'a str>,
}

/// The policy of every file the site serves: its own origin alone, no
/// connection at all (a view reaches nothing but its host, over its port),
/// framed only by the landing site, or by none where there is no landing
/// site, and no form to post to and no base to resolve against, which neither
/// falls back to `default-src` (a view opened on its own sends no form;
/// #2865). A plugin whose vouched manifest declares view modules
/// (`modules`) may also compile WebAssembly, and no other (#2582).
///
/// The origin is said twice, as `'self'` and by its name: the shell's frame has
/// no origin of its own, and a browser may not take `'self'` for the site there.
pub(crate) fn policy(named: Named<'_>, modules: bool) -> String {
    let own = named.own.map(|o| format!(" {o}")).unwrap_or_default();
    let framed = named.landing.unwrap_or("'none'");
    let wasm = if modules { " 'wasm-unsafe-eval'" } else { "" };
    format!(
        "default-src 'self'{own}{wasm}; connect-src 'none'; frame-ancestors {framed}; \
         form-action 'none'; base-uri 'none'"
    )
}

/// The path on the view site under which plugin `plugin`'s files are
/// served at `version`, on the site `origin` (empty for a path alone):
/// `<origin>/_v/<version>/plugin/<plugin>/`. The version sits above the
/// plugin's folder, so a relative URL in the view resolves under it
/// (#2582).
pub(crate) fn scope(origin: &str, version: &str, plugin: &str) -> String {
    format!("{origin}/{VERSIONED}/{version}/{PLUGIN}/{plugin}/")
}

/// The version plugin `plugin` of `annex`'s copy in `views` is served
/// under while the set beside it names `pinned`: the first 16 hex digits
/// of its package digest there. None when the set does not name the pin
/// or the plugin, or the digest is not one.
pub(crate) fn version(views: &Path, pinned: &str, annex: &str, plugin: &str) -> Option<String> {
    let set = set_of(views, annex, pinned)?;
    versioned(set.digest(plugin)?).map(str::to_owned)
}

/// Whether some plugin of `annex`'s copy in `views` is served under
/// `version` while the set beside it names `pinned`: what a page framed
/// from that version may still call (#2586).
pub(crate) fn serves_version(views: &Path, pinned: &str, annex: &str, version: &str) -> bool {
    set_of(views, annex, pinned).is_some_and(|set| {
        set.plugins
            .iter()
            .any(|p| versioned(&p.package_sha256) == Some(version))
    })
}

/// The version a plugin whose package digest is `digest` is served
/// under: its first 16 hex digits, or None when the digest is not one.
fn versioned(digest: &str) -> Option<&str> {
    let hex = digest.len() == 64
        && digest
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    hex.then(|| &digest[..16])
}

/// What the site is asked: the method, the raw path and query as they
/// came, and whether the browser says it is a navigation.
pub(crate) struct Ask<'a> {
    pub(crate) method: Method,
    pub(crate) path: &'a str,
    pub(crate) query: Option<&'a str>,
    pub(crate) navigate: bool,
}

impl<'a> Ask<'a> {
    /// `req` as the site reads it.
    pub(crate) fn of(req: &'a AxumRequest) -> Ask<'a> {
        Ask {
            method: req.method().clone(),
            path: req.uri().path(),
            query: req.uri().query(),
            navigate: req
                .headers()
                .get(SEC_FETCH_MODE)
                .is_some_and(|m| m.as_bytes() == b"navigate"),
        }
    }

    /// A `GET` of `path` that is not a navigation.
    pub(crate) fn get(path: &'a str) -> Ask<'a> {
        Ask {
            method: Method::GET,
            path,
            query: None,
            navigate: false,
        }
    }
}

/// The header by which a browser says what a request is for.
const SEC_FETCH_MODE: &str = "sec-fetch-mode";

/// The answer to `ask` of the view site of `annex`, whose copy and set
/// are in `views` when this workshop serves it, with the tag the settings
/// clone pins it at now. A file's bytes hold `place`,
/// None where the workshop itself asks.
pub(crate) fn answer(
    views: Option<(&Path, &str)>,
    annex: &str,
    ask: &Ask,
    named: Named<'_>,
    place: Option<OwnedSemaphorePermit>,
) -> Response<Out> {
    match serve(views, annex, ask) {
        Some(Served::Moved(to)) => {
            let Ok(to) = HeaderValue::from_str(&to) else {
                return not_found();
            };
            let mut r = full(
                StatusCode::SEE_OTHER,
                "text/plain; charset=utf-8",
                Bytes::new(),
            );
            r.headers_mut().insert(header::LOCATION, to);
            r.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static(NOT_KEPT));
            r
        }
        Some(Served::File {
            kind,
            bytes,
            kept,
            modules,
        }) => {
            let mut r = full(
                StatusCode::OK,
                kind,
                Bytes::from_owner(Placed(bytes, place)),
            );
            if let Ok(p) = HeaderValue::from_str(&policy(named, modules)) {
                r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, p);
            }
            let cache = if kept { KEPT } else { NOT_KEPT };
            r.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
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

/// The set beside `annex`'s copy in `views`, when it names `pinned`.
fn set_of(views: &Path, annex: &str, pinned: &str) -> Option<Set> {
    let beside = format!("{annex}{SET_BESIDE}");
    let set: Set = serde_json::from_slice(&read_plain(views, &[&beside])?).ok()?;
    (set.annex == annex && set.tag == pinned).then_some(set)
}

/// What the site answers a request it serves.
enum Served {
    /// A file of the copy, with its type; `kept` when it is not a page
    /// and was asked under the set's version, and `modules` when its
    /// plugin's vouched manifest declares view modules.
    File {
        kind: &'static str,
        bytes: Vec<u8>,
        kept: bool,
        modules: bool,
    },
    /// A navigation to a plain path, moved to the same path and query
    /// under the set's version.
    Moved(String),
}

/// What of the copy `ask` names, once every check holds; None for
/// anything else. A path is `/plugin/<name>/<path>` or the same under
/// `/_v/<version>/`, where the version must be the one of the set beside
/// the copy for that plugin (#2582).
fn serve(views: Option<(&Path, &str)>, annex: &str, ask: &Ask) -> Option<Served> {
    if ask.method != Method::GET {
        return None;
    }
    let (views, pinned) = views?;
    let parts = plain_parts(ask.path)?;
    // A version is never decoded or climbed out of: `plain_parts` took
    // no `%`, `\`, `.` or `..` part, and the part after it must be the
    // plugin folder's, so one starting with `_` is refused.
    let (asked, parts) = match parts.as_slice() {
        [VERSIONED, version, rest @ ..] => (Some(*version), rest),
        all => (None, all),
    };
    let [first, plugin, rest @ ..] = parts else {
        return None;
    };
    if *first != PLUGIN || rest.is_empty() {
        return None;
    }
    let kind = kind_of(rest.last()?)?;
    // The set beside the copy, which the workshop's user cannot write,
    // never the copy's own. A copy of a release the clone's pin moved
    // away from is never served, even one a clear missed (#2528).
    let set = set_of(views, annex, pinned)?;
    let digest = set.digest(plugin)?;
    let copy = views.join(annex);
    let folder = [PLUGIN, plugin];
    let index = read_plain(&copy, &[&folder[..], &[INDEX]].concat())?;
    if hex(&index) != digest {
        return None;
    }
    // The digest is the index's sha256 now, 64 lower case hex digits.
    let version = &digest[..16];
    if asked.is_some_and(|a| a != version) {
        return None;
    }
    let bytes = indexed(&copy, &folder, &index, rest)?;
    if asked.is_none() && ask.navigate {
        let query = ask.query.map(|q| format!("?{q}")).unwrap_or_default();
        return Some(Served::Moved(format!(
            "/{VERSIONED}/{version}{}{query}",
            ask.path
        )));
    }
    let modules = indexed(&copy, &folder, &index, &[super::view_lists::MANIFEST])
        .and_then(|m| serde_json::from_slice::<Modules>(&m).ok())
        .is_some_and(|m| m.view_wasm.is_some_and(|w| !w.is_empty()));
    let page = kind.starts_with("text/html");
    Some(Served::File {
        kind,
        bytes,
        kept: asked.is_some() && !page,
        modules,
    })
}

/// The bytes of the file `rest` names in the plugin `folder` of `copy`,
/// when `index`, the plugin's vouched index, names it with their digest.
fn indexed(copy: &Path, folder: &[&str], index: &[u8], rest: &[&str]) -> Option<Vec<u8>> {
    let wanted = rest.join("/");
    let line = std::str::from_utf8(index)
        .ok()?
        .lines()
        .filter_map(|l| l.split_once("  "))
        .find(|(_, p)| *p == wanted)?;
    let bytes = read_plain(copy, &[folder, rest].concat())?;
    (hex(&bytes) == line.0).then_some(bytes)
}

/// What the site reads of a plugin's vouched manifest: whether it
/// declares view modules, `view_wasm`, a name to each module under
/// `dist/view/wasm/` (the vendored `api/plugin-manifest.schema.json`, and
/// the plugin standard's views section). A manifest that does not read
/// declares none.
#[derive(serde::Deserialize)]
struct Modules {
    #[serde(default)]
    view_wasm: Option<BTreeMap<String, serde::de::IgnoredAny>>,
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

impl Set {
    /// The package digest the set names for `plugin`.
    fn digest(&self, plugin: &str) -> Option<&str> {
        self.plugins
            .iter()
            .find(|p| p.name == plugin)
            .map(|p| p.package_sha256.as_str())
    }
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
/// regular file of at most [`LARGEST`] bytes.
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
    let meta = std::fs::symlink_metadata(&at).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() > LARGEST {
        too_large(&at);
        return None;
    }
    // Read at most one byte past the limit, so a file that grew after the
    // look above is still never read whole.
    let mut bytes = Vec::new();
    std::fs::File::open(&at)
        .ok()?
        .take(LARGEST + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > LARGEST {
        too_large(&at);
        return None;
    }
    Some(bytes)
}

/// Says in the workshop's log that the file at `at` is not served for
/// its size.
fn too_large(at: &Path) {
    eprintln!(
        "industry-workshop: annex view: {} is larger than {LARGEST} bytes, the most the view site reads; not served",
        at.display()
    );
}

use settings::view::annex::sha256sum_of as hex;

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use tehas_ports::fake::{FakeSite, World};

    const ANNEX: &str = settings::view::annex::NAME;
    /// The tag the settings pin the annex at in these tests.
    const PINNED: &str = "v1.1.0-beta.2";
    const SCRIPT: &[u8] = b"export const room = 1;\n";
    /// The copy's own set, as the apply writes it in the copy.
    const SET: &str = "vouched.json";
    /// The view's page, which loads its script by a relative URL.
    const PAGE: &[u8] = b"<!doctype html>\n<script type=\"module\" src=\"./app.js\"></script>\n";
    /// The view's script, which imports another by a relative URL.
    const APP: &[u8] = b"import { room } from \"../main.js\";\nimport \"./lib/util.js\";\n";
    const UTIL: &[u8] = b"export {};\n";
    /// A view's module, where the plugin standard places one.
    const WASM: &[u8] = b"\0asm\x01\0\0\0";
    /// The files of `room` its index names, with their bytes.
    const FILES: [(&str, &[u8]); 6] = [
        ("dist/main.js", SCRIPT),
        ("dist/view/app.js", APP),
        ("dist/view/index.html", PAGE),
        ("dist/view/lib/util.js", UTIL),
        ("dist/view/wasm/main.wasm", WASM),
        ("tehas-plugin.json", b"{}"),
    ];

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
        for (p, bytes) in FILES {
            let at = room.join(p);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, bytes).unwrap();
        }
        std::fs::write(room.join("stray.js"), b"stray").unwrap();
        index(&copy);
        copy
    }

    /// The index of `room` over the files of [`FILES`], and the set
    /// naming its digest.
    fn index(copy: &Path) {
        let room = copy.join("plugin/room");
        let mut lines = Vec::new();
        for (p, _) in FILES {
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

    const LANDING: &str = "http://industry.tehas";
    const NAMED: Named<'_> = Named {
        own: Some("http://obeya-view.tehas"),
        landing: Some(LANDING),
    };

    /// `path` asked of the view site whose copy is `copy`.
    fn get(copy: Option<&Path>, path: &str) -> Response<Out> {
        ask(copy, &Ask::get(path))
    }

    /// `ask` of the view site whose copy is `copy`.
    fn ask(copy: Option<&Path>, ask: &Ask) -> Response<Out> {
        answer(
            copy.and_then(Path::parent).map(|v| (v, PINNED)),
            ANNEX,
            ask,
            NAMED,
            None,
        )
    }

    /// A navigation to `path` with `query`.
    fn navigate<'a>(path: &'a str, query: Option<&'a str>) -> Ask<'a> {
        Ask {
            query,
            navigate: true,
            ..Ask::get(path)
        }
    }

    /// The version `room` of `copy` is served under: the first 16 hex
    /// digits of its package digest in the set beside the copy.
    fn version_of(copy: &Path) -> String {
        let set: serde_json::Value =
            serde_json::from_slice(&std::fs::read(beside(copy)).unwrap()).unwrap();
        set["plugins"][0]["package_sha256"].as_str().unwrap()[..16].to_owned()
    }

    /// `room`'s index and set written again over its files as they are,
    /// and the set copied beside the copy, as an apply of them would.
    fn vouch(copy: &Path) {
        index(copy);
        std::fs::copy(copy.join(SET), beside(copy)).unwrap();
    }

    fn header(r: &Response<Out>, name: header::HeaderName) -> Option<&str> {
        r.headers().get(name).map(|v| v.to_str().unwrap())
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
            csp.starts_with("default-src 'self' http://obeya-view.tehas; connect-src 'none'; "),
            "{csp}"
        );
        assert!(
            csp.contains("; frame-ancestors http://industry.tehas; "),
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

    /// A file the index names with its digest is served up to
    /// [`LARGEST`] bytes and refused one byte past it, as the index and
    /// the set vouch for it all the same (#2557).
    #[tokio::test]
    async fn a_file_larger_than_the_limit_is_not_served() {
        let d = testing::TestDir::new("workshop-annex-view-large");
        let copy = copy_in(d.path());
        let at = copy.join("plugin/room/dist/main.js");
        let mut bytes = vec![b' '; LARGEST as usize];
        std::fs::write(&at, &bytes).unwrap();
        vouch(&copy);
        let r = get(Some(&copy), "/plugin/room/dist/main.js");
        assert_eq!(r.status(), StatusCode::OK, "a file at the limit");
        assert_eq!(body(r).await.len(), bytes.len());
        bytes.push(b' ');
        std::fs::write(&at, &bytes).unwrap();
        vouch(&copy);
        refused(
            get(Some(&copy), "/plugin/room/dist/main.js"),
            "a file one byte over the limit",
        )
        .await;
    }

    /// A file far over the limit is refused by its size before a byte
    /// of it is read, so a huge one costs no more than a small one: this
    /// one is sparse and would take a long while to read whole (#2557).
    #[test]
    fn a_file_far_over_the_limit_is_never_read() {
        let d = testing::TestDir::new("workshop-annex-view-huge");
        let copy = copy_in(d.path());
        let at = copy.join("plugin/room/dist/main.js");
        std::fs::File::create(&at)
            .unwrap()
            .set_len(LARGEST * 1024)
            .unwrap();
        assert!(read_plain(&copy, &["plugin", "room", "dist", "main.js"]).is_none());
        // The index beside it, well under the limit, still reads.
        assert!(read_plain(&copy, &["plugin", "room", INDEX]).is_some());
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
            let name = m.as_str().to_owned();
            let r = ask(
                Some(&copy),
                &Ask {
                    method: m,
                    ..Ask::get("/plugin/room/dist/main.js")
                },
            );
            refused(r, &name).await;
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
        assert_eq!(annex_of(&name, |_| false).as_deref(), Some(ANNEX));
        assert_eq!(annex_of("acme-view", |_| false), None);
        assert_eq!(annex_of(ANNEX, |_| false), None);
        // One that the settings alone register, by its whole name.
        let registered = |name: &str| name == "acme";
        assert_eq!(annex_of("acme-view", registered).as_deref(), Some("acme"));
        for other in ["acme", "acme-view-view", "xacme-view", "-view"] {
            assert_eq!(annex_of(other, registered), None, "{other}");
        }
        assert_eq!(annex_of(&format!("x{name}"), |_| false), None);
        assert_eq!(
            policy(Named::default(), false),
            "default-src 'self'; connect-src 'none'; frame-ancestors 'none'; \
             form-action 'none'; base-uri 'none'"
        );
        assert_eq!(
            policy(Named::default(), true),
            "default-src 'self' 'wasm-unsafe-eval'; connect-src 'none'; \
             frame-ancestors 'none'; form-action 'none'; base-uri 'none'"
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

    /// Who may frame the files is the same whatever factories the workshop is
    /// on for: a public one, a private one and one whose repository is not known.
    #[tokio::test]
    async fn the_landing_site_alone_may_frame_whatever_the_factories() {
        struct Still;
        impl workshop_sessions::Sink for Still {
            fn input(&self, _: workshop_sessions::Input) {}
        }
        let (public, private, unknown) = ("acme-web", "acme-api", "acme-ops");
        let d = testing::TestDir::new("workshop-annex-view-frames");
        let views = d.path().join("views");
        copy_in(&views);
        let host = format!("{ANNEX}{}.tehas", settings::view::annex::VIEW_LABEL);
        let mut said = BTreeSet::new();
        let of: [&[&str]; 5] = [
            &[],
            &[public],
            &[private],
            &[unknown],
            &[public, private, unknown],
        ];
        for (n, factories) in of.into_iter().enumerate() {
            let store = Arc::new(Store::open(&d.path().join(format!("{n}.db"))).unwrap());
            let (notify, _) = broadcast::channel(16);
            let sink = |f: &&str| ((*f).to_owned(), Arc::new(Still) as Arc<dyn Sink>);
            let app = App::new(store, notify, factories.iter().map(sink).collect());
            app.annex_views_in(views.clone());
            app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
            app.sign_in_with(Arc::new(Auth::new(auth::Sites {
                origin: LANDING.to_owned(),
            })));
            app.set_known(Known {
                factories: factories.iter().map(|f| (*f).to_owned()).collect(),
                repos: [public, private]
                    .map(|f| (f.to_owned(), format!("acme/{f}")))
                    .into(),
                endpoints: Vec::new(),
            });
            let world = |f: &str| match f == private {
                true => World::new().private(),
                false => World::new(),
            };
            let site = |f: &str| {
                let site = FakeSite::new(&world(f));
                (f.to_owned(), Arc::new(site) as Arc<dyn tehas_ports::Site>)
            };
            app.read_public_words(&[public, private].map(site).into())
                .await;
            for path in [
                "/plugin/room/dist/main.js",
                "/plugin/room/dist/view/index.html",
            ] {
                let req = Request::builder().uri(path).header(header::HOST, &host);
                let req = req.body(axum::body::Body::empty()).unwrap();
                let r = Arc::clone(&app).ask_door(req).await;
                assert_eq!(r.status(), StatusCode::OK, "{path} {factories:?}");
                let policy = &r.headers()[header::CONTENT_SECURITY_POLICY];
                said.insert(policy.to_str().unwrap().to_owned());
                for (name, value) in r.headers() {
                    let value = value.to_str().unwrap();
                    assert!(!value.contains("acme"), "{name}: {value}");
                }
            }
        }
        let want = format!(
            "default-src 'self' http://obeya-view.tehas; connect-src 'none'; \
             frame-ancestors {LANDING}; \
             form-action 'none'; base-uri 'none'"
        );
        assert_eq!(said, BTreeSet::from([want]));
    }

    /// The whole header of each annex's files, by the landing site of the
    /// settings: its own view site and no other annex's, with the scheme and the
    /// port of the settings, whatever name the request came by.
    #[tokio::test]
    async fn each_view_s_header_names_its_own_site_from_the_settings() {
        const OTHER: &str = "plant-a";
        const TAIL: &str = "form-action 'none'; base-uri 'none'";
        let d = testing::TestDir::new("workshop-annex-view-origin");
        let views = d.path().join("views");
        let room = copy_in(&views).join("plugin/room");
        let set = std::fs::read_to_string(room.join("../..").join(SET)).unwrap();
        let mut set: Value = serde_json::from_str(&set).unwrap();
        set["annex"] = json!(OTHER);
        let at = views.join(OTHER).join("plugin/room");
        std::fs::create_dir_all(at.join("dist")).unwrap();
        for file in ["dist/main.js", INDEX] {
            std::fs::copy(room.join(file), at.join(file)).unwrap();
        }
        std::fs::write(views.join(format!("{OTHER}{SET_BESIDE}")), set.to_string()).unwrap();
        for (n, (landing, near)) in [
            (Some("http://industry.tehas"), "http://{}-view.tehas"),
            (
                Some("https://industry.example.org:8443"),
                "https://{}-view.example.org:8443",
            ),
            (
                Some("http://industry.example.org:8080"),
                "http://{}-view.example.org:8080",
            ),
            // A landing site of another name has no view site beside it.
            (Some("https://plant.example.org"), ""),
            (None, ""),
        ]
        .into_iter()
        .enumerate()
        {
            let store = Arc::new(Store::open(&d.path().join(format!("{n}.db"))).unwrap());
            let (notify, _) = broadcast::channel(16);
            let app = App::new(store, notify, Vec::new());
            app.annex_views_in(views.clone());
            let _ = app.annex_names.set([OTHER.to_owned()].into());
            app.view_list_annexes(ViewListAnnexes::serving(&[
                (ANNEX, PINNED),
                (OTHER, PINNED),
            ]));
            if let Some(origin) = landing {
                app.sign_in_with(Arc::new(Auth::new(auth::Sites {
                    origin: origin.to_owned(),
                })));
            }
            for annex in [ANNEX, OTHER] {
                let own = near.replace("{}", annex);
                assert_eq!(app.view_site(annex).unwrap_or_default(), own);
                let own = if own.is_empty() {
                    own
                } else {
                    format!(" {own}")
                };
                let want = format!(
                    "default-src 'self'{own}; connect-src 'none'; \
                     frame-ancestors {}; {TAIL}",
                    landing.unwrap_or("'none'")
                );
                for host in ["tehas", "TEHAS", "evil.example", "evil.example:81"] {
                    let req = Request::builder()
                        .uri("/plugin/room/dist/main.js")
                        .header(header::HOST, format!("{annex}-view.{host}"))
                        .header(header::ORIGIN, "https://evil.example")
                        .header("x-forwarded-host", "evil.example")
                        .header("x-forwarded-proto", "https")
                        .header("forwarded", "host=evil.example;proto=https");
                    let req = req.body(axum::body::Body::empty()).unwrap();
                    let r = Arc::clone(&app).ask_door(req).await;
                    assert_eq!(r.status(), StatusCode::OK, "{landing:?} {annex} {host}");
                    let said = header(&r, header::CONTENT_SECURITY_POLICY);
                    assert_eq!(said, Some(want.as_str()), "{landing:?} {annex} {host}");
                }
            }
        }
        // A name that a header cannot carry as it is gives no view site.
        for (n, bad) in [
            "http://industry.*",
            "http://industry.tehas/else",
            "http://industry.tehas;script-src *",
            "http://industry.tehas http://evil.example",
            "http://industry.tehas,http://evil.example",
            "http://industry.tehas\r\nset-cookie: a=b",
        ]
        .into_iter()
        .enumerate()
        {
            let store = Store::open(&d.path().join(format!("bad-{n}.db"))).unwrap();
            let app = App::new(Arc::new(store), broadcast::channel(16).0, Vec::new());
            app.sign_in_with(Arc::new(Auth::new(auth::Sites {
                origin: bad.to_owned(),
            })));
            assert_eq!(app.view_site(ANNEX), None, "{bad:?}");
        }
        // With view modules, the word for them comes last of the first part.
        let named = Named {
            own: Some("https://obeya-view.example.org:8443"),
            landing: Some("https://industry.example.org:8443"),
        };
        assert_eq!(
            policy(named, true),
            format!(
                "default-src 'self' https://obeya-view.example.org:8443 'wasm-unsafe-eval'; \
                 connect-src 'none'; frame-ancestors https://industry.example.org:8443; {TAIL}"
            )
        );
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
        // The example names the gateway's listener certificate at a host
        // path no test host has: the copy carries one that reads beside it.
        testing::give_example_listener_cert(&repo, settings::adapter_cert_set);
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

    /// The view site holds no session, so it is served by its first label
    /// under any suffix, whatever the workshop's own address is under.
    #[tokio::test]
    async fn the_view_site_is_served_under_another_suffix() {
        let d = testing::TestDir::new("workshop-annex-view-suffix");
        let repo = clone_pinning(d.path(), PINNED);
        let views = d.path().join("views");
        copy_in(&views);
        let app = booted(d.path(), &repo, &views);
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "https://industry.example.org".to_owned(),
        })));
        let r = app.ask_door(ask_view("/plugin/room/dist/main.js")).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(body(r).await, SCRIPT);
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
        let pins = Pins::of(repo.clone()).with_between(move || {
            clone_pinning(&at, PINNED);
        });
        let serve = |pins: &Pins| {
            let tag = pins.now(ANNEX);
            answer(
                tag.as_deref().map(|t| (views.as_path(), t)),
                ANNEX,
                &Ask::get("/plugin/room/dist/main.js"),
                NAMED,
                None,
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
            auth::set_cookie("https://acme-web-host.tehas", "x"),
        ] {
            assert!(!c.to_ascii_lowercase().contains("domain"), "{c}");
        }
    }

    /// The headers of a file served for good (#2582).
    const KEPT: &str = "public, max-age=31536000, immutable";

    /// A file that is not a page, under the version of the set beside the
    /// copy, is kept by the browser for good, with every header a served
    /// file has, no `ETag` and no cookie (#2582).
    #[tokio::test]
    async fn a_file_under_the_sets_version_is_kept_for_good() {
        let d = testing::TestDir::new("workshop-annex-view-kept");
        let copy = copy_in(d.path());
        let v = version_of(&copy);
        assert_eq!(v.len(), 16);
        let r = get(Some(&copy), &format!("/_v/{v}/plugin/room/dist/main.js"));
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(header(&r, header::CACHE_CONTROL), Some(KEPT));
        assert_eq!(
            header(&r, header::CONTENT_TYPE),
            Some("text/javascript; charset=utf-8")
        );
        assert_eq!(header(&r, header::X_CONTENT_TYPE_OPTIONS), Some("nosniff"));
        assert_eq!(header(&r, header::ACCESS_CONTROL_ALLOW_ORIGIN), Some("*"));
        assert!(header(&r, header::CONTENT_SECURITY_POLICY).is_some());
        assert!(r.headers().get(header::ETAG).is_none());
        assert!(r.headers().get(header::SET_COOKIE).is_none());
        assert!(r.headers().get(header::VARY).is_none());
        assert_eq!(body(r).await, SCRIPT);
    }

    /// A page, under the version or at its plain path, is not kept and
    /// carries no `ETag` (#2582).
    #[tokio::test]
    async fn a_page_is_not_kept_and_has_no_etag() {
        let d = testing::TestDir::new("workshop-annex-view-page");
        let copy = copy_in(d.path());
        let v = version_of(&copy);
        for path in [
            format!("/_v/{v}/plugin/room/dist/view/index.html"),
            "/plugin/room/dist/view/index.html".to_owned(),
        ] {
            let r = get(Some(&copy), &path);
            assert_eq!(r.status(), StatusCode::OK, "{path}");
            assert_eq!(
                header(&r, header::CACHE_CONTROL),
                Some("no-store"),
                "{path}"
            );
            assert!(r.headers().get(header::ETAG).is_none(), "{path}");
            assert_eq!(body(r).await, PAGE, "{path}");
        }
    }

    /// A plain path that is not a navigation, such as a script named
    /// from the root, is still served, never kept (#2582).
    #[tokio::test]
    async fn a_plain_path_that_is_not_a_navigation_is_served_not_kept() {
        let d = testing::TestDir::new("workshop-annex-view-plain");
        let copy = copy_in(d.path());
        let r = get(Some(&copy), "/plugin/room/dist/main.js");
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(header(&r, header::CACHE_CONTROL), Some("no-store"));
        assert!(r.headers().get(header::ETAG).is_none());
        assert_eq!(body(r).await, SCRIPT);
    }

    /// A version that is not the set's for the plugin is the one refusal,
    /// never the bytes of the copy installed now; so is any version once
    /// the set no longer names the pinned tag (#2582).
    #[tokio::test]
    async fn a_file_under_another_version_is_refused() {
        let d = testing::TestDir::new("workshop-annex-view-other");
        let copy = copy_in(d.path());
        let v = version_of(&copy);
        let other = if v.starts_with('0') { "1" } else { "0" };
        let others = [
            format!("{other}{}", &v[1..]),
            v.to_ascii_uppercase(),
            v[..15].to_owned(),
            format!("{v}0"),
            "0000000000000000".to_owned(),
            "v1.1.0-beta.2".to_owned(),
            "latest".to_owned(),
            "_".to_owned(),
        ];
        for o in &others {
            if *o == v {
                continue;
            }
            for file in ["dist/main.js", "dist/view/index.html", "tehas-plugin.json"] {
                let path = format!("/_v/{o}/plugin/room/{file}");
                refused(get(Some(&copy), &path), &path).await;
                refused(ask(Some(&copy), &navigate(&path, None)), &path).await;
            }
        }
        // A copy whose bytes changed, its set beside it written again: the
        // old version is refused, the new one served.
        std::fs::write(
            copy.join("plugin/room/dist/main.js"),
            b"export const room = 2;\n",
        )
        .unwrap();
        vouch(&copy);
        let new = version_of(&copy);
        assert_ne!(new, v);
        let old = format!("/_v/{v}/plugin/room/dist/main.js");
        refused(get(Some(&copy), &old), "the version before the apply").await;
        let r = get(Some(&copy), &format!("/_v/{new}/plugin/room/dist/main.js"));
        assert_eq!(r.status(), StatusCode::OK);
        // A set that no longer names the pinned tag serves no version.
        set_tag(&copy, "v1.2.0");
        refused(
            get(Some(&copy), &format!("/_v/{new}/plugin/room/dist/main.js")),
            "the pin moved",
        )
        .await;
    }

    /// A navigation to a plain path is a 303 to the same path under the
    /// set's version, with its query, not kept and with no `<base>`
    /// written anywhere; a navigation under the version is served; a
    /// navigation to what the site does not serve is the one refusal
    /// (#2582).
    #[tokio::test]
    async fn a_navigation_to_a_plain_path_moves_to_the_versioned_path() {
        let d = testing::TestDir::new("workshop-annex-view-navigate");
        let copy = copy_in(d.path());
        let v = version_of(&copy);
        for (path, query, to) in [
            (
                "/plugin/room/dist/view/index.html",
                None,
                format!("/_v/{v}/plugin/room/dist/view/index.html"),
            ),
            (
                "/plugin/room/dist/view/index.html",
                Some("at=wall&x=%20y"),
                format!("/_v/{v}/plugin/room/dist/view/index.html?at=wall&x=%20y"),
            ),
            (
                "/plugin/room/dist/main.js",
                Some(""),
                format!("/_v/{v}/plugin/room/dist/main.js?"),
            ),
        ] {
            let r = ask(Some(&copy), &navigate(path, query));
            assert_eq!(r.status(), StatusCode::SEE_OTHER, "{path}");
            assert_eq!(header(&r, header::LOCATION), Some(to.as_str()), "{path}");
            assert_eq!(
                header(&r, header::CACHE_CONTROL),
                Some("no-store"),
                "{path}"
            );
            assert!(r.headers().get(header::ETAG).is_none(), "{path}");
            assert!(r.headers().get(header::SET_COOKIE).is_none(), "{path}");
            assert!(body(r).await.is_empty(), "{path}");
        }
        let at = format!("/_v/{v}/plugin/room/dist/view/index.html");
        let r = ask(Some(&copy), &navigate(&at, Some("at=wall")));
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(header(&r, header::CACHE_CONTROL), Some("no-store"));
        let page = body(r).await;
        assert_eq!(page, PAGE);
        assert!(!String::from_utf8_lossy(&page).contains("<base"));
        for path in [
            "/plugin/room/stray.js",
            "/plugin/room/dist/missing.html",
            "/plugin/other/dist/view/index.html",
            "/plugin/room/../room/dist/view/index.html",
        ] {
            refused(ask(Some(&copy), &navigate(path, Some("a=b"))), path).await;
        }
    }

    /// No part of a path under a version climbs out of it, plain or
    /// encoded, and no next part starting with `_` is served (#2582).
    #[tokio::test]
    async fn a_path_that_climbs_out_of_a_version_is_refused() {
        let d = testing::TestDir::new("workshop-annex-view-climb");
        let copy = copy_in(d.path());
        let v = version_of(&copy);
        let paths = [
            format!("/_v/{v}/plugin/room/../../../plugin/room/dist/main.js"),
            format!("/_v/{v}/../plugin/room/dist/main.js"),
            format!("/_v/{v}/./plugin/room/dist/main.js"),
            format!("/_v/{v}//plugin/room/dist/main.js"),
            format!("/_v/{v}/plugin/room/./dist/main.js"),
            format!("/_v/{v}/plugin/room/dist/../dist/main.js"),
            format!("/_v/{v}/%2e%2e/plugin/room/dist/main.js"),
            format!("/_v/{v}/plugin/room/%2E%2E/room/dist/main.js"),
            format!("/_v/{v}%2Fplugin/room/dist/main.js"),
            format!("/_v/{v}/plugin%2froom/dist/main.js"),
            format!("/_v/{v}/plugin/room/dist%2fmain.js"),
            format!("/_v/{v}\\plugin/room/dist/main.js"),
            format!("/_v/{v}/plugin/room/dist\\main.js"),
            format!("/_v/%{v}/plugin/room/dist/main.js"),
            format!("/_v/{v}/_v/{v}/plugin/room/dist/main.js"),
            format!("/_v/{v}/_kit/kit.js"),
            format!("/_v/{v}/_plugin/room/dist/main.js"),
            format!("/_v/{v}/plugin/room"),
            format!("/_v/{v}/plugin/room/"),
            format!("/_v/{v}/plugin/"),
            format!("/_v/{v}/"),
            format!("/_v/{v}"),
            "/_v/".to_owned(),
            "/_v".to_owned(),
            format!("/_v/{v}/vouched.json"),
            format!("/_v/{v}/plugin/room/tehas-package.sha256"),
            format!("/_v/{v}/plugin/room/stray.js"),
            format!("/plugin/room/_v/{v}/dist/main.js"),
            format!("/_V/{v}/plugin/room/dist/main.js"),
        ];
        for path in &paths {
            refused(get(Some(&copy), path), path).await;
            refused(ask(Some(&copy), &navigate(path, None)), path).await;
        }
    }

    /// A `.wasm` the index names is served as `application/wasm`, checked
    /// as every file is, so a tampered one is refused (#2582).
    #[tokio::test]
    async fn a_wasm_file_the_index_names_is_served_and_a_tampered_one_is_not() {
        let d = testing::TestDir::new("workshop-annex-view-wasm");
        let copy = copy_in(d.path());
        let v = version_of(&copy);
        let path = format!("/_v/{v}/plugin/room/dist/view/wasm/main.wasm");
        let r = get(Some(&copy), &path);
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(header(&r, header::CONTENT_TYPE), Some("application/wasm"));
        assert_eq!(header(&r, header::CACHE_CONTROL), Some(KEPT));
        assert_eq!(body(r).await, WASM);
        let at = copy.join("plugin/room/dist/view/wasm/main.wasm");
        let mut bytes = WASM.to_vec();
        bytes[7] ^= 1;
        std::fs::write(&at, bytes).unwrap();
        refused(get(Some(&copy), &path), "tampered wasm").await;
        refused(
            get(Some(&copy), "/plugin/room/dist/view/wasm/main.wasm"),
            "tampered wasm, plain path",
        )
        .await;
    }

    /// A page may compile WebAssembly only when its plugin's vouched
    /// manifest declares view modules (`view_wasm`, plugin standard's
    /// views section); a manifest that declares none, an empty one, one
    /// that is not an object, or a manifest the index does not vouch for
    /// gives no such right (#2582).
    #[tokio::test]
    async fn only_a_manifest_that_declares_view_modules_lets_a_page_compile_wasm() {
        let d = testing::TestDir::new("workshop-annex-view-modules");
        let copy = copy_in(d.path());
        let csp = |copy: &Path| {
            let v = version_of(copy);
            let r = get(
                Some(copy),
                &format!("/_v/{v}/plugin/room/dist/view/index.html"),
            );
            assert_eq!(r.status(), StatusCode::OK);
            header(&r, header::CONTENT_SECURITY_POLICY)
                .unwrap()
                .to_owned()
        };
        assert!(!csp(&copy).contains("wasm-unsafe-eval"), "no modules");
        let manifest = copy.join("plugin/room/tehas-plugin.json");
        let declares =
            br#"{"label": "Room", "view_wasm": {"main": {"path": "dist/view/wasm/main.wasm"}}}"#;
        for (bytes, allowed) in [
            (&declares[..], true),
            (br#"{"label": "Room", "view_wasm": {}}"#, false),
            (br#"{"label": "Room", "view_wasm": []}"#, false),
            (br#"{"label": "Room", "view_wasm": null}"#, false),
            (
                br#"{"label": "Room", "wasm": {"e": {"path": "dist/wasm/e.wasm"}}}"#,
                false,
            ),
            (b"not json", false),
        ] {
            std::fs::write(&manifest, bytes).unwrap();
            vouch(&copy);
            let p = csp(&copy);
            let why = String::from_utf8_lossy(bytes).into_owned();
            assert_eq!(p.contains("'wasm-unsafe-eval'"), allowed, "{why}: {p}");
            if allowed {
                assert!(
                    p.starts_with(
                        "default-src 'self' http://obeya-view.tehas 'wasm-unsafe-eval'; \
                         connect-src 'none'; "
                    ),
                    "{p}"
                );
            }
        }
        // A manifest that declares modules but is not the vouched one.
        std::fs::write(&manifest, declares).unwrap();
        vouch(&copy);
        assert!(csp(&copy).contains("'wasm-unsafe-eval'"));
        std::fs::write(
            &manifest,
            br#"{"label": "Room", "view_wasm": {"m": {"path": "dist/view/wasm/x.wasm"}}}"#,
        )
        .unwrap();
        let v = version_of(&copy);
        refused(
            get(
                Some(&copy),
                &format!("/_v/{v}/plugin/room/tehas-plugin.json"),
            ),
            "a changed manifest",
        )
        .await;
        let r = get(
            Some(&copy),
            &format!("/_v/{v}/plugin/room/dist/view/index.html"),
        );
        assert_eq!(r.status(), StatusCode::OK);
        assert!(
            !header(&r, header::CONTENT_SECURITY_POLICY)
                .unwrap()
                .contains("wasm-unsafe-eval"),
            "an unvouched manifest gives no right"
        );
    }

    /// `reference` resolved against the URL path `base` as a browser
    /// resolves a relative URL (RFC 3986, 5.2.2 to 5.2.4), for a
    /// reference that is a path alone.
    fn resolve(base: &str, reference: &str) -> String {
        let merged = match reference.strip_prefix('/') {
            Some(_) => reference.to_owned(),
            None => format!("{}/{reference}", &base[..base.rfind('/').unwrap()]),
        };
        let mut out: Vec<&str> = Vec::new();
        let parts: Vec<&str> = merged.split('/').skip(1).collect();
        for (i, p) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            match *p {
                "." => {
                    if last {
                        out.push("");
                    }
                }
                ".." => {
                    out.pop();
                    if last {
                        out.push("");
                    }
                }
                p => out.push(p),
            }
        }
        format!("/{}", out.join("/"))
    }

    /// The view's page names its script and the script its imports by
    /// relative URLs, and each resolves under the version the page was
    /// served at, where it is served and kept (#2582).
    #[tokio::test]
    async fn a_relative_import_in_the_view_resolves_under_the_version() {
        let d = testing::TestDir::new("workshop-annex-view-relative");
        let copy = copy_in(d.path());
        let v = version_of(&copy);
        let page = format!("/_v/{v}/plugin/room/dist/view/index.html");
        assert_eq!(resolve("/a/b/c.html", "../d.js"), "/a/d.js");
        assert_eq!(resolve("/a/b/c.html", "./e/f.js"), "/a/b/e/f.js");
        let app = resolve(&page, "./app.js");
        assert_eq!(app, format!("/_v/{v}/plugin/room/dist/view/app.js"));
        let main = resolve(&app, "../main.js");
        let util = resolve(&app, "./lib/util.js");
        let wasm = resolve(&app, "./wasm/main.wasm");
        for (at, bytes) in [(&app, APP), (&main, SCRIPT), (&util, UTIL), (&wasm, WASM)] {
            assert!(at.starts_with(&format!("/_v/{v}/plugin/room/")), "{at}");
            let r = get(Some(&copy), at);
            assert_eq!(r.status(), StatusCode::OK, "{at}");
            assert_eq!(header(&r, header::CACHE_CONTROL), Some(KEPT), "{at}");
            assert_eq!(body(r).await, bytes, "{at}");
        }
        // The page and the script hold those relative names as written.
        assert!(String::from_utf8_lossy(PAGE).contains("src=\"./app.js\""));
        assert!(String::from_utf8_lossy(APP).contains("\"../main.js\""));
    }

    /// Through the whole door: the versioned path and the redirect go by
    /// the browser's `Sec-Fetch-Mode` alone, and no answer depends on a
    /// cookie (#2582).
    #[tokio::test]
    async fn the_door_serves_versions_and_moves_navigations_whatever_the_cookie() {
        let d = testing::TestDir::new("workshop-annex-view-door-version");
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        app.annex_views_in(d.path().join("views"));
        let copy = copy_in(&d.path().join("views"));
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        let v = version_of(&copy);
        let host = format!("{ANNEX}{}.tehas", settings::view::annex::VIEW_LABEL);
        let plain = "/plugin/room/dist/view/index.html?at=wall";
        let kept = format!("/_v/{v}/plugin/room/dist/main.js");
        for cookie in [None, Some("industry-session=x")] {
            let ask = |path: &str, mode: Option<&str>| {
                let mut b = Request::builder()
                    .uri(path)
                    .header(header::HOST, host.as_str());
                if let Some(m) = mode {
                    b = b.header("sec-fetch-mode", m);
                }
                if let Some(c) = cookie {
                    b = b.header(header::COOKIE, c);
                }
                b.body(axum::body::Body::empty()).unwrap()
            };
            let r = Arc::clone(&app)
                .ask_door(ask(plain, Some("navigate")))
                .await;
            assert_eq!(r.status(), StatusCode::SEE_OTHER, "{cookie:?}");
            assert_eq!(
                header(&r, header::LOCATION),
                Some(format!("/_v/{v}{plain}").as_str())
            );
            assert!(r.headers().get(header::SET_COOKIE).is_none());
            for mode in [None, Some("cors"), Some("no-cors"), Some("same-origin")] {
                let r = Arc::clone(&app).ask_door(ask(plain, mode)).await;
                assert_eq!(r.status(), StatusCode::OK, "{mode:?}");
                assert_eq!(header(&r, header::CACHE_CONTROL), Some("no-store"));
            }
            let r = Arc::clone(&app).ask_door(ask(&kept, Some("cors"))).await;
            assert_eq!(r.status(), StatusCode::OK);
            assert_eq!(header(&r, header::CACHE_CONTROL), Some(KEPT));
            assert!(r.headers().get(header::SET_COOKIE).is_none());
            assert!(r.headers().get(header::VARY).is_none());
            assert_eq!(body(r).await, SCRIPT);
        }
    }

    /// A workshop served on loopback, whose view site has [`BIN`] of `size`
    /// bytes.
    async fn workshop(d: &Path, size: usize) -> std::net::SocketAddr {
        served_app(d, size).await.1
    }

    /// [`workshop`], and its app.
    async fn served_app(d: &Path, size: usize) -> (Arc<App>, std::net::SocketAddr) {
        let store = Arc::new(Store::open(&d.join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        app.view_lists_dir(d.to_path_buf());
        app.annex_views_in(d.join("views"));
        let copy = copy_in(&d.join("views"));
        std::fs::write(copy.join(&BIN[1..]), vec![b'x'; size]).unwrap();
        vouch(&copy);
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        })));
        app.sign_in_via("client".to_owned());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(Arc::clone(&app).serve(listener));
        (app, at)
    }

    const BIN: &str = "/plugin/room/dist/view/wasm/main.wasm";

    /// A caller that asked `at` for `path` of `host`, and the start of what
    /// it read: the answer is under way.
    async fn asked(
        at: std::net::SocketAddr,
        host: &str,
        path: &str,
    ) -> (tokio::net::TcpStream, Vec<u8>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(at).await.unwrap();
        let head = format!("GET {path} HTTP/1.1\r\nhost: {host}\r\n\r\n");
        s.write_all(head.as_bytes()).await.unwrap();
        let mut start = vec![0; 12];
        s.read_exact(&mut start).await.unwrap();
        (s, start)
    }

    /// All of an answer, read 16 KiB at a time with a pause after each.
    async fn slowly((mut s, mut got): (tokio::net::TcpStream, Vec<u8>)) -> String {
        use tokio::io::AsyncReadExt;
        let mut buf = vec![0; 16 << 10];
        loop {
            let n = s.read(&mut buf).await.unwrap();
            if n == 0 {
                return String::from_utf8(got).unwrap();
            }
            got.extend(&buf[..n]);
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    }

    /// With as many large files under way as there may be, the next is a
    /// 503, and the pages, the sign-in and the health go on. Each that ends
    /// makes room.
    #[tokio::test]
    async fn view_files_under_way_leave_the_rest_of_the_workshop_its_places() {
        testing::needs_files(2048);
        let d = testing::TestDir::new("workshop-annex-view-under-way");
        let at = workshop(d.path(), 8 << 20).await;
        let host = format!("{ANNEX}{}.tehas", settings::view::annex::VIEW_LABEL);
        let mut held = Vec::new();
        for n in 0..UNDER_WAY {
            let (s, start) = asked(at, &host, BIN).await;
            assert_eq!(start, b"HTTP/1.1 200", "{n}");
            held.push(s);
        }
        let past = slowly(asked(at, &host, BIN).await).await;
        assert!(past.starts_with("HTTP/1.1 503 "), "{past}");
        assert!(past.contains("\r\nretry-after: 5\r\n"), "{past}");
        assert!(!past.contains("access-control-allow-origin"), "{past}");
        for (path, status) in [("/", "200"), ("/auth/signin", "303"), ("/health", "200")] {
            let got = slowly(asked(at, "industry.tehas", path).await).await;
            assert!(
                got.starts_with(&format!("HTTP/1.1 {status} ")),
                "{path}: {got}"
            );
        }
        held.pop();
        for _ in 0..500 {
            if asked(at, &host, BIN).await.1 == b"HTTP/1.1 200" {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the place of a caller that went is not free");
    }

    /// The web server that takes the fewest connections, 16. While all the streams
    /// of the people and of nobody are open, and as many view files under way as
    /// it gives, a page and the sign-in answer.
    #[tokio::test]
    async fn a_page_and_a_sign_in_answer_while_all_shares_are_taken() {
        const ME: &str =
            "web::annex_view::tests::a_page_and_a_sign_in_answer_while_all_shares_are_taken";
        if !testing::again_with_files(256 + 3 * net::CONNECTIONS_LEAST, ME) {
            return;
        }
        let d = testing::TestDir::new("workshop-annex-view-all-shares");
        let (app, at) = served_app(d.path(), 8 << 20).await;
        // It runs once it answers.
        slowly(asked(at, "industry.tehas", "/health").await).await;
        let mut held = Vec::new();
        for n in 0..8 {
            let one = auth::Person::signed_in(
                format!("person-{n}"),
                n.to_string(),
                "made-up".into(),
                i64::MAX,
            );
            held.push(app.stream_place(Some(&one)).unwrap());
        }
        held.extend((0..2).map(|_| app.stream_place(None).unwrap()));
        assert!(app.stream_place(None).is_err());
        // Each of those streams has a connection, which waits here for its request.
        let mut open = Vec::new();
        for _ in 0..held.len() {
            open.push(tokio::net::TcpStream::connect(at).await.unwrap());
        }
        let host = format!("{ANNEX}{}.tehas", settings::view::annex::VIEW_LABEL);
        let mut files = Vec::new();
        for _ in 0..UNDER_WAY {
            let (s, start) = asked(at, &host, BIN).await;
            if start != b"HTTP/1.1 200" {
                break;
            }
            files.push(s);
        }
        for (path, status) in [("/", "200"), ("/auth/signin", "303")] {
            let got = slowly(asked(at, "industry.tehas", path).await).await;
            let start = format!("HTTP/1.1 {status} ");
            assert!(
                got.starts_with(&start),
                "{} files, {path}: {got}",
                files.len()
            );
        }
        assert_eq!(files.len(), 2);
    }

    /// Two people open a view of 46 files at the same time, the largest size
    /// of a view's file today for each, and read slowly.
    #[tokio::test]
    async fn ordinary_views_read_slowly_hold_no_place() {
        let d = testing::TestDir::new("workshop-annex-view-page-loads");
        let at = workshop(d.path(), 124 << 10).await;
        let host = format!("{ANNEX}{}.tehas", settings::view::annex::VIEW_LABEL);
        let mut all = Vec::new();
        for _ in 0..2 * 46 {
            all.push(asked(at, &host, BIN).await);
        }
        for one in all {
            let got = slowly(one).await;
            assert!(got.starts_with("HTTP/1.1 200 "), "{}", &got[..200]);
            assert!(got.len() > 124 << 10, "{}", got.len());
        }
    }

    /// The files of a view that nobody reads hold no place of the web server:
    /// more callers than it has places, and the health answers.
    #[tokio::test]
    async fn view_files_nobody_reads_hold_no_place() {
        let d = testing::TestDir::new("workshop-annex-view-unread");
        let at = workshop(d.path(), 124 << 10).await;
        let host = format!("{ANNEX}{}.tehas", settings::view::annex::VIEW_LABEL);
        let mut unread = Vec::new();
        for n in 0..net::WORKSHOP_MOST + 16 {
            let (s, start) = asked(at, &host, BIN).await;
            assert_eq!(start, b"HTTP/1.1 200", "{n}");
            unread.push(s);
            if n % 20 == 0 || n >= net::WORKSHOP_MOST {
                let health = asked(at, "industry.tehas", "/health").await.1;
                assert_eq!(health, b"HTTP/1.1 200", "{n}");
            }
        }
    }
}
