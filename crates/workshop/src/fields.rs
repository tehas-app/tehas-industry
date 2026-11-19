//! GitHub's own fields on a managed factory's tickets, read and written as
//! the App (spec `docs/specs/2026-11-05-ticket-state.md`, "GitHub's own
//! fields"): the issue type and "blocked by" links. What each ticket should
//! carry is `queue::fields`, which is pure; this module reads GitHub into its
//! inputs and writes its changes.
//!
//! No Priority field: the start order (`tehas order set`) is the one signal
//! of order the factory gets (#822, #1001). A Priority a person sets is theirs and is not read here.
//!
//! No assignee: GitHub takes no App's bot account as one, and the owner
//! chose to assign nobody (#430). Labels stay tehas's; nothing here writes
//! one.

use std::collections::BTreeMap;

use queue::fields::{self, Changes, Fields, Options, Place};
use queue::{State, View};
use serde_json::{Value, json};

use crate::github::{self, Gh};

/// The organisation's issue types. A repository of a person's account has
/// none.
const OPTIONS_QUERY: &str = "query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    issueTypes(first: 25) { nodes { id name } } } }";

/// The open issues with their fields, and the last 20 type events with who
/// made them, which says whether a person set or cleared the type, and the
/// "blocked by" links in the shape the queue's read asks for them, so
/// `queue::blocked` reads both. 50 issues a page, as the queue's read.
const FIELDS_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 50, after: $after, states: OPEN, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes { __typename id number title
        issueType { name }
        blockedBy(first: 50) { totalCount nodes { number state repository { nameWithOwner } } }
        timelineItems(last: 20, itemTypes: [ISSUE_TYPE_ADDED_EVENT, ISSUE_TYPE_CHANGED_EVENT, ISSUE_TYPE_REMOVED_EVENT]) {
          nodes { __typename
            ... on IssueTypeAddedEvent { actor { __typename login } }
            ... on IssueTypeChangedEvent { actor { __typename login } }
            ... on IssueTypeRemovedEvent { actor { __typename login } } } }
      } } } }";
const FIELDS_PAGES_MAX: usize = 40;

const TYPE_MUTATION: &str = "mutation($issue: ID!, $type: ID!) {
  updateIssueIssueType(input: {issueId: $issue, issueTypeId: $type}) { issue { number } } }";
const BLOCKED_BY_MUTATION: &str = "mutation($issue: ID!, $blocking: ID!) {
  addBlockedBy(input: {issueId: $issue, blockingIssueId: $blocking}) { issue { number } } }";

/// What the organisation has, with the ids a write names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Org {
    pub options: Options,
    /// Issue type ids by name.
    pub types: BTreeMap<String, String>,
}

fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

/// The organisation's types from the options query's `data`.
pub fn org(data: &Value) -> Org {
    let types: BTreeMap<String, String> = nodes(&data["repository"]["issueTypes"])
        .filter_map(|t| Some((t["name"].as_str()?.to_owned(), t["id"].as_str()?.to_owned())))
        .collect();
    Org {
        options: Options {
            types: types.keys().cloned().collect(),
        },
        types,
    }
}

/// Whether the newest of `events` was made by a person: an actor that is not
/// a bot. A person who cleared a value made it theirs too: it stays clear. A value set with no event this read can see is counted as a
/// person's, so it is kept rather than overwritten (AGENTS.md rule 2).
fn by_person<'a>(events: impl Iterator<Item = &'a Value>, set: bool) -> bool {
    match events.last() {
        Some(e) => e["actor"]["__typename"].as_str() != Some("Bot"),
        None => set,
    }
}

/// An issue's fields as GitHub has them, from a node of the fields query of
/// `repo`.
pub fn now(issue: &Value, repo: &str) -> Fields {
    let events = || nodes(&issue["timelineItems"]);
    let issue_type = issue["issueType"]["name"].as_str().map(str::to_owned);
    let type_events = events().filter(|e| {
        matches!(
            e["__typename"].as_str(),
            Some("IssueTypeAddedEvent" | "IssueTypeChangedEvent" | "IssueTypeRemovedEvent")
        )
    });
    Fields {
        type_by_person: by_person(type_events, issue_type.is_some()),
        issue_type,
        blocked_by: queue::blocked::link_numbers(issue, repo),
    }
}

/// Where `n` stands for its fields: what the queue's `view` says of it. It
/// waits on the issues its blocked marker names and on the nearest earlier
/// open part of its epic.
pub fn place(n: u64, view: &View) -> Place {
    if view.epics.contains_key(&n) {
        return Place {
            is_epic: true,
            waits_on: Vec::new(),
        };
    }
    let mut waits_on = match view.state(n) {
        Some(State::Waits(on)) => on.clone(),
        _ => Vec::new(),
    };
    let before = view.epics.values().find_map(|e| {
        let at = e.parts.iter().position(|p| p.issue == n)?;
        at.checked_sub(1).map(|b| e.parts[b].issue)
    });
    if let Some(b) = before
        && !waits_on.contains(&b)
    {
        waits_on.insert(0, b);
    }
    Place {
        is_epic: false,
        waits_on,
    }
}

/// One issue's changes, with the ids the writes name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    pub issue: u64,
    pub id: String,
    pub changes: Changes,
    /// The node ids of the issues it is to be blocked by, in the order of
    /// `changes.add_blocked_by`; an issue this read did not see is left out.
    pub blocking: Vec<String>,
}

/// What to write to the open `issues` (nodes of the fields query of `repo`)
/// so each carries the fields the queue gives it. Pure: the reads are the
/// caller's.
pub fn plan(issues: &[Value], repo: &str, view: &View, org: &Org) -> Vec<Write> {
    let ids: BTreeMap<u64, &str> = issues
        .iter()
        .filter_map(|i| Some((i["number"].as_u64()?, i["id"].as_str()?)))
        .collect();
    issues
        .iter()
        .filter(|i| i["__typename"].as_str().is_none_or(|t| t == "Issue"))
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            let id = i["id"].as_str()?;
            // Only what the queue knows: an issue it has no place for is not
            // the factory's to type or link.
            if view.state(n).is_none() && !view.epics.contains_key(&n) {
                return None;
            }
            let place = place(n, view);
            let mut changes = fields::fields(
                i["title"].as_str().unwrap_or(""),
                &place,
                &now(i, repo),
                &org.options,
            );
            changes.add_blocked_by.retain(|b| ids.contains_key(b));
            let blocking = changes
                .add_blocked_by
                .iter()
                .map(|b| ids[b].to_owned())
                .collect();
            (!changes.is_empty()).then(|| Write {
                issue: n,
                id: id.to_owned(),
                changes,
                blocking,
            })
        })
        .collect()
}

/// What one pass of the fields did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The issues something was written to.
    pub written: Vec<u64>,
}

/// Reads the organisation's issue types and the open issues' fields of `repo`,
/// and writes what `plan` says as the App. `view` is what the queue's sync
/// just saw. A failed write stops the pass; what was written stays, and the
/// next pass sees it.
pub async fn keep(gh: &Gh, repo: &str, view: &View) -> Result<Report, String> {
    let (owner, name) = github::split_repo(repo)?;
    let data = gh
        .graphql(
            repo,
            json!({"query": OPTIONS_QUERY, "variables": {"owner": owner, "name": name}}),
            "issue options query",
        )
        .await?;
    let org = org(&data);
    let token = gh.token_for(repo, None).await?;
    let issues = gh
        .connection(
            &token,
            |after| {
                json!({
                    "query": FIELDS_QUERY,
                    "variables": {"owner": owner, "name": name, "after": after},
                })
            },
            "issue fields query",
            FIELDS_PAGES_MAX,
            false,
        )
        .await?;
    let mut report = Report::default();
    // A few at a time: the App's rate limit is shared by every factory, and
    // a project newly managed would type and link all its tickets at once.
    // The next pass reads the fields again and writes more.
    let writes = queue::budget::first(
        plan(&issues, repo, view, &org),
        |w| cost(w, &org),
        queue::budget::WRITES_PER_PASS,
    );
    for w in writes {
        write(gh, repo, &org, &w).await?;
        report.written.push(w.issue);
    }
    Ok(report)
}

/// The requests [`write`] makes for `w`.
pub fn cost(w: &Write, org: &Org) -> usize {
    let typed = w
        .changes
        .issue_type
        .as_ref()
        .is_some_and(|t| org.types.contains_key(t));
    usize::from(typed) + w.blocking.len()
}

async fn write(gh: &Gh, repo: &str, org: &Org, w: &Write) -> Result<(), String> {
    let n = w.issue;
    if let Some(t) = &w.changes.issue_type
        && let Some(type_id) = org.types.get(t)
    {
        gh.graphql(
            repo,
            json!({"query": TYPE_MUTATION, "variables": {"issue": w.id, "type": type_id}}),
            &format!("type of #{n}"),
        )
        .await?;
    }
    for blocking in &w.blocking {
        gh.graphql(
            repo,
            json!({"query": BLOCKED_BY_MUTATION,
                   "variables": {"issue": w.id, "blocking": blocking}}),
            &format!("blocked by link of #{n}"),
        )
        .await?;
    }
    Ok(())
}
