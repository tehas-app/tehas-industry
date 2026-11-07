//! The two questions about a planned release that only GitHub can answer:
//! is the tag the latest release, and does its release carry the files the
//! host would install. Both are reads. Nothing is downloaded: a check that
//! fetched the tarball would become the thing it reports on.
//!
//! The names below are copies of `industry::host::release`, so this crate
//! does not depend on `industry`. The tests pin each copy against the
//! original.

use crate::run::Runner;

/// Where industry's releases are.
pub const REPO: &str = "tehas-app/tehas-industry";

/// `uname -m` as a release's architecture.
pub fn arch(uname_m: &str) -> Result<&'static str, String> {
    match uname_m.trim() {
        "x86_64" | "amd64" => Ok("x86_64"),
        "aarch64" | "arm64" => Ok("aarch64"),
        other => Err(format!("no release is built for {other}")),
    }
}

/// The tarball of a tag for an architecture.
pub fn tarball(tag: &str, arch: &str) -> String {
    format!("industry-{tag}-linux-{arch}.tar.gz")
}

/// The tarball, its hash and its signature.
pub fn files(tag: &str, arch: &str) -> [String; 3] {
    let t = tarball(tag, arch);
    [t.clone(), format!("{t}.sha256"), format!("{t}.minisig")]
}

/// A planned tag that is GitHub's latest release and carries every file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub tag: String,
    /// GitHub's latest tag, the one the planned tag was compared against.
    pub latest: String,
    /// The names found on the release, in the order `files` gives them.
    pub files: [String; 3],
}

/// Why a planned release is blocked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The planned tag is not a release tag. No read was made.
    BadTag(String),
    /// No release is built for this architecture. No read was made.
    NoArch(String),
    /// A read failed, so nothing was verified.
    Read { what: String, why: String },
    /// GitHub answered with something that is not a release tag.
    BadLatest(String),
    /// The planned tag is not GitHub's latest release.
    NotLatest { planned: String, latest: String },
    /// The planned tag's release lacks this file, or there is no release.
    NoAsset { tag: String, asset: String },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::BadTag(t) => write!(f, "{t:?} is not a release tag"),
            Refusal::NoArch(a) => write!(f, "no release is built for {a:?}"),
            Refusal::Read { what, why } => write!(f, "reading {what} failed: {why}"),
            Refusal::BadLatest(t) => {
                write!(f, "GitHub's latest release is {t:?}, not a release tag")
            }
            Refusal::NotLatest { planned, latest } => write!(
                f,
                "{planned} is not the latest release: GitHub's latest is {latest}"
            ),
            Refusal::NoAsset { tag, asset } => {
                write!(f, "the release {tag} has no {asset}")
            }
        }
    }
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

/// The read of GitHub's latest tag.
pub fn latest_read() -> Vec<String> {
    args(&[
        "release", "view", "-R", REPO, "--json", "tagName", "-q", ".tagName",
    ])
}

/// The read of the names of the files on `tag`'s release.
pub fn assets_read(tag: &str) -> Vec<String> {
    args(&[
        "release",
        "view",
        tag,
        "-R",
        REPO,
        "--json",
        "assets",
        "-q",
        ".assets[].name",
    ])
}

/// Checks `tag` for the host whose `uname -m` is `uname_m`: the tag is
/// GitHub's latest release and the release carries the tarball, its hash
/// and its signature. Exactly two reads, both `gh release view`; the tag
/// and the architecture are refused before either is made.
pub fn check<R: Runner>(r: &R, tag: &str, uname_m: &str) -> Result<Checked, Refusal> {
    if !settings::is_tag(tag) {
        return Err(Refusal::BadTag(tag.to_owned()));
    }
    let arch = arch(uname_m).map_err(|_| Refusal::NoArch(uname_m.to_owned()))?;
    let wanted = files(tag, arch);

    let o = r.ask("gh", &latest_read()).map_err(|e| Refusal::Read {
        what: "the latest release".to_owned(),
        why: e.to_string(),
    })?;
    if !o.ok() {
        return Err(Refusal::Read {
            what: "the latest release".to_owned(),
            why: o.failure(),
        });
    }
    let latest = String::from_utf8_lossy(&o.stdout).trim().to_owned();
    if !settings::is_tag(&latest) {
        return Err(Refusal::BadLatest(latest));
    }

    let o = r.ask("gh", &assets_read(tag)).map_err(|e| Refusal::Read {
        what: format!("the release {tag}"),
        why: e.to_string(),
    })?;
    // `gh release view` exits non-zero for a tag with no release: nothing
    // is on it, so its first file is the one missing.
    let names = if o.ok() {
        String::from_utf8_lossy(&o.stdout).into_owned()
    } else {
        String::new()
    };
    let names: Vec<&str> = names.lines().map(str::trim).collect();
    if let Some(missing) = wanted.iter().find(|w| !names.contains(&w.as_str())) {
        return Err(Refusal::NoAsset {
            tag: tag.to_owned(),
            asset: missing.clone(),
        });
    }

    if latest != tag {
        return Err(Refusal::NotLatest {
            planned: tag.to_owned(),
            latest,
        });
    }
    Ok(Checked {
        tag: tag.to_owned(),
        latest,
        files: wanted,
    })
}
