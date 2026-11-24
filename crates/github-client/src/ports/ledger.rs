//! The `Ledger` as files: one per host in `ledger/` under one trust
//! domain's state folder (`<state>/ledger/<host>.json`, written under
//! `<state>/ledger/<host>.lock`).
//!
//! One ledger per trust domain, never one shared file: the host's programs
//! (the loop, millwright, engineer, industry: one uid, under industry's
//! state folder) keep one; the workshop and its sessions keep one inside
//! the workshop's container; the concierge keeps one inside its own. So the
//! folder is 0700 and its files 0600, with no group and no mount across
//! containers, and a compromised concierge cannot mark GitHub down or spent
//! for the host or the workshop. Only the knowledge of a spent pool stays
//! in its domain, and each domain learns it from GitHub's own headers on
//! its next answer. Each `Site` is wired with the ledger of its own
//! domain's state folder: nothing here names a machine-wide path.
//!
//! A write is a read, a change and an atomic replace, all under the host's
//! `flock`, so a `swap_health` compares with what is on disk and two
//! writers never lose an update. A read takes no lock: it reads the file
//! whole, which a replace keeps whole.
//!
//! A missing state folder is `LedgerDown`, and so is a state folder, a
//! `ledger/` folder, a host file or a lock that is a symbolic link: the
//! ledger reads closed rather than follow one. A missing `ledger/` or host
//! file in the state folder is an empty ledger, made on the first write. A
//! file that is not whole JSON of this version, for this host, with only the
//! fields and enum words this copy knows, is `LedgerDown` on every call and
//! is never reset or rewritten here: a ledger that cannot be read never
//! reads as empty or healthy, and an older program never writes its
//! `Unknown` over a newer program's word. `VERSION` changes only with a
//! release whose upgrade restarts every program: a newer program reads an
//! older file, and only an older program meeting a newer file reads down,
//! until the restart.
//!
//! Each write drops a budget past its reset by the ledger's clock, and each
//! `failed` a failed call stamped later than that clock and `keep` (a clock
//! stepped back, a copied file). At most `FAILURES_MAX` failed calls are
//! kept, the newest. `Healthy` states are not kept, and `failed` keeps what
//! it is given: the caller chooses which failures count. The file holds
//! budgets, health states and failed calls, never a token.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tehas_ports::{
    At, Budget, Failure, HealthState, Holder, HostId, Ledger, LedgerDown, Outcome, Pool, Refusal,
    Unread, Whose,
};

/// The folder under the state folder that holds one file per host.
pub(crate) const DIR: &str = "ledger";
/// The version of a host file's shape.
const VERSION: u32 = 1;
/// How long a write waits for another process's write to finish.
const WAIT: Duration = Duration::from_secs(5);
/// The pause between two tries of the lock.
const STEP: Duration = Duration::from_millis(10);
/// How many failed calls a host file keeps, the newest. The health check
/// tehas's ports spec gives (Decided 14) reads the count of failures in its
/// 600 s window against a warning at 3, and the newest one's time and
/// line: 100 holds both with room, a count past it reads as 100, and the
/// file stays a few kilobytes however many calls fail in an outage.
pub(crate) const FAILURES_MAX: usize = 100;
/// How many staged names one write tries, as settings' `write_atomic` does.
const TRIES: u64 = 8;

/// The time, from the caller: the laws and the tests give their own.
pub(crate) type Clock = Arc<dyn Fn() -> At + Send + Sync>;

/// The ledger of one state folder, for every host.
#[derive(Clone)]
pub(crate) struct FileLedger {
    state: PathBuf,
    wait: Duration,
    clock: Clock,
}

/// One host's file.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Kept {
    version: u32,
    host: HostId,
    budgets: Vec<BudgetRow>,
    health: Vec<HealthRow>,
    failures: Vec<Failure>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BudgetRow {
    holder: Holder,
    pool: Pool,
    budget: Budget,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HealthRow {
    whose: Whose,
    state: HealthState,
}

impl Kept {
    fn empty(host: &HostId) -> Kept {
        Kept {
            version: VERSION,
            host: host.clone(),
            budgets: Vec::new(),
            health: Vec::new(),
            failures: Vec::new(),
        }
    }

    /// Whether every enum word kept is one this copy knows. A word of a
    /// newer copy reads as `Unknown`, which must neither be taken for a
    /// state nor written back over the word it stands for.
    fn known(&self) -> bool {
        self.budgets.iter().all(|r| known_pool(r.pool))
            && self
                .health
                .iter()
                .all(|r| known_whose(&r.whose) && known_state(&r.state))
            && self.failures.iter().all(|f| known_outcome(&f.outcome))
    }
}

fn known_pool(p: Pool) -> bool {
    !matches!(p, Pool::Unknown)
}

fn known_whose(w: &Whose) -> bool {
    match w {
        Whose::Pool(_, p) => known_pool(*p),
        Whose::Host | Whose::Holder(_) => true,
    }
}

fn known_state(s: &HealthState) -> bool {
    match s {
        HealthState::Spent { pool, .. } => known_pool(*pool),
        HealthState::Healthy | HealthState::Failing { .. } | HealthState::SignedOut { .. } => true,
    }
}

fn known_outcome(o: &Outcome) -> bool {
    match o {
        Outcome::Spent { pool, .. } => known_pool(*pool),
        Outcome::Refused(r) => !matches!(r, Refusal::Unknown),
        Outcome::Unread(u) => !matches!(u, Unread::Unknown),
        _ => true,
    }
}

/// A held `flock`, let go when this drops. It is unlocked before the file
/// closes, so a child forked in that moment with a copy of the file does
/// not keep it held; a process that dies lets go as the kernel closes its
/// files. This and `replace` move to the shared crate with settings'
/// `lock_as` and `write_atomic`, after slice 2.
struct Held(File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// What is at a path, not following a symbolic link.
enum Found {
    Dir,
    File,
    /// A link, or anything else that is neither.
    Other,
    Nothing,
}

fn found(path: &Path) -> Result<Found, LedgerDown> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => Ok(Found::Dir),
        Ok(m) if m.is_file() => Ok(Found::File),
        Ok(_) => Ok(Found::Other),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Found::Nothing),
        Err(_) => Err(LedgerDown),
    }
}

impl FileLedger {
    /// The ledger under `state`, one trust domain's state folder, with the
    /// clock its writes drop what has run out by.
    pub(crate) fn new(state: &Path, clock: Clock) -> FileLedger {
        FileLedger {
            state: state.to_path_buf(),
            wait: WAIT,
            clock,
        }
    }

    /// The same ledger, its writes waiting at most `wait` for the lock.
    pub(crate) fn with_wait(self, wait: Duration) -> FileLedger {
        FileLedger { wait, ..self }
    }

    fn dir(&self) -> PathBuf {
        self.state.join(DIR)
    }

    fn file(&self, host: &HostId) -> PathBuf {
        self.dir().join(format!("{}.json", stem(host)))
    }

    fn lock_file(&self, host: &HostId) -> PathBuf {
        self.dir().join(format!("{}.lock", stem(host)))
    }

    /// Whether the `ledger/` folder is there: `LedgerDown` when the state
    /// folder is not a folder, or either is a link.
    fn folders(&self) -> Result<bool, LedgerDown> {
        match found(&self.state)? {
            Found::Dir => {}
            Found::File | Found::Other | Found::Nothing => return Err(LedgerDown),
        }
        match found(&self.dir())? {
            Found::Dir => Ok(true),
            Found::Nothing => Ok(false),
            Found::File | Found::Other => Err(LedgerDown),
        }
    }

    /// The host's file, whole, or `LedgerDown`.
    fn kept(&self, host: &HostId) -> Result<Kept, LedgerDown> {
        if !self.folders()? {
            return Ok(Kept::empty(host));
        }
        let file = self.file(host);
        match found(&file)? {
            Found::Nothing => return Ok(Kept::empty(host)),
            Found::Dir | Found::Other => return Err(LedgerDown),
            Found::File => {}
        }
        let bytes = fs::read(&file).map_err(|_| LedgerDown)?;
        serde_json::from_slice::<Kept>(&bytes)
            .ok()
            .filter(|k| k.version == VERSION && k.host == *host && k.known())
            .ok_or(LedgerDown)
    }

    /// Change the host's file under its lock, and answer what `change` did.
    /// `change` says whether it changed anything; what has run out is
    /// dropped on the same write. A file left as it was is not written, and
    /// a change that would keep a word this copy does not know is refused.
    fn change<T>(
        &self,
        host: &HostId,
        change: impl FnOnce(&mut Kept) -> (T, bool),
    ) -> Result<T, LedgerDown> {
        let _held = self.locked(host)?;
        let mut kept = self.kept(host)?;
        let (answer, changed) = change(&mut kept);
        let dropped = run_out(&mut kept, (self.clock)());
        if changed || dropped {
            if !kept.known() {
                return Err(LedgerDown);
            }
            let bytes = serde_json::to_vec(&kept).map_err(|_| LedgerDown)?;
            replace(&self.file(host), &bytes, &STAGED).map_err(|_| LedgerDown)?;
        }
        Ok(answer)
    }

    /// The host's lock, held until dropped; `LedgerDown` past the wait. The
    /// `ledger/` folder is made here, in a state folder that is there.
    fn locked(&self, host: &HostId) -> Result<Held, LedgerDown> {
        if !self.folders()? {
            match fs::DirBuilder::new().mode(0o700).create(self.dir()) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(_) => return Err(LedgerDown),
            }
            if !self.folders()? {
                return Err(LedgerDown);
            }
        }
        let path = self.lock_file(host);
        if matches!(found(&path)?, Found::Dir | Found::Other) {
            return Err(LedgerDown);
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)
            .map_err(|_| LedgerDown)?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Held(file)),
                Err(TryLockError::WouldBlock) if started.elapsed() < self.wait => {
                    std::thread::sleep(STEP);
                }
                Err(_) => return Err(LedgerDown),
            }
        }
    }
}

/// Drop what has run out at `now`: budgets past their reset, so the file
/// does not grow with each person or anonymous caller, and all but the
/// newest `FAILURES_MAX` failures. True if anything went.
fn run_out(k: &mut Kept, now: At) -> bool {
    let (budgets, failures) = (k.budgets.len(), k.failures.len());
    k.budgets.retain(|r| r.budget.resets > now);
    if k.failures.len() > FAILURES_MAX {
        k.failures.sort_by_key(|f| f.at);
        let extra = k.failures.len() - FAILURES_MAX;
        k.failures.drain(..extra);
    }
    k.budgets.len() != budgets || k.failures.len() != failures
}

/// A host's name as a file name: letters, digits, `-`, `_` and `.` as they
/// are, every other byte as `%XX`, and a leading `.` too, so no host names
/// a path outside `ledger/`, a hidden file or another host's file.
fn stem(host: &HostId) -> String {
    let mut out = String::new();
    for (i, b) in host.as_str().bytes().enumerate() {
        let plain = b.is_ascii_lowercase()
            || b.is_ascii_digit()
            || b == b'-'
            || b == b'_'
            || (b == b'.' && i > 0);
        if plain {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    if out.is_empty() {
        out.push('%');
    }
    out
}

/// The count that makes each staged name of this process new.
static STAGED: AtomicU64 = AtomicU64::new(0);

/// Replace `path` with `bytes`, so a reader sees the old file or the new
/// one, never half of either: staged beside it under a hidden name of this
/// process and this call, made new so a name that is there is never
/// truncated, followed or removed, synced, then renamed over it. A name
/// that is taken (a leftover of a process that died before its rename) is
/// passed over for the next, up to `TRIES`. A write that fails removes only
/// the staged file it made, and leaves `path` as it was.
fn replace(path: &Path, bytes: &[u8], count: &AtomicU64) -> std::io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::from(ErrorKind::InvalidInput))?;
    let mut last = None;
    for _ in 0..TRIES {
        let mut staged = std::ffi::OsString::from(".");
        staged.push(name);
        staged.push(format!(
            ".tmp.{}.{}",
            std::process::id(),
            count.fetch_add(1, Ordering::Relaxed)
        ));
        let tmp = path.with_file_name(staged);
        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
        {
            Ok(f) => f,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                last = Some(e);
                continue;
            }
            Err(e) => return Err(e),
        };
        let written = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .and_then(|()| {
                drop(file);
                fs::rename(&tmp, path)
            });
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        return written;
    }
    Err(last.unwrap_or_else(|| std::io::Error::from(ErrorKind::AlreadyExists)))
}

impl Ledger for FileLedger {
    fn budget(
        &self,
        host: &HostId,
        holder: &Holder,
        pool: Pool,
    ) -> Result<Option<Budget>, LedgerDown> {
        Ok(self
            .kept(host)?
            .budgets
            .into_iter()
            .find(|r| r.holder == *holder && r.pool == pool)
            .map(|r| r.budget))
    }

    fn put_budget(
        &self,
        host: &HostId,
        holder: &Holder,
        pool: Pool,
        b: Budget,
    ) -> Result<(), LedgerDown> {
        self.change(host, |k| {
            let row = k
                .budgets
                .iter_mut()
                .find(|r| r.holder == *holder && r.pool == pool);
            match row {
                Some(r) if r.budget == b => return ((), false),
                Some(r) => r.budget = b,
                None => k.budgets.push(BudgetRow {
                    holder: holder.clone(),
                    pool,
                    budget: b,
                }),
            }
            ((), true)
        })
    }

    fn health(&self, host: &HostId, whose: &Whose) -> Result<HealthState, LedgerDown> {
        Ok(self
            .kept(host)?
            .health
            .into_iter()
            .find(|r| r.whose == *whose)
            .map_or(HealthState::Healthy, |r| r.state))
    }

    fn swap_health(
        &self,
        host: &HostId,
        whose: &Whose,
        expect: &HealthState,
        new: &HealthState,
    ) -> Result<bool, LedgerDown> {
        self.change(host, |k| {
            let at = k.health.iter().position(|r| r.whose == *whose);
            let now = at.map_or(HealthState::Healthy, |i| k.health[i].state);
            if now != *expect {
                return (false, false);
            }
            if now == *new {
                return (true, false);
            }
            match (at, new) {
                (Some(i), HealthState::Healthy) => {
                    k.health.remove(i);
                }
                (Some(i), _) => k.health[i].state = *new,
                (None, HealthState::Healthy) => {}
                (None, _) => k.health.push(HealthRow {
                    whose: whose.clone(),
                    state: *new,
                }),
            }
            (true, true)
        })
    }

    /// Also drops a failure stamped later than the ledger's clock and
    /// `keep` (a clock stepped back, a copied file), which would otherwise
    /// count as recent for ever.
    fn failed(&self, host: &HostId, f: Failure, keep: u32) -> Result<(), LedgerDown> {
        let latest = (self.clock)().secs() + i64::from(keep);
        self.change(host, |k| {
            let oldest = f.at.secs() - i64::from(keep);
            k.failures
                .retain(|old| old.at.secs() >= oldest && old.at.secs() <= latest);
            k.failures.push(f);
            ((), true)
        })
    }

    fn failures(&self, host: &HostId, since: At) -> Result<Vec<Failure>, LedgerDown> {
        let mut all: Vec<Failure> = self
            .kept(host)?
            .failures
            .into_iter()
            .filter(|f| f.at >= since)
            .collect();
        all.sort_by_key(|f| f.at);
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::MetadataExt;
    use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
    use tehas_ports::{HolderId, Passing, Sent, SiteId, laws};
    use testing::TestDir;

    fn host() -> HostId {
        HostId::new("github.com")
    }

    fn ours() -> Holder {
        Holder::Ours(HolderId::new("1"))
    }

    fn failing(n: i64) -> HealthState {
        HealthState::Failing {
            since: At::new(n),
            why: Passing::Server,
        }
    }

    fn failure(at: i64, site: &str) -> Failure {
        Failure::new(
            At::new(at),
            SiteId::new(site),
            Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::Maybe,
            },
        )
    }

    /// A clock that reads `secs` until moved.
    fn clock(secs: i64) -> (Clock, Arc<std::sync::Mutex<i64>>) {
        let now = Arc::new(std::sync::Mutex::new(secs));
        let read = now.clone();
        (Arc::new(move || At::new(*read.lock().unwrap())), now)
    }

    /// A ledger whose clock reads 0, before every time the tests keep.
    fn ledger(state: &Path) -> FileLedger {
        FileLedger::new(state, clock(0).0)
    }

    /// A ledger whose writes wait as long as a test may run, so no test
    /// here hangs on the time a loaded machine takes: only a held lock
    /// that is never let go would make one fail.
    fn patient(state: &Path) -> FileLedger {
        ledger(state).with_wait(Duration::from_secs(600))
    }

    #[test]
    fn the_files_keep_the_ledgers_laws() {
        let d = TestDir::new("gh-ledger-laws");
        let now = At::new(1_000_000);
        let l = FileLedger::new(d.path(), clock(now.secs()).0);
        if let Err(e) = laws::ledger::all(&l, &host(), now) {
            panic!("{}: {}", e.law, e.what);
        }
    }

    #[test]
    fn each_host_has_a_file_of_its_own_under_ledger() {
        let d = TestDir::new("gh-ledger-layout");
        let l = ledger(d.path());
        let b = Budget::new(10, At::new(60));
        l.put_budget(&host(), &ours(), Pool::Calls, b).unwrap();
        l.put_budget(&HostId::new("ghe.example"), &ours(), Pool::Calls, b)
            .unwrap();
        let mut names: Vec<String> = fs::read_dir(d.path().join(DIR))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "ghe.example.json",
                "ghe.example.lock",
                "github.com.json",
                "github.com.lock"
            ]
        );
        let mode = fs::metadata(d.path().join(DIR).join("github.com.json"))
            .unwrap()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_host_name_stays_inside_ledger() {
        for (host, want) in [
            ("../up", "%2E.%2Fup"),
            (".hidden", "%2Ehidden"),
            ("Upper/x", "%55pper%2Fx"),
            ("", "%"),
            ("a%2E", "a%252%45"),
        ] {
            assert_eq!(stem(&HostId::new(host)), want, "{host:?}");
        }
        let d = TestDir::new("gh-ledger-names");
        let l = ledger(d.path());
        let up = HostId::new("../up");
        l.swap_health(&up, &Whose::Host, &HealthState::Healthy, &failing(1))
            .unwrap();
        assert!(d.path().join(DIR).join("%2E.%2Fup.json").is_file());
        assert_eq!(l.health(&up, &Whose::Host), Ok(failing(1)));
    }

    #[test]
    fn a_missing_file_is_empty_and_made_on_the_first_write() {
        let d = TestDir::new("gh-ledger-new");
        let l = ledger(d.path());
        assert_eq!(l.health(&host(), &Whose::Host), Ok(HealthState::Healthy));
        assert_eq!(l.budget(&host(), &ours(), Pool::Calls), Ok(None));
        assert_eq!(l.failures(&host(), At::new(0)), Ok(vec![]));
        assert!(!d.path().join(DIR).exists(), "a read makes nothing");
        let b = Budget::new(1, At::new(9));
        assert_eq!(l.put_budget(&host(), &ours(), Pool::Calls, b), Ok(()));
        assert_eq!(l.budget(&host(), &ours(), Pool::Calls), Ok(Some(b)));
    }

    #[test]
    fn no_state_folder_is_down_and_nothing_is_made() {
        let d = TestDir::new("gh-ledger-nostate");
        let state = d.path().join("gone");
        let l = ledger(&state);
        assert_eq!(l.health(&host(), &Whose::Host), Err(LedgerDown));
        assert_eq!(l.budget(&host(), &ours(), Pool::Calls), Err(LedgerDown));
        assert_eq!(l.failures(&host(), At::new(0)), Err(LedgerDown));
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(1)),
            Err(LedgerDown)
        );
        assert!(!state.exists());
    }

    // A file that is not whole (cut short by a hand, empty, of another
    // version or host, with a field this copy does not know) never reads as
    // empty or healthy: every call is down, and the file stays as it was.
    #[test]
    fn a_file_that_is_not_whole_is_down_and_left_alone() {
        let whole = r#"{"version":1,"host":"github.com","budgets":[],"health":[],"failures":[]}"#;
        for text in [
            "",
            "{\"version\":1,\"host\":\"github.com\",\"budgets\":[",
            "not json",
            &whole.replace("\"version\":1", "\"version\":2"),
            &whole.replace("github.com", "ghe.example"),
            &whole.replace("\"failures\":[]", "\"failures\":[],\"more\":1"),
        ] {
            let d = TestDir::new("gh-ledger-torn");
            fs::create_dir(d.path().join(DIR)).unwrap();
            let file = d.path().join(DIR).join("github.com.json");
            fs::write(&file, text).unwrap();
            let l = ledger(d.path());
            assert_eq!(l.health(&host(), &Whose::Host), Err(LedgerDown), "{text}");
            assert_eq!(l.budget(&host(), &ours(), Pool::Calls), Err(LedgerDown));
            assert_eq!(l.failures(&host(), At::new(0)), Err(LedgerDown));
            assert_eq!(l.failed(&host(), failure(1, "s"), 60), Err(LedgerDown));
            assert_eq!(
                l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(1)),
                Err(LedgerDown)
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        // The whole one reads.
        let d = TestDir::new("gh-ledger-whole");
        fs::create_dir(d.path().join(DIR)).unwrap();
        fs::write(d.path().join(DIR).join("github.com.json"), whole).unwrap();
        let l = ledger(d.path());
        assert_eq!(l.health(&host(), &Whose::Host), Ok(HealthState::Healthy));
    }

    // A write waits for another only so long; a read takes no lock.
    #[test]
    fn a_write_past_the_locks_wait_is_down_and_a_read_goes_on() {
        let d = TestDir::new("gh-ledger-lock");
        let l = ledger(d.path()).with_wait(Duration::ZERO);
        let b = Budget::new(1, At::new(9));
        l.put_budget(&host(), &ours(), Pool::Calls, b).unwrap();
        let held = File::create(d.path().join(DIR).join("github.com.lock")).unwrap();
        held.lock().unwrap();
        let later = Budget::new(0, At::new(9));
        assert_eq!(
            l.put_budget(&host(), &ours(), Pool::Calls, later),
            Err(LedgerDown)
        );
        assert_eq!(l.budget(&host(), &ours(), Pool::Calls), Ok(Some(b)));
        held.unlock().unwrap();
        assert_eq!(l.put_budget(&host(), &ours(), Pool::Calls, later), Ok(()));
    }

    // Healthy states are dropped, so the file holds only what is wrong.
    #[test]
    fn a_healthy_state_is_not_kept_in_the_file() {
        let d = TestDir::new("gh-ledger-healthy");
        let l = ledger(d.path());
        let whose = Whose::Holder(ours());
        let out = HealthState::SignedOut { since: At::new(1) };
        assert_eq!(
            l.swap_health(&host(), &whose, &HealthState::Healthy, &out),
            Ok(true)
        );
        assert_eq!(
            l.swap_health(&host(), &whose, &out, &HealthState::Healthy),
            Ok(true)
        );
        let text = fs::read_to_string(d.path().join(DIR).join("github.com.json")).unwrap();
        assert!(text.contains(r#""health":[]"#), "{text}");
    }

    // A swap or a put that changes nothing writes nothing: a replace makes
    // a new inode, so the same inode means no write.
    #[test]
    fn a_change_of_nothing_writes_nothing() {
        let d = TestDir::new("gh-ledger-noop");
        let l = ledger(d.path());
        let healthy = HealthState::Healthy;
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &healthy, &healthy),
            Ok(true)
        );
        assert!(!d.path().join(DIR).join("github.com.json").exists());
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &healthy, &failing(1)),
            Ok(true)
        );
        let file = d.path().join(DIR).join("github.com.json");
        let ino = || fs::metadata(&file).unwrap().ino();
        let written = ino();
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &failing(1), &failing(1)),
            Ok(true)
        );
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &healthy, &failing(2)),
            Ok(false)
        );
        let b = Budget::new(3, At::new(9));
        l.put_budget(&host(), &ours(), Pool::Calls, b).unwrap();
        let with_budget = ino();
        assert_ne!(with_budget, written);
        l.put_budget(&host(), &ours(), Pool::Calls, b).unwrap();
        assert_eq!(ino(), with_budget, "the same budget was written again");
    }

    #[test]
    fn failures_are_capped_at_the_newest() {
        let d = TestDir::new("gh-ledger-cap");
        let l = ledger(d.path());
        for i in 0..150 {
            l.failed(&host(), failure(i, "s"), 1_000_000).unwrap();
        }
        let kept = l.failures(&host(), At::new(0)).unwrap();
        assert_eq!(kept.len(), FAILURES_MAX);
        assert_eq!(kept[0].at, At::new(50));
        assert_eq!(kept[FAILURES_MAX - 1].at, At::new(149));
    }

    // A failure stamped later than the clock and `keep` (a clock stepped
    // back, a copied file) goes with the next `failed`, so it does not count
    // as recent for ever.
    #[test]
    fn a_failure_from_the_future_goes_with_the_next_failed() {
        let d = TestDir::new("gh-ledger-future");
        let l = ledger(d.path());
        l.failed(&host(), failure(10_000, "later"), 60).unwrap();
        l.failed(&host(), failure(50, "now"), 60).unwrap();
        let kept = l.failures(&host(), At::new(0)).unwrap();
        assert_eq!(kept, vec![failure(50, "now")]);
    }

    // A budget past its reset goes on the next write, so the file does not
    // grow with each person or anonymous caller.
    #[test]
    fn a_budget_past_its_reset_goes_on_the_next_write() {
        let d = TestDir::new("gh-ledger-reset");
        let (c, now) = clock(100);
        let l = FileLedger::new(d.path(), c);
        let anon = Holder::Anonymous(HolderId::new("a1"));
        l.put_budget(&host(), &anon, Pool::Calls, Budget::new(5, At::new(160)))
            .unwrap();
        l.put_budget(&host(), &ours(), Pool::Calls, Budget::new(9, At::new(400)))
            .unwrap();
        *now.lock().unwrap() = 160;
        // Still read until a write drops it.
        assert!(l.budget(&host(), &anon, Pool::Calls).unwrap().is_some());
        l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(160))
            .unwrap();
        assert_eq!(l.budget(&host(), &anon, Pool::Calls), Ok(None));
        assert!(l.budget(&host(), &ours(), Pool::Calls).unwrap().is_some());
        let text = fs::read_to_string(d.path().join(DIR).join("github.com.json")).unwrap();
        assert!(!text.contains("a1"), "{text}");
    }

    // A word of a newer copy (a pool, a refusal, an unread kind) reads as
    // its enum's `Unknown`: the file reads down and is left as it was, so
    // this copy never writes `Unknown` over the newer word.
    #[test]
    fn a_word_this_copy_does_not_know_reads_down_and_is_left_alone() {
        let spent = HealthState::Spent {
            pool: Pool::Search,
            until: At::new(500),
        };
        let refused = Failure::new(
            At::new(1),
            SiteId::new("s"),
            Outcome::Refused(Refusal::Invalid),
        );
        let cut = Failure::new(At::new(2), SiteId::new("s"), Outcome::Unread(Unread::Cut));
        for (word, newer) in [
            ("\"Calls\"", "\"NewPool\""),
            ("\"Writes\"", "\"NewPool\""),
            ("\"Search\"", "\"NewPool\""),
            ("\"Invalid\"", "\"NewRefusal\""),
            ("\"Cut\"", "\"NewUnread\""),
        ] {
            let d = TestDir::new("gh-ledger-word");
            let l = ledger(d.path());
            l.put_budget(&host(), &ours(), Pool::Calls, Budget::new(1, At::new(500)))
                .unwrap();
            let pool = Whose::Pool(ours(), Pool::Writes);
            l.swap_health(&host(), &pool, &HealthState::Healthy, &spent)
                .unwrap();
            l.failed(&host(), refused.clone(), 1_000_000).unwrap();
            l.failed(&host(), cut.clone(), 1_000_000).unwrap();
            let file = d.path().join(DIR).join("github.com.json");
            let text = fs::read_to_string(&file).unwrap();
            assert!(text.contains(word), "{word} in {text}");
            let text = text.replace(word, newer);
            fs::write(&file, &text).unwrap();
            assert_eq!(l.health(&host(), &Whose::Host), Err(LedgerDown), "{newer}");
            assert_eq!(l.budget(&host(), &ours(), Pool::Calls), Err(LedgerDown));
            assert_eq!(
                l.put_budget(&host(), &ours(), Pool::Calls, Budget::new(2, At::new(500))),
                Err(LedgerDown)
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), text);
        }
        // Nor does this copy write an `Unknown` of its own.
        let d = TestDir::new("gh-ledger-unknown");
        let l = ledger(d.path());
        assert_eq!(
            l.put_budget(&host(), &ours(), Pool::Unknown, Budget::new(1, At::new(9))),
            Err(LedgerDown)
        );
        assert!(!d.path().join(DIR).join("github.com.json").exists());
    }

    /// A staged name `replace` would try, of this process, numbered `n`.
    fn staged(file: &Path, n: u64) -> PathBuf {
        let name = file.file_name().unwrap().to_str().unwrap();
        file.with_file_name(format!(".{name}.tmp.{}.{n}", std::process::id()))
    }

    // A staged file a crashed write left behind is passed over and never
    // removed; with every name taken the write fails and removes nothing.
    #[test]
    fn a_leftover_staged_file_is_passed_over_and_kept() {
        let d = TestDir::new("gh-ledger-leftover");
        let file = d.path().join("github.com.json");
        for n in 0..2 {
            fs::write(staged(&file, n), "leftover").unwrap();
        }
        replace(&file, b"new", &AtomicU64::new(0)).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        for n in 0..2 {
            assert_eq!(fs::read_to_string(staged(&file, n)).unwrap(), "leftover");
        }
        assert!(!staged(&file, 2).exists(), "the staged file was renamed");
        for n in 2..TRIES {
            fs::write(staged(&file, n), "leftover").unwrap();
        }
        assert!(replace(&file, b"newer", &AtomicU64::new(0)).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        for n in 0..TRIES {
            assert_eq!(fs::read_to_string(staged(&file, n)).unwrap(), "leftover");
        }
        // The ledger reads beside a leftover as beside nothing.
        let l = ledger(d.path());
        fs::create_dir(d.path().join(DIR)).unwrap();
        let in_dir = d.path().join(DIR).join("github.com.json");
        fs::write(staged(&in_dir, 1 << 40), "{\"version\":1,").unwrap();
        assert_eq!(l.health(&host(), &Whose::Host), Ok(HealthState::Healthy));
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(1)),
            Ok(true)
        );
        assert_eq!(l.health(&host(), &Whose::Host), Ok(failing(1)));
    }

    #[test]
    fn a_state_path_that_is_a_file_is_down() {
        let d = TestDir::new("gh-ledger-statefile");
        let state = d.path().join("state");
        fs::write(&state, "").unwrap();
        let l = ledger(&state);
        assert_eq!(l.health(&host(), &Whose::Host), Err(LedgerDown));
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(1)),
            Err(LedgerDown)
        );
        assert_eq!(fs::read_to_string(&state).unwrap(), "");
    }

    // The ledger reads closed rather than follow a link: a linked state
    // folder, `ledger/` folder, host file or lock is down, and nothing is
    // written through it.
    #[test]
    fn a_link_anywhere_in_the_ledger_is_down() {
        use std::os::unix::fs::symlink;
        let d = TestDir::new("gh-ledger-links");
        let real = d.path().join("real");
        fs::create_dir(&real).unwrap();
        let linked = d.path().join("linked");
        symlink(&real, &linked).unwrap();
        let l = ledger(&linked);
        assert_eq!(l.health(&host(), &Whose::Host), Err(LedgerDown));
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(1)),
            Err(LedgerDown)
        );
        assert!(!real.join(DIR).exists());
        // A linked `ledger/`.
        let state = d.path().join("state");
        fs::create_dir(&state).unwrap();
        symlink(&real, state.join(DIR)).unwrap();
        let l = ledger(&state);
        assert_eq!(l.health(&host(), &Whose::Host), Err(LedgerDown));
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(1)),
            Err(LedgerDown)
        );
        // A linked host file, and a linked lock.
        let state = d.path().join("state2");
        fs::create_dir_all(state.join(DIR)).unwrap();
        let other = d.path().join("other.json");
        fs::write(
            &other,
            r#"{"version":1,"host":"github.com","budgets":[],"health":[],"failures":[]}"#,
        )
        .unwrap();
        symlink(&other, state.join(DIR).join("github.com.json")).unwrap();
        let l = ledger(&state);
        assert_eq!(l.health(&host(), &Whose::Host), Err(LedgerDown));
        fs::remove_file(state.join(DIR).join("github.com.json")).unwrap();
        symlink(
            d.path().join("elsewhere.lock"),
            state.join(DIR).join("github.com.lock"),
        )
        .unwrap();
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(1)),
            Err(LedgerDown)
        );
        assert!(!d.path().join("elsewhere.lock").exists());
    }

    /// Add one to the count kept as the host's `Failing { since }`, by a
    /// read and a swap from what was read, again when another writer won.
    fn bump(l: &FileLedger) {
        loop {
            let was = l.health(&host(), &Whose::Host).unwrap();
            let n = match was {
                HealthState::Healthy => 0,
                HealthState::Failing { since, .. } => since.secs(),
                other => panic!("the count is {other:?}"),
            };
            if l.swap_health(&host(), &Whose::Host, &was, &failing(n + 1))
                .unwrap()
            {
                return;
            }
        }
    }

    /// `n` bumps and `n` failures kept as `site`, interleaved.
    fn write_many(l: &FileLedger, n: i64, site: &str) {
        for i in 0..n {
            bump(l);
            l.failed(&host(), failure(1000 + i, site), 1_000_000)
                .unwrap();
        }
    }

    // Many handles on one file at once, as many processes are: no bump and
    // no failure is lost (96, within `FAILURES_MAX`).
    #[test]
    fn handles_racing_on_one_file_lose_no_write() {
        let d = TestDir::new("gh-ledger-race");
        let start = std::sync::Arc::new(std::sync::Barrier::new(8));
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let (state, start) = (d.path().to_path_buf(), start.clone());
                std::thread::spawn(move || {
                    let l = patient(&state);
                    start.wait();
                    write_many(&l, 12, &format!("thread-{i}"));
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        let l = ledger(d.path());
        assert_eq!(l.health(&host(), &Whose::Host), Ok(failing(96)));
        assert_eq!(l.failures(&host(), At::new(0)).unwrap().len(), 96);
    }

    // Two processes on one file. The second is this test binary again, run
    // as `CHILD` with the state folder in its environment, which reads
    // commands on its stdin and answers on its stdout: a pipe orders the
    // two, so no step waits on a clock.
    const CHILD: &str = "GITHUB_CLIENT_LEDGER_CHILD";
    const SAYS: &str = "ledger-child: ";
    const PER_PROCESS: i64 = 50;

    struct Second {
        child: Child,
        to: ChildStdin,
        from: BufReader<ChildStdout>,
    }

    impl Second {
        fn start(state: &Path) -> Second {
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "ports::ledger::tests::two_processes_on_one_file_lose_no_update",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env(CHILD, state)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let to = child.stdin.take().unwrap();
            let from = BufReader::new(child.stdout.take().unwrap());
            Second { child, to, from }
        }

        fn send(&mut self, command: &str) {
            writeln!(self.to, "{command}").unwrap();
            self.to.flush().unwrap();
        }

        /// The child's next answer. Its test harness's own words, which may
        /// start the same line, are passed over.
        fn answer(&mut self) -> String {
            loop {
                let mut line = String::new();
                let n = self.from.read_line(&mut line).unwrap();
                assert!(n > 0, "the second process ended before it answered");
                if let Some((_, said)) = line.trim_end().split_once(SAYS) {
                    return said.to_string();
                }
            }
        }

        fn ask(&mut self, command: &str) -> String {
            self.send(command);
            self.answer()
        }
    }

    /// The second process: run each command on a ledger of its own over the
    /// same folder, and answer it.
    fn second(state: &Path) {
        let l = patient(state);
        for line in std::io::stdin().lock().lines() {
            let said = match line.unwrap().as_str() {
                "swap 0 to 1" => {
                    let won =
                        l.swap_health(&host(), &Whose::Host, &HealthState::Healthy, &failing(1));
                    format!("{won:?}")
                }
                "write many" => {
                    write_many(&l, PER_PROCESS, "second");
                    "done".to_string()
                }
                "quit" => return,
                other => panic!("no such command: {other}"),
            };
            // Straight to the pipe: the harness captures `println!`.
            let mut out = std::io::stdout().lock();
            writeln!(out, "{SAYS}{said}").unwrap();
            out.flush().unwrap();
        }
    }

    #[test]
    fn two_processes_on_one_file_lose_no_update() {
        if let Some(state) = std::env::var_os(CHILD) {
            second(Path::new(&state));
            return;
        }
        let d = TestDir::new("gh-ledger-two");
        let l = patient(d.path());
        let mut two = Second::start(d.path());
        // A stale swap loses across processes: this one reads Healthy, the
        // second swaps first, and this one's swap from Healthy writes
        // nothing.
        let read = l.health(&host(), &Whose::Host).unwrap();
        assert_eq!(read, HealthState::Healthy);
        assert_eq!(two.ask("swap 0 to 1"), "Ok(true)");
        assert_eq!(
            l.swap_health(&host(), &Whose::Host, &read, &failing(7)),
            Ok(false)
        );
        assert_eq!(l.health(&host(), &Whose::Host), Ok(failing(1)));
        // Both write at once: the second's command is sent before this one
        // starts, and its answer read after this one ends.
        two.send("write many");
        write_many(&l, PER_PROCESS, "first");
        assert_eq!(two.answer(), "done");
        two.send("quit");
        drop(two.to);
        let status = two.child.wait().unwrap();
        assert!(status.success(), "the second process: {status}");
        assert_eq!(
            l.health(&host(), &Whose::Host),
            Ok(failing(1 + 2 * PER_PROCESS))
        );
        let kept = l.failures(&host(), At::new(0)).unwrap();
        for site in ["first", "second"] {
            let n = kept.iter().filter(|f| f.site.as_str() == site).count();
            assert_eq!(n as i64, PER_PROCESS, "{site}'s failures");
        }
    }
}
