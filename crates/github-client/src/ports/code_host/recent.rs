//! `CodeHost::recent_tags` and `recent_releases` on GitHub (ports P3): a
//! page of the newest, with `more` exact.
//!
//! Tags come from GraphQL, which pages them by the date of the commit each
//! names. A tag's `at` is when the tag was made (tehas Decided 128): an
//! annotated tag's tagger date, read from the tag object, and None for a
//! lightweight tag, which records no time of its own; the commit's date is
//! never a tag's `at`. So `recent_tags` reads the whole list (`whole`), up
//! to `ALL_MAX`, and sorts it newest made first, the lightweight tags last
//! in GitHub's order (slice 15). Releases come from REST, which
//! lists them newest made first, drafts among them. A read of several
//! pages holds together or is `Unread(Inconsistent)`: every tags page says
//! the same total, and no tag or release is read twice.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};
use tehas_ports::{
    ALL_MAX, At, CommitId, FileName, Outcome, Release, ReleaseFile, ReleaseId, Tag, TagName, Took,
    Unread, WebLink,
};

use super::super::site::Handle;

/// The most a page of GitHub's asks for.
const PAGE: u32 = 100;

const TAGS: &str = "query($owner: String!, $name: String!, $first: Int!, $after: String) { repository(owner: $owner, name: $name) { refs(refPrefix: \"refs/tags/\", first: $first, after: $after, orderBy: {field: TAG_COMMIT_DATE, direction: DESC}) { totalCount pageInfo { hasNextPage endCursor } nodes { name target { __typename oid ... on Tag { tagger { date } target { __typename oid } } } } } } }";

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

/// The path of release `id`.
pub(crate) fn release_path(owner: &str, name: &str, id: u64) -> String {
    format!("/repos/{owner}/{name}/releases/{id}")
}

/// The most pages of releases `release` reads to find a tag's: a
/// thousand releases.
pub(crate) const RELEASE_PAGES_MAX: u32 = 10;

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
    /// An annotated tag's tagger: who made it, and when.
    #[serde(default)]
    tagger: Option<Tagger>,
    #[serde(default)]
    target: Option<Box<Object>>,
}

#[derive(Deserialize)]
struct Tagger {
    #[serde(default)]
    date: Option<String>,
}

/// A release as GitHub's REST answers it.
#[derive(Deserialize)]
pub(crate) struct RestRelease {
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
    pub(crate) assets: Vec<Asset>,
}

/// A release file as GitHub's REST answers it: its id, which a download
/// asks by.
#[derive(Deserialize)]
pub(crate) struct Asset {
    #[serde(default)]
    pub(crate) id: Option<u64>,
    pub(crate) name: String,
    pub(crate) size: u64,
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
/// peeled once, made when its tagger dated it; a lightweight tag has no
/// time of its own. A tag of anything but a commit is no answer to read.
fn tag_of(node: RefNode) -> Result<Tag, Outcome> {
    let name = TagName::new(node.name).map_err(|_| malformed())?;
    let (commit, made, annotated) = match node.target.kind.as_str() {
        "Commit" => (node.target.oid, None, false),
        "Tag" => {
            let made = node
                .target
                .tagger
                .and_then(|t| t.date)
                .ok_or_else(malformed)?;
            match node.target.target {
                Some(inner) if inner.kind == "Commit" => (inner.oid, Some(made), true),
                _ => return Err(malformed()),
            }
        }
        _ => return Err(malformed()),
    };
    let mut tag = Tag::new(name, CommitId::new(commit).map_err(|_| malformed())?);
    tag.at = made.as_deref().map(at).transpose()?;
    tag.annotated = annotated;
    Ok(tag)
}

/// A release in the port's words. Its notes are GitHub's body as written.
pub(crate) fn release_of(r: RestRelease) -> Result<Release, Outcome> {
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
    /// The newest `first` tags by when each was made (tehas Decided 128):
    /// the whole list (`tags_of`, bounded at `ALL_MAX`), the timed tags
    /// newest first, then the lightweight ones, which have no time, in
    /// GitHub's order. GitHub pages tags by their commits' dates, so a tag
    /// made lately on an old commit may stand on any page: only the whole
    /// list says which is newest.
    pub(super) fn recent_tags_of(&mut self, first: NonZeroU32) -> Result<Took<Tag>, Outcome> {
        // An anonymous handle's REST list says no tag's time: refused, as
        // GraphQL refuses it.
        self.graphql_allowed()?;
        let mut all = self.tags_of(ALL_MAX)?.into_items();
        // A stable sort: ties and the untimed keep GitHub's order.
        all.sort_by_key(|t| std::cmp::Reverse(t.at.map(|a| (1, a.secs())).unwrap_or((0, 0))));
        let mut took = Took::default();
        took.more = all.len() > first.get() as usize;
        all.truncate(first.get() as usize);
        took.items = all;
        Ok(took)
    }

    /// `recent_tags_of`, or with `whole` the whole list: past `first` by
    /// the first page's total is `Unread(Cut)` at once, nothing more read.
    pub(super) fn newest_tags(
        &mut self,
        first: NonZeroU32,
        whole: bool,
    ) -> Result<Took<Tag>, Outcome> {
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
            if whole && refs.total > u64::from(want) {
                return Err(Outcome::Unread(Unread::Cut));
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

impl Handle {
    /// The release of `tag`, a draft too, from the list of releases read a
    /// page of a hundred at a time: GitHub's read by tag gives a published
    /// release alone. None when no release is of it. Past
    /// `RELEASE_PAGES_MAX` pages, `Unread(Cut)`, never a guess.
    pub(crate) fn release_of_tag(&mut self, tag: &TagName) -> Result<Option<Release>, Outcome> {
        self.rest_release_of_tag(tag)?.map(release_of).transpose()
    }

    /// `release_of_tag` as GitHub answers it, its files' ids kept.
    pub(crate) fn rest_release_of_tag(
        &mut self,
        tag: &TagName,
    ) -> Result<Option<RestRelease>, Outcome> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let mut ids = BTreeSet::new();
        for page in 1..=RELEASE_PAGES_MAX {
            let read: Vec<RestRelease> =
                self.rest_read(releases_path(&owner, &name, PAGE, page))?;
            let short = (read.len() as u32) < PAGE;
            for r in read {
                if !ids.insert(r.id) {
                    return Err(Outcome::Unread(Unread::Inconsistent));
                }
                if r.tag_name == tag.as_str() {
                    return Ok(Some(r));
                }
            }
            if short {
                return Ok(None);
            }
        }
        Err(Outcome::Unread(Unread::Cut))
    }

    /// Release `id`, read by the id this adapter made for it; an id it
    /// never made is `NotFound`.
    pub(crate) fn release_by_id(&mut self, id: &ReleaseId) -> Result<Release, Outcome> {
        let n = release_number(id)?;
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let read: RestRelease = self.rest_read(release_path(&owner, &name, n))?;
        if read.id != n {
            return Err(Outcome::Unread(Unread::Inconsistent));
        }
        release_of(read)
    }
}

/// GitHub's number of a release, from the id this adapter made of it; an
/// id it never made is `NotFound`.
pub(crate) fn release_number(id: &ReleaseId) -> Result<u64, Outcome> {
    let text = id.as_str();
    if text.is_empty() || text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Outcome::NotFound);
    }
    text.parse().map_err(|_| Outcome::NotFound)
}
