//! The sites of one program: the rows file read, the sockets of its rows
//! reached, and the words the host gives kept (DS2, 3.10). One `Sites`
//! per process, cheap to clone. [`Sites::site`] gives a site that holds
//! no connection: a pass is made by `until`, which takes one of the row's
//! four slots and answers nothing from a fifth pass. The handles of a
//! pass connect on first use, over the socket the actor's scope names,
//! and the site questions ask the host once and keep what it answers.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use sha2::{Digest as _, Sha256};
use tehas_adapter_api::credential::AdapterCredentials;
use tehas_adapter_api::site::{AdapterSite, Lender};
use tehas_adapter_api::sockets::{Serve, Socket};
use tehas_ports::{
    Account, Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites,
    GitRemote, Got, Identity, Mark, Marker, MeterRow, Named, Outcome, Passing, ProjectName, Realm,
    Scope, Sent, Site, SitePage, TicketWrites, Tickets, Token, WebLink,
};

use crate::entry::Adapter;
use crate::rows::{ROWS, Rows};

/// The tehas state folder: a row's sockets stand in `<root>/<id>/sock`.
const STATE: &str = "/var/lib/tehas";

/// Passes at once one process holds on one row. A fifth waits until its
/// own deadline and then answers nothing.
const SLOTS: usize = 4;

/// Passes at once a program of the agent's user holds on one row. The
/// host gives the agent three of its places, and one pass holds two, its
/// reading connection and its writing one, beside the row's kept site: a
/// second pass waits for the first, as a fifth does for the four.
const AGENT_SLOTS: usize = 1;

/// The folder of a row's agent socket, beside its `sock`.
const AGENT_DIR: &str = "agent";

/// Where the passwd file stands, whose row names the agent's user.
const PASSWD: &str = "/etc/passwd";

/// The length of the pass a handle asked of a row's site directly gets: no
/// write through that handle goes out later.
pub const PASS: Duration = Duration::from_secs(120);

/// The prefix the credential opener puts on the refusals that mean the
/// units never stood: no rows file to read, no state folder, no row
/// naming the repository, the sockets not coming up within the bound a
/// host start takes. A caller reading it knows the thing to do is make
/// the row and the units stand, not to look for a half answer. The
/// refusals over a standing row carry no prefix, and neither does the
/// vetted entry's own refusal, which comes before the sockets were
/// looked at.
pub const UNITS: &str = "units: ";

/// Whether a refusal of [`Sites::open`] or [`Sites::at`] says the units
/// never stood: the rows file does not read, or the tehas state folder
/// is no folder. Such a host was never made ready, and its run must
/// hear the command that makes the row and the units stand, never that
/// they stand.
pub fn never_stood(e: &str) -> bool {
    e.contains("the rows file") || e.contains("the tehas state folder")
}

/// The road's words for a refusal of the opener itself: a state that
/// never stood comes first prefixed [`UNITS`], before the repository's
/// own words, so the create tells the operator the command that makes
/// the row and the units stand instead of claiming they stand; any
/// other refusal keeps the repository's words alone.
pub fn open_words(repo: &str, e: String) -> String {
    if never_stood(&e) {
        format!("{UNITS}{repo}: {e}")
    } else {
        format!("{repo}: {e}")
    }
}

/// A failed connect is tried again after this, doubling to this bound,
/// for at most the whole, and never past the pass's deadline.
const RETRY_FIRST: Duration = Duration::from_millis(100);
const RETRY_MAX: Duration = Duration::from_secs(1);
const RETRY_END: Duration = Duration::from_secs(5);

/// The answer of a handle whose host could not be reached: nothing was
/// sent (10.7).
const UNREACHABLE: Outcome = Outcome::Unavailable {
    why: Passing::Unreachable,
    sent: Sent::No,
};

/// The answer past a pass's deadline, and of a fifth pass of a row: no
/// request of its own was made.
const TIMEOUT: Outcome = Outcome::Unavailable {
    why: Passing::Timeout,
    sent: Sent::No,
};

/// The sites of one program. Cheap to clone; one per process.
#[derive(Clone)]
pub struct Sites {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Sites {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sites")
            .field("rows", &self.inner.rows_path)
            .field("state", &self.inner.state_root)
            .finish()
    }
}

/// What one process knows of the rows: read once per file version, with
/// the row's slots, the bot's id and the host's first words kept beside.
struct Inner {
    /// Where the rows file stands.
    rows_path: PathBuf,
    /// The tehas state folder, whose rows' folders hold the sockets.
    state_root: PathBuf,
    /// The last read rows with the file version they were read at.
    read: Mutex<Option<Read>>,
    /// Pass slots held, by row id.
    slots: Mutex<HashMap<String, usize>>,
    /// Woken when a pass ends and frees its slot.
    ready: Condvar,
    /// The acting bot's account id; 0 names none.
    bot: AtomicU64,
    /// The words the host gave first, kept for the process's life. An
    /// empty answer is not kept.
    marks: Mutex<HashMap<Mark, String>>,
    markers: Mutex<HashMap<Marker, String>>,
    /// The site of the row's own questions, connected once and kept.
    asking: Mutex<HashMap<String, Arc<dyn Site>>>,
    /// The workshop's lender of persons, when the program gave one: it
    /// answers the person of a session for a press. None lends no
    /// person's token, and such a call answers signed-out with nothing
    /// sent.
    person: std::sync::OnceLock<Arc<dyn Lender>>,
    /// Whether these are the agent's sites ([`Sites::agent_at`]).
    agent: bool,
}

/// The rows with the file version they were read at.
struct Read {
    version: FileVersion,
    rows: Arc<Rows>,
}

/// A file's version: its length and the time it was last written.
#[derive(PartialEq, Eq)]
struct FileVersion {
    len: u64,
    modified: SystemTime,
}

impl FileVersion {
    fn of(path: &Path) -> Result<FileVersion, String> {
        let meta = std::fs::metadata(path)
            .map_err(|e| format!("the rows file {} does not read: {e}", path.display()))?;
        let modified = meta.modified().map_err(|e| {
            format!(
                "the rows file {} names no time it was written: {e}",
                path.display()
            )
        })?;
        Ok(FileVersion {
            len: meta.len(),
            modified,
        })
    }
}

/// The hidden `--adapter-rows <path>` of a test's host, and the arguments
/// without it: no verb parses this one, so each program cuts it before any
/// verb sees its arguments. Given twice, or given without a value, the
/// Err is the reason the program prints and exits 64 on before it opens a
/// socket, a file or a child.
pub fn adapter_rows(
    args: impl Iterator<Item = String>,
) -> Result<(Vec<String>, Option<PathBuf>), String> {
    let mut rest = Vec::new();
    let mut rows: Option<PathBuf> = None;
    let mut it = args;
    while let Some(a) = it.next() {
        if a != "--adapter-rows" {
            rest.push(a);
            continue;
        }
        if rows.is_some() {
            return Err("--adapter-rows is given twice".to_owned());
        }
        let given = it.next().ok_or("--adapter-rows needs a value")?;
        rows = Some(PathBuf::from(given));
    }
    Ok((rest, rows))
}

/// The user of every agent session of the workshop's container before each
/// factory's had their own ([`is_mill_user`]).
pub const AGENT_USER: &str = "workshop-agent";

/// The identifier a factory's own sessions go by in the workshop's container:
/// the first eight hex digits of the sum of `mill/<factory>`, as a row's is of
/// its place and its repository.
pub fn mill_id(factory: &str) -> String {
    let sum = format!("{:x}", Sha256::digest(format!("mill/{factory}")));
    sum.chars().take(8).collect()
}

/// Whether `name` is that of the user of one factory's agent sessions in the
/// workshop's container: `mill-` and the factory's eight hex digits.
pub fn is_mill_user(name: &str) -> bool {
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    name.strip_prefix("mill-")
        .is_some_and(|id| id.len() == 8 && id.bytes().all(hex))
}

/// The variable by which the workshop's unit names the factories whose queue has
/// a socket. It stands in the drop-in that hands the sockets over, so the two
/// change together.
pub const MILLS_ENV: &str = "INDUSTRY_WORKSHOP_MILLS";

/// Whether `uid` is an agent's user, whose programs reach a row by the
/// agent's socket alone (DS2 3.6), as `passwd` (`/etc/passwd` text) names it:
/// a row of such a name, with that uid. A file with no such row names no
/// agent.
pub fn is_agent(passwd: &str, uid: u32) -> bool {
    passwd.lines().any(|line| {
        let mut fields = line.split(':');
        fields
            .next()
            .is_some_and(|name| name == AGENT_USER || is_mill_user(name))
            && fields.nth(1).and_then(|u| u.parse::<u32>().ok()) == Some(uid)
    })
}

/// Whether this process runs as an agent's user: its own uid, as the
/// kernel gives it in the owner of `/proc/self`, against the passwd file.
/// Nothing it was told decides it. A process that cannot say is not the
/// agent's, and the folder of the five then keeps it out on its own.
fn runs_as_agent() -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(me) = std::fs::metadata("/proc/self") else {
        return false;
    };
    std::fs::read_to_string(PASSWD).is_ok_and(|passwd| is_agent(&passwd, me.uid()))
}

/// The scope word an agent's handle is opened with, and its actor: `read`
/// for a reading handle and the site's own questions, `agent` for every
/// other (DS2 3.6). The host refuses any other word on the agent's socket,
/// and a word its actor does not agree with.
pub(crate) fn agent_word(write: bool) -> Scope {
    if write { Scope::Agent } else { Scope::Read }
}

impl Sites {
    /// The sites of a host program: the rows file at [`ROWS`] and the
    /// tehas state folder. Err, in plain words the caller exits 78 on:
    /// the file does not read, or the state folder is no folder.
    ///
    /// A program of an agent's user ([`is_agent`]) gets the agent's
    /// sites ([`Self::agent_at`]): it reaches a row by the agent's socket
    /// alone.
    pub fn open() -> Result<Sites, String> {
        if runs_as_agent() {
            Sites::agent_at(ROWS, STATE)
        } else {
            Sites::at(ROWS, STATE)
        }
    }

    /// The sites of the agent's user (DS2 3.6): every row is reached by
    /// its agent's socket, in the folder `agent` beside its `sock`, and by
    /// no socket of the five. A reading handle and the site's questions go
    /// as `read`, every other handle as `agent`, whatever actor the program
    /// names, and no person's token is lent. One pass at a time holds a
    /// row ([`AGENT_SLOTS`]), and the credential port is refused.
    pub fn agent_at(
        rows_path: impl Into<PathBuf>,
        state_root: impl Into<PathBuf>,
    ) -> Result<Sites, String> {
        let sites = Sites::made(rows_path.into(), state_root.into(), true)?;
        Ok(sites)
    }

    /// The road's credential opener on the shipped paths: the sites of
    /// this host, then the credential port of `repo` under the vetted
    /// `adapter`. A refusal of the opener itself that says the units
    /// never stood comes prefixed [`UNITS`] through [`open_words`], so
    /// the create names the command that makes them stand instead of
    /// claiming they stand.
    pub fn open_credentials(repo: &str, adapter: &Adapter) -> Result<AdapterCredentials, String> {
        Sites::open_credentials_at(ROWS, STATE, repo, adapter)
    }

    /// [`Self::open_credentials`] with the paths of a law's own folder:
    /// the real opener, so a law drives it with the rows file absent
    /// and the state folder missing instead of over a scripted line.
    pub fn open_credentials_at(
        rows_path: impl Into<PathBuf>,
        state_root: impl Into<PathBuf>,
        repo: &str,
        adapter: &Adapter,
    ) -> Result<AdapterCredentials, String> {
        let sites = Sites::at(rows_path, state_root).map_err(|e| open_words(repo, e))?;
        sites.credentials(repo, adapter)
    }

    /// The sites of a program whose rows file and state folder stand
    /// elsewhere: the test host's folder, which a program under test is
    /// pointed at by the hidden `--adapter-rows` argument.
    pub fn at(
        rows_path: impl Into<PathBuf>,
        state_root: impl Into<PathBuf>,
    ) -> Result<Sites, String> {
        Sites::made(rows_path.into(), state_root.into(), false)
    }

    fn made(rows_path: PathBuf, state_root: PathBuf, agent: bool) -> Result<Sites, String> {
        let rows = Arc::new(Rows::read(&rows_path)?);
        let version = FileVersion::of(&rows_path)?;
        if !state_root.is_dir() {
            return Err(format!(
                "the tehas state folder {} is no folder",
                state_root.display()
            ));
        }
        Ok(Sites {
            inner: Arc::new(Inner {
                rows_path,
                state_root,
                read: Mutex::new(Some(Read { version, rows })),
                slots: Mutex::new(HashMap::new()),
                ready: Condvar::new(),
                bot: AtomicU64::new(0),
                marks: Mutex::new(HashMap::new()),
                markers: Mutex::new(HashMap::new()),
                asking: Mutex::new(HashMap::new()),
                person: std::sync::OnceLock::new(),
                agent,
            }),
        })
    }

    /// From now on `lender` answers the person of the workshop's sessions
    /// to the adapter hosts: a handle opened as a person asks it for their
    /// token at every call, and a key of no session answers signed-out with
    /// nothing sent (I-P15b, #2926). A second lender is refused: the first
    /// one holds.
    pub fn lend_people(&self, lender: Arc<dyn Lender>) {
        let _ = self.inner.person.set(lender);
    }

    /// The site of `repo` (`owner/name`, any case): a `Site` that holds
    /// no connection. The rows file is read again when it has changed, so
    /// a factory added later is found without a restart. Err, in plain
    /// words: no row names the repository.
    pub fn site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        self.site_of_passes(repo, PASS)
    }

    /// [`Self::site`] with the length of its own passes given, so a law
    /// waits out a short one.
    pub(crate) fn site_of_passes(
        &self,
        repo: &str,
        pass: Duration,
    ) -> Result<Arc<dyn Site>, String> {
        let want = repo.trim().to_lowercase();
        let rows = self.inner.rows().map_err(|e| format!("{UNITS}{e}"))?;
        match rows
            .rows
            .iter()
            .find(|row| row.repository.to_lowercase() == want)
        {
            Some(row) => Ok(Arc::new(RepoSite {
                inner: Arc::clone(&self.inner),
                id: row.id.clone(),
                pass,
                realms: OnceLock::new(),
            })),
            None => Err(format!("no row names {repo}")),
        }
    }

    /// The credential opener (the ruling of the real adapter host's
    /// wiring): the credential port of `repo` over the sockets of its
    /// row. The folder comes from the row alone — it is found by the
    /// row's id under the state folder, and `TEHAS_ADAPTER_SOCK_DIR` is
    /// the vendored child's test door, read by no caller of this crate.
    /// The vetted `adapter` gates the opening: an entry that marks no
    /// origin as one a credential may ride keeps the fail-closed
    /// refusal. The port holds no key: the answerer is `None`, so the
    /// host answers the App's assertion from the holder it stands with
    /// itself, and no program of the caller opens the App key. Each
    /// call is one connection and one instance of the port, with
    /// nothing kept between two (the vendored `AdapterCredentials`'s
    /// own rule), every call bound by the vendored caller's twenty
    /// seconds. A row whose host has only just been started is waited
    /// for: the opener tries the connect, the missing folder included,
    /// up to the bound the vendored child names for a start, and no
    /// longer. The sockets admit any process of the instance's login
    /// user, named by `TEHAS_ADAPTER_LOGIN_UID`: the peer rule is the
    /// host's and is not widened here. Err, in plain words, fail-closed.
    /// The two refusals that mean the row or its sockets never stood
    /// come first prefixed [`UNITS`], so the caller can tell them from a
    /// refusal over standing units: no row names the repository, or the
    /// row's sockets did not come up within the bound. The entry's own
    /// refusal, that it marks no origin a credential may ride, is
    /// refused before the sockets were looked at and carries no prefix:
    /// a new run changes nothing there and nobody has seen the units
    /// stand.
    pub fn credentials(&self, repo: &str, adapter: &Adapter) -> Result<AdapterCredentials, String> {
        self.credentials_for(repo, adapter, tehas_adapter_api::child::START)
    }

    /// [`Self::credentials`] for a caller that waits at most `bound` for
    /// the row's sockets.
    pub fn credentials_for(
        &self,
        repo: &str,
        adapter: &Adapter,
        bound: Duration,
    ) -> Result<AdapterCredentials, String> {
        let start = Instant::now();
        self.credentials_within(repo, adapter, bound, &mut || {
            std::thread::sleep(RETRY_FIRST);
            start.elapsed()
        })
    }

    /// Whether the console socket of `repo`'s row takes a connection now.
    /// One look, with nothing sent and no waiting for a host that starts.
    pub fn takes_calls(&self, repo: &str) -> bool {
        let want = repo.trim().to_lowercase();
        self.inner.rows().is_ok_and(|rows| {
            let mut rows = rows.rows.iter();
            let row = rows.find(|row| row.repository.to_lowercase() == want);
            row.is_some_and(|row| {
                let sock = self.inner.sock_dir(&row.id).join(Socket::Console.name());
                std::os::unix::net::UnixStream::connect(sock).is_ok()
            })
        })
    }

    /// [`Self::credentials`] with its waiting told by an injected clock:
    /// each round asks `standing` whether the console socket answers a
    /// connect, and asks `clock` for the seconds gone so far. The
    /// production opener sleeps between rounds; a law hands a clock that
    /// only moves, so a socket that comes late is met without a test
    /// ever waiting. Err keeps [`UNITS`] on the two refusals that mean
    /// the row or its sockets never stood; the entry's own refusal, that
    /// it marks no origin a credential may ride, comes before the
    /// sockets were looked at and carries no prefix.
    pub(crate) fn credentials_within(
        &self,
        repo: &str,
        adapter: &Adapter,
        bound: Duration,
        clock: &mut dyn FnMut() -> Duration,
    ) -> Result<AdapterCredentials, String> {
        if self.inner.agent {
            return Err(format!(
                "{repo}: the agent's socket serves no credential call, and an agent session asks none"
            ));
        }
        let want = repo.trim().to_lowercase();
        // A rows file that vanished under a standing opener is a state
        // that never stood too: its refusal gets the [UNITS] prefix
        // like the opener's own, so the never-stood states are whole.
        let rows = self.inner.rows().map_err(|e| format!("{UNITS}{e}"))?;
        let row = rows
            .rows
            .iter()
            .find(|row| row.repository.to_lowercase() == want)
            .ok_or_else(|| {
                format!("{UNITS}no row names {repo}: its adapter host answers no credential call")
            })?;
        if !adapter.origins.iter().any(|origin| origin.credential) {
            return Err(format!(
                "{}: the vetted entry marks no origin a credential may ride: {repo} keeps its credential calls refused",
                adapter.name
            ));
        }
        let dir = self.inner.sock_dir(&row.id);
        let sock = dir.join(Socket::Console.name());
        loop {
            if std::os::unix::net::UnixStream::connect(&sock).is_ok() {
                break;
            }
            if clock() >= bound {
                return Err(format!(
                    "{UNITS}the sockets of row {} do not answer a connect under {} within the bound a host start takes: its adapter host is not standing",
                    row.id,
                    dir.display()
                ));
            }
        }
        let lender: Arc<dyn Lender> = Arc::new(Resolved {
            way: Way::Caller(Socket::Console),
            listener: self.inner.listener(),
            people: self.inner.person.get().cloned(),
        });
        Ok(AdapterCredentials::new(&dir, Socket::Console, lender, None))
    }

    /// The repositories the rows name, in the file's order.
    pub fn repositories(&self) -> Vec<String> {
        self.inner
            .rows()
            .map(|rows| rows.rows.iter().map(|row| row.repository.clone()).collect())
            .unwrap_or_default()
    }

    /// The acting bot's account id: every later handle of every site
    /// names it to its host, so an account is the factory's own by its
    /// id. A site already connected keeps the id it connected under.
    pub fn bot(&self, id: u64) {
        self.inner.bot.store(id, Ordering::Relaxed);
    }
}

impl Inner {
    /// The rows, read again when the file's version has changed.
    fn rows(&self) -> Result<Arc<Rows>, String> {
        let mut held = self.read.lock().expect("the rows");
        let version = FileVersion::of(&self.rows_path)?;
        if let Some(read) = held.as_ref()
            && read.version == version
        {
            return Ok(Arc::clone(&read.rows));
        }
        let rows = Arc::new(Rows::read(&self.rows_path)?);
        *held = Some(Read {
            version,
            rows: Arc::clone(&rows),
        });
        Ok(rows)
    }

    /// The folder of `id`'s sockets.
    fn sock_dir(&self, id: &str) -> PathBuf {
        self.state_root.join(id).join("sock")
    }

    /// The folder of `id`'s agent socket, beside its `sock`.
    fn agent_dir(&self, id: &str) -> PathBuf {
        self.state_root.join(id).join(AGENT_DIR)
    }

    /// The way the site's own questions go: the console's socket, or the
    /// agent's as `read`.
    fn asking_way(&self) -> Way {
        if self.agent {
            Way::Agent(agent_word(false))
        } else {
            Way::Caller(Socket::Console)
        }
    }

    /// The pass slots one row has.
    fn slots(&self) -> usize {
        if self.agent { AGENT_SLOTS } else { SLOTS }
    }

    /// The listener's name and addresses, as the rows hold them.
    fn listener(&self) -> Option<(String, Vec<IpAddr>)> {
        let held = self.read.lock().expect("the rows");
        held.as_ref()?
            .rows
            .listener
            .clone()
            .map(|l| (l.name, l.addresses))
    }

    /// The site of the row's own questions, connected once and kept, as
    /// one question sees it: its deadline is `pass` from now. The kept
    /// site has none, since a view keeps the earlier of two deadlines: one
    /// kept with the first question would end every question after it.
    /// None: its host could not be reached.
    fn ask_site(&self, id: &str, pass: Duration) -> Option<Arc<dyn Site>> {
        let until = ends(pass);
        if let Some(site) = self.asked(id) {
            return Some(site.until(until));
        }
        let site = connect(self, id, self.asking_way(), None).ok()?;
        self.asking
            .lock()
            .expect("the asking")
            .insert(id.to_string(), Arc::clone(&site));
        Some(site.until(until))
    }

    /// The row's question site, where one is already connected.
    fn asked(&self, id: &str) -> Option<Arc<dyn Site>> {
        self.asking.lock().expect("the asking").get(id).cloned()
    }
}

/// When a pass of the length `pass` that starts now ends.
fn ends(pass: Duration) -> At {
    At::new(net::now() + pass.as_secs() as i64)
}

/// One of the row's four pass slots, waiting until `until` for a free
/// one. None: the fifth pass waited out its deadline.
fn take_slot(inner: &Arc<Inner>, id: &str, until: At) -> Option<Arc<Slot>> {
    let mut held = inner.slots.lock().expect("the slots");
    loop {
        let used = held.entry(id.to_string()).or_insert(0);
        if *used < inner.slots() {
            *used += 1;
            return Some(Arc::new(Slot {
                inner: Arc::clone(inner),
                id: id.to_string(),
            }));
        }
        let left = deadline_left(Some(until));
        if left.is_zero() {
            return None;
        }
        held = inner
            .ready
            .wait_timeout(held, left)
            .map(|(held, _)| held)
            .unwrap_or_else(|e| e.into_inner().0);
    }
}

/// One pass's slot of its row's four, freed when the pass ends.
struct Slot {
    inner: Arc<Inner>,
    id: String,
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(used) = self
            .inner
            .slots
            .lock()
            .expect("the slots")
            .get_mut(&self.id)
        {
            *used = used.saturating_sub(1);
        }
        self.inner.ready.notify_all();
    }
}

/// The site of one row, holding no connection: a pass is made by `until`,
/// and a handle asked directly starts one pass of the length `pass`.
struct RepoSite {
    inner: Arc<Inner>,
    id: String,
    /// The length of a pass it starts itself: [`PASS`].
    pass: Duration,
    /// The realms the host named, once one of its sites is connected.
    realms: OnceLock<Vec<Realm>>,
}

impl RepoSite {
    /// A pass of the row: a slot of it, its own connections made on
    /// first use.
    fn start_pass(&self) -> Arc<PassSite> {
        PassSite::made(Arc::clone(&self.inner), self.id.clone(), ends(self.pass))
    }

    /// The row's site question, asked of the host through the kept site.
    /// None: its host could not be reached.
    fn ask(&self) -> Option<Arc<dyn Site>> {
        self.inner.ask_site(&self.id, self.pass)
    }

    fn through<T>(
        &self,
        by: &Actor,
        caller: Caller,
        open: impl FnOnce(&dyn Site, &Actor, Caller) -> Got<T>,
    ) -> Got<T> {
        let pass = self.start_pass();
        open(pass.as_ref(), by, caller)
    }
}

impl Site for RepoSite {
    fn realms(&self) -> &[Realm] {
        if self.realms.get().is_none()
            && let Some(site) = self.ask()
        {
            let _ = self.realms.set(site.realms().to_vec());
        }
        self.realms.get().map_or(&[], Vec::as_slice)
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.through(by, caller, |s, b, c| s.tickets(b, c))
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.through(by, caller, |s, b, c| s.ticket_writes(b, c))
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.through(by, caller, |s, b, c| s.blueprints(b, c))
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.through(by, caller, |s, b, c| s.blueprint_writes(b, c))
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.through(by, caller, |s, b, c| s.code_host(b, c))
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.through(by, caller, |s, b, c| s.code_host_writes(b, c))
    }
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.through(by, caller, |s, b, c| s.identity(b, c))
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.through(by, caller, |s, b, c| s.board(b, c))
    }
    // A reading may be long and answers anew each time, so it takes a pass
    // of its own: the kept site is for the host's short words.
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        self.start_pass().read_names(text)
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        self.start_pass().read_page(page)
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.ask().map(|site| site.meter()).unwrap_or_default()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        if let Some(word) = self.inner.marks.lock().expect("the words").get(mark) {
            return word.clone();
        }
        let word = self
            .ask()
            .map(|site| site.mark_name(mark))
            .unwrap_or_default();
        if !word.is_empty() {
            self.inner
                .marks
                .lock()
                .expect("the words")
                .insert(mark.clone(), word.clone());
        }
        word
    }
    fn marker_text(&self, marker: &Marker) -> String {
        if let Some(word) = self.inner.markers.lock().expect("the words").get(marker) {
            return word.clone();
        }
        let word = self
            .ask()
            .map(|site| site.marker_text(marker))
            .unwrap_or_default();
        if !word.is_empty() {
            self.inner
                .markers
                .lock()
                .expect("the words")
                .insert(marker.clone(), word.clone());
        }
        word
    }
    fn holds_marker(&self, text: &str) -> bool {
        self.ask().is_none_or(|site| site.holds_marker(text))
    }
    fn project_of(&self, remote: &GitRemote) -> Option<ProjectName> {
        self.ask()?.project_of(remote)
    }
    fn commit_email(&self, who: &Account) -> Option<String> {
        self.ask()?.commit_email(who)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        PassSite::made(Arc::clone(&self.inner), self.id.clone(), until)
    }
}

/// One pass of one row: a slot of its own, one connected site per socket
/// used, and the pass's deadline held by every handle.
struct PassSite {
    inner: Arc<Inner>,
    id: String,
    until: At,
    /// None when the fifth pass of the row waited out its deadline: its
    /// handles answer the timeout without a request.
    slot: Option<Arc<Slot>>,
    /// The connected site of each socket used: the bound is a
    /// connection's, the actor a handle's.
    mcp: Mutex<Option<Result<Arc<dyn Site>, String>>>,
    console: Mutex<Option<Result<Arc<dyn Site>, String>>>,
    /// The realms the host named, kept for the borrow of `realms`.
    realms: OnceLock<Vec<Realm>>,
}

impl PassSite {
    fn made(inner: Arc<Inner>, id: String, at: At) -> Arc<PassSite> {
        let slot = take_slot(&inner, &id, at);
        Arc::new(PassSite {
            inner,
            id,
            until: at,
            slot,
            mcp: Mutex::new(None),
            console: Mutex::new(None),
            realms: OnceLock::new(),
        })
    }

    /// The connected site for `by`'s socket, connected and kept on first
    /// use, and the actor its handle is opened as: `by` itself, or on the
    /// agent's sites the agent's word for a handle that writes or not.
    /// Err: the pass is over, was fifth, or its host cannot be reached.
    fn site_for(&self, by: &Actor, write: bool) -> Result<(Arc<dyn Site>, Actor), Outcome> {
        if self.slot.is_none() || net::now() >= self.until.secs() {
            return Err(TIMEOUT);
        }
        let (way, actor) = if self.inner.agent {
            let word = agent_word(write);
            (Way::Agent(word), Actor::Ours(word))
        } else {
            (Way::Caller(socket_of(by)), by.clone())
        };
        let cell = match way {
            Way::Caller(Socket::Mcp) | Way::Agent(Scope::Read) => &self.mcp,
            _ => &self.console,
        };
        let mut held = cell.lock().expect("the link");
        if held.is_none() {
            *held = Some(connect(&self.inner, &self.id, way, Some(self.until)));
        }
        match held.as_ref().expect("the link was set") {
            Ok(site) => {
                if self.realms.get().is_none() {
                    let _ = self.realms.set(site.realms().to_vec());
                }
                Ok((Arc::clone(site), actor))
            }
            Err(_) => Err(UNREACHABLE),
        }
    }

    /// The site of the pass's own readings and questions.
    fn reading(&self) -> Result<Arc<dyn Site>, Outcome> {
        self.site_for(&Actor::Ours(Scope::Read), false)
            .map(|(site, _)| site)
    }

    fn through<T>(
        &self,
        by: &Actor,
        caller: Caller,
        write: bool,
        open: impl FnOnce(&dyn Site, &Actor, Caller) -> Got<T>,
    ) -> Got<T> {
        match self.site_for(by, write) {
            Ok((site, by)) => open(site.as_ref(), &by, caller),
            Err(outcome) => Err(outcome),
        }
    }
}

impl Site for PassSite {
    fn realms(&self) -> &[Realm] {
        self.realms.get().map_or(&[], Vec::as_slice)
    }
    fn tickets(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.through(by, caller, false, |s, b, c| s.tickets(b, c))
    }
    fn ticket_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.through(by, caller, true, |s, b, c| s.ticket_writes(b, c))
    }
    fn blueprints(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.through(by, caller, false, |s, b, c| s.blueprints(b, c))
    }
    fn blueprint_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.through(by, caller, true, |s, b, c| s.blueprint_writes(b, c))
    }
    fn code_host(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.through(by, caller, false, |s, b, c| s.code_host(b, c))
    }
    fn code_host_writes(&self, by: &Actor, caller: Caller) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.through(by, caller, true, |s, b, c| s.code_host_writes(b, c))
    }
    fn identity(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Identity + Send>> {
        self.through(by, caller, false, |s, b, c| s.identity(b, c))
    }
    fn board(&self, by: &Actor, caller: Caller) -> Got<Box<dyn Board + Send>> {
        self.through(by, caller, false, |s, b, c| s.board(b, c))
    }
    fn read_names(&self, text: &str) -> Got<Vec<Named>> {
        match self.reading() {
            Ok(site) => site.read_names(text),
            Err(outcome) => Err(outcome),
        }
    }
    fn read_page(&self, page: &SitePage) -> Got<Option<WebLink>> {
        match self.reading() {
            Ok(site) => site.read_page(page),
            Err(outcome) => Err(outcome),
        }
    }
    fn meter(&self) -> Vec<MeterRow> {
        let mut rows = Vec::new();
        for cell in [&self.mcp, &self.console] {
            if let Some(Ok(site)) = cell.lock().expect("the link").as_ref() {
                rows.extend(site.meter());
            }
        }
        rows
    }
    fn mark_name(&self, mark: &Mark) -> String {
        if let Some(word) = self.inner.marks.lock().expect("the words").get(mark) {
            return word.clone();
        }
        let word = self
            .reading()
            .map(|site| site.mark_name(mark))
            .unwrap_or_default();
        if !word.is_empty() {
            self.inner
                .marks
                .lock()
                .expect("the words")
                .insert(mark.clone(), word.clone());
        }
        word
    }
    fn marker_text(&self, marker: &Marker) -> String {
        if let Some(word) = self.inner.markers.lock().expect("the words").get(marker) {
            return word.clone();
        }
        let word = self
            .reading()
            .map(|site| site.marker_text(marker))
            .unwrap_or_default();
        if !word.is_empty() {
            self.inner
                .markers
                .lock()
                .expect("the words")
                .insert(marker.clone(), word.clone());
        }
        word
    }
    fn holds_marker(&self, text: &str) -> bool {
        self.reading().map_or(true, |site| site.holds_marker(text))
    }
    fn project_of(&self, remote: &GitRemote) -> Option<ProjectName> {
        let site = self.reading().ok()?;
        site.project_of(remote)
    }
    fn commit_email(&self, who: &Account) -> Option<String> {
        let site = self.reading().ok()?;
        site.commit_email(who)
    }
    /// A view of a view keeps the earlier of the two deadlines, and the
    /// pass's own slot and connections.
    fn until(&self, until: At) -> Arc<dyn Site> {
        Arc::new(PassSite {
            inner: Arc::clone(&self.inner),
            id: self.id.clone(),
            until: until.min(self.until),
            slot: self.slot.clone(),
            mcp: Mutex::new(self.mcp.lock().expect("the link").clone()),
            console: Mutex::new(self.console.lock().expect("the link").clone()),
            realms: self.realms.clone(),
        })
    }
}

/// The socket the actor's scope opens: the reads go on the MCP's, every
/// other actor on the console's (DS2, 3.6).
fn socket_of(by: &Actor) -> Socket {
    match by {
        Actor::Ours(Scope::Read) | Actor::Ours(Scope::Files) => Socket::Mcp,
        _ => Socket::Console,
    }
}

/// The seam's own lender: it lends no token and holds no permission
/// table, and gives the listener's name and the addresses the rows hold
/// so the host needs no name lookup (DS2, 3.10). It names the scope of the
/// socket its calls go in on: the host sends nothing that names none.
struct Resolved {
    way: Way,
    listener: Option<(String, Vec<IpAddr>)>,
    /// The workshop's lender of persons, where the program gave one.
    people: Option<Arc<dyn Lender>>,
}

impl Lender for Resolved {
    fn lend(&self) -> Option<Token> {
        None
    }
    fn person(&self, key: &tehas_ports::PersonKey) -> Option<tehas_ports::PersonToken> {
        self.people.as_ref().and_then(|l| l.person(key))
    }
    /// The reads' socket carries the reads and no more; the console, which
    /// every write goes through, the whole of what the App may do.
    fn scope(&self) -> Option<Scope> {
        Some(match self.way {
            Way::Caller(Socket::Mcp) => Scope::Read,
            Way::Caller(_) => Scope::Full,
            Way::Agent(word) => word,
        })
    }
    fn resolved(&self, _within: Option<Duration>) -> Vec<(String, Vec<IpAddr>)> {
        self.listener.clone().map(|l| vec![l]).unwrap_or_default()
    }
}

/// The socket a connection goes in on: one of the five, or the agent's
/// with the one word every call of the connection carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    Caller(Socket),
    Agent(Scope),
}

/// `id`'s site on `way`, with the pass's deadline carried to the host.
/// A connect that fails is tried again after [`RETRY_FIRST`], doubling to
/// [`RETRY_MAX`], for at most [`RETRY_END`] and never past the deadline;
/// Err is the last refusal, in the host's own words.
fn connect(inner: &Inner, id: &str, way: Way, until: Option<At>) -> Result<Arc<dyn Site>, String> {
    let (dir, socket): (PathBuf, Serve) = match way {
        Way::Caller(socket) => (inner.sock_dir(id), socket.into()),
        Way::Agent(_) => (inner.agent_dir(id), Serve::Agent),
    };
    let bot = match inner.bot.load(Ordering::Relaxed) {
        0 => None,
        id => Some(id),
    };
    // The agent's socket takes no person's credential: none is lent there.
    let people = match way {
        Way::Caller(_) => inner.person.get().cloned(),
        Way::Agent(_) => None,
    };
    let lender: Arc<dyn Lender> = Arc::new(Resolved {
        way,
        listener: inner.listener(),
        people,
    });
    let started = Instant::now();
    let mut wait = RETRY_FIRST;
    loop {
        match AdapterSite::connect_as(&dir, socket, Ok(None), bot, Some(Arc::clone(&lender))) {
            Ok(site) => {
                let site: Arc<dyn Site> = Arc::new(site);
                return Ok(match until {
                    Some(at) => site.until(at),
                    None => site,
                });
            }
            Err(down) => {
                let left = RETRY_END
                    .saturating_sub(started.elapsed())
                    .min(deadline_left(until));
                if left <= wait {
                    return Err(down.why);
                }
                std::thread::sleep(wait.min(left));
                wait = (wait * 2).min(RETRY_MAX);
            }
        }
    }
}

/// The time left before `until`, past which nothing of a pass is tried.
fn deadline_left(until: Option<At>) -> Duration {
    match until {
        Some(at) => {
            let left = at.secs() - net::now();
            if left <= 0 {
                Duration::ZERO
            } else {
                Duration::from_secs(left as u64)
            }
        }
        None => Duration::from_secs(u64::MAX / 4),
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use tehas_ports::{Actor, At, Caller, Outcome, Passing, Scope, Sent, Site, SitePage};

    use super::{Sites, TIMEOUT};
    use tehas_ports::Credentials;

    /// The caller the tests count under.
    const C: Caller = Caller::new("port-site.test");

    /// A folder of its own with a rows file naming `repos`
    /// (`owner/name`, `id`).
    struct Folder {
        dir: PathBuf,
    }

    impl Folder {
        fn of(repos: &[(&str, &str)]) -> Folder {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("p0b-sites-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("the folder");
            let folder = Folder { dir };
            folder.write(repos);
            folder
        }

        /// Write the file whole, as root does.
        fn write(&self, repos: &[(&str, &str)]) {
            let rows: Vec<String> = repos
                .iter()
                .map(|(repo, id)| {
                    format!(r#"{{"id": "{id}", "place": "host", "repository": "{repo}"}}"#)
                })
                .collect();
            std::fs::write(
                self.rows_path(),
                format!(r#"{{"api": 1, "rows": [{}]}}"#, rows.join(", ")),
            )
            .expect("the file");
        }

        fn rows_path(&self) -> PathBuf {
            self.dir.join("rows.json")
        }

        fn sites(&self) -> Sites {
            Sites::at(self.rows_path(), &self.dir).expect("the sites open")
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The sites refuse at once when the file does not read, or the state
    /// folder is no folder: the caller exits 78 on the plain words.
    #[test]
    fn sites_refuse_when_the_file_or_the_folder_is_not_there() {
        let folder = Folder::of(&[]);
        let e =
            Sites::at(Path::new("/nonexistent/p0b/rows.json"), &folder.dir).expect_err("no file");
        assert!(e.contains("does not read"), "{e}");
        let e = Sites::at(folder.rows_path(), folder.dir.join("nowhere")).expect_err("no folder");
        assert!(e.contains("no folder"), "{e}");
    }

    /// A host the init never stood: the real road opener refuses it as
    /// a state that never stood, prefixed [`UNITS`] before the
    /// repository's own words, with no rows file and with no state
    /// folder; the rows file gone under a standing opener is refused
    /// the same way; and a refusal over standing units keeps its plain
    /// words and never learns the prefix.
    #[test]
    fn the_road_opener_tells_a_host_the_init_never_stood_as_never_stood() {
        let folder = Folder::of(&[]);
        let e = match Sites::open_credentials_at(
            folder.dir.join("no-rows.json"),
            &folder.dir,
            "acme/web",
            &shipped(),
        ) {
            Ok(_) => panic!("a host the init never stood has no rows file to read"),
            Err(e) => e,
        };
        assert!(
            e.starts_with(super::UNITS) && e.contains("acme/web") && e.contains("does not read"),
            "{e}"
        );
        let e = match Sites::open_credentials_at(
            folder.rows_path(),
            folder.dir.join("no-state"),
            "acme/web",
            &shipped(),
        ) {
            Ok(_) => panic!("a state folder that is no folder never stood"),
            Err(e) => e,
        };
        assert!(
            e.starts_with(super::UNITS) && e.contains("no folder"),
            "{e}"
        );
        // The rows file gone under a standing opener: the re-read is a
        // never-stood refusal too, prefixed like the opener's own.
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let sites = folder.sites();
        std::fs::remove_file(folder.rows_path()).expect("the rows file stood");
        let e = refusal(&sites, "acme/web", &shipped());
        assert!(
            e.starts_with(super::UNITS) && e.contains("does not read"),
            "{e}"
        );
        // The classifier speaks only of the states that never stood: a
        // refusal over a standing row keeps its plain words.
        assert!(super::never_stood("the rows file /x does not read: gone"));
        assert!(super::never_stood("the tehas state folder /x is no folder"));
        assert!(
            !super::never_stood(
                "no row names acme/web: its adapter host answers no credential call"
            ),
            "a refusal over standing units is told by its own prefix, not this one"
        );
        assert!(
            !super::never_stood(
                "the adapter's app acme-industry[bot] is not installed on acme/web"
            ),
            "a road refusal over standing units keeps its plain words"
        );
    }

    /// A row is found by any case of its name, and a repository no row
    /// names is a plain error.
    #[test]
    fn a_site_is_found_by_any_case_and_a_nameless_repository_refuses() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let sites = folder.sites();
        assert!(sites.site("acme/web").is_ok());
        assert!(sites.site("ACME/Web").is_ok());
        assert!(sites.site(" acme/web ").is_ok());
        let e = match sites.site("acme/api") {
            Ok(_) => panic!("a repository no row names must refuse"),
            Err(e) => e,
        };
        assert_eq!(e, "no row names acme/api");
    }

    /// The machine's file names the workshop's rows for the gateway: a
    /// program of the host hears at once that no row names such a
    /// repository, and is not left to wait on the container's sockets.
    #[test]
    fn a_repository_of_the_workshop_alone_has_no_site_on_the_host() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        std::fs::write(
            folder.rows_path(),
            r#"{"api": 1, "rows": [
                {"id": "1234abcd", "place": "host", "repository": "acme/web"},
                {"id": "deadbeef", "place": "workshop", "repository": "acme/api"},
                {"id": "beefdead", "place": "workshop", "repository": "acme/web"}]}"#,
        )
        .expect("the rows file");
        let sites = folder.sites();
        assert!(sites.site("acme/web").is_ok());
        let e = match sites.site("acme/api") {
            Ok(_) => panic!("a row of the workshop was given to the host"),
            Err(e) => e,
        };
        assert_eq!(e, "no row names acme/api");
        let e = refusal(&sites, "acme/api", &shipped());
        assert!(e.contains("no row names acme/api"), "{e}");
    }

    /// The repositories are the rows' names, in the file's order.
    #[test]
    fn the_repositories_are_the_rows_names() {
        let folder = Folder::of(&[("acme/web", "1234abcd"), ("acme/api", "deadbeef")]);
        assert_eq!(
            folder.sites().repositories(),
            vec!["acme/web".to_string(), "acme/api".to_string()]
        );
    }

    /// The file is read again when it has changed, so a factory added
    /// later is found without a restart.
    #[test]
    fn a_factory_added_later_is_found() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let sites = folder.sites();
        assert!(
            sites.site("acme/later").is_err(),
            "the row is not there yet"
        );
        folder.write(&[("acme/web", "1234abcd"), ("acme/later", "feedface")]);
        assert!(sites.site("acme/later").is_ok(), "the file was read again");
        assert_eq!(sites.repositories().len(), 2);
    }

    /// Four passes hold the row's slots; the fifth waits out its deadline
    /// and its handles answer the timeout without a request.
    #[test]
    fn a_fifth_pass_of_a_row_answers_the_timeout() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let sites = folder.sites();
        let site = sites.site("acme/web").expect("the row is there");
        let keep: Vec<_> = (0..4)
            .map(|_| site.until(At::new(net::now() + 60)))
            .collect();
        // Its own deadline is already due: the fifth pass does not wait.
        let fifth = site.until(At::new(net::now()));
        assert_eq!(
            fifth.tickets(&Actor::Ours(Scope::Read), C).err(),
            Some(TIMEOUT),
            "the fifth pass waited out its deadline"
        );
        drop(keep);
        // The freed slot lets the next pass take one: its handles reach
        // for the socket, which is what the served tests answer.
        let sixth = site.until(At::new(net::now() + 60));
        assert_eq!(
            sixth.tickets(&Actor::Ours(Scope::Read), C).err(),
            Some(Outcome::Unavailable {
                why: Passing::Unreachable,
                sent: Sent::No,
            }),
            "a free slot connects, and the socket of the folder is not there"
        );
    }

    /// A reading nobody could answer is a failure and never an empty
    /// answer: over a row whose host is not there, and over a pass whose
    /// time is up, on the row's site and on a pass of it alike.
    #[test]
    fn a_reading_nobody_answered_is_a_failure_and_names_nothing() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let site = folder.sites().site("acme/web").expect("the row is there");
        let text = "see acme/web#7";
        let page = SitePage::Project;
        let gone = Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::No,
        };
        assert_eq!(site.read_names(text), Err(gone.clone()));
        assert_eq!(site.read_page(&page), Err(gone.clone()));
        let pass = site.until(At::new(net::now() + 60));
        assert_eq!(pass.read_names(text), Err(gone.clone()));
        assert_eq!(pass.read_page(&page), Err(gone));
        let late = site.until(At::new(net::now()));
        assert_eq!(late.read_names(text), Err(TIMEOUT));
        assert_eq!(late.read_page(&page), Err(TIMEOUT));
    }

    // --- The credential opener, over the sockets of a row ---------------

    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use tehas_adapter_api::{
        credential::{Args, CredentialHost, Method, end_app, end_mint},
        frame::Item,
        lend::{Desk, RENEW},
        serve::answer_credentials,
        sockets::{self, Socket},
        words::{Cause, Keys},
    };
    use tehas_ports::{
        Account, AccountKind, AppFacts, Login, Minted, ProjectId, ProjectName, Realm, Refusal,
        Secret, Token, Unread,
        fake::{FakeSite, World},
    };

    use crate::entry::{self, SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD};

    /// The App login the test host's own holder answers the assertion
    /// as: the law reads it back in the facts and nowhere else.
    const HOLDER_LOGIN: &str = "acme-industry[bot]";

    /// The adapter host's answer to the credential port: it records every
    /// method it is asked and whether the caller's own holder answered the
    /// assertion, and answers that from its own holder alone. That host
    /// holds no key of the caller's.
    #[derive(Default)]
    struct CredHost {
        seen: Mutex<Vec<String>>,
        from_caller: Mutex<Vec<bool>>,
        /// The causes the next mints fail for on the way out, one each.
        mint_fails: Mutex<Vec<Cause>>,
    }

    impl CredentialHost for CredHost {
        fn credential(
            &self,
            _socket: Socket,
            method: Method,
            args: &Args,
            _for_project: Option<&str>,
            _at: Option<At>,
            desk: &Desk,
        ) -> Result<Item, Outcome> {
            self.seen.lock().unwrap().push(method.word().to_string());
            match method {
                Method::App => {
                    // The assertion is asked of the caller's holder as
                    // the contract allows; this caller brings none, and
                    // the answer comes from the host's own holder.
                    let mut keys = desk.clone();
                    let asked = keys.app(Instant::now() + Duration::from_secs(5)).is_some();
                    self.from_caller.lock().unwrap().push(asked);
                    let account =
                        Account::new(Realm::CodeHost, Login::new(HOLDER_LOGIN), AccountKind::Bot);
                    let grants = ["contents", "issues", "pull_requests"]
                        .map(|p| (p.to_string(), "write".to_string()))
                        .to_vec();
                    let mut facts = AppFacts::new(account, grants, Vec::new());
                    facts.here = true;
                    Ok(end_app(&facts))
                }
                Method::Mint if !self.mint_fails.lock().unwrap().is_empty() => {
                    let cause = self.mint_fails.lock().unwrap().remove(0);
                    let mut keys = desk.clone();
                    keys.failed(cause);
                    Err(Outcome::Unavailable {
                        why: Passing::Unreachable,
                        sent: Sent::Maybe,
                    })
                }
                Method::Mint => end_mint(&Minted::new(
                    Token::new(Secret::new("answered-token"), At::new(4_000_000_000)),
                    args.scope.unwrap_or(Scope::Read),
                    ProjectName::new("acme/web"),
                    ProjectId::new("7"),
                ))
                .ok_or(Outcome::Unread(Unread::Malformed)),
                _ => Err(Outcome::Refused(Refusal::Unsupported)),
            }
        }
    }

    /// The shipped vetted entry, which marks the api origin as one a
    /// credential may ride.
    fn shipped() -> entry::Adapter {
        entry::adapter(SHIPPED_LIST, SHIPPED_PIN, SHIPPED_WORLD)
            .expect("the shipped entry is the adapter")
    }

    /// The row's credential port, as the production caller opens it.
    fn opener(sites: &Sites) -> Box<dyn Credentials> {
        Box::new(sites.credentials("acme/web", &shipped()).expect("opens"))
    }

    /// The row's sockets bound under `id`, the console answered from a fake
    /// site and `cred` for `calls` connections; true when every connection
    /// closed with its call, which is what the laws witness.
    fn answered(cred: &CredHost, folder: &Folder, calls: usize, ask: impl FnOnce(&Sites)) -> bool {
        let sock = folder.dir.join("1234abcd").join("sock");
        std::fs::create_dir_all(&sock).expect("the row's folder");
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o700))
            .expect("the row's folder is closed");
        let listener = sockets::bind(&sock)
            .expect("the sockets bind")
            .into_bound()
            .into_iter()
            .find_map(|(bound, listener)| (bound == Socket::Console).then_some(listener))
            .expect("the console's listener");
        let world = World::new();
        let site = FakeSite::new(&world);
        let sites = folder.sites();
        std::thread::scope(|s| {
            let host = s.spawn(|| {
                // The opener tries the socket before it connects for a
                // call, and a tried connection the host meets is dropped
                // with no method on it. As the real host's accept loop
                // does, this one answers every connection and counts only
                // those that asked a method.
                let mut served = 0;
                while served < calls {
                    let (stream, _) = listener.accept().expect("a connection");
                    let desk = Desk::new(RENEW);
                    let before = cred.seen.lock().unwrap().len();
                    answer_credentials(stream, Socket::Console, &site, &desk, None, Some(cred));
                    if cred.seen.lock().unwrap().len() > before {
                        served += 1;
                    }
                }
            });
            ask(&sites);
            host.join().is_ok()
        })
    }

    /// The facts of the App come from the host behind the row's socket,
    /// answered by its own holder: the caller opened no key of its own.
    #[test]
    fn the_app_answers_from_the_hosts_own_holder_over_the_rows_sockets() {
        let cred = CredHost::default();
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let closed = answered(&cred, &folder, 1, |sites| {
            let mut port = opener(sites);
            let facts = port.app().expect("the host answers the App");
            assert_eq!(
                facts.account.login.as_str(),
                HOLDER_LOGIN,
                "the host's holder"
            );
            assert!(facts.here, "installed on the project");
            let joined: Vec<String> = facts
                .grants
                .iter()
                .map(|(p, l)| format!("{p}:{l}"))
                .collect();
            assert_eq!(
                joined,
                ["contents:write", "issues:write", "pull_requests:write"]
            );
        });
        assert!(closed, "the connection closed with the call");
        assert_eq!(*cred.seen.lock().unwrap(), vec!["app".to_string()]);
        assert_eq!(
            *cred.from_caller.lock().unwrap(),
            vec![false],
            "the caller holds no key and answered no assertion"
        );
    }

    /// A mint over the row's sockets brings the answered token, its
    /// scope and its project back whole.
    #[test]
    fn a_mint_over_the_rows_sockets_brings_the_answered_token() {
        let cred = CredHost::default();
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let closed = answered(&cred, &folder, 1, |sites| {
            let mut port = opener(sites);
            let minted = port.mint(Scope::Read).expect("the host answers the mint");
            assert_eq!(minted.token.secret.expose(), "answered-token");
            assert_eq!(minted.scope, Scope::Read);
            assert_eq!(minted.project.as_str(), "acme/web");
            assert_eq!(minted.id.as_str(), "7");
        });
        assert!(closed, "the connection closed with the call");
        assert_eq!(*cred.seen.lock().unwrap(), vec!["mint".to_string()]);
    }

    /// A mint that fails on the host's way out brings the cause the host
    /// names back whole, beside an outcome that is the same for all of them,
    /// and a mint that succeeds after it leaves none.
    #[test]
    fn a_failed_mint_over_the_rows_sockets_brings_the_hosts_cause() {
        let causes = [
            Cause::Busy,
            Cause::Supplier,
            Cause::Down,
            Cause::Other,
            Cause::MintFailed,
            Cause::KeyMismatch,
        ];
        let cred = CredHost::default();
        *cred.mint_fails.lock().unwrap() = causes.to_vec();
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        // Told first and held after: a law that stopped inside would leave
        // the host waiting.
        let mut told = Vec::new();
        let closed = answered(&cred, &folder, causes.len() + 1, |sites| {
            let mut port = sites.credentials("acme/web", &shipped()).expect("opens");
            for _ in 0..=causes.len() {
                let failed = port.mint(Scope::Read).err();
                told.push((failed, port.cause().map(str::to_owned)));
            }
        });
        assert!(closed, "every connection closed with its call");
        assert_eq!(told.pop(), Some((None, None)), "the host mints again");
        let failed = Outcome::Unavailable {
            why: Passing::Unreachable,
            sent: Sent::Maybe,
        };
        let want = causes.map(|cause| (Some(failed.clone()), Some(cause.to_string())));
        assert_eq!(told, want);
    }

    /// One connection per call, with nothing kept between two: two calls
    /// on one port are two connections, and the loop ends when both close.
    #[test]
    fn every_credential_call_is_a_connection_of_its_own() {
        let cred = CredHost::default();
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let closed = answered(&cred, &folder, 2, |sites| {
            let mut port = opener(sites);
            port.app().expect("the first call");
            port.app()
                .expect("the second call, on a connection of its own");
        });
        assert!(closed, "both connections closed with their calls");
        assert_eq!(
            *cred.seen.lock().unwrap(),
            vec!["app".to_string(), "app".to_string()]
        );
    }

    /// The folder comes from the row, never the environment: with the
    /// child's test door unset, the row's id finds the host's sockets.
    #[test]
    fn the_folder_comes_from_the_row_never_the_environment() {
        // The variable is the vendored child's door: no program here
        // sets it, and the opener reads it nowhere.
        assert!(
            std::env::var_os("TEHAS_ADAPTER_SOCK_DIR").is_none(),
            "the child's test door stands unset"
        );
        let cred = CredHost::default();
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let closed = answered(&cred, &folder, 1, |sites| {
            let mut port = opener(sites);
            port.app()
                .expect("the call is answered at the row's folder");
        });
        assert!(closed, "the connection closed with the call");
    }

    /// A console socket that comes up late is met by tries, never by real
    /// waiting: the injected clock moves while the socket stands up after
    /// a few rounds and the opener takes it. A socket that never stands
    /// meets the row's own refusal at the bound the vendored child names
    /// for a start, its clock already past, so the law waits on nothing.
    #[test]
    fn a_late_socket_is_met_by_tries_and_a_socket_that_never_stood_refuses_at_the_bound() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let sites = folder.sites();
        let sock = folder.dir.join("1234abcd").join("sock");
        std::fs::create_dir_all(&sock).expect("the socket folder");
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o700))
            .expect("the socket folder is closed");
        let mut rounds = 0u32;
        let mut late: Option<_> = None;
        let port = sites
            .credentials_within(
                "acme/web",
                &shipped(),
                tehas_adapter_api::child::START,
                &mut || {
                    rounds += 1;
                    if rounds == 3 {
                        late = Some(
                            sockets::bind(&sock)
                                .expect("the sockets bind")
                                .into_bound()
                                .into_iter()
                                .find_map(|(bound, l)| (bound == Socket::Console).then_some(l))
                                .expect("the console's listener"),
                        );
                    }
                    Duration::from_secs(u64::from(rounds))
                },
            )
            .expect("the late socket is met within the bound");
        drop(port);
        assert_eq!(rounds, 3, "the socket stood up after a few tries");
        // Never stood: the listener goes, the clock says the bound is
        // spent on the first look, and the refusal is the row's own.
        drop(late);
        let e = match sites.credentials_within(
            "acme/web",
            &shipped(),
            tehas_adapter_api::child::START,
            &mut || tehas_adapter_api::child::START,
        ) {
            Ok(_) => panic!("a socket that never stood must be refused"),
            Err(e) => e,
        };
        assert!(
            e.starts_with(super::UNITS)
                && e.contains("do not answer a connect")
                && e.contains("not standing"),
            "{e}"
        );
    }

    /// What `sites` answers for `repo` under `adapter`, which must refuse.
    fn refusal(sites: &Sites, repo: &str, adapter: &entry::Adapter) -> String {
        match sites.credentials(repo, adapter) {
            Ok(_) => panic!("{repo} must be refused"),
            Err(e) => e,
        }
    }

    /// A caller with a shorter time than a host's start is refused at it.
    #[test]
    fn a_caller_waits_for_the_sockets_no_longer_than_it_says() {
        let sites = Folder::of(&[("acme/web", "1234abcd")]);
        let sites = sites.sites();
        let began = std::time::Instant::now();
        let bound = Duration::from_millis(200);
        let port = sites.credentials_for("acme/web", &shipped(), bound);
        assert!(port.is_err_and(|e| e.starts_with(super::UNITS)));
        assert!(began.elapsed() < Duration::from_secs(10));
    }

    /// A row takes calls while its host holds the console socket, under any
    /// spelling of its repository.
    #[test]
    fn a_row_takes_calls_while_its_host_stands() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let sites = folder.sites();
        assert!(!sites.takes_calls("acme/web"), "nothing stands");
        let dir = sites.inner.sock_dir("1234abcd");
        std::fs::create_dir_all(&dir).unwrap();
        let host = std::os::unix::net::UnixListener::bind(dir.join(Socket::Console.name()));
        let host = host.unwrap();
        assert!(sites.takes_calls("acme/web") && sites.takes_calls(" ACME/Web "));
        assert!(!sites.takes_calls("acme/api"), "no row names it");
        drop(host);
        assert!(!sites.takes_calls("acme/web"), "its host is gone");
    }

    /// Each fail-closed line of its own: no row names the repository, the
    /// row's sockets never stood, and an entry that marks no origin a
    /// credential may ride keeps the refusal. None reaches a socket.
    #[test]
    fn the_opener_refuses_without_row_folder_or_lets_in_its_own_words() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let sites = folder.sites();
        let e = refusal(&sites, "acme/api", &shipped());
        assert!(e.contains("no row names acme/api"), "{e}");
        // Sockets that never stood are tried to the bound a host start
        // takes: the law hands a clock already past it, so the refusal
        // comes at once and the test waits on nothing.
        let e = match sites.credentials_within(
            "acme/web",
            &shipped(),
            tehas_adapter_api::child::START,
            &mut || tehas_adapter_api::child::START,
        ) {
            Ok(_) => panic!("sockets that never stood must be refused"),
            Err(e) => e,
        };
        assert!(
            e.starts_with(super::UNITS)
                && e.contains("do not answer a connect")
                && e.contains("1234abcd"),
            "{e}"
        );
        let mut no_lets = shipped();
        for origin in &mut no_lets.origins {
            origin.credential = false;
        }
        let e = refusal(&sites, "acme/web", &no_lets);
        assert!(e.contains("marks no origin a credential may ride"), "{e}");
        assert!(
            !e.starts_with(super::UNITS),
            "the entry refusal is no units' telling: {e}"
        );
    }

    // --- The agent's socket (DS2 3.6) -----------------------------------

    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering as Counted};

    use tehas_adapter_api::serve::answer_agent;

    /// A host of the row `1234abcd` on the agent's socket alone, answered
    /// as the host answers it: the agent's two words and no other, and no
    /// person's credential. It counts the connections it holds at once and
    /// the most it held.
    struct AgentHost {
        held: Arc<AtomicUsize>,
        most: Arc<AtomicUsize>,
    }

    impl AgentHost {
        /// Waits until the host holds `n` connections. It counts one as gone
        /// when the thread that answered it ends, a while after the caller
        /// closed it.
        fn holds(&self, n: usize) {
            let began = Instant::now();
            while self.held.load(Counted::SeqCst) != n {
                assert!(
                    began.elapsed() < Duration::from_secs(10),
                    "{:?} held, not {n}",
                    self.held
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn agent_host(folder: &Folder) -> AgentHost {
        std::fs::create_dir_all(folder.dir.join("1234abcd")).expect("the row's folder");
        let listener = sockets::bind_agent(&folder.dir.join("1234abcd").join("agent"))
            .expect("the agent's socket binds");
        let world = World::new();
        let site = Arc::new(FakeSite::new(&world));
        let live = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let (held, top) = (Arc::clone(&live), Arc::clone(&most));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (site, held, top) = (Arc::clone(&site), Arc::clone(&held), Arc::clone(&top));
                std::thread::spawn(move || {
                    let now = held.fetch_add(1, Counted::SeqCst) + 1;
                    top.fetch_max(now, Counted::SeqCst);
                    let desk = Desk::new(RENEW);
                    answer_agent(stream, site.as_ref(), &desk);
                    held.fetch_sub(1, Counted::SeqCst);
                });
            }
        });
        AgentHost { held: live, most }
    }

    fn agent_sites(folder: &Folder) -> Sites {
        Sites::agent_at(folder.rows_path(), &folder.dir).expect("the sites open")
    }

    /// A program of the agent's user is known by its uid, as the passwd
    /// file names the user, and by nothing it was told.
    #[test]
    fn an_agent_is_known_by_its_users_uid() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\n\
                      millwright:x:1000:1000::/home/millwright:/bin/bash\n\
                      workshop-agent:x:991:991::/var/lib/industry-workshop-agent/home:/usr/sbin/nologin\n";
        assert!(super::is_agent(passwd, 991));
        assert!(!super::is_agent(passwd, 1000));
        assert!(!super::is_agent(passwd, 0));
        assert!(!super::is_agent("", 991));
        assert!(!super::is_agent(
            "workshop-agents:x:991:991::/:/bin/sh\n",
            991
        ));
        assert!(!super::is_agent(
            "workshop-agent:x:991x:991::/:/bin/sh\n",
            991
        ));
    }

    /// The user of each factory's sessions is an agent's too: `mill-` and
    /// eight hex digits, a name that only `workshop create` gives.
    #[test]
    fn the_user_of_a_factorys_sessions_is_an_agents() {
        let row = |name: &str| format!("{name}:x:993:993::/:/usr/sbin/nologin\n");
        assert!(super::is_agent(&row("mill-96de3724"), 993));
        assert!(!super::is_agent(&row("mill-96de3724"), 994));
        for other in [
            "mill-",
            "mill-96de372",
            "mill-96de37245",
            "mill-96DE3724",
            "mill-96de372g",
            "a-mill-96de3724",
            "millwright",
            "tehas-ad-96de3724",
        ] {
            assert!(!super::is_agent(&row(other), 993), "{other}");
        }
    }

    /// The agent's sites send the agent's words alone, whatever actor a
    /// program names: a reading handle opens as `read`, every other as
    /// `agent`. The host, which refuses any other word on that socket and
    /// a word that disagrees with its actor, opens them all.
    #[test]
    fn the_agents_socket_takes_the_agents_scope_alone() {
        assert_eq!(super::agent_word(false), Scope::Read);
        assert_eq!(super::agent_word(true), Scope::Agent);
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let _host = agent_host(&folder);
        let site = agent_sites(&folder).site("acme/web").expect("the row");
        let pass = site.until(At::new(net::now() + 60));
        for by in [
            Actor::Ours(Scope::Full),
            Actor::Ours(Scope::Read),
            Actor::Ours(Scope::Agent),
            Actor::Ours(Scope::Files),
            Actor::Operator,
        ] {
            assert!(pass.tickets(&by, C).is_ok(), "{by:?} reads tickets");
            assert!(pass.ticket_writes(&by, C).is_ok(), "{by:?} writes tickets");
            assert!(pass.code_host(&by, C).is_ok(), "{by:?} reads the code");
            assert!(pass.board(&by, C).is_ok(), "{by:?} reads the board");
        }
    }

    /// The agent's sites dial the agent's socket alone: the five of the
    /// socket folder stand and answer, and are never dialled, for a handle
    /// or for a question of the site. The credential port, which the
    /// agent's socket does not serve, is refused before a socket is
    /// looked at.
    #[test]
    fn the_agents_uid_opens_no_other_socket() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let _host = agent_host(&folder);
        let sock = folder.dir.join("1234abcd").join("sock");
        std::fs::create_dir_all(&sock).expect("the socket folder");
        std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o700))
            .expect("the socket folder is closed");
        let dialled = Arc::new(AtomicUsize::new(0));
        for (_, listener) in sockets::bind(&sock).expect("the five bind").into_bound() {
            let dialled = Arc::clone(&dialled);
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    dialled.fetch_add(1, Counted::SeqCst);
                    drop(stream);
                }
            });
        }
        let sites = agent_sites(&folder);
        let site = sites.site("acme/web").expect("the row");
        assert!(
            !site.realms().is_empty(),
            "the site's question was answered"
        );
        let pass = site.until(At::new(net::now() + 60));
        assert!(pass.tickets(&Actor::Ours(Scope::Full), C).is_ok());
        assert!(pass.ticket_writes(&Actor::Ours(Scope::Full), C).is_ok());
        assert_eq!(
            dialled.load(Counted::SeqCst),
            0,
            "one of the five was dialled"
        );
        match sites.credentials("acme/web", &shipped()) {
            Ok(_) => panic!("the agent's sites opened the credential port"),
            Err(e) => assert!(e.contains("agent"), "{e}"),
        }
    }

    /// The agent's sites hold three of the host's places on a row at most:
    /// the row's kept site, and one pass with its reading and its writing
    /// connection. A second pass waits for the first, and answers the
    /// timeout with nothing sent when its deadline comes before a place.
    #[test]
    fn the_agent_holds_three_places_at_most() {
        let folder = Folder::of(&[("acme/web", "1234abcd")]);
        let host = agent_host(&folder);
        let site = agent_sites(&folder).site("acme/web").expect("the row");
        assert!(
            !site.realms().is_empty(),
            "the site's question was answered"
        );
        let first = site.until(At::new(net::now() + 60));
        assert!(first.tickets(&Actor::Ours(Scope::Read), C).is_ok());
        assert!(first.ticket_writes(&Actor::Ours(Scope::Agent), C).is_ok());
        // Time enough to be answered, had it got a place.
        let second = site.until(At::new(net::now() + 2));
        assert_eq!(
            second.tickets(&Actor::Ours(Scope::Read), C).err(),
            Some(TIMEOUT),
            "a second pass took a place beside the first"
        );
        assert!(host.most.load(Counted::SeqCst) <= 3, "{:?}", host.most);
        drop(first);
        // The site's own connection alone, so the third is counted without
        // the first.
        host.holds(1);
        let third = site.until(At::new(net::now() + 60));
        assert!(third.tickets(&Actor::Ours(Scope::Read), C).is_ok());
        assert!(host.most.load(Counted::SeqCst) <= 3, "{:?}", host.most);
    }
}
