//! `GitHub`: the `Site` of one project on GitHub, the `Setup` a program
//! wires it into, and `Handle`, what a port's handle holds. GitHub serves
//! both realms, so a setup of it alone is `Setup::One`; as the code host of
//! a split setup, where tickets come from another site, it serves the code
//! host's realm alone and `split` wires the two.
//!
//! A handle is made per pass and holds the pass's deadline, its caller and
//! the credential its actor resolved to when it was made. It is `Send` and
//! not `Sync`: it serves one task. The site is shared in an `Arc`.
//!
//! `Site::until` gives a view of the site: the same meter, holds, store and
//! keyring, whose handles stop at the earlier of the pass's length and the
//! view's `until`. Past a handle's deadline every call answers
//! `Unavailable { Timeout, sent: No }` with no request.
//!
//! The site reaches its handles through `identity_until`,
//! `code_host_until`, `code_host_writes_until`, `tickets_until`,
//! `blueprints_until`, `board_until`, `ticket_writes_until` and
//! `blueprint_writes_until`, each bound to the deadline of a site's call or
//! of a pass.
//!
//! The board's read cache (`BoardCache`, slice 9) is one per site, on
//! `Shared`, made with the site; a view shares it. The board's handle reads
//! through it, and every write handle of the tickets, blueprints and code
//! host ports tells it of each write before and after its send
//! (`board_cache::around`, through `Items::send_write` and the code host's
//! `Handle::send_ask`), so no answer the site kept is served after the
//! site's own write. Another site keeps its own: a write through it tells
//! this one nothing.
//!
//! Which account is the factory's own (`AccountKind::Ours`) is one rule,
//! tehas's (#3028): GitHub types it `Bot` and its numeric id is the user id
//! of the App's bot account, `<slug>[bot]`, not the App's id. The login
//! decides nothing. The site knows that id when the program gives it
//! (`Options::bot`) or once `Identity::me` has read it from GitHub by the
//! App's login read fresh from `/app`, never by a kept one; with no id
//! known, or an id of 0, no account is `Ours`.
//!
//! Each request is counted in the meter by caller, port and pool. Once
//! GitHub says a holder's pool is spent, the site holds that holder's
//! requests in the pool until the reset, answering `Spent` with no request,
//! as `Client` holds them today; slice 3's `Ledger` takes this over.

use std::cell::Cell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tehas_ports::{
    AccountId, Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites,
    DeployCredential, Got, Holder, HolderId, Identity, Keyring as _, Links, Mark, Marker, MeterRow,
    Outcome, Passing, PersonKey, Pool, PortName, Realm, Refusal, Report, Reports, Scope, Secret,
    Sent, Setup, Site, SiteId, Split, TicketWrites, Tickets, Token, TokenStore,
};
use tokio::runtime::Handle as Runtime;

use super::board::Work;
use super::board_cache::{BoardCache, Steady};
use super::issue_reads::Items;
use super::keyring::Keyring;
use super::operator::{GH_BOUND, Operator};
use super::outcome;
use super::pools::Asked;
use super::replay::{Player, Recorder};
use super::tokens::Tokens;
use super::wire::{Ask, Fault, Live, Wire};
use crate::limit::{self, Said};
use crate::{API, Answer, App, Http, split_repo};

/// How long a pass may take when its caller names no other bound.
pub(crate) const PASS: Duration = Duration::from_secs(120);

/// What a site is built from. Made with `Options::new`, then set by name.
pub(crate) struct Options {
    /// The program's name, sent as the user agent.
    pub(crate) agent: &'static str,
    /// The project, `owner/name`.
    pub(crate) repo: String,
    /// The App whose key mints the factory's tokens. None: keyless, the
    /// tokens answered from the store alone.
    pub(crate) app: Option<App>,
    pub(crate) tokens: Arc<dyn TokenStore>,
    pub(crate) keyring: Arc<Keyring>,
    /// The API root, with no trailing `/`.
    pub(crate) api: String,
    /// How long a pass of `ports::blocking` may take.
    pub(crate) pass: Duration,
    /// The realms it serves: both, or the code host's alone in a split.
    pub(crate) realms: Vec<Realm>,
    /// Record every request and answer, scrubbed.
    pub(crate) record: Option<Arc<Recorder>>,
    /// Answer from a recording, sending nothing.
    pub(crate) play: Option<Arc<Player>>,
    /// The OAuth client a person signs in through.
    pub(crate) sign_in_client: Option<String>,
    /// The user id of the App's bot account, `<slug>[bot]`, as the program
    /// was given it. None: `Identity::me` reads it from GitHub.
    pub(crate) bot: Option<u64>,
    /// Where `Actor::Operator`'s token comes from. None: the site serves
    /// no operator, `Refused(Unsupported)`.
    pub(crate) operator: Option<Arc<Operator>>,
}

impl Options {
    pub(crate) fn new(agent: &'static str, repo: &str, keyring: Arc<Keyring>) -> Options {
        Options {
            agent,
            repo: repo.to_owned(),
            app: None,
            tokens: Arc::new(Tokens::new()),
            keyring,
            api: API.to_owned(),
            pass: PASS,
            realms: vec![Realm::CodeHost, Realm::Tickets],
            record: None,
            play: None,
            sign_in_client: None,
            bot: None,
            operator: None,
        }
    }
}

/// The adapter's GitHub site of `repo` (`owner/name`) for a program that
/// acts as the App alone, as the engineer does: the App's key mints the
/// factory's tokens, kept in memory for the program's life; no person
/// signs in. `api` is GitHub's API root, or a stand-in's in tests. `bot` is
/// the user id of the App's bot account when the program's settings hold
/// it; without it no account is `Ours` until `Identity::me` has read it.
/// Built on the program's runtime, which drives its requests.
pub fn app_site(
    agent: &'static str,
    repo: &str,
    app: App,
    api: Option<&str>,
    bot: Option<u64>,
) -> Result<Arc<dyn Site>, String> {
    // No person signs in to the App's site: nothing is told of a sign-out.
    let keyring = Arc::new(Keyring::new(|_: &PersonKey, _: Option<&str>| {}));
    let mut options = Options::new(agent, repo, keyring);
    options.app = Some(app);
    if let Some(api) = api {
        options.api = api.to_owned();
    }
    options.bot = bot;
    let site: Arc<dyn Site> = GitHub::new(options)?;
    Ok(site)
}

/// The setting that points an operator's tool at another API root: a
/// test's fake GitHub. Only `https://`, or plain HTTP to this machine, is
/// taken, so a token never travels in clear to another host.
pub const API_SETTING: &str = "MW_GITHUB_API";

/// `api` as an API root, with no trailing `/`: `https://`, or plain HTTP to
/// this machine for a test's fake. Anything else is refused.
pub fn api_root(api: &str) -> Result<String, String> {
    let api = api.trim().trim_end_matches('/');
    let local = ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"]
        .iter()
        .any(|p| api.starts_with(p));
    if (api.starts_with("https://") && api.len() > "https://".len()) || local {
        Ok(api.to_owned())
    } else {
        Err(format!(
            "{API_SETTING} {api:?}: not https:// or http:// to this machine"
        ))
    }
}

/// The adapter's GitHub site of `repo` (`owner/name`) for an operator's
/// tool, which reads and writes as `Actor::Operator`: the login `gh` has
/// on this machine, asked of `gh` (or `program`, a test's stand-in) the
/// first time a handle needs it. `api` is the API root `api_root` took, or
/// GitHub's. It mints nothing: an `Ours` handle answers from no store.
/// Built on the program's runtime, which drives its requests.
pub fn operator_site(
    agent: &'static str,
    repo: &str,
    api: Option<&str>,
    program: Option<&std::path::Path>,
) -> Result<Arc<dyn Site>, String> {
    let keyring = Arc::new(Keyring::new(|_: &PersonKey, _: Option<&str>| {}));
    let mut options = Options::new(agent, repo, keyring);
    if let Some(api) = api {
        options.api = api_root(api)?;
    }
    let program = program.map_or_else(
        || std::path::PathBuf::from("gh"),
        std::path::Path::to_path_buf,
    );
    options.operator = Some(Arc::new(Operator::new(program, GH_BOUND)));
    let site: Arc<dyn Site> = GitHub::new(options)?;
    Ok(site)
}

/// Calls and points by caller, port and pool.
type Meter = HashMap<(Caller, PortName, Pool), (u32, u32)>;

/// The `Site` of one project on GitHub, or a view of it with a deadline
/// (`Site::until`): the view shares the site's meter, holds, tokens and
/// keyring, and each handle it makes stops at the earlier of the pass's
/// length and `until`.
pub(crate) struct GitHub {
    shared: Arc<Shared>,
    /// The view's deadline, None for the site itself.
    until: Option<At>,
}

/// What a site and its handles share.
pub(crate) struct Shared {
    pub(crate) owner: String,
    pub(crate) name: String,
    pub(crate) site: SiteId,
    realms: Vec<Realm>,
    pub(crate) app: Option<App>,
    pub(crate) tokens: Arc<dyn TokenStore>,
    pub(crate) keyring: Arc<Keyring>,
    pub(crate) wire: Wire,
    pub(crate) pass: Duration,
    pub(crate) sign_in_client: Option<String>,
    /// The operator's credential, for `Actor::Operator`.
    operator: Option<Arc<Operator>>,
    /// What the board keeps between reads, which every write of the site
    /// tells (slice 9): one per site, shared by its views and handles.
    pub(crate) board_cache: Arc<BoardCache>,
    /// The user id of the App's bot account: given, or read by `me`.
    bot: Mutex<Option<u64>>,
    meter: Mutex<Meter>,
    holds: Mutex<HashMap<(Holder, Pool), i64>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl GitHub {
    /// The site of `options`. A live or recording site is built on the
    /// program's runtime, whose handle drives its requests; a playing one
    /// needs none.
    pub(crate) fn new(options: Options) -> Result<Arc<GitHub>, String> {
        let (owner, name) = split_repo(&options.repo)?;
        if options.realms.is_empty() {
            return Err("a GitHub site serves at least one realm".to_owned());
        }
        let wire = match options.play {
            Some(player) => Wire::Play(player),
            None => {
                let rt = Runtime::try_current().map_err(|_| {
                    "a GitHub site is built on the program's runtime, which drives its requests"
                        .to_owned()
                })?;
                let live = Live {
                    http: Http::new(options.agent),
                    api: options.api.trim_end_matches('/').to_owned(),
                    rt,
                };
                match options.record {
                    Some(recorder) => Wire::Record(live, recorder),
                    None => Wire::Live(live),
                }
            }
        };
        let shared = Arc::new(Shared {
            owner: owner.to_owned(),
            name: name.to_owned(),
            site: SiteId::new(format!("{owner}/{name}")),
            realms: options.realms,
            app: options.app,
            tokens: options.tokens,
            keyring: options.keyring,
            wire,
            pass: options.pass,
            sign_in_client: options.sign_in_client,
            operator: options.operator,
            board_cache: Arc::new(BoardCache::new(Arc::new(Steady::new()))),
            bot: Mutex::new(options.bot),
            meter: Mutex::default(),
            holds: Mutex::default(),
        });
        Ok(Arc::new(GitHub {
            shared,
            until: None,
        }))
    }

    pub(crate) fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// The same site seen with the deadline `until`, kept as the earlier
    /// of it and this view's own: a view of a view never runs later.
    pub(crate) fn until_at(&self, until: At) -> Arc<GitHub> {
        let until = match self.until {
            Some(own) if own <= until => own,
            _ => until,
        };
        Arc::new(GitHub {
            shared: Arc::clone(&self.shared),
            until: Some(until),
        })
    }

    /// A handle of `port` for `by`, bound to `deadline`, or the outcome
    /// that stops its making before any request.
    pub(crate) fn port(
        &self,
        by: &Actor,
        caller: Caller,
        port: PortName,
        write: bool,
        deadline: Instant,
    ) -> Got<Handle> {
        let needs = match port {
            PortName::Identity => None,
            PortName::Tickets => Some(Realm::Tickets),
            PortName::Blueprints | PortName::CodeHost | PortName::Board => Some(Realm::CodeHost),
            // A port this copy does not know is served by no realm.
            _ => return Err(Outcome::Refused(Refusal::Unsupported)),
        };
        if needs.is_some_and(|r| !self.shared.realms.contains(&r))
            || (port == PortName::Board && self.shared.realms.len() < 2)
        {
            return Err(Outcome::Refused(Refusal::Unsupported));
        }
        let cred = self.shared.resolve(by, port, write)?;
        Ok(Handle {
            shared: Arc::clone(&self.shared),
            cred,
            caller,
            port,
            deadline,
            cache: None,
            reports: Vec::new(),
            _one_task: PhantomData,
        })
    }

    /// The deadline of a handle or a pass made now: the site's pass length
    /// from now, or this view's `until` when that comes first. `until` is
    /// a time of the site's clock, in seconds; one at or before now is a
    /// deadline already past. The time left is read below the second, so
    /// a handle never runs past `until`, and held to the pass length
    /// before it is added, so a far `until` cannot overflow.
    pub(crate) fn deadline(&self) -> Instant {
        let now = Instant::now();
        let Some(until) = self.until else {
            return now + self.shared.pass;
        };
        let left = match u64::try_from(until.secs()) {
            // Before the clock's epoch: long past.
            Err(_) => Duration::ZERO,
            Ok(secs) => match UNIX_EPOCH.checked_add(Duration::from_secs(secs)) {
                // Past any time the clock can hold: the pass ends first.
                None => self.shared.pass,
                Some(at) => at
                    .duration_since(SystemTime::now())
                    .unwrap_or(Duration::ZERO),
            },
        };
        now + left.min(self.shared.pass)
    }

    /// An identity handle bound to `deadline`.
    pub(crate) fn identity_until(
        &self,
        by: &Actor,
        caller: Caller,
        deadline: Instant,
    ) -> Got<Box<dyn Identity + Send>> {
        let h = self.port(by, caller, PortName::Identity, false, deadline)?;
        Ok(Box::new(h))
    }

    /// A code host handle bound to `deadline`: slice 4's reads.
    pub(crate) fn code_host_until(
        &self,
        by: &Actor,
        caller: Caller,
        deadline: Instant,
    ) -> Got<Box<dyn CodeHost + Send>> {
        let h = self.port(by, caller, PortName::CodeHost, false, deadline)?;
        Ok(Box::new(h))
    }

    /// A tickets handle bound to `deadline`: slice 5's reads.
    pub(crate) fn tickets_until(
        &self,
        by: &Actor,
        caller: Caller,
        deadline: Instant,
    ) -> Got<Box<dyn Tickets + Send>> {
        let h = self.port(by, caller, PortName::Tickets, false, deadline)?;
        Ok(Box::new(Items::new(h)))
    }

    /// A blueprints handle bound to `deadline`: slice 5's reads.
    pub(crate) fn blueprints_until(
        &self,
        by: &Actor,
        caller: Caller,
        deadline: Instant,
    ) -> Got<Box<dyn Blueprints + Send>> {
        let h = self.port(by, caller, PortName::Blueprints, false, deadline)?;
        Ok(Box::new(Items::new(h)))
    }

    /// The board's handle bound to `deadline`: slice 9's `Work`, on the
    /// site's cache.
    pub(crate) fn work_until(&self, by: &Actor, caller: Caller, deadline: Instant) -> Got<Work> {
        let h = self.port(by, caller, PortName::Board, false, deadline)?;
        Ok(Work::new(
            Items::new(h),
            Arc::clone(&self.shared.board_cache),
        ))
    }

    /// A board handle bound to `deadline`: slice 9's reads.
    pub(crate) fn board_until(
        &self,
        by: &Actor,
        caller: Caller,
        deadline: Instant,
    ) -> Got<Box<dyn Board + Send>> {
        Ok(Box::new(self.work_until(by, caller, deadline)?))
    }

    /// A write handle of `port` bound to `deadline`, telling the site's
    /// cache of each write it sends.
    fn writes_until(
        &self,
        by: &Actor,
        caller: Caller,
        port: PortName,
        deadline: Instant,
    ) -> Got<Items> {
        let h = self.port(by, caller, port, true, deadline)?;
        Ok(Items::new(h).with_cache(Arc::clone(&self.shared.board_cache)))
    }

    /// A code host writes handle bound to `deadline`: slice 10's writes,
    /// slice 4's reads beside them, telling the site's cache of each write
    /// it sends.
    pub(crate) fn code_host_writes_until(
        &self,
        by: &Actor,
        caller: Caller,
        deadline: Instant,
    ) -> Got<Box<dyn CodeHostWrites + Send>> {
        let mut h = self.port(by, caller, PortName::CodeHost, true, deadline)?;
        h.cache = Some(Arc::clone(&self.shared.board_cache));
        Ok(Box::new(h))
    }

    /// A ticket writes handle bound to `deadline`: slice 8's writes.
    pub(crate) fn ticket_writes_until(
        &self,
        by: &Actor,
        caller: Caller,
        deadline: Instant,
    ) -> Got<Box<dyn TicketWrites + Send>> {
        let w = self.writes_until(by, caller, PortName::Tickets, deadline)?;
        Ok(Box::new(w))
    }

    /// A blueprint writes handle bound to `deadline`: slice 8's writes.
    pub(crate) fn blueprint_writes_until(
        &self,
        by: &Actor,
        caller: Caller,
        deadline: Instant,
    ) -> Got<Box<dyn BlueprintWrites + Send>> {
        let w = self.writes_until(by, caller, PortName::Blueprints, deadline)?;
        Ok(Box::new(w))
    }
}

/// What a handle's actor resolved to when it was made.
#[derive(Clone)]
pub(crate) enum Cred {
    /// The factory's account, narrowed to a scope.
    Ours(Scope),
    /// A signed-in person, by their session's key.
    Person(PersonKey, Secret),
    /// A token handed in, used as given, for its own scope alone.
    Given(PersonKey, Token, Scope),
    /// The operator's own credential on this machine, `gh`'s login: read
    /// and written as that person, for an operator's tools alone.
    Operator(Secret),
    /// A project's deploy credential: files and git alone.
    Deploy(
        #[cfg_attr(
            test,
            expect(dead_code, reason = "read by the code host's handle, later in I4")
        )]
        DeployCredential,
    ),
    /// No credential.
    Anonymous,
}

impl Shared {
    fn resolve(&self, by: &Actor, port: PortName, write: bool) -> Got<Cred> {
        match by {
            Actor::Ours(scope) => match scope {
                Scope::Full
                | Scope::Cycle
                | Scope::CycleMerge
                | Scope::Session
                | Scope::Read
                | Scope::Files
                | Scope::Agent => Ok(Cred::Ours(*scope)),
                // A scope this copy does not know is no grant.
                _ => Err(Outcome::Forbidden),
            },
            Actor::Person(key) => self
                .keyring
                .secret(key)
                .map(|s| Cred::Person(key.clone(), s))
                .ok_or(Outcome::SignedOut),
            Actor::Given(key) => {
                let given = self.keyring.given(key);
                let scope = self.keyring.given_scope(key);
                match (given, scope) {
                    (Some(t), Some(scope)) if t.until.secs() > net::now() => {
                        Ok(Cred::Given(key.clone(), t, scope))
                    }
                    _ => {
                        self.signed_out(key);
                        Err(Outcome::SignedOut)
                    }
                }
            }
            Actor::Deploy(key) => match self.keyring.deploy(key) {
                None => Err(Outcome::SignedOut),
                Some(_) if write || port == PortName::Identity => Err(Outcome::Forbidden),
                Some(c) => Ok(Cred::Deploy(c)),
            },
            // The operator's credential is their command-line tool's: a site
            // built for an operator's tool asks `gh` for it once.
            Actor::Operator => match &self.operator {
                Some(op) => op.secret().map(Cred::Operator),
                None => Err(Outcome::Refused(Refusal::Unsupported)),
            },
            Actor::Anonymous if write => Err(Outcome::Forbidden),
            Actor::Anonymous => Ok(Cred::Anonymous),
        }
    }

    /// GitHub no longer takes `key`'s credential. The keyring tells its
    /// caller once, however many handles meet it, and again after the key
    /// is signed in again, so the site keeps no guard of its own.
    pub(crate) fn signed_out(&self, key: &PersonKey) {
        self.keyring.signed_out(key);
    }

    /// The user id of the App's bot account, if the site knows it: given,
    /// or read by `me`. An id of 0 is no id.
    pub(crate) fn bot(&self) -> Option<u64> {
        (*lock(&self.bot)).filter(|id| *id != 0)
    }

    /// Keeps `id`, read from GitHub by `me`, as the bot account's, unless
    /// the site already knows one: an id the program gave is never
    /// replaced by a read.
    pub(crate) fn learn_bot(&self, id: u64) {
        let mut bot = lock(&self.bot);
        if bot.is_none_or(|known| known == 0) && id != 0 {
            *bot = Some(id);
        }
    }

    /// The pool of `pools` that `holder` is held on at `now`, and until
    /// when. A hold that has run out is dropped.
    fn held(&self, holder: &Holder, pools: &[Pool], now: i64) -> Option<(Pool, i64)> {
        let mut holds = lock(&self.holds);
        holds.retain(|_, until| *until > now);
        pools
            .iter()
            .find_map(|p| holds.get(&(holder.clone(), *p)).map(|u| (*p, *u)))
    }

    fn hold(&self, holder: &Holder, pool: Pool, until: i64) {
        let mut holds = lock(&self.holds);
        let kept = holds.entry((holder.clone(), pool)).or_insert(until);
        *kept = (*kept).max(until);
    }

    fn count(&self, caller: Caller, port: PortName, pools: &[Pool], points: u32) {
        let mut meter = lock(&self.meter);
        for pool in pools {
            let row = meter.entry((caller, port, *pool)).or_insert((0, 0));
            row.0 = row.0.saturating_add(1);
            row.1 = row.1.saturating_add(points);
        }
    }

    /// The App's own holder: a mint and an installation's look-up spend
    /// the App's budget, not an installation's.
    pub(crate) fn app_holder(app: &App) -> Holder {
        Holder::Ours(HolderId::new(format!("app:{}", app.id)))
    }

    /// The App's JSON Web Token now. A key that does not sign is a
    /// credential no longer good.
    pub(crate) fn jwt(app: &App) -> Got<Secret> {
        crate::app::jwt(app.id, &app.pem, u64::try_from(net::now()).unwrap_or(0))
            .map(Secret::new)
            .map_err(|_| Outcome::SignedOut)
    }
}

/// A port's handle: one task's, for one pass.
pub(crate) struct Handle {
    pub(crate) shared: Arc<Shared>,
    pub(crate) cred: Cred,
    pub(crate) caller: Caller,
    pub(crate) port: PortName,
    pub(crate) deadline: Instant,
    /// The site's read cache, which a code host write tells before and
    /// after its send; a read handle has none, since it writes nothing.
    pub(crate) cache: Option<Arc<BoardCache>>,
    reports: Vec<Report>,
    /// Not `Sync`: a handle serves one task and is never shared.
    _one_task: PhantomData<Cell<()>>,
}

impl Handle {
    /// Sends `ask` as `holder`, unless the holder is held on one of the
    /// pools `asked` draws on, or the pass's deadline has passed: both
    /// answer with no request. Every answer GitHub gave comes back, for
    /// the caller to read with `outcome::of`; a spent budget it names is
    /// held from here on.
    pub(crate) fn exchange(&mut self, asked: Asked, ask: Ask, holder: &Holder) -> Got<Answer> {
        // The deadline answers before a hold: a call past it is a timeout.
        self.within()?;
        let now = net::now();
        let pools = asked.pools();
        if let Some((pool, until)) = self.shared.held(holder, pools, now) {
            return Err(Outcome::Spent {
                pool,
                until: tehas_ports::At::new(until),
            });
        }
        let answer = match self.shared.wire.send(&ask, self.deadline) {
            Ok(answer) => answer,
            Err(fault) => {
                // A request that went out, or may have, may have spent
                // budget: it is counted, at the least it could cost.
                if matches!(fault, Fault::Lost | Fault::Late | Fault::BrokeOff) {
                    self.shared.count(self.caller, self.port, pools, 1);
                }
                return Err(outcome::of_fault(fault));
            }
        };
        let points = u32::from(answer.status != 304);
        self.shared.count(self.caller, self.port, pools, points);
        // Whatever answer says its budget is spent is held, a 429 that
        // names no reset too, so the holder's next call sends nothing.
        if let Err(Outcome::Spent { pool, until }) = outcome::of(&answer, asked, now) {
            self.shared.hold(holder, pool, until.secs());
        } else if let Said::Last(until) = limit::said(&answer, asked.budget(), now) {
            self.shared.hold(holder, pools[0], until);
        }
        Ok(answer)
    }

    /// Past the handle's deadline, every call answers a timeout that was
    /// never sent, one answered from a kept or given token too.
    pub(crate) fn within(&self) -> Got<()> {
        if Instant::now() >= self.deadline {
            return Err(Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::No,
            });
        }
        Ok(())
    }

    /// Counts an outcome this handle met, for the pass to log once.
    pub(crate) fn report(&mut self, outcome: &Outcome) {
        if let Some(r) = self
            .reports
            .iter_mut()
            .find(|r| r.port == self.port && &r.outcome == outcome)
        {
            r.calls = r.calls.saturating_add(1);
            return;
        }
        let mut r = Report::new(self.port, outcome.clone());
        r.calls = 1;
        self.reports.push(r);
    }

    /// The holder a person's requests spend. Keyed by their login until
    /// the Ledger (slice 3) keys a person by their account's id.
    pub(crate) fn person_holder(&self, key: &PersonKey) -> Holder {
        let login = self.shared.keyring.login(key).unwrap_or_default();
        Holder::Person(AccountId::new(format!("login:{login}")))
    }
}

impl Reports for Handle {
    fn take_reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }
}

impl Site for GitHub {
    fn realms(&self) -> &[Realm] {
        &self.shared.realms
    }

    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.tickets_until(by, caller, self.deadline())
    }

    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.ticket_writes_until(by, caller, self.deadline())
    }

    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.blueprints_until(by, caller, self.deadline())
    }

    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.blueprint_writes_until(by, caller, self.deadline())
    }

    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.code_host_until(by, caller, self.deadline())
    }

    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.code_host_writes_until(by, caller, self.deadline())
    }

    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.identity_until(by, caller, self.deadline())
    }

    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.board_until(by, caller, self.deadline())
    }

    fn meter(&self) -> Vec<MeterRow> {
        let meter = lock(&self.shared.meter);
        let mut rows: Vec<MeterRow> = meter
            .iter()
            .map(|((caller, port, pool), (calls, points))| {
                let mut row = MeterRow::new(*caller, *port, *pool);
                row.calls = *calls;
                row.points = *points;
                row
            })
            .collect();
        rows.sort_by_key(|r| (r.caller, format!("{:?}", r.port), format!("{:?}", r.pool)));
        rows
    }

    /// The label of the mark, from tehas's vendored tables (slice 1's
    /// words); `""` for a mark with no word, which is never written.
    fn mark_name(&self, mark: &Mark) -> String {
        super::words::mark_name(mark)
    }

    /// How a person writes the marker on GitHub, from tehas's vendored
    /// table (slice 1's words), not quoted; `""` for a marker that is not
    /// writable and for a project's own, whose text is the consumer's.
    fn marker_text(&self, marker: &Marker) -> String {
        super::words::marker_text(marker)
    }

    fn until(&self, until: At) -> Arc<dyn Site> {
        self.until_at(until)
    }
}

/// The setup of a program whose tickets are GitHub's issues: the site
/// serves every port.
pub(crate) fn setup(site: Arc<GitHub>) -> Setup {
    Setup::One(site)
}

/// The setup of a program whose tickets come from another site: GitHub is
/// the code host, built to serve that realm alone, and `links` says which
/// changes each ticket has.
pub(crate) fn split(
    code_host: Arc<GitHub>,
    tickets: Arc<dyn Site>,
    links: Arc<dyn Links>,
) -> Result<Setup, String> {
    if code_host.realms() != [Realm::CodeHost] {
        return Err("the code host of a split setup serves the code host's realm alone".to_owned());
    }
    if !tickets.realms().contains(&Realm::Tickets) {
        return Err("the tickets site of a split setup serves the tickets realm".to_owned());
    }
    Ok(Setup::Split(Split {
        code_host,
        tickets,
        links,
    }))
}
