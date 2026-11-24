//! `CodeHost::change` on GitHub: one pull request read whole, its digest,
//! body, files, reviews and comments, in one GraphQL question when each
//! list fits a page.
//!
//! The question asks each list for `first`, the bound up to a page of a
//! hundred, so a small bound costs a small answer. GitHub gives each list's
//! count beside it: a list past the bound is `Unread(Cut)` on the first
//! answer, with nothing more asked, and never a short list. A list past
//! its first page and within the bound is read on in pages of a hundred,
//! one question each (a review's notes by the review's node id), and every
//! page names the pull request's update time: a time, a count or a cursor
//! that moved, or an item read twice, is `Unread(Inconsistent)`, never a
//! list of two moments.
//!
//! What it holds to:
//! - the body and every comment are read without our markers by slice 5's
//!   reader; a comment keeps its markers, typed. A pull request is no
//!   blueprint, so no marker is set aside as another item's: one that
//!   names an issue counts on the pull request that holds it;
//! - every review, in GitHub's order: a review's verdict as GitHub says
//!   it, `DISMISSED` and `PENDING` (and a word GitHub adds) `Unknown`,
//!   which is never an approval. Which review of a reviewer counts is the
//!   consumer's to take (P3: the latest of each); its notes are its own
//!   text, when it has one, as a note on the whole change, then its notes
//!   on files;
//! - the bound holds the files, the reviews, the comments, and every
//!   review's notes on files together;
//! - every account by `account_of`, with the site's bot id (the Ours rule).

use std::collections::BTreeSet;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tehas_ports::{
    Bound, Change, ChangeNo, ChangedFile, Comment, CommentId, Outcome, RepoPath, Review,
    ReviewNote, Unread, Verdict, WebLink,
};

use super::super::blueprints::edited;
use super::super::issue_reads::{self, ACCOUNT, PAGE, revision};
use super::super::marker_text;
use super::super::site::Handle;
use super::changes::{Connection, Node, Who, account, at, malformed, node_fields, read_node};

const INCONSISTENT: Outcome = Outcome::Unread(Unread::Inconsistent);
const CUT: Outcome = Outcome::Unread(Unread::Cut);

/// The fields of a changed file.
const FILE: &str = "path additions deletions";

/// The fields of a review's note on a file.
fn note_fields() -> String {
    format!("databaseId path body author {{ {ACCOUNT} }}")
}

/// The fields of a review, its first `$first` notes among them.
fn review_fields() -> String {
    format!(
        "id databaseId state body submittedAt createdAt author {{ {ACCOUNT} }} comments(first: $first) {{ totalCount pageInfo {{ hasNextPage endCursor }} nodes {{ {} }} }}",
        note_fields()
    )
}

/// The fields of a comment.
fn comment_fields() -> String {
    format!(
        "databaseId url body createdAt lastEditedAt author {{ {ACCOUNT} }} editor {{ {ACCOUNT} }}"
    )
}

/// A connection's first `$first`, or its page of `$first` after `$after`.
fn connection(name: &str, after: bool, fields: &str) -> String {
    let after = if after { ", after: $after" } else { "" };
    format!(
        "{name}(first: $first{after}) {{ totalCount pageInfo {{ hasNextPage endCursor }} nodes {{ {fields} }} }}"
    )
}

/// The question `change` asks: the pull request's digest and body, and the
/// first `$first` of its files, reviews and comments.
pub(crate) fn change_query() -> String {
    format!(
        "query($owner: String!, $name: String!, $number: Int!, $first: Int!) {{ repository(owner: $owner, name: $name) {{ databaseId pullRequest(number: $number) {{ {} {} {} {} }} }} }}",
        node_fields(true),
        connection("files", false, FILE),
        connection("reviews", false, &review_fields()),
        connection("comments", false, &comment_fields()),
    )
}

/// One of the lists a pull request holds, as a page past the first asks
/// for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum List {
    Files,
    Reviews,
    Comments,
}

impl List {
    fn name(self) -> &'static str {
        match self {
            List::Files => "files",
            List::Reviews => "reviews",
            List::Comments => "comments",
        }
    }

    fn fields(self) -> String {
        match self {
            List::Files => FILE.to_owned(),
            List::Reviews => review_fields(),
            List::Comments => comment_fields(),
        }
    }
}

/// The question of a page of one of the pull request's lists, after
/// `$after`, with the pull request's update time.
pub(crate) fn page_query(list: List) -> String {
    format!(
        "query($owner: String!, $name: String!, $number: Int!, $first: Int!, $after: String!) {{ repository(owner: $owner, name: $name) {{ pullRequest(number: $number) {{ number updatedAt {} }} }} }}",
        connection(list.name(), true, &list.fields())
    )
}

/// The question of a page of a review's notes past its first, by the
/// review's node id, with the pull request's update time.
pub(crate) fn notes_query() -> String {
    format!(
        "query($id: ID!, $first: Int!, $after: String!) {{ node(id: $id) {{ ... on PullRequestReview {{ pullRequest {{ number updatedAt }} {} }} }} }}",
        connection("comments", true, &note_fields())
    )
}

/// The variables of `change`'s question, and of a page of one of its
/// lists past the first (`after`).
#[derive(Serialize)]
pub(crate) struct ChangeVars<'a> {
    owner: &'a str,
    name: &'a str,
    number: u64,
    first: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    after: Option<&'a str>,
}

/// The variables of `change`'s question.
pub(crate) fn change_vars<'a>(
    owner: &'a str,
    name: &'a str,
    no: ChangeNo,
    bound: Bound,
) -> ChangeVars<'a> {
    ChangeVars {
        owner,
        name,
        number: no.get(),
        first: first(bound),
        after: None,
    }
}

/// The variables of a page of a list past its first.
pub(crate) fn page_vars<'a>(
    owner: &'a str,
    name: &'a str,
    no: ChangeNo,
    after: &'a str,
) -> ChangeVars<'a> {
    ChangeVars {
        owner,
        name,
        number: no.get(),
        first: PAGE as u32,
        after: Some(after),
    }
}

/// The variables of a page of a review's notes past its first.
#[derive(Serialize)]
pub(crate) struct NotesVars<'a> {
    id: &'a str,
    first: u32,
    after: &'a str,
}

/// The variables of a page of a review's notes past its first.
pub(crate) fn notes_vars<'a>(review: &'a str, after: &'a str) -> NotesVars<'a> {
    NotesVars {
        id: review,
        first: PAGE as u32,
        after,
    }
}

/// How many of each list the first question asks for: the bound, up to a
/// page.
fn first(bound: Bound) -> u32 {
    bound.get().min(PAGE as u32)
}

#[derive(Deserialize)]
struct Data {
    repository: Option<Repo>,
}

#[derive(Deserialize)]
struct Repo {
    #[serde(rename = "databaseId")]
    id: u64,
    #[serde(rename = "pullRequest")]
    pull: Option<Whole>,
}

/// The pull request as the first question gives it.
#[derive(Deserialize)]
struct Whole {
    #[serde(flatten)]
    node: Node,
    files: Connection<File>,
    reviews: Connection<ReviewNode>,
    comments: Connection<CommentNode>,
}

#[derive(Deserialize)]
struct File {
    path: String,
    additions: u32,
    deletions: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewNode {
    id: String,
    database_id: u64,
    state: String,
    #[serde(default)]
    body: String,
    submitted_at: Option<String>,
    created_at: String,
    author: Option<Who>,
    comments: Connection<NoteNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NoteNode {
    database_id: u64,
    path: Option<String>,
    body: String,
    author: Option<Who>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentNode {
    database_id: u64,
    url: String,
    body: String,
    created_at: String,
    last_edited_at: Option<String>,
    author: Option<issue_reads::Who>,
    editor: Option<issue_reads::Who>,
}

/// A page of one list, past its first.
#[derive(Deserialize)]
struct PageData<T> {
    repository: Option<PageRepo<T>>,
}

#[derive(Deserialize)]
struct PageRepo<T> {
    #[serde(rename = "pullRequest")]
    pull: Option<PagePull<T>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PagePull<T> {
    number: u64,
    updated_at: String,
    #[serde(alias = "files", alias = "reviews", alias = "comments")]
    list: Connection<T>,
}

#[derive(Deserialize)]
struct NotesData {
    node: Option<NotesNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotesNode {
    pull_request: Moment,
    comments: Connection<NoteNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Moment {
    number: u64,
    updated_at: String,
}

/// A review's verdict from GitHub's state. A dismissed or pending review,
/// and a state GitHub adds, is `Unknown`: never an approval.
pub(crate) fn verdict(state: &str) -> Verdict {
    match state {
        "APPROVED" => Verdict::Approved,
        "CHANGES_REQUESTED" => Verdict::ChangesAsked,
        "COMMENTED" => Verdict::Commented,
        _ => Verdict::Unknown,
    }
}

/// The page after `page`, or None after its last. A list whose pages end
/// short of its count, or say more with no cursor, moved or is malformed.
fn next_of<T>(list: &Connection<T>, held: usize) -> Result<Option<String>, Outcome> {
    let page = list.page.as_ref().ok_or_else(malformed)?;
    match (page.more, &page.cursor) {
        (false, _) if held as u64 == list.total => Ok(None),
        (false, _) => Err(INCONSISTENT),
        (true, None) => Err(malformed()),
        (true, Some(_)) if held as u64 >= list.total => Err(INCONSISTENT),
        (true, Some(c)) => Ok(Some(c.clone())),
    }
}

/// A list held to `bound` on its first page's count: past it,
/// `Unread(Cut)` before any more is asked.
fn within<T>(list: &Connection<T>, bound: u64) -> Result<(), Outcome> {
    if list.total > bound {
        return Err(CUT);
    }
    Ok(())
}

impl Handle {
    /// Every item of a list, its first page `first` and the pages after
    /// it, each read by `page` from a cursor and checked to be of the same
    /// moment `updated`; `key` names an item, so none is read twice.
    fn all_of<T, K: Ord>(
        &mut self,
        first: Connection<T>,
        key: impl Fn(&T) -> K,
        mut page: impl FnMut(&mut Handle, &str) -> Result<(u64, String, Connection<T>), Outcome>,
        no: ChangeNo,
        updated: &str,
    ) -> Result<Vec<T>, Outcome> {
        let total = first.total;
        let mut cursors = BTreeSet::new();
        let mut keys = BTreeSet::new();
        let mut next = next_of(&first, first.nodes.len())?;
        let mut items = Vec::new();
        for item in first.nodes {
            if !keys.insert(key(&item)) {
                return Err(INCONSISTENT);
            }
            items.push(item);
        }
        while let Some(cursor) = next {
            if !cursors.insert(cursor.clone()) {
                return Err(INCONSISTENT);
            }
            self.within()?;
            let (number, at, list) = page(self, &cursor)?;
            if number != no.get() || at != updated || list.total != total {
                return Err(INCONSISTENT);
            }
            if list.nodes.is_empty() {
                return Err(INCONSISTENT);
            }
            let held = items.len() + list.nodes.len();
            next = next_of(&list, held)?;
            for item in list.nodes {
                if !keys.insert(key(&item)) {
                    return Err(INCONSISTENT);
                }
                items.push(item);
            }
        }
        Ok(items)
    }

    /// A page past the first of one of the pull request's lists.
    fn list_page<T: DeserializeOwned>(
        &mut self,
        list: List,
        no: ChangeNo,
        after: &str,
    ) -> Result<(u64, String, Connection<T>), Outcome> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let data: PageData<T> =
            self.graphql_read(&page_query(list), &page_vars(&owner, &name, no, after))?;
        let pull = data
            .repository
            .ok_or_else(malformed)?
            .pull
            .ok_or(INCONSISTENT)?;
        Ok((pull.number, pull.updated_at, pull.list))
    }

    /// A page past the first of a review's notes.
    fn notes_page(
        &mut self,
        review: &str,
        after: &str,
    ) -> Result<(u64, String, Connection<NoteNode>), Outcome> {
        let data: NotesData = self.graphql_read(&notes_query(), &notes_vars(review, after))?;
        let node = data.node.ok_or(INCONSISTENT)?;
        Ok((
            node.pull_request.number,
            node.pull_request.updated_at,
            node.comments,
        ))
    }

    /// Pull request `no` read whole within `bound`.
    pub(super) fn read_change(&mut self, no: ChangeNo, bound: Bound) -> Result<Change, Outcome> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let project = format!("{owner}/{name}");
        let bot = self.shared.bot();
        let data: Data =
            self.graphql_read(&change_query(), &change_vars(&owner, &name, no, bound))?;
        let repo = data.repository.ok_or_else(malformed)?;
        // GitHub names a number it holds no pull request of in an error,
        // which `graphql_read` reads as `NotFound`; a null with none is no
        // answer.
        let whole = repo.pull.ok_or_else(malformed)?;
        if whole.node.number != no.get() {
            return Err(INCONSISTENT);
        }
        let limit = u64::from(bound.get());
        within(&whole.files, limit)?;
        within(&whole.reviews, limit)?;
        within(&whole.comments, limit)?;
        let updated = whole.node.updated_at.clone();
        let mut digest = read_node(whole.node, repo.id, &project, bot)?;
        let body = digest.body.clone().unwrap_or_default();
        let files = self.all_of(
            whole.files,
            |f: &File| f.path.clone(),
            |h, c| h.list_page(List::Files, no, c),
            no,
            &updated,
        )?;
        let reviews = self.all_of(
            whole.reviews,
            |r: &ReviewNode| r.database_id,
            |h, c| h.list_page(List::Reviews, no, c),
            no,
            &updated,
        )?;
        let notes: u64 = reviews.iter().map(|r| r.comments.total).sum();
        if notes > limit {
            return Err(CUT);
        }
        let comments = self.all_of(
            whole.comments,
            |c: &CommentNode| c.database_id,
            |h, c| h.list_page(List::Comments, no, c),
            no,
            &updated,
        )?;
        let mut change = Change::new(digest.clone());
        change.body = body;
        change.files = files
            .into_iter()
            .map(|f| {
                let mut file = ChangedFile::new(RepoPath::new(f.path).map_err(|_| malformed())?);
                file.added = f.additions;
                file.deleted = f.deletions;
                Ok(file)
            })
            .collect::<Result<_, Outcome>>()?;
        let mut read = Vec::with_capacity(reviews.len());
        for r in reviews {
            read.push(self.review(r, no, &updated, bot)?);
        }
        change.reviews = read;
        change.comments = comments
            .iter()
            .map(|c| comment(c, bot))
            .collect::<Result<_, Outcome>>()?;
        // The digest's body is the change's, read once.
        digest.body = Some(change.body.clone());
        change.digest = digest;
        Ok(change)
    }

    /// One review, its notes on files read on past their first page.
    fn review(
        &mut self,
        r: ReviewNode,
        no: ChangeNo,
        updated: &str,
        bot: Option<u64>,
    ) -> Result<Review, Outcome> {
        let at = at(r.submitted_at.as_deref().unwrap_or(&r.created_at))?;
        let mut review = Review::new(verdict(&r.state), at);
        review.by = account(r.author, bot);
        let id = r.id;
        let on_files = self.all_of(
            r.comments,
            |n: &NoteNode| n.database_id,
            |h, c| h.notes_page(&id, c),
            no,
            updated,
        )?;
        let mut notes = Vec::with_capacity(on_files.len() + 1);
        let text = marker_text::read(&r.body, None).text;
        if !text.trim().is_empty() {
            let mut note = ReviewNote::default();
            note.by = review.by.clone();
            note.body = text;
            notes.push(note);
        }
        for n in on_files {
            let mut note = ReviewNote::default();
            note.by = account(n.author, bot);
            note.path = match n.path {
                Some(p) => Some(RepoPath::new(p).map_err(|_| malformed())?),
                None => None,
            };
            note.body = marker_text::read(&n.body, None).text;
            notes.push(note);
        }
        review.notes = notes;
        Ok(review)
    }
}

/// One comment of the pull request, without our markers and with them.
fn comment(c: &CommentNode, bot: Option<u64>) -> Result<Comment, Outcome> {
    let read = marker_text::read(&c.body, None);
    let (editor, edited) = edited(c.last_edited_at.as_deref(), c.editor.as_ref(), bot)?;
    let mut comment = Comment::new(
        CommentId::new(c.database_id.to_string()),
        at(&c.created_at)?,
        revision(&[&c.body]),
        WebLink::new(c.url.clone()).map_err(|_| malformed())?,
    );
    comment.author = c.author.as_ref().map(|a| issue_reads::account(a, bot));
    comment.editor = editor;
    comment.edited = edited;
    comment.body = read.text;
    comment.markers = read.markers;
    Ok(comment)
}
