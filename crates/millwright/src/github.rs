//! GitHub, as millwright reads and writes it: through `gh`, with the token in
//! the environment of each call, never on a command line (rule 5).

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::Value;

use crate::facts::{Comment, Event, EventKind, Issue};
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

/// `gh`, as the account `token` is of.
pub struct Gh {
    token: String,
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

impl Gh {
    pub fn new(token: String) -> Gh {
        Gh { token }
    }

    fn run(&self, args: &[&str], input: Option<&str>) -> Result<String, String> {
        let mut cmd = Command::new("gh");
        cmd.args(args)
            .env("GH_TOKEN", &self.token)
            .env_remove("GITHUB_TOKEN")
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| format!("gh: {e}"))?;
        if let Some(text) = input {
            let mut stdin = child.stdin.take().expect("piped");
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("gh: {e}"))?;
        }
        let out = child.wait_with_output().map_err(|e| format!("gh: {e}"))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            let first = err.lines().next().unwrap_or("").trim();
            return Err(format!(
                "gh {}: {first}",
                args.first().copied().unwrap_or("")
            ));
        }
        String::from_utf8(out.stdout).map_err(|_| "gh: not UTF-8".to_owned())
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
    bare(v["login"].as_str().unwrap_or_default())
}

fn bare(login: &str) -> String {
    login.strip_suffix("[bot]").unwrap_or(login).to_owned()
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
            "repos/{repo}/issues?state=open&labels=needs-human-attention&per_page=100"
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
                    editor: c["editor"]["login"].as_str().map(bare),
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
