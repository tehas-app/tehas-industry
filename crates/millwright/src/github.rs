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
use crate::overlap::{Line, Pull, Running};
use crate::pulls::{self, Linked, Note, Titles};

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

/// `s` percent-encoded for a URL: every byte but the unreserved ones.
pub(crate) fn escape(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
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

    /// The operator's credential and the API root, for the ports'
    /// `Actor::Operator` (`file-issue`): the token, asking `gh` for it the
    /// first time when none was given, and the root, as this value sends
    /// its own requests.
    pub fn operator(&self) -> Result<(String, String), String> {
        let api = self.api()?.to_owned();
        Ok((self.token()?, api))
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
        self.write(
            Method::POST,
            &format!("repos/{repo}/issues/{number}/labels"),
            &json!({ "labels": [label] }),
        )
        .map(|_| ())
    }

    /// A label that is not there is gone already: GitHub's 404.
    fn remove_label(&self, repo: &str, number: u64, label: &str) -> Result<(), String> {
        match self.write(
            Method::DELETE,
            &format!("repos/{repo}/issues/{number}/labels/{}", escape(label)),
            &json!({}),
        ) {
            Ok(_) => Ok(()),
            Err(why) if why.starts_with("GitHub answered 404 ") => Ok(()),
            Err(why) => Err(why),
        }
    }
}
