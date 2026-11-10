//! GitHub's own fields on a managed factory's tickets, read and written as
//! the App (spec `docs/specs/2026-11-05-ticket-state.md`, "GitHub's own
//! fields"): the issue type, the organisation's Priority field and "blocked
//! by" links. What each ticket should carry is `queue::fields`, which is
//! pure; this module reads GitHub into its inputs and writes its changes.
//!
//! No assignee: GitHub takes no App's bot account as one, and the owner
//! chose to assign nobody (#430). Labels stay tehas's; nothing here writes
//! one.

use std::collections::BTreeMap;

use queue::fields::{self, Changes, Fields, Options, Place};
use queue::{State, View};
use serde_json::{Value, json};

use crate::github::{self, Gh};

/// The organisation's issue field the queue's priority is written to.
pub const PRIORITY: &str = "Priority";
const URGENT: &str = "tehas:urgent";

/// The organisation's issue types and issue fields. A repository of a
/// person's account has neither, which reads as no types and no Priority.
const OPTIONS_QUERY: &str = "query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    issueTypes(first: 25) { nodes { id name } }
    owner { ... on Organization {
      issueFields(first: 50) { nodes { __typename
        ... on IssueFieldSingleSelect { id name options { id name } } } } } } } }";

/// The open issues with their fields, and the last 20 type and field events
/// with who made them, which says whether a person set or cleared a value.
/// 50 issues a page, as the queue's read.
const FIELDS_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 50, after: $after, states: OPEN, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes { __typename id number title
        labels(first: 50) { nodes { name } }
        issueType { name }
        issueFieldValues(first: 20) { nodes { __typename
          ... on IssueFieldSingleSelectValue { name field { ... on IssueFieldSingleSelect { name } } } } }
        blockedBy(first: 50) { nodes { number } }
        timelineItems(last: 20, itemTypes: [ISSUE_TYPE_ADDED_EVENT, ISSUE_TYPE_CHANGED_EVENT, ISSUE_TYPE_REMOVED_EVENT,
            ISSUE_FIELD_ADDED_EVENT, ISSUE_FIELD_CHANGED_EVENT, ISSUE_FIELD_REMOVED_EVENT]) {
          nodes { __typename
            ... on IssueTypeAddedEvent { actor { __typename login } }
            ... on IssueTypeChangedEvent { actor { __typename login } }
            ... on IssueTypeRemovedEvent { actor { __typename login } }
            ... on IssueFieldAddedEvent { actor { __typename login } issueField { ... on IssueFieldSingleSelect { name } } }
            ... on IssueFieldChangedEvent { actor { __typename login } issueField { ... on IssueFieldSingleSelect { name } } }
            ... on IssueFieldRemovedEvent { actor { __typename login } issueField { ... on IssueFieldSingleSelect { name } } } } }
      } } } }";
const FIELDS_PAGES_MAX: usize = 40;

const TYPE_MUTATION: &str = "mutation($issue: ID!, $type: ID!) {
  updateIssueIssueType(input: {issueId: $issue, issueTypeId: $type}) { issue { number } } }";
const PRIORITY_MUTATION: &str = "mutation($issue: ID!, $field: ID!, $option: ID!) {
  setIssueFieldValue(input: {issueId: $issue, issueFields: [{fieldId: $field, singleSelectOptionId: $option}]}) { issue { number } } }";
const BLOCKED_BY_MUTATION: &str = "mutation($issue: ID!, $blocking: ID!) {
  addBlockedBy(input: {issueId: $issue, blockingIssueId: $blocking}) { issue { number } } }";

/// What the organisation has, with the ids a write names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Org {
    pub options: Options,
    /// Issue type ids by name.
    pub types: BTreeMap<String, String>,
    /// The Priority field's id and its option ids by name.
    pub priority: Option<(String, BTreeMap<String, String>)>,
}

fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

/// The organisation's types and Priority field from the options query's
/// `data`. A Priority field that is not one choice of named options is no
/// Priority field: it is left alone (AGENTS.md rule 2).
pub fn org(data: &Value) -> Org {
    let repo = &data["repository"];
    let types: BTreeMap<String, String> = nodes(&repo["issueTypes"])
        .filter_map(|t| Some((t["name"].as_str()?.to_owned(), t["id"].as_str()?.to_owned())))
        .collect();
    let priority = nodes(&repo["owner"]["issueFields"])
        .find(|f| f["name"].as_str() == Some(PRIORITY))
        .filter(|f| f["__typename"].as_str() == Some("IssueFieldSingleSelect"))
        .and_then(|f| {
            let id = f["id"].as_str()?.to_owned();
            let options: BTreeMap<String, String> = f["options"]
                .as_array()?
                .iter()
                .filter_map(|o| {
                    Some((o["name"].as_str()?.to_owned(), o["id"].as_str()?.to_owned()))
                })
                .collect();
            Some((id, options))
        });
    Org {
        options: Options {
            types: types.keys().cloned().collect(),
            priorities: priority.as_ref().map(|(_, o)| o.keys().cloned().collect()),
        },
        types,
        priority,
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

/// An issue's fields as GitHub has them, from a node of the fields query.
pub fn now(issue: &Value) -> Fields {
    let events = || nodes(&issue["timelineItems"]);
    let issue_type = issue["issueType"]["name"].as_str().map(str::to_owned);
    let type_events = events().filter(|e| {
        matches!(
            e["__typename"].as_str(),
            Some("IssueTypeAddedEvent" | "IssueTypeChangedEvent" | "IssueTypeRemovedEvent")
        )
    });
    let priority = nodes(&issue["issueFieldValues"])
        .find(|v| v["field"]["name"].as_str() == Some(PRIORITY))
        .and_then(|v| v["name"].as_str())
        .map(str::to_owned);
    let priority_events = events().filter(|e| {
        matches!(
            e["__typename"].as_str(),
            Some("IssueFieldAddedEvent" | "IssueFieldChangedEvent" | "IssueFieldRemovedEvent")
        ) && e["issueField"]["name"].as_str() == Some(PRIORITY)
    });
    Fields {
        type_by_person: by_person(type_events, issue_type.is_some()),
        issue_type,
        priority_by_person: by_person(priority_events, priority.is_some()),
        priority,
        blocked_by: nodes(&issue["blockedBy"])
            .filter_map(|b| b["number"].as_u64())
            .collect(),
    }
}

/// Where `n` stands for its fields: what the queue's `view` and the issues
/// `next` (those carrying `tehas:next` after the sync) say of it. An issue
/// is in the order once it is assigned to be worked: every state but one
/// that still needs approval. It waits on the issues its blocked marker
/// names and on the nearest earlier open part of its epic.
pub fn place(n: u64, labels: &[&str], view: &View, next: &[u64]) -> Place {
    let urgent = labels.contains(&URGENT);
    if view.epics.contains_key(&n) {
        return Place {
            is_epic: true,
            urgent,
            next: false,
            in_order: true,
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
        urgent,
        next: next.contains(&n),
        in_order: view.state(n).is_some_and(|s| *s != State::NeedsApproval),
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

/// What to write to the open `issues` (nodes of the fields query) so each
/// carries the fields the queue gives it. Pure: the reads are the caller's.
pub fn plan(issues: &[Value], view: &View, next: &[u64], org: &Org) -> Vec<Write> {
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
            // the factory's to type or rank.
            if view.state(n).is_none() && !view.epics.contains_key(&n) {
                return None;
            }
            let labels: Vec<&str> = nodes(&i["labels"])
                .filter_map(|l| l["name"].as_str())
                .collect();
            let place = place(n, &labels, view, next);
            let mut changes = fields::fields(
                i["title"].as_str().unwrap_or(""),
                &place,
                &now(i),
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
    /// The organisation has no Priority field of named options, so no
    /// priority was written.
    pub no_priority: bool,
}

/// Reads the organisation's options and the open issues' fields of `repo`,
/// and writes what `plan` says as the App. `view` and `next` are what the
/// queue's sync just saw and marked. A failed write stops the pass; what was
/// written stays, and the next pass sees it.
pub async fn keep(gh: &Gh, repo: &str, view: &View, next: &[u64]) -> Result<Report, String> {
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
    let mut report = Report {
        written: Vec::new(),
        no_priority: org.priority.is_none(),
    };
    for w in plan(&issues, view, next, &org) {
        write(gh, repo, &org, &w).await?;
        report.written.push(w.issue);
    }
    Ok(report)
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
    if let Some(p) = &w.changes.priority
        && let Some((field, options)) = &org.priority
        && let Some(option) = options.get(p)
    {
        gh.graphql(
            repo,
            json!({"query": PRIORITY_MUTATION,
                   "variables": {"issue": w.id, "field": field, "option": option}}),
            &format!("priority of #{n}"),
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
