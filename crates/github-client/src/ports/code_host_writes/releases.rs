//! The release writes of the code host port on GitHub: `new_release`,
//! `upload` and `publish_release`. Each reads first, so a release, a file
//! or a publish already made is done with nothing sent, and one that may
//! have landed is read again, never sent again.
//!
//! A release file goes to GitHub's upload host, not the API's: the URL is
//! built from the API root (`upload_root`), never taken from an answer, so
//! the credential goes to GitHub's own hosts alone. Its bytes go raw, held
//! to their sum first.

use serde::{Deserialize, Serialize};
use tehas_ports::{FileName, Got, NewRelease, Outcome, Posted, Refusal, ReleaseId, Sum};

use super::super::code_host::recent::{RestRelease, release_number, release_of, release_path};
use super::super::identity::read;
use super::super::issue_reads::{INCONSISTENT, MALFORMED};
use super::super::site::Handle;
use super::super::ticket_writes::{NOT_APPLIED, unsent};
use super::super::wire::Ask;
use super::{blob, maybe, text_of};
use crate::{Bytes, Method, encoded};

/// GitHub's upload host, for a site on GitHub's own API.
pub(crate) const UPLOADS: &str = "https://uploads.github.com";

/// The body of a release made.
#[derive(Serialize)]
pub(crate) struct ReleaseBody<'a> {
    pub(crate) tag_name: &'a str,
    pub(crate) name: &'a str,
    pub(crate) body: &'a str,
    pub(crate) draft: bool,
    pub(crate) prerelease: bool,
}

/// The body of a release published.
#[derive(Serialize)]
pub(crate) struct PublishBody {
    pub(crate) draft: bool,
}

/// GitHub's answer to a release file uploaded.
#[derive(Deserialize)]
struct Uploaded {
    name: String,
    size: u64,
}

/// Where release files go for a site at API root `api`: GitHub's upload
/// host for GitHub's own API, an Enterprise server's `/api/uploads` for
/// its `/api/v3`, and the root itself for any other (a test's stand-in).
pub(crate) fn upload_root(api: &str) -> String {
    if api == crate::API {
        return UPLOADS.to_owned();
    }
    match api.strip_suffix("/api/v3") {
        Some(host) => format!("{host}/api/uploads"),
        None => api.to_owned(),
    }
}

/// The line a recording keeps for bytes sent raw: their length and sum.
pub(crate) fn raw_line(sum: &Sum) -> String {
    format!("<{} bytes, sha-256 {}>", sum.len, sum.sha256.as_str())
}

impl Handle {
    /// The tag read, then the release of it; none, one `POST`. The same
    /// tag twice is the same release. A tag the project lacks is
    /// `NotFound`, as tehas-ports' fake answers it.
    pub(super) fn new_release_of(&mut self, new: &NewRelease) -> Got<Posted<ReleaseId>> {
        let notes = text_of(&new.notes)?;
        if super::super::marker_write::foreign_text(notes) {
            return Err(super::super::ticket_writes::invalid());
        }
        if self.tag_commit(&new.tag).map_err(unsent)?.is_none() {
            return Err(Outcome::NotFound);
        }
        let posted = |r: tehas_ports::Release| Posted::new(r.id, r.link);
        if let Some(r) = self.release_of_tag(&new.tag).map_err(unsent)? {
            return Ok(posted(r));
        }
        let path = format!("{}/releases", self.repo_path());
        let body = ReleaseBody {
            tag_name: new.tag.as_str(),
            name: &new.title,
            body: notes,
            draft: new.draft,
            prerelease: new.prerelease,
        };
        let sent = self.judged_write(Method::POST, path, &body).and_then(|a| {
            let made: RestRelease = read(&a.body)?;
            let release = release_of(made)?;
            if release.tag != new.tag {
                return Err(INCONSISTENT);
            }
            Ok(posted(release))
        });
        match sent {
            // One made since the read, or one that may have been made.
            Err(o) if maybe(&o) || o == Outcome::Refused(Refusal::Exists) => {
                match self.release_of_tag(&new.tag) {
                    Ok(Some(r)) => Ok(posted(r)),
                    _ => Err(o),
                }
            }
            other => other,
        }
    }

    /// The release read, then one raw `POST` of the file to GitHub's
    /// upload host. The same name with the same length is done; with
    /// another, `Refused(Exists)`.
    pub(super) fn upload_of(
        &mut self,
        release: &ReleaseId,
        name: &FileName,
        file: &Sum,
        files: &dyn tehas_ports::Blobs,
    ) -> Got<()> {
        let bytes = blob(files, file)?;
        let n = release_number(release)?;
        let held = |h: &mut Handle| -> Got<Option<u64>> {
            let r = h.release_by_id(release)?;
            Ok(r.files.iter().find(|f| f.name == *name).map(|f| f.size))
        };
        match held(self).map_err(unsent)? {
            Some(size) if size == file.len => return Ok(()),
            Some(_) => return Err(Outcome::Refused(Refusal::Exists)),
            None => {}
        }
        let url = format!(
            "{}{}/assets?name={}",
            upload_root(&self.api_root()),
            release_path(&self.shared.owner, &self.shared.name, n),
            encoded(name.as_str())
        );
        let mut ask = Ask::new(Method::POST, url.clone());
        ask.body = Some(raw_line(file));
        ask.raw = Some(Bytes::from(bytes));
        let asked = super::super::pools::Asked::of(&Method::POST, &url, false);
        let sent = self.send_ask(ask).and_then(|a| {
            self.judged(&a, asked)?;
            let up: Uploaded = read(&a.body)?;
            if up.name != name.as_str() || up.size != file.len {
                return Err(INCONSISTENT);
            }
            Ok(())
        });
        match sent {
            Err(o) if maybe(&o) || matches!(o, Outcome::Refused(_)) => match held(self) {
                Ok(Some(size)) if size == file.len => Ok(()),
                Ok(Some(_)) => Err(Outcome::Refused(Refusal::Exists)),
                _ => Err(o),
            },
            other => other,
        }
    }

    /// The release read, then one `PATCH` that makes it public. Already
    /// published is done.
    pub(super) fn publish_of(&mut self, release: &ReleaseId) -> Got<()> {
        let n = release_number(release)?;
        if !self.release_by_id(release).map_err(unsent)?.draft {
            return Ok(());
        }
        let path = release_path(&self.shared.owner, &self.shared.name, n);
        let sent = self
            .judged_write(Method::PATCH, path, &PublishBody { draft: false })
            .and_then(|a| {
                let made: RestRelease = read(&a.body)?;
                let r = release_of(made)?;
                if r.id != *release {
                    return Err(MALFORMED);
                }
                if r.draft { Err(NOT_APPLIED) } else { Ok(()) }
            });
        self.settle(sent, |h| {
            Ok((!h.release_by_id(release)?.draft).then_some(()))
        })
    }
}
