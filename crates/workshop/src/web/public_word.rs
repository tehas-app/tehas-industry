//! Whether each factory's repository is public, read ahead of the pages
//! (tehas-app/tehas-industry#2943). A page asked for by somebody not signed
//! in follows this word alone: the page looks at what is kept and never
//! waits for the code host.
//!
//! One task reads each factory's word, one read at a time for each factory,
//! every [`PUBLIC`] or, for a repository that is not public, every
//! [`PRIVATE`], from the start of one read to the start of the next. A read
//! ends within [`LIMIT`] and [`GRACE`]. After a failed one comes a second
//! try, [`SECOND`] after the start of the first, so one miss changes nothing;
//! while that fails too the factory is asked every [`FAILING`], and from its
//! [`MANY`]th failure in a row at the pace of its last word again, so the
//! pages of a public repository may open up to [`PUBLIC`] after the end of a
//! long outage. When the code host says that the allowance is used up, that factory is not read before
//! the time it names, at most [`HOUR`] away.
//!
//! A word counts for [`KEEP`] from the start of its read, whatever the reads
//! after it come to. The clock is the running time of the host: while the
//! host is suspended it stands still, and a word counts as much longer.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::time::Duration;

use tokio::task::{Id, JoinSet};
use tokio::time::Instant;

use super::*;
use port_site::{callers, pass};
use tehas_ports::{Actor, At, Got, Outcome, Scope};
use workshop_sync::open_work::{Speaker, outcome_clause, split_repo};

/// How often the word of a public repository is read.
const PUBLIC: Duration = Duration::from_secs(4 * 60);
/// How often the word of one that is not public is read: it opens nothing,
/// so its age matters only to a repository made public.
const PRIVATE: Duration = Duration::from_secs(15 * 60);
/// How long a word counts, from the start of its read: as long as what is
/// kept of a person. It leaves room for a read of [`PUBLIC`]'s round and a
/// second try.
const KEEP: Duration = Duration::from_secs(ticket_acts::KEEP.unsigned_abs());
/// The deadline of one read, the wait for its place at the adapter included.
const LIMIT: Duration = Duration::from_secs(ticket_acts::LIMIT.unsigned_abs());
/// What the adapter's caller may take past a deadline to hear the end.
const GRACE: Duration = Duration::from_secs(2);
/// From the start of a read that failed to the start of its second try.
const SECOND: Duration = LIMIT.saturating_add(GRACE);
/// From one start to the next while the reads of a factory fail.
const FAILING: Duration = Duration::from_secs(60);
/// The failures in a row after which a factory is asked at the pace of its
/// last word again: the factories of one app share its allowance.
const MANY: u32 = 10;
/// The longest wait for a used up allowance: the code host gives a new one
/// every hour, so a time further away is not one.
const HOUR: Duration = Duration::from_secs(60 * 60);
/// The most reads under way at once, over all factories: half of the 64 row
/// connections the gateway serves at once, so that the other half stays for
/// everything else that comes on a row. It closes one more, which does not
/// wait.
const AT_ONCE: usize = 32;
/// The most of them for factories whose second try failed too.
const AT_ONCE_FAILING: usize = AT_ONCE / 2;
/// The longest time between two looks at the factories the workshop knows.
const LOOK: Duration = Duration::from_secs(1);

/// Who the word is read as: the factory's App, for reading, as every code
/// host read of this line's goes.
const PAGE: Actor = Actor::Ours(Scope::Read);

/// A factory and its repository, `owner/name`: a factory given another
/// repository starts without a word.
type Of = (String, String);

/// Each factory's site, by the factory's name.
type Sites = BTreeMap<String, Arc<dyn tehas_ports::Site>>;

/// The words read last, each with the start of its read.
#[derive(Default)]
pub(super) struct Kept(Mutex<HashMap<Of, (Instant, bool)>>);

#[cfg(test)]
impl Kept {
    /// Every word was read `secs` earlier.
    pub(super) fn age(&self, secs: i64) {
        for (at, _) in lock(&self.0).values_mut() {
            *at -= Duration::from_secs(secs.unsigned_abs());
        }
    }
}

/// How a read ended.
#[derive(Clone, Copy)]
enum End {
    Word {
        public: bool,
    },
    Failed,
    /// The allowance is used up, and a new one comes after this.
    Spent(Duration),
}

/// The wait from `now`, in seconds since the epoch, to `until`: none for a
/// time that is past, and at most [`HOUR`].
fn left(until: At, now: i64) -> Duration {
    let secs = until.secs().saturating_sub(now);
    Duration::from_secs(u64::try_from(secs).unwrap_or(0)).min(HOUR)
}

/// When a word is read next, how many reads failed since the last good one,
/// and the pace that one gave.
struct Next {
    at: Instant,
    failed: u32,
    every: Duration,
}

/// Which word is read when: no clock, site or task inside it.
#[derive(Default)]
struct Rounds {
    next: HashMap<Of, Next>,
    /// The reads under way, and whether each is of a factory whose second
    /// try failed.
    reading: HashMap<Of, bool>,
}

impl Rounds {
    /// The words of `wanted` to read now, which count as under way until
    /// [`Rounds::done`]: those whose last read was good come first, those
    /// whose second try failed last, and of each the longest due first.
    fn due<'a>(&mut self, wanted: impl Iterator<Item = &'a Of>, now: Instant) -> Vec<Of> {
        let wanted: HashSet<&Of> = wanted.collect();
        self.next.retain(|of, _| wanted.contains(of));
        let mut due: Vec<(u32, Option<Instant>, &Of)> = wanted
            .into_iter()
            .filter(|of| !self.reading.contains_key(*of))
            .map(|of| {
                let next = self.next.get(of);
                (next.map_or(1, |n| n.failed.min(2)), next.map(|n| n.at), of)
            })
            .filter(|(_, at, _)| at.is_none_or(|at| at <= now))
            .collect();
        due.sort_unstable();
        let mut failing = self.reading.values().filter(|f| **f).count();
        let places = AT_ONCE.saturating_sub(self.reading.len());
        let due: Vec<(Of, bool)> = due
            .into_iter()
            .map(|(failed, _, of)| (of.clone(), failed > 1))
            .filter(|(_, fails)| {
                failing += usize::from(*fails);
                !*fails || failing <= AT_ONCE_FAILING
            })
            .take(places)
            .collect();
        self.reading.extend(due.iter().cloned());
        due.into_iter().map(|(of, _)| of).collect()
    }

    /// When to ask [`Rounds::due`] again if no read ends before: the next
    /// word's time, at most [`LOOK`] away.
    fn look(&self, now: Instant) -> Instant {
        let times = self.next.values().map(|n| n.at).filter(|at| *at > now);
        times.fold(now + LOOK, Instant::min)
    }

    /// The read of `of` that started at `began` ended at `now` as `end`
    /// says. Whether that is news: the first failure in a row, or the first
    /// good read after one.
    fn done(&mut self, of: Of, began: Instant, now: Instant, end: End) -> bool {
        self.reading.remove(&of);
        let last = self.next.get(&of).map(|n| (n.failed, n.every));
        let (before, every) = last.unwrap_or((0, PUBLIC));
        let again = began
            + match before {
                0 => SECOND,
                n if n + 1 < MANY => FAILING,
                _ => every,
            };
        let (at, every, good) = match end {
            End::Word { public: true } => (began + PUBLIC, PUBLIC, true),
            End::Word { public: false } => (began + PRIVATE, PRIVATE, true),
            End::Failed => (again, every, false),
            End::Spent(left) => (again.max(now + left), every, false),
        };
        let failed = if good { 0 } else { before.saturating_add(1) };
        self.next.insert(of, Next { at, failed, every });
        good == (before > 0)
    }
}

/// Whether the repository behind `site` is public, asked now. The site's
/// pass ends at the deadline, and its thread with it.
async fn read_word(site: Arc<dyn tehas_ports::Site>) -> Got<bool> {
    let until = At::new(now() + LIMIT.as_secs().cast_signed());
    let view = Arc::clone(&site);
    pass::blocking(&site, callers::WORKSHOP_PAGE, move |h| {
        // Made in here: the view may wait for a place at the adapter.
        let site = view.until(until);
        let mut host = site.code_host(&PAGE, h.caller())?;
        host.facts().map(|f| f.public)
    })
    .await
}

impl App {
    /// Whether the pages of `f` answer somebody not signed in: the kept
    /// word of its repository, while it counts. It asks nothing and waits
    /// for nothing.
    pub(crate) fn open_to_anyone(&self, f: &str) -> bool {
        let Some(repo) = lock(&self.board.known).repos.get(f).cloned() else {
            return false;
        };
        lock(&self.public_words.0)
            .get(&(f.to_owned(), repo))
            .is_some_and(|(at, public)| *public && at.elapsed() < KEEP)
    }

    /// Whether `f`'s word is still to come for somebody not signed in: none was
    /// read yet, or the last one, that it is public, counts no more. Not so of
    /// one that nothing reaches.
    pub(super) fn public_word_to_come(&self, f: &str) -> bool {
        let Some(repo) = lock(&self.board.known).repos.get(f).cloned() else {
            return false;
        };
        let reached = self.tickets.get().is_some_and(|t| t.sites.contains_key(f));
        let words = lock(&self.public_words.0);
        reached
            && words
                .get(&(f.to_owned(), repo))
                .is_none_or(|(at, public)| *public && at.elapsed() >= KEEP)
    }

    /// Each repository whose word is kept: those of the factories that the
    /// workshop is on for and `sites` has a site for.
    fn words_wanted(&self, sites: &Sites) -> BTreeMap<Of, Arc<dyn tehas_ports::Site>> {
        let known = lock(&self.board.known).clone();
        let repo = |f: &String| {
            let repo = known.repos.get(f).filter(|_| known.factories.contains(f));
            repo.filter(|r| split_repo(r).is_ok()).cloned()
        };
        sites
            .iter()
            .filter_map(|(f, site)| Some(((f.clone(), repo(f)?), Arc::clone(site))))
            .collect()
    }

    /// Reads the word of each factory of `sites` once, one after the other,
    /// and keeps what was answered: [`App::keep_public_words`] without its
    /// clock.
    pub async fn read_public_words(&self, sites: &Sites) {
        for (of, site) in self.words_wanted(sites) {
            let began = Instant::now();
            if let Ok(public) = read_word(site).await {
                lock(&self.public_words.0).insert(of, (began, public));
            }
        }
    }

    /// Keeps the word of each factory of `sites`, for as long as the
    /// workshop runs. Until a factory's first read has answered, its pages
    /// show somebody not signed in the sign-in.
    pub async fn keep_public_words(self: Arc<Self>, sites: Sites) {
        self.keep_words(sites, |_, site| read_word(site)).await;
    }

    /// [`App::keep_public_words`] with `read` for its reads.
    async fn keep_words<F>(
        &self,
        sites: Sites,
        read: impl Fn(&Of, Arc<dyn tehas_ports::Site>) -> F + Send,
    ) where
        F: Future<Output = Got<bool>> + Send + 'static,
    {
        let mut rounds = Rounds::default();
        let mut reads = JoinSet::new();
        let mut begun: HashMap<Id, (Of, Instant)> = HashMap::new();
        loop {
            let wanted = self.words_wanted(&sites);
            lock(&self.public_words.0).retain(|of, _| wanted.contains_key(of));
            let now = Instant::now();
            for of in rounds.due(wanted.keys(), now) {
                let read = reads.spawn(read(&of, Arc::clone(&wanted[&of])));
                begun.insert(read.id(), (of, now));
            }
            let ended = tokio::select! {
                Some(ended) = reads.join_next_with_id() => ended,
                () = tokio::time::sleep_until(rounds.look(now)) => continue,
            };
            let (id, got) = match ended {
                Ok((id, got)) => (id, Ok(got)),
                Err(e) => (e.id(), Err("the read stopped")),
            };
            let Some((of, began)) = begun.remove(&id) else {
                continue;
            };
            let (end, says) = match got {
                Ok(Ok(public)) => {
                    lock(&self.public_words.0).insert(of.clone(), (began, public));
                    (End::Word { public }, "read again".to_owned())
                }
                Ok(Err(o)) => {
                    let end = match &o {
                        Outcome::Spent { until, .. } => End::Spent(left(*until, super::now())),
                        _ => End::Failed,
                    };
                    (end, outcome_clause(&o, Speaker::Operator))
                }
                Err(why) => (End::Failed, why.to_owned()),
            };
            let f = of.0.clone();
            if rounds.done(of, began, Instant::now(), end) {
                eprintln!("industry-workshop: {f}: whether the repository is public: {says}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tehas_ports::fake::{CodeHostOp, FakeSite, Faulty, Op, World};
    use tehas_ports::{Passing, Pool, Sent};

    const FACTS: Op = Op::CodeHost(CodeHostOp::Facts);
    const WEB: &str = "acme-web";
    const FAILED: Got<bool> = Err(Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    });
    /// The longest a read takes, in seconds.
    const SLOW: u64 = 30;

    struct Still;
    impl Sink for Still {
        fn input(&self, _: Input) {}
    }

    /// The settings with the factories `names`, each with a repository.
    fn known(names: &[&str]) -> Known {
        let repo = |f: &&str| ((*f).to_owned(), format!("acme/{f}"));
        Known {
            factories: names.iter().map(|f| (*f).to_owned()).collect(),
            repos: names.iter().map(repo).collect(),
            endpoints: Vec::new(),
        }
    }

    /// The starts of each factory's reads, in seconds from the first look.
    type Starts = Arc<Mutex<BTreeMap<String, Vec<u64>>>>;

    struct Rig {
        _d: testing::TestDir,
        app: Arc<App>,
        starts: Starts,
        began: Instant,
        /// The site the pages reach: the reads of `answers` are not on it.
        site: Arc<Faulty<FakeSite>>,
    }

    /// A workshop for the factories `names`, its task started. The n-th
    /// read of a factory, from 0, takes the seconds and answers the word
    /// that `answers` gives; two at once for one factory fail the law.
    fn workshop<A>(names: &[&str], answers: A) -> Rig
    where
        A: Fn(&str, usize) -> (u64, Got<bool>) + Send + Sync + 'static,
    {
        let d = testing::TestDir::new("workshop-public-word");
        let store = Arc::new(Store::open(&d.path().join("word.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let sink = |f: &&str| ((*f).to_owned(), Arc::new(Still) as Arc<dyn Sink>);
        let app = App::new(store, notify, names.iter().map(sink).collect());
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        })));
        app.set_known(known(names));
        let site = Arc::new(Faulty::new(FakeSite::new(&World::new())));
        let reach = |f: &&str| {
            let site = Arc::clone(&site) as Arc<dyn tehas_ports::Site>;
            ((*f).to_owned(), site)
        };
        let sites: Sites = names.iter().map(reach).collect();
        app.keep_tickets(Vec::new(), sites.clone());
        let (starts, began) = (Starts::default(), Instant::now());
        let (seen, reader) = (Arc::clone(&starts), Arc::clone(&app));
        let under_way = Arc::new(Mutex::new(HashSet::new()));
        tokio::spawn(async move {
            let read = |of: &Of, _| {
                let f = of.0.clone();
                let n = {
                    let mut seen = lock(&seen);
                    let starts = seen.entry(f.clone()).or_default();
                    starts.push(began.elapsed().as_secs());
                    starts.len() - 1
                };
                assert!(lock(&under_way).insert(f.clone()), "two reads of {f}");
                let (secs, got) = answers(&f, n);
                let under_way = Arc::clone(&under_way);
                async move {
                    tokio::time::sleep(Duration::from_secs(secs)).await;
                    lock(&under_way).remove(&f);
                    got
                }
            };
            reader.keep_words(sites, read).await;
        });
        Rig {
            _d: d,
            app,
            starts,
            began,
            site,
        }
    }

    impl Rig {
        /// Half a second past the second `n` after the start.
        async fn at(&self, n: u64) {
            let half = Duration::from_millis(500);
            tokio::time::sleep_until(self.began + Duration::from_secs(n) + half).await;
        }
        /// The seconds of `secs` in which the page of `f` answers somebody
        /// not signed in, as spans.
        async fn open(&self, f: &str, secs: std::ops::Range<u64>) -> Vec<(u64, u64)> {
            let mut spans: Vec<(u64, u64)> = Vec::new();
            for n in secs {
                self.at(n).await;
                if self.page(f).await.is_some() {
                    continue;
                }
                match spans.last_mut() {
                    Some((_, end)) if *end + 1 == n => *end = n,
                    _ => spans.push((n, n)),
                }
            }
            spans
        }
        /// What the gate answers in place of the page of `f`.
        async fn page(&self, f: &str) -> Option<Response<Out>> {
            let mut headers = HeaderMap::new();
            headers.insert(header::HOST, HeaderValue::from_static("industry.tehas"));
            let path = format!("/factory/{f}");
            self.app
                .page_gate(
                    headers,
                    path,
                    String::new(),
                    Method::GET,
                    caller::CameFrom::default(),
                )
                .await
        }
        fn starts(&self, f: &str) -> Vec<u64> {
            lock(&self.starts).get(f).cloned().unwrap_or_default()
        }
    }

    /// A word counts five minutes from the start of its read, however long
    /// that took and whatever the reads after it come to.
    #[tokio::test(start_paused = true)]
    async fn a_word_counts_five_minutes_from_the_start_of_its_read() {
        for takes in [0, 28] {
            let r = workshop(&[WEB], move |_, n| match n {
                0 => (takes, Ok(true)),
                _ => (0, FAILED),
            });
            assert_eq!(r.open(WEB, 0..500).await, [(takes, 299)]);
            assert_eq!(r.starts(WEB), [0, 240, 270, 330, 390, 450]);
        }
    }

    /// One read that fails, at once or after its whole time, leaves the
    /// pages open: the second try answers while the last word counts.
    #[tokio::test(start_paused = true)]
    async fn one_failed_read_leaves_the_pages_open() {
        for takes in [0, SLOW] {
            let r = workshop(&[WEB], move |_, n| match n {
                1 => (takes, FAILED),
                2 => (28, Ok(true)),
                _ => (0, Ok(true)),
            });
            assert_eq!(r.open(WEB, 0..900).await, [(0, 899)], "{takes} s");
            assert_eq!(r.starts(WEB), [0, 240, 270, 510, 750]);
        }
    }

    /// Two failed reads in a row close the pages of that factory alone. It
    /// is asked once a minute, and the first word opens them again.
    #[tokio::test(start_paused = true)]
    async fn two_failed_reads_close_one_factory_until_it_answers() {
        for takes in [0, SLOW] {
            let r = workshop(&[WEB, "acme-api"], move |f, n| match n {
                1..=4 if f == WEB => (takes, FAILED),
                _ => (0, Ok(true)),
            });
            let other = async { r.open("acme-api", 0..700).await };
            let (web, api) = tokio::join!(r.open(WEB, 0..700), other);
            assert_eq!(web, [(0, 299), (450, 699)]);
            assert_eq!(api, [(0, 699)]);
            assert_eq!(r.starts(WEB), [0, 240, 270, 330, 390, 450, 690]);
        }
    }

    /// A word never read goes the same way: a second try, then once a
    /// minute until it answers.
    #[tokio::test(start_paused = true)]
    async fn a_first_read_that_fails_is_tried_again() {
        let r = workshop(&[WEB], |_, n| match n {
            0..=2 => (0, FAILED),
            _ => (0, Ok(true)),
        });
        assert_eq!(r.open(WEB, 0..200).await, [(150, 199)]);
        assert_eq!(r.starts(WEB), [0, 30, 90, 150]);
    }

    /// A repository that is not public is read every fifteen minutes, with
    /// the same tries after a failed read; made public, it opens with the
    /// next word.
    #[tokio::test(start_paused = true)]
    async fn a_private_repository_is_read_every_fifteen_minutes() {
        let r = workshop(&[WEB], |_, n| match n {
            1..=3 => (0, FAILED),
            _ => (0, Ok(n > 4)),
        });
        assert_eq!(r.open(WEB, 0..2000).await, [(1950, 1999)]);
        assert_eq!(r.starts(WEB), [0, 900, 930, 990, 1050, 1950]);
    }

    /// However old the word of a repository that is not public is, the
    /// sign-in answers at once and nothing is asked: the same answer as
    /// with a fresh word and as without any.
    #[tokio::test(start_paused = true)]
    async fn an_old_word_of_a_private_repository_shows_the_sign_in_at_once() {
        let r = workshop(&[WEB, "acme-new"], |f, _| match f {
            WEB => (0, Ok(false)),
            _ => (0, FAILED),
        });
        let mut answers = Vec::new();
        for (n, f) in [
            (1, WEB),
            (299, WEB),
            (301, WEB),
            (899, WEB),
            (899, "acme-new"),
        ] {
            r.at(n).await;
            let asked = Instant::now();
            let resp = r.page(f).await.expect("the sign-in");
            assert_eq!(asked.elapsed(), Duration::ZERO, "{f} at {n} s waited");
            let (mut head, body) = resp.into_parts();
            // The tag is made of the body, which holds the name.
            head.headers.remove(header::ETAG);
            let bytes = body.collect().await.unwrap().to_bytes();
            let body = String::from_utf8_lossy(&bytes).replace(f, "<name>");
            answers.push((head.status, head.headers, body));
        }
        assert!(answers[0].2.contains("/auth/signin"), "{}", answers[0].2);
        assert!(answers.iter().all(|a| *a == answers[0]), "{answers:?}");
        assert_eq!(r.starts(WEB), [0]);
        assert_eq!(r.site.calls(FACTS), 0, "a page asked");
    }

    /// The pages of a repository that is private now close with the next
    /// word, inside the time a word counts.
    #[tokio::test(start_paused = true)]
    async fn a_repository_that_turns_private_closes_its_pages() {
        let r = workshop(&[WEB], |_, n| (0, Ok(n == 0)));
        assert_eq!(r.open(WEB, 0..600).await, [(0, 239)]);
    }

    /// The words are those of the factories the workshop knows.
    #[tokio::test(start_paused = true)]
    async fn the_words_follow_the_factories_the_workshop_knows() {
        let r = workshop(&[WEB, "acme-api"], |_, _| (0, Ok(true)));
        r.app.set_known(known(&[WEB]));
        r.at(2).await;
        r.app.set_known(known(&["acme-api"]));
        r.at(3600).await;
        assert_eq!((r.starts(WEB), r.starts("acme-api").len()), (vec![0], 15));
        assert!(r.page("acme-api").await.is_none());
        assert!(!r.app.open_to_anyone(WEB) && lock(&r.app.public_words.0).len() == 1);
    }

    /// The reads of an hour after the first ones: fifteen for a public
    /// repository, four for another, whoever asks for the pages.
    #[tokio::test(start_paused = true)]
    async fn an_hour_costs_fifteen_reads_or_four() {
        let names: Vec<String> = (0..100).map(|n| format!("acme-{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        for (public, hour) in [(true, 15), (false, 4)] {
            let r = workshop(&names, move |_, _| (0, Ok(public)));
            r.at(3600).await;
            let reads: usize = lock(&r.starts).values().map(Vec::len).sum();
            assert_eq!(reads, 100 + 100 * hour);
        }
    }

    /// The first ten failures in a row come within ten minutes, those after
    /// them at the pace of the last word. The first good read puts the
    /// first pace back.
    #[tokio::test(start_paused = true)]
    async fn a_long_row_of_failures_is_asked_less_often() {
        for (public, every) in [(true, 240), (false, 900)] {
            let r = workshop(&[WEB], move |_, n| match n {
                0 | 13 => (0, Ok(public)),
                _ => (0, FAILED),
            });
            r.at(every * 6 + 700).await;
            let mut starts = vec![0, every, every + 30];
            starts.extend((1..=8).map(|n| every + 30 + 60 * n));
            starts.extend((1..=3).map(|n| every + 510 + every * n));
            let good = every * 4 + 510;
            assert_eq!(r.starts(WEB)[..14], starts, "public: {public}");
            let after = [every, every + 30, every + 90].map(|n| good + n);
            assert_eq!(r.starts(WEB)[14..17], after, "public: {public}");
        }
    }

    /// An outage of hours, the factories' reads failing at once: at most 23
    /// reads a factory in its first hour, and 15 in each hour after it.
    #[tokio::test(start_paused = true)]
    async fn an_hour_of_failures_costs_at_most_23_reads_a_factory() {
        let names: Vec<String> = (0..100).map(|n| format!("acme-{n}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let r = workshop(&names, |_, n| match n {
            0 => (0, Ok(true)),
            _ => (0, FAILED),
        });
        let reads = || lock(&r.starts).values().map(Vec::len).sum::<usize>();
        r.at(239).await;
        let mut before = reads();
        assert_eq!(before, 100);
        for (hour, most) in [(1, 2300), (2, 1500), (3, 1500)] {
            r.at(239 + 3600 * hour).await;
            let now = reads();
            assert!(now - before <= most, "hour {hour}: {}", now - before);
            before = now;
        }
    }

    /// Fifty factories of a hundred get no answer after their first read,
    /// and one has every second read fail after its whole time. The other
    /// 49, whose reads answer, stay open from the end of the first round,
    /// which takes four seconds, 32 reads at once. The one is not among
    /// them: while many others hang, its second try may wait for a place,
    /// and its pages may show the sign-in for a time.
    #[tokio::test(start_paused = true)]
    async fn reads_without_an_answer_close_no_other_factorys_pages() {
        let names: Vec<String> = (0..100).map(|n| format!("acme-{n:02}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let hangs = |f: &str| f.ends_with(['0', '2', '4', '6', '8']);
        let r = workshop(&names, move |f, n| match f {
            _ if n > 0 && hangs(f) => (SLOW, FAILED),
            "acme-99" if n % 2 == 1 => (SLOW, FAILED),
            _ => (1, Ok(true)),
        });
        let answers = |f: &&&str| !hangs(f) && **f != "acme-99";
        assert_eq!(names.iter().filter(answers).count(), 49);
        for n in 4..3600 {
            r.at(n).await;
            for f in names.iter().filter(answers) {
                assert!(r.app.open_to_anyone(f), "{f} at {n} s");
            }
        }
        for f in names.iter().filter(|f| hangs(f)) {
            assert!((20..=24).contains(&r.starts(f).len()), "{f}");
        }
    }

    /// A used up allowance: the factory is not read before the time the
    /// code host names, and its word still ends after its five minutes. A
    /// time that is past is a failed read, and the longest wait an hour.
    #[tokio::test(start_paused = true)]
    async fn a_used_up_allowance_is_waited_out() {
        for (named, next) in [(1800, 2040), (86_400, 3840), (-5, 270)] {
            let r = workshop(&[WEB, "acme-api"], move |f, n| {
                let until = At::new(net::now() + named);
                let pool = Pool::Calls;
                match n {
                    1 if f == WEB => (0, Err(Outcome::Spent { pool, until })),
                    _ => (0, Ok(true)),
                }
            });
            // The clock the time is named by is not the one held here: a
            // second of it may pass.
            r.at(next + 10).await;
            let starts = r.starts(WEB);
            assert_eq!(starts[..2], [0, 240]);
            assert!(
                (next - 1..=next).contains(&starts[2]),
                "{named}: {starts:?}"
            );
            assert!(r.app.open_to_anyone(WEB) && r.app.open_to_anyone("acme-api"));
        }
        let r = workshop(&[WEB], |_, n| match n {
            0 => (0, Ok(true)),
            _ => {
                let until = At::new(net::now() + 1800);
                let pool = Pool::Calls;
                (0, Err(Outcome::Spent { pool, until }))
            }
        });
        assert_eq!(r.open(WEB, 0..2000).await, [(0, 299)]);
        assert_eq!(r.starts(WEB), [0, 240]);
    }

    /// More words are due than there are places: those whose last read was
    /// good go before those never read and those whose last read failed.
    #[test]
    fn a_word_that_was_read_goes_before_the_others() {
        let of = |f: &str, n: usize| -> Of { (format!("{f}-{n:02}"), "acme/a".into()) };
        let t = Instant::now();
        let mut rounds = Rounds::default();
        let (good, bad) = (of("z", 0), of("a", 0));
        assert_eq!(rounds.due([&good, &bad].into_iter(), t).len(), 2);
        rounds.done(good.clone(), t, t, End::Word { public: true });
        rounds.done(bad.clone(), t, t, End::Failed);
        let mut all = vec![good.clone(), bad];
        all.extend((0..AT_ONCE).map(|n| of("b", n)));
        let due = rounds.due(all.iter(), t + PUBLIC);
        assert_eq!((due.len(), &due[0]), (AT_ONCE, &good));
    }

    /// The wait to a named time, at its edges.
    #[test]
    fn the_wait_to_a_named_time_is_bounded() {
        let now = 1_800_000_000;
        for (until, wait) in [
            (now + 90, 90),
            (now + 3601, 3600),
            (i64::MAX, 3600),
            (now, 0),
            (0, 0),
            (i64::MIN, 0),
        ] {
            assert_eq!(left(At::new(until), now).as_secs(), wait, "{until}");
        }
    }
}
