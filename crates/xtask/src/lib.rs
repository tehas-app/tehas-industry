//! The one route for the factory's files into this repository: `cargo xtask
//! tehas pull <tag>` takes them from that tehas release and writes them to
//! `vendor/tehas/` with a manifest naming the tag. Nothing else copies a
//! factory file here, and no crate or source is shared with the factory.
//!
//! Until the trio (tehas-obeya 1.0, tehas-industry 2.0, tehas 2.0) is
//! tagged, nothing is tagged from tehas's [`TEHAS_BRANCH`], so `cargo xtask
//! tehas pull --commit <sha>` takes the same files from the source of a
//! commit on that branch, with a manifest that names the branch, the commit
//! and `unsigned`. A plain `tehas check` refuses that form, and `tehas check
//! --base <branch>` ([`check_mode`]) takes it only on a pull request into
//! industry's [`INDUSTRY_BRANCH`]; at the trio the pin moves to tehas's
//! signed v2.0.0 tag. Every pull also writes [`PIN`], the one line that
//! names where the files are from, which industry includes as it is.
//!
//! The release tarball is checked against the release key already trusted
//! (the vendored one, or `--key` for the first pull or a new key). `api/`,
//! the ports crate ([`PORTS`]), the adapter's api crate ([`ADAPTER_API`],
//! whose caller's half industry builds with the component feature off), the
//! reader of a plugin's manifest ([`PLUGIN_MANIFEST`]) and tehas's update
//! module are not in the tarball, so they come from the
//! source of the tag's commit, fetched from GitHub by that commit's hash.
//!
//! The front-end kit (`host/fun/kit/`) comes with the release from the tag
//! that first ships it. Until then `cargo xtask tehas kit <checkout>` takes
//! it from the committed files of a local tehas checkout, checked against
//! the kit's own manifest, and the manifest here names that commit on a
//! `kit` line, so the folder says it is not all from the tag. `cargo xtask
//! tehas check` refuses a folder with that line ([`kit_pin_refused`]): a
//! commit no tag ships cannot be checked against anything outside this
//! repository, so it does not merge.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

mod config_check;
pub mod quick;
pub mod surface;

pub use config_check::{Checked, config_check};
use minisign_verify::{PublicKey, Signature};
use provision::layout::{TEHAS_FRONT_MEMBER, tehas_tarball};
use sha2::{Digest, Sha256};

// Where the factory's releases and source are: the settings' default, so
// the name is written once.
use settings::RELEASE_REPO_DEFAULT as REPO;

/// The vendored folder, from the repository's root.
pub const VENDOR: &str = "vendor/tehas";

/// The file in the vendored folder that names the tag and every file's hash.
pub const MANIFEST: &str = "MANIFEST";

/// The file in the vendored folder that names, in one line with no newline,
/// the tehas the files are from as messages say it: `v1.2.0`, or `commit
/// <sha>`. The pull writes it from the manifest and the check holds it to
/// the manifest, so a reader of the folder needs no parse of its own.
pub const PIN: &str = "PIN";

/// The release key, as the release carries it.
pub const KEY: &str = "host/release/minisign.pub";

/// The build output of the vendored adapter's recipe: its own copy of the
/// world, written to `host-wit/` beside the crate each time the crate
/// builds. The manifest names none of them, yet they are the release's
/// own bytes, not a hand edit: the manifest check passes with these five
/// names standing there and fails any other file under that folder. The
/// law [`the_build_outputs_are_the_files_the_vendored_recipe_names`] holds
/// the list to the recipe, so a sixth name is told by a test, not a pin.
pub const ADAPTER_BUILD_OUTPUTS: [&str; 5] = [
    "console/adapter-api/host-wit/adapter.wit",
    "console/adapter-api/host-wit/blobs.wit",
    "console/adapter-api/host-wit/credential.wit",
    "console/adapter-api/host-wit/http.wit",
    "console/adapter-api/host-wit/log.wit",
];

/// The one tehas branch a commit pull takes from: the named branch of this
/// line, tehas-app/tehas-factory's v22 line, on which nothing is tagged
/// until the trio.
pub const TEHAS_BRANCH: &str = "v22_riphub";

/// The one industry branch whose vendored folder may be a commit pull: this
/// repository's branch of the same name.
pub const INDUSTRY_BRANCH: &str = "v22_riphub";

/// The tehas branch whose head `cargo xtask tehas trial main` takes, for the
/// scheduled job that runs industry's tests against the factory ahead of
/// the pin (tehas-app/tehas-industry#3459). Its manifest names this branch,
/// which [`Manifest::parse`] refuses, so a trial never passes a check and
/// is never committed.
pub const TRIAL_BRANCH: &str = "main";

/// The files taken from the release tarball by exact path. The fonts are
/// taken by pattern, see [`from_release`]. `pages.css` is the factory
/// dashboard's base, top bar, panel and foot, which the workshop's pages
/// wear under their own rules. `tehas-logotype.svg` is the wordmark their
/// top bars draw beside the logo. `host/docs/api.md` is the factory API's
/// own words, which factory-api's tests hold its bounds to.
/// `host/markers.tsv` is how each of tehas's markers is written, which the
/// GitHub adapter's words are built from.
/// `host/release/install` is the installer the create runs on every run,
/// and `bootstrap.sh` the one it prepares the host with: the laws of the
/// create's rerun at its tag read the factory's own scripts at the pinned
/// tag, so both are vendored beside the key the installer checks with
/// (tehas-app/tehas-industry#2701). The laws of the create's argv and of
/// its rerun read the installer, and the law of the bootstrap's root part
/// reads `bootstrap.sh`; the law of the resumed upgrade's same-tag update
/// reads the update module [`from_source`] takes, tehas's
/// `console/ops/src/update/`, whose `release.rs` the pull's own
/// `check_source` holds it to.
/// `host/sandbox/tehas-git-credential` is git's credential helper, which the
/// workshop's container gets to fetch the settings with
/// (tehas-app/tehas-industry#2923).
pub const RELEASE_FILES: [&str; 13] = [
    "host/labels.tsv",
    "host/markers.tsv",
    "host/versions.env",
    "host/docs/api.md",
    KEY,
    "host/fun/theme-beesknees26.css",
    "host/fun/pages.css",
    "host/fun/favicon.svg",
    "host/fun/tehas-logotype.svg",
    "host/fun/IBMPlex-OFL.txt",
    "host/release/install",
    "host/sandbox/tehas-git-credential",
    "bootstrap.sh",
];

/// The front-end kit's folder, in a tehas checkout, its release tarball and
/// the vendored folder.
pub const KIT: &str = "host/fun/kit/";

/// The repository's root.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The refusal of a tag that is no release tag as tehas names them,
/// `queue::milestone::release_tag`'s `vX.Y.Z` or `vX.Y.Z-(alpha|beta|rc).N`,
/// before it goes into a URL. A prerelease is signed and checked the same
/// way as a release.
pub fn not_a_release_tag(tag: &str) -> String {
    format!("{tag:?} is not a release tag like v0.25.6 or v1.0.0-beta.7")
}

/// A repository by its `owner/name`, as git fetches it and its releases
/// live under it.
pub fn repo_url(repo: &str) -> String {
    format!("https://github.com/{repo}")
}

/// A file of the tehas release `tag`.
fn release_url(tag: &str, file: &str) -> String {
    format!("{}/releases/download/{tag}/{file}", repo_url(REPO))
}

/// The source of a tehas commit, as a gzipped tarball.
fn source_url(commit: &Commit) -> String {
    format!("https://codeload.github.com/{REPO}/tar.gz/{commit}")
}

/// A commit named by all 40 lower-case hex digits: a short sha could come
/// to name another commit, and a branch name moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit(String);

impl Commit {
    pub fn parse(text: &str) -> Result<Commit, String> {
        if text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            Ok(Commit(text.to_owned()))
        } else {
            Err(format!(
                "{text:?} is not a commit: name one by its 40 lower-case hex digits \
                 (a short sha or a branch name is refused)"
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for Commit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A path inside the release tarball, below its top folder, is one to take.
pub fn from_release(path: &str) -> bool {
    RELEASE_FILES.contains(&path)
        || (path.starts_with(KIT) && path.len() > KIT.len())
        || path
            .strip_prefix("host/fun/IBMPlex")
            .is_some_and(|rest| rest.ends_with(".woff2") && !rest.contains('/'))
}

/// Where tehas's ports crate is, in tehas's source and in [`VENDOR`].
/// Industry builds it as a path crate, so it comes whole: its manifest,
/// `src/` with the laws and fakes, and `tests/`
/// (docs/specs/2026-11-23-taking-tehas-ports.md).
pub const PORTS: &str = "console/ports/";

/// Where tehas's adapter api crate is, in tehas's source and in [`VENDOR`],
/// beside [`PORTS`] so its relative dependence on the ports crate reads.
/// Industry builds the caller's half as a path crate, with
/// `default-features = false`: the `component` feature holds the bindings,
/// the crossing, the import check, the shim and the request gate with their
/// wasmtime and URL reader, so those stay out of industry's build and lock.
/// The pull takes the folder whole, as it takes the ports crate: the laws
/// of the runtime half are the factory's to run.
pub const ADAPTER_API: &str = "console/adapter-api/";

/// Where tehas's reader of a plugin's manifest is, in tehas's source and in
/// [`VENDOR`], beside [`PORTS`] and below `api/`, where its relative paths
/// find the ports crate and `api/plugins-hosts`. It is taken so that industry
/// can build it as a path crate and read what a plugin asks for by the
/// factory's own rules, in its own words (tehas-app/tehas-factory#5829).
pub const PLUGIN_MANIFEST: &str = "console/plugin-manifest/";

/// Where tehas's update module is, in tehas's source and in [`VENDOR`]:
/// the code `tehas update` runs, whose unpack keeps a version that is
/// already on the host, whose switch moves `current` and appends the
/// history, and whose prune keeps the last three switches. A resumed
/// upgrade runs `tehas update --to` the tag the machine already runs, so
/// the law of that rerun reads this module at the pinned tag
/// (tehas-app/tehas-industry#2701). The pull's own knowledge: the const
/// is private, read by [`from_source`] and by [`check_source`] and named
/// in this module's own tests; a law that reads a vendored file names
/// that path itself.
const UPDATE: &str = "console/ops/src/update/";

/// tehas's licence and notice, at the root of its source. The vendored
/// folder carries them while it holds tehas's files.
pub const LEGAL: [&str; 2] = ["LICENSE", "NOTICE"];

/// A path inside the source archive, below its top folder, is one to take.
pub fn from_source(path: &str) -> bool {
    LEGAL.contains(&path)
        || ["api/", PORTS, ADAPTER_API, PLUGIN_MANIFEST, UPDATE]
            .iter()
            .any(|dir| path.starts_with(dir) && path.len() > dir.len() && !path.ends_with('/'))
}

/// The source's files have tehas's ports crate, the adapter's api crate and
/// the reader of a plugin's manifest, each with its manifest and its lib, the
/// update module's `release.rs` that the same-tag law reads, and tehas's
/// [`LEGAL`] files: a later tag that moves one of them fails the pull by these
/// words, not a law far away.
fn check_source(files: &BTreeMap<String, Vec<u8>>, what: &str) -> Result<(), String> {
    for dir in [PORTS, ADAPTER_API, PLUGIN_MANIFEST] {
        for want in ["Cargo.toml", "src/lib.rs"] {
            if !files.contains_key(&format!("{dir}{want}")) {
                return Err(format!("{what} has no {dir}{want}"));
            }
        }
    }
    if !files.contains_key(&format!("{UPDATE}release.rs")) {
        return Err(format!("{what} has no {UPDATE}release.rs"));
    }
    for want in LEGAL {
        if !files.contains_key(want) {
            return Err(format!("{what} has no {want}"));
        }
    }
    Ok(())
}

/// Lowercase hex SHA-256.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for b in Sha256::digest(data) {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// The tarball of `tag` is the one tehas signed with `key`: its hash is the
/// one its `.sha256` names, the signature holds, and the trusted comment
/// names that file of that tag, so a signed file of another release is
/// refused.
pub fn verify_release(
    key: &str,
    data: &[u8],
    signature: &str,
    sha256_line: &str,
    tag: &str,
) -> Result<(), String> {
    let file = tehas_tarball(tag);
    let named = sha256_line.split_whitespace().next().unwrap_or("");
    if named != sha256_hex(data) {
        return Err(format!(
            "{file}: its hash is not the one {file}.sha256 names"
        ));
    }
    verify_signed(key, data, signature, tag, &file)
}

/// `data` is the release `file` of `tag`, signed with `key`: the signature
/// holds and its trusted comment is `tehas <tag> <file>`.
fn verify_signed(
    key: &str,
    data: &[u8],
    signature: &str,
    tag: &str,
    file: &str,
) -> Result<(), String> {
    let key = PublicKey::decode(key).map_err(|e| format!("the release key: {e}"))?;
    let sig = Signature::decode(signature).map_err(|e| format!("{file}'s signature: {e}"))?;
    key.verify(data, &sig, false)
        .map_err(|e| format!("{file}: the signature does not hold: {e}"))?;
    let want = format!("tehas {tag} {file}");
    if sig.trusted_comment() != want {
        return Err(format!(
            "{file}: signed as {:?}, not as {want:?}",
            sig.trusted_comment()
        ));
    }
    Ok(())
}

/// The pin of the tehas front industry puts on a host, from the repository's
/// root. It is apart from the vendored folder: the front may come from a
/// release whose other files industry does not take yet.
pub const FRONT_PIN: &str = "vendor/tehas-front.pin";

/// The pin's text: the tag, and the hash and path of the member the front
/// stands in inside the release's signed tarball, which the host reads out
/// of that tarball and checks against (tehas-app/tehas-industry#3101).
pub fn front_pin(tag: &str, data: &[u8]) -> String {
    format!(
        "# The tehas front industry installs as /usr/local/bin/tehas on a host\n\
         # that has no tehas, written by `cargo xtask tehas front <tag>`, which\n\
         # took it out of the member {} of the signed release tarball named by\n\
         # the tag line, after that tarball's signature was checked with the\n\
         # vendored release key. The file line names that member. Never edit\n\
         # this file by hand: run the step with the new tag.\n\
         tag {tag}\n\
         file {} {TEHAS_FRONT_MEMBER}\n",
        TEHAS_FRONT_MEMBER,
        sha256_hex(data),
    )
}

/// Take the front of `tag`, trusting `key` alone: the release's tarball
/// must be signed with it and match its published hash, as the adapter's
/// pull checks, and the front comes out of that tarball as the member
/// [`TEHAS_FRONT_MEMBER`] by the same untar the adapter's pin step uses
/// (tehas-app/tehas-industry#3101). The pin holds the member's hash, so
/// the host checks the bytes it reads out of the signed package against
/// the line the step wrote from those same bytes.
pub fn pull_front(tag: &str, key: &str) -> Result<String, String> {
    queue::milestone::release_tag(tag).ok_or_else(|| not_a_release_tag(tag))?;
    let file = tehas_tarball(tag);
    let base = release_url(tag, &file);
    let data = fetch(&base)?;
    let sig = String::from_utf8(fetch(&format!("{base}.minisig"))?)
        .map_err(|e| format!("{file}.minisig: {e}"))?;
    let sum = String::from_utf8(fetch(&format!("{base}.sha256"))?)
        .map_err(|e| format!("{file}.sha256: {e}"))?;
    front_pin_from(key, &data, &sig, &sum, tag)
}

/// The pin of the front of `tag` from the bytes of its release: the tarball
/// is verified against `key`, its published hash and its signature first,
/// so a refused signature stops the front before a byte of it is read out
/// of the tarball as [`TEHAS_FRONT_MEMBER`].
pub fn front_pin_from(
    key: &str,
    data: &[u8],
    signature: &str,
    sha256_line: &str,
    tag: &str,
) -> Result<String, String> {
    verify_release(key, data, signature, sha256_line, tag)?;
    let file = tehas_tarball(tag);
    let mut members = untar(data, |p| p == TEHAS_FRONT_MEMBER)?;
    let front = members
        .remove(TEHAS_FRONT_MEMBER)
        .ok_or_else(|| format!("{file} has no {TEHAS_FRONT_MEMBER}"))?;
    Ok(front_pin(tag, &front))
}

/// The pin of the adapter host industry runs on a machine, from the
/// repository's root. It is apart from the vendored folder like
/// [`FRONT_PIN`]: the adapter is the factory's own released program, and
/// industry pins its bytes rather than building it.
pub const ADAPTER_PIN: &str = "vendor/tehas-adapter.pin";

/// The adapter's members in tehas's release tarball, as `pack` writes them
/// below its top folder: the program, its component, and the two tables the
/// component is served from. The one place they are named here; the pin
/// names each with its hash, and the packing step of the host unit compares
/// every member against it.
pub const ADAPTER_MEMBERS: [&str; 4] = [
    "libexec/tehas-adapter",
    "libexec/adapter/adapter.wasm",
    "libexec/adapter/dist/routes.json",
    "libexec/adapter/dist/operations.json",
];

/// The adapter's world in [`VENDOR`]: the WIT files and the shape record
/// whose bytes the pin's shapes line holds to. The vendored caller's half
/// and the pinned program speak one world, so they move together.
pub const WORLD: &str = "api/adapter/";

/// `path` is one of the world's files: a `.wit` or a `shapes-*.txt` directly
/// below [`WORLD`], none deeper.
pub fn is_world_file(path: &str) -> bool {
    let Some(name) = path.strip_prefix(WORLD) else {
        return false;
    };
    !name.contains('/')
        && (name.ends_with(".wit") || (name.starts_with("shapes-") && name.ends_with(".txt")))
}

/// The shapes of the world the vendored folder holds: the SHA-256 of the
/// bytes of every [`is_world_file`] file, concatenated in path order. The
/// caller's vendored code and the pinned program speak the same frames and
/// shapes, so the check refuses a pin whose shapes line is not this hash:
/// a chain pass moves the vendored folder and the pin together.
pub fn shapes_hash(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut digest = Sha256::new();
    for (path, data) in files {
        if is_world_file(path) {
            digest.update(data);
        }
    }
    let mut out = String::with_capacity(64);
    for b in digest.finalize() {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// The pin of the released adapter: the tehas release it is from, that
/// tarball's hash, the hash of each [`ADAPTER_MEMBERS`] member of it, and
/// the [`shapes_hash`] of the vendored world at the time of the pin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterPin {
    pub tag: String,
    pub release: String,
    pub files: BTreeMap<String, String>,
    pub shapes: String,
}

/// `hash` is a SHA-256 as these pins write one: 64 lower-case hex digits.
fn is_hash(hash: &str, what: &str) -> Result<(), String> {
    if hash.len() == 64 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(format!(
            "{ADAPTER_PIN}: {what}: not 64 lower-case hex digits"
        ))
    }
}

impl AdapterPin {
    /// The pin of the adapter of `tag`: the tarball's bytes and its members,
    /// taken after the signature check, and the vendored folder's files for
    /// the shapes line.
    pub fn of(
        tag: &str,
        tarball: &[u8],
        members: &BTreeMap<String, Vec<u8>>,
        vendored: &BTreeMap<String, Vec<u8>>,
    ) -> Result<AdapterPin, String> {
        let mut files = BTreeMap::new();
        for want in ADAPTER_MEMBERS {
            let data = members
                .get(want)
                .ok_or_else(|| format!("{} has no {want}", tehas_tarball(tag)))?;
            files.insert(want.to_owned(), sha256_hex(data));
        }
        Ok(AdapterPin {
            tag: tag.to_owned(),
            release: sha256_hex(tarball),
            files,
            shapes: shapes_hash(vendored),
        })
    }

    pub fn render(&self) -> String {
        let mut out = String::from(
            "# The adapter host industry runs on a machine, taken from the tehas\n\
             # release its tag line names, after that release's signature was\n\
             # checked with the vendored release key. Written by\n\
             # `cargo xtask tehas adapter <tag>`. The file lines are the members of\n\
             # that release's signed tarball; the shapes line is the hash of the\n\
             # vendored world files beside this folder, so the vendored caller's\n\
             # half and the pinned program are always moved together. Never edit\n\
             # this file by hand: run the step with the new tag.\n",
        );
        let _ = writeln!(out, "tag {}", self.tag);
        let _ = writeln!(out, "release {} {}", self.release, tehas_tarball(&self.tag));
        for path in ADAPTER_MEMBERS {
            let _ = writeln!(out, "file {} {}", self.files[path], path);
        }
        let _ = writeln!(out, "shapes {}", self.shapes);
        out
    }

    /// The pin's text, read back: a `tag`, a `release` line naming that
    /// tag's tarball, a `file` line for every [`ADAPTER_MEMBERS`] member and
    /// for nothing else, and a `shapes` line, each hash a SHA-256 as
    /// [`is_hash`] holds it. A pin that does not read is refused, not
    /// repaired.
    pub fn parse(text: &str) -> Result<AdapterPin, String> {
        let (mut tag, mut release, mut shapes) = (None, None, None);
        let mut files = BTreeMap::new();
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let words: Vec<&str> = line.split(' ').collect();
            match words.as_slice() {
                ["tag", t] => tag = Some((*t).to_owned()),
                ["release", h, name] => {
                    is_hash(h, "the release hash")?;
                    release = Some(((*h).to_owned(), (*name).to_owned()));
                }
                ["file", h, p] => {
                    is_hash(h, &format!("the hash of {p}"))?;
                    files.insert((*p).to_owned(), (*h).to_owned());
                }
                ["shapes", h] => {
                    is_hash(h, "the shapes hash")?;
                    shapes = Some((*h).to_owned());
                }
                _ => return Err(format!("{ADAPTER_PIN}: a line it cannot read: {line:?}")),
            }
        }
        let tag = tag.ok_or_else(|| format!("{ADAPTER_PIN} names no tag"))?;
        queue::milestone::release_tag(&tag)
            .ok_or_else(|| format!("{ADAPTER_PIN}: {}", not_a_release_tag(&tag)))?;
        let (release, name) = release.ok_or_else(|| format!("{ADAPTER_PIN} names no release"))?;
        if name != tehas_tarball(&tag) {
            return Err(format!(
                "{ADAPTER_PIN}: the release is {name:?}, not {:?}",
                tehas_tarball(&tag)
            ));
        }
        for want in ADAPTER_MEMBERS {
            if !files.contains_key(want) {
                return Err(format!("{ADAPTER_PIN} has no file line for {want}"));
            }
        }
        if files.len() != ADAPTER_MEMBERS.len() {
            let extra = files
                .keys()
                .find(|p| !ADAPTER_MEMBERS.contains(&p.as_str()))
                .cloned()
                .unwrap_or_default();
            return Err(format!("{ADAPTER_PIN}: a file it should not name: {extra}"));
        }
        let shapes = shapes.ok_or_else(|| format!("{ADAPTER_PIN} names no shapes"))?;
        Ok(AdapterPin {
            tag,
            release,
            files,
            shapes,
        })
    }
}

/// Take the adapter of `tag`, trusting `key` alone: the release's tarball
/// must be signed with it and must carry it, as the front's pull checks, so
/// its signed bytes are where every hash of the pin comes from. `vendored`
/// are the vendored folder's files; the world among them gives the shapes
/// line.
pub fn pull_adapter(
    tag: &str,
    key: &str,
    vendored: &BTreeMap<String, Vec<u8>>,
) -> Result<AdapterPin, String> {
    queue::milestone::release_tag(tag).ok_or_else(|| not_a_release_tag(tag))?;
    let file = tehas_tarball(tag);
    let base = release_url(tag, &file);
    let data = fetch(&base)?;
    let sig = String::from_utf8(fetch(&format!("{base}.minisig"))?)
        .map_err(|e| format!("{file}.minisig: {e}"))?;
    let sum = String::from_utf8(fetch(&format!("{base}.sha256"))?)
        .map_err(|e| format!("{file}.sha256: {e}"))?;
    verify_release(key, &data, &sig, &sum, tag)?;
    let members = untar(&data, |p| ADAPTER_MEMBERS.contains(&p))?;
    AdapterPin::of(tag, &data, &members, vendored)
}

/// Why the check refuses the adapter pin against the vendored folder: the
/// pin does not read, or its shapes line is not the [`shapes_hash`] of the
/// folder's world files. None when they agree. The pin lives beside the
/// folder, not in it, so the folder's manifest holds it to nothing: this is
/// the law that keeps the two to one world.
pub fn adapter_pin_refused(pin: &Path, vendor_dir: &Path) -> Option<String> {
    let text = match std::fs::read_to_string(pin) {
        Ok(text) => text,
        Err(e) => return Some(format!("{ADAPTER_PIN}: {e}")),
    };
    let have = match AdapterPin::parse(&text) {
        Ok(pin) => pin,
        Err(e) => return Some(e),
    };
    let files = match read_folder(vendor_dir) {
        Ok(files) => files,
        Err(e) => return Some(format!("{vendor_dir:?}: {e}")),
    };
    let want = shapes_hash(&files);
    if have.shapes != want {
        return Some(format!(
            "{ADAPTER_PIN}: its shapes line is {:?}, not the hash of the vendored world files, {want}",
            have.shapes
        ));
    }
    None
}

/// The file of crates/redact that holds what the code host's tokens look
/// like, from the repository's root. A pull writes it beside the vendored
/// folder, so the two move in one commit.
pub const REDACT_SHAPES: &str = "crates/redact/src/shapes.rs";

/// The vetted list, as the vendored folder names it.
pub const VETTED_LIST: &str = "api/plugins-default";

/// The bounds of the vetted list's own schema: how many shapes one entry may
/// have, how long a prefix is, and how many characters must follow it.
const SHAPES_MAX: usize = 16;
const PREFIX_LEN: std::ops::RangeInclusive<usize> = 3..=16;
const LEAST: std::ops::RangeInclusive<usize> = 10..=64;

/// The part of the vetted list that says what a token looks like.
#[derive(serde::Deserialize)]
struct ShapeList {
    entries: Vec<ShapeListed>,
}

#[derive(serde::Deserialize)]
struct ShapeListed {
    plugin: String,
    entry: ShapeEntry,
}

#[derive(serde::Deserialize)]
struct ShapeEntry {
    policy: String,
    /// Absent or null where an entry has none.
    #[serde(default)]
    token_shapes: Option<Vec<TokenShape>>,
}

impl ShapeEntry {
    /// Whether the policy, `<who>:<kind>@<version>`, is an adapter's. A
    /// plugin's entry may say nothing of tokens.
    fn is_adapter(&self) -> bool {
        self.policy.split([':', '@']).nth(1) == Some("adapter")
    }
}

#[derive(serde::Deserialize)]
struct TokenShape {
    prefix: String,
    least: usize,
}

/// The text of [`REDACT_SHAPES`] from the vendored folder's `files`: the
/// shapes of every entry of the vetted list, in its order. A list whose
/// shapes would blind the mask, or make it hide prose, is refused by the
/// plugin's name: an adapter's entry with none, more than [`SHAPES_MAX`] in
/// one, a prefix of another length, with other characters or of letters
/// alone, a least length outside [`LEAST`], and one prefix twice.
pub fn redact_shapes(files: &BTreeMap<String, Vec<u8>>) -> Result<String, String> {
    let list = files
        .get(VETTED_LIST)
        .ok_or_else(|| format!("the vendored files have no {VETTED_LIST}"))?;
    let list: ShapeList =
        serde_json::from_slice(list).map_err(|e| format!("{VETTED_LIST}: {e}"))?;
    let mut rows: Vec<(String, usize)> = Vec::new();
    for ShapeListed { plugin, entry } in list.entries {
        let adapter = entry.is_adapter();
        let shapes = entry.token_shapes.unwrap_or_default();
        let refused = |why: String| Err(format!("{VETTED_LIST}: {plugin}: token_shapes: {why}"));
        if shapes.is_empty() && adapter {
            return refused(
                "an adapter says what its tokens look like, and this one does not".into(),
            );
        }
        if shapes.len() > SHAPES_MAX {
            return refused(format!("{} rows, over {SHAPES_MAX}", shapes.len()));
        }
        for TokenShape { prefix, least } in shapes {
            let word = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
            if !PREFIX_LEN.contains(&prefix.len()) || !prefix.bytes().all(word) {
                return refused(format!(
                    "{prefix:?} is not {} to {} letters, digits, _ and -",
                    PREFIX_LEN.start(),
                    PREFIX_LEN.end()
                ));
            }
            if prefix.bytes().all(|b| b.is_ascii_alphabetic()) {
                return refused(format!(
                    "{prefix:?} is letters alone, as a word of prose is"
                ));
            }
            if !LEAST.contains(&least) {
                return refused(format!(
                    "{prefix:?} asks for {least} characters after it, not {} to {}",
                    LEAST.start(),
                    LEAST.end()
                ));
            }
            if rows.iter().any(|(p, _)| *p == prefix) {
                return refused(format!("{prefix:?} stands in the list twice"));
            }
            rows.push((prefix, least));
        }
    }
    if rows.is_empty() {
        return Err(format!(
            "{VETTED_LIST}: no entry says what a token looks like"
        ));
    }
    let mut out = format!(
        "//! What the tokens of the code host start with, and the least that follows.\n\
         //!\n\
         //! Written by `cargo xtask tehas pull` from the vetted list in the vendored\n\
         //! folder, `{VETTED_LIST}`. Never edit this file by hand: the check of\n\
         //! the vendored folder compares the two. The list also says which characters\n\
         //! follow a prefix. That is left out on purpose: it is narrower than a word\n\
         //! as `find` reads one (letters, digits, `_` and `-`), so a token that goes\n\
         //! on with another character would be missed, or its end would stay readable.\n\
         \n\
         /// Each prefix, with how many characters must follow it.\n\
         #[rustfmt::skip]\n\
         pub(crate) const HOST: [(&str, usize); {}] = [\n",
        rows.len()
    );
    for (prefix, least) in &rows {
        let _ = writeln!(out, "    (\"{prefix}\", {least}),");
    }
    out.push_str("];\n");
    Ok(out)
}

/// Write a pull below `root`: the vendored folder, and [`REDACT_SHAPES`] as
/// its vetted list gives it. The shapes are made first, so a list that is
/// refused leaves both as they were.
pub fn write_pull(
    root: &Path,
    manifest: &Manifest,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let shapes = redact_shapes(files)?;
    write(&root.join(VENDOR), manifest, files)?;
    let to = root.join(REDACT_SHAPES);
    std::fs::write(&to, shapes).map_err(|e| format!("{}: {e}", to.display()))
}

/// Why the check refuses [`REDACT_SHAPES`] below `root`: the vetted list in
/// the vendored folder there gives no shapes, or the file is not what a pull
/// writes from it. None when they agree.
pub fn redact_shapes_refused(root: &Path) -> Option<String> {
    let list = root.join(VENDOR).join(VETTED_LIST);
    let list = match std::fs::read(&list) {
        Ok(list) => list,
        Err(e) => return Some(format!("{}: {e}", list.display())),
    };
    let want = match redact_shapes(&BTreeMap::from([(VETTED_LIST.to_owned(), list)])) {
        Ok(want) => want,
        Err(e) => return Some(e),
    };
    match std::fs::read_to_string(root.join(REDACT_SHAPES)) {
        Ok(have) if have == want => None,
        Ok(_) => Some(format!(
            "{REDACT_SHAPES} is not what {VENDOR}/{VETTED_LIST} gives: `cargo xtask tehas pull` writes it"
        )),
        Err(e) => Some(format!("{REDACT_SHAPES}: {e}")),
    }
}

/// The commit a tag points at, from `git ls-remote` output: the peeled line
/// of an annotated tag when there is one.
pub fn tag_commit(ls_remote: &str, tag: &str) -> Result<Commit, String> {
    let mut plain = None;
    for line in ls_remote.lines() {
        let Some((sha, name)) = line.split_once('\t') else {
            continue;
        };
        let Ok(sha) = Commit::parse(sha) else {
            continue;
        };
        if name == format!("refs/tags/{tag}^{{}}") {
            return Ok(sha);
        }
        if name == format!("refs/tags/{tag}") {
            plain = Some(sha);
        }
    }
    plain.ok_or_else(|| format!("{REPO} has no tag {tag}"))
}

/// The regular files of a gzipped tarball that `keep` takes, by their path
/// below the archive's top folder.
pub fn untar(gz: &[u8], keep: impl Fn(&str) -> bool) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(gz));
    let mut out = BTreeMap::new();
    for entry in archive.entries().map_err(|e| format!("the archive: {e}"))? {
        let mut entry = entry.map_err(|e| format!("the archive: {e}"))?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = entry.path().map_err(|e| format!("the archive: {e}"))?;
        let path = path.to_string_lossy().into_owned();
        let Some((_, rest)) = path.split_once('/') else {
            continue;
        };
        if rest.split('/').any(|p| p == ".." || p.is_empty()) || !keep(rest) {
            continue;
        }
        let rest = rest.to_owned();
        let mut data = Vec::new();
        entry
            .read_to_end(&mut data)
            .map_err(|e| format!("{rest}: {e}"))?;
        out.insert(rest, data);
    }
    Ok(out)
}

/// Where a pull's files are from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pin {
    /// A signed tehas release: its tag, its tarball's hash, and the tehas
    /// commit of the kit when `tehas kit` took it from a checkout.
    Tag {
        tag: String,
        release: String,
        kit: Option<Commit>,
    },
    /// A commit on tehas's `branch`, which no signature covers. Its kit is
    /// the commit's.
    Commit { branch: String },
}

/// What a pull took: where from, the commit, and every file's hash by its
/// path in the vendored folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub pin: Pin,
    pub commit: Commit,
    pub files: BTreeMap<String, String>,
}

impl Manifest {
    /// The manifest of a pull's files.
    pub fn of(pin: Pin, commit: &Commit, files: &BTreeMap<String, Vec<u8>>) -> Manifest {
        Manifest {
            pin,
            commit: commit.clone(),
            files: files
                .iter()
                .map(|(p, d)| (p.clone(), sha256_hex(d)))
                .collect(),
        }
    }

    /// The tehas the files are from, as messages name it and [`PIN`] holds
    /// it: the tag, or the commit.
    pub fn name(&self) -> String {
        match &self.pin {
            Pin::Tag { tag, .. } => tag.clone(),
            Pin::Commit { .. } => format!("commit {}", self.commit),
        }
    }

    pub fn render(&self) -> String {
        let mut out = String::new();
        match &self.pin {
            Pin::Tag { tag, release, kit } => {
                out.push_str(
                    "# The factory's files at one tehas release, written by\n\
                     # `cargo xtask tehas pull <tag>`. Never edit this folder by hand:\n\
                     # run the step with the new tag. `cargo xtask tehas check` pulls\n\
                     # the tag again and compares.\n",
                );
                let _ = writeln!(out, "tag {tag}");
                let _ = writeln!(out, "commit {}", self.commit);
                let _ = writeln!(out, "release {} {release}", tehas_tarball(tag));
                if let Some(kit) = kit {
                    let _ = writeln!(out, "kit {kit}");
                }
            }
            Pin::Commit { branch } => {
                let _ = write!(
                    out,
                    "# NOT A RELEASE, and unsigned. The factory's files at one commit\n\
                     # on tehas's {branch}, written by\n\
                     # `cargo xtask tehas pull --commit <sha>`, for industry's\n\
                     # {INDUSTRY_BRANCH} only. At the trio it moves to tehas's\n\
                     # signed v2.0.0 tag. Never edit this folder by hand.\n\
                     # `cargo xtask tehas check --branch --again` pulls the commit\n\
                     # again and compares.\n"
                );
                let _ = writeln!(out, "branch {branch}");
                let _ = writeln!(out, "commit {}", self.commit);
                out.push_str("unsigned\n");
            }
        }
        for (path, hash) in &self.files {
            let _ = writeln!(out, "file {hash} {path}");
        }
        out
    }

    /// A manifest of one form or the other: `tag` and `release`, or
    /// `branch` and `unsigned`, never a mix, each with its `commit`.
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let (mut tag, mut commit, mut release, mut kit) = (None, None, None, None);
        let (mut branch, mut unsigned) = (None, false);
        let mut files = BTreeMap::new();
        for line in text.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let words: Vec<&str> = line.split(' ').collect();
            match words.as_slice() {
                ["tag", t] => tag = Some((*t).to_owned()),
                ["commit", c] => commit = Some((*c).to_owned()),
                ["release", _, h] => release = Some((*h).to_owned()),
                ["branch", b] => branch = Some((*b).to_owned()),
                ["unsigned"] => unsigned = true,
                ["kit", c] => kit = Some(Commit::parse(c)?),
                ["file", h, p] => {
                    files.insert((*p).to_owned(), (*h).to_owned());
                }
                _ => return Err(format!("{MANIFEST}: a line it cannot read: {line:?}")),
            }
        }
        let commit = commit.ok_or(format!("{MANIFEST} names no commit"))?;
        let commit = Commit::parse(&commit).map_err(|e| format!("{MANIFEST}: {e}"))?;
        let pin = if branch.is_none() && !unsigned {
            let tag: String = tag.ok_or(format!("{MANIFEST} names no tag"))?;
            queue::milestone::release_tag(&tag).ok_or_else(|| not_a_release_tag(&tag))?;
            let release = release.ok_or(format!("{MANIFEST} names no release"))?;
            Pin::Tag { tag, release, kit }
        } else if tag.is_none() && release.is_none() {
            let branch = branch.ok_or(format!("{MANIFEST}: unsigned, but names no branch"))?;
            if !unsigned {
                return Err(format!("{MANIFEST}: a branch, but not marked unsigned"));
            }
            if branch != TEHAS_BRANCH {
                return Err(format!(
                    "{MANIFEST}: branch {branch}: a commit pull takes from {TEHAS_BRANCH} only"
                ));
            }
            if kit.is_some() {
                return Err(format!(
                    "{MANIFEST}: a kit line in a commit pull, which takes the kit with the commit"
                ));
            }
            Pin::Commit { branch }
        } else {
            return Err(format!(
                "{MANIFEST}: a tag or release with a branch or unsigned: one form or the other"
            ));
        };
        Ok(Manifest { pin, commit, files })
    }
}

/// The kit's files hold to the kit's own `MANIFEST`: its first line is
/// `kit <n>`, then `file <sha256> <bytes> <path>` for every other file, and
/// no file is left out. `files` are by their path inside the kit. Gives `n`.
pub fn check_kit(files: &BTreeMap<String, Vec<u8>>) -> Result<u32, String> {
    let text = files
        .get(MANIFEST)
        .ok_or_else(|| format!("the kit has no {MANIFEST}"))?;
    let text = std::str::from_utf8(text).map_err(|e| format!("the kit's {MANIFEST}: {e}"))?;
    let mut lines = text.lines();
    let number = lines
        .next()
        .and_then(|l| l.strip_prefix("kit "))
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("the kit's {MANIFEST} does not start with kit <n>"))?;
    let mut listed = std::collections::BTreeSet::new();
    for line in lines.filter(|l| !l.is_empty()) {
        let words: Vec<&str> = line.split(' ').collect();
        let ["file", hash, size, path] = words.as_slice() else {
            return Err(format!(
                "the kit's {MANIFEST}: a line it cannot read: {line:?}"
            ));
        };
        let data = files
            .get(*path)
            .ok_or_else(|| format!("kit {path}: in its {MANIFEST}, not in the kit"))?;
        if sha256_hex(data) != *hash || data.len().to_string() != *size {
            return Err(format!("kit {path}: not the file its {MANIFEST} names"));
        }
        listed.insert(*path);
    }
    for path in files.keys() {
        if path != MANIFEST && !listed.contains(path.as_str()) {
            return Err(format!("kit {path}: not in its {MANIFEST}"));
        }
    }
    Ok(number)
}

/// The vendored folder's files and manifest with the kit replaced by
/// `kit`, files by their path in the vendored folder, from tehas `commit`.
/// A folder from a commit pull is refused: pull a commit with the kit.
pub fn with_kit(
    manifest: &Manifest,
    files: &BTreeMap<String, Vec<u8>>,
    kit: &BTreeMap<String, Vec<u8>>,
    commit: &Commit,
) -> Result<(Manifest, BTreeMap<String, Vec<u8>>), String> {
    let Pin::Tag { tag, release, .. } = &manifest.pin else {
        return Err(format!(
            "{VENDOR} is from tehas {}: pull a commit that has the kit \
             (cargo xtask tehas pull --commit <sha>)",
            manifest.name()
        ));
    };
    let mut out: BTreeMap<String, Vec<u8>> = without_kit(files);
    out.extend(kit.iter().map(|(p, d)| (p.clone(), d.clone())));
    let pin = Pin::Tag {
        tag: tag.clone(),
        release: release.clone(),
        kit: Some(commit.clone()),
    };
    Ok((Manifest::of(pin, &manifest.commit, &out), out))
}

/// Why the check refuses `manifest`: its kit is from a tehas commit, not
/// from its tag, and the check can compare that kit with nothing but the
/// folder's own manifests. None when the whole folder is the tag's.
pub fn kit_pin_refused(manifest: &Manifest) -> Option<String> {
    let Pin::Tag { tag, kit, .. } = &manifest.pin else {
        return None;
    };
    let kit = kit.as_ref()?;
    Some(format!(
        "the kit is from tehas commit {kit}, which tag {tag} does not ship: \
         pull a tag that ships it (cargo xtask tehas pull <tag>) before this merges"
    ))
}

/// Why the check refuses `manifest`: a plain check (`branch` false) takes
/// only a signed tag, and `check --branch` only a commit pull. None when
/// the mode fits.
pub fn pin_refused(manifest: &Manifest, branch: bool) -> Option<String> {
    match (&manifest.pin, branch) {
        (Pin::Tag { .. }, false) | (Pin::Commit { .. }, true) => None,
        (Pin::Commit { branch }, false) => Some(format!(
            "{VENDOR} is an unsigned pull of tehas's {branch} at {}, not a signed release: \
             only industry's {INDUSTRY_BRANCH} takes it, with check --branch; \
             elsewhere run cargo xtask tehas pull <tag> with tehas's signed tag",
            manifest.commit
        )),
        (Pin::Tag { tag, .. }, true) => Some(format!(
            "{VENDOR} is tehas {tag}, not a branch pull: run cargo xtask tehas check"
        )),
    }
}

/// Which check a run of the vendored job asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The signed tag the manifest names, pulled again.
    Plain,
    /// The commit pull, pulled again, with the branch still reaching it.
    Branch,
}

/// The check for `manifest` on a run whose pull request goes into
/// industry's `base_ref` (empty on a push). A commit pull is unsigned, so
/// only a pull request into [`INDUSTRY_BRANCH`] takes it; anywhere else,
/// main among them, it is refused, so the trio does not merge into main
/// until the folder is pulled from tehas's signed v2.0.0.
pub fn check_mode(manifest: &Manifest, base_ref: &str) -> Result<Mode, String> {
    match &manifest.pin {
        Pin::Tag { .. } => Ok(Mode::Plain),
        Pin::Commit { .. } if base_ref == INDUSTRY_BRANCH => Ok(Mode::Branch),
        Pin::Commit { .. } => {
            let on = if base_ref.is_empty() {
                "a push".to_owned()
            } else {
                format!("a pull request into {base_ref}")
            };
            Err(format!(
                "{}. This run is {on}.",
                pin_refused(manifest, false).unwrap_or_default()
            ))
        }
    }
}

/// `files` without the kit's, which a manifest with a `kit` line has from
/// a commit and not from its tag.
pub fn without_kit<T: Clone>(files: &BTreeMap<String, T>) -> BTreeMap<String, T> {
    files
        .iter()
        .filter(|(p, _)| !p.starts_with(KIT))
        .map(|(p, d)| (p.clone(), d.clone()))
        .collect()
}

/// The kit's committed files at commit `at` of the tehas checkout
/// `checkout` (its HEAD when `None`), by their path in the vendored folder,
/// and that commit. A commit is named by all 40 hex digits, so the pin is
/// the one asked for. Files changed but not committed are not taken. The
/// kit must hold to its own manifest.
pub fn pull_kit(
    checkout: &Path,
    at: Option<&str>,
) -> Result<(Commit, BTreeMap<String, Vec<u8>>), String> {
    let dir = checkout.to_string_lossy();
    let at = at.map(Commit::parse).transpose()?;
    let name = at.as_ref().map_or("HEAD", Commit::as_str);
    let rev = format!("{name}^{{commit}}");
    let head = git(&["-C", &dir, "rev-parse", "--verify", "--quiet", &rev])
        .map_err(|e| format!("{dir}: no commit {name}: {e}"))?;
    let found = String::from_utf8_lossy(&head).trim().to_owned();
    let commit = Commit::parse(&found)
        .ok()
        .filter(|c| at.as_ref().is_none_or(|a| a == c))
        .ok_or_else(|| format!("{dir}: {name} is not a commit: {found:?}"))?;
    let gz = git(&[
        "-C",
        &dir,
        "archive",
        "--format=tar.gz",
        "--prefix=tehas/",
        commit.as_str(),
        KIT.trim_end_matches('/'),
    ])?;
    let files = untar(&gz, |p| p.starts_with(KIT))?;
    let inside: BTreeMap<String, Vec<u8>> = files
        .iter()
        .map(|(p, d)| (p[KIT.len()..].to_owned(), d.clone()))
        .collect();
    check_kit(&inside)?;
    Ok((commit, files))
}

/// Every file of a folder but its manifest and its [`PIN`], by its path
/// inside it.
pub fn read_folder(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
            if path.is_dir() {
                walk(base, &path, out)?;
                continue;
            }
            let rel = path
                .strip_prefix(base)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .to_string_lossy()
                .replace('\\', "/");
            if rel == MANIFEST || rel == PIN {
                continue;
            }
            let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            out.insert(rel, data);
        }
        Ok(())
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}

/// What differs between the files a manifest names and the files there are:
/// one line each, empty when they agree.
pub fn differences(want: &Manifest, have: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let mut out = Vec::new();
    for (path, hash) in &want.files {
        if ADAPTER_BUILD_OUTPUTS.contains(&path.as_str()) {
            continue;
        }
        match have.get(path) {
            None => out.push(format!("{path}: missing")),
            Some(d) if &sha256_hex(d) != hash => {
                out.push(format!("{path}: differs from {}", want.name()));
            }
            Some(_) => {}
        }
    }
    for path in have.keys() {
        if ADAPTER_BUILD_OUTPUTS.contains(&path.as_str()) {
            continue;
        }
        if !want.files.contains_key(path) {
            out.push(format!("{path}: not from {}", want.name()));
        }
    }
    out
}

/// The vendored folder agrees with its manifest, and its [`PIN`] names
/// what the manifest names.
pub fn check_folder(dir: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(dir.join(MANIFEST))
        .map_err(|e| format!("{}: {e}", dir.join(MANIFEST).display()))?;
    let manifest = Manifest::parse(&text)?;
    let mut diff = differences(&manifest, &read_folder(dir)?);
    match std::fs::read_to_string(dir.join(PIN)) {
        Ok(pin) if pin == manifest.name() => {}
        Ok(pin) => diff.push(format!(
            "{PIN}: {pin:?}, not {:?} as {MANIFEST} names",
            manifest.name()
        )),
        Err(e) => diff.push(format!("{PIN}: {e}")),
    }
    if diff.is_empty() {
        Ok(manifest)
    } else {
        Err(diff.join("\n"))
    }
}

/// How long one git command may take. Most ask a local repository. The two
/// that go out ask for one tag, or fetch a branch's commits with no trees or
/// files, which takes seconds: 10 minutes leave room for a slow line.
const GIT_LIMIT: Duration = Duration::from_secs(10 * 60);

/// How long one download may take, curl's three new tries among it. The
/// largest is the factory's tarball, 67 MB in December 2026: 30 minutes are
/// enough for it at 40 KB a second.
const FETCH_LIMIT: Duration = Duration::from_secs(30 * 60);

/// The most that is read of one answer. The largest is the kit's archive,
/// under 256 KB packed; a download goes to a file and not through here.
const ANSWER_MAX: usize = 8 << 20;

/// A git command whose words git's argv owner writes, run as [`run`] runs.
fn git(args: &[&str]) -> Result<Vec<u8>, String> {
    let words = argv_owners::git_argv(args);
    run(words[0], &words[1..], GIT_LIMIT)
}

/// `program` on `args`, whatever it exits with. At `limit` it is ended, with
/// what it started, and that is no answer.
fn answer(program: &str, args: &[&str], limit: Duration) -> Result<bounded::Ran, String> {
    let mut command = Command::new(program);
    command.args(args);
    let (kill, out) = (bounded::Kill::Group, bounded::Out::Capture(ANSWER_MAX));
    bounded::run(program, &mut command, None, limit, kill, out).map_err(|f| match f.timed_out {
        true => format!(
            "{program} {}: stopped after {limit:?} with no answer",
            args.join(" ")
        ),
        false => f.why,
    })
}

fn run(program: &str, args: &[&str], limit: Duration) -> Result<Vec<u8>, String> {
    let out = answer(program, args, limit)?;
    if !out.status.success() {
        return Err(format!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let tmp = std::env::temp_dir().join(format!(
        "tehas-xtask-fetch-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fetch_file(&tmp)?;
    let tmp_name = tmp.to_string_lossy().into_owned();
    let got = run("curl", &fetch_args(url, &tmp_name), FETCH_LIMIT)
        .and_then(|_| std::fs::read(&tmp).map_err(|e| format!("{}: {e}", tmp.display())));
    let _ = std::fs::remove_file(&tmp);
    got
}

/// Makes the file a fetch writes to, new and readable and writable by
/// this user only. The name is in the shared temporary folder, so a file
/// or a link already there under it is refused, never followed or reused:
/// no other user can point the download elsewhere or read it.
fn fetch_file(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map(drop)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The TLS floor of every release download: https only, TLS 1.2 or newer.
/// [`fetch_args`] keeps it, and so does every download in the release
/// workflows and the installer (the test `floor_gaps`).
const TLS_FLOOR: [&str; 3] = ["--proto", "=https", "--tlsv1.2"];

/// The curl flags of a release download. A transient network failure
/// must not fail a check or a release, so every error is retried; `-o`
/// gives a retry a whole file to replace, so a retried body is never
/// appended to a partial one; the TLS floor is the release workflow's.
fn fetch_args<'a>(url: &'a str, tmp: &'a str) -> [&'a str; 10] {
    [
        "-fsSL",
        TLS_FLOOR[0],
        TLS_FLOOR[1],
        TLS_FLOOR[2],
        "--retry",
        "3",
        "--retry-all-errors",
        "-o",
        tmp,
        url,
    ]
}

/// The release's files taken from `what` are all there, and carry the
/// trusted `key` and not another, so a new key is never taken from a
/// download.
fn check_release_files(
    files: &BTreeMap<String, Vec<u8>>,
    what: &str,
    key: &str,
) -> Result<(), String> {
    for want in RELEASE_FILES {
        if !files.contains_key(want) {
            return Err(format!("{what} has no {want}"));
        }
    }
    if !files.keys().any(|p| p.ends_with(".woff2")) {
        return Err(format!("{what} has no fonts"));
    }
    if String::from_utf8_lossy(&files[KEY]).trim() != key.trim() {
        return Err(format!(
            "{what} carries a release key other than the trusted one: check the new key \
             out of band and pass it with --key"
        ));
    }
    Ok(())
}

/// The source's files a tag pull takes: `api/`, the ports crate, the
/// update module and the legal files of tehas at `tag`, checked by the
/// same `check_source` the commit path uses. A test hands it a fake
/// source, as `take_commit` can.
fn take_tag_source(source: &[u8], tag: &str) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let api = untar(source, from_source)?;
    if !api.keys().any(|p| p.starts_with("api/")) {
        return Err(format!("{REPO} has no api/ at {tag}"));
    }
    check_source(&api, &format!("{REPO} at {tag}"))?;
    Ok(api)
}

/// Take the factory's files at `tag`, trusting `key` alone: the release's
/// tarball must be signed with it and must carry it, so a new key is never
/// taken from the download.
pub fn pull(tag: &str, key: &str) -> Result<(Manifest, BTreeMap<String, Vec<u8>>), String> {
    queue::milestone::release_tag(tag).ok_or_else(|| not_a_release_tag(tag))?;
    let file = tehas_tarball(tag);
    let base = release_url(tag, &file);
    let data = fetch(&base)?;
    let sig = String::from_utf8(fetch(&format!("{base}.minisig"))?)
        .map_err(|e| format!("{file}.minisig: {e}"))?;
    let sum = String::from_utf8(fetch(&format!("{base}.sha256"))?)
        .map_err(|e| format!("{file}.sha256: {e}"))?;
    verify_release(key, &data, &sig, &sum, tag)?;

    let mut files = untar(&data, from_release)?;
    check_release_files(&files, &file, key)?;

    let refs = format!("refs/tags/{tag}");
    let listed = git(&["ls-remote", &repo_url(REPO), &refs, &format!("{refs}^{{}}")])?;
    let commit = tag_commit(&String::from_utf8_lossy(&listed), tag)?;
    let source = fetch(&source_url(&commit))?;
    let api = take_tag_source(&source, tag)?;
    files.extend(api);
    let pin = Pin::Tag {
        tag: tag.to_owned(),
        release: sha256_hex(&data),
        kit: None,
    };
    let manifest = Manifest::of(pin, &commit, &files);
    Ok((manifest, files))
}

/// `commit` is on `branch` of the repository at `remote`: git fetches the
/// branch's commits, with no trees or files, into the empty folder
/// `scratch`, and the commit must be the branch's head or behind it.
pub fn on_branch(
    remote: &str,
    branch: &str,
    commit: &Commit,
    scratch: &Path,
) -> Result<(), String> {
    let dir = scratch.to_string_lossy();
    git(&["init", "-q", "--bare", &dir])?;
    git(&[
        "-C",
        &dir,
        "fetch",
        "-q",
        "--filter=tree:0",
        "--no-tags",
        remote,
        &format!("refs/heads/{branch}"),
    ])
    .map_err(|e| format!("{remote}: no branch {branch}: {e}"))?;
    // A commit the branch does not reach is not fetched, so either fails it.
    let git_ok = |args: &[&str]| {
        let words = argv_owners::git_argv(&[&["-C", &*dir][..], args].concat());
        answer(words[0], &words[1..], GIT_LIMIT).map(|o| o.status.success())
    };
    let found = git_ok(&["cat-file", "-e", &format!("{commit}^{{commit}}")])?;
    if found && git_ok(&["merge-base", "--is-ancestor", commit.as_str(), "FETCH_HEAD"])? {
        Ok(())
    } else {
        Err(format!("{remote}: {branch} does not reach {commit}"))
    }
}

/// An empty folder for one step's git work, under the build's target
/// folder, removed after.
pub fn with_scratch<T>(work: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("target"));
    let dir = target.join(format!("xtask-tehas-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let done = work(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    done
}

/// The factory's files from `source`, the gzipped source of tehas at
/// `commit`, and their manifest: every file a release pull takes, by the
/// same paths, carrying the trusted `key`, and `api/`.
pub fn take_commit(
    commit: &Commit,
    source: &[u8],
    key: &str,
) -> Result<(Manifest, BTreeMap<String, Vec<u8>>), String> {
    let files = untar(source, |p| from_release(p) || from_source(p))?;
    check_release_files(&files, &format!("{REPO} at commit {commit}"), key)?;
    if !files.keys().any(|p| p.starts_with("api/")) {
        return Err(format!("{REPO} has no api/ at commit {commit}"));
    }
    check_source(&files, &format!("{REPO} at commit {commit}"))?;
    let pin = Pin::Commit {
        branch: TEHAS_BRANCH.to_owned(),
    };
    Ok((Manifest::of(pin, commit, &files), files))
}

/// The commit `refs/heads/{branch}` names in `ls_remote`, the output of
/// `git ls-remote`.
pub fn branch_head(ls_remote: &str, branch: &str) -> Result<Commit, String> {
    let want = format!("refs/heads/{branch}");
    ls_remote
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .find(|(_, name)| *name == want)
        .ok_or_else(|| format!("{REPO} has no branch {branch}"))
        .and_then(|(sha, _)| Commit::parse(sha))
}

/// The newest prerelease tag in `ls_remote`, the output of `git ls-remote
/// --tags`, that is ahead of the `pinned` tag, by tehas's tag order
/// ([`queue::milestone::release_tag`]), where a final comes after each of
/// its prereleases. A final release, or a tag of any other shape, is not
/// one. None when no prerelease is ahead of the pin; a pin that is no
/// release tag is refused.
pub fn newest_prerelease(ls_remote: &str, pinned: &str) -> Result<Option<String>, String> {
    let pin = queue::milestone::release_tag(pinned).ok_or_else(|| not_a_release_tag(pinned))?;
    Ok(ls_remote
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .filter_map(|(_, name)| name.strip_prefix("refs/tags/"))
        .filter(|t| !t.ends_with("^{}"))
        .filter_map(|t| {
            queue::milestone::release_tag(t)
                .filter(|g| g.pre.is_some() && *g > pin)
                .map(|g| (g, t))
        })
        .max()
        .map(|(_, t)| t.to_owned()))
}

/// The newest prerelease tag of tehas ahead of the `pinned` tag, as its
/// repository lists them now ([`newest_prerelease`]).
pub fn tehas_newest_prerelease(pinned: &str) -> Result<Option<String>, String> {
    let listed = git(&["ls-remote", "--tags", &repo_url(REPO)])?;
    newest_prerelease(&String::from_utf8_lossy(&listed), pinned)
}

/// A trial of tehas's [`TRIAL_BRANCH`]: the files at its head, unsigned,
/// and the newest release tag that head reaches, which the trial's
/// [`PIN`] names. Industry's laws read the PIN as the release a factory
/// runs, and a commit is no release a machine can run, so the trial
/// speaks as the release the branch last passed.
pub struct Trial {
    pub manifest: Manifest,
    pub files: BTreeMap<String, Vec<u8>>,
    pub reached: String,
}

/// Take a [`Trial`] of the head of tehas's [`TRIAL_BRANCH`] from its source,
/// for a run that is never committed: the source must still carry the
/// trusted `key`. git fetches the branch's and the tags' commits, with no
/// trees or files, to find the tag the head reaches.
pub fn pull_trial_head(key: &str) -> Result<Trial, String> {
    let refs = format!("refs/heads/{TRIAL_BRANCH}");
    let listed = git(&["ls-remote", &repo_url(REPO), &refs])?;
    let commit = branch_head(&String::from_utf8_lossy(&listed), TRIAL_BRANCH)?;
    let reached = with_scratch(|scratch| {
        let dir = scratch.to_string_lossy();
        git(&["init", "-q", "--bare", &dir])?;
        git(&[
            "-C",
            &dir,
            "fetch",
            "-q",
            "--filter=tree:0",
            &repo_url(REPO),
            &format!("{refs}:{refs}"),
            "refs/tags/v*:refs/tags/v*",
        ])?;
        let found = git(&[
            "-C",
            &dir,
            "describe",
            "--tags",
            "--abbrev=0",
            "--match",
            "v[0-9]*",
            commit.as_str(),
        ])?;
        let found = String::from_utf8_lossy(&found).trim().to_owned();
        queue::milestone::release_tag(&found)
            .map(|_| found.clone())
            .ok_or_else(|| not_a_release_tag(&found))
    })?;
    let (mut manifest, files) = take_commit(&commit, &fetch(&source_url(&commit))?, key)?;
    manifest.pin = Pin::Commit {
        branch: TRIAL_BRANCH.to_owned(),
    };
    Ok(Trial {
        manifest,
        files,
        reached,
    })
}

/// The manifest of a [`Trial`]: the commit form's, with a `tag` line naming
/// the release the head reaches, as the laws that hold the PIN to the
/// manifest read it. A tag with a branch is a mix [`Manifest::parse`]
/// refuses, so no check takes the folder.
pub fn trial_manifest(manifest: &Manifest, reached: &str) -> String {
    format!(
        "# A TRIAL of tehas's {TRIAL_BRANCH}, written by `cargo xtask tehas trial main`\n\
         # for the scheduled job factory-ahead. Never commit it. The files are\n\
         # the branch's at the commit below; the tag line is the newest\n\
         # release tag that commit reaches, which the PIN names.\n\
         {}tag {reached}\n",
        manifest.render()
    )
}

/// Write a [`Trial`] to the vendored folder below `root`, as a pull is
/// written, with its manifest and its PIN.
pub fn write_trial(root: &Path, trial: &Trial) -> Result<(), String> {
    write_pull(root, &trial.manifest, &trial.files)?;
    let dir = root.join(VENDOR);
    let to = dir.join(PIN);
    std::fs::write(&to, &trial.reached).map_err(|e| format!("{}: {e}", to.display()))?;
    let to = dir.join(MANIFEST);
    std::fs::write(&to, trial_manifest(&trial.manifest, &trial.reached))
        .map_err(|e| format!("{}: {e}", to.display()))
}

/// Take the factory's files at `commit` of tehas's [`TEHAS_BRANCH`] from its
/// source, unsigned: the branch must reach the commit, and the source must
/// carry the trusted `key`. Nothing is tagged there until the trio.
pub fn pull_commit(
    commit: &Commit,
    key: &str,
) -> Result<(Manifest, BTreeMap<String, Vec<u8>>), String> {
    with_scratch(|scratch| on_branch(&repo_url(REPO), TEHAS_BRANCH, commit, scratch))?;
    take_commit(commit, &fetch(&source_url(commit))?, key)
}

/// Replace the folder with a pull's files, its manifest and its [`PIN`].
pub fn write(
    dir: &Path,
    manifest: &Manifest,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    for (path, data) in files {
        let to = dir.join(path);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&to, data).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    let to = dir.join(PIN);
    std::fs::write(&to, manifest.name()).map_err(|e| format!("{}: {e}", to.display()))?;
    let to = dir.join(MANIFEST);
    std::fs::write(&to, manifest.render()).map_err(|e| format!("{}: {e}", to.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `timeout` leads a group of its own, so that its children are ended with
    /// it on a terminal too.
    #[test]
    fn a_program_that_hangs_is_ended_with_its_children_and_the_line_says_so() {
        let dir = testing::TestDir::new("xtask-hang");
        let pid = dir.join("pid");
        let line = "sleep 8 & echo $! >\"$1\"; wait";
        let args = ["60", "sh", "-c", line, "sh", &pid.to_string_lossy()];
        let began = std::time::Instant::now();
        let limit = Duration::from_millis(600);
        let e = run("timeout", &args, limit).expect_err("it hangs");
        assert!(began.elapsed() < Duration::from_secs(5));
        let words = args.join(" ");
        assert_eq!(
            e,
            format!("timeout {words}: stopped after 600ms with no answer")
        );
        // One that has ended and that nobody has waited for yet is gone too.
        let child = std::fs::read_to_string(&pid).unwrap();
        let runs = || {
            std::fs::read_to_string(format!("/proc/{}/stat", child.trim()))
                .is_ok_and(|stat| !stat.contains(") Z "))
        };
        let gone = std::time::Instant::now() + Duration::from_secs(2);
        while runs() && std::time::Instant::now() < gone {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!runs(), "its child still runs");
    }

    #[test]
    fn a_program_that_ends_answers_as_before() {
        let sh = |line: &str| run("sh", &["-c", line], GIT_LIMIT);
        assert_eq!(sh("echo yes").unwrap(), b"yes\n");
        let e = sh("echo no >&2; exit 3").unwrap_err();
        assert_eq!(e, "sh -c echo no >&2; exit 3: no");
        let e = run("no-such-program", &["x"], GIT_LIMIT).unwrap_err();
        assert_eq!(e, "no-such-program: No such file or directory (os error 2)");
    }

    #[test]
    fn fetch_retries_every_curl_error() {
        assert_eq!(
            fetch_args("u", "t"),
            [
                "-fsSL",
                "--proto",
                "=https",
                "--tlsv1.2",
                "--retry",
                "3",
                "--retry-all-errors",
                "-o",
                "t",
                "u",
            ]
        );
    }

    /// The curl commands in the shell `text` that download and do not keep
    /// [`TLS_FLOOR`], and how many downloads there are. A download is a curl
    /// that follows redirects (`-L`, as a fetch does), or with `every` any
    /// curl at all; comment lines are skipped and continued lines joined.
    fn floor_gaps(text: &str, every: bool) -> (usize, Vec<String>) {
        let joined = text.replace("\\\n", " ");
        let mut downloads = 0;
        let mut gaps = Vec::new();
        for line in joined.lines().filter(|l| !l.trim_start().starts_with('#')) {
            let words: Vec<&str> = line
                .split_whitespace()
                .map(|w| w.trim_start_matches(['$', '(']).trim_matches(['\'', '"']))
                .collect();
            for (at, _) in words.iter().enumerate().filter(|(_, w)| **w == "curl") {
                let args: Vec<&str> = words[at + 1..]
                    .iter()
                    .take_while(|w| !matches!(**w, "|" | "||" | "&&" | ";"))
                    .copied()
                    .collect();
                if !args.first().is_some_and(|a| a.starts_with('-')) {
                    continue;
                }
                let follows = args.iter().any(|a| {
                    *a == "--location"
                        || (a.len() > 1
                            && !a.starts_with("--")
                            && a.starts_with('-')
                            && a.contains('L'))
                });
                if !(every || follows) {
                    continue;
                }
                downloads += 1;
                let kept =
                    args.windows(2).any(|w| w == &TLS_FLOOR[..2]) && args.contains(&TLS_FLOOR[2]);
                if !kept {
                    gaps.push(line.trim().to_owned());
                }
            }
        }
        (downloads, gaps)
    }

    #[test]
    fn a_fetch_file_is_new_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("tehas-xtask-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("fetch");
        fetch_file(&file).unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(fetch_file(&file).is_err(), "a file already there is reused");
        let link = dir.join("link");
        std::os::unix::fs::symlink(dir.join("elsewhere"), &link).unwrap();
        assert!(fetch_file(&link).is_err(), "a link is followed");
        assert!(!dir.join("elsewhere").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Both sides of the TLS floor agreement: the fetch keeps it, and so
    /// does every download in the release workflows and the installer.
    #[test]
    fn every_release_download_keeps_the_tls_floor() {
        assert!(fetch_args("u", "t").windows(3).any(|w| w == TLS_FLOOR));
        for (file, every) in [
            (".github/workflows/release.yml", false),
            (".github/workflows/verify.yml", false),
            (".github/workflows/advisories.yml", false),
            ("deploy/install", true),
        ] {
            let text = std::fs::read_to_string(root().join(file)).unwrap();
            let (downloads, gaps) = floor_gaps(&text, every);
            assert!(downloads > 0, "{file} has no download to check");
            assert_eq!(gaps, Vec::<String>::new(), "{file}");
        }
    }

    #[test]
    fn a_workflow_download_without_the_tls_floor_is_found() {
        let text = std::fs::read_to_string(root().join(".github/workflows/release.yml")).unwrap();
        let (downloads, gaps) = floor_gaps(&text, false);
        assert!(gaps.is_empty());
        let bad = format!(
            "{text}\n          curl -fsSL --retry 3 -o \"$RUNNER_TEMP/x\" \\\n            https://example.com/x\n"
        );
        let (more, gaps) = floor_gaps(&bad, false);
        assert_eq!(more, downloads + 1);
        assert_eq!(gaps.len(), 1, "a download without the floor is not found");
        assert!(gaps[0].starts_with("curl -fsSL --retry 3"));
        assert!(
            gaps[0].ends_with(" https://example.com/x"),
            "the continued line is not joined"
        );
        for half in ["--proto '=https'", "--tlsv1.2"] {
            let one =
                "          curl -fsSL --proto '=https' --tlsv1.2 -o x https://example.com/x\n";
            let (_, gaps) = floor_gaps(&one.replace(half, ""), false);
            assert_eq!(gaps.len(), 1, "a download without {half} is not found");
        }
        let (n, gaps) = floor_gaps("  get() { curl -fsS --retry 3 \"$@\"; }\n", true);
        assert_eq!((n, gaps.len()), (1, 1));
        let (n, _) = floor_gaps("# curl -fsSL x\nfor tool in curl minisign; do\n", true);
        assert_eq!(n, 0);
    }

    /// The gzipped source holding `files`, as codeload gives it: one top
    /// folder.
    fn gz_source(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (path, data) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(data.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            builder
                .append_data(&mut h, format!("tehas-src/{path}"), *data)
                .unwrap();
        }
        let raw = builder.into_inner().unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut gz, &raw).unwrap();
        gz.finish().unwrap()
    }

    /// The files every complete source holds: `api/`, the ports crate, the
    /// adapter's api crate, the manifest reader, and the update module's
    /// `release.rs` that the same-tag law reads.
    fn whole_source<'a>() -> Vec<(&'a str, &'a [u8])> {
        vec![
            ("api/status.busy.json", b"{}".as_slice()),
            ("console/ports/Cargo.toml", b"[package]".as_slice()),
            ("console/ports/src/lib.rs", b"//! ports".as_slice()),
            ("console/adapter-api/Cargo.toml", b"[package]".as_slice()),
            (
                "console/adapter-api/src/lib.rs",
                b"//! the adapter's world".as_slice(),
            ),
            (
                "console/plugin-manifest/Cargo.toml",
                b"[package]".as_slice(),
            ),
            (
                "console/plugin-manifest/src/lib.rs",
                b"//! the reader".as_slice(),
            ),
            (
                "console/ops/src/update/release.rs",
                b"//! release".as_slice(),
            ),
        ]
    }

    /// The gzipped source of a tag holding the whole source and the legal
    /// files named by `legal`.
    fn tag_source(legal: &[&str]) -> Vec<u8> {
        let mut files = whole_source();
        for name in legal {
            files.push((name, b"tehas".as_slice()));
        }
        gz_source(&files)
    }

    #[test]
    fn a_tag_source_with_every_file_is_taken() {
        let api = take_tag_source(&tag_source(&["LICENSE", "NOTICE"]), "v9.9.9").unwrap();
        assert_eq!(api["LICENSE"], b"tehas");
        assert_eq!(api["NOTICE"], b"tehas");
        assert!(api.contains_key("api/status.busy.json"));
        assert!(api.contains_key(&format!("{PORTS}src/lib.rs")));
        assert!(api.contains_key("console/adapter-api/src/lib.rs"));
    }

    #[test]
    fn a_tag_source_with_no_licence_is_refused() {
        let err = take_tag_source(&tag_source(&["NOTICE"]), "v9.9.9").unwrap_err();
        assert_eq!(err, format!("{REPO} at v9.9.9 has no LICENSE"));
    }

    #[test]
    fn a_tag_source_with_no_notice_is_refused() {
        let err = take_tag_source(&tag_source(&["LICENSE"]), "v9.9.9").unwrap_err();
        assert_eq!(err, format!("{REPO} at v9.9.9 has no NOTICE"));
    }

    /// The caller's half is what industry links, so its manifest and lib
    /// must stand: a source whose adapter's api crate has no lib stops the
    /// pull by that name, not a law far away.
    #[test]
    fn a_tag_source_with_no_adapter_api_lib_is_refused() {
        let mut files = whole_source();
        files.retain(|(path, _)| *path != "console/adapter-api/src/lib.rs");
        files.push(("LICENSE", b"tehas".as_slice()));
        files.push(("NOTICE", b"tehas".as_slice()));
        let err = take_tag_source(&gz_source(&files), "v9.9.9").unwrap_err();
        assert_eq!(
            err,
            format!("{REPO} at v9.9.9 has no console/adapter-api/src/lib.rs")
        );
    }

    /// The manifest reader is taken to be built, so a source that has no lib of
    /// it stops the pull by that name, not a build far away.
    #[test]
    fn a_tag_source_with_no_manifest_reader_is_refused() {
        for gone in ["Cargo.toml", "src/lib.rs"] {
            let gone = format!("console/plugin-manifest/{gone}");
            let mut files = whole_source();
            files.retain(|(path, _)| *path != gone);
            files.push(("LICENSE", b"tehas".as_slice()));
            files.push(("NOTICE", b"tehas".as_slice()));
            let err = take_tag_source(&gz_source(&files), "v9.9.9").unwrap_err();
            assert_eq!(err, format!("{REPO} at v9.9.9 has no {gone}"));
        }
    }

    /// The update module's `release.rs` is what the same-tag law reads: a
    /// source without it stops the pull by that name, not a law far away.
    #[test]
    fn a_tag_source_with_no_update_release_is_refused() {
        let mut files = whole_source();
        files.retain(|(path, _)| *path != format!("{UPDATE}release.rs"));
        files.push(("LICENSE", b"tehas".as_slice()));
        files.push(("NOTICE", b"tehas".as_slice()));
        let err = take_tag_source(&gz_source(&files), "v9.9.9").unwrap_err();
        assert_eq!(err, format!("{REPO} at v9.9.9 has no {UPDATE}release.rs"));
    }

    /// The build outputs are exactly the wit files the vendored recipe
    /// writes: when the recipe names a sixth, this law says so at the
    /// test run, not a pin step refusing the folder.
    #[test]
    fn the_build_outputs_are_the_files_the_vendored_recipe_names() {
        let text =
            std::fs::read_to_string(root().join(VENDOR).join("console/adapter-api/build.rs"))
                .expect("the vendored recipe reads");
        let at = text
            .find("const WIT: [&str;")
            .expect("the recipe names its wit files");
        let end = at + text[at..].find("];").expect("the wit list ends");
        let asked: Vec<&str> = text[at..end].split('"').skip(1).step_by(2).collect();
        let written: Vec<&str> = ADAPTER_BUILD_OUTPUTS
            .iter()
            .map(|p| {
                p.strip_prefix("console/adapter-api/host-wit/")
                    .expect("a host-wit output")
            })
            .collect();
        assert_eq!(
            asked, written,
            "the recipe's wit list and ADAPTER_BUILD_OUTPUTS name the same files"
        );
    }
}
