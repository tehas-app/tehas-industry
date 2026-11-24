//! A fake GitHub for the tests that run `industry-millwright`: a server the
//! binary reaches through `MW_GITHUB_API`, and a `gh` on its PATH that gives
//! the ambient token and nothing else.

#![allow(dead_code)]

use std::path::Path;
use std::process::Command;

use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_http::{Answer, Fake, Seen};

pub const TOKEN: &str = "gho_not_a_real_token_for_tests";

/// A `gh` in `dir` that answers `auth token` with [`TOKEN`] and fails
/// anything else, so a call that still went through `gh` shows.
pub fn gh_on_path(dir: &Path) {
    testing::write_exe(
        &dir.join("gh"),
        &format!(
            "#!/bin/sh\n[ \"$*\" = 'auth token' ] && {{ echo {TOKEN}; exit 0; }}\n\
             echo \"gh $*: not faked\" >&2\nexit 1\n"
        ),
    );
}

/// `cmd` set to reach `fake` as `gh` in `dir` is logged in.
pub fn reach<'a>(cmd: &'a mut Command, dir: &Path, fake: &Fake) -> &'a mut Command {
    cmd.env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env("MW_GITHUB_API", &fake.url)
}

/// A GraphQL answer, or with `None` the error GitHub gives when it cannot
/// answer.
pub fn graphql(answer: Option<&Value>) -> Answer {
    match answer {
        Some(a) => Answer::new(200, a.to_string()),
        None => Answer::new(200, json!({"errors": [{"message": "no"}]}).to_string()),
    }
}

/// The GraphQL requests, each as its variables and its query.
pub fn queries(fake: &Fake) -> Vec<(Value, String)> {
    fake.seen()
        .iter()
        .filter(|a| a.path == "/graphql")
        .map(|a| {
            let v: Value = serde_json::from_str(&a.body).unwrap_or_default();
            (
                v["variables"].clone(),
                v["query"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// Every write: each request but a read and a GraphQL query, as
/// `METHOD path` and its body, one per line.
pub fn writes(fake: &Fake) -> String {
    fake.seen()
        .iter()
        .filter(|a| a.method != "GET" && a.path != "/graphql")
        .map(|a| format!("{} {}\n", a.line(), a.body))
        .collect()
}

/// A scratch directory with the `gh` in it.
pub fn dir(name: &str) -> TestDir {
    let d = TestDir::new(name);
    gh_on_path(&d);
    d
}

pub fn start(answer: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Fake {
    testing::fake_http::start_with(answer)
}

/// The numbers a query of `mem ask` reads, from its `n<number>:` fields, or
/// `None` when `query` is not that query.
pub fn subject_numbers(query: &str) -> Option<Vec<u64>> {
    // The adapter's question of one item names its number as a variable.
    if !query.contains("issueOrPullRequest") || query.contains("$number") {
        return None;
    }
    Some(
        query
            .split_whitespace()
            .filter_map(|w| w.strip_prefix('n')?.strip_suffix(':')?.parse().ok())
            .collect(),
    )
}

/// An issue or a pull request as that query reads it.
pub fn subject(kind: &str, state: &str, updated: &str, labels: &[&str]) -> Value {
    let labels: Vec<Value> = labels.iter().map(|l| json!({"name": l})).collect();
    json!({"__typename": kind, "state": state, "updatedAt": updated, "labels": {"nodes": labels}})
}

/// GitHub's answer to that query, with `of` saying what each number is:
/// `None` is no such issue, which GitHub answers with the field null and an
/// error naming it.
pub fn subjects(numbers: &[u64], of: impl Fn(u64) -> Option<Value>) -> Answer {
    let mut fields = serde_json::Map::new();
    let mut errors = Vec::new();
    for n in numbers {
        let node = of(*n).unwrap_or(Value::Null);
        if node.is_null() {
            errors.push(json!({
                "type": "NOT_FOUND",
                "path": ["repository", format!("n{n}")],
                "message": format!("Could not resolve to an issue or pull request with the number of {n}."),
            }));
        }
        fields.insert(format!("n{n}"), node);
    }
    let mut v = json!({"data": {"repository": fields}});
    if !errors.is_empty() {
        v["errors"] = Value::Array(errors);
    }
    Answer::new(200, v.to_string())
}

/// The adapter's question of one issue (`Board::work_item`) answered for
/// open issue `number` of acme/web, with `comments` its whole page: no
/// mark, no event, no part or blocker. What the held verb reads through
/// the adapter since I4 slice 14.
pub fn work_item(number: u64, comments: &[Value]) -> Value {
    let none = json!({"totalCount": 0, "nodes": []});
    let page = json!({"hasNextPage": false, "endCursor": null,
                      "hasPreviousPage": false, "startCursor": null});
    json!({"data": {"repository": {"issueOrPullRequest": {
        "__typename": "Issue", "number": number,
        "repository": {"nameWithOwner": "acme/acme-web"},
        "title": "t", "body": "b", "state": "OPEN", "stateReason": null,
        "url": format!("https://github.com/acme/acme-web/issues/{number}"),
        "createdAt": "2026-11-01T00:00:00Z", "updatedAt": "2026-11-05T10:00:00Z",
        "closedAt": null, "lastEditedAt": null, "authorAssociation": "MEMBER",
        "author": {"__typename": "User", "login": "alice", "databaseId": 1},
        "editor": null, "issueType": null, "milestone": null, "parent": null,
        "labels": none, "assignees": none, "closes": {"nodes": []},
        "blockedBy": none, "subIssues": none,
        "mentions": {"pageInfo": page, "nodes": []},
        "events": {"pageInfo": page, "nodes": []},
        "comments": {"totalCount": comments.len(), "pageInfo": page, "nodes": comments},
    }}}})
}

/// A comment of issue `on` by `login`, as the adapter's question reads one.
pub fn comment(id: u64, on: u64, login: &str, at: &str, body: &str) -> Value {
    json!({
        "databaseId": id,
        "url": format!("https://github.com/acme/acme-web/issues/{on}#issuecomment-{id}"),
        "body": body, "createdAt": at, "lastEditedAt": null,
        "author": {"__typename": "User", "login": login, "databaseId": 2},
        "editor": null, "issue": {"number": on},
    })
}

/// A `work_item` answer `text` as of the repository the question's
/// `variables` name, as GitHub answers for the repository asked.
pub fn of_repo(text: &str, variables: &Value) -> Value {
    let mut v: Value = serde_json::from_str(text).unwrap();
    let repo = format!(
        "{}/{}",
        variables["owner"].as_str().unwrap_or_default(),
        variables["name"].as_str().unwrap_or_default()
    );
    v["data"]["repository"]["issueOrPullRequest"]["repository"]["nameWithOwner"] = json!(repo);
    v
}
