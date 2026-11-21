//! A factory's pull requests awaiting review, which count against its `wip`
//! beside its running cycles (tehas-industry#820). The loop reads them from
//! GitHub as the industry's App, outside the decision, which stays pure
//! (AGENTS.md rule 4): [`count`] decides from GitHub's answer with no
//! network, clock or files, and [`Reader`] asks.
//!
//! A pull request awaits review when a person has to act on it: the labels
//! of the pull request and of the issue its branch names say so, as the
//! factory's own title marks do (`queue::pull`).
//!
//! A count is read every [`EVERY`], but the factory's running cycles are
//! read every turn. A cycle that ends between two reads leaves `running`
//! at once, while its pull request shows in the count only at the next
//! read. So each [`Read`] keeps the issues seen running since it was made,
//! and [`waiting`] counts each of them that no longer runs as awaiting
//! review until the next read: the wip never shows room a finished cycle's
//! pull request still holds (AGENTS.md rule 2).
//!
//! The same read gives the refresh scheduler its pull requests
//! (`control::refresh`, tehas-industry#821): industry schedules every managed
//! factory's refreshes, so each is read whether or not it sets a `wip`.
//! For the overlap hold (tehas-industry#824) it reads each pull request's
//! changed files and its issues' bodies, and, for a factory whose
//! refreshes industry schedules, the bodies of the issues that run or the
//! start order lets start ([`bodies_query`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use control::refresh::{Closing, Mergeable, Pull};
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
/// The longest one turn waits on GitHub for the reads, well under the
/// loop's period: the limits go out after it, and a GitHub that does not
/// answer must not let them expire.
pub const WITHIN: Duration = Duration::from_secs(10);
/// The most open pull requests one read takes. Past it nothing is counted:
/// a half-read answer would hide a pull request awaiting review.
pub const PULLS_MAX: u64 = 100;
/// The open pull requests one page of the read asks for. Each one asks for
/// the labels of the five issues it closes, which GitHub prices by the
/// page's size whatever the page holds: a page of 25 costs a quarter of one
/// of 100, and a factory seldom has more open.
pub const PAGE_MAX: u64 = 25;

/// One read of a factory's pull requests awaiting review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub at: Seconds,
    /// The count, or why there is none.
    pub count: Result<u32, String>,
    /// The factory's issues seen running since the read: those of the last
    /// status before it, and each turn's after. One that no longer runs may
    /// have a pull request the count has not seen yet ([`waiting`]).
    pub ran: BTreeSet<u64>,
    /// The open pull requests the read saw, for the refresh scheduler. None
    /// when the count is none.
    pub pulls: Vec<Pull>,
    /// The paths the body of each issue that ran or that the start order
    /// let start names, when the read was made: the refresh scheduler's
    /// overlap hold reads them. An issue not here was not read.
    pub bodies: BTreeMap<u64, Vec<String>>,
}

impl Read {
    /// A read at `at` with nothing seen running yet.
    pub fn new(at: Seconds, count: Result<u32, String>) -> Read {
        Read {
            at,
            count,
            ran: BTreeSet::new(),
            pulls: Vec::new(),
            bodies: BTreeMap::new(),
        }
    }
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

/// The pull requests awaiting review to give the decision at `now`, with
/// `running` the factory's issues running now: the [`fresh`] count, plus
/// each issue seen running since the read that runs no more, whose pull
/// request may await review unseen. One counted twice, because the read saw
/// its pull request already, is counted so only until the next read: that
/// errs toward no room. None when there is no fresh count.
pub fn waiting(read: Option<&Read>, now: Seconds, running: &BTreeSet<u64>) -> Option<u32> {
    let n = fresh(read, now)?;
    let ended = read.map_or(0, |r| r.ran.difference(running).count());
    Some(n.saturating_add(u32::try_from(ended).unwrap_or(u32::MAX)))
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

/// The most changed files of one pull request a read takes. Past it the
/// pull request may change anything ([`Pull::all_files`]).
pub const FILES_MAX: u64 = 100;

/// The query [`count`] reads: the repository's open pull requests, the first
/// page, with their labels and those of the issues they close, their
/// changed files and those issues' bodies.
pub fn query(repo: &str) -> Result<Value, String> {
    query_after(repo, None)
}

/// The page of [`query`] after the cursor `after`, the first page with none.
/// Oldest first, so a pull request opened while the pages are read comes
/// last.
pub fn query_after(repo: &str, after: Option<&str>) -> Result<Value, String> {
    let (owner, name) = github_client::split_repo(repo)?;
    let text = format!(
        "query($owner: String!, $name: String!, $after: String) {{
  repository(owner: $owner, name: $name) {{
    pullRequests(states: OPEN, first: {PAGE_MAX}, after: $after, orderBy: {{field: CREATED_AT, direction: ASC}}) {{
      totalCount
      pageInfo {{ hasNextPage endCursor }}
      nodes {{
        number headRefName headRefOid mergeable isCrossRepository isDraft
        author {{ login }}
        labels(first: 30) {{ nodes {{ name }} }}
        files(first: {FILES_MAX}) {{ totalCount nodes {{ path }} }}
        closingIssuesReferences(first: 5) {{ nodes {{ number body labels(first: 30) {{ nodes {{ name }} }} }} }}
      }}
    }}
  }}
}}"
    );
    Ok(json!({"query": text, "variables": {"owner": owner, "name": name, "after": after}}))
}

/// The cursor of the page after `page`, GitHub's `data` for [`query_after`],
/// when there is one to read: GitHub says there is, the pages read so far
/// (`read`, this one with them) are fewer than its `totalCount`, and that is
/// within [`PULLS_MAX`]. Past it, [`count`] says why there is no count.
pub fn next_page(page: &Value, read: usize) -> Option<String> {
    let list = &page["repository"]["pullRequests"];
    let total = list["totalCount"].as_u64()?;
    let more = list["pageInfo"]["hasNextPage"].as_bool() == Some(true);
    let read = u64::try_from(read).ok()?;
    if !more || read >= total || total > PULLS_MAX {
        return None;
    }
    list["pageInfo"]["endCursor"].as_str().map(str::to_owned)
}

/// The pages of one read as one answer: the first page's `totalCount` with
/// every page's pull requests, so [`count`] and [`pulls`] read it as they
/// read one page. Each later page's count is kept beside it, so a list that
/// changed between pages reads as no count.
pub fn joined(pages: Vec<Value>) -> Value {
    let mut pages = pages.into_iter();
    let Some(mut first) = pages.next() else {
        return json!({"repository": null});
    };
    let total = first["repository"]["pullRequests"]["totalCount"].clone();
    for p in pages {
        let list = &p["repository"]["pullRequests"];
        if list["totalCount"] != total {
            first["repository"]["pullRequests"]["changed"] = json!(true);
        }
        let more = list["nodes"].as_array().cloned().unwrap_or_default();
        if let Some(nodes) = first["repository"]["pullRequests"]["nodes"].as_array_mut() {
            nodes.extend(more);
        }
    }
    first
}

/// The query of the bodies of `issues`, one field each, or None when there
/// are none to read. Separate from [`query`], so an issue that cannot be
/// read never costs a factory its count.
pub fn bodies_query(repo: &str, issues: &BTreeSet<u64>) -> Result<Option<Value>, String> {
    let (owner, name) = github_client::split_repo(repo)?;
    if issues.is_empty() {
        return Ok(None);
    }
    let fields: String = issues
        .iter()
        .map(|n| format!("    i{n}: issue(number: {n}) {{ number body }}\n"))
        .collect();
    let text = format!(
        "query($owner: String!, $name: String!) {{
  repository(owner: $owner, name: $name) {{
{fields}  }}
}}"
    );
    Ok(Some(
        json!({"query": text, "variables": {"owner": owner, "name": name}}),
    ))
}

/// The paths each issue's body names, from GitHub's `data` for
/// [`bodies_query`]. An issue GitHub gave no body for is left out.
pub fn bodies(data: &Value) -> BTreeMap<u64, Vec<String>> {
    data["repository"]
        .as_object()
        .into_iter()
        .flat_map(|m| m.values())
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            let body = i["body"].as_str()?;
            Some((n, queue::paths::paths(body)))
        })
        .collect()
}

fn nodes(v: &Value) -> &[Value] {
    v["nodes"].as_array().map_or(&[], Vec::as_slice)
}

fn names(v: &Value) -> impl Iterator<Item = &str> {
    nodes(&v["labels"])
        .iter()
        .filter_map(|l| l["name"].as_str())
}

/// Whether a failed read's `why` says GitHub refused the App's kept
/// installation or token (a 401, or no installation or token given). The
/// [`Reader`] then forgets them for that owner, to look up and mint again
/// at the next read; any other failure keeps them.
pub fn refused(why: &str) -> bool {
    why.contains("answered 401") || why.contains("did not give the App's installation")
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
/// from GitHub's `data` for [`query`], its pages [`joined`]. A list longer
/// than [`PULLS_MAX`], or pages that do not add up to GitHub's count, is an
/// error, not a count of what the pages happened to hold.
pub fn count(data: &Value, login: &str) -> Result<u32, String> {
    let list = &data["repository"]["pullRequests"];
    if list.is_null() {
        return Err("GitHub did not answer for the repository".to_owned());
    }
    let total = list["totalCount"]
        .as_u64()
        .ok_or("GitHub gave no count of open pull requests")?;
    if total > PULLS_MAX {
        return Err(format!(
            "{total} open pull requests, more than the {PULLS_MAX} one read takes"
        ));
    }
    // Pages that do not add up to the count were read while the list
    // changed: one may be missing, and a missing one may await review.
    let numbers: BTreeSet<u64> = nodes(list)
        .iter()
        .filter_map(|p| p["number"].as_u64())
        .collect();
    if list["changed"] == json!(true)
        || u64::try_from(numbers.len()).ok() != Some(total)
        || nodes(list).len() != numbers.len()
    {
        return Err(format!(
            "the open pull requests changed while they were read ({} read of {total})",
            numbers.len()
        ));
    }
    let mut n = 0u32;
    for p in nodes(list) {
        let Some(issue) = pull::issue_of(p["headRefName"].as_str().unwrap_or_default()) else {
            continue;
        };
        if !queue::login::same_login(p["author"]["login"].as_str().unwrap_or_default(), login) {
            continue;
        }
        let mut labels: BTreeSet<&str> = names(p).collect();
        // The issue's labels only where the branch names it, so they never
        // mix with another issue's.
        match nodes(&p["closingIssuesReferences"])
            .iter()
            .find(|i| i["number"].as_u64() == Some(issue))
        {
            Some(i) => labels.extend(names(i)),
            // Not linked, or past the references read: the marks tehas
            // puts on the issue (halted, awaiting) are unseen. Unless its
            // own labels show a cycle or a refresh on it, it counts as
            // awaiting review, never as nothing.
            None => {
                if !labels.contains(RUNNING) && !labels.contains(REFRESHING) {
                    n = n.saturating_add(1);
                }
                continue;
            }
        }
        if awaits_review(&labels) {
            n = n.saturating_add(1);
        }
    }
    Ok(n)
}

/// The open pull requests in GitHub's `data` for [`query`], each as the
/// refresh scheduler reads it, with `login`'s marked the bot's. Read only
/// where [`count`] read the same answer, so a list past one page is never
/// half read here.
pub fn pulls(data: &Value, login: &str) -> Vec<Pull> {
    let set = |v: &Value| names(v).map(str::to_owned).collect::<BTreeSet<String>>();
    nodes(&data["repository"]["pullRequests"])
        .iter()
        .filter_map(|p| {
            Some(Pull {
                number: p["number"].as_u64()?,
                head_sha: p["headRefOid"].as_str().unwrap_or_default().to_owned(),
                by_bot: queue::login::same_login(
                    p["author"]["login"].as_str().unwrap_or_default(),
                    login,
                ),
                // Unsaid is read as a fork: industry asks only for a branch
                // it knows is in the repository.
                cross_repo: p["isCrossRepository"].as_bool().unwrap_or(true),
                draft: p["isDraft"].as_bool().unwrap_or_default(),
                mergeable: Mergeable::from_github(p["mergeable"].as_str().unwrap_or_default()),
                labels: set(p),
                closes: nodes(&p["closingIssuesReferences"])
                    .iter()
                    .filter_map(|i| {
                        Some(Closing {
                            number: i["number"].as_u64()?,
                            labels: set(i),
                            paths: queue::paths::paths(i["body"].as_str().unwrap_or_default()),
                        })
                    })
                    .collect(),
                files: nodes(&p["files"])
                    .iter()
                    .filter_map(|f| f["path"].as_str().map(str::to_owned))
                    .collect(),
                // Unsaid is read as more than was read.
                all_files: p["files"]["totalCount"].as_u64().is_some_and(|t| {
                    t <= FILES_MAX && u64::try_from(nodes(&p["files"]).len()).is_ok_and(|n| n == t)
                }),
            })
        })
        .collect()
}

/// The factories whose pull requests are due a read at `now`: those that
/// set a `wip` or are in `refresh`, the factories whose refreshes industry
/// schedules, not read within [`EVERY`]. A failed read waits the same
/// [`EVERY`] before the next, so a lasting failure costs GitHub no more.
pub fn due<'a>(
    settings: &'a Settings,
    reads: &BTreeMap<String, Read>,
    refresh: &BTreeSet<String>,
    now: Seconds,
) -> Vec<&'a str> {
    settings
        .factories
        .values()
        .filter(|f| f.wip.is_some() || refresh.contains(&f.name))
        .filter(|f| {
            reads
                .get(&f.name)
                .is_none_or(|r| now - r.at >= EVERY || r.at > now)
        })
        .map(|f| f.name.as_str())
        .collect()
}

/// The industry's App, asking GitHub for the factories' pull requests. A
/// factory acts as the App, so its pull requests are the App's login's,
/// unless it has an app of its own ([`Settings::bot_of`]).
pub struct Reader {
    client: Client,
    login: Option<String>,
    within: Duration,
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
            within: WITHIN,
        }
    }

    /// The same, waiting at most `within` on GitHub each turn, as a test's.
    pub fn with_within(mut self, within: Duration) -> Reader {
        self.within = within;
        self
    }

    /// Read every factory that is due at `now` into `reads`, waiting at most
    /// [`WITHIN`] on GitHub. `running` holds each factory's issues seen
    /// running on the last turn, which a new read starts from
    /// ([`Read::ran`]); `refresh` the factories whose refreshes industry
    /// schedules ([`due`]), and `busy` the issues of each whose bodies the
    /// overlap hold reads ([`Read::bodies`]). The client, with what it keeps,
    /// outlives a failed read; only a refused installation or token is
    /// forgotten.
    pub async fn read(
        &mut self,
        settings: &Settings,
        reads: &mut BTreeMap<String, Read>,
        running: &BTreeMap<String, BTreeSet<u64>>,
        refresh: &BTreeSet<String>,
        busy: &BTreeMap<String, BTreeSet<u64>>,
        now: Seconds,
    ) {
        let names = due(settings, reads, refresh, now);
        if names.is_empty() {
            return;
        }
        let within = self.within;
        let none = BTreeSet::new();
        let wanted: Vec<&BTreeSet<u64>> = names
            .iter()
            .map(|n| {
                if refresh.contains(*n) {
                    busy.get(*n).unwrap_or(&none)
                } else {
                    &none
                }
            })
            .collect();
        let answers = match tokio::time::timeout(within, self.ask(settings, &names, &wanted)).await
        {
            Ok(a) => a,
            Err(_) => {
                let why = format!("GitHub did not answer within {within:?}");
                names.iter().map(|_| Err(why.clone())).collect()
            }
        };
        for (n, answer) in names.into_iter().zip(answers) {
            if let Err(e) = &answer
                && refused(e)
            {
                self.client.forget(&settings.factories[n].repo);
            }
            let (count, pulls, bodies) = match answer {
                Ok((count, pulls, bodies)) => (Ok(count), pulls, bodies),
                Err(e) => (Err(e), Vec::new(), BTreeMap::new()),
            };
            let mut read = Read::new(now, count);
            read.pulls = pulls;
            read.bodies = bodies;
            read.ran = running.get(n).cloned().unwrap_or_default();
            reads.insert(n.to_owned(), read);
        }
    }

    /// The count and the open pull requests of each of `names`, in order,
    /// and the paths of the bodies of its `wanted` issues, or why there are
    /// none. Bodies that could not be read are none: the overlap hold then
    /// holds what they might meet.
    async fn ask(
        &mut self,
        settings: &Settings,
        names: &[&str],
        wanted: &[&BTreeSet<u64>],
    ) -> Vec<Result<Answered, String>> {
        if self.login.is_none() {
            match self.client.login().await {
                Ok(l) => self.login = Some(l),
                Err(e) => {
                    let why = format!("who the App is: {e}");
                    return names.iter().map(|_| Err(why.clone())).collect();
                }
            }
        }
        let login = self.login.clone().unwrap_or_default();
        let client = &self.client;
        futures_util::future::join_all(names.iter().zip(wanted).map(|(n, wanted)| {
            let repo = settings.factories[*n].repo.clone();
            let login = settings.bot_of(n, &login);
            async move {
                let mut pages = Vec::new();
                let mut after: Option<String> = None;
                loop {
                    let q = query_after(&repo, after.as_deref())?;
                    let page = client
                        .graphql(&repo, q, "read of pull requests awaiting review")
                        .await?;
                    let read = pages.len() + 1;
                    let next = nodes(&page["repository"]["pullRequests"]).len();
                    let so_far = pages
                        .iter()
                        .map(|p: &Value| nodes(&p["repository"]["pullRequests"]).len())
                        .sum::<usize>()
                        + next;
                    after = next_page(&page, so_far);
                    pages.push(page);
                    // The bound is this side's own: an answer that repeats
                    // its cursor never keeps the read going.
                    if after.is_none()
                        || read * usize::try_from(PAGE_MAX).unwrap_or(1)
                            >= usize::try_from(PULLS_MAX).unwrap_or(0)
                    {
                        break;
                    }
                }
                let data = joined(pages);
                let counted = count(&data, &login)?;
                let read = match bodies_query(&repo, wanted)? {
                    Some(q) => client
                        .graphql(&repo, q, "read of issue bodies")
                        .await
                        .map(|d| bodies(&d))
                        .unwrap_or_default(),
                    None => BTreeMap::new(),
                };
                Ok((counted, pulls(&data, &login), read))
            }
        }))
        .await
    }
}

/// What one factory's read answered: the count, the pull requests and the
/// bodies' paths.
type Answered = (u32, Vec<Pull>, BTreeMap<u64, Vec<String>>);

/// Mark every factory with a `wip` or in `refresh` unread at `now`, because
/// no [`Reader`] could be made: `why` says what was missing. A factory
/// already unread for the same reason keeps the time of that mark, so a
/// [`Reader`] made later finds it due at once.
pub fn unreadable(
    settings: &Settings,
    reads: &mut BTreeMap<String, Read>,
    refresh: &BTreeSet<String>,
    now: Seconds,
    why: &str,
) {
    for f in settings
        .factories
        .values()
        .filter(|f| f.wip.is_some() || refresh.contains(&f.name))
    {
        let same = reads
            .get(&f.name)
            .is_some_and(|r| r.count.as_ref().err().map(String::as_str) == Some(why));
        if !same {
            reads.insert(f.name.clone(), Read::new(now, Err(why.to_owned())));
        }
    }
}
