//! `CodeHostWrites::propose` on GitHub: files committed on a branch from a
//! base, and a pull request opened for them, idempotent by its inputs.
//!
//! One GraphQL question reads first (`PROPOSE`): the branch's head commit,
//! the base commit and its tree, and the pull requests from the branch,
//! newest first, each with its commits, base, title and body. What the
//! read alone decides is decided there, with nothing sent: an open pull
//! request that cannot be the proposal's, and a branch `takeover` does not
//! let move when no pull request could be the proposal's. Otherwise the
//! tree is made, from the base's tree and the files (`POST git/trees`; a
//! file that is not UTF-8 goes first as a blob), so the proposal's own
//! commit can be told by its tree: a proposal pressed twice makes its tree
//! again, unreferenced, and sends nothing more. Each file is written as a
//! plain file (mode 100644), as the workshop's bump writes them today.
//!
//! "The same inputs" is read as the same commit and the same change: one
//! parent, the base; the tree of the base and the files; the message as
//! `propose` writes it (the message and one line end), compared once the
//! spaces, tabs and line ends at the end are taken off, as GitHub gives a
//! message back without its last line end; and a pull request into the
//! change's base, of its title and of the body `propose` writes, its body
//! compared the same way. So:
//! - an open pull request from the branch that is that is the answer, with
//!   only the tree sent: pressed twice, the open pull request, never a
//!   second; an open pull request of anything else is `Refused(Exists)`;
//! - a merged one that is that is the answer too;
//! - a branch at that commit with no pull request at it (an earlier ask
//!   that stopped before its pull request) gets its pull request;
//! - a branch at that commit whose pull request was closed unmerged moves
//!   to a fresh commit of the same files and a new pull request opens: the
//!   branch is the proposal's own, so `takeover` is not asked;
//! - any other branch is moved only as `takeover` says, read from the
//!   branch's commits past the base (GitHub's compare):
//!   - `Never`: `Refused(Exists)`;
//!   - `OwnWithoutChange`: every commit past the base is by this handle's
//!     account (the factory's by tehas's one rule of `Ours`, a person's by
//!     their login), all of them held in one compare;
//!   - `SameShape { message }`: exactly one commit past the base's
//!     history, of one parent, whose message is `message` once the spaces,
//!     tabs and line ends at the end of each are taken off, whoever wrote
//!     it; the base may have moved on since that commit was made.
//!
//! The commit goes first, then the branch (made, or moved with force), then
//! the pull request. A branch made or moved that may have landed, or one
//! GitHub says is there, is read again: at the new commit, it is done. A
//! pull request that may have been opened is looked for among the branch's
//! open ones by the new commit. Nothing is sent twice. A move with force
//! takes no condition on GitHub: a push between the read and the move is
//! overwritten, the window the workshop's bump has today.

use serde::{Deserialize, Serialize};
use tehas_ports::{
    AccountKind, Applied, Blobs, Branch, ChangeNo, CommitId, Got, Outcome, Posted, Proposal,
    ProposalPart, Proposed, Refusal, RepoPath, Takeover, WebLink,
};

use super::super::identity::{account_of, login, read};
use super::super::issue_reads::{INCONSISTENT, MALFORMED, Page};
use super::super::site::{Cred, Handle};
use super::super::ticket_writes::{invalid, unsent};
use super::{OpenBody, Opened, RefBody, RefMade, blob, change_body, commit_id, maybe, stopped};
use crate::{Method, encoded};

/// The question `propose` reads first.
pub(crate) const PROPOSE: &str = "query($owner: String!, $name: String!, $ref: String!, $branch: String!, $base: String!) { repository(owner: $owner, name: $name) { ref(qualifiedName: $ref) { target { oid ... on Commit { message tree { oid } parents(first: 2) { totalCount nodes { oid } } } } } base: object(expression: $base) { oid ... on Commit { tree { oid } } } pullRequests(headRefName: $branch, first: 100, states: [OPEN, CLOSED, MERGED], orderBy: {field: CREATED_AT, direction: DESC}) { totalCount nodes { number state isCrossRepository headRefOid baseRefName title body url commits(first: 2) { totalCount nodes { commit { oid message tree { oid } parents(first: 2) { totalCount nodes { oid } } } } } } } } }";

/// The variables of `PROPOSE`.
#[derive(Serialize)]
pub(crate) struct ProposeAsk<'a> {
    pub(crate) owner: &'a str,
    pub(crate) name: &'a str,
    #[serde(rename = "ref")]
    pub(crate) qualified: String,
    pub(crate) branch: &'a str,
    pub(crate) base: &'a str,
}

#[derive(Deserialize)]
struct ProposeData {
    repository: Option<ProposeRepo>,
}

#[derive(Deserialize)]
struct ProposeRepo {
    #[serde(rename = "ref")]
    found: Option<RefNode>,
    base: Option<BaseNode>,
    #[serde(rename = "pullRequests")]
    pulls: Page<PullNode>,
}

#[derive(Deserialize)]
struct RefNode {
    target: Option<Shape>,
}

#[derive(Deserialize)]
struct BaseNode {
    oid: String,
    #[serde(default)]
    tree: Option<Oid>,
}

/// A commit as the question gives it: what tells the proposal's own.
#[derive(Deserialize, Clone)]
struct Shape {
    oid: String,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    tree: Option<Oid>,
    #[serde(default)]
    parents: Option<Parents>,
}

#[derive(Deserialize, Clone)]
struct Oid {
    oid: String,
}

#[derive(Deserialize, Clone)]
struct Parents {
    #[serde(rename = "totalCount")]
    total: u64,
    nodes: Vec<Oid>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    number: u64,
    state: String,
    is_cross_repository: bool,
    head_ref_oid: String,
    base_ref_name: String,
    title: String,
    body: String,
    url: String,
    commits: Page<CommitNode>,
}

#[derive(Deserialize)]
struct CommitNode {
    commit: Shape,
}

/// What the read before a proposal found.
struct Found {
    /// The branch's head, None when there is no such branch.
    tip: Option<Shape>,
    /// The base commit, whole, and its tree.
    base: String,
    base_tree: String,
    /// The pull requests from the branch of this project, newest first.
    pulls: Vec<PullNode>,
}

/// One entry of a tree made: a file by its text, or by a blob's sha.
#[derive(Serialize)]
pub(crate) struct Entry<'a> {
    pub(crate) path: &'a str,
    pub(crate) mode: &'static str,
    #[serde(rename = "type")]
    pub(crate) kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) content: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sha: Option<String>,
}

/// The body of a tree made over the base's.
#[derive(Serialize)]
pub(crate) struct TreeBody<'a> {
    pub(crate) base_tree: &'a str,
    pub(crate) tree: Vec<Entry<'a>>,
}

/// The body of a blob made.
#[derive(Serialize)]
pub(crate) struct BlobBody {
    pub(crate) content: String,
    pub(crate) encoding: &'static str,
}

/// The body of a commit made.
#[derive(Serialize)]
pub(crate) struct CommitBody<'a> {
    pub(crate) message: &'a str,
    pub(crate) tree: &'a str,
    pub(crate) parents: [&'a str; 1],
}

/// The body of a branch moved.
#[derive(Serialize)]
pub(crate) struct MoveBody<'a> {
    pub(crate) sha: &'a str,
    pub(crate) force: bool,
}

#[derive(Deserialize)]
struct Sha {
    sha: String,
}

#[derive(Deserialize)]
struct CommitMade {
    sha: String,
    tree: Sha,
    parents: Vec<Sha>,
}

/// The message `propose` writes: as given, with one line end after it.
pub(crate) fn written(message: &str) -> String {
    format!("{message}\n")
}

/// Two commit messages compare as bytes once the spaces, tabs and line
/// ends at the end of each are taken off; nothing else is folded.
pub(crate) fn same_message(a: &str, b: &str) -> bool {
    let end: &[char] = &[' ', '\t', '\n', '\r'];
    a.trim_end_matches(end) == b.trim_end_matches(end)
}

/// The mode GitHub writes a plain file with.
const FILE: &str = "100644";

impl Shape {
    /// The one parent's oid, when it has exactly one.
    fn one_parent(&self) -> Option<&str> {
        match &self.parents {
            Some(p) if p.total == 1 && p.nodes.len() == 1 => Some(&p.nodes[0].oid),
            _ => None,
        }
    }

    /// Whether this commit may be the proposal's own, as far as the read
    /// alone tells: one parent, the base, and the message as `propose`
    /// writes it. GitHub gives a message back without its last line end.
    fn may_be(&self, base: &str, message: &str) -> bool {
        self.one_parent()
            .is_some_and(|p| p.eq_ignore_ascii_case(base))
            && self
                .message
                .as_deref()
                .is_some_and(|m| same_message(m, message))
    }

    /// Whether this commit is the proposal's own: as `may_be`, and of the
    /// tree.
    fn is(&self, base: &str, tree: &str, message: &str) -> bool {
        self.may_be(base, message) && self.tree.as_ref().is_some_and(|t| t.oid == tree)
    }
}

impl PullNode {
    /// The pull request's one commit, if it has exactly one and it is the
    /// head GitHub names.
    fn one_commit(&self) -> Option<&Shape> {
        if self.commits.total_count != Some(1) {
            return None;
        }
        match self.commits.nodes.as_slice() {
            [Some(c)] if c.commit.oid.eq_ignore_ascii_case(&self.head_ref_oid) => Some(&c.commit),
            _ => None,
        }
    }

    /// Whether this pull request is the proposal's change: into its base,
    /// of its title, and of the body `propose` writes.
    fn fits(&self, p: &Proposal, body: &str) -> bool {
        self.base_ref_name == p.change.base.as_str()
            && self.title == p.change.title
            && same_message(&self.body, body)
    }

    /// Whether this pull request may be the proposal's, as far as the read
    /// alone tells.
    fn may_be(&self, p: &Proposal, base: &str, body: &str, message: &str) -> bool {
        self.fits(p, body) && self.one_commit().is_some_and(|c| c.may_be(base, message))
    }

    fn proposed(&self) -> Got<Proposed> {
        let no = ChangeNo::new(self.number).ok_or(MALFORMED)?;
        let link = WebLink::new(self.url.clone()).map_err(|_| MALFORMED)?;
        Ok(Proposed::new(
            Posted::new(no, link),
            commit_id(&self.head_ref_oid)?,
        ))
    }
}

impl Handle {
    pub(crate) fn propose_of(
        &mut self,
        p: &Proposal,
        files: &dyn Blobs,
    ) -> Result<Proposed, Applied<ProposalPart>> {
        let first = |o: Outcome| stopped(ProposalPart::Branch, Vec::new(), o);
        self.within().map_err(first)?;
        match &p.takeover {
            Takeover::Never | Takeover::OwnWithoutChange | Takeover::SameShape { .. } => {}
            // A rule this copy does not know: refused before any request.
            _ => return Err(first(invalid())),
        }
        self.may_write(super::Op::Propose).map_err(first)?;
        let body = change_body(&p.change).map_err(first)?;
        if p.change.head != p.branch
            || p.change.base == p.branch
            || p.change.title.trim().is_empty()
            || p.message.trim().is_empty()
            || p.files.is_empty()
        {
            return Err(first(invalid()));
        }
        let mut bytes = Vec::new();
        for (path, sum) in &p.files {
            bytes.push((path.clone(), blob(files, sum).map_err(first)?));
        }
        let message = written(&p.message);
        let found = self.propose_read(p).map_err(|o| first(unsent(o)))?;
        let may_be = |x: &PullNode| x.may_be(p, &found.base, &body, &message);
        let open = found.pulls.iter().find(|x| x.state == "OPEN");
        if open.is_some_and(|x| !may_be(x)) {
            return Err(first(Outcome::Refused(Refusal::Exists)));
        }
        let merged_may_be = found.pulls.iter().any(|x| x.state == "MERGED" && may_be(x));
        // A branch no pull request could answer for, and that cannot be the
        // proposal's own: `takeover` decides from reads alone.
        let mut asked = false;
        if let Some(tip) = &found.tip
            && open.is_none()
            && !merged_may_be
            && !tip.may_be(&found.base, &message)
        {
            self.may_move(p, tip, &found.base).map_err(first)?;
            asked = true;
        }
        let tree = self
            .make_tree(&found.base_tree, &bytes)
            .map_err(|o| stopped(ProposalPart::Commit, Vec::new(), o))?;
        let own = |c: &Shape| c.is(&found.base, &tree, &message);
        if let Some(open) = open {
            return match open.one_commit() {
                Some(c) if own(c) => open.proposed().map_err(first),
                _ => Err(first(Outcome::Refused(Refusal::Exists))),
            };
        }
        let merged = found
            .pulls
            .iter()
            .find(|x| x.state == "MERGED" && x.fits(p, &body) && x.one_commit().is_some_and(own));
        if let Some(m) = merged {
            return m.proposed().map_err(first);
        }
        let mut done = Vec::new();
        let head = match &found.tip {
            None => {
                let head = self
                    .make_commit(&tree, &found.base, &message)
                    .map_err(|o| stopped(ProposalPart::Commit, Vec::new(), o))?;
                done.push(ProposalPart::Commit);
                self.make_branch(&p.branch, &head)
                    .map_err(|o| stopped(ProposalPart::Branch, done.clone(), o))?;
                head
            }
            Some(tip)
                if own(tip)
                    && !found
                        .pulls
                        .iter()
                        .any(|x| x.head_ref_oid.eq_ignore_ascii_case(&tip.oid)) =>
            {
                commit_id(&tip.oid).map_err(first)?
            }
            Some(tip) => {
                if !own(tip) && !asked {
                    self.may_move(p, tip, &found.base).map_err(first)?;
                }
                let head = self
                    .make_commit(&tree, &found.base, &message)
                    .map_err(|o| stopped(ProposalPart::Commit, Vec::new(), o))?;
                done.push(ProposalPart::Commit);
                self.move_branch(&p.branch, &head)
                    .map_err(|o| stopped(ProposalPart::Branch, done.clone(), o))?;
                head
            }
        };
        if done.contains(&ProposalPart::Commit) {
            done.push(ProposalPart::Branch);
        }
        self.open_proposal(p, &body, &head)
            .map_err(|o| stopped(ProposalPart::Change, done, o))
    }

    /// The read before a proposal. A base GitHub holds no commit of is
    /// `Refused(Invalid)`, as tehas-ports' fake answers it.
    fn propose_read(&mut self, p: &Proposal) -> Got<Found> {
        let (owner, name) = (self.shared.owner.clone(), self.shared.name.clone());
        let ask = ProposeAsk {
            owner: &owner,
            name: &name,
            qualified: format!("refs/heads/{}", p.branch.as_str()),
            branch: p.branch.as_str(),
            base: p.base.as_str(),
        };
        let data: ProposeData = self.graphql_read(PROPOSE, &ask)?;
        let repo = data.repository.ok_or(MALFORMED)?;
        let base = repo.base.ok_or_else(invalid)?;
        let base_tree = base.tree.ok_or_else(invalid)?.oid;
        let short = p.base.as_str().to_ascii_lowercase();
        if !base.oid.to_ascii_lowercase().starts_with(&short) {
            return Err(INCONSISTENT);
        }
        let tip = match repo.found {
            None => None,
            Some(r) => {
                let t = r.target.ok_or(MALFORMED)?;
                if t.message.is_none() || t.tree.is_none() || t.parents.is_none() {
                    // A branch names a commit, always.
                    return Err(MALFORMED);
                }
                Some(t)
            }
        };
        let pulls = repo
            .pulls
            .one_page()?
            .into_iter()
            .filter(|x| !x.is_cross_repository)
            .collect();
        Ok(Found {
            tip,
            base: base.oid,
            base_tree,
            pulls,
        })
    }

    /// Whether `takeover` lets the branch at `tip` move: else
    /// `Refused(Exists)`. Read from GitHub's compare of the tip to the
    /// base; its failure is its outcome, nothing sent.
    fn may_move(&mut self, p: &Proposal, tip: &Shape, base: &str) -> Got<()> {
        let exists = Err(Outcome::Refused(Refusal::Exists));
        let base = commit_id(base)?;
        let at = commit_id(&tip.oid)?;
        match &p.takeover {
            Takeover::SameShape { message } => {
                let shaped = tip.one_parent().is_some()
                    && tip
                        .message
                        .as_deref()
                        .is_some_and(|m| same_message(m, message));
                if !shaped {
                    return exists;
                }
                let c = self.compared(&base, &at).map_err(unsent)?;
                if c.ahead_by == 1 { Ok(()) } else { exists }
            }
            Takeover::OwnWithoutChange => {
                let c = self.compared(&base, &at).map_err(unsent)?;
                let whole =
                    c.total_commits == c.commits.len() as u64 && c.ahead_by == c.total_commits;
                if whole && c.commits.iter().all(|k| self.by_me(k.author.as_ref())) {
                    Ok(())
                } else {
                    exists
                }
            }
            Takeover::Never => exists,
            _ => Err(invalid()),
        }
    }

    /// Whether a commit's account is this handle's: the factory's by
    /// tehas's one rule of `Ours`, a person's by their login folded once.
    /// A commit GitHub ties to no account is no one's.
    fn by_me(&self, who: Option<&super::super::code_host::refs::CommitAccount>) -> bool {
        let Some(a) = who else {
            return false;
        };
        match &self.cred {
            Cred::Ours(_) | Cred::Given(..) => {
                account_of(&a.login, a.kind.as_deref(), a.id, self.shared.bot()).kind
                    == AccountKind::Ours
            }
            Cred::Person(key, _) => self
                .shared
                .keyring
                .login(key)
                .is_some_and(|mine| login(&mine).0 == login(&a.login).0),
            // The operator's login is not read, and the operator is never
            // ours: no commit is told as theirs.
            Cred::Operator(_) | Cred::Deploy(_) | Cred::Anonymous => false,
        }
    }

    /// The tree of the base's tree and the files: a UTF-8 file by its text,
    /// any other first as a blob.
    fn make_tree(&mut self, base_tree: &str, files: &[(RepoPath, Vec<u8>)]) -> Got<String> {
        use base64::Engine;
        let mut shas = Vec::new();
        for (_, bytes) in files {
            if std::str::from_utf8(bytes).is_ok() {
                shas.push(None);
                continue;
            }
            let body = BlobBody {
                content: base64::engine::general_purpose::STANDARD.encode(bytes),
                encoding: "base64",
            };
            let path = format!("{}/git/blobs", self.repo_path());
            let answer = self.judged_write(Method::POST, path, &body)?;
            let made: Sha = read(&answer.body)?;
            shas.push(Some(commit_id(&made.sha)?.as_str().to_owned()));
        }
        let tree = files
            .iter()
            .zip(shas)
            .map(|((path, bytes), sha)| Entry {
                path: path.as_str(),
                mode: FILE,
                kind: "blob",
                content: if sha.is_none() {
                    std::str::from_utf8(bytes).ok()
                } else {
                    None
                },
                sha,
            })
            .collect();
        let path = format!("{}/git/trees", self.repo_path());
        let body = TreeBody { base_tree, tree };
        let answer = self.judged_write(Method::POST, path, &body)?;
        let made: Sha = read(&answer.body)?;
        Ok(commit_id(&made.sha)?.as_str().to_owned())
    }

    /// The commit of `tree` on `base`, with `message`, held to what was
    /// asked.
    fn make_commit(&mut self, tree: &str, base: &str, message: &str) -> Got<CommitId> {
        let path = format!("{}/git/commits", self.repo_path());
        let body = CommitBody {
            message,
            tree,
            parents: [base],
        };
        let answer = self.judged_write(Method::POST, path, &body)?;
        let made: CommitMade = read(&answer.body)?;
        let parents: Vec<&str> = made.parents.iter().map(|s| s.sha.as_str()).collect();
        if made.tree.sha != tree || parents.len() != 1 || !parents[0].eq_ignore_ascii_case(base) {
            return Err(INCONSISTENT);
        }
        commit_id(&made.sha)
    }

    /// Whether the branch is at `head` now, by a read.
    fn branch_at(&mut self, branch: &Branch, head: &CommitId) -> Got<Option<()>> {
        let at = self.branch_of(branch)?;
        Ok(at
            .is_some_and(|c| c.as_str().eq_ignore_ascii_case(head.as_str()))
            .then_some(()))
    }

    /// The branch made at `head`. One GitHub says is there, or one that may
    /// have been made, is read again: at `head`, it is done.
    fn make_branch(&mut self, branch: &Branch, head: &CommitId) -> Got<()> {
        let path = format!("{}/git/refs", self.repo_path());
        let qualified = format!("refs/heads/{}", branch.as_str());
        let body = RefBody {
            name: &qualified,
            sha: head.as_str(),
        };
        let sent = self.judged_write(Method::POST, path, &body).and_then(|a| {
            let made: RefMade = read(&a.body)?;
            if made.object.sha.eq_ignore_ascii_case(head.as_str()) {
                Ok(())
            } else {
                Err(INCONSISTENT)
            }
        });
        match sent {
            Err(o) if maybe(&o) || matches!(o, Outcome::Refused(_)) => {
                match self.branch_at(branch, head) {
                    Ok(Some(())) => Ok(()),
                    // Made by another since the read: the branch is theirs.
                    Ok(None) if matches!(o, Outcome::Refused(_)) => {
                        Err(Outcome::Refused(Refusal::Exists))
                    }
                    _ => Err(o),
                }
            }
            other => other,
        }
    }

    /// The branch moved to `head`, with force. One that may have moved is
    /// read again.
    fn move_branch(&mut self, branch: &Branch, head: &CommitId) -> Got<()> {
        let path = format!(
            "{}/git/refs/heads/{}",
            self.repo_path(),
            branch
                .as_str()
                .split('/')
                .map(encoded)
                .collect::<Vec<_>>()
                .join("/")
        );
        let body = MoveBody {
            sha: head.as_str(),
            force: true,
        };
        let sent = self.judged_write(Method::PATCH, path, &body).and_then(|a| {
            let made: RefMade = read(&a.body)?;
            if made.object.sha.eq_ignore_ascii_case(head.as_str()) {
                Ok(())
            } else {
                Err(INCONSISTENT)
            }
        });
        self.settle(sent, |h| h.branch_at(branch, head))
    }

    /// The pull request of the proposal, opened at `head`. One that may
    /// have been opened is looked for among the branch's open pull
    /// requests by `head`.
    fn open_proposal(&mut self, p: &Proposal, body: &str, head: &CommitId) -> Got<Proposed> {
        let open = OpenBody {
            title: &p.change.title,
            head: p.branch.as_str(),
            base: p.change.base.as_str(),
            body,
            draft: p.change.draft,
        };
        let path = format!("{}/pulls", self.repo_path());
        let sent = self.judged_write(Method::POST, path, &open).and_then(|a| {
            let opened: Opened = read(&a.body)?;
            if !opened.head.sha.eq_ignore_ascii_case(head.as_str()) {
                return Err(INCONSISTENT);
            }
            let no = ChangeNo::new(opened.number).ok_or(MALFORMED)?;
            let link = self.pull_link(&opened.html_url, no)?;
            Ok(Proposed::new(Posted::new(no, link), head.clone()))
        });
        self.settle(sent, |h| {
            let found = h.propose_read(p)?;
            let at = found
                .pulls
                .iter()
                .find(|x| x.state == "OPEN" && x.head_ref_oid.eq_ignore_ascii_case(head.as_str()));
            at.map(PullNode::proposed).transpose()
        })
    }
}
