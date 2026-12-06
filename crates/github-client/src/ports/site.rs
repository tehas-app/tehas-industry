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
//! as 1.x's `Client` held them.
//!
//! A site wired with its trust domain's `Ledger` and `Notices`
//! (`Options::health`, slice 13) keeps GitHub's health there too, through
//! slice 3's `Watch`: a call first asks it, so a pool the ledger holds
//! spent (by this process or another) answers `Spent` with no request, and
//! every request that went out, or tried to, is given back with its answer,
//! so an outage or a spent pool is said once across the programs that share
//! the ledger. The holds above stay beside it until slice 23.
//!
//! `Program` is what one program's sites share: the ledger, the notices
//! and the factory's tokens; `Program::app_site` builds a site on them.
//! Its sites of one App share one cell of that App's bot id (I4 slice 19):
//! an id the program gives, or one `me` reads through any of them, is the
//! id of every site of that App at once, and a site of another App never
//! reads it.

use std::cell::Cell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tehas_ports::{
    AccountId, Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites,
    Covers, DeployCredential, Got, Holder, HolderId, HostId, Identity, Keyring as _, Ledger, Links,
    Mark, Marker, MeterRow, Notices, Outcome, Passing, PersonKey, Pool, PortName, Realm, Refusal,
    Report, Reports, Scope, Secret, Sent, Setup, Site, SiteId, Split, TicketWrites, Tickets, Token,
    TokenStore,
};
use tokio::runtime::Handle as Runtime;

use super::board::{KeptReads, Work};
use super::board_cache::{BoardCache, Steady};
use super::health::{self, Watch};
use super::issue_reads::Items;
use super::keyring::Keyring;
use super::ledger::FileLedger;
use super::notices::StderrNotices;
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
    /// The App's client a person signs in through, with where they sign
    /// in and come back to. None: no one signs in on this site.
    pub(crate) sign_in: Option<SignInClient>,
    /// The user id of the App's bot account, `<slug>[bot]`, as the program
    /// was given it. None: `Identity::me` reads it from GitHub.
    pub(crate) bot: Option<u64>,
    /// The cell the site keeps that id in, shared with the program's other
    /// sites of the same App. None: one of its own.
    pub(crate) bot_cell: Option<BotCell>,
    /// The operator's own credential, as their command-line tool for
    /// GitHub is signed in, for `Actor::Operator`. None: that actor is
    /// `Refused(Unsupported)`.
    pub(crate) operator: Option<Secret>,
    /// The ledger and the notices of the program's trust domain, with the
    /// clock the ledger reads. None: the site keeps its holds alone.
    pub(crate) health: Option<Health>,
    /// The board cache the site shares with the program's other sites.
    /// None: one of its own.
    pub(crate) board_cache: Option<Arc<BoardCache>>,
}

/// The App's side of GitHub's web flow, for one site a person signs in on
/// (I4 slice 20a): where people sign in (`https://github.com`), where the
/// code is traded (the same root, or a test's stand-in), the App's client
/// id and secret, and the callback on that site that GitHub sends them back
/// to. One per site, so each web origin that starts a sign-in has its own.
#[derive(Clone)]
pub struct SignInClient {
    /// Where people sign in, with no trailing `/`: an `https` root, as a
    /// link the port gives always is.
    pub web: String,
    /// Where the code is traded for the token, with no trailing `/`.
    pub exchange: String,
    /// The App's client id.
    pub id: String,
    /// The App's client secret: sent in a code's exchange alone.
    pub secret: Secret,
    /// The whole URL GitHub sends the person back to.
    pub callback: String,
}

// The secret is left out (rule 5).
impl std::fmt::Debug for SignInClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignInClient")
            .field("web", &self.web)
            .field("exchange", &self.exchange)
            .field("id", &self.id)
            .field("callback", &self.callback)
            .finish_non_exhaustive()
    }
}

/// What a site keeps GitHub's health through: its trust domain's ledger,
/// the program's notices, and the clock both read.
#[derive(Clone)]
pub(crate) struct Health {
    pub(crate) ledger: Arc<dyn Ledger>,
    pub(crate) notices: Arc<dyn Notices>,
    pub(crate) clock: health::Clock,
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
            sign_in: None,
            bot: None,
            bot_cell: None,
            operator: None,
            health: None,
            board_cache: None,
        }
    }
}

/// The adapter's GitHub site of `repo` (`owner/name`) for a program that
/// acts as the App alone, as millwright does: the App's key mints the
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

/// The adapter's GitHub site of `repo` (`owner/name`) for an operator's
/// tool, as the millwright's `file-issue` is: it acts as
/// `Actor::Operator` alone, with `token`, the operator's own credential
/// as their command-line tool for GitHub holds it. No App key, so no
/// token of the factory's is minted, and no person signs in. `api` is
/// GitHub's API root, or a stand-in's in tests. Built on the program's
/// runtime, which drives its requests.
pub(crate) fn operator_site(
    agent: &'static str,
    repo: &str,
    token: Secret,
    api: Option<&str>,
) -> Result<Arc<dyn Site>, String> {
    let keyring = Arc::new(Keyring::new(|_: &PersonKey, _: Option<&str>| {}));
    let mut options = Options::new(agent, repo, keyring);
    options.operator = Some(token);
    if let Some(api) = api {
        options.api = api.to_owned();
    }
    let site: Arc<dyn Site> = GitHub::new(options)?;
    Ok(site)
}

/// Who a command's site acts as (`command_site`, I4 slice 22b).
#[derive(Clone)]
pub enum Reach {
    /// The App, by its key: the factory's tokens are minted for
    /// `Actor::Ours`, each over the site's project alone.
    App(App),
    /// The operator's own credential, as their command-line tool for
    /// GitHub holds it, for `Actor::Operator`.
    Operator(Secret),
    /// No credential: `Actor::Anonymous` alone.
    Anonymous,
}

/// The adapter's GitHub site of `repo` (`owner/name`) for one command of a
/// program that runs and exits, as a host command or the fleet's laptop
/// tool is: it acts as `reach` says, and each pass may take `pass`, which
/// a download needs longer than a service's pass. Nothing is kept past the
/// site's life: a token minted is kept in memory for it alone. `api` is
/// GitHub's API root, or a stand-in's in tests. Built on the runtime that
/// drives its requests (`on_own_runtime` makes one).
pub fn command_site(
    agent: &'static str,
    repo: &str,
    reach: Reach,
    api: Option<&str>,
    pass: Duration,
) -> Result<Arc<dyn Site>, String> {
    let keyring = Arc::new(Keyring::new(|_: &PersonKey, _: Option<&str>| {}));
    let mut options = Options::new(agent, repo, keyring);
    match reach {
        Reach::App(app) => options.app = Some(app),
        Reach::Operator(token) => options.operator = Some(token),
        Reach::Anonymous => {}
    }
    if let Some(api) = api {
        options.api = api.to_owned();
    }
    options.pass = pass;
    let site: Arc<dyn Site> = GitHub::new(options)?;
    Ok(site)
}

/// The adapter's GitHub site of `repo` (`owner/name`) for a program that
/// acts as the App and as the people signed in to it, as the workshop's
/// ticket pages do: the App's key mints the factory's tokens, and each
/// person's user token is held under their key in `people`, which the
/// program fills as they press and may share between its sites. GitHub no
/// longer taking a person's token drops it there; the handle that met it
/// answers `SignedOut`, and so does every handle made for that key after,
/// with no request, until the person's next sign-in hands a token in
/// again. `api` and `bot` are as `app_site` takes them. Built on the
/// program's runtime.
pub fn person_site(
    agent: &'static str,
    repo: &str,
    app: App,
    api: Option<&str>,
    bot: Option<u64>,
    people: &People,
) -> Result<Arc<dyn Site>, String> {
    let mut options = Options::new(agent, repo, Arc::clone(&people.keyring));
    options.app = Some(app);
    if let Some(api) = api {
        options.api = api.to_owned();
    }
    options.bot = bot;
    let site: Arc<dyn Site> = GitHub::new(options)?;
    Ok(site)
}

/// The people signed in to a program's `person_site`s, by key: what
/// `Actor::Person` reaches. The tokens stay inside; nothing reads one back
/// out.
#[derive(Clone)]
pub struct People {
    keyring: Arc<Keyring>,
}

impl People {
    /// No one yet. The caller hears of a sign-out through the outcome of
    /// its own pass, so the keyring tells nobody.
    pub fn new() -> People {
        People {
            keyring: Arc::new(Keyring::new(|_: &PersonKey, _: Option<&str>| {})),
        }
    }

    /// Holds `token`, `login`'s user token, under `key`, unless that very
    /// token is held there already: a token held again is not a new
    /// sign-in, so one GitHub refused stays refused, and its sign-out is
    /// told once.
    pub fn hold(&self, key: &PersonKey, login: &str, token: &str) {
        let held =
            tehas_ports::Keyring::secret(&*self.keyring, key).is_some_and(|s| s.expose() == token);
        if !held && !self.keyring.refused_last(key, token) {
            self.keyring
                .person(key.clone(), login, Secret::new(token.to_owned()));
        }
    }
}

#[cfg(test)]
impl People {
    pub(crate) fn keyring(&self) -> &Keyring {
        &self.keyring
    }

    /// The people of a keyring a test's site was built on.
    pub(crate) fn of(keyring: Arc<Keyring>) -> People {
        People { keyring }
    }
}

impl Default for People {
    fn default() -> People {
        People::new()
    }
}

impl std::fmt::Debug for People {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("People(..)")
    }
}

/// What every GitHub site of one program shares: the `Ledger` of its trust
/// domain's state folder, the program's `Notices` (one line on stderr per
/// notice), and the factory's tokens, kept in memory for the program's
/// life. A program makes one and builds each project's site on it, so an
/// outage or a spent pool one site meets holds the others, and is said
/// once. Public because a program's wiring (main.rs) builds its sites on
/// it; the ledger, the notices and the store behind it stay private.
pub struct Program {
    health: Health,
    tokens: Arc<dyn TokenStore>,
    /// The cell of each App's bot id, by the App's id: every site the
    /// program builds for that App holds the same one.
    bots: Mutex<HashMap<u64, BotCell>>,
    /// The board cache every site of the program shares, so a write
    /// through one (a person's press) drops what another (the sync) kept
    /// of the same project: its keys hold the project and the reader.
    board_cache: Arc<BoardCache>,
}

impl Program {
    /// The program whose ledger is under `state`, its trust domain's state
    /// folder (`<state>/ledger/`), read by the system's clock.
    pub fn new(state: &std::path::Path) -> Program {
        let clock: health::Clock = Arc::new(|| At::new(net::now()));
        Program {
            health: Health {
                ledger: Arc::new(FileLedger::new(state, Arc::clone(&clock))),
                notices: Arc::new(StderrNotices::program()),
                clock,
            },
            tokens: Arc::new(Tokens::new()),
            bots: Mutex::default(),
            board_cache: Arc::new(BoardCache::new(Arc::new(Steady::new()))),
        }
    }

    /// The store of the factory's tokens every site of the program keeps
    /// them in: a consumer that meets a refused credential tells it with
    /// `TokenStore::forget`, under the covers `app_site` gave.
    pub fn tokens(&self) -> Arc<dyn TokenStore> {
        Arc::clone(&self.tokens)
    }

    /// The site of `repo` (`owner/name`) for a program that acts as the
    /// App, as `app_site` builds it, wired to the program's ledger, notices
    /// and tokens; and what its factory's tokens are kept under in
    /// `tokens`.
    pub fn app_site(
        &self,
        agent: &'static str,
        repo: &str,
        app: App,
        api: Option<&str>,
        bot: Option<u64>,
    ) -> Result<(Arc<dyn Site>, Covers), String> {
        let keyring = Arc::new(Keyring::new(|_: &PersonKey, _: Option<&str>| {}));
        let mut options = Options::new(agent, repo, keyring);
        options.app = Some(app);
        if let Some(api) = api {
            options.api = api.to_owned();
        }
        options.bot = bot;
        let site = self.site_of(options)?;
        let covers = Covers::Site(site.shared.site.clone());
        let site: Arc<dyn Site> = site;
        Ok((site, covers))
    }

    /// The site of `repo` for the workshop's sync, as `app_site` builds
    /// it, and its `KeptReads`, the reuse of a recent read of the open
    /// work (I4 slice 18).
    pub fn queue_site(
        &self,
        agent: &'static str,
        repo: &str,
        app: App,
        api: Option<&str>,
        bot: Option<u64>,
    ) -> Result<(Arc<dyn Site>, KeptReads), String> {
        let keyring = Arc::new(Keyring::new(|_: &PersonKey, _: Option<&str>| {}));
        let mut options = Options::new(agent, repo, keyring);
        options.app = Some(app);
        if let Some(api) = api {
            options.api = api.to_owned();
        }
        options.bot = bot;
        let site = self.site_of(options)?;
        let kept = KeptReads::new(Arc::clone(&site));
        let site: Arc<dyn Site> = site;
        Ok((site, kept))
    }

    /// The site of `repo` for a program that acts as the App and as the
    /// people signed in to it, as `person_site` builds it, wired to the
    /// program's ledger, notices, tokens and board cache (I4 slice 18).
    /// With `sign_in`, a person signs in on it: `Identity::sign_in_link`
    /// and `signed_in` go through that client (I4 slice 20a).
    #[allow(clippy::too_many_arguments)]
    pub fn person_site(
        &self,
        agent: &'static str,
        repo: &str,
        app: App,
        api: Option<&str>,
        bot: Option<u64>,
        people: &People,
        sign_in: Option<SignInClient>,
    ) -> Result<Arc<dyn Site>, String> {
        let site: Arc<dyn Site> =
            self.person_github(agent, repo, app, api, bot, people, sign_in)?;
        Ok(site)
    }

    /// [`Program::person_site`], as the adapter's own type.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn person_github(
        &self,
        agent: &'static str,
        repo: &str,
        app: App,
        api: Option<&str>,
        bot: Option<u64>,
        people: &People,
        sign_in: Option<SignInClient>,
    ) -> Result<Arc<GitHub>, String> {
        let mut options = Options::new(agent, repo, Arc::clone(&people.keyring));
        options.app = Some(app);
        if let Some(api) = api {
            options.api = api.to_owned();
        }
        options.bot = bot;
        options.sign_in = sign_in;
        self.site_of(options)
    }

    /// The site of `options` on what the program's sites share: with an
    /// App, that App's one cell of its bot id.
    pub(crate) fn site_of(&self, mut options: Options) -> Result<Arc<GitHub>, String> {
        options.tokens = Arc::clone(&self.tokens);
        options.health = Some(self.health.clone());
        options.board_cache = Some(Arc::clone(&self.board_cache));
        if let Some(app) = &options.app {
            let mut bots = lock(&self.bots);
            options.bot_cell = Some(Arc::clone(bots.entry(app.id).or_default()));
        }
        GitHub::new(options)
    }
}

#[cfg(test)]
impl Program {
    /// The board cache the program's sites share.
    pub(crate) fn board_cache(&self) -> &Arc<BoardCache> {
        &self.board_cache
    }
}

/// The host a site's health is kept under: GitHub's own for its API, else
/// the API root's host, so a test's stand-in never shares GitHub's state.
fn host_of(api: &str) -> HostId {
    let rest = api.split_once("://").map_or(api, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or(rest);
    match host {
        "api.github.com" => HostId::new("github.com"),
        other => HostId::new(other),
    }
}

/// The user id of the App's bot account, as one or more sites hold it.
pub(crate) type BotCell = Arc<Mutex<Option<u64>>>;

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
    pub(crate) sign_in: Option<SignInClient>,
    /// What the board keeps between reads, which every write of the site
    /// tells (slice 9): one per site, shared by its views and handles.
    pub(crate) board_cache: Arc<BoardCache>,
    /// The user id of the App's bot account: given, or read by `me`. The
    /// program's sites of one App share it.
    bot: BotCell,
    /// The operator's credential, for `Actor::Operator`.
    operator: Option<Secret>,
    meter: Mutex<Meter>,
    holds: Mutex<HashMap<(Holder, Pool), i64>>,
    /// GitHub's health in the program's ledger, when the site is wired to
    /// one.
    watch: Option<Watch>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The cell a site keeps its bot id in: the program's, or one of its own,
/// holding `given` unless it holds an id already. An id a cell holds is
/// never replaced: not by a read, and not by a later site's setting.
fn bot_cell(cell: Option<BotCell>, given: Option<u64>) -> BotCell {
    let cell = cell.unwrap_or_default();
    if let Some(id) = given.filter(|id| *id != 0) {
        let mut held = lock(&cell);
        if held.is_none_or(|known| known == 0) {
            *held = Some(id);
        }
    }
    cell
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
        let site = SiteId::new(format!("{owner}/{name}"));
        let host = match &wire {
            Wire::Live(live) | Wire::Record(live, _) => host_of(&live.api),
            Wire::Play(_) => host_of(&options.api),
        };
        let watch = options.health.map(|h| {
            Watch::new(
                host,
                Realm::CodeHost,
                site.clone(),
                h.ledger,
                h.notices,
                h.clock,
            )
        });
        let shared = Arc::new(Shared {
            owner: owner.to_owned(),
            name: name.to_owned(),
            site,
            realms: options.realms,
            app: options.app,
            tokens: options.tokens,
            keyring: options.keyring,
            wire,
            pass: options.pass,
            sign_in: options.sign_in,
            board_cache: options
                .board_cache
                .unwrap_or_else(|| Arc::new(BoardCache::new(Arc::new(Steady::new())))),
            bot: bot_cell(options.bot_cell, options.bot),
            operator: options.operator,
            meter: Mutex::default(),
            holds: Mutex::default(),
            watch,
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
    /// The operator's own credential on this machine (`Actor::Operator`):
    /// their standing on GitHub decides what it may do, as a person's.
    /// The operator is never ours: an account they made is a person's,
    /// never `AccountKind::Ours`, which is the App's bot by its id alone.
    Operator(Secret),
    /// A token handed in, used as given, for its own scope alone.
    Given(PersonKey, Token, Scope),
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
            // built for an operator's tool holds it, any other does not.
            Actor::Operator => self
                .operator
                .clone()
                .map(Cred::Operator)
                .ok_or(Outcome::Refused(Refusal::Unsupported)),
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

    /// Each holder held on a pool now, for a test of whose budget a
    /// request spent.
    #[cfg(test)]
    pub(crate) fn holders(&self) -> Vec<(Holder, Pool)> {
        lock(&self.holds).keys().cloned().collect()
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
    /// pools `asked` draws on, by this site or by the program's ledger, or
    /// the pass's deadline has passed: each answers with no request. Every
    /// answer GitHub gave comes back, for the caller to read with
    /// `outcome::of`; a spent budget it names is held from here on. A
    /// request that went out, or tried to reach GitHub, is given to the
    /// ledger's watch with GitHub's answer; one that never left (past the
    /// deadline, a credential no header can carry, a request this side
    /// could not build) is not.
    pub(crate) fn exchange(&mut self, asked: Asked, ask: Ask, holder: &Holder) -> Got<Answer> {
        // The deadline answers before a hold: a call past it is a timeout.
        self.within()?;
        // The site's own holds are read against the wall clock in process,
        // not an injected clock: each is a reset time GitHub gave, in wall
        // clock seconds, kept for this site alone. The ledger's watch,
        // which other programs share, takes its clock when it is made.
        let now = net::now();
        let pools = asked.pools();
        if let Some((pool, until)) = self.shared.held(holder, pools, now) {
            return Err(Outcome::Spent {
                pool,
                until: tehas_ports::At::new(until),
            });
        }
        let attempt = match &self.shared.watch {
            Some(watch) => Some(watch.before(holder, pools, None)?),
            None => None,
        };
        let answer = match self.shared.wire.send(&ask, self.deadline) {
            Ok(answer) => answer,
            Err(fault) => {
                // A request that went out, or may have, may have spent
                // budget: it is counted, at the least it could cost.
                if matches!(
                    fault,
                    Fault::Lost | Fault::Late | Fault::BrokeOff | Fault::TooLarge
                ) {
                    self.shared.count(self.caller, self.port, pools, 1);
                }
                let failed = outcome::of_fault(fault);
                if let (Some(watch), Some(attempt)) = (&self.shared.watch, attempt) {
                    // A refused connection tried to reach GitHub: it is
                    // seen, and so is a download that ran past its limit,
                    // which went out and was answered. A fault of this
                    // side, or a replay's miss, is not.
                    match fault {
                        Fault::NotSent
                        | Fault::Lost
                        | Fault::Late
                        | Fault::BrokeOff
                        | Fault::TooLarge => {
                            watch.went_out(attempt, &Err(failed.clone()));
                        }
                        Fault::Past | Fault::BadToken | Fault::Unbuilt | Fault::Unrecorded => {
                            attempt.unsent();
                        }
                    }
                }
                // A credential no header can carry is no good either.
                if fault == Fault::BadToken {
                    self.credential_refused();
                }
                return Err(failed);
            }
        };
        let points = u32::from(answer.status != 304);
        self.shared.count(self.caller, self.port, pools, points);
        if let (Some(watch), Some(attempt)) = (&self.shared.watch, attempt) {
            // A ledger that cannot be written is said by the watch; the
            // answer stands.
            let _kept = watch.budget_seen(holder, pools[0], &answer.headers);
            watch.went_out(attempt, &outcome::of(&answer, asked, now));
        }
        // Whatever answer says its budget is spent is held, a 429 that
        // names no reset too, so the holder's next call sends nothing.
        let judged = outcome::of(&answer, asked, now);
        if let Err(Outcome::Spent { pool, until }) = judged {
            self.shared.hold(holder, pool, until.secs());
        } else if let Said::Last(until) = limit::said(&answer, asked.budget(), now) {
            self.shared.hold(holder, pools[0], until);
        }
        // A person's or a given credential GitHub no longer takes is
        // dropped, and the caller told once, on whichever port met it: a
        // handle made after it answers `SignedOut` with no request.
        if judged == Err(Outcome::SignedOut) {
            self.credential_refused();
        }
        Ok(answer)
    }

    /// The handle's person or given credential is no longer good: the
    /// keyring drops that very token, never one a sign-in held since.
    fn credential_refused(&self) {
        match &self.cred {
            Cred::Person(key, secret) => self.shared.keyring.refused(key, secret.expose()),
            Cred::Given(key, token, _) => {
                self.shared.keyring.refused(key, token.secret.expose());
            }
            _ => {}
        }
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
/// the code host, built to serve that realm alone, and holds the
/// blueprints of the issues realm too, named as its site; `links` says
/// which changes each ticket has.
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
    let code_host: Arc<dyn Site> = code_host;
    Ok(Setup::Split(Split {
        code_host: Arc::clone(&code_host),
        issues: code_host,
        tickets,
        links,
    }))
}
