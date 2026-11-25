//! A factory's pull requests awaiting review, which count against its `wip`
//! beside its running cycles (tehas-industry#820). The loop reads them
//! through tehas's ports as the factory's own account, outside the
//! decision, which stays pure (AGENTS.md rule 4): [`count`] decides from
//! the read with no network, clock or files, and [`Reader`] asks.
//!
//! A pull request awaits review when a person has to act on it: the marks
//! of the pull request and of the issue its branch names say so, as
//! `queue::pull` reads them for the factory's own state labels.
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
//! changed files and the bodies of the issues it closes, and, for a factory
//! whose refreshes industry schedules, the bodies of the issues that run or
//! the start order lets start.
//!
//! What the port cannot answer whole is never read as less: a list past
//! [`PULLS_MAX`], an answer that changed while it was read or one that could
//! not be read is no count, never a count of what was seen; a pull request
//! past [`FILES_MAX`] files is read as one that may change anything; a merge
//! state the site has not worked out is neither a conflict nor mergeable.
//! A credential the site no longer takes (`SignedOut`, a 401) is forgotten
//! once through the program's `TokenStore`, as 1.x forgot the App's token
//! on a 401 (a missing installation is the adapter's to forget). A refusal
//! (`Forbidden`, a 403: a missing permission, a SAML or IP block, one
//! repository out of reach) says nothing of the token, which is kept, or
//! every pass would mint anew. Either stops that factory's read there: no
//! other credential is tried.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::control::refresh::{Closing, Open};
use decision::Seconds;
use futures_util::future::BoxFuture;
use queue::pull;
use settings::Settings;
use tehas_ports::{
    Actor, At, BlueprintNo, Bound, Caller, ChangeAsk, ChangeFilter, ChangeItem, Covers, Depth, Got,
    Mark, Outcome, Passing, Scope, Site, State, TokenStore, Unread,
};

/// How often a factory's pull requests are read again. A read costs GitHub
/// points, and the count moves only when a person or a cycle acts.
pub const EVERY: Seconds = 120;
/// A count older than this is no count: with a `wip` set, the factory then
/// starts nothing new until a read answers again.
pub const STALE_AFTER: Seconds = 3 * EVERY;
/// The longest one turn's reads take, well under the loop's period: the
/// limits go out after it, and a code host that does not answer must not
/// let them expire. It is the deadline of every handle the turn makes
/// (`Site::until`): past it a call answers a timeout with no request.
pub const WITHIN: Duration = Duration::from_secs(10);
/// The shortest deadline a turn gives its handles: the deadline is in
/// whole seconds (`Site::until`), so a shorter `within` is rounded up to
/// it, never down to a deadline already past.
const WITHIN_MIN: Duration = Duration::from_secs(1);
/// The most open pull requests one read takes. Past it nothing is counted:
/// a half-read answer would hide a pull request awaiting review.
pub const PULLS_MAX: u32 = 100;
/// The most changed files of one pull request a read takes. Past it the
/// pull request may change anything ([`Open::all_files`]).
pub const FILES_MAX: u32 = 100;

/// Who the loop reads as: the factory's own account, narrowed to reads.
const AS: Actor = Actor::Ours(Scope::Read);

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
    pub pulls: Vec<Open>,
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

/// Whether a person has to act on a pull request with `marks` (its own and
/// its issue's): a stopped cycle that needs someone, or work done whose
/// review and merge wait on a person. One a cycle or a refresh works on is
/// in progress already, and counts as a running cycle (`queue::pull::mark`'s
/// rule, on marks).
pub fn awaits_review(marks: &[&Mark]) -> bool {
    let has = |st: State| marks.contains(&&Mark::State(st));
    !in_progress(marks) && (has(State::NeedsPerson) || has(State::AwaitingMerge))
}

/// A cycle or a refresh works on it.
fn in_progress(marks: &[&Mark]) -> bool {
    marks.contains(&&Mark::State(State::Running))
        || marks.contains(&&Mark::State(State::Refreshing))
}

/// How many of the factory's own pull requests from a cycle's branch await
/// review, among `pulls`, the whole list one read gave ([`open_of`]). A
/// list that holds one pull request twice is an error, not a count.
pub fn count(pulls: &[Open]) -> Result<u32, String> {
    let numbers: BTreeSet<u64> = pulls.iter().map(|p| p.number).collect();
    if numbers.len() != pulls.len() {
        return Err(format!(
            "the open pull requests changed while they were read ({} read of {})",
            numbers.len(),
            pulls.len()
        ));
    }
    let mut n = 0u32;
    for p in pulls {
        let Some(issue) = pull::issue_of(&p.branch) else {
            continue;
        };
        if !p.by_bot {
            continue;
        }
        let mut marks: Vec<&Mark> = p.marks.iter().collect();
        // The issue's marks only where the branch names it, so they never
        // mix with another issue's, and only where they were read.
        match p
            .closes
            .iter()
            .find(|c| c.number == issue)
            .filter(|_| p.closes_read)
        {
            Some(c) => marks.extend(c.marks.iter()),
            // Not linked, or its marks unread: the marks tehas puts on the
            // issue (halted, awaiting) are unseen. Unless its own marks
            // show a cycle or a refresh on it, it counts as awaiting
            // review, never as nothing.
            None => {
                if !in_progress(&marks) {
                    n = n.saturating_add(1);
                }
                continue;
            }
        }
        if awaits_review(&marks) {
            n = n.saturating_add(1);
        }
    }
    Ok(n)
}

/// One open change of the read as the refresh scheduler and [`count`] read
/// it, with `login`'s marked the bot's. `cut` says its files were past
/// [`FILES_MAX`]: it may change anything. The rules read the marks; a
/// record keeps each by its label name as `site` spells it (GitHub's: the
/// words table's), so what 1.x stored reads as the same marks.
pub fn open_of(item: &ChangeItem, login: &str, site: &dyn Site, cut: bool) -> Open {
    let names = |marks: &[Mark]| -> BTreeSet<String> {
        marks
            .iter()
            .map(|m| site.mark_name(m))
            .filter(|n| !n.is_empty())
            .collect()
    };
    let c = &item.change;
    let files: Vec<String> = item
        .files
        .as_ref()
        .map(|w| {
            w.items()
                .iter()
                .map(|f| f.path.as_str().to_owned())
                .collect()
        })
        .unwrap_or_default();
    Open {
        number: c.no.get(),
        branch: c.head.as_str().to_owned(),
        head_sha: c.head_commit.as_str().to_owned(),
        by_bot: c
            .author
            .as_ref()
            .is_some_and(|a| queue::login::same_login(a.login.as_str(), login)),
        cross_repo: c.from_fork,
        draft: c.draft,
        merge_state: c.merge_state,
        marks: c.marks.clone(),
        labels: names(&c.marks),
        closes: item
            .closing
            .iter()
            .map(|(blueprint, ticket)| Closing {
                number: blueprint.no.get(),
                open: blueprint.open,
                marks: ticket.as_ref().map(|t| t.marks.clone()).unwrap_or_default(),
                labels: ticket.as_ref().map(|t| names(&t.marks)).unwrap_or_default(),
                paths: queue::paths::paths(&blueprint.body),
            })
            .collect(),
        closes_read: item.closing.iter().all(|(_, ticket)| ticket.is_some()),
        // Files not asked for, or past the bound, may be more than were read.
        all_files: !cut && item.files.is_some(),
        files,
    }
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

/// How the program runs a pass of synchronous handles off the runtime's
/// threads, as its adapter wants it run (github-client's `off_runtime`).
/// True when the pass ran to its end.
pub type Bridge = Arc<dyn Fn(Box<dyn FnOnce() + Send>) -> BoxFuture<'static, bool> + Send + Sync>;

/// The site of a factory's repository (`owner/name`) and what the factory's
/// tokens are kept under in the program's store, or why there is none.
pub type SiteOf = dyn Fn(&str) -> Result<(Arc<dyn Site>, Covers), String> + Send + Sync;

/// What the program gives the [`Reader`]: its sites, its token store, the
/// caller its reads are metered under, its bridge, and its ledger's lock
/// wait.
pub struct Wiring {
    pub site_of: Box<SiteOf>,
    pub tokens: Arc<dyn TokenStore>,
    pub caller: Caller,
    pub bridge: Bridge,
    /// How much longer than the handles' deadline a turn waits on a pass
    /// before it reads it as timed out: the program's ledger lock wait
    /// (github-client's `ports::LEDGER_WAIT`), the one wait a handle may
    /// spend past its deadline, keeping GitHub's health after an answer.
    /// A pass that overruns it never holds the limits back.
    pub overrun: Duration,
}

/// A factory's site, made once and kept for the program's life.
#[derive(Clone)]
struct Made {
    site: Arc<dyn Site>,
    covers: Covers,
}

/// The factory's own account, asking the code host for the factories' pull
/// requests. A factory acts as the App, so its pull requests are the App's
/// login's, unless it has an app of its own ([`Settings::bot_of`]).
pub struct Reader {
    wiring: Wiring,
    made: BTreeMap<String, Result<Made, String>>,
    login: Option<String>,
    within: Duration,
}

impl Reader {
    pub fn new(wiring: Wiring) -> Reader {
        Reader {
            wiring,
            made: BTreeMap::new(),
            login: None,
            within: WITHIN,
        }
    }

    /// The same, its handles' deadline `within` from the turn's start, as a
    /// test's.
    pub fn with_within(mut self, within: Duration) -> Reader {
        self.within = within;
        self
    }

    /// The handles' deadline from the turn's start: `within` in whole
    /// seconds, rounded up, and never under [`WITHIN_MIN`].
    fn deadline(&self) -> Duration {
        let whole = self.within.as_secs() + u64::from(self.within.subsec_nanos() > 0);
        Duration::from_secs(whole).max(WITHIN_MIN)
    }

    /// The site of `repo`, made the first time it is asked.
    fn made(&mut self, repo: &str) -> Result<Made, String> {
        let site_of = &self.wiring.site_of;
        self.made
            .entry(repo.to_owned())
            .or_insert_with(|| site_of(repo).map(|(site, covers)| Made { site, covers }))
            .clone()
    }

    /// Read every factory that is due at `now` into `reads`, its handles
    /// stopping [`WITHIN`] after `now`. `running` holds each factory's
    /// issues seen running on the last turn, which a new read starts from
    /// ([`Read::ran`]); `refresh` the factories whose refreshes industry
    /// schedules ([`due`]), and `busy` the issues of each whose bodies the
    /// overlap hold reads ([`Read::bodies`]). The sites, with what they
    /// keep, outlive a failed read; only a refused credential is forgotten.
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
        let secs = i64::try_from(self.deadline().as_secs()).unwrap_or(i64::MAX);
        let until = At::new(now.saturating_add(secs));
        let none = BTreeSet::new();
        let mut asks = Vec::with_capacity(names.len());
        for n in &names {
            let wanted = match refresh.contains(*n) {
                true => busy.get(*n).unwrap_or(&none).clone(),
                false => BTreeSet::new(),
            };
            let made = self.made(&settings.factories[*n].repo);
            asks.push((*n, made, wanted));
        }
        let answers = self.ask(settings, asks, until).await;
        for (n, answer) in names.into_iter().zip(answers) {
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

    /// Forgets the factory's kept tokens when `outcome` says the site no
    /// longer takes its credential, so the next read mints anew. A
    /// `Forbidden` keeps them: a refusal says nothing of the token.
    fn forget_if_signed_out(&self, outcome: &Outcome, covers: &Covers) {
        if *outcome == Outcome::SignedOut {
            // A token not dropped is refused again at the next read, and
            // forgotten then.
            let _dropped = self.wiring.tokens.forget(covers, None);
        }
    }

    /// Runs `pass` through the program's bridge, waiting at most the turn's
    /// deadline and the ledger's lock wait. A pass that did not end is a
    /// timeout that may have sent.
    async fn run<T: Send + 'static>(
        &self,
        pass: impl FnOnce() -> Got<T> + Send + 'static,
    ) -> Got<T> {
        let out: Arc<Mutex<Option<Got<T>>>> = Arc::new(Mutex::new(None));
        let put = Arc::clone(&out);
        let ran = (self.wiring.bridge)(Box::new(move || {
            let got = pass();
            *put.lock().unwrap_or_else(|e| e.into_inner()) = Some(got);
        }));
        let maybe = Outcome::Unavailable {
            why: Passing::Timeout,
            sent: tehas_ports::Sent::Maybe,
        };
        match tokio::time::timeout(self.deadline() + self.wiring.overrun, ran).await {
            Ok(true) => out
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .unwrap_or(Err(maybe)),
            Ok(false) | Err(_) => Err(maybe),
        }
    }

    /// Who the factory's own account is, read once through the first of
    /// `asks` whose site could be made, and kept.
    async fn login(&mut self, asks: &[Ask<'_>], until: At) -> Result<String, String> {
        if let Some(l) = &self.login {
            return Ok(l.clone());
        }
        let Some(made) = asks.iter().find_map(|(_, m, _)| m.as_ref().ok()).cloned() else {
            return Err(asks
                .iter()
                .find_map(|(_, m, _)| m.as_ref().err())
                .cloned()
                .unwrap_or_default());
        };
        let site = made.site.until(until);
        let caller = self.wiring.caller;
        match self.run(move || site.identity(&AS, caller)?.me()).await {
            Ok(me) => {
                let login = me.login.as_str().to_owned();
                self.login = Some(login.clone());
                Ok(login)
            }
            Err(o) => {
                self.forget_if_signed_out(&o, &made.covers);
                Err(format!("who the App is: {}", said(&o, self.deadline())))
            }
        }
    }

    /// The count and the open pull requests of each of `asks`, in order,
    /// and the paths of the bodies of its wanted issues, or why there are
    /// none. Bodies that could not be read are none: the overlap hold then
    /// holds what they might meet.
    async fn ask(
        &mut self,
        settings: &Settings,
        asks: Vec<Ask<'_>>,
        until: At,
    ) -> Vec<Result<Answered, String>> {
        let login = match self.login(&asks, until).await {
            Ok(l) => l,
            Err(why) => return asks.iter().map(|_| Err(why.clone())).collect(),
        };
        let caller = self.wiring.caller;
        let this = &*self;
        futures_util::future::join_all(asks.into_iter().map(|(n, made, wanted)| {
            let login = settings.bot_of(n, &login);
            async move {
                let made = made?;
                let site = made.site.until(until);
                let passed = this
                    .run(move || Ok(factory_pass(site.as_ref(), caller, &wanted)))
                    .await;
                let passed = match passed {
                    Ok(p) => p,
                    Err(o) => return Err(said(&o, this.deadline())),
                };
                // Once per read, whatever it was signed out on.
                let signed_out = passed
                    .changes
                    .as_ref()
                    .err()
                    .into_iter()
                    .chain(passed.bodies.iter().filter_map(|(_, b)| b.as_ref().err()))
                    .find(|o| **o == Outcome::SignedOut);
                if let Some(o) = signed_out {
                    this.forget_if_signed_out(o, &made.covers);
                }
                let (items, cut) = passed.changes.map_err(|o| said(&o, this.deadline()))?;
                let pulls: Vec<Open> = items
                    .iter()
                    .map(|i| {
                        open_of(
                            i,
                            &login,
                            made.site.as_ref(),
                            cut.contains(&i.change.no.get()),
                        )
                    })
                    .collect();
                let counted = count(&pulls)?;
                let bodies = passed
                    .bodies
                    .into_iter()
                    .filter_map(|(n, b)| Some((n, queue::paths::paths(&b.ok()?))))
                    .collect();
                Ok((counted, pulls, bodies))
            }
        }))
        .await
    }
}

/// One due factory: its name, its site or why there is none, and the
/// issues whose bodies the overlap hold reads.
type Ask<'a> = (&'a str, Result<Made, String>, BTreeSet<u64>);

/// What one factory's read answered: the count, the pull requests and the
/// bodies' paths.
type Answered = (u32, Vec<Open>, BTreeMap<u64, Vec<String>>);

/// What one factory's pass read: its open changes with the numbers of
/// those whose files were past [`FILES_MAX`], and each wanted issue's body.
struct Passed {
    changes: Got<(Vec<ChangeItem>, BTreeSet<u64>)>,
    bodies: Vec<(u64, Got<String>)>,
}

/// One factory's pass, on handles of `site` bound to the turn's deadline:
/// the open changes with their files and what each closes
/// (`Board::open_changes`), then the bodies of `wanted` (`Blueprints::
/// several`), apart, so an issue that cannot be read never costs the
/// factory its count. A refused credential stops the pass.
fn factory_pass(site: &dyn Site, caller: Caller, wanted: &BTreeSet<u64>) -> Passed {
    let changes = open_changes(site, caller);
    let stop = matches!(&changes, Err(Outcome::SignedOut | Outcome::Forbidden));
    let bodies = match (stop, wanted.is_empty()) {
        (false, false) => bodies_of(site, caller, wanted),
        _ => Vec::new(),
    };
    Passed { changes, bodies }
}

/// Every open change, whole up to [`PULLS_MAX`], each with its files whole
/// up to [`FILES_MAX`] and the issues it closes. The port fails the whole
/// read for one change past its files' bound, so then the list is read
/// again without files and each change's files apart: one past the bound
/// is read as cut, alone. Past [`PULLS_MAX`] the read is `Unread(Cut)`.
/// The read apart fails closed: a change whose files the site refuses to
/// list (`Refused`, `Unsupported` among them), no longer finds, or answers
/// in a way that cannot be read (any `Unread`: past the bound, a path no
/// path can be, a path twice) is read as cut too, so it may change
/// anything, and the factory's read stands. A failure of the site itself
/// (unreachable, late, spent, signed out, forbidden) fails the read, as it
/// would the board's own read, and the next turn reads again.
fn open_changes(site: &dyn Site, caller: Caller) -> Got<(Vec<ChangeItem>, BTreeSet<u64>)> {
    let bound = |n: u32| Bound::new(n).ok_or(Outcome::Unread(Unread::Malformed));
    let (pulls, files) = (bound(PULLS_MAX)?, bound(FILES_MAX)?);
    let mut ask = ChangeAsk {
        filter: ChangeFilter::default(),
        files: Some(files),
        closing: true,
        siblings: None,
        activity: None,
    };
    let mut board = site.board(&AS, caller)?;
    match board.open_changes(&ask, pulls) {
        Ok(whole) => return Ok((whole.into_items(), BTreeSet::new())),
        Err(Outcome::Unread(Unread::Cut)) => {}
        Err(o) => return Err(o),
    }
    ask.files = None;
    let mut items = board.open_changes(&ask, pulls)?.into_items();
    let mut code_host = site.code_host(&AS, caller)?;
    let mut cut = BTreeSet::new();
    for item in &mut items {
        match code_host.changed_files(item.change.no, files) {
            Ok(whole) => item.files = Some(whole),
            Err(Outcome::Unread(_) | Outcome::Refused(_) | Outcome::NotFound) => {
                cut.insert(item.change.no.get());
            }
            Err(o) => return Err(o),
        }
    }
    Ok((items, cut))
}

/// The body of each of `wanted`, each with its own answer.
fn bodies_of(site: &dyn Site, caller: Caller, wanted: &BTreeSet<u64>) -> Vec<(u64, Got<String>)> {
    let nos: Vec<BlueprintNo> = wanted
        .iter()
        .filter_map(|n| std::num::NonZeroU64::new(*n).map(BlueprintNo::from))
        .collect();
    let mut blueprints = match site.blueprints(&AS, caller) {
        Ok(b) => b,
        Err(o) => return wanted.iter().map(|n| (*n, Err(o.clone()))).collect(),
    };
    blueprints
        .several(&nos, Depth::Cut { notes: 0 })
        .into_iter()
        .map(|(no, got)| (no.get(), got.map(|b| b.body)))
        .collect()
}

/// Why a read gave no answer, for the log and `industry status`.
fn said(o: &Outcome, within: Duration) -> String {
    match o {
        Outcome::Unread(Unread::Cut) => format!(
            "a list, or a part of one change, past its bound: more than {PULLS_MAX} open pull requests, or one with more labels or closing issues than one read takes"
        ),
        Outcome::Unread(Unread::Inconsistent) => {
            "the open pull requests changed while they were read".to_owned()
        }
        Outcome::Unread(_) => "the code host's answer could not be read".to_owned(),
        Outcome::Unavailable {
            why: Passing::Timeout,
            ..
        } => format!("the code host did not answer within {within:?}"),
        Outcome::Unavailable { .. } => "the code host could not be reached".to_owned(),
        Outcome::Spent { until, .. } => {
            format!("the code host's budget is spent until {}", until.secs())
        }
        Outcome::SignedOut => {
            "the code host no longer takes the factory's credential; it is forgotten".to_owned()
        }
        Outcome::Forbidden => {
            "the code host refused the read; the factory's credential is kept".to_owned()
        }
        Outcome::NotFound => "the code host has no such repository".to_owned(),
        Outcome::Refused(_) | Outcome::Conflict(_) => "the code host refused the read".to_owned(),
    }
}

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
