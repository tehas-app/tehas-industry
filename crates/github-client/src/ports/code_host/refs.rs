//! The code host's reads of git refs and commits on GitHub (I4, slice 10):
//! the commit a tag names (`resolve_tag`), and how one commit stands to
//! another (`compare`), with the commits past the base that a takeover
//! reads. Both are REST reads, as the handle's actor.

use serde::Deserialize;
use tehas_ports::{CommitId, Compared, Outcome, TagName, Unread};

use super::super::site::Handle;
use super::url_path;
use crate::encoded;

/// How deep an annotated tag is peeled: a tag of a tag of a commit is as
/// deep as git's own tooling makes them in practice.
const PEEL_MAX: usize = 3;

/// The most commits past the base one compare holds: GitHub's page.
pub(crate) const COMPARED_MAX: usize = 100;

#[derive(Deserialize)]
struct RefAnswer {
    #[serde(rename = "ref")]
    name: String,
    object: Object,
}

#[derive(Deserialize)]
struct Object {
    #[serde(rename = "type")]
    kind: String,
    sha: String,
}

#[derive(Deserialize)]
struct TagObject {
    object: Object,
}

/// GitHub's compare answer: how the head stands to the base, and the
/// commits past the base, oldest first.
#[derive(Deserialize)]
pub(crate) struct CompareAnswer {
    pub(crate) status: String,
    pub(crate) ahead_by: u64,
    pub(crate) behind_by: u64,
    pub(crate) total_commits: u64,
    #[serde(default)]
    pub(crate) commits: Vec<PastBase>,
}

/// One commit of a compare: who GitHub says made it.
#[derive(Deserialize)]
pub(crate) struct PastBase {
    #[serde(default)]
    pub(crate) author: Option<CommitAccount>,
}

/// The account GitHub ties to a commit's author, if any.
#[derive(Deserialize)]
pub(crate) struct CommitAccount {
    pub(crate) login: String,
    #[serde(default)]
    pub(crate) id: Option<u64>,
    #[serde(default, rename = "type")]
    pub(crate) kind: Option<String>,
}

fn malformed() -> Outcome {
    Outcome::Unread(Unread::Malformed)
}

/// The path of the one ref of tag `name`: GitHub's singular ref read,
/// which matches the whole name, never a prefix.
pub(crate) fn tag_ref_path(owner: &str, repo: &str, name: &TagName) -> String {
    format!(
        "/repos/{owner}/{repo}/git/ref/tags/{}",
        url_path_of(name.as_str())
    )
}

/// The path of an annotated tag's object.
pub(crate) fn tag_object_path(owner: &str, repo: &str, sha: &str) -> String {
    format!("/repos/{owner}/{repo}/git/tags/{}", encoded(sha))
}

/// The path of the compare of `head` to `base`, a page of commits.
pub(crate) fn compare_path(owner: &str, repo: &str, base: &CommitId, head: &CommitId) -> String {
    format!(
        "/repos/{owner}/{repo}/compare/{}...{}?per_page={COMPARED_MAX}",
        encoded(base.as_str()),
        encoded(head.as_str())
    )
}

/// A name with `/` in it as a URL's path: each part encoded.
fn url_path_of(name: &str) -> String {
    match tehas_ports::RepoPath::new(name) {
        Ok(path) => url_path(&path),
        Err(_) => encoded(name),
    }
}

impl Handle {
    /// The commit tag `name` names, an annotated tag peeled; None when the
    /// project has no such tag. A ref GitHub answers under another name,
    /// or an object that is neither a commit nor a tag, is no answer.
    pub(crate) fn tag_commit(&mut self, name: &TagName) -> Result<Option<CommitId>, Outcome> {
        let (owner, repo) = (self.shared.owner.clone(), self.shared.name.clone());
        let read: RefAnswer = match self.rest_read(tag_ref_path(&owner, &repo, name)) {
            Ok(read) => read,
            Err(Outcome::NotFound) => return Ok(None),
            Err(o) => return Err(o),
        };
        if read.name != format!("refs/tags/{}", name.as_str()) {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        let mut object = read.object;
        for _ in 0..PEEL_MAX {
            match object.kind.as_str() {
                "commit" => return CommitId::new(object.sha).map(Some).map_err(|_| malformed()),
                "tag" => {
                    let tag: TagObject =
                        self.rest_read(tag_object_path(&owner, &repo, &object.sha))?;
                    object = tag.object;
                }
                _ => return Err(malformed()),
            }
        }
        Err(malformed())
    }

    /// GitHub's compare of `head` to `base`, whole as GitHub gives it.
    pub(crate) fn compared(
        &mut self,
        base: &CommitId,
        head: &CommitId,
    ) -> Result<CompareAnswer, Outcome> {
        let (owner, repo) = (self.shared.owner.clone(), self.shared.name.clone());
        self.rest_read(compare_path(&owner, &repo, base, head))
    }

    /// How `head` stands to `base`, in the port's words. A status GitHub
    /// may add later is no answer to read.
    pub(crate) fn compare_of(
        &mut self,
        base: &CommitId,
        head: &CommitId,
    ) -> Result<Compared, Outcome> {
        let c = self.compared(base, head)?;
        let count = |n: u64| u32::try_from(n).map_err(|_| malformed());
        match c.status.as_str() {
            "identical" => Ok(Compared::Identical),
            "ahead" => Ok(Compared::Ahead(count(c.ahead_by)?)),
            "behind" => Ok(Compared::Behind(count(c.behind_by)?)),
            "diverged" => Ok(Compared::Diverged),
            _ => Err(malformed()),
        }
    }
}
