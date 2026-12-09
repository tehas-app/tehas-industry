//! The `plugin/` folder of a checked annex package, and the vouched set it
//! earns (tehas-app/tehas-industry#2527, the plugin standard std4: its
//! section 3a reads a release package, and its section 11 gives the format
//! of the vouched set): the layout of its plugin folders, their index and
//! package digest, and the claims of their manifests, all read from the
//! package bytes of the checked tarball. Industry vouches only for what the signed
//! package states and looks nothing up on its own; every mismatch refuses
//! the package whole, with nothing kept of a claim. The set itself goes to
//! a factory in a later step (#2527 A2 and A4): nothing here delivers it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// The top-level folder every embedded plugin item lives in, apart from the
/// annex core (docs/specs/2026-12-01-ui-layer.md, section 7.1).
pub(crate) const FOLDER: &str = "plugin/";

/// The manifest of a plugin, named by the standard at the root of its
/// release package.
pub(crate) const MANIFEST: &str = "tehas-plugin.json";
/// The index of a plugin's release package: every other file of the
/// folder, one `sha256sum` line each, sorted by path as bytes.
pub(crate) const INDEX: &str = "tehas-package.sha256";
/// The two folders a release package root may hold beside the manifest and
/// the index (plugin standard std4, section 3a).
const DIST: &str = "dist";
const SKILLS: &str = "skills";

/// The file the vouched set of a release is kept as, beside its other kept
/// files: `<releases>/<tag>/vouched.json`.
pub(crate) const VOUCHED: &str = "vouched.json";

/// One regular file under `plugin/`, as [`super::contents_in`] read it from
/// the checked tarball: its path in the tarball and its bytes.
#[derive(Debug)]
pub(crate) struct EntryFile {
    /// The path in the tarball, [`FOLDER`] prefixed, as the bytes held it.
    pub(crate) path: String,
    pub(crate) bytes: Vec<u8>,
}

/// One plugin of the vouched set, as the standard's section 11 writes it.
#[derive(Debug, serde::Serialize)]
pub(crate) struct VouchedPlugin {
    /// Its folder's name under `plugin/`.
    pub(crate) name: String,
    /// The repository id its manifest carries, of the annex repository.
    pub(crate) repo_id: String,
    /// The commit its manifest carries, of the annex release.
    pub(crate) commit: String,
    /// The package digest of its folder: the sha256 of its index bytes.
    pub(crate) package_sha256: String,
}

/// The vouched set of one annex release, as the standard's section 11 writes
/// it and as [`write`] keeps it. `serde_json` keeps the fields in this order.
#[derive(serde::Serialize)]
pub(crate) struct Vouched {
    pub(crate) annex: String,
    pub(crate) tag: String,
    /// The `<major>.<minor>` of [`tag`], from [`annex_release`]. This is
    /// the value passed on to the factory: the factory's embedded read
    /// compares it with what a plugin claims in `requires.annex`, and it
    /// never sees the tag, which stays with the kept files here.
    pub(crate) annex_release: String,
    /// The sha256 of the 42 decoded bytes of the release public key the
    /// package was verified with, the digest of [`key_sha256`].
    pub(crate) key_sha256: String,
    pub(crate) plugins: Vec<VouchedPlugin>,
}

/// The annex release the pinned tag `tag` stands for: its `<major>.<minor>`,
/// which is what an embedded plugin claims in `requires.annex` and what the
/// vouched set passes on to the factory, never the tag and never three
/// parts (tehas-pm7 rulings of 2026-12-09). A tag that is not `vX.Y.Z`
/// with an optional prerelease (`-alpha.N`, `-beta.N` or `-rc.N`) is
/// refused with its shape named: the settings' load refuses such a tag
/// already, as the release check of the tag does with exit 78, and this is
/// the last look before a release is read.
pub(crate) fn annex_release(tag: &str) -> Result<String, String> {
    let malformed = || {
        format!(
            "{tag:?} is no release tag: vX.Y.Z, with an optional -alpha.N, \
             -beta.N or -rc.N"
        )
    };
    if !queue::milestone::is_tag(tag) {
        return Err(malformed());
    }
    let t = queue::milestone::Tag::parse(tag).ok_or_else(malformed)?;
    Ok(format!("{}.{}", t.version.major, t.version.minor))
}

/// What a plugin manifest says of its name, its annex, its repository and
/// its commit. The rest of the manifest is the factory's to read: only
/// these fields are needed to vouch, and unknown fields pass over, as the
/// factory's manifest schema holds far more.
#[derive(Deserialize)]
struct Manifest {
    name: Option<String>,
    requires: Option<Requires>,
    repo_id: Option<String>,
    commit: Option<String>,
    skills: Option<Vec<String>>,
}

/// `requires` of a manifest, of which only `annex` is read here: the parts
/// (`obeya` today, a later annex by its name) stay the factory's check.
#[derive(Deserialize)]
struct Requires {
    annex: Option<BTreeMap<String, String>>,
}

/// The lowercase hex of the SHA-256 of `bytes`, as `sha256sum` writes it.
pub(crate) fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The `key_sha256` of a vouched set, from the release public key `key` as
/// its file holds it: the digest is taken over the decoded bytes of the
/// key, the 42 bytes of its base64 line (2 algorithm, 8 key id, 32 key),
/// so the untrusted comment line and the line endings of the file never
/// change the value. A key whose line does not decode to exactly those 42
/// bytes is refused here; the settings' read of the file already refuses
/// it through [`provision::layout::is_key`], this is the last look before
/// a set is written.
pub(crate) fn key_sha256(key: &str) -> Result<String, String> {
    let line = key
        .lines()
        .nth(1)
        .ok_or("the release key: no base64 line after the comment")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(line.trim())
        .map_err(|e| format!("the release key: its base64 line does not read: {e}"))?;
    if bytes.len() != 42 {
        return Err(format!(
            "the release key: its base64 line decodes to {} bytes, not the 42 \
             (2 algorithm, 8 key id, 32 key) a minisign public key holds",
            bytes.len()
        ));
    }
    Ok(hex(&bytes))
}

/// Every plugin folder of the package's `plugin/` folder checked, and its
/// vouched entry: each folder holds what a release package holds at its
/// root (section 3a), its index names every other file with the digest of
/// its bytes, and its manifest claims this annex at this release (the
/// `<major>.<minor>` of the pinned tag, as [`annex_release`] gives it) and
/// carries a repository id and a commit that every plugin of one package
/// shares. `name` is the tarball's, for the refusals; `files` and `dirs`
/// are what [`super::contents_in`] let through, every path beneath
/// [`FOLDER`]. Nothing is taken from a claim: the package digest is the
/// sha256 of the index bytes, recomputed from what the package holds.
pub(crate) fn checked(
    name: &str,
    files: &[EntryFile],
    dirs: &[String],
    annex: &str,
    release: &str,
) -> Result<Vec<VouchedPlugin>, String> {
    let folders = folders(name, files, dirs)?;
    let mut first: Option<(&str, String, String)> = None;
    let mut plugins = Vec::new();
    for (folder, held) in &folders {
        let manifest = read_manifest(name, folder, held)?;
        let names_skills = !manifest.skills.clone().unwrap_or_default().is_empty();
        let claims = claims(name, folder, &manifest, annex, release)?;
        root_of(name, folder, held, names_skills)?;
        let digest = index(name, folder, held)?;
        if let Some((other, repo_id, commit)) = &first {
            if repo_id != &claims.repo_id {
                return Err(format!(
                    "{name}: plugin/{other} carries repository {repo_id} and plugin/{folder} \
                     carries {}: every plugin of a package is built from one annex \
                     repository, so one package cannot hold two",
                    claims.repo_id
                ));
            }
            if commit != &claims.commit {
                return Err(format!(
                    "{name}: plugin/{other} carries commit {commit} and plugin/{folder} \
                     carries {}: a package is built from one commit",
                    claims.commit
                ));
            }
        } else {
            first = Some((
                folder.as_str(),
                claims.repo_id.clone(),
                claims.commit.clone(),
            ));
        }
        plugins.push(VouchedPlugin {
            name: folder.clone(),
            repo_id: claims.repo_id,
            commit: claims.commit,
            package_sha256: digest,
        });
    }
    Ok(plugins)
}

/// What one folder holds: its files with their paths read from the folder's
/// root, and the names of the folders it holds at its root. No path of the
/// folder is held by two entries, which is asserted where the files are
/// read, so every lookup of one reads a single entry.
struct Held<'a> {
    files: Vec<(&'a str, &'a EntryFile)>,
    tops: BTreeSet<String>,
    seen: std::collections::HashSet<&'a str>,
}

/// The folders under `plugin/`, by name, each holding its files and the
/// names of its root folders. A folder is named by its files and its
/// directory entries alike, so an empty one is a folder too, and is refused
/// for holding no manifest.
fn folders<'a>(
    name: &str,
    files: &'a [EntryFile],
    dirs: &[String],
) -> Result<BTreeMap<String, Held<'a>>, String> {
    let mut of: BTreeMap<String, Held> = BTreeMap::new();
    for entry in files {
        let rest = entry.path.strip_prefix(FOLDER).ok_or_else(|| {
            format!(
                "{name}: {} is not under plugin/: only {FOLDER} holds embedded plugins",
                entry.path
            )
        })?;
        let Some((folder, rest)) = rest.split_once('/') else {
            return Err(format!(
                "{name}: {} is a file directly under plugin/, not in a plugin folder: a \
                 prototype is source and never in a package",
                entry.path
            ));
        };
        let held = of.entry(folder.to_owned()).or_insert_with(|| Held {
            files: Vec::new(),
            tops: BTreeSet::new(),
            seen: std::collections::HashSet::new(),
        });
        if !held.seen.insert(rest) {
            return Err(format!(
                "{name}: plugin/{folder} holds {rest} twice: no two entries of a folder \
                 may share a path, so no lookup of one file could read two"
            ));
        }
        held.files.push((rest, entry));
        if let Some((top, _)) = rest.split_once('/') {
            held.tops.insert(top.to_owned());
        }
    }
    for dir in dirs {
        let stripped = dir.strip_suffix('/').unwrap_or(dir);
        let mut components = stripped.split('/');
        if components.next() != Some("plugin") {
            return Err(format!(
                "{name}: {dir} is not under plugin/: only plugin/ holds embedded plugins"
            ));
        }
        let Some(folder) = components.next().filter(|c| !c.is_empty()) else {
            continue; // the plugin folder itself: nothing below it names one
        };
        let held = of.entry(folder.to_owned()).or_insert_with(|| Held {
            files: Vec::new(),
            tops: BTreeSet::new(),
            seen: std::collections::HashSet::new(),
        });
        if let Some(top) = components.next().filter(|c| !c.is_empty()) {
            held.tops.insert(top.to_owned());
        }
    }
    for folder in of.keys() {
        if !is_plugin_name(folder) {
            return Err(format!(
                "{name}: plugin/{folder} is not a plugin folder: a plugin name is a \
                 lowercase letter and up to eleven letters or digits, and the folder must \
                 hold a plugin manifest"
            ));
        }
    }
    Ok(of)
}

/// The name a plugin folder may carry: the plugin name grammar of the
/// factory's manifest schema (tehas-factory `api/plugin-manifest.schema.json`).
fn is_plugin_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 12
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// The first key the bytes hold twice, wherever it sits in them. JSON
/// allows a key to be held twice and `serde_json` reads it by keeping the
/// last of the pair, so a reader that kept the first would read another
/// manifest than the one that was checked: a manifest that does is refused.
/// Malformed bytes answer nothing here; the manifest read gives those its
/// own sentence.
struct DuplicateKey(Option<String>);

impl<'de> serde::Deserialize<'de> for DuplicateKey {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(DuplicateKeyVisitor)
    }
}

struct DuplicateKeyVisitor;

impl<'de> serde::de::Visitor<'de> for DuplicateKeyVisitor {
    type Value = DuplicateKey;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a manifest that holds each key once")
    }
    fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<DuplicateKey, E> {
        Ok(DuplicateKey(None))
    }
    fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<DuplicateKey, E> {
        Ok(DuplicateKey(None))
    }
    fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<DuplicateKey, E> {
        Ok(DuplicateKey(None))
    }
    fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<DuplicateKey, E> {
        Ok(DuplicateKey(None))
    }
    fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<DuplicateKey, E> {
        Ok(DuplicateKey(None))
    }
    fn visit_unit<E: serde::de::Error>(self) -> Result<DuplicateKey, E> {
        Ok(DuplicateKey(None))
    }
    fn visit_seq<A>(self, mut seq: A) -> Result<DuplicateKey, A::Error>
    where
        A: serde::de::SeqAccess<'de>,
    {
        while let Some(DuplicateKey(child)) = seq.next_element::<DuplicateKey>()? {
            if child.is_some() {
                return Ok(DuplicateKey(child));
            }
        }
        Ok(DuplicateKey(None))
    }
    fn visit_map<A>(self, mut map: A) -> Result<DuplicateKey, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        let mut seen = std::collections::HashSet::new();
        let mut found: Option<String> = None;
        while let Some(key) = map.next_key::<String>()? {
            let fresh = seen.insert(key.clone());
            let DuplicateKey(child) = map.next_value::<DuplicateKey>()?;
            if found.is_none() {
                if !fresh {
                    found = Some(key);
                } else {
                    found = child;
                }
            }
        }
        Ok(DuplicateKey(found))
    }
}

/// The manifest of a plugin folder, read for the fields vouching needs.
fn read_manifest(name: &str, folder: &str, held: &Held<'_>) -> Result<Manifest, String> {
    let entry = held
        .files
        .iter()
        .find(|(path, _)| *path == MANIFEST)
        .map(|(_, entry)| *entry)
        .ok_or_else(|| {
            format!(
                "{name}: plugin/{folder} holds no {MANIFEST}: every folder under plugin/ \
                 is a plugin folder and holds its manifest"
            )
        })?;
    if let Ok(DuplicateKey(Some(key))) = serde_json::from_slice::<DuplicateKey>(&entry.bytes) {
        return Err(format!(
            "{name}: plugin/{folder}/{MANIFEST}: the key {key} is held twice: a reader \
             that kept the other one would read another manifest, so the whole is refused"
        ));
    }
    serde_json::from_slice(&entry.bytes)
        .map_err(|e| format!("{name}: plugin/{folder}/{MANIFEST} does not read as a manifest: {e}"))
}

/// What a manifest claims of the annex and of its build. The key of
/// `requires.annex` is this package's annex and its value is this
/// release: the `<major>.<minor>` of the pinned tag, as [`annex_release`]
/// gives it, compared with exactly and nothing else accepted (a
/// three-part claim, one written as the tag, a bare major and a wildcard
/// are each refused, tehas-pm7 rulings of 2026-12-09). The repository id
/// and the commit must be there to vouch for.
fn claims(
    name: &str,
    folder: &str,
    manifest: &Manifest,
    annex: &str,
    release: &str,
) -> Result<Claims, String> {
    let said = |e: String| format!("{name}: plugin/{folder}/{MANIFEST}: {e}");
    let named = manifest.name.as_deref().ok_or_else(|| {
        said(
            "name is needed: a plugin folder is plugin/<name>, <name> the plugin's \
             manifest name"
                .to_owned(),
        )
    })?;
    if named != folder {
        return Err(said(format!(
            "name is {named}: the folder is {folder}, and a plugin folder is \
             plugin/<name>, <name> the plugin's manifest name"
        )));
    }
    let annexes = manifest
        .requires
        .as_ref()
        .and_then(|r| r.annex.as_ref())
        .filter(|m| !m.is_empty())
        .ok_or_else(|| {
            said(
                "requires.annex is needed: an embedded plugin names its annex and the \
                 release it is built for as the one key of this map"
                    .to_owned(),
            )
        })?;
    if annexes.len() != 1 {
        return Err(said(format!(
            "requires.annex names {} annexes: one key, this package's annex, is all an \
             embedded plugin may name",
            annexes.len()
        )));
    }
    let (key, at) = annexes.iter().next().unwrap();
    if key != annex {
        return Err(said(format!(
            "requires.annex names {key}: the package is the annex {annex}"
        )));
    }
    if at != release {
        return Err(said(format!(
            "requires.annex names {annex} at {at}: the release is {release}"
        )));
    }
    let repo_id = manifest
        .repo_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            said(
                "repo_id is needed: industry vouches for the immutable id of the \
                 repository the plugin was built from"
                    .to_owned(),
            )
        })?
        .to_owned();
    let commit = manifest
        .commit
        .as_deref()
        .filter(|c| {
            c.len() == 40
                && c.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .ok_or_else(|| {
            said(
                "commit is needed and is 40 lowercase hex digits: the commit the \
                 plugin was built from"
                    .to_owned(),
            )
        })?
        .to_owned();
    Ok(Claims { repo_id, commit })
}

/// What one manifest claims, kept for the comparison across the package.
struct Claims {
    repo_id: String,
    commit: String,
}

/// The root of a plugin folder holds what a release package holds at its
/// root: the manifest, the index, `dist/` whole, and `skills/` when and
/// only when the manifest names skill files. Nothing else: no `src/`, no
/// tests' sources, no lockfile.
fn root_of(name: &str, folder: &str, held: &Held<'_>, names_skills: bool) -> Result<(), String> {
    for (path, _) in &held.files {
        let kept = match path.split_once('/') {
            None => *path == MANIFEST || *path == INDEX,
            Some((top, rest)) => !rest.is_empty() && (top == DIST || top == SKILLS),
        };
        if !kept {
            return Err(format!(
                "{name}: plugin/{folder} holds {path} at its root, where a release package \
                 holds only {MANIFEST}, {INDEX}, {DIST}/ and {SKILLS}/"
            ));
        }
    }
    for top in &held.tops {
        if top != DIST && top != SKILLS {
            return Err(format!(
                "{name}: plugin/{folder} holds a folder {top}/ at its root, where a release \
                 package holds only {DIST}/ and {SKILLS}/"
            ));
        }
    }
    let holds_skills = held.tops.contains(SKILLS);
    if names_skills && !holds_skills {
        return Err(format!(
            "{name}: plugin/{folder} names skill files in its manifest and holds no {SKILLS}/"
        ));
    }
    if holds_skills && !names_skills {
        return Err(format!(
            "{name}: plugin/{folder} holds {SKILLS}/ though its manifest names no skill files"
        ));
    }
    Ok(())
}

/// The folder's package digest: every file of the folder but the index in
/// its index, each line the one `sha256sum` writes for the file, the lines
/// sorted by path as bytes, each path once, the file ending with a newline.
/// The digest is the sha256 of the index bytes themselves, as section 3a
/// says, so a package and its rebuild compare by it.
fn index(name: &str, folder: &str, held: &Held<'_>) -> Result<String, String> {
    let at = format!("plugin/{folder}/{INDEX}");
    let entry = held
        .files
        .iter()
        .find(|(path, _)| *path == INDEX)
        .map(|(_, entry)| *entry)
        .ok_or_else(|| {
            format!(
                "{name}: plugin/{folder} holds no {INDEX}: its files name themselves \
                     in no index"
            )
        })?;
    let lines = lines(name, &at, &entry.bytes)?;
    let mut previous: Option<&str> = None;
    for (path, sum) in &lines {
        if *path == INDEX {
            return Err(format!(
                "{name}: {at} names {INDEX} itself: it names every other file of the folder"
            ));
        }
        if !is_plain(path) {
            return Err(format!(
                "{name}: {at} names {path:?}: an index path is plain, within its folder"
            ));
        }
        if previous.is_some_and(|p| p >= *path) {
            return Err(format!(
                "{name}: {at} is not sorted by path as bytes, or names a path twice"
            ));
        }
        previous = Some(path);
        let held = held
            .files
            .iter()
            .find(|(at, _)| *at == *path)
            .map(|(_, entry)| *entry)
            .ok_or_else(|| format!("{name}: {at} names {path}, which the package does not hold"))?;
        if hex(&held.bytes).into_bytes() != *sum {
            return Err(format!(
                "{name}: plugin/{folder}/{path} is not the digest its index names"
            ));
        }
    }
    for (path, _) in &held.files {
        if *path != INDEX && !lines.iter().any(|(named, _)| named == path) {
            return Err(format!(
                "{name}: plugin/{folder}/{path} is not in its index"
            ));
        }
    }
    Ok(hex(&entry.bytes))
}

/// The lines of an index, each read with the one reader of the `sha256sum`
/// format ([`provision::layout::named_sum`]): 64 lowercase hex digits, two
/// spaces, the path, a newline. Each line's hex is returned with its path;
/// the file must end with a newline and hold no empty line.
fn lines<'a>(name: &str, at: &str, bytes: &'a [u8]) -> Result<Vec<(&'a str, Vec<u8>)>, String> {
    let malformed = |line: &str| {
        format!(
            "{name}: {at} holds {line:?}: not the line sha256sum writes, 64 lowercase hex \
             digits, two spaces, the path and a newline"
        )
    };
    let mut parts = bytes.split(|b| *b == b'\n').peekable();
    let mut out = Vec::new();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            if !part.is_empty() {
                return Err(format!(
                    "{name}: {at} does not end with a newline, as the index must"
                ));
            }
            break;
        }
        if part.is_empty() {
            return Err(malformed(""));
        }
        let shown = String::from_utf8_lossy(part).into_owned();
        if part.len() < 67 || part[64] != b' ' || part[65] != b' ' {
            return Err(malformed(&shown));
        }
        let path = std::str::from_utf8(&part[66..]).map_err(|_| malformed(&shown))?;
        let line = [part, b"\n"].concat();
        let sum = provision::layout::named_sum(&line, path).ok_or_else(|| malformed(&shown))?;
        out.push((path, sum.to_vec()));
    }
    Ok(out)
}

/// Whether an index path names a file within its folder: no absolute form,
/// no `.` or `..` part, no empty part, no backslash.
fn is_plain(path: &str) -> bool {
    !path.starts_with('/')
        && !path.is_empty()
        && !path.contains('\\')
        && path
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != "..")
}

/// The vouched set of a checked release, written beside its kept files as
/// [`VOUCHED`]: to a name of its own in the same folder and renamed, so no
/// run ever reads a half-written set. Every check has passed before it is
/// called; a refusal leaves no file at all.
pub(crate) fn write(dir: &Path, vouched: &Vouched) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let value = serde_json::to_value(vouched).map_err(|e| format!("vouched set: {e}"))?;
    let mut text = serde_json::to_string_pretty(&value).map_err(|e| format!("vouched set: {e}"))?;
    text.push('\n');
    let at = dir.join(VOUCHED);
    let new = dir.join(format!(".{VOUCHED}.new"));
    let _ = std::fs::remove_file(&new);
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(&new)
        .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&new, &at));
    wrote.map_err(|e| {
        let _ = std::fs::remove_file(&new);
        format!("{}: {e}", at.display())
    })
}

#[cfg(test)]
mod tests {
    use super::{Vouched, VouchedPlugin, annex_release, hex, key_sha256, write};

    /// The pinned tag gives its `<major>.<minor>`: a final tag and each
    /// prerelease stage of one do, and what the claim and the vouched set
    /// carry is that, never the tag (tehas-pm7 rulings of 2026-12-09).
    #[test]
    fn the_release_of_a_tag_is_its_major_and_minor() {
        assert_eq!(annex_release("v2.0.0-rc.2").unwrap(), "2.0");
        assert_eq!(annex_release("v1.1.0-beta.1").unwrap(), "1.1");
        assert_eq!(annex_release("v2.0.0-alpha.3").unwrap(), "2.0");
        assert_eq!(annex_release("v1.2.3").unwrap(), "1.2");
        assert_eq!(annex_release("v0.9.0").unwrap(), "0.9");
    }

    /// Any other tag shape is refused with a named reason: no `v`, fewer
    /// or more than three parts, a prerelease word that is none of alpha,
    /// beta and rc, a prerelease without its number or with a number
    /// written with a leading zero, a build suffix, and a leading zero
    /// anywhere.
    #[test]
    fn a_tag_of_another_shape_is_refused() {
        for tag in [
            "2.0.0",
            "v2.0",
            "v2",
            "v2.0.0.0",
            "v2.0.0-rc",
            "v2.0.0-rc.",
            "v2.0.0-rc.02",
            "v2.0.0-dev.1",
            "v2.0.0+build",
            "v02.0.0",
            "v2.00.0",
            "vv2.0.0",
            "",
            "v",
            "latest",
        ] {
            let e = annex_release(tag).expect_err(&format!("{tag:?} passed"));
            assert!(e.contains("release tag"), "{tag:?}: {e}");
        }
    }

    /// Two key files of one key that differ only in their comment line and
    /// in their line endings, with and without a final one, give one and
    /// the same digest: the sha256 of the 42 decoded bytes, not of the
    /// file's bytes.
    #[test]
    fn the_key_digest_ignores_the_comment_and_the_line_endings() {
        use base64::Engine;
        let mut raw = Vec::new();
        raw.extend_from_slice(b"Ed");
        raw.extend_from_slice(&[7u8; 8]);
        raw.extend_from_slice(&[3u8; 32]);
        let line = base64::engine::general_purpose::STANDARD.encode(&raw);
        let file = |comment: &str, end: &str, final_newline: bool| {
            format!(
                "{comment}{end}{line}{}",
                if final_newline { end } else { "" }
            )
        };
        let lf = key_sha256(&file(
            "untrusted comment: minisign public key 0707070707070707",
            "\n",
            true,
        ))
        .unwrap();
        let crlf = key_sha256(&file("untrusted comment: any note at all", "\r\n", false)).unwrap();
        assert_eq!(lf, crlf, "the comment or the endings changed the digest");
        assert_eq!(lf, hex(&raw));
    }

    /// A key file whose base64 line does not decode to exactly 42 bytes is
    /// refused: too few bytes, too many, no line at all, and a line that
    /// is not base64.
    #[test]
    fn a_key_that_does_not_decode_to_forty_two_bytes_is_refused() {
        use base64::Engine;
        assert!(key_sha256("untrusted comment: one line only\n").is_err());
        assert!(key_sha256("untrusted comment: one byte\nMQ==\n").is_err());
        let mut raw = vec![0u8; 45];
        raw[0] = b'E';
        raw[1] = b'd';
        let long = format!(
            "untrusted comment: three bytes too many\n{}\n",
            base64::engine::general_purpose::STANDARD.encode(&raw)
        );
        assert!(key_sha256(&long).is_err());
        assert!(key_sha256("untrusted comment: not base64\n!!!!\n").is_err());
    }

    /// The set goes beside the kept files by a rename to a name of its
    /// own, holds the agreed fields in the agreed order (the release of
    /// the tag beside the tag it came from), and is there once with
    /// nothing else in the folder, once and again over an old copy.
    #[test]
    fn the_set_is_written_by_a_rename_and_leaves_no_temporary() {
        let dir = testing::TestDir::new("industry-obeya-vouched-write");
        let vouched = Vouched {
            annex: settings::view::annex::NAME.to_owned(),
            tag: "v1.1.0-beta.1".to_owned(),
            annex_release: annex_release("v1.1.0-beta.1").unwrap(),
            key_sha256: hex(b"the key"),
            plugins: vec![VouchedPlugin {
                name: "room".to_owned(),
                repo_id: "MDEwOlJlcG9zaXRvcnk0MjA3".to_owned(),
                commit: "0".repeat(40),
                package_sha256: hex(b"the index"),
            }],
        };
        write(&dir, &vouched).unwrap();
        let at = dir.join(super::VOUCHED);
        let text = std::fs::read_to_string(&at).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["annex"], settings::view::annex::NAME);
        assert_eq!(value["tag"], "v1.1.0-beta.1");
        assert_eq!(value["annex_release"], "1.1");
        assert_eq!(value["key_sha256"], hex(b"the key"));
        assert_eq!(value["plugins"][0]["name"], "room");
        assert_eq!(value["plugins"][0]["repo_id"], "MDEwOlJlcG9zaXRvcnk0MjA3");
        assert_eq!(value["plugins"][0]["commit"], "0".repeat(40));
        assert_eq!(value["plugins"][0]["package_sha256"], hex(b"the index"));
        // The agreed order of the fields, as the format writes them.
        let order = [
            "\"annex\"",
            "\"tag\"",
            "\"annex_release\"",
            "\"key_sha256\"",
            "\"plugins\"",
            "\"name\"",
            "\"repo_id\"",
            "\"commit\"",
            "\"package_sha256\"",
        ];
        let mut last = 0;
        for field in order {
            let at = text
                .find(field)
                .unwrap_or_else(|| panic!("{field} missing"));
            assert!(at > last, "{field} out of order in {text}");
            last = at;
        }
        assert!(text.ends_with('\n'));
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [super::VOUCHED]);
        // A run again over a kept set writes it whole once more.
        write(&dir, &vouched).unwrap();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), text);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [super::VOUCHED]);
    }
}
