//! The two questions about a planned release that only GitHub can answer:
//! is the tag the latest release, or a pre-release newer than it, and does
//! its release carry the files the host would install. Both are reads of GitHub's API through
//! `github-client`. Nothing is downloaded: a check that fetched the tarball
//! would become the thing it reports on.
//!
//! The names below are copies of `industry::layout::release`, so this crate
//! does not depend on `industry`. The tests pin each copy against the
//! original.

use github_client::Http;
use github_client::releases::Releases;

use crate::github;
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

/// A planned tag that is GitHub's latest release, or a pre-release newer
/// than it, and carries every file.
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
    /// The planned tag is not GitHub's latest release, nor a pre-release
    /// newer than it.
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
                "{planned} is not the latest release, nor a pre-release newer than it: \
                 GitHub's latest is {latest}"
            ),
            Refusal::NoAsset { tag, asset } => {
                write!(f, "the release {tag} has no {asset}")
            }
        }
    }
}

/// Industry's releases at the API root `api`, read with `token`.
fn releases<'a>(http: &'a Http, api: &'a str, token: Option<&'a str>) -> Releases<'a> {
    Releases {
        http,
        api,
        repo: REPO,
        token,
    }
}

/// The tag of GitHub's latest release and the names on `tag`'s release,
/// each read once through `github-client` with `token`. None for the names
/// when there is no release at `tag`.
fn read(
    api: &str,
    token: Option<&str>,
    tag: &str,
) -> Result<(String, Option<Vec<String>>), Refusal> {
    let latest = github::blocking(async {
        let http = Http::new(github::AGENT);
        releases(&http, api, token).latest().await
    })
    .map_err(|why| Refusal::Read {
        what: "the latest release".to_owned(),
        why,
    })?;
    if !queue::milestone::is_tag(&latest) {
        return Err(Refusal::BadLatest(latest));
    }
    let names = github::blocking(async {
        let http = Http::new(github::AGENT);
        releases(&http, api, token).files_if_any(tag).await
    })
    .map_err(|why| Refusal::Read {
        what: format!("the release {tag}"),
        why,
    })?;
    Ok((latest, names))
}

/// Whether `planned` may be rolled out while `latest` is GitHub's latest
/// release: it is that release, or a pre-release (`-beta.N`, `-rc.N`) of a
/// later one. A pre-release is never GitHub's latest, so a rollout names it;
/// one older than the latest release is as stale as any older tag.
pub fn may_roll_out(planned: &str, latest: &str) -> bool {
    if planned == latest {
        return true;
    }
    match (
        queue::milestone::Tag::parse(planned),
        queue::milestone::Tag::parse(latest),
    ) {
        (Some(p), Some(l)) => p.pre.is_some() && p > l,
        _ => false,
    }
}

/// Checks `tag` for the host whose `uname -m` is `uname_m`: the tag is
/// GitHub's latest release, or a pre-release newer than it
/// ([`may_roll_out`]), and the release carries the tarball, its hash and
/// its signature. Exactly two reads of GitHub's API, with the token
/// `gh` is signed in with here or as a stranger when it has none; the tag
/// and the architecture are refused before either is made.
pub fn check<R: Runner>(r: &R, tag: &str, uname_m: &str) -> Result<Checked, Refusal> {
    if !queue::milestone::is_tag(tag) {
        return Err(Refusal::BadTag(tag.to_owned()));
    }
    let arch = arch(uname_m).map_err(|_| Refusal::NoArch(uname_m.to_owned()))?;
    let wanted = files(tag, arch);

    let token = github::ambient_token(r);
    let (latest, names) = read(&r.github_api(), token.as_deref(), tag)?;
    // No release at the tag: nothing is on it, so its first file is the one
    // missing.
    let names = names.unwrap_or_default();
    if let Some(missing) = wanted.iter().find(|w| !names.contains(w)) {
        return Err(Refusal::NoAsset {
            tag: tag.to_owned(),
            asset: missing.clone(),
        });
    }

    if !may_roll_out(tag, &latest) {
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
