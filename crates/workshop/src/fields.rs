//! GitHub's own fields on a managed factory's tickets, read and written as
//! the App (spec `docs/specs/2026-11-05-ticket-state.md`, "GitHub's own
//! fields"): the issue type and "blocked by" links. What each ticket should
//! carry is `queue::fields`, which is pure; this module reads GitHub into its
//! inputs and writes its changes.
//!
//! Only a real dependency becomes a link (spec, "Relationships"): what a
//! blocked marker names. An epic's order only ranks. A link the App wrote
//! that no marker names any more is retracted, when `[workshop]
//! retract_links` is on; a person's link, or one whose author the read did
//! not see, stands.
//!
//! No Priority field: the start order (`tehas order set`) is the one signal
//! of order the factory gets (#822, #1001). A Priority a person sets is theirs and is not read here.
//!
//! No assignee: GitHub takes no App's bot account as one, and the owner
//! chose to assign nobody (#430). Labels stay tehas's; nothing here writes
//! one.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use queue::fields::{self, Changes, Fields, Options, Place, Refused};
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
/// `queue::blocked` reads both, with the last 25 events that added a link
/// and who added each. 50 issues a page, as the queue's read.
const FIELDS_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 50, after: $after, states: OPEN, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes { __typename id number title updatedAt
        issueType { name }
        blockedBy(first: 50) { totalCount nodes { number state repository { nameWithOwner } } }
        timelineItems(last: 20, itemTypes: [ISSUE_TYPE_ADDED_EVENT, ISSUE_TYPE_CHANGED_EVENT, ISSUE_TYPE_REMOVED_EVENT]) {
          nodes { __typename
            ... on IssueTypeAddedEvent { actor { __typename login } }
            ... on IssueTypeChangedEvent { actor { __typename login } }
            ... on IssueTypeRemovedEvent { actor { __typename login } } } }
        linkEvents: timelineItems(last: 25, itemTypes: [BLOCKED_BY_ADDED_EVENT]) {
          nodes { __typename
            ... on BlockedByAddedEvent { actor { __typename login }
              blockingIssue { number repository { nameWithOwner } } } } }
      } } } }";
const FIELDS_PAGES_MAX: usize = 40;
/// The name the fields read is kept and counted under.
const FIELDS_NAME: &str = "issue fields query";
/// How long the organisation's issue types are kept: nothing industry writes
/// changes them, and a type a person adds is used within this.
const OPTIONS_MAX_AGE: Duration = Duration::from_secs(600);
/// How long the fields read is kept at most. Within it, it is taken only
/// while the queue's read, made after it, shows every open issue as it was
/// ([`still`]), and nothing was written to the repository since.
const FIELDS_MAX_AGE: Duration = Duration::from_secs(600);
/// How old the queue's read may be to vouch for the fields read: the floor
/// between syncs and a minute more. The pass runs just after a sync.
const SYNC_MAX_AGE: Duration = Duration::from_secs(180);

const TYPE_MUTATION: &str = "mutation($issue: ID!, $type: ID!) {
  updateIssueIssueType(input: {issueId: $issue, issueTypeId: $type}) { issue { number } } }";
const BLOCKED_BY_MUTATION: &str = "mutation($issue: ID!, $blocking: ID!) {
  addBlockedBy(input: {issueId: $issue, blockingIssueId: $blocking}) { issue { number } } }";
const UNBLOCKED_BY_MUTATION: &str = "mutation($issue: ID!, $blocking: ID!) {
  removeBlockedBy(input: {issueId: $issue, blockingIssueId: $blocking}) { issue { number } } }";
/// The part of the queue's read that says what each issue's markers name
/// ([`named`]).
pub const NAMED_PART: &str = "named";

/// What the App's links are kept by: who the App is, and whether its links
/// no marker names any more are retracted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules<'a> {
    /// The App's login, `<slug>[bot]` or `<slug>`.
    pub login: &'a str,
    /// `[workshop] retract_links` for the factory.
    pub retract: bool,
}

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
            ..Options::default()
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

/// Whether the newest event of `issue` (a node of the fields query) that
/// added a link to `blocker` of `repo` was made by `login`, the App. None
/// seen is not the App's: the link is a person's (AGENTS.md rule 2).
fn added_by_app(issue: &Value, repo: &str, blocker: u64, login: &str) -> bool {
    nodes(&issue["linkEvents"])
        .filter(|e| e["__typename"].as_str() == Some("BlockedByAddedEvent"))
        .filter(|e| {
            let b = &e["blockingIssue"];
            b["number"].as_u64() == Some(blocker)
                && b["repository"]["nameWithOwner"]
                    .as_str()
                    .is_some_and(|r| r.eq_ignore_ascii_case(repo))
        })
        .last()
        .is_some_and(|e| {
            // A person's login can be the App's slug: only a bot is the App.
            e["actor"]["__typename"].as_str() == Some("Bot")
                && e["actor"]["login"]
                    .as_str()
                    .is_some_and(|by| !login.is_empty() && queue::login::same_login(by, login))
        })
}

/// An issue's fields as GitHub has them, from a node of the fields query of
/// `repo`. `login` is the App's: a link it added is its own.
pub fn now(issue: &Value, repo: &str, login: &str) -> Fields {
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
        blocked_by: links(issue, repo, login),
    }
}

/// The links of `issue` to issues of `repo`, as `queue::blocked::link_numbers`
/// reads them, each with whether its blocker is open and whether the App
/// added it.
fn links(issue: &Value, repo: &str, login: &str) -> Vec<fields::Link> {
    let open: BTreeSet<u64> = nodes(&issue["blockedBy"])
        .filter(|b| b["state"].as_str() == Some("OPEN"))
        .filter_map(|b| b["number"].as_u64())
        .collect();
    queue::blocked::link_numbers(issue, repo)
        .into_iter()
        .map(|number| fields::Link {
            number,
            open: open.contains(&number),
            by_app: added_by_app(issue, repo, number, login),
        })
        .collect()
}

/// What the blocked markers of each of `issues` (nodes of the queue's read,
/// with their comments and body) name, by number: a list, or null when one
/// of its markers does not read (`queue::blocked::named`), or when the read
/// gave a full window of its comments, since an older one it did not see may
/// name a blocker. The sync keeps it beside its read for the fields pass.
pub fn named(issues: &[Value]) -> Value {
    let by: serde_json::Map<String, Value> = issues
        .iter()
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            let partial = nodes(&i["comments"]).count() >= github::COMMENTS_READ;
            let named = (!partial).then(|| queue::blocked::named(i)).flatten();
            Some((n.to_string(), json!(named)))
        })
        .collect();
    Value::Object(by)
}

/// What [`named`] says of `n`. None when it says nothing of it or its
/// markers do not read: then none of its links is retracted.
pub fn named_of(named: &Value, n: u64) -> Option<Vec<u64>> {
    named[n.to_string()]
        .as_array()?
        .iter()
        .map(Value::as_u64)
        .collect()
}

/// Where `n` stands for its fields: what the queue's `view` says of it, and
/// what its markers name (`named`, see [`named_of`]). It waits only on what
/// the queue reads as holding it: the issues its blocked marker names and
/// those it is linked to. The parts of an epic before it are not among
/// them: an epic's order only ranks.
pub fn place(n: u64, view: &View, named: Option<Vec<u64>>) -> Place {
    if view.epics.contains_key(&n) {
        return Place {
            is_epic: true,
            waits_on: Vec::new(),
            named,
        };
    }
    let waits_on = match view.state(n) {
        Some(State::Waits(on)) => on.clone(),
        _ => Vec::new(),
    };
    Place {
        is_epic: false,
        waits_on,
        named,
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
    /// The node ids of the issues whose link is retracted, in the order of
    /// `changes.remove_blocked_by`.
    pub unblocking: Vec<String>,
}

/// What to write to the open `issues` (nodes of the fields query of `repo`)
/// so each carries the fields the queue gives it. `named` is what the
/// queue's read says each issue's markers name ([`named`]); null says
/// nothing, and nothing is retracted. A write whose only change is a link
/// refused for a cycle is kept, so the caller can say it. Pure: the reads
/// are the caller's.
pub fn plan(
    issues: &[Value],
    repo: &str,
    view: &View,
    org: &Org,
    rules: Rules<'_>,
    named: &Value,
) -> Vec<Write> {
    let ids: BTreeMap<u64, &str> = issues
        .iter()
        .filter_map(|i| Some((i["number"].as_u64()?, i["id"].as_str()?)))
        .collect();
    let options = Options {
        retract: rules.retract,
        ..org.options.clone()
    };
    let only = |i: &Value| i["__typename"].as_str().is_none_or(|t| t == "Issue");
    // Each ticket the queue knows, with where it stands and what it has. An
    // issue the queue has no place for is not the factory's to type or link.
    let known: Vec<(u64, &str, &Value, Place, Fields)> = issues
        .iter()
        .filter(|i| only(i))
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            let id = i["id"].as_str()?;
            if view.state(n).is_none() && !view.epics.contains_key(&n) {
                return None;
            }
            Some((
                n,
                id,
                i,
                place(n, view, named_of(named, n)),
                now(i, repo, rules.login),
            ))
        })
        .collect();
    // The links as they will stand once the App's own are retracted, so an
    // add is checked against the graph it joins.
    let mut g = queue::graph::Graph::default();
    for i in issues.iter().filter(|i| only(i)) {
        if let Some(n) = i["number"].as_u64() {
            for b in queue::blocked::link_numbers(i, repo) {
                g.add(n, b);
            }
        }
    }
    for (n, _, _, place, now) in &known {
        for b in fields::retract(place, now, &options) {
            g.remove(*n, b);
        }
    }
    known
        .into_iter()
        .filter_map(|(n, id, i, place, now)| {
            let mut changes = fields::fields(
                n,
                i["title"].as_str().unwrap_or(""),
                &place,
                &now,
                &options,
                &mut g,
            );
            changes.add_blocked_by.retain(|b| ids.contains_key(b));
            changes.remove_blocked_by.retain(|b| ids.contains_key(b));
            let id_of = |bs: &[u64]| bs.iter().map(|b| ids[b].to_owned()).collect();
            let blocking = id_of(&changes.add_blocked_by);
            let unblocking = id_of(&changes.remove_blocked_by);
            (!changes.is_empty() || !changes.cycles.is_empty()).then(|| Write {
                issue: n,
                id: id.to_owned(),
                changes,
                blocking,
                unblocking,
            })
        })
        .collect()
}

/// What [`Refused`] holds of the link of `issue` to `blocker` (nodes of the
/// fields query of `repo`): their titles, when each last changed and the
/// links each has. A refused link is tried again once any of it changes.
pub fn seen(issue: &Value, blocker: &Value, repo: &str) -> String {
    let one = |i: &Value| {
        format!(
            "{} {} {:?} {:?}",
            i["number"],
            i["updatedAt"],
            i["title"].as_str().unwrap_or(""),
            queue::blocked::link_numbers(i, repo),
        )
    };
    format!("{}\n{}", one(issue), one(blocker))
}

/// `plan` without the links `refused` holds at `now`, and without a write
/// left with nothing to do, so a refused link costs no write of the budget
/// again. `issues` are the nodes the plan was made from. Pure.
pub fn held_back(
    plan: Vec<Write>,
    issues: &[Value],
    repo: &str,
    refused: &Refused,
    now: i64,
) -> Vec<Write> {
    let by_number = numbered(issues);
    plan.into_iter()
        .filter_map(|mut w| {
            let keep: Vec<bool> = w
                .changes
                .add_blocked_by
                .iter()
                .map(|b| {
                    let (Some(i), Some(bl)) = (by_number.get(&w.issue), by_number.get(b)) else {
                        return true;
                    };
                    !refused.holds(w.issue, *b, &seen(i, bl, repo), now)
                })
                .collect();
            let mut k = keep.iter();
            w.changes
                .add_blocked_by
                .retain(|_| *k.next().unwrap_or(&true));
            let mut k = keep.iter();
            w.blocking.retain(|_| *k.next().unwrap_or(&true));
            (!w.changes.is_empty()).then_some(w)
        })
        .collect()
}

fn numbered(issues: &[Value]) -> BTreeMap<u64, &Value> {
    issues
        .iter()
        .filter_map(|i| Some((i["number"].as_u64()?, i)))
        .collect()
}

/// What of each open issue says whether a fields read still holds: its
/// title, update time, type and "blocked by" links, by number, as both the
/// queue's read and the fields read ask for them. A person's change to a
/// type or a link moves the issue's update time, and the type and links are
/// compared too. Pure.
pub fn digest(issues: &[Value]) -> Value {
    let by: serde_json::Map<String, Value> = issues
        .iter()
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            Some((
                n.to_string(),
                json!({
                    "title": i["title"],
                    "updatedAt": i["updatedAt"],
                    "issueType": i["issueType"]["name"],
                    "blockedBy": i["blockedBy"],
                }),
            ))
        })
        .collect();
    Value::Object(by)
}

/// Whether the fields read `kept` (its nodes) still holds, given the
/// [`digest`] of the queue's read `synced` and whether the fields read began
/// no later than the queue's (`older`): the same open issues, each with the
/// same title, update time, type and links. An issue without an update time
/// vouches for nothing. Pure.
pub fn still(kept: &Value, synced: &Value, older: bool) -> bool {
    let Some(nodes) = kept.as_array() else {
        return false;
    };
    older
        && nodes.iter().all(|i| i["updatedAt"].is_string())
        && synced
            .as_object()
            .is_some_and(|s| s.values().all(|i| i["updatedAt"].is_string()))
        && digest(nodes) == *synced
}

/// What one pass of the fields did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The issues something was written to.
    pub written: Vec<u64>,
    /// A line for each link GitHub refused that was not held as refused
    /// already, and for each link not written because it would close a
    /// cycle that was not said already, to be logged once.
    pub refused: Vec<String>,
}

/// The line that says a link of `cycle[0]` to `cycle[1]` was not written:
/// the cycle it would close, so a person sees which edge to cut.
pub fn cycle_line(cycle: &[u64]) -> String {
    let path: Vec<String> = cycle.iter().map(|n| format!("#{n}")).collect();
    match cycle {
        [issue, blocker, ..] => format!(
            "#{issue} is not linked as blocked by #{blocker}: that would close the cycle {}; a person cuts one of its links",
            path.join(" waits on ")
        ),
        _ => format!("a link would close the cycle {}", path.join(" waits on ")),
    }
}

/// Reads the organisation's issue types and the open issues' fields of `repo`,
/// and writes what `plan` says as the App. `view` is what the queue's sync
/// just saw. A failed write stops the pass; what was written stays, and the
/// next pass sees it. A link GitHub refuses for good is kept in `refused`,
/// one factory's, and not tried again while neither issue changes; the pass
/// goes on past it. A link that would close a cycle is not written, and is
/// said once while the cycle stands. What each issue's markers name comes
/// from the queue's read that `view` was made from; without it, no link is
/// retracted. `now` is seconds since the epoch.
pub async fn keep(
    gh: &Gh,
    repo: &str,
    view: &View,
    rules: Rules<'_>,
    refused: &mut Refused,
    now: i64,
) -> Result<Report, String> {
    let (owner, name) = github::split_repo(repo)?;
    let data = gh
        .graphql_kept(
            repo,
            json!({"query": OPTIONS_QUERY, "variables": {"owner": owner, "name": name}}),
            "issue options query",
            OPTIONS_MAX_AGE,
        )
        .await?;
    let org = org(&data);
    let kept = gh.kept(repo, FIELDS_NAME, "", FIELDS_MAX_AGE);
    let synced = gh.kept(repo, github::ISSUES_NAME, "fields", SYNC_MAX_AGE);
    let read = match (kept, synced) {
        (Some(k), Some(s)) if still(&k.value, &s.value, k.at <= s.at) => {
            gh.served(repo, FIELDS_NAME);
            k.value
        }
        _ => {
            let generation = gh.generation(repo);
            let at = Instant::now();
            let token = gh.token_for(repo, None).await?;
            let nodes = gh
                .connection(
                    &token,
                    |after| {
                        json!({
                            "query": FIELDS_QUERY,
                            "variables": {"owner": owner, "name": name, "after": after},
                        })
                    },
                    FIELDS_NAME,
                    FIELDS_PAGES_MAX,
                    false,
                )
                .await?;
            let v = Value::Array(nodes);
            gh.keep(repo, FIELDS_NAME, "", generation, at, v.clone());
            std::sync::Arc::new(v)
        }
    };
    let issues: &[Value] = read.as_array().map_or(&[], Vec::as_slice);
    let mut report = Report::default();
    // A few at a time: the App's rate limit is shared by every factory, and
    // a project newly managed would type and link all its tickets at once.
    // The next pass reads the fields again and writes more.
    let named = gh
        .kept(repo, github::ISSUES_NAME, NAMED_PART, SYNC_MAX_AGE)
        .map(|k| k.value);
    let planned = plan(
        issues,
        repo,
        view,
        &org,
        rules,
        named.as_deref().unwrap_or(&Value::Null),
    );
    let cycles: Vec<Vec<u64>> = planned
        .iter()
        .flat_map(|w| w.changes.cycles.iter().cloned())
        .collect();
    report
        .refused
        .extend(refused.cycles(&cycles).iter().map(|c| cycle_line(c)));
    refused.forget(
        |issue, blocker| {
            planned
                .iter()
                .any(|w| w.issue == issue && w.changes.add_blocked_by.contains(&blocker))
        },
        now,
    );
    let writes = queue::budget::first(
        held_back(planned, issues, repo, refused, now),
        |w| cost(w, &org),
        queue::budget::WRITES_PER_PASS,
    );
    let by_number = numbered(issues);
    for w in writes {
        let seen_of = |b: u64| match (by_number.get(&w.issue), by_number.get(&b)) {
            (Some(i), Some(bl)) => seen(i, bl, repo),
            _ => String::new(),
        };
        if write(
            gh,
            repo,
            &org,
            &w,
            refused,
            now,
            &seen_of,
            &mut report.refused,
        )
        .await?
        {
            report.written.push(w.issue);
        }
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
    usize::from(typed) + w.blocking.len() + w.unblocking.len()
}

/// Writes `w`; true when anything of it was written. A link GitHub refuses
/// for good goes into `refused`, with a line in `said` when that is news.
#[allow(clippy::too_many_arguments)]
async fn write(
    gh: &Gh,
    repo: &str,
    org: &Org,
    w: &Write,
    refused: &mut Refused,
    now: i64,
    seen_of: &impl Fn(u64) -> String,
    said: &mut Vec<String>,
) -> Result<bool, String> {
    let n = w.issue;
    let mut wrote = false;
    if let Some(t) = &w.changes.issue_type
        && let Some(type_id) = org.types.get(t)
    {
        gh.graphql(
            repo,
            json!({"query": TYPE_MUTATION, "variables": {"issue": w.id, "type": type_id}}),
            &format!("type of #{n}"),
        )
        .await?;
        wrote = true;
    }
    for (blocking, b) in w.blocking.iter().zip(&w.changes.add_blocked_by) {
        let done = gh
            .mutation(
                repo,
                json!({"query": BLOCKED_BY_MUTATION,
                       "variables": {"issue": w.id, "blocking": blocking}}),
                &format!("blocked by link of #{n}"),
            )
            .await;
        match done {
            Ok(_) => wrote = true,
            Err(github_client::WriteFailure::Refused(why)) => {
                if refused.refused(n, *b, seen_of(*b), now) {
                    said.push(format!("{why}; not tried again until #{n} or #{b} changes"));
                }
            }
            Err(github_client::WriteFailure::Failed(why)) => return Err(why),
        }
    }
    for (blocking, b) in w.unblocking.iter().zip(&w.changes.remove_blocked_by) {
        let done = gh
            .mutation(
                repo,
                json!({"query": UNBLOCKED_BY_MUTATION,
                       "variables": {"issue": w.id, "blocking": blocking}}),
                &format!("retracting the blocked by link of #{n} to #{b}"),
            )
            .await;
        match done {
            Ok(_) => wrote = true,
            // Refused for good, such as a link already gone: said, and the
            // next read shows what is there.
            Err(github_client::WriteFailure::Refused(why)) => {
                said.push(format!("{why}; the link of #{n} to #{b} stays"));
            }
            Err(github_client::WriteFailure::Failed(why)) => return Err(why),
        }
    }
    Ok(wrote)
}
