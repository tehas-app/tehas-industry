//! Industry's releases where anyone downloads them, with no credential
//! (tehas-industry#1824). The release workflow copies each release's files
//! to object storage that reads publicly and lists nothing:
//! `<root>/<tag>/<file>`, and `<root>/latest`, one line naming the newest
//! stable tag. `industry upgrade` and `industry bootstrap` read them there,
//! so no industry's App needs an installation on industry's own repository.
//!
//! Who may download does not keep a release whole: its signature does.
//! Each tarball is checked with the key compiled into this program, and the
//! trusted comment names its tag, so a `latest` that names another tag
//! leads only to that tag's own signed files, which `upgrade` refuses when
//! they are not newer.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use crate::create::Runner;

/// Where industry's releases are downloaded from: object storage, public
/// read and listing off. No trailing slash.
pub const ROOT: &str = "https://idfq4.upcloudobjects.com/tehas-releases/tehas-industry";

/// The file under [`ROOT`] that names the newest stable release.
pub const LATEST: &str = "latest";

/// The most bytes a release file may be; it is held in memory whole.
pub const FILE_MAX: u64 = 1 << 30;

/// The most bytes `latest` may be.
const LATEST_MAX: u64 = 64;

/// How long one file may take.
pub const FILE_TIME: Duration = Duration::from_secs(15 * 60);

/// The URL of `file` of release `tag` under `root`.
pub fn url(root: &str, tag: &str, file: &str) -> String {
    format!("{root}/{tag}/{file}")
}

/// A stable release's tag, `vX.Y.Z`, its numbers with no leading zero.
fn is_stable_tag(tag: &str) -> bool {
    let Some(rest) = tag.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = rest.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit())
                && (p.len() == 1 || !p.starts_with('0'))
        })
}

/// A release tag: stable, or a pre-release `-alpha.N`, `-beta.N`, `-rc.N`.
/// It becomes a path in a URL, so nothing else is taken.
fn is_tag(tag: &str) -> bool {
    let (base, pre) = tag.split_once('-').unwrap_or((tag, ""));
    if !is_stable_tag(base) {
        return false;
    }
    if pre.is_empty() {
        return !tag.ends_with('-');
    }
    let Some((kind, n)) = pre.split_once('.') else {
        return false;
    };
    matches!(kind, "alpha" | "beta" | "rc")
        && !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
        && (n.len() == 1 || !n.starts_with('0'))
}

/// The tag `latest` names: one stable tag, alone on its line. Anything
/// else is refused, never read loosely.
pub fn read_latest(body: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(body).map_err(|_| "latest is not text".to_owned())?;
    let tag = text.strip_suffix('\n').unwrap_or(text);
    if !is_stable_tag(tag) {
        return Err(format!("latest names {tag:?}, not a stable release tag"));
    }
    Ok(tag.to_owned())
}

/// The newest stable release, read from `latest` under the runner's root.
pub fn latest<R: Runner + ?Sized>(r: &R) -> Result<String, String> {
    let at = format!("{}/{LATEST}", r.downloads_root());
    match r.fetch(&at, LATEST_MAX, Duration::from_secs(60))? {
        Some(body) => read_latest(&body),
        None => Err(format!("{at}: not found")),
    }
}

/// The files `names` of release `tag`, each into `dir` under its own name.
/// `dir` is made when it is not there. A name that is no file name, or a
/// tag that is no release tag, stops it before any read, and a file the
/// release lacks before any write. Each file is written to `<name>.part` and renamed once whole, so a download cut short
/// never leaves a file that looks finished.
pub fn download<R: Runner + ?Sized>(
    r: &R,
    tag: &str,
    names: &[String],
    dir: &Path,
) -> Result<(), String> {
    if !is_tag(tag) {
        return Err(format!("{tag:?} is not a release tag"));
    }
    for n in names {
        if n.is_empty()
            || n == "."
            || n == ".."
            || !n
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(format!("{n:?} is not a file name"));
        }
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let root = r.downloads_root();
    // Every file is read before any is written, so a release missing one
    // leaves nothing behind.
    let mut bodies = Vec::with_capacity(names.len());
    for n in names {
        let at = url(&root, tag, n);
        let body = r
            .fetch(&at, FILE_MAX, FILE_TIME)?
            .ok_or_else(|| format!("the release {tag} has no {n}"))?;
        bodies.push((n, body));
    }
    for (n, body) in bodies {
        write_whole(&dir.join(n), &body)?;
    }
    Ok(())
}

fn write_whole(path: &Path, body: &[u8]) -> Result<(), String> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = std::path::PathBuf::from(part);
    let wrote = (|| {
        let mut f = std::fs::File::create(&part)?;
        f.write_all(body)?;
        f.sync_all()?;
        std::fs::rename(&part, path)
    })();
    wrote.map_err(|e| {
        let _ = std::fs::remove_file(&part);
        format!("{}: {e}", part.display())
    })
}

/// GET `url` over TLS with no credential and no redirect followed: its
/// body when the answer is 200, None when it is 404 (object storage says
/// 403 for a missing object when listing is off, so 403 is None too), held
/// to `limit` bytes and `within` in time. What `Runner::fetch` does unless
/// a test gives its own. The GET runs on a thread and a runtime of its own
/// (`github_client::blocking`): the CLI is `#[tokio::main]`, and a runtime
/// built while another is current panics, which stopped `industry upgrade`
/// at its download step (1.0.2).
pub fn fetch(url: &str, limit: u64, within: Duration) -> Result<Option<Vec<u8>>, String> {
    github_client::blocking(async {
        match tokio::time::timeout(within, get(url, limit)).await {
            Ok(got) => got,
            Err(_) => Err(format!("{url}: no answer within {}s", within.as_secs())),
        }
    })
    .ok_or_else(|| format!("{url}: the fetch thread gave no answer"))?
}

async fn get(url: &str, limit: u64) -> Result<Option<Vec<u8>>, String> {
    use http_body_util::{BodyExt, Empty, Limited};
    use hyper::body::Bytes;

    let client = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .build::<_, Empty<Bytes>>(web_kit::https_only());
    let req = hyper::Request::get(url)
        .header(hyper::header::USER_AGENT, crate::github::AGENT)
        .body(Empty::new())
        .map_err(|e| format!("{url}: {e}"))?;
    let answer = client
        .request(req)
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    match answer.status().as_u16() {
        200 => {}
        403 | 404 => return Ok(None),
        s => return Err(format!("{url}: answered {s}")),
    }
    let most = usize::try_from(limit).unwrap_or(usize::MAX);
    let body = Limited::new(answer.into_body(), most)
        .collect()
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    Ok(Some(body.to_bytes().to_vec()))
}
