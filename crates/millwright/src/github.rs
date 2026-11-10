//! GitHub, as millwright reads and writes it: through `gh`, with the token in
//! the environment of each call, never on a command line (rule 5).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use queue::ticket::label;
use serde_json::Value;

use crate::bounded::{self, Kill};
use crate::facts::{Comment, Event, EventKind, Issue};
use crate::file_issue;
use crate::overlap::{Line, Pull, Running};
use crate::pulls::{self, Linked, Note, Titles};
use crate::tickets::{Ticket, TicketComment};

pub trait GitHub {
    /// The account the token is of.
    fn login(&self) -> Result<String, String>;
    /// The open issues that carry `needs-human-attention`.
    fn parked(&self, repo: &str) -> Result<Vec<u64>, String>;
    fn issue(&self, repo: &str, number: u64) -> Result<Issue, String>;
    /// `login` may write to `repo`. Anything GitHub does not confirm is no.
    fn can_write(&self, repo: &str, login: &str) -> bool;
    /// Issues and pull requests updated at or after `since`, oldest first.
    fn tickets(&self, repo: &str, since: Option<&str>) -> Result<Vec<Ticket>, String>;
    /// Issue and pull request comments updated at or after `since`, oldest first.
    fn comments(&self, repo: &str, since: Option<&str>) -> Result<Vec<TicketComment>, String>;
    fn comment(&self, repo: &str, number: u64, body: &str) -> Result<(), String>;
    fn add_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String>;
    /// Make the label if the repository has none of that name.
    fn make_label(&self, repo: &str, label: &str, color: &str, description: &str);
}

/// `gh`, as the account `token` is of, or as `gh` is logged in.
pub struct Gh {
    token: Option<String>,
    program: PathBuf,
    bound: Duration,
}

/// How long one `gh` call waits. A GitHub read answers in seconds; a
/// paginated one in tens of them at worst.
pub const GH_BOUND: Duration = Duration::from_secs(30);

/// The stderr lines a failed `gh` call keeps. gh prints the cause last,
/// after any lines of context.
const CAUSE_LINES: usize = 3;

/// The last `n` non-empty lines of `bytes`, joined on one line.
fn last_lines(bytes: &[u8], n: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    lines[lines.len().saturating_sub(n)..].join("; ")
}

/// Why an answer that should be a list is not: GitHub's own message when it
/// gave one, as a rate limit does.
fn not_a_list(v: &Value) -> String {
    match v.get("message").and_then(Value::as_str) {
        Some(m) => format!("not a list: {m}"),
        None => "not a list".to_owned(),
    }
}

/// `s` percent-encoded for a URL: every byte but the unreserved ones, and
/// `/` kept as it is when `slash`.
fn escape(s: &str, slash: bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || (slash && b == b'/') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

const ISSUE_QUERY: &str = "query($owner: String!, $name: String!, $n: Int!) {
  repository(owner: $owner, name: $name) { issue(number: $n) {
    number state title body lastEditedAt
    labels(first: 100) { nodes { name } }
    timelineItems(last: 250, itemTypes: [LABELED_EVENT, UNLABELED_EVENT, RENAMED_TITLE_EVENT]) {
      nodes { __typename
        ... on LabeledEvent { createdAt actor { login } label { name } }
        ... on UnlabeledEvent { createdAt actor { login } label { name } }
        ... on RenamedTitleEvent { createdAt actor { login } } } }
    comments(last: 100) { nodes { databaseId author { login } createdAt lastEditedAt editor { login } body } }
  } } }";

/// The most open issues or pull requests [`Gh::line`] reads, one page.
/// Past it the line is not read whole, so it is not read at all.
pub const LINE_MAX: u64 = 100;

/// The query [`Gh::line`] sends, its page size [`LINE_MAX`] so the check on
/// `totalCount` and the nodes read cannot drift apart.
pub fn line_query() -> String {
    format!(
        "query($owner: String!, $name: String!, $n: Int!) {{
  repository(owner: $owner, name: $name) {{
    issue(number: $n) {{ body }}
    running: issues(states: OPEN, labels: [\"{running}\"], first: {LINE_MAX}) {{
      totalCount nodes {{ number body }} }}
    ready: issues(states: OPEN, labels: [\"{ready}\"], first: {LINE_MAX}) {{
      totalCount nodes {{ number body }} }}
    pullRequests(states: OPEN, first: {LINE_MAX}) {{ totalCount nodes {{ number
      files(first: 100) {{ totalCount nodes {{ path }} }}
      closingIssuesReferences(first: 50) {{ nodes {{ number }} }} }} }} }} }}",
        running = label::RUNNING,
        ready = label::READY,
    )
}

/// The query [`Titles::pulls`] sends: the open pull requests, each with the
/// issues it closes. Thirty comments reach a handoff, the last things said on
/// an issue that stopped.
pub fn pulls_query() -> String {
    format!(
        "query($owner: String!, $name: String!) {{
  repository(owner: $owner, name: $name) {{
    pullRequests(states: OPEN, first: {LINE_MAX}) {{ totalCount nodes {{
      number title isDraft headRefName headRefOid author {{ __typename login }}
      labels(first: 50) {{ nodes {{ name }} }}
      closingIssuesReferences(first: 5) {{ nodes {{ number
        labels(first: 50) {{ nodes {{ name }} }}
        timelineItems(itemTypes: [LABELED_EVENT], last: 100) {{ nodes {{
          ... on LabeledEvent {{ createdAt label {{ name }} }} }} }}
        comments(last: 30) {{ nodes {{ author {{ __typename login }} body }} }}
      }} }} }} }} }} }}"
    )
}

impl Gh {
    pub fn new(token: String) -> Gh {
        Gh::of(Some(token))
    }

    /// `gh` with the login it has: the person's in a session, the chat's in
    /// its container.
    pub fn ambient() -> Gh {
        Gh::of(None)
    }

    fn of(token: Option<String>) -> Gh {
        Gh {
            token,
            program: PathBuf::from("gh"),
            bound: GH_BOUND,
        }
    }

    /// The same, run as `program` and bounded by `bound`: a `gh` that is not
    /// the one on PATH, or a test's.
    pub fn with_program(self, program: impl Into<PathBuf>, bound: Duration) -> Gh {
        Gh {
            program: program.into(),
            bound,
            ..self
        }
    }

    fn run(&self, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let name = format!("gh {}", args.first().copied().unwrap_or(""));
        let mut cmd = Command::new(&self.program);
        cmd.args(args);
        if let Some(token) = &self.token {
            cmd.env("GH_TOKEN", token).env_remove("GITHUB_TOKEN");
        }
        cmd.env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
        let out = bounded::run(
            &name,
            &mut cmd,
            input.map(str::as_bytes),
            self.bound,
            Kill::Child,
        )
        .map_err(|f| f.why)?;
        if !out.status.success() {
            let status = match out.status.code() {
                Some(code) => format!("exit {code}"),
                None => "killed".to_owned(),
            };
            let cause = last_lines(&out.stderr, CAUSE_LINES);
            return Err(if cause.is_empty() {
                format!("{name}: {status}")
            } else {
                format!("{name}: {status}: {cause}")
            });
        }
        String::from_utf8(out.stdout).map_err(|_| format!("{name}: not UTF-8"))
    }

    fn json(&self, args: &[&str]) -> Result<Value, String> {
        let text = self.run(args, None)?;
        serde_json::from_str(&text).map_err(|e| format!("gh {}: {e}", args.join(" ")))
    }

    /// Every page of a REST list, as one list.
    fn pages(&self, path: &str) -> Result<Vec<Value>, String> {
        match self.json(&["api", "--paginate", "--slurp", path])? {
            Value::Array(pages) => Ok(pages
                .into_iter()
                .flat_map(|p| match p {
                    Value::Array(items) => items,
                    _ => Vec::new(),
                })
                .collect()),
            _ => Err(format!("gh api {path}: not a list")),
        }
    }

    /// A deploy's reads go only as the app's own token. The ambient `gh` is
    /// the caller's own login, so a reader without a token, or with an empty
    /// one, is refused before `gh` runs.
    fn own_token(&self, repo: &str) -> Result<(), String> {
        if self.token.as_deref().is_none_or(|t| t.trim().is_empty()) {
            return Err(format!("{repo}: a deploy read needs the app's own token"));
        }
        if !settings::is_repo(repo) {
            return Err(format!("{repo:?} is not owner/name"));
        }
        Ok(())
    }

    /// The tag names of `repo`, verbatim and in GitHub's order: the caller
    /// checks and orders them. An answer that is not a list of tags is an
    /// error, never an empty list, since "no tags" would read as nothing to
    /// roll back to.
    pub fn tags(&self, repo: &str) -> Result<Vec<String>, String> {
        self.own_token(repo)?;
        let of = |e: String| format!("the tags of {repo}: {e}");
        let v = self
            .json(&[
                "api",
                "--paginate",
                "--slurp",
                &format!("repos/{repo}/tags?per_page=100"),
            ])
            .map_err(of)?;
        let Value::Array(pages) = v else {
            return Err(of(not_a_list(&v)));
        };
        let mut names = Vec::new();
        for page in pages {
            let Value::Array(items) = page else {
                return Err(of(not_a_list(&page)));
            };
            for item in items {
                match item.get("name").and_then(Value::as_str) {
                    Some(name) => names.push(name.to_owned()),
                    None => return Err(of("a tag without a name".to_owned())),
                }
            }
        }
        Ok(names)
    }

    /// The text of `path` in `repo` at `tag`, read through the contents API
    /// as raw bytes. An answer that is not UTF-8 is an error.
    pub fn file_at(&self, repo: &str, tag: &str, path: &str) -> Result<String, String> {
        self.own_token(repo)?;
        let of = |e: String| format!("{path} at {tag} of {repo}: {e}");
        if !settings::is_repo_path(path) {
            return Err(of("not a path in a repository".to_owned()));
        }
        if tag.is_empty() {
            return Err(of("no tag".to_owned()));
        }
        let at = format!(
            "repos/{repo}/contents/{}?ref={}",
            escape(path, true),
            escape(tag, false)
        );
        self.run(
            &["api", "-H", "Accept: application/vnd.github.raw", &at],
            None,
        )
        .map_err(of)
    }

    /// What [`crate::overlap::overlap`] reads: the issue's body, the running
    /// and readied issues and the open pull requests with their changed files. An issue
    /// that is not there is an error, as is a line too long to read whole.
    pub fn line(&self, repo: &str, number: u64) -> Result<Line, String> {
        let (owner, name) = repo.split_once('/').ok_or("not owner/name")?;
        let v = self.json(&[
            "api",
            "graphql",
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-F",
            &format!("n={number}"),
            "-f",
            &format!("query={}", line_query()),
        ])?;
        let r = &v["data"]["repository"];
        let body = r["issue"]["body"]
            .as_str()
            .ok_or_else(|| format!("{repo}#{number}: no such issue"))?
            .to_owned();
        for (key, what) in [
            ("running", "running issues"),
            ("ready", "ready issues"),
            ("pullRequests", "open pull requests"),
        ] {
            match r[key]["totalCount"].as_u64() {
                Some(n) if n <= LINE_MAX => {}
                Some(n) => return Err(format!("{repo}: {n} {what}, more than {LINE_MAX}")),
                None => return Err(format!("{repo}: GitHub did not list the {what}")),
            }
        }
        let nodes = |v: &Value| v["nodes"].as_array().cloned().unwrap_or_default();
        let issues = |key: &str| -> Vec<Running> {
            nodes(&r[key])
                .iter()
                .filter_map(|i| {
                    Some(Running {
                        number: i["number"].as_u64()?,
                        body: s(i, "body"),
                    })
                })
                .collect()
        };
        let (running, ready) = (issues("running"), issues("ready"));
        let mut pulls = Vec::new();
        for p in nodes(&r["pullRequests"]) {
            let Some(n) = p["number"].as_u64() else {
                continue;
            };
            let mut files: Vec<String> = nodes(&p["files"])
                .iter()
                .filter_map(|f| f["path"].as_str().map(str::to_owned))
                .collect();
            // GraphQL gives the first hundred; REST pages through the rest.
            if p["files"]["totalCount"].as_u64() != Some(files.len() as u64) {
                files = self
                    .pages(&format!("repos/{repo}/pulls/{n}/files?per_page=100"))?
                    .iter()
                    .filter_map(|f| f["filename"].as_str().map(str::to_owned))
                    .collect();
            }
            pulls.push(Pull {
                number: n,
                files,
                closes: nodes(&p["closingIssuesReferences"])
                    .iter()
                    .filter_map(|i| i["number"].as_u64())
                    .collect(),
            });
        }
        Ok(Line {
            body,
            running,
            ready,
            pulls,
        })
    }
}

fn s(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

fn opt(v: &Value, key: &str) -> Option<String> {
    v[key].as_str().map(str::to_owned)
}

/// A login as GraphQL gives it. REST names an app `<slug>[bot]` and GraphQL
/// `<slug>`; one form lets a factory's bot be known by both answers.
fn login_of(v: &Value) -> String {
    settings::login_slug(v["login"].as_str().unwrap_or_default()).to_owned()
}

/// An author as REST names it: GraphQL gives an app its slug, and a person of
/// that name is someone else.
fn author_of(v: &Value) -> String {
    let login = s(v, "login");
    if v["__typename"].as_str() == Some("Bot") {
        format!("{login}[bot]")
    } else {
        login
    }
}

fn names_of(v: &Value) -> Vec<String> {
    list(&v["labels"])
        .iter()
        .filter_map(|l| l["name"].as_str().map(str::to_owned))
        .collect()
}

fn list(v: &Value) -> &[Value] {
    v["nodes"].as_array().map_or(&[], Vec::as_slice)
}

fn linked_of(i: &Value) -> Option<Linked> {
    Some(Linked {
        number: i["number"].as_u64()?,
        labels: names_of(i),
        // GitHub lists the events oldest first: this is the newest stop.
        stopped: list(&i["timelineItems"])
            .iter()
            .filter(|e| e["label"]["name"].as_str() == Some(pulls::STOP_LABEL))
            .filter_map(|e| opt(e, "createdAt"))
            .next_back(),
        notes: list(&i["comments"])
            .iter()
            .map(|c| Note {
                author: author_of(&c["author"]),
                body: s(c, "body"),
            })
            .collect(),
    })
}

impl Gh {
    /// GitHub's answer to [`crate::stale::query`] for `repo`.
    pub fn stale_answer(&self, repo: &str) -> Result<Value, String> {
        let (owner, name) = repo.split_once('/').ok_or("not owner/name")?;
        self.json(&[
            "api",
            "graphql",
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-f",
            &format!("query={}", crate::stale::query()),
        ])
    }

    /// GitHub's answer to [`crate::approvals::query`] for `numbers` of `repo`.
    pub fn approvals_answer(&self, repo: &str, numbers: &[u64]) -> Result<Value, String> {
        let (owner, name) = repo.split_once('/').ok_or("not owner/name")?;
        self.json(&[
            "api",
            "graphql",
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-f",
            &format!("query={}", crate::approvals::query(numbers)),
        ])
    }

    /// GitHub's answer to [`crate::merge::query`] for `repo`: its open pull
    /// requests, and the newest it says it merged.
    pub fn merge_answer(&self, repo: &str) -> Result<Value, String> {
        let (owner, name) = repo.split_once('/').ok_or("not owner/name")?;
        self.json(&[
            "api",
            "graphql",
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-f",
            &format!("query={}", crate::merge::query()),
        ])
    }
}

impl Gh {
    /// The checks of `sha` through REST, which a token with read access to
    /// checks and statuses can answer where the GraphQL rollup may not. Any
    /// read that fails is [`pulls::Checks::Unreadable`].
    pub fn checks(&self, repo: &str, sha: &str) -> pulls::Checks {
        if sha.is_empty() || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            return pulls::Checks::Unreadable;
        }
        let runs = self.json(&[
            "api",
            &format!("repos/{repo}/commits/{sha}/check-runs?per_page=100"),
        ]);
        let status = self.json(&["api", &format!("repos/{repo}/commits/{sha}/status")]);
        match (runs, status) {
            (Ok(r), Ok(s)) => pulls::checks_of(&r, &s),
            _ => pulls::Checks::Unreadable,
        }
    }
}

impl Titles for Gh {
    fn pulls(&self, repo: &str) -> Result<Vec<pulls::Pull>, String> {
        let (owner, name) = repo.split_once('/').ok_or("not owner/name")?;
        let v = self.json(&[
            "api",
            "graphql",
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-f",
            &format!("query={}", pulls_query()),
        ])?;
        let found = &v["data"]["repository"]["pullRequests"];
        match found["totalCount"].as_u64() {
            Some(n) if n <= LINE_MAX => {}
            Some(n) => {
                return Err(format!(
                    "{repo}: {n} open pull requests, more than {LINE_MAX}"
                ));
            }
            None => {
                return Err(format!(
                    "{repo}: GitHub did not list the open pull requests"
                ));
            }
        }
        Ok(list(found)
            .iter()
            .filter_map(|p| {
                Some(pulls::Pull {
                    number: p["number"].as_u64()?,
                    title: opt(p, "title")?,
                    draft: p["isDraft"].as_bool() == Some(true),
                    head: s(p, "headRefName"),
                    head_sha: s(p, "headRefOid"),
                    author: author_of(&p["author"]),
                    labels: names_of(p),
                    issues: list(&p["closingIssuesReferences"])
                        .iter()
                        .filter_map(linked_of)
                        .collect(),
                })
            })
            .collect())
    }

    /// REST, not `gh pr edit`, which asks a GraphQL question a bot's token
    /// may not answer (tehas#120).
    fn set_title(&self, repo: &str, number: u64, title: &str) -> Result<(), String> {
        let body = serde_json::json!({ "title": title }).to_string();
        let path = format!("repos/{repo}/pulls/{number}");
        self.run(&["api", "-X", "PATCH", &path, "--input", "-"], Some(&body))
            .map(|_| ())
    }
}

fn since_query(since: Option<&str>) -> String {
    since.map(|t| format!("&since={t}")).unwrap_or_default()
}

impl GitHub for Gh {
    fn login(&self) -> Result<String, String> {
        let v = self.json(&["api", "user"])?;
        let l = login_of(&v);
        if l.is_empty() {
            return Err("GitHub did not say whose token it is".into());
        }
        Ok(l)
    }

    fn parked(&self, repo: &str) -> Result<Vec<u64>, String> {
        let items = self.pages(&format!(
            "repos/{repo}/issues?state=open&labels={}&per_page=100",
            label::NEEDS_PERSON
        ))?;
        Ok(items
            .iter()
            .filter(|i| i.get("pull_request").is_none())
            .filter_map(|i| i["number"].as_u64())
            .collect())
    }

    fn issue(&self, repo: &str, number: u64) -> Result<Issue, String> {
        let (owner, name) = repo.split_once('/').ok_or("not owner/name")?;
        let v = self.json(&[
            "api",
            "graphql",
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-F",
            &format!("n={number}"),
            "-f",
            &format!("query={ISSUE_QUERY}"),
        ])?;
        let i = &v["data"]["repository"]["issue"];
        if i.is_null() {
            return Err(format!("{repo}#{number}: no such issue"));
        }
        let events = i["timelineItems"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let label = e["label"]["name"].as_str().unwrap_or_default().to_owned();
                let kind = match e["__typename"].as_str()? {
                    "LabeledEvent" => EventKind::Labeled(label),
                    "UnlabeledEvent" => EventKind::Unlabeled(label),
                    "RenamedTitleEvent" => EventKind::Renamed,
                    _ => return None,
                };
                Some(Event {
                    kind,
                    actor: login_of(&e["actor"]),
                    at: s(e, "createdAt"),
                })
            })
            .collect();
        let comments = i["comments"]["nodes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| {
                Some(Comment {
                    id: c["databaseId"].as_u64()?,
                    author: login_of(&c["author"]),
                    at: s(c, "createdAt"),
                    edited_at: opt(c, "lastEditedAt"),
                    editor: c["editor"]["login"]
                        .as_str()
                        .map(|l| settings::login_slug(l).to_owned()),
                    body: s(c, "body"),
                })
            })
            .collect();
        Ok(Issue {
            number,
            open: i["state"].as_str() == Some("OPEN"),
            title: s(i, "title"),
            body: s(i, "body"),
            labels: i["labels"]["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l["name"].as_str().map(str::to_owned))
                .collect(),
            edited_at: opt(i, "lastEditedAt"),
            events,
            comments,
        })
    }

    fn can_write(&self, repo: &str, login: &str) -> bool {
        self.json(&[
            "api",
            &format!("repos/{repo}/collaborators/{login}/permission"),
        ])
        .is_ok_and(|v| matches!(v["permission"].as_str(), Some("admin" | "write")))
    }

    fn tickets(&self, repo: &str, since: Option<&str>) -> Result<Vec<Ticket>, String> {
        let items = self.pages(&format!(
            "repos/{repo}/issues?state=all&sort=updated&direction=asc&per_page=100{}",
            since_query(since)
        ))?;
        Ok(items
            .iter()
            .filter_map(|i| {
                let pull = i.get("pull_request").filter(|p| !p.is_null());
                Some(Ticket {
                    number: i["number"].as_u64()?,
                    pull: pull.is_some(),
                    title: s(i, "title"),
                    body: s(i, "body"),
                    state: s(i, "state"),
                    state_reason: opt(i, "state_reason"),
                    merged: pull.is_some_and(|p| p["merged_at"].is_string()),
                    labels: i["labels"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|l| l["name"].as_str().map(str::to_owned))
                        .collect(),
                    created_at: s(i, "created_at"),
                    updated_at: s(i, "updated_at"),
                    closed_at: opt(i, "closed_at"),
                })
            })
            .collect())
    }

    fn comments(&self, repo: &str, since: Option<&str>) -> Result<Vec<TicketComment>, String> {
        let items = self.pages(&format!(
            "repos/{repo}/issues/comments?sort=updated&direction=asc&per_page=100{}",
            since_query(since)
        ))?;
        Ok(items
            .iter()
            .filter_map(|c| {
                let number = c["issue_url"].as_str()?.rsplit('/').next()?.parse().ok()?;
                Some(TicketComment {
                    number,
                    id: c["id"].as_u64()?,
                    author: login_of(&c["user"]),
                    created_at: s(c, "created_at"),
                    updated_at: s(c, "updated_at"),
                    body: s(c, "body"),
                })
            })
            .collect())
    }

    fn comment(&self, repo: &str, number: u64, body: &str) -> Result<(), String> {
        let n = number.to_string();
        self.run(
            &["issue", "comment", &n, "--repo", repo, "--body-file", "-"],
            Some(body),
        )
        .map(|_| ())
    }

    fn add_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String> {
        let n = number.to_string();
        self.run(
            &["issue", "edit", &n, "--repo", repo, "--add-label", label],
            None,
        )
        .map(|_| ())
    }

    fn make_label(&self, repo: &str, label: &str, color: &str, description: &str) {
        // It fails when the label is there already, which is fine.
        let _ = self.run(
            &[
                "label",
                "create",
                label,
                "--repo",
                repo,
                "--color",
                color,
                "--description",
                description,
            ],
            None,
        );
    }
}

/// The query [`TrackerGh::node`] sends: what a release part's state is read
/// from, and an epic's sub-issues.
const PART_QUERY: &str = "query($owner: String!, $name: String!, $n: Int!) {
  repository(owner: $owner, name: $name) {
    issueOrPullRequest(number: $n) {
      ... on PullRequest { __typename state isDraft title }
      ... on Issue { __typename state title labels(first: 30) { nodes { name } }
        closedByPullRequestsReferences(first: 3, includeClosedPrs: false) { nodes { number isDraft } }
        subIssues(first: 50) { nodes { number state } } } } } }";

/// `gh` on one repository, for the release tracker.
pub struct TrackerGh {
    gh: Gh,
    repo: String,
}

impl TrackerGh {
    pub fn new(gh: Gh, repo: &str) -> TrackerGh {
        TrackerGh {
            gh,
            repo: repo.to_owned(),
        }
    }

    fn field(&self, n: u64, key: &str) -> Result<String, String> {
        let v = self.gh.json(&[
            "issue",
            "view",
            &n.to_string(),
            "-R",
            &self.repo,
            "--json",
            key,
        ])?;
        v[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{}#{n}: no {key}", self.repo))
    }

    fn edit(&self, n: u64, args: &[&str], input: Option<&str>) -> Result<(), String> {
        let n = n.to_string();
        let mut all = vec!["issue", "edit", &n, "-R", &self.repo];
        all.extend_from_slice(args);
        self.gh.run(&all, input).map(|_| ())
    }
}

impl crate::release::Tracker for TrackerGh {
    fn body(&self, n: u64) -> Result<String, String> {
        self.field(n, "body")
    }

    fn title(&self, n: u64) -> Result<String, String> {
        self.field(n, "title")
    }

    fn set_body(&self, n: u64, body: &str) -> Result<(), String> {
        self.edit(n, &["--body-file", "-"], Some(body))
    }

    fn set_title(&self, n: u64, title: &str) -> Result<(), String> {
        self.edit(n, &["--title", title], None)
    }

    fn node(&self, n: u64) -> Result<Value, String> {
        let (owner, name) = self.repo.split_once('/').ok_or("not owner/name")?;
        let v = self.gh.json(&[
            "api",
            "graphql",
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
            "-F",
            &format!("n={n}"),
            "-f",
            &format!("query={PART_QUERY}"),
        ])?;
        let repo = &v["data"]["repository"];
        if !repo.is_object() {
            return Err(format!("{}#{n}: GitHub did not answer", self.repo));
        }
        Ok(repo["issueOrPullRequest"].clone())
    }

    fn latest_release(&self) -> Result<Option<String>, String> {
        let v = self.gh.json(&[
            "release",
            "list",
            "-R",
            &self.repo,
            "--limit",
            "20",
            "--exclude-drafts",
            "--json",
            "tagName,isPrerelease",
        ])?;
        let Value::Array(list) = &v else {
            return Err(format!("the releases of {}: {}", self.repo, not_a_list(&v)));
        };
        Ok(list
            .iter()
            .filter(|r| r["isPrerelease"].as_bool() != Some(true))
            .find_map(|r| r["tagName"].as_str())
            .map(str::to_owned))
    }

    fn published_at(&self, tag: &str) -> Result<String, String> {
        let v = self.gh.json(&[
            "release",
            "view",
            tag,
            "-R",
            &self.repo,
            "--json",
            "publishedAt",
        ])?;
        v["publishedAt"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("{} {tag}: no publishedAt", self.repo))
    }

    fn merged_since(&self, at: &str) -> Result<Vec<crate::release::Merged>, String> {
        let search = format!("merged:>={at}");
        let v = self.gh.json(&[
            "pr",
            "list",
            "-R",
            &self.repo,
            "--state",
            "merged",
            "--limit",
            "200",
            "--search",
            &search,
            "--json",
            "number,title,closingIssuesReferences",
        ])?;
        let Value::Array(list) = &v else {
            return Err(format!(
                "merged pull requests of {}: {}",
                self.repo,
                not_a_list(&v)
            ));
        };
        list.iter()
            .map(|p| {
                Ok(crate::release::Merged {
                    number: p["number"]
                        .as_u64()
                        .ok_or_else(|| format!("{}: a pull request without a number", self.repo))?,
                    closes: p["closingIssuesReferences"]
                        .as_array()
                        .map(|c| c.iter().filter_map(|i| i["number"].as_u64()).collect())
                        .unwrap_or_default(),
                    title: s(p, "title"),
                })
            })
            .collect()
    }
}

impl file_issue::Tracker for Gh {
    fn issues(
        &self,
        repo: &str,
        state: &str,
        search: &str,
        limit: u32,
    ) -> Result<Vec<file_issue::Found>, String> {
        let limit = limit.to_string();
        let v = self.json(&[
            "issue",
            "list",
            "-R",
            repo,
            "--state",
            state,
            "--search",
            search,
            "--limit",
            &limit,
            "--json",
            "number,state,title",
        ])?;
        let items = v
            .as_array()
            .ok_or_else(|| format!("{repo}: {}", not_a_list(&v)))?;
        items
            .iter()
            .map(|i| {
                Ok(file_issue::Found {
                    number: i["number"]
                        .as_u64()
                        .ok_or_else(|| format!("{repo}: an issue without a number"))?,
                    state: s(i, "state"),
                    title: s(i, "title"),
                })
            })
            .collect()
    }

    fn label(&self, repo: &str, name: &str, color: &str) -> Result<(), String> {
        self.run(
            &[
                "label", "create", name, "-R", repo, "--color", color, "--force",
            ],
            None,
        )
        .map(|_| ())
    }

    fn create(
        &self,
        repo: &str,
        title: &str,
        body: &str,
        labels: &[String],
    ) -> Result<String, String> {
        let mut args = vec![
            "issue",
            "create",
            "-R",
            repo,
            "--title",
            title,
            "--body-file",
            "-",
        ];
        for l in labels {
            args.extend(["--label", l.as_str()]);
        }
        self.run(&args, Some(body))
    }

    fn comment(&self, repo: &str, issue: u64, body_file: &Path) -> Result<String, String> {
        let n = issue.to_string();
        let file = body_file
            .to_str()
            .ok_or("the body file's path is not UTF-8")?;
        self.run(
            &["issue", "comment", &n, "--repo", repo, "--body-file", file],
            None,
        )
    }

    fn repository(&self, repo: &str) -> Result<String, String> {
        self.run(&["api", &format!("repos/{repo}")], None)
    }
}
