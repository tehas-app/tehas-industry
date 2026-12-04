//! Industry's releases where anyone downloads them, with no credential
//! (tehas-industry#1824). Its names are `layout::release`'s. The release workflow copies each release's files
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

use queue::milestone::Tag;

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

/// `tag` as a release tag, written as industry writes one: `vX.Y.Z`, or a
/// pre-release of it, with nothing else. It becomes a path in a URL, so
/// the text must be the tag's own, read by `queue::milestone::Tag`.
fn release_tag(tag: &str) -> Option<Tag> {
    let t = Tag::parse(tag.strip_prefix('v')?)?;
    (format!("v{t}") == tag).then_some(t)
}

/// The tag `latest` names: one stable tag, alone on its line. Anything
/// else is refused, never read loosely.
pub fn read_latest(body: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(body).map_err(|_| "latest is not text".to_owned())?;
    let tag = text.strip_suffix('\n').unwrap_or(text);
    if !release_tag(tag).is_some_and(|t| t.pre.is_none()) {
        return Err(format!("latest names {tag:?}, not a stable release tag"));
    }
    Ok(tag.to_owned())
}

/// The newest stable release, read from `latest` under the runner's root.
pub fn latest<R: Runner + ?Sized>(r: &R) -> Result<String, String> {
    let at = format!("{}/{LATEST}", r.downloads_root());
    match r.fetch(&at, LATEST_MAX, Duration::from_secs(60))? {
        Some(body) => read_latest(&body),
        None => Err(format!("{at}: missing or refused (404 or 403)")),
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
    if release_tag(tag).is_none() {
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
        let body = r.fetch(&at, FILE_MAX, FILE_TIME)?.ok_or_else(|| {
            format!("the release {tag} has no {n}: {at} is missing or refused (404 or 403)")
        })?;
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
    // A `.part` left by a download cut short is removed, and the new one is
    // made fresh, so a symlink planted under that name is never written
    // through. The rename replaces a symlink at `path`, never follows it.
    let wrote = (|| {
        match std::fs::remove_file(&part) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&part)?;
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
/// body when the answer is 200, None when it is 404 or 403 (object storage
/// refuses a missing object with 403 when listing is off), held
/// to `limit` bytes and `within` in time. What `Runner::fetch` does unless
/// a test gives its own. The GET runs on a thread and a runtime of its own
/// (`github_client::blocking`): the CLI is `#[tokio::main]`, and a runtime
/// built while another is current panics, which stopped `industry upgrade`
/// at its download step (tehas-industry#2273 found it in 1.0.2; the copy
/// here is the same, found in 2.0.0).
pub fn fetch(url: &str, limit: u64, within: Duration) -> Result<Option<Vec<u8>>, String> {
    blocking_within(url, within, async {
        match get(url, limit).await? {
            Answer::Body(b) => Ok(Some(b)),
            Answer::Missing => Ok(None),
            Answer::Elsewhere(s, _) => Err(format!("{url}: answered {s}")),
        }
    })
}

/// The most redirects [`fetch_following`] follows for one file.
const REDIRECTS_MAX: usize = 5;

/// [`fetch`], following up to [`REDIRECTS_MAX`] redirects, each to an
/// `https` URL or a path on the same site: for a file whose bytes the
/// caller checks against a SHA-256 this program pins, so the site that
/// serves them decides nothing that is kept. A release on GitHub and a
/// model on Hugging Face answer each file with a redirect to their
/// storage. `within` bounds the whole, redirects and all. What
/// `Runner::fetch_pinned` does unless a test gives its own.
pub fn fetch_following(url: &str, limit: u64, within: Duration) -> Result<Option<Vec<u8>>, String> {
    blocking_within(url, within, async {
        let mut at = url.to_owned();
        for _ in 0..=REDIRECTS_MAX {
            match get(&at, limit).await? {
                Answer::Body(b) => return Ok(Some(b)),
                Answer::Missing => return Ok(None),
                Answer::Elsewhere(s @ (301 | 302 | 303 | 307 | 308), to) => {
                    at = next_url(&at, to.as_deref())
                        .map_err(|why| format!("{at}: answered {s}, {why}"))?;
                }
                Answer::Elsewhere(s, _) => return Err(format!("{at}: answered {s}")),
            }
        }
        Err(format!(
            "{url}: more than {REDIRECTS_MAX} redirects before the file"
        ))
    })
}

/// Where a redirect from `from` to `location` leads: an `https` URL as it
/// is, or a path on `from`'s own site. Anything else is refused.
pub(crate) fn next_url(from: &str, location: Option<&str>) -> Result<String, String> {
    let to = location.ok_or("with no Location")?;
    if to.starts_with("https://") {
        return Ok(to.to_owned());
    }
    if to.starts_with('/') && !to.starts_with("//") {
        let rest = from
            .strip_prefix("https://")
            .ok_or("from a URL that is not https")?;
        let site = rest.split('/').next().unwrap_or(rest);
        return Ok(format!("https://{site}{to}"));
    }
    Err(format!("to {to:?}, which is not https"))
}

/// `work` on a thread and a runtime of its own, ended at `within`.
fn blocking_within<F>(url: &str, within: Duration, work: F) -> Result<Option<Vec<u8>>, String>
where
    F: std::future::Future<Output = Result<Option<Vec<u8>>, String>> + Send,
{
    let shown = url.to_owned();
    github_client::blocking(async move {
        match tokio::time::timeout(within, work).await {
            Ok(got) => got,
            Err(_) => Err(format!("{shown}: no answer within {}s", within.as_secs())),
        }
    })
    .ok_or_else(|| format!("{url}: the fetch thread gave no answer"))?
}

/// What one GET answered.
enum Answer {
    Body(Vec<u8>),
    /// 404 or 403.
    Missing,
    /// Any other status, and the Location it named, if any.
    Elsewhere(u16, Option<String>),
}

async fn get(url: &str, limit: u64) -> Result<Answer, String> {
    use http_body_util::{BodyExt, Empty, Limited};
    use hyper::body::Bytes;

    let client = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .build::<_, Empty<Bytes>>(net::https_only());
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
        403 | 404 => return Ok(Answer::Missing),
        s => {
            let to = answer
                .headers()
                .get(hyper::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            return Ok(Answer::Elsewhere(s, to));
        }
    }
    let most = usize::try_from(limit).unwrap_or(usize::MAX);
    let body = Limited::new(answer.into_body(), most)
        .collect()
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    Ok(Answer::Body(body.to_bytes().to_vec()))
}

#[cfg(test)]
mod tests {
    use super::next_url;

    #[test]
    fn a_redirect_leads_to_https_or_a_path_on_the_same_site() {
        let from = "https://huggingface.co/BAAI/m/resolve/r/tokenizer.json";
        assert_eq!(
            next_url(from, Some("https://cdn.example/x?y=1")).unwrap(),
            "https://cdn.example/x?y=1"
        );
        assert_eq!(
            next_url(from, Some("/api/resolve-cache/x?y=1")).unwrap(),
            "https://huggingface.co/api/resolve-cache/x?y=1"
        );
        for bad in [
            None,
            Some("http://cdn.example/x"),
            Some("//cdn.example/x"),
            Some("x"),
            Some("file:///etc/passwd"),
        ] {
            assert!(next_url(from, bad).is_err(), "{bad:?}");
        }
        assert!(next_url("http://site/x", Some("/y")).is_err());
    }
}
