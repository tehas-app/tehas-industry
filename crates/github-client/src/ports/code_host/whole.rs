//! `CodeHost::tags`, `releases` and `latest_release` on GitHub (I4, slice
//! 22a): the whole lists, and the newest published release.
//!
//! A whole list is read as its newest page (`recent`), so past the bound
//! is `Unread(Cut)` and at it the list is whole, never a guess. Releases
//! are read one past the bound. Tags come from GraphQL, whose first page
//! says the list's total: past the bound is `Unread(Cut)` on that page,
//! with nothing more read. GraphQL answers no anonymous question, so an
//! anonymous handle reads GitHub's REST list of tags, pages of a hundred
//! one past the bound, which names each tag's commit, peeled, and says
//! neither when it was made nor whether it is annotated, so such a tag
//! has no time and reads as not annotated.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use serde::Deserialize;
use tehas_ports::{Bound, CommitId, Outcome, Release, Tag, TagName, Took, Unread, Whole};

use super::super::identity::read;
use super::super::pools::Asked;
use super::super::site::Handle;
use super::super::wire::Ask;
use super::recent::{RestRelease, release_of};
use crate::Method;

/// The most a page of GitHub's asks for.
const PAGE: u32 = 100;

/// The path of page `page` of the project's tags, `per` a page.
pub(crate) fn tags_path(owner: &str, name: &str, per: u32, page: u32) -> String {
    format!("/repos/{owner}/{name}/tags?per_page={per}&page={page}")
}

/// The path of the project's newest published release.
pub(crate) fn latest_path(owner: &str, name: &str) -> String {
    format!("/repos/{owner}/{name}/releases/latest")
}

/// A tag as GitHub's REST list answers it.
#[derive(Deserialize)]
struct RestTag {
    name: String,
    commit: RestCommit,
}

#[derive(Deserialize)]
struct RestCommit {
    sha: String,
}

fn malformed() -> Outcome {
    Outcome::Unread(Unread::Malformed)
}

/// A page of the newest as a whole list: one with more is past the bound.
fn whole<T>(took: Took<T>) -> Result<Whole<T>, Outcome> {
    if took.more {
        return Err(Outcome::Unread(Unread::Cut));
    }
    Ok(Whole::new(took.items))
}

impl Handle {
    /// Every tag, or `Unread(Cut)` past `bound`.
    pub(super) fn tags_of(&mut self, bound: Bound) -> Result<Whole<Tag>, Outcome> {
        if self.graphql_allowed().is_err() {
            return self.rest_tags(bound);
        }
        whole(self.newest_tags(bound_of(bound), true)?)
    }

    /// Every release, drafts among them, or `Unread(Cut)` past `bound`.
    pub(super) fn releases_of(&mut self, bound: Bound) -> Result<Whole<Release>, Outcome> {
        whole(self.recent_releases_of(bound_of(bound))?)
    }

    /// GitHub's REST list of tags, pages of a hundred, one past the bound
    /// read so `Unread(Cut)` is GitHub's answer. A tag read twice is
    /// `Unread(Inconsistent)`.
    fn rest_tags(&mut self, bound: Bound) -> Result<Whole<Tag>, Outcome> {
        let want = bound.get() as usize;
        let per = u32::try_from(want + 1).unwrap_or(u32::MAX).min(PAGE);
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let mut tags = Vec::new();
        let mut names = BTreeSet::new();
        for page in 1u32.. {
            let read: Vec<RestTag> = self.rest_read(tags_path(&owner, &name, per, page))?;
            let short = (read.len() as u32) < per;
            for t in read {
                if !names.insert(t.name.clone()) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                let tag = TagName::new(t.name).map_err(|_| malformed())?;
                let commit = CommitId::new(t.commit.sha).map_err(|_| malformed())?;
                tags.push(Tag::new(tag, commit));
            }
            if tags.len() > want {
                return Err(Outcome::Unread(Unread::Cut));
            }
            if short {
                break;
            }
        }
        Ok(Whole::new(tags))
    }

    /// GitHub's read of the newest published release that is not a
    /// prerelease. Its 404 is no release when the project reads, and
    /// `NotFound` when it does not: the project is read once more to tell
    /// the two apart.
    pub(super) fn latest_release_of(&mut self) -> Result<Option<Release>, Outcome> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let ask = Ask::new(Method::GET, latest_path(&owner, &name));
        let answer = self.send_as_actor(Asked::Read, ask)?;
        match self.judged(&answer, Asked::Read) {
            Ok(()) => {}
            Err(Outcome::NotFound) => return self.facts_of().map(|_| None),
            Err(o) => return Err(o),
        }
        let r: RestRelease = read(&answer.body)?;
        let release = release_of(r)?;
        if release.draft || release.prerelease || release.published.is_none() {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        Ok(Some(release))
    }
}

/// The bound as a count of the newest.
fn bound_of(bound: Bound) -> NonZeroU32 {
    NonZeroU32::new(bound.get()).unwrap_or(NonZeroU32::MIN)
}
