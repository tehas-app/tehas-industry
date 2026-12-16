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

use tehas_adapter_api::site::{AdapterSite, Lender};
use tehas_adapter_api::sockets::Socket;
use tehas_ports::{
    Actor, At, BlueprintWrites, Blueprints, Board, Caller, CodeHost, CodeHostWrites, Got, Identity,
    Mark, Marker, MeterRow, Outcome, Passing, Realm, Scope, Sent, Site, TicketWrites, Tickets,
    Token,
};

use crate::rows::{ROWS, Rows};

/// The tehas state folder: a row's sockets stand in `<root>/<id>/sock`.
const STATE: &str = "/var/lib/tehas";

/// Passes at once one process holds on one row. A fifth waits until its
/// own deadline and then answers nothing.
const SLOTS: usize = 4;

/// The length of the pass a handle asked of a row's site directly gets.
const PASS: Duration = Duration::from_secs(120);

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

impl Sites {
    /// The sites of a host program: the rows file at [`ROWS`] and the
    /// tehas state folder. Err, in plain words the caller exits 78 on:
    /// the file does not read, or the state folder is no folder.
    pub fn open() -> Result<Sites, String> {
        Sites::at(ROWS, STATE)
    }

    /// The sites of a program whose rows file and state folder stand
    /// elsewhere: the test host's folder, which a program under test is
    /// pointed at by the hidden `--adapter-rows` argument.
    pub fn at(
        rows_path: impl Into<PathBuf>,
        state_root: impl Into<PathBuf>,
    ) -> Result<Sites, String> {
        let rows_path = rows_path.into();
        let state_root = state_root.into();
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
            }),
        })
    }

    /// The site of `repo` (`owner/name`, any case): a `Site` that holds
    /// no connection. The rows file is read again when it has changed, so
    /// a factory added later is found without a restart. Err, in plain
    /// words: no row names the repository.
    pub fn site(&self, repo: &str) -> Result<Arc<dyn Site>, String> {
        let want = repo.trim().to_lowercase();
        let rows = self.inner.rows()?;
        match rows
            .rows
            .iter()
            .find(|row| row.repository.to_lowercase() == want)
        {
            Some(row) => Ok(Arc::new(RepoSite {
                inner: Arc::clone(&self.inner),
                id: row.id.clone(),
                realms: OnceLock::new(),
            })),
            None => Err(format!("no row names {repo}")),
        }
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

    /// The listener's name and addresses, as the rows hold them.
    fn listener(&self) -> Option<(String, Vec<IpAddr>)> {
        let held = self.read.lock().expect("the rows");
        held.as_ref()?
            .rows
            .listener
            .clone()
            .map(|l| (l.name, l.addresses))
    }

    /// The site of the row's own questions, connected once and kept.
    /// None: its host could not be reached.
    fn ask_site(&self, id: &str) -> Option<Arc<dyn Site>> {
        if let Some(site) = self.asked(id) {
            return Some(site);
        }
        let at = At::new(net::now() + PASS.as_secs() as i64);
        let site = connect(self, id, Socket::Console, Some(at)).ok()?;
        self.asking
            .lock()
            .expect("the asking")
            .insert(id.to_string(), Arc::clone(&site));
        Some(site)
    }

    /// The row's question site, where one is already connected.
    fn asked(&self, id: &str) -> Option<Arc<dyn Site>> {
        self.asking.lock().expect("the asking").get(id).cloned()
    }
}

/// One of the row's four pass slots, waiting until `until` for a free
/// one. None: the fifth pass waited out its deadline.
fn take_slot(inner: &Arc<Inner>, id: &str, until: At) -> Option<Arc<Slot>> {
    let mut held = inner.slots.lock().expect("the slots");
    loop {
        let used = held.entry(id.to_string()).or_insert(0);
        if *used < SLOTS {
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
/// and a handle asked directly starts one pass of [`PASS`].
struct RepoSite {
    inner: Arc<Inner>,
    id: String,
    /// The realms the host named, once one of its sites is connected.
    realms: OnceLock<Vec<Realm>>,
}

impl RepoSite {
    /// A pass of the length `PASS`: a slot of the row, its own
    /// connections made on first use.
    fn start_pass(&self) -> Arc<PassSite> {
        let at = At::new(net::now() + PASS.as_secs() as i64);
        PassSite::made(Arc::clone(&self.inner), self.id.clone(), at)
    }

    /// The row's site question, asked of the host through the kept site.
    /// None: its host could not be reached.
    fn ask(&self) -> Option<Arc<dyn Site>> {
        self.inner.ask_site(&self.id)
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
    /// use. Err: the pass is over, was fifth, or its host cannot be
    /// reached.
    fn site_for(&self, by: &Actor) -> Result<Arc<dyn Site>, Outcome> {
        if self.slot.is_none() || net::now() >= self.until.secs() {
            return Err(TIMEOUT);
        }
        let socket = socket_of(by);
        let cell = if socket == Socket::Mcp {
            &self.mcp
        } else {
            &self.console
        };
        let mut held = cell.lock().expect("the link");
        if held.is_none() {
            *held = Some(connect(&self.inner, &self.id, socket, Some(self.until)));
        }
        match held.as_ref().expect("the link was set") {
            Ok(site) => {
                if self.realms.get().is_none() {
                    let _ = self.realms.set(site.realms().to_vec());
                }
                Ok(Arc::clone(site))
            }
            Err(_) => Err(UNREACHABLE),
        }
    }

    fn through<T>(
        &self,
        by: &Actor,
        caller: Caller,
        open: impl FnOnce(&dyn Site, &Actor, Caller) -> Got<T>,
    ) -> Got<T> {
        match self.site_for(by) {
            Ok(site) => open(site.as_ref(), by, caller),
            Err(outcome) => Err(outcome),
        }
    }
}

impl Site for PassSite {
    fn realms(&self) -> &[Realm] {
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
            .site_for(&Actor::Ours(Scope::Read))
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
            .site_for(&Actor::Ours(Scope::Read))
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
/// so the host needs no name lookup (DS2, 3.10).
struct Resolved {
    listener: Option<(String, Vec<IpAddr>)>,
}

impl Lender for Resolved {
    fn lend(&self) -> Option<Token> {
        None
    }
    fn resolved(&self, _within: Option<Duration>) -> Vec<(String, Vec<IpAddr>)> {
        self.listener.clone().map(|l| vec![l]).unwrap_or_default()
    }
}

/// `id`'s site on `socket`, with the pass's deadline carried to the host.
/// A connect that fails is tried again after [`RETRY_FIRST`], doubling to
/// [`RETRY_MAX`], for at most [`RETRY_END`] and never past the deadline;
/// Err is the last refusal, in the host's own words.
fn connect(
    inner: &Inner,
    id: &str,
    socket: Socket,
    until: Option<At>,
) -> Result<Arc<dyn Site>, String> {
    let dir = inner.sock_dir(id);
    let bot = match inner.bot.load(Ordering::Relaxed) {
        0 => None,
        id => Some(id),
    };
    let lender: Arc<dyn Lender> = Arc::new(Resolved {
        listener: inner.listener(),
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

    use tehas_ports::{Actor, At, Caller, Outcome, Passing, Scope, Sent, Site};

    use super::{Sites, TIMEOUT};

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
}
