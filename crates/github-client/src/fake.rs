//! A fake GitHub API on 127.0.0.1: the installation token, the sign-in, the
//! GraphQL issues query and the GraphQL closed issues query, the `epic` label
//! writes, which it records in the order they came,
//! a release's git writes, a pull request, the code host's pull requests as
//! GraphQL nodes,
//! the issues a person files and changes with their own token, a comment's
//! edit history, and a person's reads and filings in another repository. It is the
//! one fake GitHub of the workspace's tests, and the adapter's own: it speaks
//! GitHub's wire, which only this crate writes. It is built for this crate's
//! tests and, behind the `fake` feature, for the dev-dependencies that turn
//! it on (the binaries' tests that mint its tokens); no program builds it.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, header};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

pub const TOKEN: &str = "ghs_faketoken";
/// The user token the fake gives for any sign-in code but `bad`.
pub const USER_TOKEN: &str = "gho_fakeuser";
/// The login of the person who signs in.
pub const LOGIN: &str = "signed-in-person";
/// The user token of another account, `Someone-Else`.
pub const OTHER_USER_TOKEN: &str = "fake-other-user";
/// The user token of an App's account of the person's login.
pub const BOT_USER_TOKEN: &str = "fake-bot-user";
/// The device code the fake's device flow starts with: a poll with it is
/// granted.
pub const DEVICE_CODE: &str = "fake-device-code";
/// The device flow's grant type.
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// One request: its method, its path with the query, its authorization
/// header and its body.
pub type Call = (String, String, String, Value);

/// What the fake answers.
#[derive(Clone)]
pub struct Script {
    /// The `expires_at` of each token it mints.
    pub expires_at: String,
    /// Holds each REST write to a repository until the test opens it.
    pub write_gate: Option<Gate>,
    /// The open pull requests' labels read says there is always another page.
    pub open_pulls_endless: bool,
    /// The open pull requests' labels read gives none, so every closing pull
    /// request is read by id.
    pub open_pulls_none: bool,
    /// The closing pull requests `nodes(ids:)` does not resolve: a null node
    /// and an error each, as GitHub answers.
    pub unresolvable: Vec<String>,
    /// The GraphQL answers to the queue's issues query, one per page, in
    /// order.
    pub pages: Vec<Value>,
    /// The GraphQL answers to the achievements' closed issues query, one per
    /// page, in order. Kept apart from `pages`: the two queries are read on
    /// their own and a test asks for one of them.
    pub closed: Vec<Value>,
    /// Answer a closed issues query with this status instead of 200. An
    /// answer that is not 200 is a failed read whatever its body holds.
    pub closed_status: Option<u16>,
    /// Answer every closed issues request with the script's first page and a
    /// cursor of the fake's own making (`mark` under the count of pages handed
    /// out), so a read is walked page by page over cursors it has never seen.
    /// For driving a read past its ceiling on pages: a proxy replaying one
    /// answer, a GitHub edge with a stale payload.
    pub closed_fresh_cursor: Option<String>,
    /// How many fresh cursors this script has handed out, so no two are alike.
    pub fresh_issued: Arc<AtomicUsize>,
    /// The text of every file the contents API is asked for.
    pub file: String,
    /// The commit a tag already points at: a new one of the same name is
    /// refused with 422, as GitHub refuses it.
    pub tag_on: Option<String>,
    /// The branches an open pull request uses.
    pub open_heads: Vec<String>,
    /// The commit a branch that is there already points at, as GitHub gives
    /// it: a person's own branch of the bump's name. None: the bump commit
    /// last made, as industry made it.
    pub branch_commit: Option<Value>,
    /// The `data` of the answer to the issue options query (types and issue
    /// fields).
    pub options: Value,
    /// The GraphQL answers to the issue fields query, one per page.
    pub fields: Vec<Value>,
    /// The `data` of the answer to the workshop's read of refreshed pull
    /// requests' files. Null: a GraphQL error.
    pub pull_files_data: Value,
    /// Answer a mutation whose query holds this word with a GraphQL error.
    pub refuse_mutation: Option<String>,
    /// Answer a mutation whose query holds this word with GitHub's refusal
    /// for good, a validation error, as it answers a link that would make a
    /// cycle. Recorded as asked all the same.
    pub invalid_mutation: Option<String>,
    /// The closed pull requests the REST list gives, in the order given, 100
    /// to a page.
    pub pulls: Vec<Value>,
    /// What `GET .../pulls/<number>` answers for any number. Null: 404.
    pub pull: Value,
    /// The pull requests the code host's list question (github-client's
    /// ports, `changes`) gives, as GraphQL nodes in the order given, all on
    /// one page.
    pub pull_requests: Vec<Value>,
    /// What the code host's question of one pull request whole (`change`)
    /// answers for any number, as a GraphQL node. Null: GitHub's NOT_FOUND
    /// error.
    pub pull_request: Value,
    /// Answer the installation token's requests on one budget as GitHub
    /// answers a spent one.
    pub limited: Option<Limited>,
    /// The repository's tags, as the REST list gives them.
    pub tags: Vec<Value>,
    /// The repository's milestones, open and closed.
    pub milestones: Vec<Value>,
    /// The closed issues of any milestone.
    pub milestone_closed: Vec<Value>,
    /// What a merge answers. None: 200, merged.
    pub merge_status: Option<u16>,
    /// The issues of any milestone, as the GraphQL read of one gives its
    /// nodes, all on one page.
    pub members: Vec<Value>,
    /// The open issues the board's question of the open work gives
    /// (github-client's ports, `Board::open_work`), all on one page. None:
    /// that question is answered as the fields read is.
    pub open_work: Option<Vec<OpenIssue>>,
}

/// An open issue as the board's question of the open work reads it: what a
/// test sets, the rest of the answer the fake's ([`OpenIssue::node`]).
#[derive(Clone, Debug)]
pub struct OpenIssue {
    pub number: u64,
    pub title: String,
    pub body: String,
    /// Its labels' names.
    pub labels: Vec<String>,
}

impl OpenIssue {
    /// An open issue of `number` and `title`, with no body and no label.
    pub fn new(number: u64, title: &str) -> OpenIssue {
        OpenIssue {
            number,
            title: title.to_owned(),
            body: String::new(),
            labels: Vec::new(),
        }
    }

    /// Its node, with every field the question asks (`ports::board`'s
    /// `item_fields`: `tickets::digest_fields`, `tickets::beside_fields`,
    /// the comments page, and one history per kind the queue reads under
    /// `h0` to `h3`), filed by a person, nothing beside it, no history.
    /// GitHub answers no GraphQL question without a token, so this is
    /// written in the question's shape, not recorded.
    fn node(&self) -> impl serde::Serialize + use<> {
        let page = json!({"hasNextPage": false, "endCursor": null,
                          "hasPreviousPage": false, "startCursor": null});
        let none = json!({"totalCount": 0, "nodes": []});
        let history = json!({"pageInfo": page, "nodes": []});
        let labels = self
            .labels
            .iter()
            .enumerate()
            .map(|(i, name)| json!({"id": format!("LA_{i}"), "name": name}))
            .collect::<Vec<_>>();
        let mut node = json!({"__typename": "Issue", "number": self.number,
            "repository": {"nameWithOwner": "acme/acme-web"},
            "title": self.title, "body": self.body, "state": "OPEN", "stateReason": null,
            "url": format!("https://github.com/acme/acme-web/issues/{}", self.number),
            "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-02T00:00:00Z",
            "closedAt": null, "lastEditedAt": null, "authorAssociation": "MEMBER",
            "author": {"__typename": "User", "login": "filer", "databaseId": 11},
            "editor": null, "issueType": null, "milestone": null, "parent": null,
            "labels": {"totalCount": labels.len(), "nodes": labels},
            "assignees": none, "closes": {"nodes": []}, "blockedBy": none, "subIssues": none,
            "mentions": {"pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []},
            "comments": {"totalCount": 0, "pageInfo": page, "nodes": []}});
        for alias in ["h0", "h1", "h2", "h3"] {
            node[alias] = history.clone();
        }
        node
    }
}

/// A spent budget of the installation.
#[derive(Clone, Copy, Debug)]
pub struct Limited {
    /// The GraphQL budget when true, else the REST one: the other answers
    /// as usual, as GitHub keeps the two apart.
    pub graphql: bool,
    /// The `x-ratelimit-reset` it sends, in seconds since the epoch.
    pub reset: i64,
}

/// A gate the fake holds REST writes to a repository at, shut until the test
/// opens it: a test can then act while a write is out, for as long as it
/// takes, and know the write is out because the gate says one is held.
#[derive(Clone)]
pub struct Gate {
    open: Arc<tokio::sync::watch::Sender<bool>>,
    held: Arc<tokio::sync::watch::Sender<usize>>,
}

impl Gate {
    pub fn shut() -> Gate {
        Gate {
            open: Arc::new(tokio::sync::watch::channel(false).0),
            held: Arc::new(tokio::sync::watch::channel(0).0),
        }
    }

    /// Lets every write held and every later one through.
    pub fn open(&self) {
        self.open.send_replace(true);
    }

    /// Returns once a write is held at the gate.
    pub async fn holding(&self) {
        let mut held = self.held.subscribe();
        let _ = held.wait_for(|n| *n > 0).await;
    }

    async fn pass(&self) {
        let mut open = self.open.subscribe();
        self.held.send_modify(|n| *n += 1);
        let _ = open.wait_for(|o| *o).await;
    }
}

impl Default for Script {
    fn default() -> Script {
        Script {
            expires_at: "2099-01-01T00:00:00Z".into(),
            write_gate: None,
            open_pulls_endless: false,
            open_pulls_none: false,
            unresolvable: Vec::new(),
            pages: Vec::new(),
            closed: Vec::new(),
            closed_status: None,
            closed_fresh_cursor: None,
            fresh_issued: Arc::new(AtomicUsize::new(0)),
            file: String::new(),
            tag_on: None,
            open_heads: Vec::new(),
            branch_commit: None,
            options: json!({"repository": {"issueTypes": {"nodes": []}, "owner": {}}}),
            fields: Vec::new(),
            pull_files_data: Value::Null,
            refuse_mutation: None,
            invalid_mutation: None,
            pulls: Vec::new(),
            pull: Value::Null,
            pull_requests: Vec::new(),
            pull_request: Value::Null,
            limited: None,
            tags: Vec::new(),
            milestones: Vec::new(),
            milestone_closed: Vec::new(),
            merge_status: None,
            members: Vec::new(),
            open_work: None,
        }
    }
}

/// The issues a person reaches with their own token: the repository as they
/// see it, one issue to read and change and its timeline, and the issues
/// filed through the fake. Kept apart from [`Script`], which every request
/// reads a copy of: filing changes this.
pub struct Tracker {
    /// The status `GET /repos/acme/acme-web` answers with, and its body.
    pub repo_status: u16,
    pub repo: Value,
    /// The issue `GET` and `PATCH /repos/acme/acme-web/issues/<number>`
    /// answer for, by its `number`. Null: there is none.
    pub issue: Value,
    /// The issue's timeline events, all on the first page.
    pub timeline: Vec<Value>,
    /// The number the last filed issue took; the next one takes one more.
    pub next: u64,
    /// The issues filed, newest first, as the list by creator gives them.
    pub created: Vec<Value>,
    /// Hang up on the next filing instead of answering.
    pub drop_post: bool,
    /// ... after making the issue: GitHub made it, the client never heard.
    pub create_on_drop: bool,
    /// Make the next filed issue, then answer 502.
    pub fail_after_create: bool,
    /// The logins with write access to the repository, as its collaborator
    /// permission answers: any other login may only read.
    pub writers: Vec<String>,
    /// Set: every collaborator permission is answered with this status
    /// and no body, as when GitHub cannot be asked.
    pub permission_status: Option<u16>,
    /// Keep what a `PATCH` of the issue writes, so a later read sees it.
    pub keep_patch: bool,
    /// The state reasons a `PATCH` of the issue is refused with 422 for, as
    /// a tracker that does not know one answers.
    pub refused_reasons: Vec<String>,
    /// The issue comments `GET` and `PATCH
    /// /repos/acme/acme-web/issues/comments/<id>` answer for, by id: each
    /// `{"body", "html_url"}`. A `PATCH` keeps the body it writes.
    pub comments: BTreeMap<u64, Value>,
    /// Repositories other than acme/acme-web a person reaches, by
    /// `owner/name`: the status `GET /repos/<owner>/<name>` answers with,
    /// and its body. A filing there is answered 201 while that status is
    /// 200, else with it.
    pub elsewhere: std::collections::BTreeMap<String, (u16, Value)>,
    /// Set: a filing in a repository of `elsewhere` is answered with this
    /// status instead.
    pub elsewhere_filing: Option<u16>,
    /// The issues filed in `elsewhere`, oldest first: the repository, the
    /// token it came with and the body.
    pub filed_elsewhere: Vec<(String, String, Value)>,
}

impl Default for Tracker {
    fn default() -> Tracker {
        Tracker {
            repo_status: 200,
            repo: json!({
                "default_branch": "main", "private": false, "has_issues": true,
                "archived": false,
                "permissions": {"pull": true, "triage": false, "push": false},
            }),
            issue: Value::Null,
            timeline: Vec::new(),
            next: 41,
            created: Vec::new(),
            drop_post: false,
            keep_patch: false,
            refused_reasons: Vec::new(),
            comments: BTreeMap::new(),
            create_on_drop: false,
            fail_after_create: false,
            writers: Vec::new(),
            permission_status: None,
            elsewhere: std::collections::BTreeMap::new(),
            elsewhere_filing: None,
            filed_elsewhere: Vec::new(),
        }
    }
}

#[derive(Default)]
pub struct Record {
    pub mints: u32,
    /// The body of each mint (`null` for an unscoped one) and the
    /// installation it was asked for.
    pub mint_bodies: Vec<(u64, Value)>,
    /// Label writes, as ("epic", issue).
    pub writes: Vec<(String, u64)>,
    /// Every request's method and path, query included.
    pub requests: Vec<String>,
    /// Every request whole, with the token it came with.
    pub calls: Vec<Call>,
    /// Every GraphQL request body of the queue's issues query.
    pub graphql: Vec<Value>,
    /// The reads of the closing pull requests' labels.
    pub pull_labels: Vec<Value>,
    /// How many ids each `nodes(ids:)` read asked for.
    pub node_ids: Vec<usize>,
    /// How many `GET`s were answered 304, their ETag named.
    pub not_modified: usize,
    /// Every GraphQL request body of the closed issues query.
    pub closed: Vec<Value>,
    /// The releases' requests: method and path, the token it came with
    /// ("app" or "user"), and its body.
    pub release: Vec<(String, String, Value)>,
    /// The branches made, which GitHub keeps after a pull request closes.
    pub branches: Vec<String>,
    /// The body of the last commit made through the git data API.
    pub commit: Option<Value>,
    /// Every GraphQL mutation's variables, as (the mutation's field, variables).
    pub mutations: Vec<(String, Value)>,
    /// How many GraphQL requests came, questions and mutations alike.
    pub questions: usize,
}

pub struct Fake {
    pub url: String,
    pub record: Arc<Mutex<Record>>,
    script: Arc<Mutex<Script>>,
    tracker: Arc<Mutex<Tracker>>,
    /// Dropped with the fake, which ends its thread: a test binary of a
    /// thousand tests would otherwise keep every fake's runtime and sockets
    /// open to its end, and run out of files under a limit of 1024.
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl Fake {
    /// Answer from now on with `script`. The setters below all rebuild the
    /// script from the current one, so a test that needs more than one knob
    /// changed says so with `with` and no field can be left behind.
    pub fn set(&self, script: Script) {
        *self.script.lock().unwrap() = script;
    }

    /// Answer from now on with `script` changed by `change`, so a test names
    /// the fields it wants and the rest of the script stays as it was.
    pub fn with(&self, change: impl FnOnce(Script) -> Script) {
        let current = self.script.lock().unwrap().clone();
        *self.script.lock().unwrap() = change(current);
    }

    /// Change the issues a person reaches, from now on.
    pub fn tracker(&self, change: impl FnOnce(&mut Tracker)) {
        change(&mut self.tracker.lock().unwrap());
    }

    /// What `read` finds in the issues a person reaches.
    pub fn tracker_read<T>(&self, read: impl FnOnce(&Tracker) -> T) -> T {
        read(&self.tracker.lock().unwrap())
    }

    /// Every request so far, in the order they came.
    pub fn calls(&self) -> Vec<Call> {
        self.record.lock().unwrap().calls.clone()
    }

    pub fn mints(&self) -> u32 {
        self.record.lock().unwrap().mints
    }

    pub fn writes(&self) -> Vec<(String, u64)> {
        self.record.lock().unwrap().writes.clone()
    }

    pub fn requests(&self) -> Vec<String> {
        self.record.lock().unwrap().requests.clone()
    }

    pub fn release(&self) -> Vec<(String, String, Value)> {
        self.record.lock().unwrap().release.clone()
    }

    pub fn graphql(&self) -> Vec<Value> {
        self.record.lock().unwrap().graphql.clone()
    }

    /// How many ids each `nodes(ids:)` read asked for.
    pub fn node_ids(&self) -> Vec<usize> {
        self.record.lock().unwrap().node_ids.clone()
    }

    /// How many `GET`s were answered 304, their ETag named.
    pub fn not_modified(&self) -> usize {
        self.record.lock().unwrap().not_modified
    }

    /// The reads of the closing pull requests' labels.
    pub fn pull_labels(&self) -> Vec<Value> {
        self.record.lock().unwrap().pull_labels.clone()
    }

    pub fn mutations(&self) -> Vec<(String, Value)> {
        self.record.lock().unwrap().mutations.clone()
    }

    /// How many GraphQL requests came, questions and mutations alike.
    pub fn questions(&self) -> usize {
        self.record.lock().unwrap().questions
    }

    pub fn closed_queries(&self) -> Vec<Value> {
        self.record.lock().unwrap().closed.clone()
    }

    /// The HTTP status to answer a closed issues query with, instead of 200.
    /// For a read's answer that is not an answer: a proxy's page, a rate
    /// limit, a repository that is not there.
    pub fn closed_status(&self, status: u16) {
        self.with(|s| Script {
            closed_status: Some(status),
            ..s
        });
    }

    /// Hand every closed issues request the script's first page and a cursor of
    /// the fake's own: a read that must keep paging over cursors it has not seen.
    pub fn closed_fresh_cursor(&self, prefix: &str) {
        self.with(|s| Script {
            closed_fresh_cursor: Some(prefix.to_owned()),
            ..s
        });
    }
}

pub fn start(script: Script) -> Fake {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let record = Arc::new(Mutex::new(Record::default()));
    let shared = record.clone();
    let script = Arc::new(Mutex::new(script));
    let answers = Arc::clone(&script);
    let tracker = Arc::new(Mutex::new(Tracker::default()));
    let issues = Arc::clone(&tracker);
    let (stop, mut stopped) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let stream = tokio::select! {
                    got = listener.accept() => got.unwrap().0,
                    _ = &mut stopped => return,
                };
                let script = answers.clone();
                let record = shared.clone();
                let tracker = issues.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let script = script.lock().unwrap().clone();
                        let record = record.clone();
                        let tracker = tracker.clone();
                        async move {
                            answer(&script, &tracker, &record, req)
                                .await
                                .ok_or_else(|| std::io::Error::other("the fake hung up"))
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
    });
    Fake {
        url: format!("http://127.0.0.1:{port}"),
        record,
        script,
        tracker,
        _stop: stop,
    }
}

/// None hangs up on the client.
async fn answer(
    script: &Script,
    tracker: &Mutex<Tracker>,
    record: &Mutex<Record>,
    req: Request<Incoming>,
) -> Option<Response<Full<Bytes>>> {
    let method = req.method().clone();
    let path = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_default();
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let has_agent = req.headers().contains_key(header::USER_AGENT);
    let asked_tag = req
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = req.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    {
        let mut r = record.lock().unwrap();
        r.requests.push(format!("{method} {path}"));
        r.calls
            .push((method.to_string(), path.clone(), auth.clone(), body.clone()));
    }
    // GitHub refuses a request without a user agent.
    if !has_agent {
        return Some(reply(403, json!({"message": "no user agent"})));
    }
    if let Some(r) = elsewhere(&mut tracker.lock().unwrap(), &method, &path, &auth, &body) {
        return Some(r);
    }
    if let Some(r) = filing(&mut tracker.lock().unwrap(), &method, &path, &auth, &body) {
        return r;
    }
    let repo = {
        let t = tracker.lock().unwrap();
        (t.repo_status, t.repo.clone())
    };
    let get = method == Method::GET;
    if !get
        && path.starts_with("/repos/")
        && let Some(gate) = &script.write_gate
    {
        gate.pass().await;
    }
    let answered = respond(script, &repo, record, method, &path, &auth, &body);
    Some(if get {
        tagged(answered, asked_tag, record).await
    } else {
        answered
    })
}

/// A `GET`'s 200 with an ETag of its body, as GitHub sends one, or a 304
/// with no body when the request named that ETag already.
async fn tagged(
    answered: Response<Full<Bytes>>,
    asked: Option<String>,
    record: &Mutex<Record>,
) -> Response<Full<Bytes>> {
    if answered.status() != StatusCode::OK {
        return answered;
    }
    let (mut parts, body) = answered.into_parts();
    let bytes = body
        .collect()
        .await
        .map(|b| b.to_bytes())
        .unwrap_or_default();
    // FNV-1a: any stable digest of the body does.
    let digest = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    });
    let tag = format!("\"{digest:016x}\"");
    if asked.as_deref() == Some(tag.as_str()) {
        record.lock().unwrap().not_modified += 1;
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, tag)
            .body(Full::new(Bytes::new()))
            .unwrap();
    }
    parts
        .headers
        .insert(header::ETAG, header::HeaderValue::from_str(&tag).unwrap());
    Response::from_parts(parts, Full::new(bytes))
}

/// Every route but a person's issues, which [`filing`] answers.
fn respond(
    script: &Script,
    repo: &(u16, Value),
    record: &Mutex<Record>,
    method: Method,
    path: &str,
    auth: &str,
    body: &Value,
) -> Response<Full<Bytes>> {
    if method == Method::POST
        && path.starts_with("/app/installations/")
        && path.ends_with("/access_tokens")
    {
        // A JWT is three base64url parts; its header always starts eyJ.
        if !auth.starts_with("Bearer eyJ") || auth.matches('.').count() != 2 {
            return reply(
                401,
                json!({"message": "A JSON web token could not be decoded"}),
            );
        }
        // A repository named `uninstalled` or `unlisted` is one the app is
        // not installed on.
        if body["repositories"]
            .as_array()
            .is_some_and(|r| r.contains(&json!("uninstalled")) || r.contains(&json!("unlisted")))
        {
            return reply(422, json!({"message": "repositories not accessible"}));
        }
        let installation = path
            .trim_start_matches("/app/installations/")
            .trim_end_matches("/access_tokens")
            .parse()
            .unwrap_or_default();
        let mut rec = record.lock().unwrap();
        rec.mints += 1;
        rec.mint_bodies.push((installation, body.clone()));
        drop(rec);
        return reply(
            201,
            json!({"token": TOKEN, "expires_at": script.expires_at}),
        );
    }
    // The installation of the app on a repository's owner (77; 88 for
    // `other-owner`; none for `nobody`, nor for a repository named
    // `unlisted`, which the owner's installation does not select), and who
    // the app is.
    if method == Method::GET && path.starts_with("/repos/") && path.ends_with("/installation") {
        if !auth.starts_with("Bearer eyJ") {
            return reply(
                401,
                json!({"message": "A JSON web token could not be decoded"}),
            );
        }
        let mut parts = path.split('/').skip(2);
        return match (parts.next(), parts.next()) {
            (Some("nobody"), _) | (_, Some("unlisted")) => {
                reply(404, json!({"message": "Not Found"}))
            }
            (Some("other-owner"), _) => reply(200, json!({"id": 88})),
            _ => reply(200, json!({"id": 77})),
        };
    }
    if method == Method::GET && path == "/app" {
        if !auth.starts_with("Bearer eyJ") {
            return reply(
                401,
                json!({"message": "A JSON web token could not be decoded"}),
            );
        }
        return reply(200, json!({"slug": "acme-industry", "id": 12345}));
    }
    // The device flow's start, which github.com answers: the client
    // `no-device` has it switched off, and `odd-code` is given a user code
    // a terminal would act on.
    if method == Method::POST && path == "/login/device/code" {
        return match body["client_id"].as_str() {
            Some("no-device") => reply(200, json!({"error": "device_flow_disabled"})),
            Some(client) => {
                let user_code = if client == "odd-code" {
                    "WDJB\u{1b}[2J"
                } else {
                    "WDJB-MJHT"
                };
                reply(
                    200,
                    json!({
                        "device_code": DEVICE_CODE,
                        "user_code": user_code,
                        "verification_uri": "https://github.com/login/device",
                        "expires_in": 899,
                        "interval": 5,
                    }),
                )
            }
            None => reply(400, json!({"error": "unsupported_grant_type"})),
        };
    }
    // The sign-in's web flow, the device flow's polls and a user token's
    // refresh, which github.com answers, and who signed in.
    if method == Method::POST && path == "/login/oauth/access_token" {
        let (client, secret) = (&body["client_id"], &body["client_secret"]);
        return match body["grant_type"].as_str() {
            // One poll of the device flow, which sends no client secret.
            // The device code says what the person did: `pending` not yet,
            // `slow` not yet and too often, `expired` too late, `denied`
            // no, `forever` yes on an App whose user tokens never expire,
            // `other` yes as another account, `bot` yes as an App's account of
            // the same name; [`DEVICE_CODE`] yes. `token-expired` is too
            // late in the other name GitHub's docs give it. `steady` is not
            // yet at each odd poll and too often at each even one, its
            // `slow_down` naming no interval.
            Some(DEVICE_GRANT) if *client != json!("client-id") || !secret.is_null() => {
                reply(200, json!({"error": "incorrect_client_credentials"}))
            }
            Some(DEVICE_GRANT) => match body["device_code"].as_str() {
                Some("pending") => reply(200, json!({"error": "authorization_pending"})),
                Some("slow") => reply(200, json!({"error": "slow_down", "interval": 10})),
                Some("expired") => reply(200, json!({"error": "expired_token"})),
                Some("token-expired") => reply(200, json!({"error": "token_expired"})),
                Some("steady") => {
                    let polls = record
                        .lock()
                        .unwrap()
                        .calls
                        .iter()
                        .filter(|(_, _, _, b)| b["device_code"] == json!("steady"))
                        .count();
                    if polls % 2 == 0 {
                        reply(200, json!({"error": "slow_down"}))
                    } else {
                        reply(200, json!({"error": "authorization_pending"}))
                    }
                }
                Some("denied") => reply(200, json!({"error": "access_denied"})),
                Some("forever") => reply(
                    200,
                    json!({"access_token": USER_TOKEN, "token_type": "bearer", "scope": ""}),
                ),
                Some("other") => expiring(OTHER_USER_TOKEN, "fake-refresh-other"),
                Some("bot") => expiring(BOT_USER_TOKEN, "fake-refresh-bot"),
                Some(DEVICE_CODE) => expiring(USER_TOKEN, "fake-refresh-1"),
                _ => reply(200, json!({"error": "incorrect_device_code"})),
            },
            // A user token's refresh: `revoked` is a refresh token GitHub
            // no longer takes, `fake-refresh-other` is another account's,
            // and any other is traded for a new pair, the refresh token
            // rotated.
            Some("refresh_token")
                if *client != json!("client-id") || *secret != json!("client-secret") =>
            {
                reply(200, json!({"error": "incorrect_client_credentials"}))
            }
            Some("refresh_token") => match body["refresh_token"].as_str() {
                Some("revoked") | None => reply(200, json!({"error": "bad_refresh_token"})),
                Some("fake-refresh-other") => expiring(OTHER_USER_TOKEN, "fake-refresh-other"),
                Some(_) => expiring(USER_TOKEN, "fake-refresh-2"),
            },
            // The web flow: `bad` and a client of another secret are
            // refused, as GitHub refuses them, in a 200. `forever` is
            // granted a token that never expires; any other code one of
            // eight hours, as an App's user tokens are.
            _ if *secret != json!("client-secret") => {
                reply(200, json!({"error": "incorrect_client_credentials"}))
            }
            _ if body["code"] == json!("bad") => {
                reply(200, json!({"error": "bad_verification_code"}))
            }
            _ if body["code"] == json!("forever") => reply(
                200,
                json!({"access_token": USER_TOKEN, "token_type": "bearer"}),
            ),
            _ => expiring(USER_TOKEN, "fake-refresh-web"),
        };
    }
    if method == Method::GET && path == "/user" {
        if auth == format!("Bearer {OTHER_USER_TOKEN}") {
            return reply(
                200,
                json!({"login": "Someone-Else", "id": 4343, "type": "User"}),
            );
        }
        if auth == format!("Bearer {BOT_USER_TOKEN}") {
            return reply(200, json!({"login": LOGIN, "id": 4444, "type": "Bot"}));
        }
        if !as_user(auth) {
            return reply(401, json!({"message": "Bad credentials"}));
        }
        return reply(200, json!({"login": LOGIN, "id": 4242, "type": "User"}));
    }
    if let Some(r) = release(script, repo, record, &method, path, auth, body) {
        return r;
    }
    if auth != format!("Bearer {TOKEN}") {
        return reply(401, json!({"message": "Bad credentials"}));
    }
    if let Some(limit) = script.limited {
        let graphql = method == Method::POST && path == "/graphql";
        if graphql == limit.graphql {
            return limited(limit, graphql);
        }
    }
    if method == Method::POST && path == "/graphql" {
        record.lock().unwrap().questions += 1;
        // The two queries are answered apart, each from its own pages. The
        // closed read is the one that sends a `since`, which is what the
        // production query's variables name; routing on a word of the query
        // text would let a renamed variable send the read to the queue's pages
        // and have the ceiling asserted against the wrong handler.
        // The fields reads and writes are told apart by their query's text:
        // each asks for a field no other query of workshop's names.
        let query = body["query"].as_str().unwrap_or("");
        if query.trim_start().starts_with("mutation") {
            let field = ["updateIssueIssueType", "addBlockedBy", "removeBlockedBy"]
                .into_iter()
                .find(|f| query.contains(f))
                .unwrap_or("unknown");
            if script
                .refuse_mutation
                .as_deref()
                .is_some_and(|w| query.contains(w))
            {
                return reply(200, json!({"errors": [{"message": "not allowed"}]}));
            }
            record
                .lock()
                .unwrap()
                .mutations
                .push((field.to_owned(), body["variables"].clone()));
            if script
                .invalid_mutation
                .as_deref()
                .is_some_and(|w| query.contains(w))
            {
                return reply(
                    200,
                    json!({"data": {field: null}, "errors": [{"type": "UNPROCESSABLE",
                        "message": "Validation failed: this dependency would create a cycle"}]}),
                );
            }
            return reply(200, json!({"data": {field: {"issue": {"number": 1}}}}));
        }
        // The code host's reads in github-client's ports, told apart by the
        // variables each sends, not its text: the pull requests a filter
        // takes (its states), and one pull request whole (its number and
        // how many of each list).
        let vars = &body["variables"];
        if vars["states"].is_array() {
            return reply(
                200,
                json!({"data": {"repository": {"databaseId": 1, "pullRequests": {
                    "totalCount": script.pull_requests.len(),
                    "pageInfo": {"hasNextPage": false, "endCursor": null},
                    "nodes": script.pull_requests}}}}),
            );
        }
        if vars["number"].is_u64() && vars["first"].is_u64() {
            if script.pull_request.is_null() {
                return reply(
                    200,
                    json!({"data": {"repository": {"databaseId": 1, "pullRequest": null}},
                           "errors": [{"type": "NOT_FOUND", "path": ["repository", "pullRequest"],
                                       "message": "Could not resolve to a PullRequest."}]}),
                );
            }
            return reply(
                200,
                json!({"data": {"repository": {"databaseId": 1, "pullRequest": script.pull_request}}}),
            );
        }
        if query.contains("pullRequest(number:") {
            if script.pull_files_data.is_null() {
                return reply(
                    200,
                    json!({"errors": [{"message": "no such pull request"}]}),
                );
            }
            return reply(200, json!({"data": script.pull_files_data}));
        }
        // A milestone's issues, read again right before a release is
        // decided.
        if query.contains("milestoneNumber") {
            record.lock().unwrap().release.push((
                "POST /graphql".into(),
                "app".into(),
                body.clone(),
            ));
            return reply(
                200,
                json!({"data": {"repository": {"issues": {
                    "pageInfo": {"hasNextPage": false, "endCursor": null},
                    "nodes": script.members}}}}),
            );
        }
        if query.contains("issueTypes(") {
            return reply(200, json!({"data": script.options}));
        }
        // The queue's reads ask for the links and the type too, so the
        // fields read is told apart by its type events.
        if query.contains("ISSUE_TYPE_ADDED_EVENT") {
            // The board's question of the open work asks the type events
            // too; it is the one of them that sends a history's cursor. That
            // `cursor` variable is all that tells it apart here, so a change
            // to the board's question (ports::board::list_question) that
            // drops or renames it must change this test too.
            if let Some(issues) = &script.open_work
                && body["variables"].get("cursor").is_some()
            {
                let nodes = issues.iter().map(OpenIssue::node).collect::<Vec<_>>();
                let keys = issues
                    .iter()
                    .map(|i| {
                        json!({"number": i.number, "createdAt": "2026-01-01T00:00:00Z",
                               "closedAt": null,
                               "closedByPullRequestsReferences": {"totalCount": 0}})
                    })
                    .collect::<Vec<_>>();
                return reply(
                    200,
                    json!({"data": {"repository": {
                        "list": {"totalCount": issues.len(),
                                 "pageInfo": {"hasNextPage": false, "endCursor": null},
                                 "nodes": nodes},
                        "keys": {"nodes": keys}}}}),
                );
            }
            let page = match body["variables"]["after"].as_str() {
                None => 0,
                Some(c) => c.trim_start_matches('f').parse::<usize>().unwrap_or(99),
            };
            return match script.fields.get(page) {
                Some(p) => reply(200, with_links(p.clone())),
                None => reply(200, json!({"errors": [{"message": "no such page"}]})),
            };
        }
        let closed = body["variables"]["since"].is_string();
        if closed {
            record.lock().unwrap().closed.push(body.clone());
            if let Some(status) = script.closed_status {
                return reply(
                    status,
                    json!({"documentation_url": "https://docs.github.com"}),
                );
            }
            return closed_page(script, body);
        }
        // The labels of the pull requests that close the issues, read apart
        // from them: from the closing pull requests of every page.
        if query.contains("nodes { id labels(first: 50)") {
            let read = {
                let mut r = record.lock().unwrap();
                r.pull_labels.push(body.clone());
                r.pull_labels.len()
            };
            let nodes: Vec<Value> = if script.open_pulls_none || script.open_pulls_endless {
                Vec::new()
            } else {
                closing_pulls(&script.pages).into_values().collect()
            };
            let (more, cursor) = if script.open_pulls_endless {
                (true, json!(format!("p{read}")))
            } else {
                (false, Value::Null)
            };
            return reply(
                200,
                json!({"data": {"repository": {"pullRequests": {
                    "pageInfo": {"hasNextPage": more, "endCursor": cursor},
                    "nodes": nodes}}}}),
            );
        }
        if query.contains("nodes(ids:") {
            let all = closing_pulls(&script.pages);
            let ids: Vec<&str> = body["variables"]["ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            record.lock().unwrap().node_ids.push(ids.len());
            let unresolved = |id: &str| script.unresolvable.iter().any(|u| u == id);
            let nodes: Vec<Value> = ids
                .iter()
                .map(|id| match all.get(*id) {
                    Some(n) if !unresolved(id) => n.clone(),
                    _ => Value::Null,
                })
                .collect();
            let errors: Vec<Value> = ids
                .iter()
                .filter(|id| unresolved(id) || !all.contains_key(**id))
                .map(|id| json!({"type": "NOT_FOUND", "message": format!("Could not resolve to a node with the global id of '{id}'")}))
                .collect();
            return reply(200, json!({"data": {"nodes": nodes}, "errors": errors}));
        }
        record.lock().unwrap().graphql.push(body.clone());
        let page = match body["variables"]["after"].as_str() {
            None => 0,
            Some(c) => c.trim_start_matches('c').parse::<usize>().unwrap_or(99),
        };
        // The queue's read asks for no labels of a closing pull request:
        // the page gives it none, and an id each, as GitHub does.
        let apart = query.contains("{ id number headRefName }");
        let shaped = |p: &Value| {
            if apart {
                without_pull_labels(p.clone())
            } else {
                p.clone()
            }
        };
        return match script.pages.get(page) {
            Some(p) if query.contains("blockedBy(") => reply(200, with_links(shaped(p))),
            Some(p) => reply(200, shaped(p)),
            None => reply(200, json!({"errors": [{"message": "no such page"}]})),
        };
    }
    let rest = path.strip_prefix("/repos/acme/acme-web/").unwrap_or("");
    if method == Method::GET && rest.starts_with("pulls?") {
        if !rest.contains("state=closed") || !rest.contains("sort=updated") {
            return reply(400, json!({"message": "unexpected list"}));
        }
        let page = rest
            .split('&')
            .find_map(|kv| kv.strip_prefix("page="))
            .and_then(|p| p.parse::<usize>().ok())
            .unwrap_or(1);
        let items: Vec<Value> = script
            .pulls
            .iter()
            .skip((page - 1) * 100)
            .take(100)
            .cloned()
            .collect();
        return reply(200, Value::Array(items));
    }
    if method == Method::GET
        && let Some(n) = rest
            .strip_prefix("pulls/")
            .map(|r| r.split('?').next().unwrap_or(r))
        && n.parse::<u64>().is_ok()
    {
        if script.pull.is_null() {
            return reply(404, json!({"message": "Not Found"}));
        }
        return reply(200, script.pull.clone());
    }
    if let Some(n) = rest
        .strip_prefix("issues/")
        .and_then(|r| r.strip_suffix("/labels"))
        .and_then(|n| n.parse::<u64>().ok())
        && method == Method::POST
    {
        if *body != json!({"labels": ["epic"]}) {
            return reply(422, json!({"message": "unexpected labels"}));
        }
        record.lock().unwrap().writes.push(("epic".into(), n));
        return reply(200, body["labels"].clone());
    }
    reply(404, json!({"message": "Not Found"}))
}

/// A release's requests: the repository, its default branch, a file, and the
/// git and pull request writes a bump makes, and the tag. Either token is
/// taken, and the record says which came.
fn release(
    script: &Script,
    repo: &(u16, Value),
    record: &Mutex<Record>,
    method: &Method,
    path: &str,
    auth: &str,
    body: &Value,
) -> Option<Response<Full<Bytes>>> {
    use base64::Engine as _;
    let rest = path.strip_prefix("/repos/acme/acme-web")?;
    let who = if auth == format!("Bearer {TOKEN}") {
        "app"
    } else if as_user(auth) {
        "user"
    } else {
        return Some(reply(401, json!({"message": "Bad credentials"})));
    };
    let get = method == Method::GET;
    let post = method == Method::POST;
    let answer = match rest {
        "" if get => reply(repo.0, repo.1.clone()),
        "/git/ref/heads/main" if get => reply(200, json!({"object": {"sha": "base"}})),
        p if get && p.starts_with("/contents/") && p.ends_with("?ref=base") => {
            let b64 = base64::engine::general_purpose::STANDARD.encode(&script.file);
            // GitHub wraps the content at 60 characters.
            let wrapped: Vec<String> = b64
                .as_bytes()
                .chunks(60)
                .map(|c| String::from_utf8_lossy(c).into_owned())
                .collect();
            reply(
                200,
                json!({"content": wrapped.join("\n"), "encoding": "base64"}),
            )
        }
        "/git/commits/base" if get => reply(200, json!({"tree": {"sha": "tree0"}})),
        "/git/trees" if post => reply(201, json!({"sha": "tree1"})),
        "/git/commits" if post => {
            record.lock().unwrap().commit = Some(body.clone());
            reply(201, json!({"sha": "commit1"}))
        }
        p if get && p.starts_with("/git/ref/heads/") => {
            let r = format!("refs/{}", &p["/git/ref/".len()..]);
            if record.lock().unwrap().branches.contains(&r) {
                reply(200, json!({"object": {"sha": "commit1"}}))
            } else {
                reply(404, json!({"message": "Not Found"}))
            }
        }
        "/git/commits/commit1" if get => {
            let made = record.lock().unwrap().commit.clone().unwrap_or_default();
            let commit = script.branch_commit.clone().unwrap_or_else(|| {
                let parents: Vec<Value> = made["parents"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|p| json!({"sha": p}))
                    .collect();
                json!({"message": made["message"], "parents": parents})
            });
            reply(200, commit)
        }
        // The default branch is at `base`, after `old`.
        p if get && p.starts_with("/compare/main...") => {
            let status = match &p["/compare/main...".len()..] {
                "base" => "identical",
                "old" => "behind",
                _ => "diverged",
            };
            reply(200, json!({"status": status}))
        }
        "/git/refs" if post => match (&script.tag_on, body["ref"].as_str()) {
            (Some(_), Some(r)) if r.starts_with("refs/tags/") => {
                reply(422, json!({"message": "Reference already exists"}))
            }
            (_, Some(r)) if r.starts_with("refs/heads/") => {
                let mut rec = record.lock().unwrap();
                if rec.branches.iter().any(|b| b == r) {
                    reply(422, json!({"message": "Reference already exists"}))
                } else {
                    rec.branches.push(r.to_owned());
                    reply(201, json!({"ref": r}))
                }
            }
            _ => reply(201, json!({"ref": body["ref"]})),
        },
        p if method == Method::PATCH && p.starts_with("/git/refs/heads/") => {
            let r = format!("refs/{}", &p["/git/refs/".len()..]);
            if record.lock().unwrap().branches.contains(&r) {
                reply(200, json!({"ref": r}))
            } else {
                reply(422, json!({"message": "Reference does not exist"}))
            }
        }
        p if get && p.starts_with("/pulls?") && !p.contains("state=closed") => {
            let head = p
                .split(['?', '&'])
                .find_map(|kv| kv.strip_prefix("head=acme:"))
                .unwrap_or("");
            let open = p.contains("state=open") && script.open_heads.iter().any(|h| h == head);
            reply(
                200,
                if open {
                    json!([{"number": 77}])
                } else {
                    json!([])
                },
            )
        }
        p if get && p.starts_with("/git/ref/tags/") => match &script.tag_on {
            Some(sha) => reply(200, json!({"object": {"sha": sha}})),
            None => reply(404, json!({"message": "Not Found"})),
        },
        "/pulls" if post => reply(
            201,
            json!({"number": 77, "html_url": "https://github.com/acme/acme-web/pull/77"}),
        ),
        p if get && p.starts_with("/tags?") => reply(200, Value::Array(script.tags.clone())),
        p if get && p.starts_with("/milestones?state=all") => {
            reply(200, Value::Array(script.milestones.clone()))
        }
        p if get && p.starts_with("/issues?state=closed&milestone=") => {
            reply(200, Value::Array(script.milestone_closed.clone()))
        }
        p if *method == Method::PATCH && p.starts_with("/pulls/") => {
            reply(200, json!({"state": body["state"]}))
        }
        p if *method == Method::PUT && p.starts_with("/pulls/") && p.ends_with("/merge") => {
            match script.merge_status {
                None | Some(200) => reply(200, json!({"merged": true, "sha": "merge1"})),
                Some(s) => reply(s, json!({"message": "refused"})),
            }
        }
        _ => return None,
    };
    record
        .lock()
        .unwrap()
        .release
        .push((format!("{method} {path}"), who.to_owned(), body.clone()));
    Some(answer)
}

/// A person's issues, with their own token: the one issue the tracker holds,
/// read, changed and commented on, its timeline, and the issues they filed.
/// None: not one of these routes. Some(None): hang up.
fn filing(
    t: &mut Tracker,
    method: &Method,
    path: &str,
    auth: &str,
    body: &Value,
) -> Option<Option<Response<Full<Bytes>>>> {
    let rest = path.strip_prefix("/repos/acme/acme-web")?;
    if let Some(r) = placing(t, method, rest, auth, body) {
        return Some(Some(r));
    }
    if *method == Method::GET
        && let Some(login) = rest
            .strip_prefix("/collaborators/")
            .and_then(|r| r.strip_suffix("/permission"))
    {
        if let Some(status) = t.permission_status {
            return Some(Some(reply(status, json!({"message": "unavailable"}))));
        }
        let write = t.writers.iter().any(|w| w.eq_ignore_ascii_case(login));
        let permission = if write { "write" } else { "read" };
        return Some(Some(reply(
            200,
            json!({"permission": permission, "user": {"login": login}}),
        )));
    }
    if let Some(id) = rest
        .strip_prefix("/issues/comments/")
        .and_then(|id| id.parse::<u64>().ok())
        && matches!(*method, Method::GET | Method::PATCH)
    {
        if !as_user(auth) {
            return Some(Some(reply(401, json!({"message": "Bad credentials"}))));
        }
        let Some(c) = t.comments.get_mut(&id) else {
            return Some(Some(reply(404, json!({"message": "Not Found"}))));
        };
        if *method == Method::PATCH
            && let Some(b) = body.get("body")
        {
            c["body"] = b.clone();
        }
        return Some(Some(reply(200, c.clone())));
    }
    let one = t.issue["number"]
        .as_u64()
        .map(|n| format!("/issues/{n}"))
        .unwrap_or_default();
    let ours = *method == Method::POST && rest == "/issues"
        || *method == Method::GET && rest.starts_with("/issues?creator=")
        || !one.is_empty()
            && (rest == one
                || rest.starts_with(&format!("{one}/timeline"))
                || *method == Method::POST && rest == format!("{one}/comments")
                || *method == Method::DELETE && rest.starts_with(&format!("{one}/labels/")));
    if !ours {
        return None;
    }
    if !as_user(auth) {
        return Some(Some(reply(401, json!({"message": "Bad credentials"}))));
    }
    let r = match *method {
        Method::GET if rest == one => reply(200, t.issue.clone()),
        // GitHub answers with the issue, its address among the rest.
        Method::PATCH
            if rest == one
                && body["state_reason"]
                    .as_str()
                    .is_some_and(|r| t.refused_reasons.iter().any(|x| x == r)) =>
        {
            reply(422, json!({"message": "Validation Failed"}))
        }
        Method::PATCH if rest == one => {
            if t.keep_patch {
                for k in ["title", "body", "state", "state_reason"] {
                    if let Some(v) = body.get(k) {
                        t.issue[k] = v.clone();
                    }
                }
            }
            reply(
                200,
                json!({"number": t.issue["number"], "html_url": format!(
                    "https://github.example/acme/acme-web/issues/{}",
                    t.issue["number"]
                )}),
            )
        }
        Method::PATCH => reply(404, json!({"message": "Not Found"})),
        // The issue has none of the labels taken off, which GitHub answers so.
        Method::DELETE => reply(404, json!({"message": "Label does not exist"})),
        Method::GET if rest.starts_with("/issues?") => reply(200, Value::Array(t.created.clone())),
        Method::GET => {
            let items = if rest.ends_with("page=1") {
                t.timeline.clone()
            } else {
                Vec::new()
            };
            reply(200, Value::Array(items))
        }
        Method::POST if rest == "/issues" => {
            let hang_up = t.drop_post;
            let fail = t.fail_after_create;
            if hang_up && !t.create_on_drop && !fail {
                t.drop_post = false;
                return Some(None);
            }
            t.next += 1;
            let n = t.next;
            let url = format!("https://github.example/acme/acme-web/issues/{n}");
            t.created.insert(
                0,
                json!({"number": n, "html_url": url, "title": body["title"],
                       "body": body["body"], "user": {"login": LOGIN},
                       "created_at": now_stamp()}),
            );
            if fail {
                t.fail_after_create = false;
                return Some(Some(reply(502, json!({"message": "Bad Gateway"}))));
            }
            if hang_up {
                t.drop_post = false;
                return Some(None);
            }
            reply(201, json!({"number": n, "html_url": url}))
        }
        // A comment, with the address GitHub gives it.
        _ => reply(
            201,
            json!({"id": 1, "html_url": format!(
                "https://github.example/acme/acme-web/issues/{}#issuecomment-1",
                t.issue["number"]
            )}),
        ),
    };
    Some(Some(r))
}

/// A person's reads and filings in a repository of [`Tracker::elsewhere`],
/// with their own token. None: not one of these.
fn elsewhere(
    t: &mut Tracker,
    method: &Method,
    path: &str,
    auth: &str,
    body: &Value,
) -> Option<Response<Full<Bytes>>> {
    let rest = path.strip_prefix("/repos/")?;
    let (repo, tail) = t
        .elsewhere
        .keys()
        .find_map(|r| rest.strip_prefix(r.as_str()).map(|tail| (r.clone(), tail)))?;
    if !matches!(
        (method, tail),
        (&Method::GET, "") | (&Method::POST, "/issues")
    ) {
        return None;
    }
    if !as_user(auth) {
        return Some(reply(401, json!({"message": "Bad credentials"})));
    }
    let (status, repo_body) = t.elsewhere[&repo].clone();
    if *method == Method::GET {
        return Some(reply(status, repo_body));
    }
    let status = t
        .elsewhere_filing
        .unwrap_or(if status == 200 { 201 } else { status });
    if status != 201 {
        return Some(reply(status, json!({"message": "Not Found"})));
    }
    t.filed_elsewhere
        .push((repo.clone(), auth.to_owned(), body.clone()));
    let n = t.filed_elsewhere.len() as u64;
    Some(reply(
        201,
        json!({"number": n, "html_url": format!("https://github.example/{repo}/issues/{n}")}),
    ))
}

/// The id GitHub gives issue `n`, which its sub-issue links name.
pub fn issue_id(n: u64) -> u64 {
    9000 + n
}

/// What a person sets on issues other than the tracker's one: an issue's
/// milestone, a sub-issue link, the `bug` label on an issue they filed, and
/// a read of an issue they filed, for its id. The record keeps each call.
/// None: not one of these.
fn placing(
    t: &Tracker,
    method: &Method,
    rest: &str,
    auth: &str,
    body: &Value,
) -> Option<Response<Full<Bytes>>> {
    let tail = rest.strip_prefix("/issues/")?;
    let (n, more) = tail.split_once('/').unwrap_or((tail, ""));
    let n = n.parse::<u64>().ok()?;
    if t.issue["number"].as_u64() == Some(n) {
        return None;
    }
    let filed = t.created.iter().find(|i| i["number"].as_u64() == Some(n));
    let milestone_only = body
        .as_object()
        .is_some_and(|o| o.len() == 1 && o.contains_key("milestone"));
    let known = match (method, more) {
        (&Method::PATCH, "") => milestone_only,
        (&Method::POST, "sub_issues") => true,
        (&Method::POST, "labels") => filed.is_some() && *body == json!({"labels": ["bug"]}),
        (&Method::GET, "") => filed.is_some(),
        _ => false,
    };
    if !known {
        return None;
    }
    if !as_user(auth) {
        return Some(reply(401, json!({"message": "Bad credentials"})));
    }
    Some(match (method, more) {
        (&Method::PATCH, _) => reply(
            200,
            json!({"number": n, "milestone": {"number": body["milestone"]}}),
        ),
        (&Method::POST, "labels") => reply(200, json!([{"name": "bug"}])),
        (&Method::POST, _) => reply(201, json!({"number": n})),
        _ => {
            let mut issue = filed.cloned().unwrap_or(Value::Null);
            issue["id"] = json!(issue_id(n));
            reply(200, issue)
        }
    })
}

/// Now, as GitHub writes a time: `2026-11-11T09:00:00Z`.
fn now_stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Howard Hinnant's days-to-civil, for days since 1970-01-01.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The page of the closed issues answer a request asks for. Two modes, and the
/// script says which: [`Script::closed_fresh_cursor`] is set for the replayed
/// one, and its absence for the pages the test scripted.
fn closed_page(script: &Script, body: &Value) -> Response<Full<Bytes>> {
    match &script.closed_fresh_cursor {
        Some(mark) => closed_page_replayed(script, mark),
        None => closed_page_by_cursor(script, body),
    }
}

/// The page whose cursor ends in the number the read asked with, so a script of
/// two pages answers `c1` with the first and `c2` with the second. A cursor the
/// script has no page for is the pages running out, answered the way GitHub
/// answers a query it cannot serve: a GraphQL error, which the read keeps as the
/// reason the read failed.
fn closed_page_by_cursor(script: &Script, body: &Value) -> Response<Full<Bytes>> {
    // The number is taken off the end of the cursor, so the digits are never
    // confused with letters before them.
    fn page_of(cursor: &str) -> usize {
        let b = cursor.as_bytes();
        let mut end = b.len();
        while end > 0 && b[end - 1].is_ascii_digit() {
            end -= 1;
        }
        cursor.get(end..).and_then(|n| n.parse().ok()).unwrap_or(0)
    }
    let asked = body["variables"]["after"].as_str();
    match script.closed.get(asked.map(page_of).unwrap_or(0)) {
        Some(p) => reply(200, p.clone()),
        None => reply(200, json!({"errors": [{"message": "no such page"}]})),
    }
}

/// One scripted page for every request, and a cursor of the fake's own for
/// every one after it: GitHub's cursors are opaque, so the fake makes them up
/// from a count of the pages it has answered, under the mark the test named.
/// Distinct every page, so a read can be walked past its ceiling on pages - a
/// proxy replaying one answer, a GitHub edge with a stale payload - without the
/// test naming 40 cursors GitHub would never have given, and no cursor it hands
/// out is one the read has already asked with.
fn closed_page_replayed(script: &Script, mark: &str) -> Response<Full<Bytes>> {
    let Some(page) = script.closed.first() else {
        return reply(200, json!({"errors": [{"message": "no such page"}]}));
    };
    let n = script.fresh_issued.fetch_add(1, Ordering::SeqCst);
    let mut page = page.clone();
    // Named path, set through `get_mut` and not the indexing operator: a
    // fixture with nothing like a `pageInfo` object under
    // `data.repository.issues` is the test's own fault, and says so with the
    // fixture in the message rather than panicking inside the handler, where
    // the read under test would report it as "GitHub could not be reached".
    let end_cursor = page
        .get_mut("data")
        .and_then(|d| d.get_mut("repository"))
        .and_then(|r| r.get_mut("issues"))
        .and_then(|i| i.get_mut("pageInfo"))
        .and_then(|p| p.get_mut("endCursor"))
        .expect("the closed page has data.repository.issues.pageInfo.endCursor");
    *end_cursor = Value::String(format!("{mark}{}", n + 1));
    reply(200, page)
}

/// GitHub's answer to a request on a spent budget: a GraphQL 200 whose
/// errors say `RATE_LIMITED`, or a REST 403, each with the rate limit
/// headers GitHub sends.
fn limited(limit: Limited, graphql: bool) -> Response<Full<Bytes>> {
    let message = "API rate limit already exceeded for this installation.";
    let (status, body) = if graphql {
        (
            200,
            json!({"errors": [{"type": "RATE_LIMITED", "message": message}]}),
        )
    } else {
        (403, json!({"message": message}))
    };
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-ratelimit-limit", "5000")
        .header("x-ratelimit-remaining", "0")
        .header("x-ratelimit-reset", limit.reset.to_string())
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}

/// `page` with no "blocked by" links on each issue that names none, as
/// GitHub answers a field the query asks for. A test names the links it
/// means, so a fixture written before the queue read them is not held as
/// unreadable.
/// The id the fake gives a closing pull request that has none.
fn pull_id(p: &Value) -> Option<String> {
    p["id"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| p["number"].as_u64().map(|n| format!("PR_{n}")))
}

/// Every closing pull request of `pages`' issues, by id, with its labels.
fn closing_pulls(pages: &[Value]) -> std::collections::BTreeMap<String, Value> {
    let mut out = std::collections::BTreeMap::new();
    for page in pages {
        let issues = page
            .pointer("/data/repository/issues/nodes")
            .and_then(Value::as_array);
        for i in issues.into_iter().flatten() {
            let pulls = i["closedByPullRequestsReferences"]["nodes"].as_array();
            for p in pulls.into_iter().flatten() {
                if let Some(id) = pull_id(p) {
                    let labels = if p["labels"].is_object() {
                        p["labels"].clone()
                    } else {
                        json!({"nodes": []})
                    };
                    out.insert(id.clone(), json!({"id": id, "labels": labels}));
                }
            }
        }
    }
    out
}

/// `page` with no labels on its closing pull requests, and an id on each.
fn without_pull_labels(mut page: Value) -> Value {
    if let Some(nodes) = page
        .pointer_mut("/data/repository/issues/nodes")
        .and_then(Value::as_array_mut)
    {
        for i in nodes {
            let pulls = i
                .pointer_mut("/closedByPullRequestsReferences/nodes")
                .and_then(Value::as_array_mut);
            for p in pulls.into_iter().flatten() {
                let id = pull_id(p);
                if let Some(o) = p.as_object_mut() {
                    o.remove("labels");
                    if let Some(id) = id {
                        o.insert("id".to_owned(), Value::String(id));
                    }
                }
            }
        }
    }
    page
}

fn with_links(mut page: Value) -> Value {
    fn fill(issue: &mut Value) {
        if let Some(i) = issue.as_object_mut() {
            i.entry("blockedBy")
                .or_insert_with(|| json!({"totalCount": 0, "nodes": []}));
        }
    }
    if let Some(nodes) = page
        .pointer_mut("/data/repository/issues/nodes")
        .and_then(Value::as_array_mut)
    {
        nodes.iter_mut().for_each(fill);
    }
    if let Some(issue) = page.pointer_mut("/data/repository/issue") {
        fill(issue);
    }
    page
}

/// A token that expires and its refresh token, as an App that expires its
/// user tokens grants them; `access` is the access token.
fn expiring(access: &str, refresh: &str) -> Response<Full<Bytes>> {
    reply(
        200,
        json!({
            "access_token": access,
            "expires_in": 28800,
            "refresh_token": refresh,
            "refresh_token_expires_in": 15_897_600,
            "token_type": "bearer",
            "scope": "",
        }),
    )
}

/// True when the bearer is the fake's user token, the one the sign-in hands out.
fn as_user(auth: &str) -> bool {
    auth == format!("Bearer {USER_TOKEN}")
}

fn reply(status: u16, body: Value) -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap())
        .header(header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body.to_string())))
        .unwrap()
}
