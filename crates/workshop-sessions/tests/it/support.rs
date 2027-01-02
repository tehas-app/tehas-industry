//! What the session tests share: the factory they run, the fake pi, a
//! shift that never falls due, a line, and [`Kept`], the in-memory [`Keep`]
//! they run on in place of the workshop's store.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use testing::TestDir;
use tokio::sync::broadcast::{self, error::TryRecvError};
use workshop_sessions::{Keep, Kind, Left, Line, Shift, ShiftEnd, Waits};

pub const FACTORY: &str = "acme-web";
pub const REPLY: &str = "It printed `hello-from-shell`.";

/// A [`TestDir`] that goes once the sessions in it have ended. A dropped session writes
/// on for a moment, and would make its folders anew.
pub struct Dir {
    of: TestDir,
    sessions: Mutex<Vec<broadcast::Receiver<(String, i64)>>>,
}

impl Dir {
    /// Waits for the session that is given `notify`, and drops it with its end.
    pub fn waits_for(&self, notify: &broadcast::Sender<(String, i64)>) {
        lock(&self.sessions).push(notify.subscribe());
    }
}

impl std::ops::Deref for Dir {
    type Target = TestDir;

    fn deref(&self) -> &TestDir {
        &self.of
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let until = Instant::now() + Duration::from_secs(10);
        for session in lock(&self.sessions).iter_mut() {
            while !matches!(session.try_recv(), Err(TryRecvError::Closed)) && Instant::now() < until
            {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

/// A scratch directory with the `log` the fake pi writes to and the
/// session's `state`.
pub fn dir() -> Dir {
    let of = TestDir::new("chat-session");
    std::fs::create_dir_all(of.join("log")).unwrap();
    std::fs::create_dir_all(of.join("state")).unwrap();
    Dir {
        of,
        sessions: Mutex::default(),
    }
}

pub fn fake_pi() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-pi")
}

/// A shift that never falls due in a test.
pub fn long_shift() -> Shift {
    workshop_sessions::millwright(8, 56000)
}

pub fn line(kind: Kind, text: &str) -> Line {
    Line {
        kind,
        text: text.to_string(),
        links: Vec::new(),
        at: 1,
        from: None,
    }
}

/// How the in-memory [`Keep`] answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// As a store does.
    Keeps,
    /// Every call fails, as a store whose disk is gone would.
    Refuses,
    /// It keeps, but `recent` gives nothing back, as a store emptied
    /// between a write and a read would.
    Forgets,
}

/// A [`Keep`] in memory: what a session keeps, with no store behind it.
/// It records what the calls received and keeps it as the workshop's store
/// does: lines numbered from 1 across factories, each shift's skills, its
/// skill repositories and when it ended, the first answer to a line, skill
/// reads and guard holds counted, each factory's waits. `refused` holds each
/// call it refused, with the line's text for an append, so a test sees what
/// the session asked of it.
pub struct Kept {
    mode: Mutex<Mode>,
    pub lines: Mutex<Vec<(String, Line)>>,
    pub shifts: Mutex<Vec<(String, Option<String>)>>,
    repos: Mutex<Vec<BTreeMap<String, String>>>,
    ended: Mutex<BTreeMap<i64, i64>>,
    reads: Mutex<BTreeMap<(i64, String), i64>>,
    holds: Mutex<BTreeMap<(String, String), u32>>,
    answers: Mutex<BTreeMap<(String, i64), String>>,
    /// The messages a restart left without an answer, and when that was.
    marked: Mutex<BTreeMap<(String, i64), i64>>,
    waits: Mutex<BTreeMap<String, Waits>>,
    refused: Mutex<Vec<String>>,
    /// `waits` refuses to read, as a row corrupted on disk would.
    poisoned: Mutex<bool>,
    /// Each factory whose deck a successful `set_waits` wrote.
    writes: Mutex<Vec<String>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Kept {
    pub fn new(mode: Mode) -> Kept {
        Kept {
            mode: Mutex::new(mode),
            lines: Mutex::default(),
            shifts: Mutex::default(),
            repos: Mutex::default(),
            ended: Mutex::default(),
            reads: Mutex::default(),
            holds: Mutex::default(),
            answers: Mutex::default(),
            marked: Mutex::default(),
            waits: Mutex::default(),
            refused: Mutex::default(),
            poisoned: Mutex::default(),
            writes: Mutex::default(),
        }
    }

    pub fn set(&self, mode: Mode) {
        *lock(&self.mode) = mode;
    }

    /// Err when refusing, and the call is noted.
    fn check(&self, call: &str) -> Result<(), String> {
        if *lock(&self.mode) == Mode::Refuses {
            lock(&self.refused).push(call.to_owned());
            return Err(format!("store: {call} refused"));
        }
        Ok(())
    }

    pub fn refused(&self) -> Vec<String> {
        lock(&self.refused).clone()
    }

    /// The next `waits` read fails, as a corrupted row would, while the
    /// deck stays kept underneath: nothing was written.
    pub fn poison_waits(&self) {
        *lock(&self.poisoned) = true;
    }

    /// The deck reads again.
    pub fn heal_waits(&self) {
        *lock(&self.poisoned) = false;
    }

    /// Each factory whose deck a successful `set_waits` wrote, in order.
    pub fn written(&self) -> Vec<String> {
        lock(&self.writes).clone()
    }

    /// Forget the writes so far: a test's own priming is not the session's.
    pub fn clear_writes(&self) {
        lock(&self.writes).clear();
    }

    /// The deck `factory` holds, whether it would read or not.
    pub fn deck(&self, factory: &str) -> Waits {
        lock(&self.waits).get(factory).cloned().unwrap_or_default()
    }

    /// Up to `limit` lines of `factory` after number `after`, oldest first.
    pub fn since(&self, factory: &str, after: i64, limit: u32) -> Result<Vec<(i64, Line)>, String> {
        Ok(lock(&self.lines)
            .iter()
            .zip(1..)
            .filter(|((f, _), seq)| f == factory && *seq > after)
            .take(limit as usize)
            .map(|((_, l), seq)| (seq, l.clone()))
            .collect())
    }

    /// The answer kept for line `id` of `factory`.
    pub fn answer(&self, factory: &str, id: i64) -> Result<Option<String>, String> {
        Ok(lock(&self.answers).get(&(factory.to_owned(), id)).cloned())
    }

    /// What `shift` read, by path, with how many times.
    pub fn skill_reads(&self, shift: i64) -> Result<Vec<(String, i64)>, String> {
        Ok(lock(&self.reads)
            .iter()
            .filter(|((s, _), _)| *s == shift)
            .map(|((_, p), n)| (p.clone(), *n))
            .collect())
    }

    /// Each shift as the store's row holds it, in the order opened: when it
    /// ended, if it has, and the skills commit it started with.
    pub fn shift_rows(&self) -> Vec<(Option<i64>, Option<String>)> {
        let ended = lock(&self.ended);
        lock(&self.shifts)
            .iter()
            .zip(1..)
            .map(|((_, skills), id)| (ended.get(&id).copied(), skills.clone()))
            .collect()
    }

    /// The skill repositories `shift` was opened with.
    pub fn shift_skill_repos(&self, shift: i64) -> Result<BTreeMap<String, String>, String> {
        let at = usize::try_from(shift - 1).map_err(|e| e.to_string())?;
        Ok(lock(&self.repos).get(at).cloned().unwrap_or_default())
    }
}

impl Default for Kept {
    fn default() -> Kept {
        Kept::new(Mode::Keeps)
    }
}

impl Keep for Kept {
    fn open_shift(
        &self,
        factory: &str,
        _started: i64,
        skills: Option<&str>,
        repos: &BTreeMap<String, String>,
    ) -> Result<i64, String> {
        self.check("open_shift")?;
        let mut shifts = lock(&self.shifts);
        shifts.push((factory.to_owned(), skills.map(str::to_owned)));
        lock(&self.repos).push(repos.clone());
        Ok(shifts.len() as i64)
    }

    fn close_shift(&self, id: i64, _end: &ShiftEnd, ended: i64) -> Result<(), String> {
        self.check("close_shift")?;
        lock(&self.ended).insert(id, ended);
        Ok(())
    }

    fn add_skill_read(&self, shift: i64, path: &str) -> Result<(), String> {
        self.check("add_skill_read")?;
        *lock(&self.reads)
            .entry((shift, path.to_owned()))
            .or_default() += 1;
        Ok(())
    }

    fn add_guard_hold(&self, factory: &str, day: &str) -> Result<(), String> {
        self.check("add_guard_hold")?;
        *lock(&self.holds)
            .entry((factory.to_owned(), day.to_owned()))
            .or_default() += 1;
        Ok(())
    }

    fn guard_holds(&self, factory: &str, day: &str) -> Result<u32, String> {
        self.check("guard_holds")?;
        Ok(lock(&self.holds)
            .get(&(factory.to_owned(), day.to_owned()))
            .copied()
            .unwrap_or(0))
    }

    fn append(&self, factory: &str, line: &Line) -> Result<i64, String> {
        self.check(&format!("append {}", line.text))?;
        let mut lines = lock(&self.lines);
        lines.push((factory.to_owned(), line.clone()));
        Ok(lines.len() as i64)
    }

    fn set_answer(&self, factory: &str, id: i64, answer: &str) -> Result<(), String> {
        self.check("set_answer")?;
        // The first answer stays, as the store's INSERT OR IGNORE keeps it.
        lock(&self.answers)
            .entry((factory.to_owned(), id))
            .or_insert_with(|| answer.to_owned());
        Ok(())
    }

    fn leave_unanswered(
        &self,
        factory: &str,
        at: i64,
        note: &dyn Fn(&[Left]) -> Option<Line>,
    ) -> Result<(), String> {
        self.check("leave_unanswered")?;
        let mut lines = lock(&self.lines);
        let (answers, mut marked) = (lock(&self.answers), lock(&self.marked));
        let left: Vec<Left> = lines
            .iter()
            .zip(1..)
            .filter(|((f, l), id)| {
                let of = (f.clone(), *id);
                f == factory
                    && l.kind == Kind::Sender
                    && !answers.contains_key(&of)
                    && !marked.contains_key(&of)
            })
            .map(|((_, l), id)| Left {
                id,
                sender: l.from.clone().unwrap_or_else(|| "unnamed".to_owned()),
                at: l.at,
            })
            .collect();
        if left.is_empty() {
            return Ok(());
        }
        marked.extend(left.iter().map(|l| ((factory.to_owned(), l.id), at)));
        lines.extend(note(&left).map(|l| (factory.to_owned(), l)));
        Ok(())
    }

    fn unanswered(&self, factory: &str, limit: u32) -> Result<Vec<(Line, i64)>, String> {
        self.check("unanswered")?;
        let lines = self.since(factory, 0, u32::MAX)?;
        let (answers, marked) = (lock(&self.answers), lock(&self.marked));
        let skip = lines.len().saturating_sub(limit as usize);
        Ok(lines
            .into_iter()
            .skip(skip)
            .filter_map(|(id, l)| {
                let of = (factory.to_owned(), id);
                let at = marked.get(&of).filter(|_| !answers.contains_key(&of))?;
                Some((l, *at))
            })
            .collect())
    }

    fn recent(&self, factory: &str, limit: u32) -> Result<Vec<Line>, String> {
        self.check("recent")?;
        if *lock(&self.mode) == Mode::Forgets {
            return Ok(Vec::new());
        }
        let lines = lock(&self.lines);
        let mine: Vec<Line> = lines
            .iter()
            .filter(|(f, _)| f == factory)
            .map(|(_, l)| l.clone())
            .collect();
        let skip = mine.len().saturating_sub(limit as usize);
        Ok(mine.into_iter().skip(skip).collect())
    }

    fn waits(&self, factory: &str) -> Result<Waits, String> {
        self.check("waits")?;
        if *lock(&self.poisoned) {
            lock(&self.refused).push("waits".to_owned());
            return Err("store: waits: not json".to_owned());
        }
        Ok(lock(&self.waits).get(factory).cloned().unwrap_or_default())
    }

    fn set_waits(&self, factory: &str, w: &Waits) -> Result<(), String> {
        self.check("set_waits")?;
        lock(&self.waits).insert(factory.to_owned(), w.clone());
        lock(&self.writes).push(factory.to_owned());
        Ok(())
    }
}

/// `Kept` in the words of the store's rules (`testing::keeps_as_the_store_does`).
impl testing::Keeper for Kept {
    type Waits = Waits;
    fn append(&self, factory: &str, text: &str) -> i64 {
        Keep::append(self, factory, &line(Kind::Millwright, text)).unwrap()
    }
    fn recent(&self, factory: &str, limit: u32) -> Vec<String> {
        let lines = Keep::recent(self, factory, limit).unwrap();
        lines.into_iter().map(|l| l.text).collect()
    }
    fn set_answer(&self, factory: &str, id: i64, answer: &str) {
        Keep::set_answer(self, factory, id, answer).unwrap();
    }
    fn ask(&self, factory: &str, text: &str, at: i64) -> i64 {
        let l = Line {
            from: Some("one".to_owned()),
            at,
            ..line(Kind::Sender, text)
        };
        Keep::append(self, factory, &l).unwrap()
    }
    fn leave(&self, factory: &str, at: i64, say: Option<&str>) -> Vec<(i64, String, i64)> {
        let seen = std::cell::RefCell::new(Vec::new());
        let note = |left: &[Left]| {
            let words = left.iter().map(|l| (l.id, l.sender.clone(), l.at));
            seen.borrow_mut().extend(words);
            say.map(|text| line(Kind::Note, text))
        };
        Keep::leave_unanswered(self, factory, at, &note).unwrap();
        seen.into_inner()
    }
    fn left(&self, factory: &str, limit: u32) -> Vec<(String, i64)> {
        let left = Keep::unanswered(self, factory, limit).unwrap();
        left.into_iter().map(|(l, at)| (l.text, at)).collect()
    }
    fn answer(&self, factory: &str, id: i64) -> Option<String> {
        Kept::answer(self, factory, id).unwrap()
    }
    fn waits(&self, factory: &str) -> Waits {
        Keep::waits(self, factory).unwrap()
    }
    fn set_waits(&self, factory: &str, w: &Waits) {
        Keep::set_waits(self, factory, w).unwrap();
    }
}

/// A deck of two waits, from the report the waits tests read.
pub fn some_waits() -> Waits {
    let mut w = Waits::default();
    w.record(workshop_sessions::waits_of(
        include_str!("../fixtures/waits-report.md"),
        1000,
    ));
    w
}
