//! The blueprints port's reads on GitHub, `Blueprints`: the project's
//! issues as what a cycle works from, with their comments.
//!
//! Comments are read in pages of a hundred, and every page is held to the
//! issue's comment count: each page gives the same count, each comment is
//! on this issue and comes once, ids rise within and across pages, and a
//! whole read holds exactly the count. A read of more than one page reads
//! the issue again after, and a count or an update time that moved is
//! `Unread(Inconsistent)`. An inconsistent read is read again once, inside
//! the caller's deadline; nothing else is retried.
//!
//! `editor: None` means unedited and nothing else: GitHub's GraphQL names
//! the last editor, and an edited text whose editor GitHub does not give
//! fails the read.

use std::num::NonZeroU32;

use serde::Deserialize;
use tehas_ports::{
    ALL_MAX, Attachment, AttachmentId, Blueprint, BlueprintDelta, BlueprintHit, BlueprintNo,
    Blueprints, Bound, ChangeToken, Comment, CommentId, Cursor, Depth, Did, Edit, Got, Outcome,
    Refusal, Relation, Took, WebLink, Whole, Within,
};

use super::issue_reads::{
    self, ACCOUNT, ByNumber, CUT, INCONSISTENT, Items, MALFORMED, PAGE, Page, Var, Who, account,
    at, of_item, project_vars, revision,
};
use super::marker_text;

/// The fields of a comment.
fn comment_fields() -> String {
    format!(
        "databaseId url body createdAt lastEditedAt author {{ {ACCOUNT} }} editor {{ {ACCOUNT} }} issue {{ number }}"
    )
}

/// How a read takes the comments: the newest n, going back from the
/// newest page, or every one, going on from the oldest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Take {
    /// The newest n, their texts cut when `cut`.
    Last { n: u32, cut: bool },
    /// Every comment, to `bound`.
    All { bound: u32 },
}

impl Take {
    fn of(depth: Depth) -> Take {
        match depth {
            Depth::Cut { notes } => Take::Last {
                n: u32::from(notes),
                cut: true,
            },
            Depth::Last { notes } => Take::Last {
                n: notes.get().min(ALL_MAX.get()),
                cut: false,
            },
            Depth::All => Take::All {
                bound: ALL_MAX.get(),
            },
        }
    }

    /// The arguments of the first page.
    fn first_page(self) -> String {
        match self {
            Take::Last { n, .. } => format!("last: {}", n.clamp(1, PAGE as u32)),
            Take::All { .. } => "first: 100".to_owned(),
        }
    }
}

/// A page of comments, the issue's count and its update time beside it.
fn comments_page(args: &str) -> String {
    format!(
        "updatedAt comments({args}) {{ totalCount pageInfo {{ hasNextPage endCursor hasPreviousPage startCursor }} nodes {{ {} }} }}",
        comment_fields()
    )
}

/// The question `blueprint` asks: the issue and its first page of
/// comments.
pub(crate) fn blueprint_question(take: Take) -> String {
    of_item(
        "",
        &format!(
            "title body state url createdAt lastEditedAt authorAssociation author {{ {ACCOUNT} }} editor {{ {ACCOUNT} }} {}",
            comments_page(&take.first_page())
        ),
    )
}

/// The question `comments` asks first: the first page of comments.
pub(crate) fn comments_first_question(take: Take) -> String {
    of_item("", &comments_page(&take.first_page()))
}

/// The question of a page of comments past the first.
pub(crate) fn comments_question(take: Take) -> String {
    let args = match take {
        Take::Last { .. } => "last: 100, before: $cursor",
        Take::All { .. } => "first: 100, after: $cursor",
    };
    of_item(", $cursor: String", &comments_page(args))
}

/// The question a read of more than one page asks after, to see that
/// nothing moved under it.
pub(crate) fn again_question() -> String {
    of_item("", "updatedAt comments { totalCount }")
}

/// The question `attachments` asks: the issue's body.
pub(crate) fn body_question() -> String {
    of_item("", "body")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentNode {
    database_id: u64,
    url: String,
    body: String,
    created_at: String,
    last_edited_at: Option<String>,
    author: Option<Who>,
    editor: Option<Who>,
    issue: OnIssue,
}

#[derive(Deserialize)]
struct OnIssue {
    number: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BlueprintNode {
    title: String,
    body: String,
    state: String,
    url: String,
    created_at: String,
    last_edited_at: Option<String>,
    author_association: Option<String>,
    author: Option<Who>,
    editor: Option<Who>,
    #[serde(flatten)]
    comments: CommentsNode,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentsNode {
    updated_at: String,
    comments: Page<CommentNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgainNode {
    updated_at: String,
    comments: Count,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: u64,
}

#[derive(Deserialize)]
struct BodyNode {
    body: String,
}

/// The last editor and the time of a text's last edit, both or neither.
/// An edit whose editor GitHub no longer gives, a deleted account, is
/// GitHub's own name for one, `ghost`, of no kind the site says, as
/// tehas reads it: never unedited, and never the factory's.
fn edited(
    when: Option<&str>,
    who: Option<&Who>,
    bot: Option<u64>,
) -> Got<(Option<tehas_ports::Account>, Option<tehas_ports::At>)> {
    match (when, who) {
        (None, _) => Ok((None, None)),
        (Some(t), Some(w)) => Ok((Some(account(w, bot)), Some(at(t)?))),
        (Some(t), None) => {
            let ghost = tehas_ports::Account::new(
                tehas_ports::Realm::CodeHost,
                tehas_ports::Login::new(GHOST),
                tehas_ports::AccountKind::Unknown,
            );
            Ok((Some(ghost), Some(at(t)?)))
        }
    }
}

/// The login GitHub gives a deleted account.
const GHOST: &str = "ghost";

/// GitHub's store of the files a person attaches to a text, and of the
/// images pasted into one, which it names by no file name.
const FILES: &str = "https://github.com/user-attachments/files/";
const PASTED: &str = "https://github.com/user-attachments/assets/";

/// Whether `part` is one segment of a path: not empty, not `.` or `..`,
/// with no slash, plain or encoded.
fn segment(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.contains(['/', '\\'])
        && !part.to_ascii_lowercase().contains("%2f")
        && !part.to_ascii_lowercase().contains("%5c")
}

/// The files `text` links to on GitHub's store, in the order it links
/// them, each once: a named file with its name, a pasted image with none.
pub(crate) fn attachments_of(text: &str) -> Vec<Attachment> {
    let mut out: Vec<Attachment> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("https://github.com/user-attachments/") {
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | '"' | '\'' | '<' | '>' | ']'))
            .unwrap_or(tail.len());
        let link = &tail[..end];
        rest = &tail[end..];
        let name = match (link.strip_prefix(FILES), link.strip_prefix(PASTED)) {
            (Some(path), _) => match path.split_once('/') {
                Some((id, name)) if segment(id) && segment(name) => Some(Some(name.to_owned())),
                _ => None,
            },
            (None, Some(id)) if segment(id) => Some(None),
            _ => None,
        };
        let (Some(name), Ok(web)) = (name, WebLink::new(link)) else {
            continue;
        };
        if out.iter().any(|a| a.link == web) {
            continue;
        }
        let mut a = Attachment::new(AttachmentId::new(link), web);
        a.name = name;
        out.push(a);
    }
    out
}

/// How GitHub words an author's relation to the project. A word this
/// copy does not know is `Unknown`, which counts as none of them.
fn relation(word: &str) -> Relation {
    match word {
        "OWNER" => Relation::Owner,
        "MEMBER" => Relation::Member,
        "COLLABORATOR" => Relation::Collaborator,
        "CONTRIBUTOR" | "FIRST_TIMER" | "FIRST_TIME_CONTRIBUTOR" | "MANNEQUIN" | "NONE" => {
            Relation::Outside
        }
        _ => Relation::Unknown,
    }
}

impl Items {
    /// The one reading of a comment of blueprint `no`.
    fn comment(&self, c: &CommentNode, no: BlueprintNo, cut: bool) -> Got<Comment> {
        if c.issue.number != no.get() {
            return Err(INCONSISTENT);
        }
        let link = WebLink::new(c.url.clone()).map_err(|_| MALFORMED)?;
        let read = marker_text::read(&c.body, Some(no));
        let (editor, edited) = edited(
            c.last_edited_at.as_deref(),
            c.editor.as_ref(),
            self.h.shared.bot(),
        )?;
        let mut comment = Comment::new(
            CommentId::new(c.database_id.to_string()),
            at(&c.created_at)?,
            revision(&[&c.body]),
            link,
        );
        comment.author = c.author.as_ref().map(|a| account(a, self.h.shared.bot()));
        comment.editor = editor;
        comment.edited = edited;
        comment.body = if cut {
            issue_reads::cut(&read.text)
        } else {
            read.text
        };
        comment.markers = read.markers;
        Ok(comment)
    }

    /// The comments `take` takes of blueprint `no`, from `first`, the
    /// first page with the issue's update time, and the pages after it.
    fn comments_of(
        &mut self,
        no: BlueprintNo,
        take: Take,
        first: CommentsNode,
    ) -> Got<Took<Comment>> {
        let n = no.get();
        let total = first.comments.total_count.ok_or(MALFORMED)?;
        let updated = first.updated_at.clone();
        let (want, back, cut) = match take {
            Take::Last { n, cut } => (u64::from(n).min(total), true, cut),
            Take::All { bound } => {
                if total > u64::from(bound) {
                    return Err(CUT);
                }
                (total, false, false)
            }
        };
        let question = comments_question(take);
        let mut nodes: Vec<CommentNode> = Vec::new();
        let mut page = first.comments;
        let mut pages = 1;
        loop {
            if page.total_count != Some(total) {
                return Err(INCONSISTENT);
            }
            let next = if back { page.previous()? } else { page.next()? };
            let held = page.whole()?;
            if held
                .windows(2)
                .any(|w| w[0].database_id >= w[1].database_id)
            {
                return Err(INCONSISTENT);
            }
            if back {
                if let (Some(last), Some(first)) = (held.last(), nodes.first())
                    && last.database_id >= first.database_id
                {
                    return Err(INCONSISTENT);
                }
                let mut older = held;
                older.extend(nodes);
                nodes = older;
            } else {
                if let (Some(last), Some(first)) = (nodes.last(), held.first())
                    && last.database_id >= first.database_id
                {
                    return Err(INCONSISTENT);
                }
                nodes.extend(held);
            }
            let have = u64::try_from(nodes.len()).unwrap_or(u64::MAX);
            if have > total {
                return Err(INCONSISTENT);
            }
            let cursor = match (back, next) {
                (true, _) if have >= want => break,
                (false, None) if have == total => break,
                // The pages and the count disagree: no more pages where the
                // count says more, or more where it says none.
                (_, None) => return Err(INCONSISTENT),
                (false, Some(_)) if have >= total => return Err(INCONSISTENT),
                (_, Some(cursor)) => cursor,
            };
            let mut vars = project_vars(self, Some(n));
            vars.push(("cursor", Var::Text(cursor)));
            let item: ByNumber = self.query(&question, &vars)?;
            page = self.issue::<CommentsNode>(item.item, n)?.comments;
            pages += 1;
        }
        if pages > 1 {
            let vars = project_vars(self, Some(n));
            let item: ByNumber = self.query(&again_question(), &vars)?;
            let again: AgainNode = self.issue(item.item, n)?;
            if again.comments.total_count != total || again.updated_at != updated {
                return Err(INCONSISTENT);
            }
        }
        let skip = nodes
            .len()
            .saturating_sub(usize::try_from(want).unwrap_or(usize::MAX));
        let items = nodes
            .iter()
            .skip(skip)
            .map(|c| self.comment(c, no, cut))
            .collect::<Got<Vec<_>>>()?;
        let mut took = Took::default();
        took.more = u64::try_from(items.len()).unwrap_or(u64::MAX) < total;
        took.items = items;
        Ok(took)
    }

    /// `Blueprints::blueprint`: one question for the issue and its first
    /// page of comments, one for each page after, and one to read the
    /// issue again after more than one page.
    fn blueprint_of(&mut self, no: BlueprintNo, depth: Depth) -> Got<Blueprint> {
        let n = no.get();
        let take = Take::of(depth);
        let vars = project_vars(self, Some(n));
        let item: ByNumber = self.query(&blueprint_question(take), &vars)?;
        let node: BlueprintNode = self.issue(item.item, n)?;
        let link = WebLink::new(node.url.clone()).map_err(|_| MALFORMED)?;
        let open = match node.state.as_str() {
            "OPEN" => true,
            "CLOSED" => false,
            _ => return Err(MALFORMED),
        };
        let (editor, edited) = edited(
            node.last_edited_at.as_deref(),
            node.editor.as_ref(),
            self.h.shared.bot(),
        )?;
        let read = marker_text::read(&node.body, Some(no));
        let mut b = Blueprint::new(
            no,
            at(&node.created_at)?,
            revision(&[&node.title, &node.body]),
            link,
        );
        b.title = node.title;
        b.body = read.text;
        b.open = open;
        b.author = node
            .author
            .as_ref()
            .map(|a| account(a, self.h.shared.bot()));
        b.author_relation = node.author_association.as_deref().map(relation);
        b.editor = editor;
        b.edited = edited;
        b.markers = read.markers;
        b.comments = self.comments_of(no, take, node.comments)?;
        Ok(b)
    }

    fn comments_whole(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Comment>> {
        let n = no.get();
        let take = Take::All { bound: bound.get() };
        let vars = project_vars(self, Some(n));
        let item: ByNumber = self.query(&comments_first_question(take), &vars)?;
        let first: CommentsNode = self.issue(item.item, n)?;
        Ok(Whole::new(self.comments_of(no, take, first)?.items))
    }

    fn not_yet_blueprints<T>(&mut self) -> Got<T> {
        self.answer(|_| Err(Outcome::Refused(Refusal::Unsupported)))
    }
}

impl Blueprints for Items {
    fn blueprint(&mut self, no: BlueprintNo, depth: Depth) -> Got<Blueprint> {
        self.answer(|me| me.settled(|me| me.blueprint_of(no, depth)))
    }

    /// One blueprint read each, in the order asked.
    fn several(&mut self, nos: &[BlueprintNo], depth: Depth) -> Vec<(BlueprintNo, Got<Blueprint>)> {
        nos.iter()
            .map(|no| (*no, self.blueprint(*no, depth)))
            .collect()
    }

    fn comments(&mut self, no: BlueprintNo, bound: Bound) -> Got<Whole<Comment>> {
        self.answer(|me| me.settled(|me| me.comments_whole(no, bound)))
    }

    fn comments_by_id(&mut self, ids: &[CommentId]) -> Vec<(CommentId, Got<Comment>)> {
        ids.iter()
            .map(|id| (id.clone(), self.not_yet_blueprints()))
            .collect()
    }

    fn body_edits(&mut self, _no: BlueprintNo, _bound: Bound) -> Got<Whole<Edit>> {
        self.not_yet_blueprints()
    }

    fn comment_edits(&mut self, _id: &CommentId, _bound: Bound) -> Got<Whole<Edit>> {
        self.not_yet_blueprints()
    }

    fn search(
        &mut self,
        _words: &str,
        _within: Within,
        _open: Option<bool>,
        _first: NonZeroU32,
    ) -> Got<Took<BlueprintHit>> {
        self.not_yet_blueprints()
    }

    /// One question for the body; the files are read out of it by
    /// GitHub's rule for its links.
    fn attachments(&mut self, no: BlueprintNo) -> Got<Whole<Attachment>> {
        self.answer(|me| {
            let n = no.get();
            let vars = project_vars(me, Some(n));
            let item: ByNumber = me.query(&body_question(), &vars)?;
            let node: BodyNode = me.issue(item.item, n)?;
            // The text as `Blueprint.body` gives it: this item's markers out.
            let text = marker_text::read(&node.body, Some(no)).text;
            Ok(Whole::new(attachments_of(&text)))
        })
    }

    /// The files `text` links to, by the rule `attachments` reads a body
    /// by. No request.
    fn attachments_in(&self, text: &str) -> Vec<Attachment> {
        attachments_of(text)
    }

    fn fetch(&mut self, _a: &AttachmentId, _limit: u64, _into: &mut dyn std::io::Write) -> Did {
        self.not_yet_blueprints()
    }

    fn changed(&mut self, _since: Option<&ChangeToken>) -> Got<(bool, ChangeToken)> {
        self.not_yet_blueprints()
    }

    fn delta(&mut self, _from: Option<&Cursor>, _bound: Bound) -> Got<BlueprintDelta> {
        self.not_yet_blueprints()
    }
}
