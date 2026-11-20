//! The one route for the factory's files into this repository: `cargo xtask
//! tehas pull <tag>` takes them from that tehas release and writes them to
//! `vendor/tehas/` with a manifest naming the tag. Nothing else copies a
//! factory file here, and no crate or source is shared with the factory.
//!
//! The release tarball is checked against the release key already trusted
//! (the vendored one, or `--key` for the first pull or a new key). `api/` is
//! not in the tarball, so it comes from the source of the tag's commit,
//! fetched from GitHub by that commit's hash.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod quick;
pub mod surface;
pub mod types;
pub mod web;

use minisign_verify::{PublicKey, Signature};
use sha2::{Digest, Sha256};

/// Where the factory's releases and source are.
pub const REPO: &str = "tehas-app/tehas";

/// The vendored folder, from the repository's root.
pub const VENDOR: &str = "vendor/tehas";

/// The file in the vendored folder that names the tag and every file's hash.
pub const MANIFEST: &str = "MANIFEST";

/// The release key, as the release carries it.
pub const KEY: &str = "host/release/minisign.pub";

/// The files taken from the release tarball by exact path. The fonts are
/// taken by pattern, see [`from_release`]. `business.css` is the factory
/// dashboard's base, top bar, panel and foot, which the workshop's pages
/// wear under their own rules. `tehas-logotype.svg` is the wordmark their
/// top bars draw beside the logo.
pub const RELEASE_FILES: [&str; 8] = [
    "host/labels.tsv",
    "host/versions.env",
    KEY,
    "host/fun/theme-beesknees26.css",
    "host/fun/business.css",
    "host/fun/favicon.svg",
    "host/fun/tehas-logotype.svg",
    "host/fun/IBMPlex-OFL.txt",
];

/// The repository's root.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A release tag as tehas names them, `v<major>.<minor>.<patch>`, or a
/// prerelease of one, `v<major>.<minor>.<patch>-<alpha|beta|rc>.<n>`. A
/// prerelease is signed and checked the same way. Anything else is refused
/// before it goes into a URL.
pub fn check_tag(tag: &str) -> Result<(), String> {
    fn number(p: &str) -> bool {
        !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())
    }
    let rest = tag.strip_prefix('v').unwrap_or("");
    let (version, pre) = match rest.split_once('-') {
        Some((version, pre)) => (version, Some(pre)),
        None => (rest, None),
    };
    let parts: Vec<&str> = version.split('.').collect();
    let pre_ok = pre.is_none_or(|pre| {
        pre.split_once('.')
            .is_some_and(|(stage, n)| matches!(stage, "alpha" | "beta" | "rc") && number(n))
    });
    let ok = parts.len() == 3 && parts.iter().all(|p| number(p)) && pre_ok;
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{tag:?} is not a release tag like v0.25.6 or v1.0.0-beta.7"
        ))
    }
}

/// The release tarball of a tag.
pub fn tarball(tag: &str) -> String {
    format!("tehas-{tag}-linux-x86_64.tar.gz")
}

/// A path inside the release tarball, below its top folder, is one to take.
pub fn from_release(path: &str) -> bool {
    RELEASE_FILES.contains(&path)
        || path
            .strip_prefix("host/fun/IBMPlex")
            .is_some_and(|rest| rest.ends_with(".woff2") && !rest.contains('/'))
}

/// A path inside the source archive, below its top folder, is one to take.
pub fn from_source(path: &str) -> bool {
    path.starts_with("api/") && path.len() > "api/".len()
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
    let file = tarball(tag);
    let named = sha256_line.split_whitespace().next().unwrap_or("");
    if named != sha256_hex(data) {
        return Err(format!(
            "{file}: its hash is not the one {file}.sha256 names"
        ));
    }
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

/// The commit a tag points at, from `git ls-remote` output: the peeled line
/// of an annotated tag when there is one.
pub fn tag_commit(ls_remote: &str, tag: &str) -> Result<String, String> {
    let mut plain = None;
    for line in ls_remote.lines() {
        let Some((sha, name)) = line.split_once('\t') else {
            continue;
        };
        let good = sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit());
        if !good {
            continue;
        }
        if name == format!("refs/tags/{tag}^{{}}") {
            return Ok(sha.to_owned());
        }
        if name == format!("refs/tags/{tag}") {
            plain = Some(sha.to_owned());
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

/// What a pull took: the tag, its commit, the tarball's hash and every
/// file's hash by its path in the vendored folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub tag: String,
    pub commit: String,
    pub release: String,
    pub files: BTreeMap<String, String>,
}

impl Manifest {
    /// The manifest of a pull's files.
    pub fn of(
        tag: &str,
        commit: &str,
        release: &str,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Manifest {
        Manifest {
            tag: tag.to_owned(),
            commit: commit.to_owned(),
            release: release.to_owned(),
            files: files
                .iter()
                .map(|(p, d)| (p.clone(), sha256_hex(d)))
                .collect(),
        }
    }

    pub fn render(&self) -> String {
        let mut out = String::from(
            "# The factory's files at one tehas release, written by\n\
             # `cargo xtask tehas pull <tag>`. Never edit this folder by hand:\n\
             # run the step with the new tag. `cargo xtask tehas check` pulls\n\
             # the tag again and compares.\n",
        );
        let _ = writeln!(out, "tag {}", self.tag);
        let _ = writeln!(out, "commit {}", self.commit);
        let _ = writeln!(out, "release {} {}", tarball(&self.tag), self.release);
        for (path, hash) in &self.files {
            let _ = writeln!(out, "file {hash} {path}");
        }
        out
    }

    pub fn parse(text: &str) -> Result<Manifest, String> {
        let (mut tag, mut commit, mut release) = (None, None, None);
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
                ["file", h, p] => {
                    files.insert((*p).to_owned(), (*h).to_owned());
                }
                _ => return Err(format!("{MANIFEST}: a line it cannot read: {line:?}")),
            }
        }
        let tag: String = tag.ok_or(format!("{MANIFEST} names no tag"))?;
        check_tag(&tag)?;
        Ok(Manifest {
            tag,
            commit: commit.ok_or(format!("{MANIFEST} names no commit"))?,
            release: release.ok_or(format!("{MANIFEST} names no release"))?,
            files,
        })
    }
}

/// Every file of a folder but its manifest, by its path inside it.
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
            if rel == MANIFEST {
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
        match have.get(path) {
            None => out.push(format!("{path}: missing")),
            Some(d) if &sha256_hex(d) != hash => {
                out.push(format!("{path}: differs from {}", want.tag));
            }
            Some(_) => {}
        }
    }
    for path in have.keys() {
        if !want.files.contains_key(path) {
            out.push(format!("{path}: not from {}", want.tag));
        }
    }
    out
}

/// The vendored folder agrees with its manifest.
pub fn check_folder(dir: &Path) -> Result<Manifest, String> {
    let text = std::fs::read_to_string(dir.join(MANIFEST))
        .map_err(|e| format!("{}: {e}", dir.join(MANIFEST).display()))?;
    let manifest = Manifest::parse(&text)?;
    let diff = differences(&manifest, &read_folder(dir)?);
    if diff.is_empty() {
        Ok(manifest)
    } else {
        Err(diff.join("\n"))
    }
}

fn run(program: &str, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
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
    run("curl", &["-fsSL", "--proto", "=https", "--retry", "2", url])
}

/// Take the factory's files at `tag`, trusting `key` alone: the release's
/// tarball must be signed with it and must carry it, so a new key is never
/// taken from the download.
pub fn pull(tag: &str, key: &str) -> Result<(Manifest, BTreeMap<String, Vec<u8>>), String> {
    check_tag(tag)?;
    let file = tarball(tag);
    let base = format!("https://github.com/{REPO}/releases/download/{tag}/{file}");
    let data = fetch(&base)?;
    let sig = String::from_utf8(fetch(&format!("{base}.minisig"))?)
        .map_err(|e| format!("{file}.minisig: {e}"))?;
    let sum = String::from_utf8(fetch(&format!("{base}.sha256"))?)
        .map_err(|e| format!("{file}.sha256: {e}"))?;
    verify_release(key, &data, &sig, &sum, tag)?;

    let mut files = untar(&data, from_release)?;
    for want in RELEASE_FILES {
        if !files.contains_key(want) {
            return Err(format!("{file} has no {want}"));
        }
    }
    if !files.keys().any(|p| p.ends_with(".woff2")) {
        return Err(format!("{file} has no fonts"));
    }
    if String::from_utf8_lossy(&files[KEY]).trim() != key.trim() {
        return Err(format!(
            "{file} carries a release key other than the trusted one: check the new key \
             out of band and pass it with --key"
        ));
    }

    let refs = format!("refs/tags/{tag}");
    let listed = run(
        "git",
        &[
            "ls-remote",
            &format!("https://github.com/{REPO}"),
            &refs,
            &format!("{refs}^{{}}"),
        ],
    )?;
    let commit = tag_commit(&String::from_utf8_lossy(&listed), tag)?;
    let source = fetch(&format!(
        "https://codeload.github.com/{REPO}/tar.gz/{commit}"
    ))?;
    let api = untar(&source, from_source)?;
    if api.is_empty() {
        return Err(format!("{REPO} has no api/ at {tag}"));
    }
    files.extend(api);
    let manifest = Manifest::of(tag, &commit, &sha256_hex(&data), &files);
    Ok((manifest, files))
}

/// Replace the folder with a pull's files and its manifest.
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
    let to = dir.join(MANIFEST);
    std::fs::write(&to, manifest.render()).map_err(|e| format!("{}: {e}", to.display()))
}
