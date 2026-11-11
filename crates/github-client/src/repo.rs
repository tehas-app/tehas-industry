//! One repository read with a token, or as a stranger without one: a path
//! under `/repos/<owner>/<name>` read whole, and the repository's tarball at
//! a commit downloaded through [`Http::download`].

use std::path::Path;

use hyper::header;

use crate::download::Download;
use crate::{Bytes, Failure, Full, HeaderValue, Http, Method, split_repo};

/// One repository, at the API root `api`.
pub struct Repo<'a> {
    pub http: &'a Http,
    pub api: &'a str,
    pub repo: &'a str,
    pub token: Option<&'a str>,
}

impl Repo<'_> {
    fn root(&self) -> &str {
        self.api.trim_end_matches('/')
    }

    /// One read of `path` under the repository: its status and body. `what`
    /// names it in a reason.
    pub async fn get(&self, path: &str, what: &str) -> Result<(u16, Bytes), String> {
        split_repo(self.repo)?;
        let url = format!("{}/repos/{}{path}", self.root(), self.repo);
        let mut req = self
            .http
            .request(Method::GET, &url, "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28");
        if let Some(t) = self.token {
            let mut auth = HeaderValue::from_str(&format!("Bearer {t}"))
                .map_err(|_| format!("{what}: the token is not a header value"))?;
            auth.set_sensitive(true);
            req = req.header(header::AUTHORIZATION, auth);
        }
        let req = req
            .body(Full::new(Bytes::new()))
            .map_err(|_| format!("{what}: the request could not be made"))?;
        match self.http.exchange(req).await {
            Ok(a) => Ok((a.status, a.body)),
            Err(Failure::Unreached) => Err(format!("{what}: GitHub could not be reached")),
            Err(Failure::BrokeOff) => Err(format!("{what}: GitHub's answer could not be read")),
            Err(Failure::Late) => Err(format!("{what}: GitHub did not answer in time")),
        }
    }

    /// The repository's gzipped tarball at `commit`, into the file `to`.
    /// GitHub redirects it to its storage, which gets no token.
    pub async fn tarball(&self, commit: &str, to: &Path) -> Result<u64, String> {
        split_repo(self.repo)?;
        if commit.is_empty() || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{commit:?} is not a commit"));
        }
        let url = format!("{}/repos/{}/tarball/{commit}", self.root(), self.repo);
        let what = format!("the tarball of {} at {commit}", self.repo);
        self.http
            .download(
                &Download {
                    url: &url,
                    accept: "application/vnd.github+json",
                    token: self.token,
                    what: &what,
                },
                to,
            )
            .await
    }
}
