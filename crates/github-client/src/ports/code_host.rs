//! The code host's reads on GitHub (I4, slice 4): what GitHub says of the
//! project, a branch's commit, a file at a revision, the changes a filter
//! takes (`changes`) and the checks on a commit (`checks`). Each read is
//! made as the handle's actor (`identity::ask`), bounded by the pass's
//! deadline, and counted in the meter.
//!
//! `change` reads one pull request whole (`change`), and a filter that asks
//! for bodies gives each digest its body and what it says it closes: a body
//! and a comment are read without our markers by slice 5's reader (I4,
//! slice 4b). Slice 10 adds `compare`, `resolve_tag` and `release`, the
//! reads its writes stand on (`refs`, `recent`). Slice 22a adds the reads
//! of releases 1.x made (`whole`, `download`): `tags`, `releases`,
//! `latest_release`, `download` and `archive`. Slice 16 adds a change's
//! newest events (`activity`), and #1736 the files of a pull request
//! from REST (`changed_files`, in `files`). Every other read answers
//! `Refused(Unsupported)` before any request, as slice 2 answers a read not
//! built yet. GitHub's GraphQL answers no anonymous question, so an
//! anonymous handle reads `facts`, `file`, `checks`, `compare`,
//! `changed_files`, `tags` (from REST), `resolve_tag`, `releases`,
//! `latest_release`, `release`, `download` and `archive` alone. Slice 15: a tag's `at` is its tagger's
//! date, and `recent_tags` the newest made of the whole list (`recent`).
//!
//! Reached through `Site::code_host` and a pass's `code_host`, both by
//! `GitHub::code_host_until`, and beside the writes through
//! `code_host_writes_until`, so a handle holds the deadline of the site's
//! call or of the pass.

mod activity;
mod change;
pub(crate) mod changes;
mod checks;
pub(crate) mod download;
pub(crate) mod files;
pub(crate) mod recent;
pub(crate) mod refs;
pub(crate) mod whole;

#[cfg(test)]
pub(crate) use {
    activity::{activity_query, activity_vars, dated},
    change::{
        List, change_query, change_vars, notes_query, notes_vars, page_query, page_vars, verdict,
    },
    changes::{
        PAGES_MAX, changes_ask, mergeable, numbers_query, numbers_vars, relation, says_closes,
    },
    checks::{conclusion, runs_path, status_state, statuses_path},
    recent::{releases_path, tags_ask},
};

use std::num::NonZeroU32;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use tehas_ports::{
    Access, Bound, Branch, Change, ChangeDelta, ChangeDigest, ChangeEvent, ChangeFilter, ChangeNo,
    ChangeToken, ChangedFile, Checks, Cite, Cites, CodeHost, CommitId, Compared, Cursor, Did,
    Facts, FileName, Got, Outcome, ProjectName, Ref, Release, Remote, RepoPath, Rev, Scope, Tag,
    TagName, TicketKey, Took, Unread, WebLink, Whole, Window,
};

use super::identity::read;
use super::pools::Asked;
use super::site::{Cred, Handle};
use super::wire::{Ask, Wire};
use super::words;
use crate::{Answer, Method, encoded};

/// GitHub's REST answer for the repository.
#[derive(Deserialize)]
struct Repository {
    full_name: String,
    private: bool,
    has_issues: bool,
    archived: bool,
    default_branch: String,
}

/// GitHub's contents answer: a file, or a folder's list.
#[derive(Deserialize)]
#[serde(untagged)]
enum Contents {
    File(Content),
    Folder(
        #[expect(dead_code, reason = "a folder's entries are not read, only told apart")]
        Vec<serde::de::IgnoredAny>,
    ),
}

/// A file's contents, or a blob: its bytes in base64 when GitHub gives
/// them in the answer (`encoding` `none` past a megabyte).
#[derive(Deserialize)]
struct Content {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    size: u64,
    sha: String,
    #[serde(default)]
    encoding: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

const BRANCH: &str = "query($owner: String!, $name: String!, $ref: String!) { repository(owner: $owner, name: $name) { ref(qualifiedName: $ref) { target { oid } } } }";

/// The variables of the branch question.
#[derive(Serialize)]
pub(crate) struct BranchAsk<'a> {
    owner: &'a str,
    name: &'a str,
    #[serde(rename = "ref")]
    qualified: String,
}

#[derive(Deserialize)]
struct BranchData {
    repository: Option<BranchRepo>,
}

#[derive(Deserialize)]
struct BranchRepo {
    #[serde(rename = "ref")]
    found: Option<BranchRef>,
}

#[derive(Deserialize)]
struct BranchRef {
    target: Option<Target>,
}

#[derive(Deserialize)]
struct Target {
    oid: String,
}

/// The branch question of `name` on `owner/repo`: its text and variables,
/// as `branch` sends them.
pub(crate) fn branch_question<'a>(
    owner: &'a str,
    repo: &'a str,
    name: &Branch,
) -> (&'static str, BranchAsk<'a>) {
    (
        BRANCH,
        BranchAsk {
            owner,
            name: repo,
            qualified: format!("refs/heads/{}", name.as_str()),
        },
    )
}

/// A path in the repository as a URL's path: each part encoded, `/`
/// between.
fn url_path(path: &RepoPath) -> String {
    path.as_str()
        .split('/')
        .map(encoded)
        .collect::<Vec<_>>()
        .join("/")
}

/// A revision as GitHub's `ref` names it, whole, so a branch and a tag of
/// one name are never mistaken for each other.
fn ref_of(at: &Rev) -> String {
    match at {
        Rev::Commit(c) => c.as_str().to_owned(),
        Rev::Branch(b) => format!("refs/heads/{}", b.as_str()),
        Rev::Tag(t) => format!("refs/tags/{}", t.as_str()),
    }
}

/// The bytes of a file or a blob in base64, held to the size GitHub gives.
fn decoded(content: &str, size: u64) -> Result<Vec<u8>, Outcome> {
    let text: String = content.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = STANDARD
        .decode(text)
        .map_err(|_| Outcome::Unread(Unread::Malformed))?;
    if bytes.len() as u64 != size {
        return Err(Outcome::Unread(Unread::Malformed));
    }
    Ok(bytes)
}

/// A download's bytes into the caller's writer; one that will not take
/// them holds what is not whole.
fn written(bytes: &[u8], into: &mut dyn std::io::Write) -> Result<(), Outcome> {
    into.write_all(bytes)
        .map_err(|_| Outcome::Unread(Unread::Malformed))
}

/// Where GitHub says a renamed or moved repository is now: a 301 whose
/// `Location` is `/repositories/<id>` on the same API root. Anything else,
/// another host or path among them, is not followed.
fn moved_to(answer: &Answer, api: &str) -> Option<String> {
    if answer.status != 301 {
        return None;
    }
    let location = answer.headers.get("location")?.to_str().ok()?;
    let path = location.strip_prefix(api)?;
    let id = path.strip_prefix("/repositories/")?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && !id.starts_with('0'))
        .then(|| path.to_owned())
}

impl Handle {
    /// The API root this site's requests go to, as a `Location` names it.
    pub(crate) fn api_root(&self) -> String {
        match &self.shared.wire {
            Wire::Live(live) | Wire::Record(live, _) => live.api.clone(),
            Wire::Play(_) => crate::API.to_owned(),
        }
    }

    fn facts_of(&mut self) -> Result<Facts, Outcome> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let path = format!("/repos/{owner}/{name}");
        let answer = self.send_as_actor(Asked::Read, Ask::new(Method::GET, path))?;
        let answer = match moved_to(&answer, &self.api_root()) {
            // A renamed or moved project: GitHub names it by its id, once.
            Some(by_id) => self.rest_get(by_id)?,
            None => {
                self.judged(&answer, Asked::Read)?;
                answer
            }
        };
        let r: Repository = read(&answer.body)?;
        let configured = format!("{owner}/{name}");
        let name = if r.full_name.eq_ignore_ascii_case(&configured) {
            configured
        } else {
            r.full_name
        };
        let default =
            Branch::new(r.default_branch).map_err(|_| Outcome::Unread(Unread::Malformed))?;
        let mut facts = Facts::new(ProjectName::new(name), default);
        facts.public = !r.private;
        facts.tracker_on = r.has_issues;
        facts.archived = r.archived;
        Ok(facts)
    }

    pub(crate) fn branch_of(&mut self, name: &Branch) -> Result<Option<CommitId>, Outcome> {
        let (owner, repo) = (self.shared.owner.clone(), self.shared.name.clone());
        let (query, ask) = branch_question(&owner, &repo, name);
        let data: BranchData = self.graphql_read(query, &ask)?;
        // GitHub names a repository it cannot show in an error; one with
        // neither is no answer.
        let repo = data.repository.ok_or(Outcome::Unread(Unread::Malformed))?;
        let Some(found) = repo.found else {
            return Ok(None);
        };
        let oid = found.target.ok_or(Outcome::Unread(Unread::Malformed))?.oid;
        CommitId::new(oid)
            .map(Some)
            .map_err(|_| Outcome::Unread(Unread::Malformed))
    }

    /// The contents read, and for a file past what GitHub gives inline,
    /// its blob by the sha the first answer named, so both are of one
    /// moment. Past `limit` is `Unread(TooLarge)`, with no second read.
    fn file_of(&mut self, path: &RepoPath, at: &Rev, limit: u64) -> Result<Vec<u8>, Outcome> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let contents: Contents = self.rest_read(format!(
            "/repos/{owner}/{name}/contents/{}?ref={}",
            url_path(path),
            encoded(&ref_of(at))
        ))?;
        let file = match contents {
            Contents::File(f) if f.kind.as_deref() == Some("file") => f,
            // A folder, a link or a submodule: no file at that path.
            Contents::File(_) | Contents::Folder(_) => return Err(Outcome::NotFound),
        };
        if file.size > limit {
            return Err(Outcome::Unread(Unread::TooLarge));
        }
        if let (Some("base64"), Some(content)) = (file.encoding.as_deref(), &file.content) {
            return decoded(content, file.size);
        }
        let blob: Content = self.rest_read(format!(
            "/repos/{owner}/{name}/git/blobs/{}",
            encoded(&file.sha)
        ))?;
        if blob.sha != file.sha {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        match (blob.encoding.as_deref(), &blob.content) {
            (Some("base64"), Some(content)) => decoded(content, file.size),
            _ => Err(Outcome::Unread(Unread::Malformed)),
        }
    }
}

impl Cites for Handle {
    /// A ticket, a blueprint or a change as GitHub links it, `#n` here and
    /// `owner/name#n` elsewhere; an account as a mention; a mark as its
    /// label shown as code. A marker cites as `""` until the writer of
    /// markers comes (slice 8): no body names one through this handle yet.
    fn cite(&self, what: &Cite) -> String {
        fn named<T>(r: &Ref<T>, here: impl Fn(&T) -> String) -> String {
            match r {
                Ref::Here(t) => format!("#{}", here(t)),
                Ref::Elsewhere { project, item } => {
                    format!("{}#{}", project.as_str(), item.as_str())
                }
            }
        }
        match what {
            Cite::Ticket(r) => named(r, |k| match k {
                TicketKey::Number(n) => n.get().to_string(),
                TicketKey::Key(k) => k.as_str().to_owned(),
            }),
            Cite::Blueprint(r) => named(r, |n| n.get().to_string()),
            Cite::Change(r) => named(r, |n| n.get().to_string()),
            Cite::Account(login) => format!("@{}", login.as_str()),
            Cite::Mark(m) => words::cite_mark(m),
            // A marker, or a cite this copy does not know, names nothing
            // rather than a wrong item.
            _ => String::new(),
        }
    }

    /// Where GitHub shows an item of this project, `https://github.com/`
    /// and the project's path: a change's pull request, a ticket's or a
    /// blueprint's issue; an account's page. None for another project's
    /// item, a ticket by a key GitHub does not give, a mark and a marker.
    fn link(&self, what: &Cite) -> Option<WebLink> {
        let project = format!(
            "https://github.com/{}/{}",
            self.shared.owner, self.shared.name
        );
        let link = match what {
            Cite::Change(Ref::Here(n)) => format!("{project}/pull/{}", n.get()),
            Cite::Blueprint(Ref::Here(n)) => format!("{project}/issues/{}", n.get()),
            Cite::Ticket(Ref::Here(TicketKey::Number(n))) => {
                format!("{project}/issues/{}", n.get())
            }
            Cite::Account(login) => format!("https://github.com/{}", encoded(login.as_str())),
            _ => return None,
        };
        WebLink::new(link).ok()
    }
}

impl CodeHost for Handle {
    /// The repository's REST read: one call, two for a project renamed or
    /// moved, which GitHub answers 301 to the old name and is read once
    /// more by its id. The name is the configured spelling where GitHub's
    /// differs from it in case alone, GitHub's current one where the
    /// project moved. An internal repository is not public.
    fn facts(&mut self) -> Got<Facts> {
        let answer = self.within().and_then(|()| self.facts_of());
        self.answered(answer)
    }

    /// One GraphQL question of the branch's ref: `None` when the project
    /// has no such branch, `NotFound` when the project cannot be seen.
    fn branch(&mut self, name: &Branch) -> Got<Option<CommitId>> {
        let answer = self.within().and_then(|()| self.branch_of(name));
        self.answered(answer)
    }

    /// One REST compare (`refs`).
    fn compare(&mut self, base: &CommitId, head: &CommitId) -> Got<Compared> {
        let answer = self.within().and_then(|()| self.compare_of(base, head));
        self.answered(answer)
    }

    /// The contents read: one REST call, two for a file past a megabyte.
    fn file(&mut self, path: &RepoPath, at: &Rev, limit: u64) -> Got<Vec<u8>> {
        let answer = self.within().and_then(|()| self.file_of(path, at, limit));
        self.answered(answer)
    }

    /// One GraphQL question a page of a hundred pull requests (`changes`).
    fn changes(&mut self, filter: &ChangeFilter, bound: Bound) -> Got<Whole<ChangeDigest>> {
        let answer = self.within().and_then(|()| self.changes_of(filter, bound));
        self.answered(answer)
    }

    /// One GraphQL question when each of its lists fits a page, one more
    /// a page past it (`change`).
    fn change(&mut self, no: ChangeNo, bound: Bound) -> Got<Change> {
        let answer = self.within().and_then(|()| self.read_change(no, bound));
        self.answered(answer)
    }

    /// REST pages of a hundred files, one past the bound read (`files`).
    fn changed_files(&mut self, no: ChangeNo, bound: Bound) -> Got<Whole<ChangedFile>> {
        let answer = self
            .within()
            .and_then(|()| self.changed_files_of(no, bound));
        self.answered(answer)
    }

    /// One GraphQL question of the newest events (`activity`).
    fn activity(&mut self, no: ChangeNo, window: Window) -> Got<Took<ChangeEvent>> {
        let answer = self.within().and_then(|()| self.activity_of(no, window));
        self.answered(answer)
    }

    /// One REST call a page of a hundred check runs (`checks`).
    fn checks(&mut self, at: &CommitId, name: Option<&str>) -> Got<Checks> {
        let answer = self.within().and_then(|()| self.checks_of(at, name));
        self.answered(answer)
    }

    /// The newest-first GraphQL question of `recent_tags`, cut by the
    /// total its first page says; for an anonymous handle, REST pages of a
    /// hundred one past the bound (`whole`).
    fn tags(&mut self, bound: Bound) -> Got<Whole<Tag>> {
        let answer = self.within().and_then(|()| self.tags_of(bound));
        self.answered(answer)
    }

    /// The whole list of tags, then the newest `first` by when each was
    /// made, the lightweight ones last (`recent`).
    fn recent_tags(&mut self, first: NonZeroU32) -> Got<Took<Tag>> {
        let answer = self.within().and_then(|()| self.recent_tags_of(first));
        self.answered(answer)
    }

    /// The tag's REST ref read, and its object's for an annotated tag
    /// (`refs`). No such tag is `NotFound`.
    fn resolve_tag(&mut self, name: &TagName) -> Got<CommitId> {
        let answer = self
            .within()
            .and_then(|()| self.tag_commit(name)?.ok_or(Outcome::NotFound));
        self.answered(answer)
    }

    /// REST pages of a hundred, one past the bound read, drafts among
    /// them (`whole`).
    fn releases(&mut self, bound: Bound) -> Got<Whole<Release>> {
        let answer = self.within().and_then(|()| self.releases_of(bound));
        self.answered(answer)
    }

    /// One REST call a page of a hundred, newest made first (`recent`).
    fn recent_releases(&mut self, first: NonZeroU32) -> Got<Took<Release>> {
        let answer = self.within().and_then(|()| self.recent_releases_of(first));
        self.answered(answer)
    }

    /// One REST call; two when GitHub has no latest release, the second
    /// telling no release (`None`) from no project (`NotFound`).
    fn latest_release(&mut self) -> Got<Option<Release>> {
        let answer = self.within().and_then(|()| self.latest_release_of());
        self.answered(answer)
    }

    /// The list of releases, a REST call a page of a hundred, drafts
    /// among them (`recent`). No release of the tag is `NotFound`.
    fn release(&mut self, tag: &TagName) -> Got<Release> {
        let answer = self
            .within()
            .and_then(|()| self.release_of_tag(tag)?.ok_or(Outcome::NotFound));
        self.answered(answer)
    }

    /// The release read as `release` reads it, then the file and its
    /// redirect to storage (`download`). Past `limit` is
    /// `Unread(TooLarge)`, and nothing is written; a writer that will not
    /// take the bytes is `Unread(Malformed)`.
    fn download(
        &mut self,
        tag: &TagName,
        file: &FileName,
        limit: u64,
        into: &mut dyn std::io::Write,
    ) -> Did {
        let answer = self
            .within()
            .and_then(|()| self.download_of(tag, file, limit))
            .and_then(|bytes| written(&bytes, into));
        self.answered(answer)
    }

    /// The tarball and its redirect to storage (`download`), as
    /// `download` holds a file.
    fn archive(&mut self, at: &CommitId, limit: u64, into: &mut dyn std::io::Write) -> Did {
        let answer = self
            .within()
            .and_then(|()| self.archive_of(at, limit))
            .and_then(|bytes| written(&bytes, into));
        self.answered(answer)
    }

    fn changed(&mut self, _since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        self.not_yet()
    }

    /// The pull requests and their comments GitHub last saw change since
    /// the cursor (`deltas`).
    fn delta(&mut self, from: Option<&Cursor>, bound: Bound) -> Got<ChangeDelta> {
        let answer = self.within().and_then(|()| self.change_delta(from, bound));
        self.answered(answer)
    }

    /// A push by an actor that may not push is `Forbidden` before any
    /// request, as tehas-ports' fake answers it: an agent's, a reader's
    /// and a files token, and an anonymous one. The remote itself is not
    /// built yet: `Refused(Unsupported)`.
    fn remote(&mut self, access: Access) -> Got<Remote> {
        let may_push = match &self.cred {
            Cred::Ours(s) | Cred::Given(_, _, s) => matches!(
                s,
                Scope::Full | Scope::Cycle | Scope::CycleMerge | Scope::Session
            ),
            Cred::Person(..) | Cred::Deploy(_) => true,
            // No operator's tool pushes yet: refused, the stricter reading.
            Cred::Operator(_) | Cred::Anonymous => false,
        };
        if access == Access::Push && !may_push {
            let refused = self.within().and(Err(Outcome::Forbidden));
            return self.answered(refused);
        }
        self.not_yet()
    }
}
