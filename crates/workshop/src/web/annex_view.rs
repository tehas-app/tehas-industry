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

/// The folder that holds the annexes' view copies, one folder per annex
/// named for it, each with its set beside it: what service-containers'
/// `workshop::ANNEX_VIEWS` names in the container. Root's, and not under
/// the workshop's state.
pub(crate) const FOLDER: &str = "/var/lib/industry-annex-views";

/// The name of an annex's set beside its copy, after the annex's name:
/// the digests every serve checks against, as the apply wrote them
/// (service-containers' `workshop::ANNEX_VIEW_SET`).
const SET_BESIDE: &str = ".set.json";

/// The most bytes the site reads of one file of a copy, its set or an
/// index (#2557). Every serve reads and hashes the file it answers with,
/// so this bounds the cost of one; a larger file is refused, with its
/// reason in the workshop's log, and never read whole.
const LARGEST: u64 = 16 * 1024 * 1024;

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

/// The set beside `annex`'s copy in `views`, when it names `pinned`.
fn set_of(views: &Path, annex: &str, pinned: &str) -> Option<Set> {
    let beside = format!("{annex}{SET_BESIDE}");
    let set: Set = serde_json::from_slice(&read_plain(views, &[&beside])?).ok()?;
    (set.annex == annex && set.tag == pinned).then_some(set)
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
    package_sha256: String,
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

#[cfg(test)]
mod tests {
    use super::*;

    const ANNEX: &str = settings::view::annex::NAME;

    /// The tag the settings pin the annex at in these tests.
    const PINNED: &str = "v1.1.0-beta.2";

    /// A settings clone in `dir`, the example settings with the workshop
    /// on Obeya for `acme-web` and Obeya's release pinned at `tag`.
    fn clone_pinning(dir: &Path, tag: &str) -> PathBuf {
        use testing::copy_tree;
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

    /// The pin moves just after the clone's industry file was read, then
    /// moves back: the tags kept are the ones the bytes read pin, never
    /// those of a later read (#2528).
    #[test]
    fn a_pin_that_moves_between_the_read_and_the_parse_and_back_is_not_kept() {
        let d = testing::TestDir::new("workshop-annex-view-pin-race");
        let repo = clone_pinning(d.path(), "v1.2.0");
        let at = d.path().to_path_buf();
        let pins = Pins::of(repo).with_between(move || {
            clone_pinning(&at, PINNED);
        });
        let now = |pins: &Pins| pins.now(ANNEX);
        assert_eq!(now(&pins).as_deref(), Some("v1.2.0"), "the bytes read");
        let pins = Pins {
            between: None,
            ..pins
        };
        clone_pinning(d.path(), "v1.2.0");
        assert_eq!(now(&pins).as_deref(), Some("v1.2.0"), "moved back");
        clone_pinning(d.path(), PINNED);
        assert_eq!(now(&pins).as_deref(), Some(PINNED), "pinned again");
    }

    /// A framed view is of the copy that is served now when the set beside that copy
    /// has a plugin of its version: the set of this annex at the pinned tag, a plain
    /// file of a plain folder, and no larger than any file that is read here.
    #[test]
    fn only_the_vouched_set_says_which_versions_are_served() {
        let dir = testing::TestDir::new("workshop-annex-view-set");
        let views = dir.path().join("views");
        std::fs::create_dir(&views).unwrap();
        let file = views.join(format!("{ANNEX}{SET_BESIDE}"));
        let digest = "0123456789abcdef".repeat(4);
        let set = |annex: &str, tag: &str, digest: &str| {
            let plugins = [serde_json::json!({"name": "room", "package_sha256": digest})];
            serde_json::json!({"annex": annex, "tag": tag, "plugins": plugins}).to_string()
        };
        let served = |views: &Path| serves_version(views, PINNED, ANNEX, &digest[..16]);
        assert!(!served(&views), "no set");
        let good = set(ANNEX, PINNED, &digest);
        std::fs::write(&file, &good).unwrap();
        assert!(served(&views));
        assert!(!serves_version(&views, PINNED, ANNEX, &digest[1..17]));
        let blank = " ".repeat(usize::try_from(LARGEST).unwrap());
        for (why, bad) in [
            ("another annex", set("other", PINNED, &digest)),
            ("another tag", set(ANNEX, "v1.2.0", &digest)),
            ("no digest", set(ANNEX, PINNED, &digest[..63])),
            ("no set", "[".to_owned()),
            ("too large", format!("{good}{blank}")),
        ] {
            std::fs::write(&file, bad).unwrap();
            assert!(!served(&views), "{why}");
        }
        let elsewhere = dir.path().join("elsewhere");
        std::fs::write(&elsewhere, &good).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
        assert!(!served(&views), "a link to a set");
        std::fs::remove_file(&file).unwrap();
        std::fs::write(&file, &good).unwrap();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&views, &link).unwrap();
        assert!(!served(&link), "a link to the folder");
        assert!(served(&views));
    }
}
