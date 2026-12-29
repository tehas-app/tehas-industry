//! GitHub as industry asks it from the gateway road: the credential
//! calls, `app` and `mint`, on the vendored port whose answerer on a
//! host is the adapter host of the release the pin names. The direct
//! `gh` asks are gone: no program of provision reads a token signed in
//! on this machine.
//!
//! A tehas release is read as a stranger through the child host
//! (I-P17b): the pinned adapter program of the industry-host's own folder
//! is started for the repository, and the release is read over its peer
//! with no credential. No token travels, no row is opened, no gateway is
//! asked and the App's key is never read: the child has no key to lend,
//! so every answer it gives is a stranger's. The release repository is
//! public; a repository a stranger is not shown is private, and the run
//! that meets one ends with the line its kind names, with nothing made.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tehas_adapter_api::child::Child;
use tehas_adapter_api::credential::AdapterCredentials;
use tehas_adapter_api::site::{AdapterSite, Lender};
use tehas_adapter_api::sockets::Socket;
use tehas_adapter_api::words::Cause;
use tehas_ports::{
    ALL_MAX, Actor, AppFacts, AppMade, At, BlueprintWrites, Blueprints, Board, Caller, Client,
    CodeHost, CodeHostWrites, Colour, CommitId, CredentialHolder, Credentials, FileName, Got,
    Identity, Login, Mark, MarkName, MarkSpec, MeterRow, Minted, Named, Outcome, Passing, Realm,
    Refusal, Release, RepoName, Report, Reports, Scope, Secret, SetupCode, SignInCode, SignedIn,
    Site, SitePage, TagName, TicketWrites, Tickets, Token, Unread, WebLink,
};

use crate::create::Runner;
use crate::layout::Layout;
use crate::machines::HostName;

/// The user agent GitHub requires.
pub const AGENT: &str = "industry";

/// How long one pass of a host command may take: a release's download,
/// the longest, had fifteen minutes in 1.x.
pub const PASS: Duration = Duration::from_secs(15 * 60);

/// The kit word that says the factory's tehas loads the fifth line of
/// the adapter upstream's block beside its four; the login is the App's,
/// and the App's facts answer it here.
pub(crate) const LOGIN_WORD: &str = "adapter-upstream-login";

/// The permissions the gateway road needs of the App, each with its
/// level. The road refuses by name, before anything is made, when the
/// App's answer lacks one.
pub const ROAD_GRANTS: [(&str, &str); 3] = [
    ("contents", "write"),
    ("issues", "write"),
    ("pull_requests", "write"),
];

/// The scope the road's proof mints: the read of the moment, nothing
/// wider. A token that cannot be minted says the App may not act on the
/// project, and the command stops before it makes anything.
pub const ROAD_SCOPE: Scope = Scope::Read;

/// Why a call to the code host or the adapter host gave nothing: the words
/// a person is told, and, where the failure is one that passes by itself,
/// what was asked and the cause, so that [`FirstReads`] can ask again.
/// A spent budget, a fault of this host, and a refusal or a fault of a key
/// or a certificate that the adapter host names as one carry no such mark;
/// what it can only call an upstream error does (tehas-app/tehas-industry#3214).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Unanswered {
    said: String,
    passing: Option<(String, String)>,
}

impl Unanswered {
    /// The words with `f` over them, the mark kept.
    pub(crate) fn reworded(self, f: impl FnOnce(String) -> String) -> Unanswered {
        Unanswered {
            said: f(self.said),
            passing: self.passing,
        }
    }
}

impl Unanswered {
    /// Whether the gateway was busy, as it is for a minute after it gave a
    /// token of the same scope for the same repository.
    pub(crate) fn is_busy(&self) -> bool {
        let busy = Cause::Busy.to_string();
        self.passing.as_ref().is_some_and(|(_, why)| *why == busy)
    }

    #[cfg(test)]
    pub(crate) fn busy() -> Unanswered {
        Unanswered {
            said: "busy".to_owned(),
            passing: Some((String::new(), Cause::Busy.to_string())),
        }
    }
}

impl From<String> for Unanswered {
    /// A failure that asking again does not cure.
    fn from(said: String) -> Unanswered {
        Unanswered {
            said,
            passing: None,
        }
    }
}

impl From<Unanswered> for String {
    fn from(e: Unanswered) -> String {
        e.said
    }
}

impl std::fmt::Display for Unanswered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

/// How long [`crate::create::Runner::public`] asks for all its repositories.
pub const SHOWN_WITHIN: Duration = Duration::from_secs(20);

/// What `ask` answers for each of `repos`, one after the other, in `bound`
/// for all: one with no answer by then is unanswered. The asks run on a
/// thread of their own, which a slow one keeps past the bound.
pub fn shown_within(
    repos: &[String],
    bound: Duration,
    ask: impl Fn(&str) -> Result<bool, Unanswered> + Send + 'static,
) -> Vec<Result<bool, Unanswered>> {
    let until = Instant::now() + bound;
    let (tx, rx) = std::sync::mpsc::channel();
    let asked = repos.to_vec();
    std::thread::spawn(move || {
        for repo in asked {
            if Instant::now() >= until || tx.send(ask(&repo)).is_err() {
                return;
            }
        }
    });
    let left = || until.saturating_duration_since(Instant::now());
    let late = |_| Err(format!("no answer within {} s for all", bound.as_secs()).into());
    let answer = |_| rx.recv_timeout(left()).unwrap_or_else(late);
    repos.iter().map(answer).collect()
}

/// The waits before the second, third and fourth try of a command's first
/// reads: three minutes in all.
const FIRST_READ_WAITS: [Duration; 3] = [
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(90),
];

/// The tries of the reads a command makes before its first change on the
/// factory's machine. The reads share them, so that all the waits of one
/// command stay within [`FIRST_READ_WAITS`], however many of its reads fail.
pub struct FirstReads<'r, R: ?Sized> {
    runner: &'r R,
    waits: &'static [Duration],
    used: usize,
}

impl<'r, R: Runner + ?Sized> FirstReads<'r, R> {
    /// Those of a create, and of an upgrade before its bump and its drain.
    pub fn before_a_change(runner: &'r R) -> Self {
        FirstReads {
            runner,
            waits: &FIRST_READ_WAITS,
            used: 0,
        }
    }

    /// Each read asked once: for every other command, and for a read made
    /// after a change.
    pub fn once(runner: &'r R) -> Self {
        FirstReads {
            runner,
            waits: &[],
            used: 0,
        }
    }

    /// What `read` answers, asked again after a wait while its failure is
    /// one that passes and a try is left. Each wait is said on a line of its
    /// own before it begins, and an interrupt ends it: nothing is asked again
    /// then. The failure of the last try names its cause.
    pub(crate) fn ask<T>(
        &mut self,
        say: &mut dyn FnMut(&str),
        mut read: impl FnMut() -> Result<T, Unanswered>,
    ) -> Result<T, String> {
        let tries = self.waits.len() + 1;
        loop {
            let e = match read() {
                Ok(answer) => return Ok(answer),
                Err(e) => e,
            };
            let Some((what, cause)) = e.passing.filter(|_| tries > 1) else {
                return Err(e.said);
            };
            let Some(wait) = self.waits.get(self.used) else {
                return Err(format!(
                    "{} (the last of {tries} tries ended in: {cause}); the command can be run again",
                    e.said
                ));
            };
            self.used += 1;
            if !self.runner.interrupted() {
                say(&format!(
                    "{what}: {cause}; trying again in {}s ({} of {tries})",
                    wait.as_secs(),
                    self.used + 1
                ));
                self.runner.pause_or_stop(*wait);
            }
            if self.runner.interrupted() {
                return Err(format!(
                    "interrupted before: another try of {what}: {cause}"
                ));
            }
        }
    }
}

/// The credential port of a factory's row, with the cause its host names
/// beside a failed call.
pub trait RoadPort: Credentials {
    /// The cause the last call's end carried, as the host wrote it.
    fn cause(&self) -> Option<&str>;
}

impl RoadPort for AdapterCredentials {
    fn cause(&self) -> Option<&str> {
        AdapterCredentials::cause(self)
    }
}

/// A port that names no cause, as [`RoadPort`].
pub struct Causeless(pub Box<dyn Credentials>);

impl RoadPort for Causeless {
    fn cause(&self) -> Option<&str> {
        None
    }
}

impl Reports for Causeless {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.0.take_reports()
    }
}

impl Credentials for Causeless {
    fn app(&mut self) -> Got<AppFacts> {
        self.0.app()
    }

    fn is_group(&mut self, name: &Login) -> Got<bool> {
        self.0.is_group(name)
    }

    fn mint(&mut self, scope: Scope) -> Got<Minted> {
        self.0.mint(scope)
    }

    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn> {
        self.0.signed_in(code, back)
    }

    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade> {
        self.0.app_made(code)
    }
}

/// The cause of `o` when it passes by itself, for a call that goes straight
/// to the code host: it could not be reached, or it failed on its side. A
/// call that ran out of its time is not asked again: its own bound can be
/// longer than all the waits.
fn passes(o: &Outcome) -> Option<String> {
    matches!(
        o,
        Outcome::Unavailable {
            why: Passing::Unreachable | Passing::Server,
            ..
        }
    )
    .then(|| o.line().to_owned())
}

/// [`passes`] for a call over a factory's row, where `cause` is what its
/// host named beside `o`. The host ends a fault of its key or certificate
/// as it ends an upstream that is busy, so only the causes that pass count,
/// held to the host's own words. With none named, a site that could not be
/// reached is this host's own fault, such as a unit that is not running.
fn passes_on_road(o: &Outcome, cause: Option<&str>) -> Option<String> {
    let line = passes(o)?;
    match cause {
        Some(said) => [Cause::Busy, Cause::Supplier, Cause::Down, Cause::Other]
            .iter()
            .map(Cause::to_string)
            .find(|word| word == said),
        None => matches!(
            o,
            Outcome::Unavailable {
                why: Passing::Server,
                ..
            }
        )
        .then_some(line),
    }
}

/// The failure `o` of the call `what` over a factory's row: [`road_words`]
/// and whether it passes. A gateway that is busy has answered: neither it nor
/// the site is down.
fn road_failed(what: String, o: &Outcome, cause: Option<&str>) -> Unanswered {
    let mut failed = Unanswered {
        said: road_words(&what, o),
        passing: passes_on_road(o, cause).map(|cause| (what.clone(), cause)),
    };
    if failed.is_busy() {
        failed.said = format!("{what}: the gateway is busy; nothing was touched");
    }
    failed
}

/// The failure `o` of the read `what` as `by`: [`read_words`] and whether
/// it passes.
fn read_failed(what: &str, o: &Outcome, by: &Actor) -> Unanswered {
    Unanswered {
        said: read_words(what, o, by),
        passing: passes(o).map(|cause| (what.to_owned(), cause)),
    }
}

/// The operator's words for a refused credential call, from the kind of
/// the answer alone, never text of the site: down and spent take the
/// command's failure (exit 1), never the settings' 78.
pub(crate) fn road_words(what: &str, o: &Outcome) -> String {
    let why = match o {
        Outcome::Spent { until, .. } => {
            return format!(
                "{what}: the site's budget for this machine is spent until {}; nothing was touched, and ask again when it answers",
                utc(*until)
            );
        }
        Outcome::Unavailable { .. } => "the site is down or does not answer in time",
        Outcome::SignedOut => {
            "the site will not take the assertion of the adapter's app, or this machine's clock is off"
        }
        Outcome::Forbidden => "the adapter's app may not do what this road needs of it",
        Outcome::NotFound => "the site does not know it",
        Outcome::Unread(_) => "the site's answer could not be read whole",
        Outcome::Refused(Refusal::Unsupported) => {
            "the adapter host on this machine, or the gateway it asks, is too old for this call"
        }
        _ => "the site refused the call",
    };
    format!("{what}: {why}; nothing was touched")
}

/// The operator's words for a refused labels pass. The pass comes after
/// the machine was made or upgraded, so the road words' clause that
/// nothing was touched belongs to another moment: these name what stands
/// (the machine as the run left it) and the command that goes on (run the
/// command again, and the labels follow).
pub(crate) fn label_words(what: &str, o: &Outcome) -> String {
    let why = match o {
        Outcome::Spent { until, .. } => {
            return format!(
                "{what}: the site's budget for this machine is spent until {}; the machine stands as the run left it, and running the command again goes on with the labels",
                utc(*until)
            );
        }
        Outcome::Unavailable { .. } => "the host of the row is down or does not answer in time",
        Outcome::SignedOut => {
            "the site will not take the assertion of the adapter's app, or this machine's clock is off"
        }
        Outcome::Forbidden => "the adapter's app may not make the labels of this repository",
        Outcome::NotFound => "the site does not know it",
        Outcome::Unread(_) => "the site's answer could not be read whole",
        _ => "the site refused the call",
    };
    format!(
        "{what}: {why}; the machine stands as the run left it, and running the command again goes on with the labels"
    )
}

/// The words for an outcome that stopped a read of a release or a source
/// as `by`: the port's own line, but for a spent budget, which names
/// whose budget it is and until when, since the port's line says only
/// "until later". A read without a token, as a stranger, draws on the
/// code host's budget for this host's address, which every program
/// there shares; a read with the files token on the budget of the
/// adapter's app. A read changes nothing, so the command that stopped on
/// it can be run again from then on (tehas-app/tehas-industry#3198).
pub(crate) fn read_words(what: &str, o: &Outcome, by: &Actor) -> String {
    match o {
        Outcome::Spent { until, .. } => {
            let whose = match by {
                Actor::Anonymous => {
                    "the code host's budget for reads without a token from this host's address, which every program on the address shares,"
                }
                _ => "the budget of the adapter's app for these reads",
            };
            format!(
                "{what}: {whose} is spent until {}: the read changed nothing, and the command can be run again then",
                utc(*until)
            )
        }
        o => format!("{what}: {}", o.line()),
    }
}

/// `at` as a person reads it, in UTC; the seconds themselves when they
/// name no time this calendar holds.
fn utc(at: At) -> String {
    match chrono::DateTime::from_timestamp(at.secs(), 0) {
        Some(t) => t.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        None => format!("{} seconds after 1970", at.secs()),
    }
}

/// The facts of the App the road acts as, through the runner's port; the
/// pinned host signs from its own holder, so no program of provision
/// opens the App key. Err names the kind of the refusal.
pub fn app_facts<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<AppFacts, Unanswered> {
    let mut port = r.road_port(repo)?;
    port.app().map_err(|o| {
        let what = format!("the adapter's app of the gateway road on {repo}");
        road_failed(what, &o, port.cause())
    })
}

/// Whether `key`, which the factory `f` is about to be given with the App
/// `id`, gets a token for its repository: the factory's own `tehas update`
/// asks for one with that key before it moves anything. Asked over a child
/// host ([`crate::create::Runner::app_port`]) that signs with that very key,
/// and not over the factory's row, which is the road through the gateway.
/// The token is used for nothing.
pub(crate) fn key_gets_a_token<R: Runner + ?Sized>(
    r: &R,
    f: &settings::Factory,
    id: u64,
    key: &str,
) -> Result<(), Unanswered> {
    let proof = Proof::default();
    proof.sign(id, key)?;
    r.app_port(&Layout::system(), &f.repo, &proof)?
        .mint(ROAD_SCOPE)
        .map(drop)
        .map_err(|o| {
            let what = format!("a token of the adapter's app for {}", f.repo);
            Unanswered {
                said: road_words(&what, &o),
                passing: passes(&o).map(|cause| (what, cause)),
            }
        })
}

/// The login of industry's App, the millwright a factory with an App of
/// its own trusts: the App's own account, as the built-in client's direct
/// ask answered it. The port of `repo` answers its App's facts and signs
/// from its own holder; no program of provision opens the App key. A
/// refusal names the kind of the answer, and nothing is touched.
pub fn industry_login<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<String, Unanswered> {
    let mut port = r.road_port(repo).map_err(rowless_words)?;
    port.app()
        .map(|facts| facts.account.login.as_str().to_owned())
        .map_err(|o| road_failed(format!("the adapter's app of {repo}"), &o, port.cause()))
}

/// Whether `key`, the key the secrets of the factory `f` hold, is the key of
/// the app of its own that `f` names: the site is asked who it is as that
/// app, signed with that key, over a child host
/// ([`crate::create::Runner::app_port`]), since no row speaks for such an
/// app. The slug matters as much as the ID, for the workshop knows the
/// factory's pull requests by it. Err, with nothing touched: the key is of
/// another app, which is named where the site says which one; or the question
/// got no answer, which says nothing of the key and stops the run too
/// (AGENTS.md rule 2). Nothing is asked for a factory with no app of its own.
pub(crate) fn key_is_of_its_app<R: Runner + ?Sized>(
    r: &R,
    f: &settings::Factory,
    key: &str,
) -> Result<(), Unanswered> {
    let Some(own) = &f.app else {
        return Ok(());
    };
    let (name, login, id) = (&f.name, own.login(), own.app_id);
    let unasked = |why: &str| {
        format!(
            "{name}: the site could not be asked whether the key in its secrets is of the app \
             its factory.toml names, {login} (ID {id}): {why}; nothing was touched"
        )
    };
    let proof = Proof::default();
    proof.sign(id, key).map_err(|e| unasked(&e))?;
    let mut port = r
        .app_port(&Layout::system(), &f.repo, &proof)
        .map_err(|e| unasked(&e))?;
    match port.app() {
        Ok(facts) if facts.account.login.as_str() == login => Ok(()),
        Ok(facts) => Err(format!(
            "{name}: the key in its secrets is of the app {}, and its factory.toml names {login} \
             (ID {id}): put the slug and the key of one app; nothing was touched",
            facts.account.login.as_str()
        )
        .into()),
        // The site answers so for a key that is not one of the ID's, and
        // does not say whose it is.
        Err(Outcome::SignedOut) => Err(format!(
            "{name}: the site does not take the key in its secrets as a key of the app its \
             factory.toml names, {login} (ID {id}): the key is of another app or was deleted \
             there, or this machine's clock is off. Put the ID, the slug and the key of one app; \
             nothing was touched"
        )
        .into()),
        Err(Outcome::NotFound) => Err(format!(
            "{name}: the site knows no app of the ID its factory.toml names, {login} (ID {id}): \
             put the ID, the slug and the key of one app; nothing was touched"
        )
        .into()),
        Err(o) => Err(Unanswered {
            said: unasked(o.line()),
            passing: passes(&o).map(|cause| (format!("the app {login} of {name}"), cause)),
        }),
    }
}

/// The minting's words when no row speaks for the repository: the row and
/// its units are what `init --units-only` writes, so the refusal names that
/// command. Any other refusal of the credential port is said as it came.
fn rowless_words(e: String) -> String {
    match e.strip_prefix(port_site::sites::UNITS) {
        Some(rest) => format!(
            "{rest}. Make the row and the units stand with sudo industry init --units-only, then run the command again"
        ),
        None => e,
    }
}

/// A token of the App for `repo` alone, under `scope` alone. The answer
/// carries the project's own id; provision records it nowhere. A port with
/// no row for the repository is refused by [`rowless_words`].
pub fn mint_of<R: Runner + ?Sized>(r: &R, repo: &str, scope: Scope) -> Result<Minted, Unanswered> {
    let mut port = r.road_port(repo).map_err(rowless_words)?;
    port.mint(scope)
        .map_err(|o| mint_failed(repo, &o, port.cause()))
}

/// The failure `o` of a mint for `repo`, with the `cause` its host named.
fn mint_failed(repo: &str, o: &Outcome, cause: Option<&str>) -> Unanswered {
    road_failed(format!("a token of the adapter's app for {repo}"), o, cause)
}

/// What a person does where the App `login` is not on `repo`.
fn not_installed(login: &str, repo: &str) -> String {
    let slug = login.strip_suffix("[bot]").unwrap_or(login);
    format!(
        "the adapter's app {login} is not installed on {repo}: install it at https://github.com/settings/apps/{slug}/installations, then run the command again"
    )
}

/// The road's two calls, asked before the first write anywhere and
/// before any drain: the App's facts, then one token as the proof. Ok:
/// the App's login, the fifth line. Err says why nothing was made. The
/// labelers' names are not asked of the road: no call ever asked who
/// sets a label.
pub fn road_gate<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<String, Unanswered> {
    let facts = app_facts(r, repo)?;
    let login = facts.account.login.as_str();
    if !facts.here {
        return Err(not_installed(login, repo).into());
    }
    let need = ROAD_GRANTS
        .iter()
        .map(|(perm, level)| format!("{perm} ({level})"))
        .collect::<Vec<_>>()
        .join(", ");
    let lacked: Vec<String> = ROAD_GRANTS
        .iter()
        .filter(|(need, level)| {
            !facts
                .grants
                .iter()
                .any(|(grant, at)| grant == need && at == level)
        })
        .map(|(perm, level)| format!("{perm} ({level})"))
        .collect();
    if !lacked.is_empty() {
        return Err(format!(
            "the adapter's app {login} lacks {} of {repo}: the road needs {}; nothing was made",
            lacked.join(", "),
            need
        )
        .into());
    }
    // One token of the read scope, used for nothing and gone with this
    // answer: where it cannot be minted the App may not act here.
    // The mint is asked here, not through `mint_of`: the create reads
    // the port's `units: ` prefix, so this way out keeps it whole.
    let mut port = r.road_port(repo)?;
    if let Err(o) = port.mint(ROAD_SCOPE) {
        let mut failed = mint_failed(repo, &o, port.cause());
        // The gateway refuses by this cause too where the settings it has
        // read give the host no work in `repo`.
        if port.cause() == Some(Cause::NotAllowed.to_string().as_str()) {
            failed.said += &format!(
                ". If {repo} was only just added to the settings, run the command again in ten seconds; \
                 if it ends so again, journalctl -u industry-gateway says whether the gateway can read the settings"
            );
        }
        return Err(failed);
    }
    Ok(login.to_owned())
}

// --- The release reader: the stranger's pass over the child host -------------

/// The program of the pinned adapter release, by its name in the pinned
/// folder, where the release's other members stand beside it.
const PROGRAM: &str = "tehas-adapter";

/// Who lays the adapter's files, said where they do not stand whole.
const LAID_BY: &str = "the installer of this release lays the adapter's files: run sudo industry init --units-only, or install the release again where that does not lay them, then run the command again";

/// The account a root caller falls back to when this host does not
/// stand the industry account: the child only needs to not be root.
const NOBODY: &str = "nobody";

/// The host's own account file: both child accounts are read from it.
const ACCOUNT_FILE: &str = "/etc/passwd";

/// The most bytes a release file or a tarball may be. It is held in
/// memory whole before it is written, so this is also what it may cost.
const DOWNLOAD_MAX: u64 = 1 << 30;

/// The tail of the pinned member that carries the route table, by the
/// name the pin gives it once the release's shelf is taken off.
const TABLE_TAIL: &str = "dist/routes.json";

/// The pin the pinned folder is held to, so the laws can name a folder
/// of their own without reaching into the module that reads the pin.
pub use crate::adapter::Pin;

/// The origin hosts of the pinned adapter's own table, read from the
/// pinned route table, which stands in the folder whose members were
/// just hashed, never from a list written by hand; a table that does
/// not read is named here, before any child stands. The host looks up
/// no name of itself: the caller brings the addresses with each call,
/// and every origin of the table goes with every call, since a hop may
/// lead to a file host of the entry.
fn table_hosts(dir: &Path, pin: &crate::adapter::Pin) -> Result<Vec<String>, String> {
    let member = pin
        .files
        .keys()
        .find(|name| name.ends_with(TABLE_TAIL))
        .ok_or("the pin names no route table")?;
    let bytes = std::fs::read(dir.join(member))
        .map_err(|e| format!("the pinned route table of {member}: {e}"))?;
    let table: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("the pinned route table does not read: {e}"))?;
    let rows = table
        .get("origins")
        .and_then(|o| o.as_array())
        .ok_or("the pinned route table names no origins")?;
    let mut hosts: Vec<String> = Vec::new();
    for row in rows {
        let host = row
            .get("host")
            .and_then(|h| h.as_str())
            .ok_or_else(|| "a row of the pinned route table names no host".to_string())?;
        if !hosts.iter().any(|h| h == host) {
            hosts.push(host.to_owned());
        }
    }
    if hosts.is_empty() {
        return Err("the pinned route table carries no origin host".to_owned());
    }
    Ok(hosts)
}

/// The lender the stranger's open hands the child: it lends nothing,
/// and it names the addresses of the pinned table.
pub fn stranger_lender(dir: &Path, pin: &crate::adapter::Pin) -> Result<Arc<dyn Lender>, String> {
    // The lender of the direct path over no lender: nothing to lend, so
    // every answer the child gives stays a stranger's, and the hosts
    // are what each call dials by.
    Ok(tehas_adapter_api::direct::direct(
        table_hosts(dir, pin)?,
        None,
    ))
}

/// The one App token the lender of the lent read lends, with nothing
/// else: minted for the repository alone under the `files` scope alone,
/// it goes with every call of the child as the proof the code host
/// asks for. It prints as its kind says, never as itself.
struct Lent {
    token: Token,
}

impl Lender for Lent {
    fn lend(&self) -> Option<Token> {
        Some(self.token.clone())
    }

    fn scope(&self) -> Option<Scope> {
        Some(Scope::Files)
    }
}

/// The lender of the lent read: the same addresses of the pinned table,
/// and one token beside them.
fn lent_lender(
    dir: &Path,
    pin: &crate::adapter::Pin,
    token: Token,
) -> Result<Arc<dyn Lender>, String> {
    Ok(tehas_adapter_api::direct::direct(
        table_hosts(dir, pin)?,
        Some(Arc::new(Lent { token })),
    ))
}

/// The uid and gid of the account `name`, from the text of the host's
/// own account file: the line whose first field is the whole name, its
/// third and fourth fields, both numbers. No answer is no account: the
/// name is never taken on faith, and a uid of 0 or a gid of 0 is no
/// account to hand out: the child must not stand as root's group either.
/// Both accounts asked of here, the industry account and `nobody`,
/// are local ones, so the file holds the whole answer and no program
/// runs for it. The caller reads the text; the choice is pure.
fn account_from(passwd: &str, name: &str) -> Option<(u32, u32)> {
    let line = passwd
        .lines()
        .find(|line| line.split(':').next() == Some(name))?;
    let fields: Vec<&str> = line.split(':').collect();
    let uid = fields.get(2)?.parse().ok()?;
    if uid == 0 {
        return None;
    }
    let gid = fields.get(3)?.parse().ok()?;
    if gid == 0 {
        return None;
    }
    Some((uid, gid))
}

/// The text of this host's own account file, None where it does not read.
pub(crate) fn accounts() -> Option<String> {
    accounts_at(Path::new(ACCOUNT_FILE))
}

/// The text of the account file at `path`. A byte that is not UTF-8, in
/// the full name of some account, takes no other account's line with it.
fn accounts_at(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The uid of the user `industry` in `accounts`, the text of a host's
/// account file, whom a read as root takes a factory's client files from
/// beside root itself. None where no such account stands and where the
/// account is root's by its uid or its group: the read takes root's files
/// alone then.
pub(crate) fn industry_uid(accounts: &str) -> Option<u32> {
    account_from(accounts, crate::layout::USER).map(|(uid, _)| uid)
}

/// The account to start the adapter child as, chosen before it stands.
/// The child refuses uid 0, so a caller that is root hands it an
/// account of its own: the industry account where this host stands it,
/// else `nobody`, and a root caller with neither gets one clear line
/// before anything is made. A caller that is not root hands None and
/// asks nothing of either account: the child runs as the caller. `me`
/// is this process's effective uid, None where the machine does not
/// say it, and the root rule then answers: the stricter way.
pub(crate) fn child_account_from(
    me: Option<u32>,
    industry: impl FnOnce() -> Option<(u32, u32)>,
    nobody: impl FnOnce() -> Option<(u32, u32)>,
) -> Result<Option<(u32, u32)>, String> {
    if me.is_some_and(|who| who != 0) {
        return Ok(None);
    }
    if let Some(who) = industry() {
        return Ok(Some(who));
    }
    if let Some(who) = nobody() {
        return Ok(Some(who));
    }
    Err(format!(
        "this process runs as root, and this host stands neither the `{}` account nor a `{NOBODY}` account in `{ACCOUNT_FILE}` to start the adapter child as: provision the `{}` account, or run the command as it",
        crate::layout::USER,
        crate::layout::USER
    ))
}

/// The site the release of `repo` is read through, as production makes
/// it: the child host of the adapter release the pin names, started for
/// that one repository, its peer handed over once. Fail-closed (AGENTS.md
/// rule 2): the program folder must hold exactly the pinned members,
/// each hashed where it will run, before any child starts; a folder that
/// does not is named and no child stands. The child is started with no
/// key to lend, so every read it answers is a stranger's, and it is
/// opened with the lender that names the origins of the pinned table,
/// which is read before the child stands: a table that does not read
/// starts no child. The child refuses uid 0, so a caller that is root
/// hands it an account of its own, per [`child_account_from`].
pub fn stranger_site(l: &Layout, repo: &str) -> Result<Arc<dyn Site>, String> {
    child_site(l, repo, stranger_lender)
}

/// [`stranger_site`] over the child host of the lent read: the one App
/// token of `repo` under the `files` scope alone stands beside the
/// table's addresses, so the child answers what a stranger is not shown.
pub fn lent_site(l: &Layout, repo: &str, token: Token) -> Result<Arc<dyn Site>, String> {
    child_site(l, repo, |dir, pin| lent_lender(dir, pin, token.clone()))
}

/// The site a file of `repo` is read through, as production makes it:
/// the reader asks first, and the answer names which eye served. Where
/// a stranger is shown the repository the stranger's child answers and
/// no token is minted; where it is hidden, one token of the App of
/// `files` is minted for that repository alone and the child of the
/// lent read stands. The answer alone decides the actor of every later
/// call made on the site, per [`files_actor`]: the lent child is asked
/// only with the eye that holds the token, and a refusal of it is never
/// followed by a try as a stranger.
pub fn files_site_eyes<R: Runner + ?Sized>(
    r: &R,
    l: &Layout,
    repo: &str,
) -> Result<(Arc<dyn Site>, bool), Unanswered> {
    files_site_with(
        repo,
        || stranger_site(l, repo),
        |site| shown_to_stranger(site, repo),
        || files_token(r, repo),
        |token| lent_site(l, repo, token),
    )
}

/// The token that reads the files of `repo`, when a stranger is not shown
/// them; None for a repository that anybody may read, where nothing is
/// minted.
pub(crate) fn hidden_files<R: Runner + ?Sized>(
    r: &R,
    l: &Layout,
    repo: &str,
) -> Result<Option<Token>, Unanswered> {
    if shown_to_stranger(&stranger_site(l, repo)?, repo)? {
        Ok(None)
    } else {
        files_token(r, repo).map(Some)
    }
}

/// The token that reads the files of `repo` and of no other, minted over the
/// host's row of it. An answer for another project or another scope is not
/// used: the child would carry it to a repository it is not for.
fn files_token<R: Runner + ?Sized>(r: &R, repo: &str) -> Result<Token, Unanswered> {
    let minted =
        mint_of(r, repo, Scope::Files).map_err(|e| {
            // The gateway's word for a failed mint does not say why. Its
            // App's facts do, where the App is not on the repository.
            if !e.is_busy()
                && let Ok(facts) = app_facts(r, repo)
                && !facts.here
            {
                return not_installed(facts.account.login.as_str(), repo).into();
            }
            e.reworded(|e| format!(
            "{e}. A repository that is not public is read as the adapter's app of industry, \
             which must be installed on it, and the gateway gives its token while the settings \
             pulled on this host load and name it (journalctl -u industry-gateway says where they \
             do not). It gives one a minute for each repository: where another command asked for \
             this one less than a minute ago, run this again after the minute"
        ))
        })?;
    if minted.scope != Scope::Files || !minted.project.as_str().eq_ignore_ascii_case(repo) {
        return Err(format!(
            "the token asked to read its files came for {} with the scope {:?}, and is not used",
            minted.project.as_str(),
            minted.scope
        )
        .into());
    }
    Ok(minted.token)
}

/// The actor every call on the site of the asking must be made as: the
/// eye that answered alone decides it. The stranger's child is asked
/// as `Actor::Anonymous`, the lent child as `Actor::Ours(Scope::Files)`,
/// the one handle of the token it holds; no site is ever asked as the
/// other eye.
pub fn files_actor(shown: bool) -> Actor {
    if shown {
        Actor::Anonymous
    } else {
        Actor::Ours(Scope::Files)
    }
}

/// [`files_site_eyes`] over seams, so the laws drive the asking without a
/// child: the stranger's open, the asking of it, the minting of the one
/// token and the lent open. A shown repository mints nothing; a hidden
/// one opens a child only after a token stands in hand; a refusal of the
/// asking ends the open with the stranger's child and no minting. The
/// answer names which eye served.
fn files_site_with(
    repo: &str,
    stranger: impl Fn() -> Result<Arc<dyn Site>, String>,
    shown: impl Fn(&Arc<dyn Site>) -> Result<bool, Unanswered>,
    mint: impl FnOnce() -> Result<Token, Unanswered>,
    lent: impl FnOnce(Token) -> Result<Arc<dyn Site>, String>,
) -> Result<(Arc<dyn Site>, bool), Unanswered> {
    let what = format!("the files of {repo}");
    let site = stranger().map_err(|e| format!("{what}: {e}"))?;
    match shown(&site) {
        Ok(true) => return Ok((site, true)),
        Ok(false) => {}
        Err(e) => return Err(e.reworded(|e| format!("{what}: {e}"))),
    }
    // The stranger's child ends with this last view of it: a repository
    // hidden from a stranger is read by a child that holds a proof,
    // never by one that does not.
    drop(site);
    let token = mint().map_err(|e| e.reworded(|e| format!("{what}: {e}")))?;
    lent(token)
        .map(|site| (site, false))
        .map_err(|e| format!("{what}: {e}").into())
}

/// The site over the child host of [`start_child`], with `lender`
/// beside it: what the stranger's and the lent read share.
fn child_site(
    l: &Layout,
    repo: &str,
    lender: impl FnOnce(&Path, &Pin) -> Result<Arc<dyn Lender>, String>,
) -> Result<Arc<dyn Site>, String> {
    let pin = crate::adapter::parse_pin(crate::adapter::ADAPTER_PIN)?;
    let (child, lender, what) = start_child(l, &pin, repo, lender)?;
    let site = child
        .site(Ok(None), Some(lender), None)
        .map_err(|d| format!("{what}: {}", d.why))?;
    Ok(Arc::new(HeldChild {
        keep: Arc::new(Mutex::new(child)),
        site,
    }))
}

/// The child host of the adapter release `pin` names, started for
/// `repo` alone, the lender its calls go with, and what to call it: the
/// one place the open lives, so the two reads and the App's own calls
/// share every step of it, the pin and the account rule first.
fn start_child(
    l: &Layout,
    pin: &Pin,
    repo: &str,
    lender: impl FnOnce(&Path, &Pin) -> Result<Arc<dyn Lender>, String>,
) -> Result<(Child, Arc<dyn Lender>, String), String> {
    let dir = l.root.join("usr/local/lib/industry/adapter").join(&pin.tag);
    holds_pinned(&dir, pin).map_err(|e| format!("{e}; {LAID_BY}"))?;
    // Read before the child stands: a table that does not read ends the
    // open, named, with no child started.
    let lender = lender(&dir, pin)?;
    let project = RepoName::new(repo).map_err(|_| format!("{repo:?} is not a repository"))?;
    let what = format!("the adapter child of {}", pin.tag);
    // The account is chosen before the child stands, not after it dies:
    // a root caller with no account to hand ends here, by one clear
    // line, with nothing made. The account file is read only where the
    // answer can change the choice.
    let as_user = child_account_from(
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .as_deref()
            .and_then(crate::layout::effective_uid),
        || account_from(&accounts()?, crate::layout::USER),
        || account_from(&accounts()?, NOBODY),
    )?;
    let child = Child::start(&dir.join(PROGRAM), Socket::Console, &project, as_user)
        .map_err(|d| format!("{what}: {}", d.why))?;
    Ok((child, lender, what))
}

/// The time, and a wait, so the tests need not sleep.
pub trait Clock {
    fn now(&mut self) -> u64;
    fn sleep(&mut self, d: Duration);
}

/// How often a wait asks, and for how long.
#[derive(Clone, Copy, Debug)]
pub struct Wait {
    pub every: Duration,
    pub within: Duration,
}

/// What a wait for an App's installation ended with.
#[derive(Debug)]
pub enum Installed {
    /// The accounts it is on.
    On(Vec<Login>),
    /// The time went by. The site's last answer, where that was one of the
    /// refusals that may pass.
    NotYet(Option<Outcome>),
    /// An answer that asking again does not cure.
    Refused(Outcome),
}

/// Ask `port` until the App is installed somewhere, as `wait` bounds it: at
/// once, then after each pause, `sign` renewing the proof before each new
/// question. `begun` is told once, when the first answer is not yet. The
/// site's limit on questions with no credential comes back as any of the
/// refusals that may pass, so none of them ends the wait.
pub fn installed<E>(
    port: &mut dyn Credentials,
    wait: Wait,
    clock: &mut impl Clock,
    begun: impl FnOnce(),
    mut sign: impl FnMut() -> Result<(), E>,
) -> Result<Installed, E> {
    let mut begun = Some(begun);
    let mut since = None;
    loop {
        let passing = match port.app() {
            Ok(facts) if !facts.on.is_empty() => return Ok(Installed::On(facts.on)),
            // The site may not know an app it made a moment ago.
            Ok(_) | Err(Outcome::NotFound) => None,
            // An outage may answer with a page of its own, which does not read.
            Err(
                o @ (Outcome::Forbidden
                | Outcome::Spent { .. }
                | Outcome::Unavailable { .. }
                | Outcome::Unread(_)),
            ) => Some(o),
            Err(o) => return Ok(Installed::Refused(o)),
        };
        let now = clock.now();
        if let Some(begun) = begun.take() {
            begun();
        }
        let since = *since.get_or_insert(now);
        if now.saturating_sub(since) >= wait.within.as_secs() {
            return Ok(Installed::NotYet(passing));
        }
        clock.sleep(wait.every);
        sign()?;
    }
}

/// The vetted entry of the release: what the rows, the pages a person is
/// sent to and the credential calls read of it.
pub fn vetted_entry() -> Result<port_site::entry::Adapter, String> {
    port_site::entry::adapter(
        port_site::entry::SHIPPED_LIST,
        port_site::entry::SHIPPED_PIN,
        port_site::entry::SHIPPED_WORLD,
    )
}

/// A host that `entry` lets a request reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryHost {
    pub name: HostName,
    /// No factory works without it: a credential rides there, or git clones
    /// from it. The others serve files.
    pub needed: bool,
}

/// The hosts of `entry`, in its order. One whose name is no host's name is
/// refused, and then no host is given.
pub fn code_hosts(entry: &port_site::entry::Adapter) -> Result<Vec<EntryHost>, String> {
    let git = entry.git_origin().map(|(host, _)| host);
    let host = |o: &port_site::entry::Origin| {
        let name = o.host.to_lowercase();
        Ok(EntryHost {
            needed: o.credential || git == Some(name.as_str()),
            name: HostName::new(&name).map_err(|e| format!("{}: {e}", entry.name))?,
        })
    };
    entry.origins.iter().map(host).collect()
}

/// The App's assertion for the calls of [`child_credentials`]: what the
/// child asks its caller for, since it holds no key itself. Empty until
/// [`Proof::sign`], and the calls that need the App then go unsent. The
/// key signs and is let go: what is held here is the signed word alone,
/// which is good for nine minutes.
#[derive(Clone, Default)]
pub struct Proof(Arc<Mutex<Option<Token>>>);

impl Proof {
    /// Sign as the App of `id` with `key`, the base64 of its `.pem`, now.
    /// The claims are those of the gateway's own holder: a minute behind,
    /// nine ahead, under the site's limit of ten. An error never shows a
    /// byte of the key.
    pub fn sign(&self, id: u64, key: &str) -> Result<(), String> {
        use base64::Engine as _;
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let pair = crate::create::key_pair(&crate::create::pem_of_base64(key)?)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "this machine's clock stands before 1970".to_owned())?
            .as_secs() as i64;
        let claims = format!(r#"{{"iat":{},"exp":{},"iss":"{id}"}}"#, now - 60, now + 540);
        let signed = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT"}"#),
            URL_SAFE_NO_PAD.encode(claims)
        );
        let mut mark = vec![0; pair.public().modulus_len()];
        pair.sign(
            &ring::signature::RSA_PKCS1_SHA256,
            &ring::rand::SystemRandom::new(),
            signed.as_bytes(),
            &mut mark,
        )
        .map_err(|_| "the app's private key could not sign".to_owned())?;
        let word = Secret::new(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(mark)));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Token::new(word, At::new(now + 540)));
        Ok(())
    }
}

impl CredentialHolder for Proof {
    fn assertion(&self) -> Option<Token> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn client(&self) -> Option<Client> {
        None
    }
}

/// The App's own calls for `repo` over a child host of the pinned
/// release, for the App's setup and its check: a new App has no row yet,
/// and the rows name neither every repository the App must reach nor a
/// factory's own App. The child is the one of the two reads, by the same
/// pin and the same account, never root; it lends no token, and where
/// the site asks who the App is, `proof` answers. It ends with the port.
pub fn child_credentials(
    l: &Layout,
    repo: &str,
    proof: &Proof,
) -> Result<Box<dyn Credentials>, String> {
    let pin = crate::adapter::parse_pin(crate::adapter::ADAPTER_PIN)?;
    child_credentials_of(l, &pin, repo, Arc::new(proof.clone()), stranger_lender)
}

/// [`child_credentials`] of the release `pin` names, with `holder` answering
/// for the App and `lender` naming the addresses the child may reach: a law
/// gives files of its own, and no address, so that nothing leaves the machine.
pub fn child_credentials_of(
    l: &Layout,
    pin: &Pin,
    repo: &str,
    holder: Arc<dyn CredentialHolder>,
    lender: impl FnOnce(&Path, &Pin) -> Result<Arc<dyn Lender>, String>,
) -> Result<Box<dyn Credentials>, String> {
    let (child, lender, what) = start_child(l, pin, repo, lender)?;
    let project = RepoName::new(repo).map_err(|_| format!("{what}: {repo:?}"))?;
    let folder = child.dir().join(child.folder());
    serves_credentials(&folder, &project, &pin.tag)?;
    Ok(Box::new(HeldPort {
        port: AdapterCredentials::new(&folder, Socket::Console, lender, Some(holder)),
        _child: child,
    }))
}

/// Whether the child in `folder` answers the App's calls at all, asked
/// before anything rests on it: a call that names its project is one that a
/// child refuses as invalid with nothing sent, and a child of a release that
/// does not serve these calls forbids them all. Later that word could not be
/// told from the site's own.
fn serves_credentials(folder: &Path, project: &RepoName, tag: &str) -> Result<(), String> {
    let no_address = tehas_adapter_api::direct::direct(Vec::new(), None);
    let port = AdapterCredentials::new(folder, Socket::Console, no_address, None);
    match port.of(project).app() {
        Err(Outcome::Forbidden) => Err(format!(
            "the adapter host of tehas {tag}, which this release of industry carries, is too old: \
             it does not answer for the app. Upgrade industry to a release that carries a newer \
             one (sudo industry upgrade), then run the command again"
        )),
        Err(o @ Outcome::Unavailable { .. }) => Err(format!(
            "the adapter host of tehas {tag} does not answer for {}: {}",
            project.as_str(),
            o.line()
        )),
        _ => Ok(()),
    }
}

/// The credential port of a started child with the child beside it.
struct HeldPort {
    port: AdapterCredentials,
    _child: Child,
}

impl Reports for HeldPort {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.port.take_reports()
    }
}

impl Credentials for HeldPort {
    fn app(&mut self) -> Got<AppFacts> {
        self.port.app()
    }

    fn is_group(&mut self, name: &Login) -> Got<bool> {
        self.port.is_group(name)
    }

    fn mint(&mut self, scope: Scope) -> Got<Minted> {
        self.port.mint(scope)
    }

    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn> {
        self.port.signed_in(code, back)
    }

    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade> {
        self.port.app_made(code)
    }
}

/// The site of a started child with the child held beside it: the last
/// holder of `keep` ends the child, and every view of this site holds a
/// holder of its own, so a child answers for as long as any pass reads
/// through it. A child hands its peer once; this is the one peer.
struct HeldChild {
    /// The child, parked behind a lock and never asked for again: its
    /// drop ends the child, and the shared count keeps it alive for
    /// every view of the site.
    keep: Arc<Mutex<Child>>,
    site: AdapterSite,
}

impl Site for HeldChild {
    fn realms(&self) -> &[Realm] {
        self.site.realms()
    }

    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.site.tickets(by, caller)
    }

    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.site.ticket_writes(by, caller)
    }

    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.site.blueprints(by, caller)
    }

    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.site.blueprint_writes(by, caller)
    }

    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.site.code_host(by, caller)
    }

    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.site.code_host_writes(by, caller)
    }

    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.site.identity(by, caller)
    }

    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.site.board(by, caller)
    }

    fn meter(&self) -> Vec<MeterRow> {
        self.site.meter()
    }

    fn mark_name(&self, mark: &Mark) -> String {
        self.site.mark_name(mark)
    }

    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.site.read_names(text)
    }

    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.site.read_page(page)
    }

    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(Bounded {
            keep: Arc::clone(&self.keep),
            view: self.site.until(until),
        })
    }
}

/// A view of the child's site with a deadline, as [`Site::until`] makes
/// it. It holds a holder of the child of its own, so the child answers
/// every view of itself for as long as any is read.
struct Bounded {
    /// A holder of the child, parked and never asked for: its presence
    /// alone keeps the child standing while this view reads through it.
    keep: Arc<Mutex<Child>>,
    view: Arc<dyn Site>,
}

impl Site for Bounded {
    fn realms(&self) -> &[Realm] {
        self.view.realms()
    }

    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.view.tickets(by, caller)
    }

    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.view.ticket_writes(by, caller)
    }

    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.view.blueprints(by, caller)
    }

    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.view.blueprint_writes(by, caller)
    }

    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.view.code_host(by, caller)
    }

    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.view.code_host_writes(by, caller)
    }

    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.view.identity(by, caller)
    }

    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.view.board(by, caller)
    }

    fn meter(&self) -> Vec<MeterRow> {
        self.view.meter()
    }

    fn mark_name(&self, mark: &Mark) -> String {
        self.view.mark_name(mark)
    }

    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.view.read_names(text)
    }

    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.view.read_page(page)
    }

    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(Bounded {
            keep: Arc::clone(&self.keep),
            view: self.view.until(until),
        })
    }
}

/// The view's end for a pass made now: [`PASS`] seconds after this
/// machine's clock. A clock that cannot say names a bound already passed:
/// the pass then answers nothing, which is the side to fail on.
fn deadline() -> At {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    At::new(now + PASS.as_secs() as i64)
}

/// One pass of the reader over the child's site as `by`, `run` given its
/// handles: the outcome it fails with said after `what`, in our words
/// ([`read_words`]). The handles are made from the site's view that stops
/// at [`deadline`], so the whole pass carries its own bound.
fn pass<T>(
    site: &Arc<dyn Site>,
    by: &Actor,
    what: &str,
    run: impl FnOnce(&port_site::pass::Handles) -> Got<T> + Send + 'static,
) -> Result<T, Unanswered>
where
    T: Send + 'static,
{
    let bounded = Arc::clone(site);
    port_site::pass::on_own_runtime(
        move || Ok(Arc::clone(&bounded).until(deadline())),
        port_site::callers::HOST,
        run,
    )
    .map_err(|e| format!("{what}: {e}"))?
    .map_err(|o| read_failed(what, &o, by))
}

fn tag_of(tag: &str) -> Result<TagName, String> {
    TagName::new(tag).map_err(|_| format!("{tag:?} is not a tag"))
}

/// Whether the child's site shows `repo` to a stranger: `CodeHost::facts`
/// as `Actor::Anonymous`, with no credential, so it sees no more than a
/// stranger does. A repository the stranger is not shown even is answered
/// as unknown: that refusal is the private answer. Any other refusal
/// stands as itself.
pub fn shown_to_stranger(site: &Arc<dyn Site>, repo: &str) -> Result<bool, Unanswered> {
    let what = format!("the release repository {repo}");
    let bounded = Arc::clone(site);
    match port_site::pass::on_own_runtime(
        move || Ok(Arc::clone(&bounded).until(deadline())),
        port_site::callers::HOST,
        |h| h.code_host(&Actor::Anonymous)?.facts(),
    )
    .map_err(|e| format!("{what}: {e}"))?
    {
        Ok(facts) => Ok(facts.public),
        // The stranger's refusal of a private repository: GitHub answers
        // it as one it does not know.
        Err(Outcome::NotFound) => Ok(false),
        Err(o) => Err(read_failed(&what, &o, &Actor::Anonymous)),
    }
}

/// `repo`'s published release at `tag`. A draft is no release here: the
/// release is found among the releases, drafts among them for a reader
/// who may see them, where 1.x's read by its tag never gave one. A
/// release still being made is not one to install.
fn published(code: &mut dyn CodeHost, tag: &TagName) -> Got<Release> {
    let release = code.release(tag)?;
    if release.draft {
        return Err(Outcome::NotFound);
    }
    Ok(release)
}

/// The names of the files `repo`'s release at `tag` carries, read as `by`:
/// the eye the asking answered, and no other. None when there is no
/// published release at `tag`, for a caller that words that its own way.
pub fn release_files_if_any_as(
    site: &Arc<dyn Site>,
    by: Actor,
    repo: &str,
    tag: &str,
) -> Result<Option<Vec<String>>, Unanswered> {
    let what = format!("the release {tag} of {repo}");
    let name = tag_of(tag)?;
    pass(site, &by.clone(), &what, move |h| {
        match published(h.code_host(&by)?.as_mut(), &name) {
            Ok(release) => Ok(Some(
                release
                    .files
                    .iter()
                    .map(|f| f.name.as_str().to_owned())
                    .collect(),
            )),
            Err(Outcome::NotFound) => Ok(None),
            Err(o) => Err(o),
        }
    })
}

/// The names of the files `repo`'s release at `tag` carries, read as `by`:
/// the eye the asking answered, and no other ([`files_actor`]).
pub fn release_files_as(
    site: &Arc<dyn Site>,
    by: Actor,
    repo: &str,
    tag: &str,
) -> Result<Vec<String>, Unanswered> {
    release_files_if_any_as(site, by, repo, tag)?
        .ok_or_else(|| format!("{repo} has no release {tag}").into())
}

/// What went wrong on this machine's own disk during a pass, said in
/// place of the port's outcome: a disk that is full or a folder that
/// cannot be written is no answer of GitHub's.
type Disk = Arc<Mutex<Option<String>>>;

/// A file being written: the first error of the disk kept in `disk`, and
/// the bytes it took counted.
struct Local {
    file: std::fs::File,
    part: PathBuf,
    disk: Disk,
    wrote: u64,
}

impl Local {
    fn fail(&self, e: &std::io::Error) {
        let mut disk = self.disk.lock().unwrap_or_else(PoisonError::into_inner);
        disk.get_or_insert_with(|| format!("{}: {e}", self.part.display()));
    }
}

impl Write for Local {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.file.write(buf).inspect_err(|e| self.fail(e))?;
        self.wrote += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush().inspect_err(|e| self.fail(e))
    }
}

/// The file at `path`, written by `write` to `<path>.part` and renamed to
/// `path` once whole, so a download cut short never leaves a file that
/// looks finished: the bytes written. A failure of the disk is kept in
/// `disk`.
fn into_file(path: &Path, disk: &Disk, write: impl FnOnce(&mut dyn Write) -> Got<()>) -> Got<u64> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let file = match std::fs::File::create(&part) {
        Ok(f) => f,
        Err(e) => {
            let mut d = disk.lock().unwrap_or_else(PoisonError::into_inner);
            d.get_or_insert_with(|| format!("{}: {e}", part.display()));
            return Err(Outcome::Unread(Unread::Malformed));
        }
    };
    let mut local = Local {
        file,
        part: part.clone(),
        disk: Arc::clone(disk),
        wrote: 0,
    };
    let wrote = write(&mut local)
        .and_then(|()| {
            local
                .file
                .sync_all()
                .inspect_err(|e| local.fail(e))
                .map_err(|_| Outcome::Unread(Unread::Malformed))
        })
        .and_then(|()| {
            std::fs::rename(&part, path)
                .inspect_err(|e| local.fail(e))
                .map_err(|_| Outcome::Unread(Unread::Malformed))
        });
    let bytes = local.wrote;
    drop(local);
    if wrote.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    wrote.map(|()| bytes)
}

/// `pass` for a pass that writes files: a failure of this machine's disk
/// is said as itself, never as the port's outcome it ended the pass with.
fn pass_to_disk<T>(
    site: &Arc<dyn Site>,
    by: &Actor,
    what: &str,
    run: impl FnOnce(&port_site::pass::Handles, &Disk) -> Got<T> + Send + 'static,
) -> Result<T, Unanswered>
where
    T: Send + 'static,
{
    let disk = Disk::default();
    let seen = Arc::clone(&disk);
    let answer = pass(site, by, what, move |h| run(h, &seen));
    let disk = disk.lock().unwrap_or_else(PoisonError::into_inner).take();
    match (answer, disk) {
        (Err(_), Some(e)) => Err(format!("{what}: {e}").into()),
        (answer, _) => answer,
    }
}

/// The files `names` of `repo`'s release at `tag`, each into `dir` under
/// its own name, read as a stranger in one pass. `dir` is made when it is
/// not there. A draft is no release: not found. A name that is no file
/// name stops it before any read, and one the release does not carry
/// before any download. The read carries no credential: the repository is
/// public, and a stranger's read is the only eye the release has.
pub fn download_release(
    site: &Arc<dyn Site>,
    repo: &str,
    tag: &str,
    names: &[String],
    dir: &Path,
) -> Result<(), Unanswered> {
    download_release_as(site, Actor::Anonymous, repo, tag, names, dir)
}

/// [`download_release`] read as `by`: the files of `repo`'s release at
/// `tag` into `dir` through the eye the asking answered, and no other
/// ([`files_actor`]). A hidden repository is read by the lent child
/// under `Actor::Ours(Scope::Files)`, the only handle of the token it
/// holds; the token rides inside that child, in no argument of this call.
pub fn download_release_as(
    site: &Arc<dyn Site>,
    by: Actor,
    repo: &str,
    tag: &str,
    names: &[String],
    dir: &Path,
) -> Result<(), Unanswered> {
    let what = format!("the release {tag} of {repo}");
    let name = tag_of(tag)?;
    let mut files = Vec::with_capacity(names.len());
    for n in names {
        // The name becomes a file in `dir`, so it may not leave it.
        if n.is_empty() || n.contains('/') || n == "." || n == ".." {
            return Err(format!("{n:?} is not a file name").into());
        }
        let file = FileName::new(n.as_str()).map_err(|_| format!("{n:?} is not a file name"))?;
        files.push((file, dir.join(n)));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let missing = pass_to_disk(site, &by.clone(), &what, move |h, disk| {
        let mut code = h.code_host(&by)?;
        let carried = published(code.as_mut(), &name)?.files;
        if let Some((file, _)) = files
            .iter()
            .find(|(f, _)| !carried.iter().any(|c| c.name == *f))
        {
            return Ok(Some(file.as_str().to_owned()));
        }
        for (file, path) in files {
            into_file(&path, disk, |f| {
                code.download(&name, &file, DOWNLOAD_MAX, f)
            })?;
        }
        Ok(None)
    })?;
    match missing {
        Some(file) => Err(format!("the release {tag} has no {file}").into()),
        None => Ok(()),
    }
}

/// The commit `git_ref` names in `repo`, read through `site` as `by`,
/// in one pass. The full commit rule stands first and asks nobody: a
/// full commit is its own commit. Any other name is asked of
/// `CodeHost::resolve_tag` alone, an annotated tag peeled to its commit
/// by the port; a name that is neither a full commit nor a tag of the
/// repository is refused by name. The answer is the handle every later
/// read of this run takes: a tag that moves after the answer cannot
/// change what is read.
pub fn resolve_ref(
    site: &Arc<dyn Site>,
    by: Actor,
    repo: &str,
    git_ref: &str,
) -> Result<String, String> {
    if settings::is_commit(git_ref) {
        return Ok(git_ref.to_owned());
    }
    let name = tag_of(git_ref)?;
    let what = format!("the ref {git_ref:?} of {repo}");
    let found = pass(site, &by.clone(), &what, move |h| {
        match h.code_host(&by)?.resolve_tag(&name) {
            Ok(commit) => Ok(Some(commit.as_str().to_owned())),
            Err(Outcome::NotFound) => Ok(None),
            Err(o) => Err(o),
        }
    })?;
    found.ok_or_else(|| format!("{what} is neither a full commit nor a tag of it"))
}

/// The commit `git_ref` names in `repo`, for the eye that answered the
/// asking: what a fetch of skills asks. A full commit is itself and asks
/// nobody. The lent eye asks the port ([`resolve_ref`]). A stranger asks git
/// ([`stranger_tag`]), since the port's ask for a tag goes by a query that
/// the site answers to no one without an account.
pub fn commit_of<R: Runner + ?Sized>(
    r: &R,
    site: &Arc<dyn Site>,
    by: Actor,
    repo: &str,
    git_ref: &str,
) -> Result<String, String> {
    if settings::is_commit(git_ref) || by != Actor::Anonymous {
        return resolve_ref(site, by, repo, git_ref);
    }
    stranger_tag(r, repo, git_ref)
}

/// The most of git's answer about one tag that is read. It is two lines, and
/// one more for each other ref whose name ends in the tag's.
const TOLD_MAX: usize = 64 * 1024;

/// The commit the tag `tag` of the public `repo` names, as git is told it
/// over https with no account. Nothing on this machine lends git one: it
/// reads no configuration file, no home folder and no credential helper, gets
/// no `GIT_` variable of this process ([`Runner::ask_git`]), asks nobody, and
/// speaks https alone. The answer is read up to [`TOLD_MAX`], by
/// [`told_of_tag`].
fn stranger_tag<R: Runner + ?Sized>(r: &R, repo: &str, tag: &str) -> Result<String, String> {
    let what = format!("the ref {tag:?} of {repo}");
    let name = tag_of(tag)?;
    let repo = RepoName::new(repo).map_err(|_| format!("{repo:?} is not a repository"))?;
    let entry = vetted_entry().map_err(|e| format!("{what}: {e}"))?;
    let (_, origin) = entry
        .git_origin()
        .ok_or_else(|| format!("{what}: the vetted entry names no address for git"))?;
    let url = format!("{origin}/{}.git", repo.as_str());
    let q = Question::new(what.clone(), &url, name.as_str(), &[]);
    let bound = crate::create::ASK_BOUND;
    let (program, args) = q.held(bound);
    let out = r.ask_git(program, &args, &git_env(), TOLD_MAX, ends_itself(bound));
    q.told(out, bound)?
        .ok_or_else(|| format!("{what} is neither a full commit nor a tag of it"))
}

/// For each repository of `asked`, the commit its tag names, told as
/// [`stranger_tag`]'s is; all are asked at once, within `bound`. None: git
/// answered, and there is no such tag. A server that sends git on to another
/// address has not answered, as the address asked is the one a person said
/// yes to; a factory fetches a plugin by the same rule. The HEAD is asked for
/// beside it, which a repository tells when its default branch has a commit:
/// a server that answers 200 with nothing makes git end well with nothing
/// told, and that is no answer.
pub(crate) fn told_tags<R: Runner + ?Sized>(
    r: &R,
    asked: &[(&str, String)],
    bound: Duration,
) -> Vec<Result<Option<String>, String>> {
    told_tags_to(r, asked, &[], bound)
}

/// [`told_tags`] of a git that is given `lent` in its environment too.
pub(crate) fn told_tags_to<R: Runner + ?Sized>(
    r: &R,
    asked: &[(&str, String)],
    lent: &[(String, String)],
    bound: Duration,
) -> Vec<Result<Option<String>, String>> {
    let mut env = git_env().to_vec();
    env.extend_from_slice(lent);
    let questions: Vec<Result<Question, String>> = asked
        .iter()
        .map(|(url, tag)| {
            let what = format!("the tag {tag:?} of {url}");
            let mut q = Question::new(what, url, tag_of(tag)?.as_str(), &["HEAD"]);
            q.stay_at_its_address();
            Ok(q)
        })
        .collect();
    let argvs: Vec<Vec<String>> = questions
        .iter()
        .flatten()
        .map(|q| q.held(bound).1)
        .collect();
    let mut told = r
        .ask_gits("sh", &argvs, &env, TOLD_MAX, ends_itself(bound))
        .into_iter();
    questions
        .into_iter()
        .map(|q| {
            let q = q?;
            let none = || Err(std::io::Error::other("it was not asked"));
            q.told(told.next().unwrap_or_else(none), bound)
        })
        .collect()
}

/// Whether `line`, the first git wrote, is its own on a redirect it did not
/// follow. What a server wrote stands under `remote: ` and may say anything,
/// so none of it counts.
fn is_redirect(line: &str) -> bool {
    line.starts_with(UNREACHED)
        && ["301", "302", "303", "307", "308"]
            .iter()
            .any(|code| line.ends_with(&format!(" returned error: {code}")))
}

/// The most a git that asks a stranger may write to one file, in the 512
/// bytes a shell counts by: 256 MB.
pub(crate) const FILE_BLOCKS: &str = "524288";
/// The most memory it may take, in kB: 1 GB. A server chooses what git reads.
const MEMORY: &str = "1048576";

/// The program and the arguments that run the git command `line` within
/// `bound`, [`FILE_BLOCKS`] and [`MEMORY`], with no core file, which could hold
/// the token git was lent. `timeout` ends git and what git
/// started, also at a terminal, where the bound of [`Runner::ask_git`] ends
/// one process alone; so that one has to be the one of [`ends_itself`]. It
/// has a process group of its own, so an interrupt at the terminal ends
/// industry and leaves git to its bound.
pub(crate) fn held(line: &[&str], bound: Duration) -> (&'static str, Vec<String>) {
    let mut args = [
        "-c",
        r#"ulimit -c 0 && ulimit -f "$1" && ulimit -v "$2" && shift 2 && exec timeout --kill-after=2s "$@""#,
        "sh",
        FILE_BLOCKS,
        MEMORY,
    ]
    .map(str::to_owned)
    .to_vec();
    args.push(format!("{}s", bound.as_secs()));
    args.extend(argv_owners::git_argv(line).iter().map(|w| (*w).to_owned()));
    ("sh", args)
}

/// The bound that ends `timeout` itself, when it did not end by `bound`.
pub(crate) fn ends_itself(bound: Duration) -> Duration {
    bound + Duration::from_secs(5)
}

/// How git's line begins where a repository is not shown to a stranger, or is
/// not there: a code host answers the same for both.
const NEEDS_ACCOUNT: &str = "fatal: could not read Username for '";

/// Whether `why`, which [`why`] gave, says that git was asked for an account.
/// No word of a server's is in it, and no repository's address has a space.
pub(crate) fn needs_account(why: &str) -> bool {
    why.contains(NEEDS_ACCOUNT)
}

/// How the lines begin that hold nothing a server wrote: git's, with the
/// address as it was asked and what this machine found, and those of the
/// shell and of `timeout`, when git did not start.
const GITS_OWN: [&str; 8] = [
    "sh: ",
    "timeout: ",
    NEEDS_ACCOUNT,
    "fatal: could not read Password for '",
    "fatal: Authentication failed for '",
    "fatal: repository '",
    "fatal: transport '",
    "fatal: Out of memory",
];

/// The line of git's on an address it did not reach. What follows the address
/// are curl's words, and some of them copy a header of the server's.
const UNREACHED: &str = "fatal: unable to access '";
/// How those of curl's begin that copy none.
const CURLS_OWN: [&str; 16] = [
    "The requested URL returned error: ",
    "Could not resolve host: ",
    "Failed to connect to ",
    "Connection timed out",
    "Operation timed out",
    "Connection refused",
    "SSL certificate problem: ",
    "SSL: no alternative certificate subject name matches ",
    "server certificate verification failed",
    "SSL certificate verification failed",
    "Problem with the SSL CA cert",
    "Could not resolve proxy: ",
    "CONNECT tunnel failed, response ",
    "Proxy CONNECT aborted",
    "Recv failure: ",
    "Resolving timed out",
];

/// Why a git that [`held`] ran failed. git hands on a server's words in many
/// lines, not only under `remote: `, and they may read as advice of
/// industry's: so a line is passed on only when it is one of [`GITS_OWN`], or
/// [`UNREACHED`] with one of [`CURLS_OWN`].
pub(crate) fn why(out: &crate::Output, bound: Duration) -> String {
    if out
        .status
        .is_some_and(|s| crate::create::TIMED_OUT.contains(&s))
    {
        return format!("no answer in {bound:?}");
    }
    let begins = |line: &str, with: &[&str]| with.iter().any(|own| line.starts_with(own));
    let reached = out
        .stderr
        .strip_prefix(UNREACHED)
        .and_then(|line| line.split_once("': "));
    let own = begins(&out.stderr, &GITS_OWN)
        || reached.is_some_and(|(_, words)| begins(words, &CURLS_OWN));
    if out.stderr.is_empty() || own {
        return plain(&out.failure());
    }
    let ended = out
        .status
        .map_or_else(|| "a signal".to_owned(), |s| format!("exit {s}"));
    format!("git ended with {ended}; its words are not shown, as the server may have written them")
}

/// `text` as one line of plain characters: none that a terminal acts on,
/// turns around, hides or shows as another.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .map(|c| match c == ' ' || c.is_ascii_graphic() {
            true => c.to_string(),
            false => c.escape_unicode().to_string(),
        })
        .collect()
}

/// The question to git of [`stranger_tag`] and [`told_tags`].
struct Question {
    /// Names it in a failure.
    what: String,
    full: String,
    peeled: String,
    args: Vec<String>,
    /// Other refs are asked for too, of which one at least has to be told.
    beside: bool,
}

impl Question {
    /// `url` is asked for the tag `name`, and for the refs `beside` it.
    fn new(what: String, url: &str, name: &str, beside: &[&str]) -> Question {
        let full = format!("refs/tags/{name}");
        let peeled = format!("{full}^{{}}");
        let mut asked = vec![
            // No folder of a repository, so none lends its configuration.
            "-C",
            "/",
            "-c",
            "credential.helper=",
            "-c",
            "protocol.allow=never",
            "-c",
            "protocol.https.allow=always",
            "ls-remote",
            "--",
            url,
            &full,
            &peeled,
        ];
        asked.extend(beside);
        let args = argv_owners::git_argv(&asked)[1..]
            .iter()
            .map(|w| (*w).to_owned())
            .collect();
        Question {
            what,
            full,
            peeled,
            args,
            beside: !beside.is_empty(),
        }
    }

    /// What runs it.
    fn held(&self, bound: Duration) -> (&'static str, Vec<String>) {
        let line: Vec<&str> = self.args.iter().map(String::as_str).collect();
        held(&line, bound)
    }

    /// Has git follow no redirect.
    fn stay_at_its_address(&mut self) {
        let config = ["-c", "http.followRedirects=false"].map(str::to_owned);
        self.args.splice(0..0, config);
    }

    /// What git's answer says of the tag.
    fn told(
        &self,
        out: std::io::Result<crate::Output>,
        bound: Duration,
    ) -> Result<Option<String>, String> {
        let what = &self.what;
        let out = out.map_err(|e| format!("{what}: {e}"))?;
        if !out.ok() {
            let why = why(&out, bound);
            let advice = if is_redirect(&out.stderr) {
                "; this address leads to another one, which git does not follow: \
                 write the repository's own, which on GitLab ends in .git"
            } else {
                ""
            };
            return Err(format!("{what}: git could not ask it: {why}{advice}"));
        }
        let said = std::str::from_utf8(&out.stdout)
            .map_err(|_| format!("{what}: git's answer is not text"))?;
        if self.beside && said.trim().is_empty() {
            return Err(format!("{what}: the server told git nothing"));
        }
        told_of_tag(said, &self.full, &self.peeled).map_err(|e| format!("{what}: {e}"))
    }
}

/// What git is given of its surroundings: nothing of the host's.
pub(crate) fn git_env() -> [(String, String); 6] {
    [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ("GIT_TERMINAL_PROMPT", "0"),
        // Empty: no program is asked, SSH_ASKPASS's neither, and git's first
        // line says that it was asked for a name.
        ("GIT_ASKPASS", ""),
        // Where a .netrc would stand.
        ("HOME", "/nonexistent"),
        // What git says of a failure is read ([`is_redirect`]).
        ("LC_ALL", "C"),
    ]
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
}

/// What the lines `said` of `git ls-remote` say the tag `full` names: the
/// commit an annotated tag leads to (`peeled`), else the tag's own. None:
/// the repository has no such tag. git also tells refs that only end in the
/// asked name, and those are passed over. Err: a line that does not read, an
/// id that is no full commit, or two answers for one name.
fn told_of_tag(said: &str, full: &str, peeled: &str) -> Result<Option<String>, String> {
    let (mut own, mut led) = (None, None);
    for line in said.lines() {
        let (id, name) = line.split_once('\t').ok_or("git's answer does not read")?;
        let at = if name == full {
            &mut own
        } else if name == peeled {
            &mut led
        } else {
            continue;
        };
        if !settings::is_commit(id) {
            return Err("git's answer names no full commit".to_owned());
        }
        if at.replace(id.to_owned()).is_some() {
            return Err("git's answer names it twice".to_owned());
        }
    }
    match (own, led) {
        (None, Some(_)) => Err("git's answer does not read".to_owned()),
        (own, led) => Ok(led.or(own)),
    }
}

/// The source of `repo` at the commit `commit`, fetched into `path` in
/// one pass through `CodeHost::archive`, read as `by`: the resolved
/// commit and never a tag is the handle, [`DOWNLOAD_MAX`] counts the
/// bytes as they come, the bytes land in `<path>.part` and only the
/// whole file is renamed, and every failure leaves no part standing.
pub fn archive_source(
    site: &Arc<dyn Site>,
    by: Actor,
    repo: &str,
    commit: &str,
    path: &Path,
) -> Result<(), String> {
    let what = format!("the source of {repo} at {commit}");
    let at = CommitId::new(commit).map_err(|_| format!("{commit:?} is not a commit"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let path = path.to_path_buf();
    pass_to_disk(site, &by.clone(), &what, move |h, disk| {
        let mut code = h.code_host(&by)?;
        into_file(&path, disk, |f| code.archive(&at, DOWNLOAD_MAX, f))?;
        Ok(())
    })?;
    Ok(())
}

/// Whether the folder at `dir` holds exactly the pinned members of
/// `pin`, each a plain file with the hash its pin names, and nothing
/// else beside them: the check the industry-host's own folder is held to,
/// made here before any child starts. Err names what refused.
fn holds_pinned(dir: &Path, pin: &crate::adapter::Pin) -> Result<(), String> {
    if std::fs::read_dir(dir).is_err() {
        return Err(format!(
            "{}: the adapter program of the pinned release does not stand here",
            dir.display()
        ));
    }
    for (member, hash) in &pin.files {
        let at = dir.join(member);
        let meta = std::fs::symlink_metadata(&at)
            .map_err(|_| format!("{}: no pinned member", dir.display()))?;
        if !meta.is_file() {
            return Err(format!("{}: not a plain file", at.display()));
        }
        let bytes = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        if sha256_hex(&bytes) != *hash {
            return Err(format!("{}: its hash is not the pin's", at.display()));
        }
    }
    // Nothing else may stand in the folder: walk it and let no link or
    // stranger through.
    let mut stack = vec![dir.to_path_buf()];
    while let Some(top) = stack.pop() {
        let entries = std::fs::read_dir(&top).map_err(|e| format!("{}: {e}", top.display()))?;
        for e in entries.flatten() {
            let meta = std::fs::symlink_metadata(e.path())
                .map_err(|e| format!("{}: {e}", top.display()))?;
            if meta.is_dir() {
                stack.push(e.path());
            } else if !meta.is_file() {
                return Err(format!("{}: no link of any kind", e.path().display()));
            } else {
                let path = e.path();
                let rel = path
                    .strip_prefix(dir)
                    .map_err(|_| format!("{}: outside the pinned folder", path.display()))?;
                if !pin.files.contains_key(rel.display().to_string().as_str()) {
                    return Err(format!("{}: no pinned member", path.display()));
                }
            }
        }
    }
    Ok(())
}

/// The lowercase hex SHA-256 of `bytes`.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// tehas's labels: name, colour, text and the port's word, a tab
/// between. The vendored copy is the table of the pinned release, whose
/// adapter host makes these labels in the pass and names the marks the
/// pass reads back; the release a factory runs may hold more
/// ([`release_labels`]).
const LABELS: &str = include_str!("../../../vendor/tehas/host/labels.tsv");

/// Where a tehas release, its tarball under `tehas-<tag>/` and a checkout
/// of the platform alike, holds its label table.
pub const LABELS_MEMBER: &str = "host/labels.tsv";

/// The most bytes a release's label table is read to: tehas's is about
/// 2 KiB, so a bigger member is refused rather than read.
const LABELS_MAX: u64 = 64 * 1024;

/// The label table of the tehas release at `tag` whose checked tarball is
/// `tarball`: the labels the factory on that release reads, which a
/// release newer than the pin can hold more of than the vendored table.
/// A release without one, or one that is not text, is refused.
pub fn release_labels(tarball: &[u8], tag: &str) -> Result<String, String> {
    let bytes = crate::layout::tehas_member(tarball, tag, LABELS_MEMBER, LABELS_MAX)
        .map_err(|e| format!("the label table of tehas {tag}: {e}"))?;
    String::from_utf8(bytes).map_err(|_| format!("the label table of tehas {tag} is not text"))
}

/// The label table of the platform checked out at `checkout`, as
/// [`release_labels`] reads a release's.
pub fn checkout_labels(checkout: &Path) -> Result<String, String> {
    let path = checkout.join(LABELS_MEMBER);
    std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The vendored table, for the one road that holds no table of the
/// release it installs: an upgrade from a checkout, whose install clones
/// the platform and drops it before the pass.
pub fn pinned_labels() -> &'static str {
    LABELS
}

/// One row of tehas's label table: the label and the mark it is.
#[derive(Clone, PartialEq, Debug)]
pub struct LabelRow {
    /// The label's name, as the board reads it.
    pub name: String,
    /// The mark it is.
    pub mark: Mark,
}

/// The rows of tehas's own vendored table: every row must read.
pub fn label_rows() -> Result<Vec<LabelRow>, String> {
    label_rows_at(LABELS)
}

/// The table's rows, read from `table`: every line that is no comment
/// and no blank must give a name and the port's word as a mark the
/// ports know. A row that cannot be read ends the pass with its name:
/// it is not skipped, for a label silently gone from the table is a
/// label the board never sees. Production reads the vendored table
/// through [`label_rows`]; a law drives this over the whole table and
/// over rows that cannot read.
pub fn label_rows_at(table: &str) -> Result<Vec<LabelRow>, String> {
    let mut rows = Vec::new();
    for (at, line) in table.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let [name, _colour, _about, word] = cols[..] else {
            return Err(format!(
                "line {at}, the row of {:?}, does not read: it holds {} columns, not the four of the table",
                cols.first().copied().unwrap_or(""),
                cols.len()
            ));
        };
        if name.is_empty() {
            return Err(format!("line {at}, the row of {line:?}, names no label"));
        }
        let mark = port_word(word).ok_or_else(|| {
            format!(
                "line {at}, the row of {name:?}, names the word {word:?}, which this copy of the ports does not know"
            )
        })?;
        rows.push(LabelRow {
            name: (*name).to_owned(),
            mark,
        });
    }
    Ok(rows)
}

/// A mark from the port's word in the labels' table, `Act::Approve` or
/// `Mark::Epic`, read by `Mark`'s own Deserialize. A word this copy of
/// the ports does not know is no word.
fn port_word(word: &str) -> Option<Mark> {
    let (group, name) = word.split_once("::")?;
    let shape = match group {
        "Mark" => serde_json::json!({ "type": name }),
        _ => serde_json::json!({ "type": group, "value": name }),
    };
    let mark: Mark = serde_json::from_value(shape).ok()?;
    let unknown = matches!(
        mark,
        Mark::Unknown
            | Mark::Project(_)
            | Mark::Act(tehas_ports::Act::Unknown)
            | Mark::State(tehas_ports::State::Unknown)
            | Mark::Choice(tehas_ports::Choice::Unknown)
    );
    (!unknown).then_some(mark)
}

/// The word a held mark is known by, for the read back: a project's own
/// mark by its name, every other mark by the label of its table row,
/// and `""` for a mark no label is, which no row name equals.
fn held_name(mark: &Mark, rows: &[LabelRow]) -> String {
    match mark {
        Mark::Project(name) => name.as_str().to_owned(),
        _ => rows
            .iter()
            .find(|row| row.mark == *mark)
            .map(|row| row.name.to_owned())
            .unwrap_or_default(),
    }
}

/// The rows of a release's label table, `table`, each as the port's
/// `ensure_mark` takes it: the name, and the colour and the text where the
/// row gives them. The port's word is not read: a release newer than the
/// pin may name a mark this copy of the ports does not know, and such a
/// label is made by its name, as the factory's own `tehas labels` makes
/// it. A row that cannot be read ends the read with its line, as
/// [`label_rows_at`] does.
pub fn release_rows(table: &str) -> Result<Vec<MarkSpec>, String> {
    let mut rows = Vec::new();
    for (at, line) in table.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        let [name, colour, about, _word] = cols[..] else {
            return Err(format!(
                "line {at}, the row of {:?}, does not read: it holds {} columns, not the four of the table",
                cols.first().copied().unwrap_or(""),
                cols.len()
            ));
        };
        let name = MarkName::new(name)
            .map_err(|_| format!("line {at}, the row of {line:?}, names no label"))?;
        let colour = match colour {
            "" => None,
            c => Some(Colour::new(c).map_err(|_| {
                format!(
                    "line {at}, the row of {:?}, gives the colour {c:?}, which is no colour",
                    name.as_str()
                )
            })?),
        };
        rows.push(MarkSpec {
            name,
            colour,
            about: (!about.is_empty()).then(|| about.to_owned()),
        });
    }
    Ok(rows)
}

/// Make every label of tehas's tables on the factory's repository `repo`,
/// and read the repository's marks back through the same site: Ok when
/// the read holds every row of the pinned table and of `table`, the label
/// table of the release the factory runs ([`release_labels`]). The pass
/// runs on the row's socket as industry's own agent: `prepare` under
/// `Actor::Ours(Agent)` makes or puts back the pinned release's labels,
/// only what differs, so a second run on a repository that has them
/// sends nothing, and it keeps the case the project's label has. A row of
/// `table` the pinned table does not name, one a release newer than the
/// pin adds, is made where the read does not hold it by the port's
/// `ensure_mark` from its row, as the factory's own `tehas labels` makes
/// a row it lacks: one that cannot be made stops none of the others, and
/// the first refusal is the answer.
/// The read back compares a row's name ignoring ASCII case, as the site
/// compares label names: a repository that spells a row differently
/// holds that row. Err: a named cause that says labels, names the
/// repository and gives the why, the site's own when a write failed and
/// the labels it lacks when the read does not hold a row. Called only on
/// the create and the upgrade of an upstream factory, which is given no
/// App key and could not make them itself
/// (tehas-app/tehas-industry#3186).
pub fn prepare_labels<R: Runner + ?Sized>(r: &R, repo: &str, table: &str) -> Result<(), String> {
    let what = format!("the labels of {repo}");
    // The tables are read before the pass opens: a row that cannot be
    // read ends it with its name, and nothing is half made.
    let rows = label_rows().map_err(|e| format!("{what}: {e}"))?;
    let release = release_rows(table).map_err(|e| format!("{what}: the release's table: {e}"))?;
    let missing = port_site::pass::on_own_runtime(
        || r.labels_site(repo),
        port_site::callers::HOST,
        move |h| -> tehas_ports::Got<Vec<String>> {
            let mut w = h.ticket_writes(&Actor::Ours(Scope::Agent))?;
            w.prepare().map_err(|u| u.why)?;
            let held = |w: &mut Box<dyn TicketWrites + Send>| -> tehas_ports::Got<Vec<String>> {
                Ok(w.marks(ALL_MAX)?
                    .items()
                    .iter()
                    .map(|m| held_name(&m.mark, &rows))
                    .collect())
            };
            let holds = |have: &[String], name: &str| {
                have.iter().any(|have| have.eq_ignore_ascii_case(name))
            };
            let mut have = held(&mut w)?;
            // Only a row the pin's table does not name: the pin's rows are
            // `prepare`'s to make, and one it left out is named below.
            let pinned: Vec<String> = rows.iter().map(|row| row.name.clone()).collect();
            let lacking: Vec<&MarkSpec> = release
                .iter()
                .filter(|spec| !holds(&pinned, spec.name.as_str()))
                .filter(|spec| !holds(&have, spec.name.as_str()))
                .collect();
            if !lacking.is_empty() {
                let mut first = None;
                for spec in lacking {
                    if let Err(why) = w.ensure_mark(spec) {
                        first.get_or_insert(why);
                    }
                }
                if let Some(why) = first {
                    return Err(why);
                }
                have = held(&mut w)?;
            }
            // Each name once, though both tables name most of them.
            let mut missing: Vec<String> = Vec::new();
            let names = rows.iter().map(|row| row.name.as_str());
            for name in names.chain(release.iter().map(|spec| spec.name.as_str())) {
                if !holds(&have, name) && !holds(&missing, name) {
                    missing.push(name.to_owned());
                }
            }
            Ok(missing)
        },
    )
    .map_err(|e| format!("{what}: {e}"))?
    .map_err(|o| label_words(&what, &o))?;
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{what}: the read of the repository's labels holds no {}",
        missing.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::{
        ACCOUNT_FILE, Lent, NOBODY, account_from, accounts_at, child_account_from, files_actor,
        files_site_with, shown_to_stranger, shown_within,
    };
    use std::sync::Arc;
    use tehas_adapter_api::site::Lender;
    use tehas_ports::fake::{FakeSite, World};
    use tehas_ports::{Actor, At, Scope, Secret, Site, Token};

    /// The bound holds for all the repositories together: the answers that
    /// came stand, and the one that is slow and each after it have none.
    #[test]
    fn what_a_stranger_is_shown_is_asked_within_one_bound() {
        let repos = ["o/a", "o/b", "o/slow", "o/c"].map(str::to_owned);
        let started = std::time::Instant::now();
        let bound = std::time::Duration::from_secs(1);
        let got = shown_within(&repos, bound, |repo| {
            if repo == "o/slow" {
                std::thread::sleep(std::time::Duration::from_secs(20));
            }
            Ok(repo == "o/a")
        });
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        let got: Vec<_> = got.into_iter().map(|a| a.map_err(String::from)).collect();
        let late = || Err("no answer within 1 s for all".to_owned());
        assert_eq!(got, [Ok(true), Ok(false), late(), late()]);
    }

    /// The line of the name is the one whose first field is the whole
    /// name: its third and fourth fields give the uid and the gid.
    #[test]
    fn the_line_of_the_name_gives_its_uid_and_gid() {
        let passwd = "root:x:0:0:root:/root:/bin/sh\n\
                      industry:x:998:997:the industry account:/srv/industry:/usr/sbin/nologin\n";
        assert_eq!(account_from(passwd, "industry"), Some((998, 997)));
    }

    /// A byte that is not UTF-8 in another account's full name hides no
    /// account, and a file that does not read gives no text.
    #[test]
    fn a_byte_that_is_not_utf_8_hides_no_other_account() {
        let dir = testing::TestDir::new("provision-accounts");
        let file = dir.path().join("passwd");
        assert_eq!(accounts_at(&file), None);
        std::fs::write(
            &file,
            b"ren\xe9:x:1001:1001:Ren\xe9:/:/bin/sh\nindustry:x:998:997::/:/bin/sh\n",
        )
        .unwrap();
        let text = accounts_at(&file).unwrap();
        assert_eq!(account_from(&text, "industry"), Some((998, 997)));
    }

    /// A name that is only the beginning of another account's name is
    /// no account: the first field must be the whole name, never a
    /// longer one that starts with it.
    #[test]
    fn a_name_that_is_only_the_beginning_of_another_is_no_account() {
        let passwd = "industryman:x:990:990::/:/usr/sbin/nologin\n";
        assert_eq!(account_from(passwd, "industry"), None);
    }

    /// A broken line for the name is no account: the third or fourth
    /// field missing, or one of them no number.
    #[test]
    fn a_broken_line_of_the_name_is_no_account() {
        assert_eq!(account_from("industry:x:998\n", "industry"), None);
        assert_eq!(account_from("industry:x:nine:997::/:/\n", "industry"), None);
    }

    /// uid 0 is no account to hand out: the child refuses to run as
    /// root, so the file's answer for uid 0 is refused here too.
    #[test]
    fn an_account_at_uid_zero_is_refused() {
        assert_eq!(
            account_from("root:x:0:0:root:/root:/bin/sh\n", "root"),
            None
        );
    }

    /// A root caller hands the child the industry account, and asks
    /// nothing of nobody while that account stands.
    #[test]
    fn a_root_caller_hands_the_child_the_industry_account() {
        let asked = std::cell::Cell::new(false);
        let got = child_account_from(
            Some(0),
            || Some((999, 998)),
            || {
                asked.set(true);
                Some((65534, 65534))
            },
        )
        .unwrap();
        assert_eq!(
            got,
            Some((999, 998)),
            "the child of a root caller runs as industry"
        );
        assert!(
            !asked.get(),
            "a standing industry account asks nothing of nobody"
        );
    }

    /// A root caller whose host does not stand the industry account
    /// hands the child nobody.
    #[test]
    fn a_root_caller_without_the_industry_account_hands_the_child_nobody() {
        let got = child_account_from(Some(0), || None, || Some((65534, 65534))).unwrap();
        assert_eq!(
            got,
            Some((65534, 65534)),
            "where industry does not stand the child runs as nobody"
        );
    }

    /// A root caller with neither account is answered by one clear line
    /// naming both accounts and the fix.
    #[test]
    fn a_root_caller_with_neither_account_is_answered_by_one_clear_line() {
        let e = child_account_from(Some(0), || None, || None).unwrap_err();
        assert!(
            e.contains("root") && e.contains("industry") && e.contains("nobody"),
            "{e}"
        );
    }

    /// A caller that is not root hands None and asks nothing of either
    /// account: the child runs as the caller, as it always did.
    #[test]
    fn a_caller_that_is_not_root_hands_none_and_asks_nothing() {
        let asked = std::cell::Cell::new(0);
        let got = child_account_from(
            Some(1000),
            || {
                asked.set(asked.get() + 1);
                Some((999, 998))
            },
            || {
                asked.set(asked.get() + 1);
                Some((65534, 65534))
            },
        )
        .unwrap();
        assert_eq!(
            got, None,
            "the child of a non-root caller runs as the caller"
        );
        assert_eq!(
            asked.get(),
            0,
            "a non-root caller asks nothing of the accounts"
        );
    }

    /// The gid 0 of root's group is no account to hand out either: the
    /// child must not stand as root's group, not only as root.
    #[test]
    fn an_account_at_gid_zero_is_no_account_either() {
        assert_eq!(
            account_from(
                "groupless:x:100:0:an account with root as its group:/srv:/usr/sbin/nologin\n",
                "groupless",
            ),
            None
        );
    }

    /// A line whose account stands with the group of root is no account
    /// to hand out either: a root caller whose host plants both accounts
    /// in root's group is left with neither, and the one clear line that
    /// answers it names the account file the two are read from, so the
    /// person mends the file the refusal points at. The refusal must
    /// come from both halves holding: were the group of root let
    /// through, the caller would hand the child an account instead.
    #[test]
    fn the_refusal_of_root_group_accounts_names_the_account_file() {
        let passwd = "industry:x:998:0:the industry account in root's group:/srv/industry:/usr/sbin/nologin\n\
                      nobody:x:65534:0:nobody in root's group:/nonexistent:/usr/sbin/nologin\n";
        let e = child_account_from(
            Some(0),
            || account_from(passwd, crate::layout::USER),
            || account_from(passwd, NOBODY),
        )
        .unwrap_err();
        assert!(
            e.contains(crate::layout::USER) && e.contains(NOBODY) && e.contains(ACCOUNT_FILE),
            "{e}"
        );
    }

    /// The one App token of the lent read, as the laws mint it: a
    /// credential of its own shape, ending at a time of the law.
    fn a_lent_token() -> Token {
        Token::new(Secret::new("ghu_lent_for_files_only"), At::new(9_000))
    }

    /// The lender of the lent read lends its one token, under the
    /// `files` scope alone, and the token never prints itself: the
    /// answer of a call says the shape, never the credential.
    #[test]
    fn the_lent_read_lends_one_token_under_the_files_scope_alone() {
        let l = Lent {
            token: a_lent_token(),
        };
        let gave = l.lend().expect("the lent read lends its token");
        assert_eq!(gave.until, At::new(9_000));
        assert_eq!(l.scope(), Some(Scope::Files), "the files scope alone");
        let said = format!("{gave:?}");
        assert!(!said.contains("ghu_lent_for_files_only"), "{said}");
        let again = l.lend().expect("the one token lends again as itself");
        assert_eq!(again.secret.expose(), "ghu_lent_for_files_only");
    }

    /// The two sites the asking laws drive: a repository a stranger is
    /// shown, and the same repository hidden from a stranger.
    fn asked_sites() -> (Arc<dyn Site>, Arc<dyn Site>) {
        (
            Arc::new(FakeSite::new(&World::new().named("acme/w"))),
            Arc::new(FakeSite::new(&World::new().named("acme/w").private())),
        )
    }

    /// A repository shown to a stranger answers from the stranger's
    /// child: the stranger opens, the asking is made once, and nothing
    /// is minted and no second child stands.
    #[test]
    fn the_shown_repository_answers_from_the_stranger_and_mints_no_token() {
        let (shown_site, _) = asked_sites();
        let asked = std::cell::RefCell::new(Vec::new());
        // A reference, never a clone: a cloned RefCell is a copy of the
        // record, and then the law would read its own untouched copy.
        let asked_in = &asked;
        let (got, shown) = files_site_with(
            "acme/w",
            || {
                asked_in.borrow_mut().push("stranger");
                Ok(shown_site.clone())
            },
            |_| {
                asked_in.borrow_mut().push("shown");
                Ok(true)
            },
            || {
                asked_in.borrow_mut().push("mint");
                Ok(a_lent_token())
            },
            |_| unreachable!("a shown repository never asks for the lent child"),
        )
        .expect("the stranger's site answers");
        assert!(shown, "the answer says the stranger's eye served");
        assert_eq!(
            files_actor(shown),
            Actor::Anonymous,
            "the eye decides the actor of every later call"
        );
        assert!(
            Arc::ptr_eq(&got, &shown_site),
            "the stranger's child answers"
        );
        assert_eq!(
            *asked.borrow(),
            ["stranger", "shown"],
            "the asking is first and the minting never comes"
        );
    }

    /// A repository hidden from a stranger mints one token of the files
    /// after the stranger's view, and only then stands the lent child,
    /// with that very token in hand.
    #[test]
    fn the_hidden_repository_is_read_by_a_child_that_holds_the_minted_token() {
        let (_, hidden_site) = asked_sites();
        let asked = std::cell::RefCell::new(Vec::new());
        // A reference, never a clone: a cloned RefCell is a copy of the
        // record, and then the law would read its own untouched copy.
        let asked_in = &asked;
        let lent_saw = std::cell::RefCell::new(None);
        let lent_saw_in = &lent_saw;
        let lent_site: Arc<dyn Site> = Arc::new(FakeSite::new(&World::new().named("acme/w")));
        let lent_site_in = lent_site.clone();
        let (got, shown) = files_site_with(
            "acme/w",
            || {
                asked_in.borrow_mut().push("stranger");
                Ok(hidden_site.clone())
            },
            |_| {
                asked_in.borrow_mut().push("shown");
                Ok(false)
            },
            || {
                asked_in.borrow_mut().push("mint");
                Ok(a_lent_token())
            },
            |token| {
                asked_in.borrow_mut().push("lent");
                *lent_saw_in.borrow_mut() = Some(token.secret.expose().to_owned());
                Ok(lent_site_in.clone())
            },
        )
        .expect("the lent child answers for a hidden repository");
        assert!(!shown, "the answer says the lent eye served");
        assert_eq!(
            files_actor(shown),
            Actor::Ours(Scope::Files),
            "the lent eye is asked only with the handle of the token"
        );
        assert!(Arc::ptr_eq(&got, &lent_site), "the lent child answers");
        assert_eq!(
            *asked.borrow(),
            ["stranger", "shown", "mint", "lent"],
            "stranger first, and the token stands in hand before the lent child"
        );
        assert_eq!(
            lent_saw.borrow().as_deref(),
            Some("ghu_lent_for_files_only"),
            "the one minted token rides the lent open"
        );
    }

    /// A refusal of the asking ends the open before any minting, under
    /// the repository's name and with the stranger's own words.
    #[test]
    fn a_refusal_of_the_asking_ends_the_open_before_any_minting() {
        let (shown_site, _) = asked_sites();
        let minted = std::cell::Cell::new(false);
        let e = match files_site_with(
            "acme/w",
            || Ok(shown_site.clone()),
            |_| Err("GitHub hides it".to_owned().into()),
            || {
                minted.set(true);
                Ok(a_lent_token())
            },
            |_| unreachable!("a refused asking stands no lent child"),
        ) {
            Ok(_) => panic!("a refusal of the asking is a refusal"),
            Err(e) => e.to_string(),
        };
        assert!(
            e.starts_with("the files of acme/w:") && e.contains("GitHub hides it"),
            "{e}"
        );
        assert!(!minted.get(), "a refusal of the asking mints nothing");
    }

    /// A stranger's child that cannot be opened ends the asking before
    /// it: the asking, the minting and the lending are never reached.
    #[test]
    fn a_stranger_that_cannot_be_opened_ends_the_asking_before_it() {
        let reached = std::cell::Cell::new(0);
        let reached_in = &reached;
        let e = match files_site_with(
            "acme/w",
            || Err("the pinned folder does not stand".to_owned()),
            |_| {
                reached_in.set(reached_in.get() + 1);
                Ok(true)
            },
            || {
                reached_in.set(reached_in.get() + 1);
                Ok(a_lent_token())
            },
            |_| unreachable!("nothing lends when no stranger opened"),
        ) {
            Ok(_) => panic!("no stranger, no read"),
            Err(e) => e.to_string(),
        };
        assert!(
            e.starts_with("the files of acme/w:") && e.contains("pinned folder"),
            "{e}"
        );
        assert_eq!(reached.get(), 0, "the asking is never reached");
    }

    /// A minting that is refused ends the open with its own reason:
    /// no lent child stands without a token in hand.
    #[test]
    fn a_refused_mint_leaves_no_child_to_stand() {
        let (shown_site, _) = asked_sites();
        let e = match files_site_with(
            "acme/w",
            || Ok(shown_site.clone()),
            |_| Ok(false),
            || Err("the gateway answers nothing".to_owned().into()),
            |_| unreachable!("a refused mint lends nothing"),
        ) {
            Ok(_) => panic!("no token, no lent read"),
            Err(e) => e.to_string(),
        };
        assert!(
            e.starts_with("the files of acme/w:") && e.contains("gateway answers nothing"),
            "{e}"
        );
    }

    /// A lent open that is refused says its own reason under the
    /// repository's name: the stranger's child already ended, and
    /// nothing stands in its place.
    #[test]
    fn a_refused_lent_open_says_its_own_reason() {
        let (shown_site, _) = asked_sites();
        let e = match files_site_with(
            "acme/w",
            || Ok(shown_site.clone()),
            |_| Ok(false),
            || Ok(a_lent_token()),
            |_| Err("the child died at the start".to_owned()),
        ) {
            Ok(_) => panic!("a dead lent child is a refusal"),
            Err(e) => e.to_string(),
        };
        assert!(
            e.starts_with("the files of acme/w:") && e.contains("died at the start"),
            "{e}"
        );
    }

    /// A runner that answers the minting's credential call from one fake
    /// world and runs nothing, recording every line it was asked.
    struct Minting {
        world: World,
        asked: std::cell::RefCell<Vec<String>>,
    }

    impl crate::create::Runner for Minting {
        fn machines(&self) -> impl crate::Machines + '_ {
            crate::over_runner(self)
        }

        fn machine_host(&self) -> impl crate::MachineHost + '_ {
            crate::over_runner(self)
        }

        fn ask(&self, program: &str, args: &[String]) -> std::io::Result<crate::Output> {
            self.asked
                .borrow_mut()
                .push(format!("{program} {}", args.join(" ")));
            Err(std::io::Error::other("nothing runs here"))
        }

        fn run(&self, program: &str, args: &[String]) -> std::io::Result<crate::Output> {
            self.ask(program, args)
        }

        fn credentials(&self, _repo: &str) -> Result<Box<dyn tehas_ports::Credentials>, String> {
            Ok(Box::new(FakeSite::new(&self.world)))
        }
    }

    /// The files token lives in memory only: no line, log, error or file
    /// holds it. The law rides the asking itself: the stranger's view is
    /// asked, the one token is minted through the credential port, the
    /// lent open takes that very token, and the read rides the answered site.
    #[test]
    fn the_files_token_lives_in_memory_only_never_in_an_argument_a_log_an_error_or_a_file() {
        let world = World::new()
            .named("acme/w")
            .with_app("acme-industry[bot]", &super::ROAD_GRANTS)
            .install("acme/w", "9876543210")
            .private()
            .release("v1.0.0", &[("t.tgz", b"the tarball" as &[u8])]);
        let minter = Minting {
            world: world.clone(),
            asked: std::cell::RefCell::new(Vec::new()),
        };
        let lent_saw = std::cell::RefCell::new(None);
        let lent_saw_in = &lent_saw;
        let (got, shown) = files_site_with(
            "acme/w",
            || Ok(Arc::new(FakeSite::new(&world)) as Arc<dyn Site>),
            |site| shown_to_stranger(site, "acme/w"),
            || super::files_token(&minter, "acme/w"),
            |token| {
                *lent_saw_in.borrow_mut() = Some(token.secret.expose().to_owned());
                Ok(Arc::new(FakeSite::new(&world)) as Arc<dyn Site>)
            },
        )
        .expect("the lent child answers for the hidden repository");
        assert!(!shown, "the lent eye served the read");
        let secret = lent_saw
            .borrow()
            .clone()
            .expect("the lent open held the minted token");
        assert!(!secret.is_empty(), "the world lent this read a token");
        assert_eq!(world.minted().len(), 1, "the one token of this read");
        assert_eq!(world.minted()[0].0, Scope::Files, "the files scope alone");
        let dir = testing::TestDir::new("provision-token-in-memory");
        let names = ["t.tgz".to_owned()];
        super::download_release_as(&got, files_actor(shown), "acme/w", "v1.0.0", &names, &dir)
            .unwrap();
        assert_eq!(std::fs::read(dir.join("t.tgz")).unwrap(), b"the tarball");
        let gone = ["gone.tgz".to_owned()];
        let e =
            super::download_release_as(&got, files_actor(shown), "acme/w", "v1.0.0", &gone, &dir)
                .unwrap_err()
                .to_string();
        assert!(e.contains("has no gone.tgz"), "{e}");
        assert!(!e.contains(&secret), "the refusal said the token: {e}");
        let asked = minter.asked.borrow().clone();
        assert!(asked.is_empty(), "no command line: {asked:?}");
    }

    /// A runner that runs nothing and answers every credential call as
    /// the law said, each call taking the next of `calls` and the last
    /// answering the ones after it; the worlds it names answer as fakes.
    struct Refusing {
        calls: Vec<Result<(), String>>,
        at: std::cell::Cell<usize>,
        world: World,
    }

    impl crate::create::Runner for Refusing {
        fn machines(&self) -> impl crate::Machines + '_ {
            crate::over_runner(self)
        }

        fn machine_host(&self) -> impl crate::MachineHost + '_ {
            crate::over_runner(self)
        }

        fn ask(&self, program: &str, _args: &[String]) -> std::io::Result<crate::Output> {
            Err(std::io::Error::other(format!(
                "nothing runs here: {program}"
            )))
        }

        fn run(&self, program: &str, args: &[String]) -> std::io::Result<crate::Output> {
            self.ask(program, args)
        }

        fn credentials(&self, _repo: &str) -> Result<Box<dyn tehas_ports::Credentials>, String> {
            let i = self.at.get().min(self.calls.len() - 1);
            self.at.set(i + 1);
            match &self.calls[i] {
                Ok(()) => Ok(Box::new(FakeSite::new(&self.world))),
                Err(e) => Err(e.clone()),
            }
        }
    }

    /// The port's own line for a repository no row speaks for, with the
    /// prefix [`port_site::sites::UNITS`] standing first.
    fn units_refusal() -> String {
        format!(
            "{}no row names acme/w: its adapter host answers no credential call",
            port_site::sites::UNITS
        )
    }

    fn refuser(calls: Vec<Result<(), String>>, world: World) -> Refusing {
        Refusing {
            calls,
            at: std::cell::Cell::new(0),
            world,
        }
    }

    /// A credentials port that refuses with the port's own prefix says
    /// the row's and the units' cure, and drops the prefix the cure
    /// stands before.
    #[test]
    fn a_units_refusal_of_the_port_is_answered_with_the_cure() {
        let r = refuser(vec![Err(units_refusal())], World::new().named("acme/w"));
        let e = super::mint_of(&r, "acme/w", Scope::Files)
            .unwrap_err()
            .to_string();
        assert_eq!(
            e,
            "no row names acme/w: its adapter host answers no credential call. \
             Make the row and the units stand with sudo industry init --units-only, \
             then run the command again"
        );
    }

    /// A host of an earlier release does not know the call, and neither does
    /// a gateway of one: the site was never asked, so it is not named.
    #[test]
    fn a_call_the_host_does_not_know_names_its_age_and_not_the_site() {
        let o = super::Outcome::Refused(super::Refusal::Unsupported);
        let e = super::road_words("a token", &o);
        assert!(
            e.contains("the adapter host") && e.contains("too old"),
            "{e}"
        );
        assert!(!e.contains("the site"), "{e}");
        let o = super::Outcome::Refused(super::Refusal::Invalid);
        let e = super::road_words("a token", &o);
        assert!(e.contains("the site refused the call"), "{e}");
    }

    /// Any other refusal of the credentials port comes back as it came:
    /// the minting rewrites only the port's own never-stood line.
    #[test]
    fn any_other_refusal_of_the_port_comes_back_as_it_came() {
        let said = "the sockets of row ab12cd34 answer no connect";
        let r = refuser(vec![Err(said.to_owned())], World::new().named("acme/w"));
        assert_eq!(
            super::mint_of(&r, "acme/w", Scope::Files)
                .unwrap_err()
                .to_string(),
            said
        );
    }

    /// The road's own mint keeps the port's prefix whole on its way out,
    /// so a refusal of a row that never stood reaches the create's
    /// rewrite of it as the port said it.
    #[test]
    fn a_units_refusal_through_the_road_keeps_the_prefix_for_the_create() {
        let world = World::new()
            .named("acme/w")
            .with_app("acme-industry[bot]", &super::ROAD_GRANTS)
            .install("acme/w", "9876543210");
        let r = refuser(vec![Ok(()), Err(units_refusal())], world);
        let e = super::road_gate(&r, "acme/w").unwrap_err().to_string();
        assert_eq!(e, units_refusal(), "the create reads the prefix whole");
    }

    /// A credential port whose mint answers `scope` for `project`, whatever
    /// is asked.
    struct Other(Scope, &'static str);

    impl crate::create::Runner for Other {
        fn machines(&self) -> impl crate::Machines + '_ {
            crate::over_runner(self)
        }

        fn machine_host(&self) -> impl crate::MachineHost + '_ {
            crate::over_runner(self)
        }

        fn ask(&self, program: &str, _args: &[String]) -> std::io::Result<crate::Output> {
            panic!("{program} ran")
        }

        fn run(&self, program: &str, args: &[String]) -> std::io::Result<crate::Output> {
            self.ask(program, args)
        }

        fn credentials(&self, _repo: &str) -> Result<Box<dyn tehas_ports::Credentials>, String> {
            Ok(Box::new(OtherPort(self.0, self.1)))
        }
    }

    struct OtherPort(Scope, &'static str);

    impl tehas_ports::Reports for OtherPort {
        fn take_reports(&mut self) -> tehas_ports::Got<Vec<tehas_ports::Report>> {
            Ok(Vec::new())
        }
    }

    impl tehas_ports::Credentials for OtherPort {
        fn app(&mut self) -> tehas_ports::Got<tehas_ports::AppFacts> {
            Err(tehas_ports::Outcome::Forbidden)
        }

        fn is_group(&mut self, _: &tehas_ports::Login) -> tehas_ports::Got<bool> {
            Err(tehas_ports::Outcome::Forbidden)
        }

        fn mint(&mut self, _: Scope) -> tehas_ports::Got<tehas_ports::Minted> {
            Ok(tehas_ports::Minted::new(
                a_lent_token(),
                self.0,
                tehas_ports::ProjectName::new(self.1),
                tehas_ports::ProjectId::new("77"),
            ))
        }

        fn signed_in(
            &mut self,
            _: &tehas_ports::SignInCode,
            _: &tehas_ports::WebLink,
        ) -> tehas_ports::Got<tehas_ports::SignedIn> {
            Err(tehas_ports::Outcome::Forbidden)
        }

        fn app_made(
            &mut self,
            _: &tehas_ports::SetupCode,
        ) -> tehas_ports::Got<tehas_ports::AppMade> {
            Err(tehas_ports::Outcome::Forbidden)
        }
    }

    /// The token of a read is for its repository and its files alone: an
    /// answer for another is not used, and the refusal does not say it.
    #[test]
    fn a_token_of_another_repository_or_scope_is_not_used() {
        assert!(super::files_token(&Other(Scope::Files, "Acme/W"), "acme/w").is_ok());
        for (scope, project) in [
            (Scope::Files, "acme/other"),
            (Scope::Read, "acme/w"),
            (Scope::Full, "acme/w"),
        ] {
            let e = super::files_token(&Other(scope, project), "acme/w")
                .unwrap_err()
                .to_string();
            assert!(e.contains(project) && e.contains("is not used"), "{e}");
            assert!(!e.contains(a_lent_token().secret.expose()), "{e}");
        }
    }

    /// A credential port that mints nothing, over an App that is on the
    /// repository or not.
    struct Unminted {
        here: bool,
        cause: String,
    }

    impl crate::create::Runner for Unminted {
        fn machines(&self) -> impl crate::Machines + '_ {
            crate::over_runner(self)
        }
        fn machine_host(&self) -> impl crate::MachineHost + '_ {
            crate::over_runner(self)
        }
        fn ask(&self, _: &str, _: &[String]) -> std::io::Result<crate::Output> {
            panic!("a credential call starts no program");
        }

        fn run(&self, _: &str, _: &[String]) -> std::io::Result<crate::Output> {
            panic!("a credential call starts no program");
        }

        fn road_port(&self, _: &str) -> Result<Box<dyn super::RoadPort>, String> {
            Ok(Box::new(Unminted {
                here: self.here,
                cause: self.cause.clone(),
            }))
        }
    }

    impl super::RoadPort for Unminted {
        fn cause(&self) -> Option<&str> {
            Some(&self.cause)
        }
    }

    impl tehas_ports::Reports for Unminted {
        fn take_reports(&mut self) -> tehas_ports::Got<Vec<tehas_ports::Report>> {
            Ok(Vec::new())
        }
    }

    impl tehas_ports::Credentials for Unminted {
        fn app(&mut self) -> tehas_ports::Got<tehas_ports::AppFacts> {
            let app = World::new().account("acme-app[bot]", tehas_ports::Realm::CodeHost);
            let mut facts = tehas_ports::AppFacts::new(app, Vec::new(), Vec::new());
            facts.here = self.here;
            Ok(facts)
        }

        fn is_group(&mut self, _: &tehas_ports::Login) -> tehas_ports::Got<bool> {
            Err(tehas_ports::Outcome::Forbidden)
        }

        fn mint(&mut self, _: Scope) -> tehas_ports::Got<tehas_ports::Minted> {
            Err(super::Outcome::Unavailable {
                why: super::Passing::Server,
                sent: tehas_ports::Sent::Maybe,
            })
        }

        fn signed_in(
            &mut self,
            _: &tehas_ports::SignInCode,
            _: &tehas_ports::WebLink,
        ) -> tehas_ports::Got<tehas_ports::SignedIn> {
            Err(tehas_ports::Outcome::Forbidden)
        }

        fn app_made(
            &mut self,
            _: &tehas_ports::SetupCode,
        ) -> tehas_ports::Got<tehas_ports::AppMade> {
            Err(tehas_ports::Outcome::Forbidden)
        }
    }

    /// Where the App is not on the repository the refusal says that, and not
    /// that the site is down. A gateway that is busy says nothing of the App,
    /// and only its refusal is worth a minute's wait.
    #[test]
    fn a_files_token_refused_for_a_missing_app_says_so() {
        let refused = |here, cause: super::Cause| {
            let cause = cause.to_string();
            let e = super::files_token(&Unminted { here, cause }, "acme/w").unwrap_err();
            (e.is_busy(), e.to_string())
        };
        let (busy, said) = refused(false, super::Cause::Other);
        assert!(
            !busy && said.contains("is not installed on acme/w: install it"),
            "{said}"
        );
        assert!(!said.contains("the site is down"), "{said}");
        for (here, cause, waits) in [
            (true, super::Cause::Other, false),
            (false, super::Cause::Busy, true),
        ] {
            let (busy, said) = refused(here, cause);
            assert_eq!(busy, waits, "{said}");
            assert!(!said.contains("is not installed on"), "{said}");
        }
    }

    /// One call of a program: its name, its arguments and the environment it
    /// was given.
    type Ran = (String, Vec<String>, Vec<(String, String)>);

    /// git as a host has it, its answer the law's.
    struct Git {
        answer: Result<&'static str, (i32, &'static str)>,
        ran: std::cell::RefCell<Vec<Ran>>,
    }

    impl Git {
        fn says(answer: Result<&'static str, (i32, &'static str)>) -> Git {
            Git {
                answer,
                ran: Default::default(),
            }
        }
    }

    impl crate::create::Runner for Git {
        fn machines(&self) -> impl crate::Machines + '_ {
            crate::over_runner(self)
        }

        fn machine_host(&self) -> impl crate::MachineHost + '_ {
            crate::over_runner(self)
        }

        fn ask(&self, program: &str, _args: &[String]) -> std::io::Result<crate::Output> {
            panic!("{program} ran with this machine's own environment")
        }

        fn run(&self, program: &str, args: &[String]) -> std::io::Result<crate::Output> {
            self.ask(program, args)
        }

        fn ask_env(
            &self,
            program: &str,
            args: &[String],
            env: &[(String, String)],
        ) -> std::io::Result<crate::Output> {
            self.ran
                .borrow_mut()
                .push((program.to_owned(), args.to_vec(), env.to_vec()));
            let (status, stdout, stderr) = match self.answer {
                Ok(said) => (0, said, ""),
                Err((status, why)) => (status, "", why),
            };
            Ok(crate::Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: stderr.to_owned(),
                stderr_bytes: 0,
            })
        }
    }

    const TAGGED: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";
    const OBJECT: &str = "0123456789abcdef0123456789abcdef01234567";

    /// What a stranger is told of the tag `v1.0.0` of `acme/w`, the site
    /// beside it answering no ask for a tag, as the code host does one
    /// without an account.
    fn strangers_tag(git: &Git) -> Result<String, String> {
        let world = World::new().named("acme/w");
        let site: Arc<dyn Site> =
            Arc::new(tehas_ports::fake::Faulty::new(FakeSite::new(&world)).on(
                tehas_ports::fake::Op::CodeHost(tehas_ports::fake::CodeHostOp::ResolveTag),
                tehas_ports::fake::Fault::SignedOut,
            ));
        super::commit_of(git, &site, Actor::Anonymous, "acme/w", "v1.0.0")
    }

    /// A tag of a public repository is read with no account: git is asked,
    /// at the address the vetted entry names, with nothing of this machine's
    /// that could lend it one.
    #[test]
    fn a_stranger_is_told_a_tag_by_git_and_no_account_is_asked_for() {
        let git = Git::says(Ok(
            "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\trefs/tags/v1.0.0\n",
        ));
        assert_eq!(strangers_tag(&git).unwrap(), TAGGED);
        let ran = git.ran.borrow();
        let [(program, args, env)] = ran.as_slice() else {
            panic!("git is asked once: {ran:?}");
        };
        // The shell sets the bounds and becomes git, under its time limit.
        assert_eq!(program, "sh");
        assert_eq!(
            args.iter()
                .filter(|a| *a == argv_owners::GIT_PROGRAM)
                .count(),
            1,
            "{args:?}"
        );
        let entry = super::vetted_entry().unwrap();
        let url = format!("{}/acme/w.git", entry.git_origin().unwrap().1);
        assert!(
            args.ends_with(&[
                "ls-remote".to_owned(),
                "--".to_owned(),
                url,
                "refs/tags/v1.0.0".to_owned(),
                "refs/tags/v1.0.0^{}".to_owned(),
            ]),
            "{args:?}"
        );
        for config in [
            "credential.helper=",
            "protocol.allow=never",
            "protocol.https.allow=always",
        ] {
            assert!(args.iter().any(|a| a == config), "{config}: {args:?}");
        }
        // Another repository of the code host may have a new name.
        assert!(!args.iter().any(|a| a.contains("Redirect")), "{args:?}");
        for (name, value) in [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_ASKPASS", ""),
            ("HOME", "/nonexistent"),
        ] {
            assert!(
                env.contains(&(name.to_owned(), value.to_owned())),
                "{name}: {env:?}"
            );
        }
    }

    /// An annotated tag leads to its commit, whichever line comes first.
    #[test]
    fn an_annotated_tag_leads_a_stranger_to_its_commit() {
        for said in [
            "0123456789abcdef0123456789abcdef01234567\trefs/tags/v1.0.0\n\
             3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\trefs/tags/v1.0.0^{}\n",
            "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\trefs/tags/v1.0.0^{}\n\
             0123456789abcdef0123456789abcdef01234567\trefs/tags/v1.0.0\n",
        ] {
            let got = strangers_tag(&Git::says(Ok(said))).unwrap();
            assert_eq!(got, TAGGED, "{said}");
            assert_ne!(got, OBJECT);
        }
    }

    /// What git answers is checked before it is used: the asked name and no
    /// other, a full commit, and one answer.
    #[test]
    fn an_answer_that_names_no_commit_of_the_tag_is_refused() {
        for (said, why) in [
            ("", "neither a full commit nor a tag of it"),
            // A branch of that name, and refs that only end in the tag's.
            (
                "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\trefs/heads/v1.0.0\n\
                 3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\trefs/heads/refs/tags/v1.0.0\n\
                 3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\trefs/tags/v1.0.0-rc.1\n",
                "neither a full commit nor a tag of it",
            ),
            ("3f2a9c1\trefs/tags/v1.0.0\n", "no full commit"),
            ("../../x\trefs/tags/v1.0.0\n", "no full commit"),
            ("refs/tags/v1.0.0\n", "does not read"),
            (
                "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\trefs/tags/v1.0.0^{}\n",
                "does not read",
            ),
            (
                "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b\trefs/tags/v1.0.0\n\
                 0123456789abcdef0123456789abcdef01234567\trefs/tags/v1.0.0\n",
                "twice",
            ),
        ] {
            let e = strangers_tag(&Git::says(Ok(said))).unwrap_err();
            assert!(e.contains(why), "{said:?}: {e}");
            assert!(e.contains("\"v1.0.0\" of acme/w"), "{e}");
        }
        let e = strangers_tag(&Git::says(Err((
            128,
            "fatal: unable to access 'x': Connection refused",
        ))))
        .unwrap_err();
        assert!(
            e.contains("fatal: unable to access 'x': Connection refused"),
            "{e}"
        );
    }

    /// A full commit asks nobody, and the lent eye asks the port as before:
    /// git is a stranger's road alone.
    #[test]
    fn git_is_asked_for_a_strangers_tag_alone() {
        let world = World::new().named("acme/w").private();
        let commit = world.push("main", "skills", "someone");
        let _ = world.clone().tag("v1.0.0", &commit);
        let site: Arc<dyn Site> = Arc::new(FakeSite::new(&world));
        let git = Git::says(Err((1, "git is not asked")));
        let files = Actor::Ours(Scope::Files);
        for (by, git_ref, want) in [
            (files, "v1.0.0", commit.as_str()),
            (Actor::Anonymous, TAGGED, TAGGED),
        ] {
            let got = super::commit_of(&git, &site, by, "acme/w", git_ref).unwrap();
            assert_eq!(got, want);
        }
        assert!(git.ran.borrow().is_empty());
        assert_eq!(world.sent_by(&Actor::Anonymous), 0);
    }

    /// A repository shown to a stranger is read with no minted token at
    /// all: the stranger's view answers, the minting is never reached.
    #[test]
    fn a_repository_readable_by_a_stranger_is_never_minted_a_token() {
        let world = World::new()
            .named("acme/w")
            .with_app("acme-industry[bot]", &super::ROAD_GRANTS)
            .install("acme/w", "9876543210")
            .release("v1.0.0", &[("t.tgz", b"the tarball" as &[u8])]);
        let minter = Minting {
            world: world.clone(),
            asked: std::cell::RefCell::new(Vec::new()),
        };
        let minted = std::cell::Cell::new(false);
        let minted_in = &minted;
        let (got, shown) = files_site_with(
            "acme/w",
            || Ok(Arc::new(FakeSite::new(&world)) as Arc<dyn Site>),
            |site| shown_to_stranger(site, "acme/w"),
            || {
                minted_in.set(true);
                super::files_token(&minter, "acme/w")
            },
            |_| unreachable!("a shown repository stands no lent child"),
        )
        .expect("the stranger's site answers");
        assert!(shown, "a stranger sees it");
        assert_eq!(
            files_actor(shown),
            Actor::Anonymous,
            "the read rides the stranger's eye"
        );
        assert!(!minted.get(), "the minting was never reached");
        assert!(world.minted().is_empty(), "no token minted for the read");
        assert_eq!(world.sent_by(&Actor::Ours(Scope::Files)), 0);
        let dir = testing::TestDir::new("provision-shown-not-minted");
        let names = ["t.tgz".to_owned()];
        super::download_release_as(&got, files_actor(shown), "acme/w", "v1.0.0", &names, &dir)
            .unwrap();
        assert_eq!(std::fs::read(dir.join("t.tgz")).unwrap(), b"the tarball");
        assert!(minter.asked.borrow().is_empty(), "no command line");
    }

    /// Of all the causes a host names, four pass, and none that refuses the
    /// ask or needs a person does (tehas-app/tehas-industry#3214).
    #[test]
    fn four_causes_of_the_road_pass_and_no_other() {
        use super::{Cause, Outcome, Passing, passes_on_road};
        let failed = Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: tehas_ports::Sent::Maybe,
        };
        for (cause, want) in [
            (Cause::Busy, true),
            (Cause::Supplier, true),
            (Cause::Down, true),
            (Cause::Other, true),
            (Cause::KeyMismatch, false),
            (Cause::CertificateMissing, false),
            (Cause::CertificateExpired, false),
            (Cause::CertificateRefused, false),
            (Cause::NoAddress, false),
            (Cause::Unformed, false),
            (Cause::Destination, false),
            (Cause::NotInstalled, false),
            (Cause::NotAllowed, false),
            (Cause::NotServed, false),
            (Cause::MintFailed, false),
        ] {
            let word = cause.to_string();
            let got = passes_on_road(&failed, Some(&word));
            assert_eq!(got, want.then_some(word), "{cause:?}");
            assert_eq!(
                passes_on_road(&Outcome::Forbidden, Some(&cause.to_string())),
                None,
                "a refusal never passes, whatever is named beside it"
            );
        }
    }

    /// The files token's failure keeps its mark through every word put over
    /// it, and a read asked once says it as before.
    #[test]
    fn a_failed_mint_keeps_its_cause_and_one_ask_adds_no_words() {
        let (shown_site, _) = asked_sites();
        let busy = super::Outcome::Unavailable {
            why: super::Passing::Unreachable,
            sent: tehas_ports::Sent::Maybe,
        };
        let asked = || {
            files_site_with(
                "acme/w",
                || Ok(shown_site.clone()),
                |_| Ok(false),
                || Err(super::mint_failed("acme/w", &busy, Some("upstream busy"))),
                |_| unreachable!("a failed mint lends nothing"),
            )
            .map(|_| ())
        };
        let r = refuser(Vec::new(), World::new());
        let mut said = Vec::new();
        let mut say = |l: &str| said.push(l.to_owned());
        let once = super::FirstReads::once(&r)
            .ask(&mut say, asked)
            .unwrap_err();
        assert_eq!(once, asked().unwrap_err().to_string());
        super::FirstReads::before_a_change(&r)
            .ask(&mut say, asked)
            .unwrap_err();
        assert_eq!(
            said.first().map(String::as_str),
            Some(
                "a token of the adapter's app for acme/w: upstream busy; trying again in 30s (2 of 4)"
            )
        );
        assert_eq!(said.len(), 3, "nothing said for the read asked once");
    }

    /// The runner of a host's command ends a wait once it is interrupted, and
    /// one that is not interrupted lasts its time.
    #[test]
    fn a_wait_between_tries_hears_the_interrupt() {
        use std::time::{Duration, Instant};
        let r = crate::create::OnProject::new(None);
        let short = Duration::from_millis(300);
        let began = Instant::now();
        crate::create::Runner::pause_or_stop(&r, short);
        assert!(began.elapsed() >= short, "a wait is waited to its end");

        let stop = r.interrupted.clone();
        let (began, mut tries) = (Instant::now(), 0);
        let presses = std::thread::spawn(move || {
            std::thread::sleep(short);
            stop.set(Instant::now()).unwrap();
        });
        let e = super::FirstReads::before_a_change(&r)
            .ask(&mut |_: &str| {}, || -> Result<(), _> {
                tries += 1;
                Err(super::Unanswered::busy())
            })
            .unwrap_err();
        let took = began.elapsed();
        presses.join().unwrap();
        assert!(took >= short && took < Duration::from_secs(2), "{took:?}");
        assert!(e.starts_with("interrupted before: another try of "), "{e}");
        assert_eq!(tries, 1);
    }

    /// A row's host that knows the App and fails every other call for the
    /// cause `upstream busy`, the question about the App too once told so.
    #[derive(Default)]
    struct BusyHost {
        app_fails: std::sync::atomic::AtomicBool,
    }

    impl tehas_adapter_api::credential::CredentialHost for BusyHost {
        fn credential(
            &self,
            _socket: super::Socket,
            method: tehas_adapter_api::credential::Method,
            _args: &tehas_adapter_api::credential::Args,
            _for_project: Option<&str>,
            _at: Option<At>,
            desk: &tehas_adapter_api::lend::Desk,
        ) -> Result<tehas_adapter_api::frame::Item, super::Outcome> {
            use std::sync::atomic::Ordering;
            use tehas_adapter_api::credential::{Method, end_app};
            use tehas_adapter_api::words::Keys as _;
            use tehas_ports::{Account, AccountKind, AppFacts, Login, Realm};
            if matches!(method, Method::App) && !self.app_fails.load(Ordering::SeqCst) {
                let login = Login::new("acme-industry-app");
                let account = Account::new(Realm::CodeHost, login, AccountKind::Bot);
                let grants = super::ROAD_GRANTS
                    .map(|(p, l)| (p.to_owned(), l.to_owned()))
                    .to_vec();
                let mut facts = AppFacts::new(account, grants, Vec::new());
                facts.here = true;
                return Ok(end_app(&facts));
            }
            desk.clone().failed(super::Cause::Busy);
            Err(super::Outcome::Unavailable {
                why: super::Passing::Unreachable,
                sent: tehas_ports::Sent::Maybe,
            })
        }
    }

    /// The cause a row's host names travels the whole of the shipped road,
    /// from the row's socket through the runners a create runs on to each
    /// call of the road, and marks the failure as one that passes.
    #[test]
    fn the_cause_of_a_rows_host_reaches_every_call_of_the_road() {
        use crate::create::{LAW_ROWS, OnProject, Runner, System};
        use std::os::unix::fs::PermissionsExt as _;
        use std::sync::atomic::Ordering;
        use tehas_adapter_api::{lend, serve, sockets};

        fn cause<T>(got: Result<T, super::Unanswered>) -> Option<String> {
            got.err().and_then(|e| e.passing).map(|(_, cause)| cause)
        }
        fn causes(r: &impl Runner, host: &BusyHost) -> [(&'static str, Option<String>); 5] {
            host.app_fails.store(false, Ordering::SeqCst);
            let minting = [
                ("the gate", cause(super::road_gate(r, "acme/w"))),
                ("a mint", cause(super::mint_of(r, "acme/w", Scope::Read))),
                ("the files token", cause(super::files_token(r, "acme/w"))),
            ];
            host.app_fails.store(true, Ordering::SeqCst);
            let [gate, mint, files] = minting;
            let facts = cause(super::app_facts(r, "acme/w"));
            let login = cause(super::industry_login(r, "acme/w"));
            [
                gate,
                mint,
                files,
                ("the facts", facts),
                ("the login", login),
            ]
        }

        let dir = testing::TestDir::new("road-cause");
        std::fs::write(
            dir.join("rows.json"),
            r#"{"api": 1, "rows": [{"id": "1234abcd", "place": "host", "repository": "acme/w"}]}"#,
        )
        .unwrap();
        let sock = dir.join("1234abcd").join("sock");
        std::fs::create_dir_all(&sock).unwrap();
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o700)).unwrap();
        let listener = sockets::bind(&sock)
            .expect("the sockets bind")
            .into_bound()
            .into_iter()
            .find_map(|(bound, l)| (bound == super::Socket::Console).then_some(l))
            .expect("the console's listener");
        LAW_ROWS.set(dir.to_path_buf());
        let host = BusyHost::default();
        let done = std::sync::atomic::AtomicBool::new(false);
        let told = std::thread::scope(|s| {
            s.spawn(|| {
                let site = FakeSite::new(&World::new());
                while !done.load(Ordering::SeqCst) {
                    let (stream, _) = listener.accept().expect("a connection");
                    let desk = lend::Desk::new(lend::RENEW);
                    let console = super::Socket::Console;
                    serve::answer_credentials(stream, console, &site, &desk, None, Some(&host));
                }
            });
            let told = [
                ("System", causes(&System, &host)),
                ("OnProject", causes(&OnProject::new(None), &host)),
            ];
            // One connection more wakes the host, which then ends.
            done.store(true, Ordering::SeqCst);
            let woken =
                std::os::unix::net::UnixStream::connect(sock.join(super::Socket::Console.name()));
            drop(woken.expect("the host's socket"));
            told
        });
        for (runner, causes) in told {
            for (call, cause) in causes {
                assert_eq!(
                    cause.as_deref(),
                    Some("upstream busy"),
                    "{call} on {runner}"
                );
            }
        }
    }
}
