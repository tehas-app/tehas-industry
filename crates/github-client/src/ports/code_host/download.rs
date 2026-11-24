//! `CodeHost::download` and `archive` on GitHub (I4, slice 22a): a release
//! file and the tarball at a commit, each into the caller's writer within
//! a size limit and the pass's deadline.
//!
//! GitHub answers both with a redirect to its storage. The hops follow the
//! wire's rule (`wire::hop`): the actor's credential goes only to the
//! origin the download started at, the API's; `https` is never led to
//! `http`; past `REDIRECTS_MAX` hops, or on a hop not followed, the answer
//! is `Unread(Malformed)`. A hop to another host goes with no credential,
//! is not counted against GitHub's budget, which it does not spend, and
//! its answer is read in its own terms (`elsewhere`).
//!
//! The body is read whole before any of it is written, so a body past the
//! limit (`Unread(TooLarge)`) or one cut off leaves the writer as it was.
//! It is held in memory, so the limit is also what a download may cost
//! there; a caller picks it with that in mind. The limit is the file's:
//! a redirect's or a refusal's body is held to the API's own bound, so a
//! 404 past a small limit is still `NotFound`.

use tehas_ports::{CommitId, FileName, Outcome, Passing, Sent, TagName, Unread};

use super::super::outcome;
use super::super::pools::Asked;
use super::super::site::Handle;
use super::super::wire::{Ask, REDIRECTS_MAX, hop};
use crate::{Answer, Bytes, Method, encoded};

/// What a release file is asked as: its bytes, not GitHub's JSON of it.
const BYTES: &str = "application/octet-stream";

/// The path of release file `id`.
pub(crate) fn asset_path(owner: &str, name: &str, id: u64) -> String {
    format!("/repos/{owner}/{name}/releases/assets/{id}")
}

/// The path of the tarball at commit `at`.
pub(crate) fn tarball_path(owner: &str, name: &str, at: &CommitId) -> String {
    format!("/repos/{owner}/{name}/tarball/{}", encoded(at.as_str()))
}

fn malformed() -> Outcome {
    Outcome::Unread(Unread::Malformed)
}

/// A redirect's target, if `answer` is a redirect; one with no target is
/// no answer to read.
fn redirected_to(answer: &Answer) -> Result<Option<String>, Outcome> {
    if !matches!(answer.status, 301 | 302 | 303 | 307 | 308) {
        return Ok(None);
    }
    let location = answer
        .headers
        .get("location")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(malformed)?;
    Ok(Some(location.to_owned()))
}

/// A storage host's answer as an outcome, in its own terms: it never saw
/// our credential and spends none of GitHub's budget, so its refusal is
/// `Forbidden`, never `SignedOut`, and its limit passes, never `Spent`.
fn elsewhere(answer: &Answer) -> Result<(), Outcome> {
    match answer.status {
        200..=299 => Ok(()),
        401 | 403 => Err(Outcome::Forbidden),
        404 | 410 => Err(Outcome::NotFound),
        429 | 500..=599 => Err(Outcome::Unavailable {
            why: Passing::Server,
            sent: Sent::Maybe,
        }),
        _ => Err(malformed()),
    }
}

/// One request of a download: `path` asked for `accept`, its body held to
/// `limit`.
fn download_ask(path: String, accept: Option<&'static str>, limit: u64) -> Ask {
    let mut ask = Ask::new(Method::GET, path);
    ask.accept = accept;
    ask.limit = Some(limit);
    ask
}

impl Handle {
    /// The release of `tag`, a draft too, read as `release` reads it, then
    /// its file `file`. No release of the tag, or no such file in it, is
    /// `NotFound`; a file GitHub says is past `limit` is `Unread(TooLarge)`
    /// with no download.
    pub(super) fn download_of(
        &mut self,
        tag: &TagName,
        file: &FileName,
        limit: u64,
    ) -> Result<Bytes, Outcome> {
        let release = self.rest_release_of_tag(tag)?.ok_or(Outcome::NotFound)?;
        let asset = release
            .assets
            .iter()
            .find(|a| a.name == file.as_str())
            .ok_or(Outcome::NotFound)?;
        if asset.size > limit {
            return Err(Outcome::Unread(Unread::TooLarge));
        }
        let id = asset.id.ok_or_else(malformed)?;
        let size = asset.size;
        let path = asset_path(&self.shared.owner, &self.shared.name, id);
        let bytes = self.fetched(path, Some(BYTES), limit)?;
        // Fewer or more bytes than GitHub said: cut off, or not that file.
        if bytes.len() as u64 != size {
            return Err(malformed());
        }
        Ok(bytes)
    }

    /// The tarball at `at`. A commit the project lacks is `NotFound`.
    pub(super) fn archive_of(&mut self, at: &CommitId, limit: u64) -> Result<Bytes, Outcome> {
        let path = tarball_path(&self.shared.owner, &self.shared.name, at);
        self.fetched(path, None, limit)
    }

    /// GET `path` under the API root as the handle's actor, then each
    /// redirect it is led on by the wire's rule, up to `REDIRECTS_MAX`:
    /// the body of the first answer that is not a redirect, held to
    /// `limit`.
    fn fetched(
        &mut self,
        path: String,
        accept: Option<&'static str>,
        limit: u64,
    ) -> Result<Bytes, Outcome> {
        let api = self.api_root();
        let start = format!("{api}{path}");
        let mut at = start.clone();
        let mut ask = download_ask(path, accept, limit);
        let mut ours = true;
        for _ in 0..=REDIRECTS_MAX {
            let answer = if ours {
                self.send_as_actor(Asked::Read, ask)?
            } else {
                self.send_elsewhere(&ask)?
            };
            let Some(location) = redirected_to(&answer)? else {
                if ours {
                    self.judged(&answer, Asked::Read)?;
                } else {
                    elsewhere(&answer)?;
                }
                if answer.status != 200 {
                    return Err(malformed());
                }
                return Ok(answer.body);
            };
            let next = hop(&start, &at, &location).ok_or_else(malformed)?;
            ours = next.credential;
            let path = match next.url.strip_prefix(api.as_str()) {
                Some(rest) if ours && rest.starts_with('/') => rest.to_owned(),
                _ => next.url.clone(),
            };
            ask = download_ask(path, accept, limit);
            at = next.url;
        }
        Err(malformed())
    }

    /// `ask` sent to a host that is not the site's, with no credential and
    /// no hold or count of GitHub's budget, within the pass's deadline.
    fn send_elsewhere(&mut self, ask: &Ask) -> Result<Answer, Outcome> {
        self.within()?;
        self.shared
            .wire
            .send(ask, self.deadline)
            .map_err(outcome::of_fault)
    }
}
