//! A factory's pull requests awaiting review, which count against its `wip`
//! beside its running cycles (tehas-industry#820). The loop reads them from
//! GitHub as the industry's App, outside the decision, which stays pure
//! (AGENTS.md rule 4): [`count`] decides from GitHub's answer with no
//! network, clock or files, and [`Reader`] asks.
//!
//! A pull request awaits review when a person has to act on it: the labels
//! of the pull request and of the issue its branch names say so, as the
//! factory's own title marks do (`queue::pull`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use decision::Seconds;
use github_client::Client;
use queue::pull::{self, Mark};
use queue::ticket::label::{AWAITING_MERGE, REFRESHING, RUNNING};
use serde_json::{Value, json};
use settings::Settings;

/// How often a factory's pull requests are read again. A read costs GitHub
/// points, and the count moves only when a person or a cycle acts.
pub const EVERY: Seconds = 120;
/// A count older than this is no count: with a `wip` set, the factory then
/// starts nothing new until a read answers again.
pub const STALE_AFTER: Seconds = 3 * EVERY;
/// The most open pull requests one read takes. Past it nothing is counted:
/// a half-read answer would hide a pull request awaiting review.
pub const PAGE_MAX: u64 = 100;

/// One read of a factory's pull requests awaiting review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub at: Seconds,
    /// The count, or why there is none.
    pub count: Result<u32, String>,
}

/// The count to give the decision at `now`: None when it was never read,
/// the read failed, or it is older than [`STALE_AFTER`].
pub fn fresh(read: Option<&Read>, now: Seconds) -> Option<u32> {
    let r = read?;
    if now - r.at > STALE_AFTER || r.at > now {
        return None;
    }
    r.count.as_ref().ok().copied()
}

/// Why `read` gives the decision no count at `now`, for the log.
pub fn unread_why(read: Option<&Read>, now: Seconds) -> String {
    match read {
        None => "not read yet".to_owned(),
        Some(Read { count: Err(e), .. }) => e.clone(),
        Some(r) if now - r.at > STALE_AFTER || r.at > now => "the last read is stale".to_owned(),
        Some(_) => String::new(),
    }
}

/// The query [`count`] reads: the repository's open pull requests, one page,
/// with their labels and those of the issues they close.
pub fn query(repo: &str) -> Result<Value, String> {
    let (owner, name) = github_client::split_repo(repo)?;
    let text = format!(
        "query($owner: String!, $name: String!) {{
  repository(owner: $owner, name: $name) {{
    pullRequests(states: OPEN, first: {PAGE_MAX}) {{
      totalCount
      nodes {{
        number headRefName
        author {{ login }}
        labels(first: 30) {{ nodes {{ name }} }}
        closingIssuesReferences(first: 5) {{ nodes {{ number labels(first: 30) {{ nodes {{ name }} }} }} }}
      }}
    }}
  }}
}}"
    );
    Ok(json!({"query": text, "variables": {"owner": owner, "name": name}}))
}

fn nodes(v: &Value) -> &[Value] {
    v["nodes"].as_array().map_or(&[], Vec::as_slice)
}

fn names(v: &Value) -> impl Iterator<Item = &str> {
    nodes(&v["labels"])
        .iter()
        .filter_map(|l| l["name"].as_str())
}

/// Whether a person has to act on a pull request with `labels` (its own and
/// its issue's): a stopped cycle that needs someone, or work done whose
/// review and merge wait on a person. One a cycle or a refresh works on is
/// in progress already, and counts as a running cycle.
pub fn awaits_review(labels: &BTreeSet<&str>) -> bool {
    if pull::mark(labels, labels) == Mark::Halt {
        return true;
    }
    !labels.contains(RUNNING) && !labels.contains(REFRESHING) && labels.contains(AWAITING_MERGE)
}

/// How many of `login`'s pull requests from a cycle's branch await review,
/// from GitHub's `data` for [`query`]. A list longer than one page is an
/// error, not a count of what the page happened to hold.
pub fn count(data: &Value, login: &str) -> Result<u32, String> {
    let list = &data["repository"]["pullRequests"];
    if list.is_null() {
        return Err("GitHub did not answer for the repository".to_owned());
    }
    let total = list["totalCount"]
        .as_u64()
        .ok_or("GitHub gave no count of open pull requests")?;
    if total > PAGE_MAX {
        return Err(format!(
            "{total} open pull requests, more than one page of {PAGE_MAX}"
        ));
    }
    let mut n = 0u32;
    for p in nodes(list) {
        let Some(issue) = pull::issue_of(p["headRefName"].as_str().unwrap_or_default()) else {
            continue;
        };
        if !settings::same_login(p["author"]["login"].as_str().unwrap_or_default(), login) {
            continue;
        }
        let mut labels: BTreeSet<&str> = names(p).collect();
        // The issue's labels only where the branch names it, so they never
        // mix with another issue's.
        if let Some(i) = nodes(&p["closingIssuesReferences"])
            .iter()
            .find(|i| i["number"].as_u64() == Some(issue))
        {
            labels.extend(names(i));
        }
        if awaits_review(&labels) {
            n = n.saturating_add(1);
        }
    }
    Ok(n)
}

/// The factories whose pull requests are due a read at `now`: those that
/// set a `wip`, not read within [`EVERY`].
pub fn due<'a>(
    settings: &'a Settings,
    reads: &BTreeMap<String, Read>,
    now: Seconds,
) -> Vec<&'a str> {
    settings
        .factories
        .values()
        .filter(|f| f.wip.is_some())
        .filter(|f| {
            reads
                .get(&f.name)
                .is_none_or(|r| r.count.is_err() || now - r.at >= EVERY || r.at > now)
        })
        .map(|f| f.name.as_str())
        .collect()
}

/// The industry's App, asking GitHub for the factories' pull requests. The
/// factories act as the App, so their pull requests are the App's login's.
pub struct Reader {
    client: Client,
    login: Option<String>,
}

impl Reader {
    /// The App from industry's shared secrets in `secrets`, and `settings`.
    pub fn from_secrets(
        settings: &Settings,
        secrets: &Path,
        repo: &Path,
    ) -> Result<Reader, String> {
        let shared = crate::create::shared_tokens(secrets, repo)?;
        let id = settings::app_id(settings, &shared)?;
        let app = github_client::App::from(id, &settings::app_key(&shared)?)?;
        Ok(Reader::new(Client::new(crate::github::AGENT, app)))
    }

    pub fn new(client: Client) -> Reader {
        Reader {
            client,
            login: None,
        }
    }

    /// Read every factory that is due at `now` into `reads`.
    pub async fn read(
        &mut self,
        settings: &Settings,
        reads: &mut BTreeMap<String, Read>,
        now: Seconds,
    ) {
        let names = due(settings, reads, now);
        if names.is_empty() {
            return;
        }
        if self.login.is_none() {
            match self.client.login().await {
                Ok(l) => self.login = Some(l),
                Err(e) => {
                    let why = format!("who the App is: {e}");
                    for n in names {
                        reads.insert(
                            n.to_owned(),
                            Read {
                                at: now,
                                count: Err(why.clone()),
                            },
                        );
                    }
                    return;
                }
            }
        }
        let login = self.login.clone().unwrap_or_default();
        let client = &self.client;
        let answers = futures_util::future::join_all(names.iter().map(|n| {
            let repo = settings.factories[*n].repo.clone();
            let login = login.as_str();
            async move {
                let q = query(&repo)?;
                let data = client
                    .graphql(&repo, q, "read of pull requests awaiting review")
                    .await?;
                count(&data, login)
            }
        }))
        .await;
        for (n, count) in names.into_iter().zip(answers) {
            reads.insert(n.to_owned(), Read { at: now, count });
        }
    }
}

/// Mark every factory with a `wip` unread at `now`, because no [`Reader`]
/// could be made: `why` says what was missing.
pub fn unreadable(
    settings: &Settings,
    reads: &mut BTreeMap<String, Read>,
    now: Seconds,
    why: &str,
) {
    for f in settings.factories.values().filter(|f| f.wip.is_some()) {
        reads.insert(
            f.name.clone(),
            Read {
                at: now,
                count: Err(why.to_owned()),
            },
        );
    }
}
