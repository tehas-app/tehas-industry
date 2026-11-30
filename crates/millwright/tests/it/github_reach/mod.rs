//! A fake GitHub for the tests that run `industry-millwright`: a server the
//! binary reaches through `MW_GITHUB_API`, and a `gh` on its PATH that gives
//! the ambient token and nothing else.

#![allow(dead_code)]

use std::path::Path;

use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_http::Answer;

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

/// A GraphQL answer, or with `None` the error GitHub gives when it cannot
/// answer.
pub fn graphql(answer: Option<&Value>) -> Answer {
    match answer {
        Some(a) => Answer::new(200, a.to_string()),
        None => Answer::new(200, json!({"errors": [{"message": "no"}]}).to_string()),
    }
}

/// A scratch directory with the `gh` in it.
pub fn dir(name: &str) -> TestDir {
    let d = TestDir::new(name);
    gh_on_path(&d);
    d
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

/// `answer` with an empty list of issues beside what it holds, so the same
/// answer serves the board's list (`Board::open_work`) and its question of
/// one issue: each reads its own fields and leaves the others.
pub fn no_list(mut answer: Value) -> Value {
    let page = json!({"hasNextPage": false, "endCursor": null});
    answer["data"]["repository"]["list"] = json!({"totalCount": 0, "pageInfo": page, "nodes": []});
    answer["data"]["repository"]["keys"] = json!({"nodes": []});
    answer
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
