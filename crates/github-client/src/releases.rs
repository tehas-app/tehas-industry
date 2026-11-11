//! A repository's releases: which tag is the latest, and a release's files
//! downloaded by name. With a token the reads and the downloads carry it to
//! the API; without one they read as a stranger does, which is enough for a
//! public repository.

use std::path::Path;

use serde_json::Value;

use crate::download::Download;
use crate::repo::Repo;
use crate::{Bytes, Http, encoded, parse};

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
        Repo {
            http: self.http,
            api: self.api,
            repo: self.repo,
            token: self.token,
        }
        .get(path, what)
        .await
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

    /// The files the release at `tag` carries: each one's name and id. None
    /// when there is no release at `tag`.
    async fn assets_if_any(&self, tag: &str) -> Result<Option<Vec<Value>>, String> {
        let what = format!("the release {tag} of {}", self.repo);
        let (status, body) = self
            .get(&format!("/releases/tags/{}", encoded(tag)), &what)
            .await?;
        if status == 404 {
            return Ok(None);
        }
        if status != 200 {
            return Err(format!("GitHub answered {status} to {what}"));
        }
        parse(&body, &what, |v| v["assets"].as_array().cloned()).map(Some)
    }

    /// The files the release at `tag` carries: each one's name and id.
    async fn assets(&self, tag: &str) -> Result<Vec<Value>, String> {
        self.assets_if_any(tag)
            .await?
            .ok_or_else(|| format!("{} has no release {tag}", self.repo))
    }

    /// The names of the files the release at `tag` carries.
    pub async fn files(&self, tag: &str) -> Result<Vec<String>, String> {
        self.files_if_any(tag)
            .await?
            .ok_or_else(|| format!("{} has no release {tag}", self.repo))
    }

    /// The names of the files the release at `tag` carries, or None when
    /// there is no release at `tag`: for a caller that words that case its
    /// own way.
    pub async fn files_if_any(&self, tag: &str) -> Result<Option<Vec<String>>, String> {
        Ok(self.assets_if_any(tag).await?.map(|assets| {
            assets
                .iter()
                .filter_map(|a| a["name"].as_str().map(str::to_owned))
                .collect()
        }))
    }

    /// The files `names` of the release at `tag`, each into `dir` under its
    /// own name. `dir` is made when it is not there. A name the release does
    /// not carry stops it before any download.
    pub async fn download(&self, tag: &str, names: &[String], dir: &Path) -> Result<(), String> {
        let assets = self.assets(tag).await?;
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
