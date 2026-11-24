//! `CodeHost::changed_files` on GitHub (#1736): the files a pull request
//! changes, from REST's list of them, pages of a hundred.
//!
//! The list is read one past the bound, so past it is `Unread(Cut)` from
//! GitHub's own answer and at it the list is whole. GitHub lists at most
//! `LISTED_MAX` files of a pull request and says nothing of the rest, so a
//! list that reaches it is `Unread(Cut)` too, whatever the bound: a list
//! GitHub may have cut is never read as whole. A path listed twice is
//! `Unread(Inconsistent)`. A number that is no pull request is `NotFound`.

use std::collections::BTreeSet;

use serde::Deserialize;
use tehas_ports::{Bound, ChangeNo, ChangedFile, Outcome, RepoPath, Unread, Whole};

use super::super::site::Handle;

/// The most a page of GitHub's asks for.
const PAGE: u32 = 100;

/// The most files GitHub lists of one pull request.
pub(crate) const LISTED_MAX: usize = 3000;

/// The path of page `page` of the files of pull request `no`, `per` a page.
pub(crate) fn files_path(owner: &str, name: &str, no: u64, per: u32, page: u32) -> String {
    format!("/repos/{owner}/{name}/pulls/{no}/files?per_page={per}&page={page}")
}

/// A file as GitHub's REST list answers it.
#[derive(Deserialize)]
struct RestFile {
    filename: String,
    additions: u32,
    deletions: u32,
}

impl Handle {
    /// Every file `no` changes, or `Unread(Cut)` past `bound`.
    pub(super) fn changed_files_of(
        &mut self,
        no: ChangeNo,
        bound: Bound,
    ) -> Result<Whole<ChangedFile>, Outcome> {
        let want = bound.get() as usize;
        let per = u32::try_from(want + 1).unwrap_or(u32::MAX).min(PAGE);
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let mut files = Vec::new();
        let mut paths = BTreeSet::new();
        for page in 1u32.. {
            let read: Vec<RestFile> =
                self.rest_read(files_path(&owner, &name, no.get(), per, page))?;
            let short = (read.len() as u32) < per;
            for f in read {
                if !paths.insert(f.filename.clone()) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                let path =
                    RepoPath::new(f.filename).map_err(|_| Outcome::Unread(Unread::Malformed))?;
                let mut file = ChangedFile::new(path);
                file.added = f.additions;
                file.deleted = f.deletions;
                files.push(file);
            }
            if files.len() > want || files.len() >= LISTED_MAX {
                return Err(Outcome::Unread(Unread::Cut));
            }
            if short {
                break;
            }
        }
        Ok(Whole::new(files))
    }
}
