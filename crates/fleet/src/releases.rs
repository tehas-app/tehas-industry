//! The two questions about a planned release that only GitHub can answer:
//! is the tag the latest release, or a pre-release newer than it, and does
//! its release carry the files the host would install. Both are reads of
//! the code host port (`CodeHost::latest_release` and `release`), as the
//! operator or, with no sign-in, as a stranger. Nothing is downloaded: a
//! check that fetched the tarball would become the thing it reports on.
//!
//! The names of a release and its files are `provision::layout::release`'s.

use github_client::ports::Reach;
use provision::layout::release::{REPO, arch, files};
use tehas_ports::{Actor, Outcome, TagName};

use crate::github;
use crate::run::Runner;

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

/// Who reads for `reach`: the operator, or a stranger.
fn reader(reach: &Reach) -> Actor {
    match reach {
        Reach::Operator(_) => Actor::Operator,
        _ => Actor::Anonymous,
    }
}

/// A read that failed: `what`, and why in our words.
fn failed(what: &str, why: &str) -> Refusal {
    Refusal::Read {
        what: what.to_owned(),
        why: why.to_owned(),
    }
}

/// The tag of GitHub's latest release and the names on `tag`'s release,
/// each read in a pass of its own as `reach`. None for the names when
/// there is no published release at `tag`: a draft is none, as 1.x's read
/// by the tag never gave one.
fn read(
    r: &impl Runner,
    reach: &Reach,
    tag: &str,
) -> Result<(String, Option<Vec<String>>), Refusal> {
    let what = "the latest release";
    let by = reader(reach);
    let latest = github::pass(r, REPO, reach.clone(), move |h| {
        h.code_host(&by)?.latest_release()
    })
    .map_err(|why| failed(what, &why))?
    .map_err(|o| failed(what, o.line()))?
    .ok_or_else(|| failed(what, "GitHub has no latest release"))?;
    let latest = latest.tag.as_str().to_owned();
    if !queue::milestone::is_tag(&latest) {
        return Err(Refusal::BadLatest(latest));
    }
    let what = format!("the release {tag}");
    let name = TagName::new(tag).map_err(|_| Refusal::BadTag(tag.to_owned()))?;
    let by = reader(reach);
    let names = github::pass(r, REPO, reach.clone(), move |h| {
        match h.code_host(&by)?.release(&name) {
            Ok(release) if !release.draft => Ok(Some(
                release
                    .files
                    .iter()
                    .map(|f| f.name.as_str().to_owned())
                    .collect(),
            )),
            Ok(_) | Err(Outcome::NotFound) => Ok(None),
            Err(o) => Err(o),
        }
    })
    .map_err(|why| failed(&what, &why))?
    .map_err(|o| failed(&what, o.line()))?;
    Ok((latest, names))
}

/// Whether `planned` may be rolled out while `latest` is GitHub's latest
/// release: it is that release, or a pre-release (`-alpha.N`, `-beta.N`, `-rc.N`) of a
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
/// its signature. Exactly two reads of the code host, as the operator with
/// the token `gh` is signed in with here or as a stranger when it has
/// none; the tag and the architecture are refused before either is made.
pub fn check<R: Runner>(r: &R, tag: &str, uname_m: &str) -> Result<Checked, Refusal> {
    if !queue::milestone::is_tag(tag) {
        return Err(Refusal::BadTag(tag.to_owned()));
    }
    let arch = arch(uname_m).map_err(|_| Refusal::NoArch(uname_m.to_owned()))?;
    let wanted = files(tag, arch);

    let (latest, names) = read(r, &github::ambient(r), tag)?;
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
