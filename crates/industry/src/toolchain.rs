//! The tools the workshop's container runs, at the versions the factory pins
//! them: node, bun, pi and pi-rukas, read from the factory's
//! `host/versions.env` that `cargo xtask tehas pull` vendors. A new factory
//! tag moves them with no edit here.
//!
//! node and bun are downloaded, not the distro's, and checked by their
//! sha256: the image's node is whatever version it has, and pi-rukas's
//! installer takes bun when it finds it. The factory names checksums for
//! linux x86_64 only, so that is the one architecture the container can be
//! made on.

use settings::envfile::value_of;

/// The factory's versions.env at the vendored tag.
pub const VENDORED: &str = include_str!("../../../vendor/tehas/host/versions.env");

/// The architecture the factory's checksums are for, as Rust names it.
const ARCH: &str = "x86_64";

/// What the container installs, all of it checked for shape before use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toolchain {
    pub node: String,
    node_sha256: String,
    pub bun: String,
    bun_sha256: String,
    pub pi: String,
    pub rukas_repo: String,
    pub rukas_follow: Follow,
}

/// Which pi-rukas commit to take, as the factory's `PI_RUKAS_FOLLOW` says.
/// A tehas checkout follows a line; a tehas release from v1.1.0 ends its
/// versions.env with the commit that line resolved to when it was packed,
/// and the last line wins. Factories on tehas 1.0.x still send the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Follow {
    /// `release` or `release:<line>`: the newest vX.Y.Z tag, of that line
    /// when one is named (`0` or `0.14`).
    Release(Option<String>),
    /// `commit:<40 lower-case hex>`: that commit, with no tag lookup.
    Commit(String),
}

/// The toolchain of the vendored versions.env.
pub fn vendored() -> Result<Toolchain, String> {
    parse(VENDORED).map_err(|e| format!("vendor/tehas/host/versions.env: {e}"))
}

/// The toolchain named in the text of a versions.env. A missing or
/// misshapen value is an error, never a default.
pub fn parse(text: &str) -> Result<Toolchain, String> {
    let get = |key: &str| -> Result<String, String> {
        value_of(text, key)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("no {key}"))
    };
    let version = |key: &str| -> Result<String, String> {
        let v = get(key)?;
        three(&v)
            .map(|_| v.clone())
            .ok_or_else(|| format!("{key}={v} is not a version x.y.z"))
    };
    let sha = |key: &str| -> Result<String, String> {
        let v = get(key)?;
        hex(&v, 64)
            .then(|| v.clone())
            .ok_or_else(|| format!("{key} is not a sha256"))
    };
    let rukas_repo = get("PI_RUKAS_REPO")?;
    if !rukas_repo.starts_with("https://") || rukas_repo.contains(char::is_whitespace) {
        return Err(format!("PI_RUKAS_REPO={rukas_repo} is not an https URL"));
    }
    let follow = get("PI_RUKAS_FOLLOW")?;
    let rukas_follow = follow_of(&follow).ok_or_else(|| {
        format!(
            "PI_RUKAS_FOLLOW={follow}: industry follows release, release:<line> \
             or commit:<40 lower-case hex>"
        )
    })?;
    Ok(Toolchain {
        node: version("NODE_VERSION")?,
        node_sha256: sha("NODE_SHA256")?,
        bun: version("BUN_VERSION")?,
        bun_sha256: sha("BUN_SHA256")?,
        pi: version("PI_VERSION")?,
        rukas_repo,
        rukas_follow,
    })
}

impl Toolchain {
    /// node's tarball and its sha256 for an architecture as Rust names it.
    /// The factory pins the sha256 of the `.tar.xz`, so that is the one
    /// fetched: the `.tar.gz` has another checksum and never passes.
    pub fn node_tarball(&self, arch: &str) -> Option<(String, String)> {
        let v = &self.node;
        (arch == ARCH).then(|| {
            (
                format!("https://nodejs.org/dist/v{v}/node-v{v}-linux-x64.tar.xz"),
                self.node_sha256.clone(),
            )
        })
    }

    /// bun's zip and its sha256 for an architecture as Rust names it.
    pub fn bun_zip(&self, arch: &str) -> Option<(String, String)> {
        let v = &self.bun;
        (arch == ARCH).then(|| {
            (
                format!(
                    "https://github.com/oven-sh/bun/releases/download/bun-v{v}/bun-linux-x64.zip"
                ),
                self.bun_sha256.clone(),
            )
        })
    }

    /// Whether `git ls-remote --tags` of pi-rukas is needed to find the
    /// commit to take.
    pub fn rukas_needs_tags(&self) -> bool {
        matches!(self.rukas_follow, Follow::Release(_))
    }

    /// The pi-rukas commit to take, and what it is ("release v0.14.50" or
    /// "pinned"), from the lines of `git ls-remote --tags` of its repository.
    /// `None` when no tag answers or a tag names two commits.
    pub fn rukas_target(&self, refs: &str) -> Option<(String, String)> {
        match &self.rukas_follow {
            Follow::Commit(c) => Some((c.clone(), "pinned".to_owned())),
            Follow::Release(line) => release(refs, line.as_deref()),
        }
    }
}

fn follow_of(follow: &str) -> Option<Follow> {
    if follow == "release" {
        return Some(Follow::Release(None));
    }
    if let Some(line) = follow.strip_prefix("release:") {
        let mut parts = line.split('.');
        let major = parts.next().is_some_and(digits);
        let minor = parts.next().is_none_or(digits);
        return (major && minor && parts.next().is_none())
            .then(|| Follow::Release(Some(line.to_owned())));
    }
    let commit = follow.strip_prefix("commit:")?;
    commit_id(commit).then(|| Follow::Commit(commit.to_owned()))
}

/// A full commit id as git prints it, as tehas's `grammar::commit_id`
/// reads one: an upper-case or short id is refused there too.
fn commit_id(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn digits(s: &str) -> bool {
    (1..=6).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The three numbers of `x.y.z` and nothing else.
pub fn three(s: &str) -> Option<[u64; 3]> {
    let mut parts = s.split('.');
    let mut out = [0; 3];
    for o in &mut out {
        let p = parts.next().filter(|p| digits(p))?;
        *o = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

/// The newest vX.Y.Z tag in `git ls-remote --tags` lines, of `line` when
/// one is named, and the commit it points at. A tag with a suffix, such as
/// v1.0.0-rc1, is not a release.
fn release(refs: &str, line: Option<&str>) -> Option<(String, String)> {
    let fields: Vec<(&str, &str)> = refs
        .lines()
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            Some((f.next()?, f.next()?))
        })
        .collect();
    let prefix = line.map(|l| format!("v{l}."));
    let newest = fields
        .iter()
        .filter_map(|(_, name)| name.strip_prefix("refs/tags/"))
        .filter(|tag| prefix.as_ref().is_none_or(|p| tag.starts_with(p.as_str())))
        .filter_map(|tag| Some((three(tag.strip_prefix('v')?)?, tag)))
        .max()?
        .1;
    let of = |name: &str| -> Vec<&str> {
        fields
            .iter()
            .filter(|(_, n)| *n == name)
            .map(|(c, _)| *c)
            .collect()
    };
    let name = format!("refs/tags/{newest}");
    // An annotated tag is listed twice, and its ^{} line is the commit.
    let peeled = of(&format!("{name}^{{}}"));
    let commits = if peeled.is_empty() { of(&name) } else { peeled };
    match commits[..] {
        [c] if commit_id(c) => Some((c.to_owned(), format!("release {newest}"))),
        _ => None,
    }
}
