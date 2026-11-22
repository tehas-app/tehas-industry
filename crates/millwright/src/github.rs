//! GitHub, as millwright reads and writes it: through `github-client`'s one
//! HTTPS setup, with the token in a sensitive header, never on a command line
//! or in a reason (rule 5). With no token of its own it asks `gh auth token`
//! for the login `gh` has, and keeps it for the life of the value.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use github_client::{AUTHORIZATION, Bytes, Full, HeaderMap, HeaderValue, Method};
use queue::ticket::label;
use serde_json::{Value, json};

use crate::bounded::{self, Kill};
use crate::facts::{Comment, Event, EventKind, Issue};
use crate::file_issue;
use crate::mem::subject::{Read, Subject, Subjects};
use crate::overlap::{Line, Pull, Running};
use crate::pulls::{self, Linked, Note, Titles};
use crate::tickets::{Ticket, TicketComment};

pub trait GitHub {
    /// The account the token is of.
    fn login(&self) -> Result<String, String>;
    /// The open issues that carry `needs-human-attention`.
    fn parked(&self, repo: &str) -> Result<Vec<u64>, String>;
    fn issue(&self, repo: &str, number: u64) -> Result<Issue, String>;
    /// `login` may write to `repo`: `Ok(false)` only when GitHub answered
    /// that it may not. A read that failed is an error, never a no, since a
    /// no leads to a write (tehas-industry#1219).
    fn can_write(&self, repo: &str, login: &str) -> Result<bool, String>;
    /// Issues and pull requests updated at or after `since`, oldest first.
    fn tickets(&self, repo: &str, since: Option<&str>) -> Result<Vec<Ticket>, String>;
    /// Issue and pull request comments updated at or after `since`, oldest first.
    fn comments(&self, repo: &str, since: Option<&str>) -> Result<Vec<TicketComment>, String>;
    fn comment(&self, repo: &str, number: u64, body: &str) -> Result<(), String>;
    fn add_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String>;
    /// Take `label` off issue `number`. A label that is not there is gone
    /// already.
    fn remove_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String>;
    /// Make the label if the repository has none of that name. An error is
    /// anything but a label that is there afterwards.
    fn make_label(
        &self,
        repo: &str,
        label: &str,
        color: &str,
        description: &str,
    ) -> Result<(), String>;
}

/// The user agent GitHub requires.
const AGENT: &str = "industry-millwright";

/// The setting that points the program at another API root: a test's fake
/// GitHub. Only `https://` or plain HTTP to this machine is taken.
pub const API_SETTING: &str = "MW_GITHUB_API";

/// How long `gh auth token` may take to answer.
pub const GH_BOUND: Duration = Duration::from_secs(30);

/// The stderr lines a failed `gh auth token` keeps. gh prints the cause
/// last, after any lines of context.
const CAUSE_LINES: usize = 3;

/// How many pages of one REST list are read before the read fails: a
/// hundred pages of a hundred is more than a pass needs.
pub const PAGES_MAX: usize = 100;

/// Where the token comes from.
enum Token {
    /// Given by the caller.
    Given(String),
    /// The login `gh` has, asked of `program` once and kept.
    Ambient {
        program: PathBuf,
        bound: Duration,
        got: OnceLock<Result<String, String>>,
    },
}

/// GitHub's API, as the account a token is of.
pub struct Gh {
    token: Token,
    /// The API root with no trailing `/`, or why the one asked for was not
    /// taken.
    api: Result<String, String>,
}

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
pub(crate) fn escape(s: &str, slash: bool) -> String {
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

/// `api` as an API root: `https://`, or plain HTTP to this machine for a
/// test's fake. Anything else is refused, so a token never travels in clear
/// to another host.
pub fn api_root(api: &str) -> Result<String, String> {
    let api = api.trim().trim_end_matches('/');
    let local = ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"]
        .iter()
        .any(|p| api.starts_with(p));
    if (api.starts_with("https://") && api.len() > "https://".len()) || local {
        Ok(api.to_owned())
    } else {
        Err(format!(
            "{API_SETTING} {api:?}: not https:// or http:// to this machine"
        ))
    }
}

/// The URL of the next page, from a `Link` header.
fn next_page(headers: &HeaderMap) -> Option<String> {
    let link = headers.get("link")?.to_str().ok()?;
    link.split(',').find_map(|part| {
        let (url, rel) = part.split_once(';')?;
        rel.contains("rel=\"next\"").then(|| {
            url.trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_owned()
        })
    })
}

/// GitHub's message in an answer, when it gave one.
fn message_of(body: &Bytes) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    v.get("message").and_then(Value::as_str).map(str::to_owned)
}

/// The most items of a list one GraphQL request may ask for. GitHub answers
/// no more, so a window past it would be cut with nothing to say so.
const PAGE: u32 = 100;

/// The issue's two lists that [`Gh::issue`] reads whole, newest page first:
/// the name, the arguments besides the window, and what a node holds.
const ISSUE_LISTS: [(&str, &str, &str); 2] = [
    (
        "timelineItems",
        ", itemTypes: [LABELED_EVENT, UNLABELED_EVENT, RENAMED_TITLE_EVENT]",
        "__typename
        ... on LabeledEvent { createdAt actor { login } label { name } }
        ... on UnlabeledEvent { createdAt actor { login } label { name } }
        ... on RenamedTitleEvent { createdAt actor { login } }",
    ),
    (
        "comments",
        "",
        "databaseId author { login } createdAt lastEditedAt editor { login } body",
    ),
];

/// One page of `list`, the newest, or with `before` the one before the
/// cursor `$before`.
fn issue_list((list, args, fields): (&str, &str, &str), before: bool) -> String {
    let before = if before { ", before: $before" } else { "" };
    format!(
        "{list}(last: {PAGE}{before}{args}) {{
      pageInfo {{ hasPreviousPage startCursor }}
      nodes {{ {fields} }} }}"
    )
}

/// The query [`Gh::issue`] sends first: the issue, its labels and the newest
/// page of each of [`ISSUE_LISTS`].
fn issue_query() -> String {
    let lists: Vec<String> = ISSUE_LISTS.iter().map(|l| issue_list(*l, false)).collect();
    format!(
        "query($owner: String!, $name: String!, $n: Int!) {{
  repository(owner: $owner, name: $name) {{ issue(number: $n) {{
    number state title body lastEditedAt
    labels(first: {PAGE}) {{ totalCount nodes {{ name }} }}
    {}
  }} }} }}",
        lists.join("\n    ")
    )
}

/// The query for the page of one of [`ISSUE_LISTS`] before `$before`.
fn older_query(list: (&str, &str, &str)) -> String {
    format!(
        "query($owner: String!, $name: String!, $n: Int!, $before: String!) {{
  repository(owner: $owner, name: $name) {{ issue(number: $n) {{
    {}
  }} }} }}",
        issue_list(list, true)
    )
}

/// Every node of `list` of issue `number`, oldest first, from `first`, its
/// newest page, and the pages before it. A page with no nodes or no page
/// info is an error, never an empty list: the run decides on the newest
/// approval, park and answer, and on how many starts it made, so a list read
/// in part would hide them (tehas-industry#1263).
fn whole_list(
    gh: &Gh,
    repo: &str,
    number: u64,
    list: (&str, &str, &str),
    first: &Value,
) -> Result<Vec<Value>, String> {
    let name = list.0;
    let what = |e: &str| format!("{repo}#{number}: {name}: {e}");
    let mut pages: Vec<Vec<Value>> = Vec::new();
    let mut page = first.clone();
    for _ in 0..PAGES_MAX {
        let nodes = page["nodes"]
            .as_array()
            .ok_or_else(|| what("the answer holds no list of nodes"))?;
        pages.push(nodes.clone());
        let info = &page["pageInfo"];
        match info["hasPreviousPage"].as_bool() {
            Some(false) => {
                pages.reverse();
                return Ok(pages.concat());
            }
            Some(true) => {}
            None => return Err(what("the answer does not say whether there is more")),
        }
        let before = info["startCursor"]
            .as_str()
            .ok_or_else(|| what("the answer names no page before this one"))?;
        let v = gh
            .on_repo(
                repo,
                &older_query(list),
                json!({"n": number, "before": before}),
            )
            .map_err(|e| what(&e))?;
        page = v["data"]["repository"]["issue"][name].clone();
    }
    Err(what(&format!("more than {PAGES_MAX} pages of {PAGE}")))
}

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

/// What a request GitHub took got: its headers and body.
struct Got {
    headers: HeaderMap,
    body: Bytes,
}

impl Gh {
    pub fn new(token: String) -> Gh {
        Gh {
            token: Token::Given(token),
            api: Ok(github_client::API.to_owned()),
        }
    }

    /// GitHub as `gh` is logged in: the person's in a session, the chat's in
    /// its container. The API root is [`API_SETTING`] when it is set.
    pub fn ambient() -> Gh {
        Gh {
            token: Token::Ambient {
                program: PathBuf::from("gh"),
                bound: GH_BOUND,
                got: OnceLock::new(),
            },
            api: match std::env::var(API_SETTING) {
                Ok(a) => api_root(&a),
                Err(_) => Ok(github_client::API.to_owned()),
            },
        }
    }

    /// The same, with the ambient token asked of `program` within `bound`: a
    /// `gh` that is not the one on PATH, or a test's. A given token is kept.
    pub fn with_program(self, program: impl Into<PathBuf>, bound: Duration) -> Gh {
        match self.token {
            Token::Given(_) => self,
            Token::Ambient { .. } => Gh {
                token: Token::Ambient {
                    program: program.into(),
                    bound,
                    got: OnceLock::new(),
                },
                ..self
            },
        }
    }

    /// The same against another API root, such as a test's fake.
    pub fn with_api(self, api: &str) -> Gh {
        Gh {
            api: api_root(api),
            ..self
        }
    }

    fn api(&self) -> Result<&str, String> {
        self.api.as_deref().map_err(Clone::clone)
    }

    /// The token, asking `gh` for it the first time when none was given.
    fn token(&self) -> Result<String, String> {
        match &self.token {
            Token::Given(t) => Ok(t.clone()),
            Token::Ambient {
                program,
                bound,
                got,
            } => got.get_or_init(|| ask_gh(program, *bound)).clone(),
        }
    }

    /// One request at `url` with `accept` and `body`, as the token.
    fn send(
        &self,
        method: Method,
        url: &str,
        accept: &'static str,
        body: Option<&Value>,
    ) -> Result<Got, String> {
        let api = self.api()?;
        let what = format!("{method} {}", url.strip_prefix(api).unwrap_or(url));
        let token = self.token()?;
        let mut auth = HeaderValue::from_str(&format!("Bearer {}", token.trim()))
            .map_err(|_| format!("{what}: the token is not a header value"))?;
        auth.set_sensitive(true);
        let mut req = github_client::Http::new(AGENT)
            .request(method, url, accept)
            .header("x-github-api-version", "2022-11-28")
            .header(AUTHORIZATION, auth);
        if body.is_some() {
            req = req.header("content-type", "application/json");
        }
        let req = req
            .body(Full::new(Bytes::from(
                body.map(Value::to_string).unwrap_or_default(),
            )))
            .map_err(|_| format!("{what}: the request could not be made"))?;
        match github_client::exchange_blocking(AGENT, req) {
            Ok(a) if (200..300).contains(&a.status) => Ok(Got {
                headers: a.headers,
                body: a.body,
            }),
            Ok(a) => Err(match message_of(&a.body) {
                Some(m) => format!("GitHub answered {} to {what}: {m}", a.status),
                None => format!("GitHub answered {} to {what}", a.status),
            }),
            Err(github_client::Failure::Unreached) => {
                Err(format!("{what}: GitHub could not be reached"))
            }
            Err(github_client::Failure::BrokeOff) => {
                Err(format!("{what}: GitHub's answer could not be read"))
            }
            Err(github_client::Failure::Late) => {
                Err(format!("{what}: GitHub did not answer in time"))
            }
        }
    }

    /// One request at `path` under the API root.
    fn rest(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Got, String> {
        let url = format!("{}/{path}", self.api()?);
        self.send(method, &url, "application/vnd.github+json", body)
    }

    /// The JSON at `path`.
    fn json(&self, path: &str) -> Result<Value, String> {
        let got = self.rest(Method::GET, path, None)?;
        serde_json::from_slice(&got.body).map_err(|_| format!("GET /{path}: not JSON"))
    }

    /// The JSON GitHub answered to `body` written to `path` with `method`.
    fn write(&self, method: Method, path: &str, body: &Value) -> Result<Value, String> {
        let got = self.rest(method, path, Some(body))?;
        if got.body.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&got.body).map_err(|_| format!("/{path}: not JSON"))
    }

    /// Every page of a REST list, as one list, following GitHub's `next`
    /// links on the same API root. A page that is not a list is an error,
    /// never an empty list.
    pub(crate) fn pages(&self, path: &str) -> Result<Vec<Value>, String> {
        let api = self.api()?.to_owned();
        let mut url = format!("{api}/{path}");
        let mut out = Vec::new();
        for _ in 0..PAGES_MAX {
            let got = self.send(Method::GET, &url, "application/vnd.github+json", None)?;
            let v: Value =
                serde_json::from_slice(&got.body).map_err(|_| format!("GET /{path}: not JSON"))?;
            let Value::Array(items) = v else {
                return Err(format!("GET /{path}: {}", not_a_list(&v)));
            };
            out.extend(items);
            match next_page(&got.headers) {
                Some(next) if next.starts_with(&format!("{api}/")) => url = next,
                Some(_) => return Err(format!("GET /{path}: a next page on another host")),
                None => return Ok(out),
            }
        }
        Err(format!("GET /{path}: more than {PAGES_MAX} pages"))
    }

    /// One GraphQL request with `variables`, GitHub's whole answer. An
    /// answer with errors is an error, as `gh` had it.
    pub(crate) fn graphql(&self, query: &str, variables: Value) -> Result<Value, String> {
        let v = self.graphql_answer(query, variables)?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            let why = e["message"].as_str().unwrap_or("no message");
            return Err(format!("GraphQL: {why}"));
        }
        Ok(v)
    }

    /// One GraphQL request with `variables`, GitHub's whole answer with any
    /// errors in it: for a caller that reads which part of a query failed.
    pub(crate) fn graphql_answer(&self, query: &str, variables: Value) -> Result<Value, String> {
        let got = self.rest(
            Method::POST,
            "graphql",
            Some(&json!({"query": query, "variables": variables})),
        )?;
        serde_json::from_slice(&got.body).map_err(|_| "GraphQL: not JSON".to_owned())
    }

    /// A query on `repo` alone, with `$owner` and `$name`.
    fn on_repo(&self, repo: &str, query: &str, more: Value) -> Result<Value, String> {
        let (owner, name) = repo.split_once('/').ok_or("not owner/name")?;
        let mut vars = json!({"owner": owner, "name": name});
        if let (Some(v), Value::Object(m)) = (vars.as_object_mut(), more) {
            v.extend(m);
        }
        self.graphql(query, vars)
    }

    /// A deploy's reads go only as the app's own token. The ambient `gh` is
    /// the caller's own login, so a reader without a token, or with an empty
    /// one, is refused before anything is sent.
    fn own_token(&self, repo: &str) -> Result<(), String> {
        match &self.token {
            Token::Given(t) if !t.trim().is_empty() => {}
            _ => return Err(format!("{repo}: a deploy read needs the app's own token")),
        }
        if !queue::login::is_repo(repo) {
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
        let items = self
            .pages(&format!("repos/{repo}/tags?per_page=100"))
            .map_err(of)?;
        items
            .iter()
            .map(|item| match item.get("name").and_then(Value::as_str) {
                Some(name) => Ok(name.to_owned()),
                None => Err(of("a tag without a name".to_owned())),
            })
            .collect()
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
        let url = format!(
            "{}/repos/{repo}/contents/{}?ref={}",
            self.api().map_err(of)?,
            escape(path, true),
            escape(tag, false)
        );
        let got = self
            .send(Method::GET, &url, "application/vnd.github.raw", None)
            .map_err(of)?;
        String::from_utf8(got.body.to_vec()).map_err(|_| of("not UTF-8".to_owned()))
    }

    /// What [`crate::overlap::overlap`] reads: the issue's body, the running
    /// and readied issues and the open pull requests with their changed files. An issue
    /// that is not there is an error, as is a line too long to read whole.
    pub fn line(&self, repo: &str, number: u64) -> Result<Line, String> {
        let v = self.on_repo(repo, &line_query(), json!({"n": number}))?;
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

/// The token `gh` has, from `gh auth token`: it comes back on stdout, never
/// through a command line.
fn ask_gh(program: &Path, bound: Duration) -> Result<String, String> {
    let name = "gh auth";
    let mut cmd = Command::new(program);
    cmd.args(["auth", "token"])
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1");
    let out = bounded::run(name, &mut cmd, None, bound, Kill::Child).map_err(|f| f.why)?;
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
    let token = String::from_utf8(out.stdout).map_err(|_| format!("{name}: not UTF-8"))?;
    let token = token.trim();
    if token.is_empty() {
        return Err(format!("{name}: no token"));
    }
    Ok(token.to_owned())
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
    queue::login::login_slug(v["login"].as_str().unwrap_or_default()).to_owned()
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
        self.on_repo(repo, &crate::stale::query(), json!({}))
    }

    /// GitHub's answer to [`crate::approvals::query`] for `numbers` of `repo`.
    pub fn approvals_answer(&self, repo: &str, numbers: &[u64]) -> Result<Value, String> {
        self.on_repo(repo, &crate::approvals::query(numbers), json!({}))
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
        let runs = self.json(&format!(
            "repos/{repo}/commits/{sha}/check-runs?per_page=100"
        ));
        let status = self.json(&format!("repos/{repo}/commits/{sha}/status"));
        match (runs, status) {
            (Ok(r), Ok(s)) => pulls::checks_of(&r, &s),
            _ => pulls::Checks::Unreadable,
        }
    }
}

impl Titles for Gh {
    fn pulls(&self, repo: &str) -> Result<Vec<pulls::Pull>, String> {
        let v = self.on_repo(repo, &pulls_query(), json!({}))?;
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

    /// REST, not GraphQL, which a bot's token may not answer for a title
    /// (tehas#120).
    fn set_title(&self, repo: &str, number: u64, title: &str) -> Result<(), String> {
        self.write(
            Method::PATCH,
            &format!("repos/{repo}/pulls/{number}"),
            &json!({ "title": title }),
        )
        .map(|_| ())
    }

    fn add_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String> {
        GitHub::add_label(self, repo, number, label)
    }

    fn remove_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String> {
        GitHub::remove_label(self, repo, number, label)
    }
}

fn since_query(since: Option<&str>) -> String {
    since
        .map(|t| format!("&since={}", escape(t, false)))
        .unwrap_or_default()
}

impl GitHub for Gh {
    fn login(&self) -> Result<String, String> {
        let v = self.json("user")?;
        let l = login_of(&v);
        if l.is_empty() {
            return Err("GitHub did not say whose token it is".into());
        }
        Ok(l)
    }

    fn parked(&self, repo: &str) -> Result<Vec<u64>, String> {
        let items = self.pages(&format!(
            "repos/{repo}/issues?state=open&labels={}&per_page=100",
            escape(label::NEEDS_PERSON, false)
        ))?;
        Ok(items
            .iter()
            .filter(|i| i.get("pull_request").is_none())
            .filter_map(|i| i["number"].as_u64())
            .collect())
    }

    fn issue(&self, repo: &str, number: u64) -> Result<Issue, String> {
        let v = self.on_repo(repo, &issue_query(), json!({"n": number}))?;
        let i = &v["data"]["repository"]["issue"];
        if i.is_null() {
            return Err(format!("{repo}#{number}: no such issue"));
        }
        let [events, comments] = ISSUE_LISTS.map(|l| whole_list(self, repo, number, l, &i[l.0]));
        let events = events?
            .iter()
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
        let comments = comments?
            .iter()
            .map(|c| {
                Ok(Comment {
                    id: c["databaseId"]
                        .as_u64()
                        .ok_or_else(|| format!("{repo}#{number}: a comment with no id"))?,
                    author: login_of(&c["author"]),
                    at: s(c, "createdAt"),
                    edited_at: opt(c, "lastEditedAt"),
                    editor: c["editor"]["login"]
                        .as_str()
                        .map(|l| queue::login::login_slug(l).to_owned()),
                    body: s(c, "body"),
                })
            })
            .collect::<Result<_, String>>()?;
        let labels = &i["labels"];
        let label_nodes = labels["nodes"]
            .as_array()
            .ok_or_else(|| format!("{repo}#{number}: labels: no list of nodes"))?;
        match labels["totalCount"].as_u64() {
            Some(n) if n <= u64::from(PAGE) => {}
            Some(n) => return Err(format!("{repo}#{number}: {n} labels, more than {PAGE}")),
            None => return Err(format!("{repo}#{number}: labels: no count")),
        }
        Ok(Issue {
            number,
            open: i["state"].as_str() == Some("OPEN"),
            title: s(i, "title"),
            body: s(i, "body"),
            labels: label_nodes
                .iter()
                .filter_map(|l| l["name"].as_str().map(str::to_owned))
                .collect(),
            edited_at: opt(i, "lastEditedAt"),
            events,
            comments,
        })
    }

    fn can_write(&self, repo: &str, login: &str) -> Result<bool, String> {
        let path = format!(
            "repos/{repo}/collaborators/{}/permission",
            escape(login, false)
        );
        let v = match self.json(&path) {
            Ok(v) => v,
            // GitHub's answer for an account that is no collaborator.
            Err(why) if why.starts_with("GitHub answered 404 ") => return Ok(false),
            Err(why) => return Err(format!("whether {login} may write to {repo}: {why}")),
        };
        match v["permission"].as_str() {
            Some("admin" | "write" | "maintain") => Ok(true),
            Some("read" | "triage" | "none") => Ok(false),
            Some(p) => Err(format!(
                "whether {login} may write to {repo}: GitHub answered the permission {p:?}"
            )),
            None => Err(format!(
                "whether {login} may write to {repo}: GitHub's answer names no permission"
            )),
        }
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
        self.write(
            Method::POST,
            &format!("repos/{repo}/issues/{number}/comments"),
            &json!({ "body": body }),
        )
        .map(|_| ())
    }

    fn add_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String> {
        self.write(
            Method::POST,
            &format!("repos/{repo}/issues/{number}/labels"),
            &json!({ "labels": [label] }),
        )
        .map(|_| ())
    }

    /// A label that is there already makes GitHub answer 422. A 422 is taken
    /// as that only once GitHub shows the label, since the same status also
    /// answers a name or color it refuses.
    fn make_label(
        &self,
        repo: &str,
        label: &str,
        color: &str,
        description: &str,
    ) -> Result<(), String> {
        let made = self.write(
            Method::POST,
            &format!("repos/{repo}/labels"),
            &json!({ "name": label, "color": color, "description": description }),
        );
        match made {
            Ok(_) => Ok(()),
            Err(why) if why.starts_with("GitHub answered 422 ") => self
                .json(&format!("repos/{repo}/labels/{}", escape(label, false)))
                .map(|_| ())
                .map_err(|e| format!("the label {label} of {repo}: {why}; and then {e}")),
            Err(why) => Err(format!("the label {label} of {repo}: {why}")),
        }
    }

    fn remove_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String> {
        match self.write(
            Method::DELETE,
            &format!(
                "repos/{repo}/issues/{number}/labels/{}",
                escape(label, false)
            ),
            &json!({}),
        ) {
            Ok(_) => Ok(()),
            Err(why) if why.starts_with("GitHub answered 404 ") => Ok(()),
            Err(why) => Err(why),
        }
    }
}

/// The fields of a tag's target that give its date: the tagger's of an
/// annotated tag, the commit's of a lightweight one.
const TAG_TARGET: &str =
    "name target { __typename ... on Tag { tagger { date } } ... on Commit { committedDate } }";

/// The newest tag by its commit's date.
fn newest_tag_query() -> String {
    format!(
        "query($owner: String!, $name: String!) {{
  repository(owner: $owner, name: $name) {{
    refs(refPrefix: \"refs/tags/\", first: 1, orderBy: {{field: TAG_COMMIT_DATE, direction: DESC}}) {{ nodes {{ {TAG_TARGET} }} }}
  }}
}}"
    )
}

/// A tag and the release made from it, in one answer, so the two are read
/// at the same moment.
fn tag_query() -> String {
    format!(
        "query($owner: String!, $name: String!, $ref: String!, $tag: String!) {{
  repository(owner: $owner, name: $name) {{
    ref(qualifiedName: $ref) {{ {TAG_TARGET} }}
    release(tagName: $tag) {{ isDraft publishedAt }}
  }}
}}"
    )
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

/// The search [`TrackerGh::merged_since`] and the issue list of
/// [`file_issue::Tracker`] send: issues or pull requests that match `$q`.
const SEARCH_QUERY: &str = "query($q: String!, $first: Int!, $after: String) {
  search(query: $q, type: ISSUE, first: $first, after: $after) {
    pageInfo { hasNextPage endCursor }
    nodes {
      ... on PullRequest { number title closingIssuesReferences(first: 50) { nodes { number } } }
      ... on Issue { number state title } } } }";

/// The most pull requests [`TrackerGh::merged_since`] reads.
pub const MERGED_MAX: usize = 200;

impl Gh {
    /// At most `limit` matches of the search `q`, in GitHub's order.
    fn search(&self, q: &str, limit: usize) -> Result<Vec<Value>, String> {
        let mut out: Vec<Value> = Vec::new();
        let mut after = Value::Null;
        while out.len() < limit {
            let first = (limit - out.len()).min(100);
            let v = self.graphql(
                SEARCH_QUERY,
                json!({"q": q, "first": first, "after": after}),
            )?;
            let found = &v["data"]["search"];
            let Some(nodes) = found["nodes"].as_array() else {
                return Err(format!("the search {q:?}: GitHub gave no list"));
            };
            out.extend(nodes.iter().take(limit - out.len()).cloned());
            match found["pageInfo"]["endCursor"].as_str() {
                Some(c) if found["pageInfo"]["hasNextPage"].as_bool() == Some(true) => {
                    after = json!(c);
                }
                _ => break,
            }
        }
        Ok(out)
    }
}

/// GitHub on one repository, for the release tracker.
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

    /// The issue's `key`: an issue with no body has an empty one.
    fn field(&self, n: u64, key: &str) -> Result<String, String> {
        let v = self.gh.json(&format!("repos/{}/issues/{n}", self.repo))?;
        match &v[key] {
            Value::String(s) => Ok(s.clone()),
            Value::Null if key == "body" && v.is_object() => Ok(String::new()),
            _ => Err(format!("{}#{n}: no {key}", self.repo)),
        }
    }

    fn edit(&self, n: u64, body: &Value) -> Result<(), String> {
        self.gh
            .write(
                Method::PATCH,
                &format!("repos/{}/issues/{n}", self.repo),
                body,
            )
            .map(|_| ())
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
        self.edit(n, &json!({ "body": body }))
    }

    fn set_title(&self, n: u64, title: &str) -> Result<(), String> {
        self.edit(n, &json!({ "title": title }))
    }

    fn node(&self, n: u64) -> Result<Value, String> {
        let v = self.gh.on_repo(&self.repo, PART_QUERY, json!({"n": n}))?;
        let repo = &v["data"]["repository"];
        if !repo.is_object() {
            return Err(format!("{}#{n}: GitHub did not answer", self.repo));
        }
        Ok(repo["issueOrPullRequest"].clone())
    }

    /// The newest of the last twenty releases that is not a draft or a
    /// prerelease. GitHub lists them newest first.
    fn latest_release(&self) -> Result<Option<String>, String> {
        let v = self
            .gh
            .json(&format!("repos/{}/releases?per_page=20", self.repo))?;
        let Value::Array(list) = &v else {
            return Err(format!("the releases of {}: {}", self.repo, not_a_list(&v)));
        };
        Ok(list
            .iter()
            .filter(|r| r["draft"].as_bool() != Some(true))
            .filter(|r| r["prerelease"].as_bool() != Some(true))
            .find_map(|r| r["tag_name"].as_str())
            .map(str::to_owned))
    }

    fn published_at(&self, tag: &str) -> Result<String, String> {
        let v = self.gh.json(&format!(
            "repos/{}/releases/tags/{}",
            self.repo,
            escape(tag, false)
        ))?;
        v["published_at"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| format!("{} {tag}: no publishedAt", self.repo))
    }

    fn tag(&self, tag: Option<&str>) -> Result<crate::release::TagFacts, String> {
        let name = match tag {
            Some(t) => t.to_owned(),
            None => {
                let v = self
                    .gh
                    .on_repo(&self.repo, &newest_tag_query(), json!({}))?;
                let refs = &v["data"]["repository"]["refs"]["nodes"];
                let Value::Array(nodes) = refs else {
                    return Err(format!("the tags of {}: GitHub did not answer", self.repo));
                };
                match nodes.first().and_then(|n| n["name"].as_str()) {
                    Some(n) => n.to_owned(),
                    None => return Err(format!("{} has no tag", self.repo)),
                }
            }
        };
        let v = self.gh.on_repo(
            &self.repo,
            &tag_query(),
            json!({"ref": format!("refs/tags/{name}"), "tag": name}),
        )?;
        let repo = &v["data"]["repository"];
        if !repo.is_object() {
            return Err(format!("{} {name}: GitHub did not answer", self.repo));
        }
        let at = |s: &str| {
            chrono::DateTime::parse_from_rfc3339(s)
                .map(|d| d.timestamp())
                .map_err(|_| format!("{} {name}: {s:?} is not a time", self.repo))
        };
        let target = &repo["ref"]["target"];
        let (tagged_at, lightweight) = match target["__typename"].as_str() {
            Some("Tag") => (at(target["tagger"]["date"].as_str().unwrap_or(""))?, false),
            Some("Commit") => (at(target["committedDate"].as_str().unwrap_or(""))?, true),
            _ if repo["ref"].is_null() => return Err(format!("{} has no tag {name}", self.repo)),
            _ => {
                return Err(format!(
                    "{} {name}: a tag of neither a commit nor a tag object",
                    self.repo
                ));
            }
        };
        // Only GitHub's own null says there is no release: an answer
        // without the field is not read as one.
        let Some(release) = repo.get("release") else {
            return Err(format!("{} {name}: no release in the answer", self.repo));
        };
        let release = match release {
            Value::Null => None,
            r if r["isDraft"].as_bool() == Some(true) => {
                Some(crate::release::Published { at: None })
            }
            r => Some(crate::release::Published {
                at: Some(
                    r["publishedAt"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            format!("{} {name}: a release with no publishedAt", self.repo)
                        })?
                        .to_owned(),
                ),
            }),
        };
        Ok(crate::release::TagFacts {
            name,
            tagged_at,
            lightweight,
            release,
        })
    }

    fn merged_since(&self, at: &str) -> Result<Vec<crate::release::Merged>, String> {
        let q = format!("repo:{} is:pr is:merged merged:>={at}", self.repo);
        self.gh
            .search(&q, MERGED_MAX)?
            .iter()
            .map(|p| {
                Ok(crate::release::Merged {
                    number: p["number"]
                        .as_u64()
                        .ok_or_else(|| format!("{}: a pull request without a number", self.repo))?,
                    closes: list(&p["closingIssuesReferences"])
                        .iter()
                        .filter_map(|i| i["number"].as_u64())
                        .collect(),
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
        let state = match state {
            "open" => " is:open",
            "closed" => " is:closed",
            _ => "",
        };
        let q = format!("repo:{repo} is:issue{state} {search}");
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        self.search(&q, limit)?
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

    /// Made, or its color set when it is there already.
    fn label(&self, repo: &str, name: &str, color: &str) -> Result<(), String> {
        let made = self.write(
            Method::POST,
            &format!("repos/{repo}/labels"),
            &json!({ "name": name, "color": color }),
        );
        match made {
            Ok(_) => Ok(()),
            Err(_) => self
                .write(
                    Method::PATCH,
                    &format!("repos/{repo}/labels/{}", escape(name, false)),
                    &json!({ "color": color }),
                )
                .map(|_| ()),
        }
    }

    /// The new issue's address, on a line of its own.
    fn create(
        &self,
        repo: &str,
        title: &str,
        body: &str,
        labels: &[String],
    ) -> Result<String, String> {
        let v = self.write(
            Method::POST,
            &format!("repos/{repo}/issues"),
            &json!({ "title": title, "body": body, "labels": labels }),
        )?;
        address(&v, repo)
    }

    /// The comment's address, on a line of its own.
    fn comment(&self, repo: &str, issue: u64, body_file: &Path) -> Result<String, String> {
        let body = std::fs::read_to_string(body_file)
            .map_err(|e| format!("{}: {e}", body_file.display()))?;
        let v = self.write(
            Method::POST,
            &format!("repos/{repo}/issues/{issue}/comments"),
            &json!({ "body": body }),
        )?;
        address(&v, repo)
    }

    fn repository(&self, repo: &str) -> Result<String, String> {
        let got = self.rest(Method::GET, &format!("repos/{repo}"), None)?;
        String::from_utf8(got.body.to_vec()).map_err(|_| format!("{repo}: not UTF-8"))
    }
}

/// The `html_url` of what GitHub made, with a newline, as `gh` printed it.
fn address(v: &Value, repo: &str) -> Result<String, String> {
    v["html_url"]
        .as_str()
        .map(|u| format!("{u}\n"))
        .ok_or_else(|| format!("{repo}: GitHub gave no address"))
}

/// How many issues and pull requests one query of [`Subjects`] asks about.
/// GitHub limits what one query may cost, and a factory's asks can name
/// hundreds of issues.
pub const SUBJECTS_PER_QUERY: usize = 50;

/// What a query of [`Subjects`] reads of each number: the same fields of an
/// issue and of a pull request.
const SUBJECT_FIELDS: &str = "__typename
      ... on Issue { state updatedAt labels(first: 100) { nodes { name } } }
      ... on PullRequest { state updatedAt labels(first: 100) { nodes { name } } }";

/// The query of [`Subjects`] for `numbers`: one field a number, `n<number>`.
pub fn subjects_query(numbers: &[u64]) -> String {
    let fields: String = numbers
        .iter()
        .map(|n| format!("    n{n}: issueOrPullRequest(number: {n}) {{ {SUBJECT_FIELDS} }}\n"))
        .collect();
    format!(
        "query($owner: String!, $name: String!) {{\n  repository(owner: $owner, name: $name) {{\n{fields}  }}\n}}"
    )
}

/// One number of a [`subjects_query`] answer: what it read, or why not. A
/// field GitHub named an error for is not read, even where part of it came
/// back: its labels may be the part missing.
fn subject_of(node: &Value, why: Option<&str>) -> Result<Subject, String> {
    if let Some(why) = why {
        return Err(why.to_owned());
    }
    if node.is_null() {
        return Err("GitHub answered nothing for it".to_owned());
    }
    let pull = match node["__typename"].as_str() {
        Some("Issue") => false,
        Some("PullRequest") => true,
        _ => return Err("GitHub did not say whether it is an issue".into()),
    };
    let state = s(node, "state");
    if state.is_empty() {
        return Err("GitHub gave no state".into());
    }
    Ok(Subject {
        pull,
        state,
        updated_at: s(node, "updatedAt"),
        labels: names_of(node),
    })
}

/// What one [`subjects_query`] answer `v` says of each number of `chunk`.
/// The answer may be partial: GitHub answers a number that is no issue with
/// that field null and an error naming it, and the other fields still read.
/// An error that names no field may be about any of them, so it fails every
/// number, as an answer with no repository does.
fn subjects_of(v: &Value, chunk: &[u64]) -> Read {
    let errors: Vec<(&str, &str)> = v["errors"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|e| {
            let field = e["path"][1].as_str().unwrap_or_default();
            (field, e["message"].as_str().unwrap_or("no message"))
        })
        .collect();
    let fields = &v["data"]["repository"];
    let whole = if fields.is_object() {
        errors.iter().find(|(f, _)| f.is_empty()).map(|e| e.1)
    } else {
        Some(
            errors
                .first()
                .map_or("GitHub answered no repository", |e| e.1),
        )
    };
    if let Some(why) = whole {
        return chunk
            .iter()
            .map(|n| (*n, Err(format!("GraphQL: {why}"))))
            .collect();
    }
    chunk
        .iter()
        .map(|n| {
            let field = format!("n{n}");
            let why = errors.iter().find(|(f, _)| *f == field).map(|e| e.1);
            (*n, subject_of(&fields[&field], why))
        })
        .collect()
}

impl Subjects for Gh {
    fn subjects(&self, repo: &str, numbers: &[u64]) -> Read {
        let Some((owner, name)) = repo.split_once('/') else {
            return numbers
                .iter()
                .map(|n| (*n, Err(format!("{repo}: not owner/name"))))
                .collect();
        };
        let mut read = Vec::new();
        for chunk in numbers.chunks(SUBJECTS_PER_QUERY) {
            let got = self
                .rest(
                    Method::POST,
                    "graphql",
                    Some(&json!({
                        "query": subjects_query(chunk),
                        "variables": {"owner": owner, "name": name},
                    })),
                )
                .and_then(|got| {
                    serde_json::from_slice::<Value>(&got.body)
                        .map_err(|_| "GraphQL: not JSON".to_owned())
                });
            match got {
                Ok(v) => read.extend(subjects_of(&v, chunk)),
                Err(why) => read.extend(chunk.iter().map(|n| (*n, Err(why.clone())))),
            }
        }
        read
    }
}

#[cfg(test)]
mod subject_tests {
    use super::*;

    fn open() -> Value {
        json!({"__typename": "Issue", "state": "OPEN", "updatedAt": "2026-11-02T00:00:00Z",
               "labels": {"nodes": [{"name": "bug"}]}})
    }

    #[test]
    fn a_number_github_named_an_error_for_is_not_read_even_with_part_of_it() {
        let v = json!({
            "data": {"repository": {"n1": open(), "n2": null, "n3": open()}},
            "errors": [
                {"path": ["repository", "n2"], "message": "no such issue"},
                {"path": ["repository", "n3", "labels"], "message": "labels timed out"},
            ],
        });
        let read = subjects_of(&v, &[1, 2, 3, 4]);
        assert_eq!(read[0].1.as_ref().unwrap().labels, ["bug"]);
        assert_eq!(read[1].1, Err("no such issue".into()));
        assert_eq!(
            read[2].1,
            Err("labels timed out".into()),
            "partial is not read"
        );
        assert_eq!(read[3].1, Err("GitHub answered nothing for it".into()));
    }

    #[test]
    fn an_error_about_no_field_or_no_repository_fails_every_number() {
        let v = json!({
            "data": {"repository": {"n1": open()}},
            "errors": [{"message": "something went wrong"}],
        });
        assert_eq!(
            subjects_of(&v, &[1]),
            vec![(1, Err("GraphQL: something went wrong".into()))]
        );
        let v =
            json!({"data": null, "errors": [{"type": "RATE_LIMITED", "message": "rate limited"}]});
        assert_eq!(
            subjects_of(&v, &[1, 2]),
            vec![
                (1, Err("GraphQL: rate limited".into())),
                (2, Err("GraphQL: rate limited".into()))
            ]
        );
        assert_eq!(
            subjects_of(&json!({}), &[1]),
            vec![(1, Err("GraphQL: GitHub answered no repository".into()))]
        );
    }
}
