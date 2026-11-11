//! A repository's releases: which tag is the latest, and a release's files
//! downloaded by name. With a token the reads and the downloads carry it to
//! the API; without one they read as a stranger does, which is enough for a
//! public repository.

use std::path::Path;

use hyper::header;

use crate::download::Download;
use crate::{Bytes, Failure, Full, HeaderValue, Http, Method, encoded, parse, split_repo};

/// One repository's releases, at the API root `api`.
pub struct Releases<'a> {
    pub http: &'a Http,
    pub api: &'a str,
    pub repo: &'a str,
    pub token: Option<&'a str>,
}

impl Releases<'_> {
    fn root(&self) -> &str {
        self.api.trim_end_matches('/')
    }

    /// One read of `path` under the repository: its status and body.
    async fn get(&self, path: &str, what: &str) -> Result<(u16, Bytes), String> {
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

    /// The tag of the latest release.
    pub async fn latest(&self) -> Result<String, String> {
        let what = format!("the latest release of {}", self.repo);
        let (status, body) = self.get("/releases/latest", &what).await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to {what}"));
        }
        parse(&body, &what, |v| v["tag_name"].as_str().map(str::to_owned))
    }

    /// The files `names` of the release at `tag`, each into `dir` under its
    /// own name. `dir` is made when it is not there. A name the release does
    /// not carry stops it before any download.
    pub async fn download(&self, tag: &str, names: &[String], dir: &Path) -> Result<(), String> {
        let what = format!("the release {tag} of {}", self.repo);
        let (status, body) = self
            .get(&format!("/releases/tags/{}", encoded(tag)), &what)
            .await?;
        if status == 404 {
            return Err(format!("{} has no release {tag}", self.repo));
        }
        if status != 200 {
            return Err(format!("GitHub answered {status} to {what}"));
        }
        let assets = parse(&body, &what, |v| v["assets"].as_array().cloned())?;
        let mut ids = Vec::with_capacity(names.len());
        for name in names {
            // The name becomes a file in `dir`, so it may not leave it.
            if name.is_empty() || name.contains('/') || name == "." || name == ".." {
                return Err(format!("{name:?} is not a file name"));
            }
            let id = assets
                .iter()
                .find(|a| a["name"].as_str() == Some(name))
                .and_then(|a| a["id"].as_u64())
                .ok_or_else(|| format!("the release {tag} has no {name}"))?;
            ids.push((name, id));
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (name, id) in ids {
            // The address is made here, not taken from the answer, so the
            // token only goes where this program sends it.
            let url = format!("{}/repos/{}/releases/assets/{id}", self.root(), self.repo);
            let what = format!("{name} of the release {tag}");
            self.http
                .download(
                    &Download {
                        url: &url,
                        accept: "application/octet-stream",
                        token: self.token,
                        what: &what,
                    },
                    &dir.join(name),
                )
                .await?;
        }
        Ok(())
    }
}
