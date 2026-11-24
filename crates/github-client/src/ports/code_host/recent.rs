//! `CodeHost::recent_tags` and `recent_releases` on GitHub (ports P3): a
//! page of the newest, with `more` exact.
//!
//! Tags come from GraphQL, newest first by the date of the commit each
//! names, the order GitHub keeps for them; that date is the tag's `at`, so
//! a page is newest first by its own times. Releases come from REST, which
//! lists them newest made first, drafts among them. A read of several
//! pages holds together or is `Unread(Inconsistent)`: every tags page says
//! the same total, and no tag or release is read twice.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use tehas_ports::{
    At, CommitId, FileName, Outcome, Release, ReleaseFile, ReleaseId, Tag, TagName, Took, Unread,
    WebLink,
};

use super::super::site::Handle;

/// The most a page of GitHub's asks for.
const PAGE: u32 = 100;

const TAGS: &str = "query($owner: String!, $name: String!, $first: Int!, $after: String) { repository(owner: $owner, name: $name) { refs(refPrefix: \"refs/tags/\", first: $first, after: $after, orderBy: {field: TAG_COMMIT_DATE, direction: DESC}) { totalCount pageInfo { hasNextPage endCursor } nodes { name target { __typename oid ... on Commit { committedDate } ... on Tag { target { __typename oid ... on Commit { committedDate } } } } } } } }";

/// The variables of one page of the tags question.
#[derive(Serialize)]
pub(crate) struct TagsAsk {
    owner: String,
    name: String,
    first: u32,
    after: Option<String>,
}

/// The tags question of the first page of `want` on `owner/name`, as
/// `recent_tags` sends it.
pub(crate) fn tags_ask(owner: &str, name: &str, want: u32) -> (&'static str, TagsAsk) {
    (
        TAGS,
        TagsAsk {
            owner: owner.to_owned(),
            name: name.to_owned(),
            first: want.min(PAGE),
            after: None,
        },
    )
}

impl TagsAsk {
    /// The next page, after `cursor`, of the `left` still wanted.
    pub(crate) fn next(&mut self, cursor: &str, left: u32) {
        self.after = Some(cursor.to_owned());
        self.first = left.min(PAGE);
    }
}

/// The path of page `page` of releases, `per` a page, as
/// `recent_releases` asks it.
pub(crate) fn releases_path(owner: &str, name: &str, per: u32, page: u32) -> String {
    format!("/repos/{owner}/{name}/releases?per_page={per}&page={page}")
}

#[derive(Deserialize)]
struct TagsData {
    repository: Option<TagsRepo>,
}

#[derive(Deserialize)]
struct TagsRepo {
    refs: Option<Refs>,
}

#[derive(Deserialize)]
struct Refs {
    #[serde(rename = "totalCount")]
    total: u64,
    #[serde(rename = "pageInfo")]
    page: PageInfo,
    nodes: Vec<RefNode>,
}

#[derive(Deserialize)]
struct PageInfo {
    #[serde(rename = "hasNextPage")]
    more: bool,
    #[serde(rename = "endCursor")]
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct RefNode {
    name: String,
    target: Object,
}

/// A git object a ref names: a commit, or an annotated tag of one.
#[derive(Deserialize)]
struct Object {
    #[serde(rename = "__typename")]
    kind: String,
    oid: String,
    #[serde(rename = "committedDate", default)]
    committed: Option<String>,
    #[serde(default)]
    target: Option<Box<Object>>,
}

#[derive(Deserialize)]
struct RestRelease {
    id: u64,
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
}

fn malformed() -> Outcome {
    Outcome::Unread(Unread::Malformed)
}

fn at(text: &str) -> Result<At, Outcome> {
    crate::app::epoch_of(text)
        .and_then(|t| i64::try_from(t).ok())
        .map(At::new)
        .ok_or_else(malformed)
}

/// A tag in the port's words: the commit it names, an annotated tag
/// peeled once. A tag of anything but a commit is no answer to read.
fn tag_of(node: RefNode) -> Result<Tag, Outcome> {
    let name = TagName::new(node.name).map_err(|_| malformed())?;
    let (commit, annotated) = match node.target.kind.as_str() {
        "Commit" => (node.target, false),
        "Tag" => match node.target.target {
            Some(inner) if inner.kind == "Commit" => (*inner, true),
            _ => return Err(malformed()),
        },
        _ => return Err(malformed()),
    };
    let mut tag = Tag::new(name, CommitId::new(commit.oid).map_err(|_| malformed())?);
    tag.at = commit.committed.as_deref().map(at).transpose()?;
    tag.annotated = annotated;
    Ok(tag)
}

/// A release in the port's words. Its notes are GitHub's body as written.
fn release_of(r: RestRelease) -> Result<Release, Outcome> {
    let mut release = Release::new(
        ReleaseId::new(r.id.to_string()),
        TagName::new(r.tag_name).map_err(|_| malformed())?,
        WebLink::new(r.html_url).map_err(|_| malformed())?,
    );
    release.title = r.name.unwrap_or_default();
    release.draft = r.draft;
    release.prerelease = r.prerelease;
    release.published = r.published_at.as_deref().map(at).transpose()?;
    release.notes = r.body.unwrap_or_default();
    let mut files = Vec::new();
    for a in r.assets {
        let name = FileName::new(a.name).map_err(|_| malformed())?;
        files.push(ReleaseFile::new(name, a.size));
    }
    release.files = files;
    Ok(release)
}

impl Handle {
    /// One GraphQL question a page of a hundred.
    pub(super) fn recent_tags_of(&mut self, first: NonZeroU32) -> Result<Took<Tag>, Outcome> {
        let want = first.get();
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let (query, mut ask) = tags_ask(&owner, &name, want);
        let mut tags: Vec<Tag> = Vec::new();
        let mut seen = BTreeSet::new();
        let mut total = None;
        loop {
            let data: TagsData = self.graphql_read(query, &ask)?;
            let refs = data
                .repository
                .ok_or_else(malformed)?
                .refs
                .ok_or_else(malformed)?;
            if *total.get_or_insert(refs.total) != refs.total {
                return Err(Outcome::Unread(Unread::Inconsistent));
            }
            let empty = refs.nodes.is_empty();
            for node in refs.nodes {
                if !seen.insert(node.name.clone()) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                tags.push(tag_of(node)?);
            }
            let held = tags.len() as u64;
            let wanted = u64::from(want).min(refs.total);
            if held >= wanted {
                tags.truncate(want as usize);
                break;
            }
            match (refs.page.more, refs.page.cursor) {
                (true, Some(c)) if !empty => {
                    let left = want.saturating_sub(tags.len() as u32);
                    ask.next(&c, left);
                }
                // Fewer than the total says, and nothing more to read.
                _ => return Err(Outcome::Unread(Unread::Inconsistent)),
            }
        }
        let mut took = Took::default();
        took.more = total.unwrap_or(0) > u64::from(want);
        took.items = tags;
        Ok(took)
    }

    /// One REST call a page: one past the `first` asked is read, so
    /// `more` is GitHub's answer, never a guess.
    pub(super) fn recent_releases_of(
        &mut self,
        first: NonZeroU32,
    ) -> Result<Took<Release>, Outcome> {
        let want = first.get() as usize;
        let per = u32::try_from(want + 1).unwrap_or(u32::MAX).min(PAGE);
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let mut releases = Vec::new();
        let mut ids = BTreeSet::new();
        for page in 1u32.. {
            let read: Vec<RestRelease> = self.rest_read(releases_path(&owner, &name, per, page))?;
            let short = (read.len() as u32) < per;
            for r in read {
                if !ids.insert(r.id) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                releases.push(release_of(r)?);
            }
            if short || releases.len() > want {
                break;
            }
        }
        let mut took = Took::default();
        took.more = releases.len() > want;
        releases.truncate(want);
        took.items = releases;
        Ok(took)
    }
}
