//! A file from GitHub: a release's asset or a repository's tarball. GitHub
//! answers both with a redirect to its storage, so this is the one path here
//! that follows a redirect. The token goes only to the origin the download
//! started at: a redirect to another host, such as the storage one, is
//! followed with no credential, and the address it gives is signed for that
//! one file. An `https://` download is never led to `http://`.

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use http_body_util::BodyExt;
use hyper::Uri;
use hyper::header;

use crate::{Bytes, Full, HeaderValue, Http, Method, Request};

/// The largest file a download writes. A release tarball is tens of MB.
pub const DOWNLOAD_MAX: u64 = 1 << 30;
/// The longest one download may take, redirects and body together.
const DOWNLOAD_TIME: Duration = Duration::from_secs(15 * 60);
/// How many redirects a download follows. GitHub gives one.
const REDIRECTS_MAX: usize = 5;

/// One download: `url` with `accept`, and `token` as a bearer to `url`'s own
/// origin. `what` names it in every reason, which never holds an address a
/// redirect gave: a storage address carries its own signature.
pub struct Download<'a> {
    pub url: &'a str,
    pub accept: &'static str,
    pub token: Option<&'a str>,
    pub what: &'a str,
}

/// The scheme and the authority of `uri`, the part a credential is for.
fn origin(uri: &Uri) -> Option<(String, String)> {
    Some((uri.scheme_str()?.to_owned(), uri.authority()?.to_string()))
}

/// Where a redirect from `from` to `location` leads: an absolute address,
/// or a path on the same origin. An `https://` download led anywhere but
/// `https://` is refused.
fn next(from: &Uri, location: &str) -> Result<Uri, &'static str> {
    let to = if location.starts_with('/') && !location.starts_with("//") {
        let (scheme, authority) = origin(from).ok_or("a redirect from no origin")?;
        format!("{scheme}://{authority}{location}")
    } else {
        location.to_owned()
    };
    let to: Uri = to.parse().map_err(|_| "a redirect to a bad address")?;
    match (from.scheme_str(), to.scheme_str()) {
        (_, Some("https")) => Ok(to),
        (Some("http"), Some("http")) => Ok(to),
        (Some("https"), Some("http")) => Err("a redirect from https to http"),
        _ => Err("a redirect to an address that is not http"),
    }
}

impl Http {
    /// Downloads `d` into the file `to`, following GitHub's redirect, and
    /// gives how many bytes it wrote. The body goes to `to` with `.part`
    /// added and is renamed to `to` once whole, so a download that fails
    /// leaves no file that looks finished. At most [`DOWNLOAD_MAX`] bytes,
    /// within 15 minutes.
    pub async fn download(&self, d: &Download<'_>, to: &Path) -> Result<u64, String> {
        let what = d.what;
        let part = {
            let mut p = to.as_os_str().to_owned();
            p.push(".part");
            std::path::PathBuf::from(p)
        };
        let got = tokio::time::timeout(DOWNLOAD_TIME, self.fetch(d, &part)).await;
        let got = match got {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
            Err(_) => {
                let _ = std::fs::remove_file(&part);
                return Err(format!(
                    "{what}: not downloaded within {} minutes",
                    DOWNLOAD_TIME.as_secs() / 60
                ));
            }
        };
        std::fs::rename(&part, to).map_err(|e| format!("{what}: {}: {e}", to.display()))?;
        Ok(got)
    }

    async fn fetch(&self, d: &Download<'_>, part: &Path) -> Result<u64, String> {
        let what = d.what;
        let first: Uri = d
            .url
            .parse()
            .map_err(|_| format!("{what}: not an address"))?;
        let home = origin(&first).ok_or_else(|| format!("{what}: not an address"))?;
        let mut at = first;
        for _ in 0..=REDIRECTS_MAX {
            let mut req = self.request(Method::GET, &at.to_string(), d.accept);
            if let Some(t) = d.token
                && origin(&at).as_ref() == Some(&home)
            {
                let mut auth = HeaderValue::from_str(&format!("Bearer {t}"))
                    .map_err(|_| format!("{what}: the token is not a header value"))?;
                auth.set_sensitive(true);
                req = req
                    .header(header::AUTHORIZATION, auth)
                    .header("x-github-api-version", "2022-11-28");
            }
            let req: Request<Full<Bytes>> = req
                .body(Full::new(Bytes::new()))
                .map_err(|_| format!("{what}: the request could not be made"))?;
            let res = self
                .http
                .request(req)
                .await
                .map_err(|_| format!("{what}: GitHub could not be reached"))?;
            match res.status().as_u16() {
                200 => return write_body(res.into_body(), part, what).await,
                301 | 302 | 303 | 307 | 308 => {
                    let location = res
                        .headers()
                        .get(header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .ok_or_else(|| format!("{what}: a redirect with no address"))?;
                    at = next(&at, location).map_err(|e| format!("{what}: {e}"))?;
                }
                status => return Err(format!("{what}: GitHub answered {status}")),
            }
        }
        Err(format!("{what}: more than {REDIRECTS_MAX} redirects"))
    }
}

/// `body` into the file `part`, as it comes, bounded by [`DOWNLOAD_MAX`].
async fn write_body(
    mut body: hyper::body::Incoming,
    part: &Path,
    what: &str,
) -> Result<u64, String> {
    let file_error = |e: std::io::Error| format!("{what}: {}: {e}", part.display());
    let mut f = std::fs::File::create(part).map_err(file_error)?;
    let mut written: u64 = 0;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| format!("{what}: the download broke off"))?;
        if let Ok(data) = frame.into_data() {
            written = written.saturating_add(data.len() as u64);
            if written > DOWNLOAD_MAX {
                return Err(format!("{what}: larger than {} MiB", DOWNLOAD_MAX >> 20));
            }
            f.write_all(&data).map_err(file_error)?;
        }
    }
    f.sync_all().map_err(file_error)?;
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(s: &str) -> Uri {
        s.parse().unwrap()
    }

    #[test]
    fn a_redirect_to_a_path_stays_on_the_origin() {
        let to = next(&uri("https://api.github.com/a"), "/b?c=d").unwrap();
        assert_eq!(to.to_string(), "https://api.github.com/b?c=d");
    }

    #[test]
    fn a_redirect_to_another_host_is_followed() {
        let to = next(
            &uri("https://api.github.com/a"),
            "https://release-assets.githubusercontent.com/x",
        )
        .unwrap();
        assert_ne!(origin(&to), origin(&uri("https://api.github.com/a")));
    }

    #[test]
    fn https_is_never_led_to_http() {
        assert!(next(&uri("https://api.github.com/a"), "http://storage.test/x").is_err());
        assert!(next(&uri("https://api.github.com/a"), "ftp://storage.test/x").is_err());
        assert!(next(&uri("https://api.github.com/a"), "//storage.test/x").is_err());
    }

    #[test]
    fn the_port_is_part_of_the_origin() {
        assert_ne!(
            origin(&uri("http://127.0.0.1:1/a")),
            origin(&uri("http://127.0.0.1:2/a"))
        );
    }
}
