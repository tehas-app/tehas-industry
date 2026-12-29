//! The settings checkout as a merged commit will leave it, made in a folder
//! of its own before anything moves (tehas-app/tehas-industry#3458).
//!
//! [`stage`] copies what the check and git need of the checkout as it
//! stands, with its index, and lets git bring the copy to the commit the way
//! its merge brings a checkout: a file the commit does not touch stays as it
//! is, a change of a person's too. The settings check judges that folder.
//! [`bring`] then gives the checkout the very bytes that were judged, and
//! git takes only its branch to the commit: it writes no file of the
//! checkout itself, so what goes live is what was checked, whatever git
//! would have made of it a second time. No hook of a merge runs.
//!
//! What moves is made whole in a folder of the pull's own in git's folder
//! ([`Work`]) and written down there as a plan, before the first name of the
//! checkout changes. Each change is then one rename, so a reader never meets
//! half a file nor a name that is not the settings'. A pull that is cut
//! before the plan stands has changed nothing; one that is cut after it is
//! brought to its end by the next one, before that looks for a new commit.
//!
//! All this is done under git's own lock on the index. A reader of the
//! settings that looks for it ([`settings::files_now`]) waits, and no
//! person's git comes between.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use provision::create::Runner;
use sha2::{Digest, Sha256};

use super::{
    Blob, Held, changes, cleaned, did_not_move, ends, idle, moved, own, own_bytes, own_set, touched,
};

#[cfg(test)]
mod tests;

/// Between two changes of the disk, where a kill may come: the tests end the
/// process here, at each one in turn.
#[cfg(test)]
use tests::step;
#[cfg(not(test))]
fn step() {}

/// What stands at each path below a folder, folders before what is in them.
type Tree = BTreeMap<PathBuf, Node>;

#[derive(Clone, Debug)]
enum Node {
    Folder,
    Link(PathBuf),
    File {
        bytes: Vec<u8>,
        mode: u32,
    },
    /// Something neither the check nor the commit needs, a folder or not: it
    /// has a name, and was not read.
    Named(bool),
}

impl Node {
    /// The same to a reader, whenever it was written.
    fn is(&self, other: &Node) -> bool {
        match (self, other) {
            (Node::Folder, Node::Folder) | (Node::Named(_), Node::Named(_)) => true,
            (Node::Link(a), Node::Link(b)) => a == b,
            (Node::File { bytes, mode }, Node::File { bytes: b, mode: m }) => {
                bytes == b && mode == m
            }
            _ => false,
        }
    }
}

fn same(a: &Tree, b: &Tree) -> bool {
    a.len() == b.len() && a.iter().all(|(p, n)| b.get(p).is_some_and(|o| o.is(n)))
}

/// A checkout as a commit will leave it.
pub struct Staged {
    from: String,
    to: String,
    needs: Needs,
    before: Tree,
    after: Tree,
    /// Git's index as it was, by its sum, and as the commit leaves it.
    index_was: String,
    index: Vec<u8>,
    /// The files that already held what comes in.
    files: Vec<String>,
}

/// What is read of a checkout: the settings, all that a commit touches, and
/// the attributes git reads beside it.
struct Needs {
    within: PathBuf,
    touched: BTreeSet<PathBuf>,
    /// Repositories of their own in the checkout, of which the commit names
    /// another state: git leaves what is in them, and so does the pull.
    apart: BTreeSet<PathBuf>,
}

impl Needs {
    fn settings(&self, path: &Path) -> bool {
        path.starts_with(&self.within)
    }

    fn touches(&self, path: &Path) -> bool {
        path.ancestors().any(|p| self.touched.contains(p))
    }

    /// Whether what is in the folder `path` is looked at.
    fn opens(&self, path: &Path) -> bool {
        !self.apart.contains(path)
            && (self.settings(path)
                || self.touches(path)
                || self.within.starts_with(path)
                || self.touched.iter().any(|t| t.starts_with(path)))
    }

    /// Whether `path` may be missing from the settings and they still load, as
    /// others than they are: that nothing there can be read is no small
    /// matter. Any other file that they need is missed by the check.
    fn loads(&self, path: &Path) -> bool {
        path.strip_prefix(&self.within)
            .is_ok_and(|p| p.starts_with("factories") || p == Path::new(settings::MODELS))
    }

    /// What stands in `top`, git's own folder left out. No link is followed.
    fn look(&self, top: &Path) -> Result<Tree, String> {
        let mut out = Tree::new();
        let mut folders = vec![PathBuf::new()];
        while let Some(within) = folders.pop() {
            for path in names(top, &within)? {
                let reads = self.settings(&path)
                    || self.touches(&path)
                    || path.file_name() == Some(OsStr::new(".gitattributes"));
                let at = top.join(&path);
                let node = match fs::symlink_metadata(&at) {
                    Ok(m) if m.is_dir() => match self.opens(&path) {
                        false => Ok(Node::Named(true)),
                        // Looked into here, so that one that is closed is
                        // known for that before its turn comes.
                        true => fs::read_dir(&at).map(|_| Node::Folder),
                    },
                    Ok(_) if !reads => Ok(Node::Named(false)),
                    Ok(m) => read(&at, &m),
                    Err(e) => Err(e),
                };
                let node = match node {
                    Ok(node) => node,
                    // It went since its name was read.
                    Err(e) if e.kind() == ErrorKind::NotFound => continue,
                    Err(e) if self.touches(&path) || self.loads(&path) => {
                        return Err(format!("{}: {e}", at.display()));
                    }
                    Err(_) => Node::Named(at.is_dir()),
                };
                if matches!(node, Node::Folder) {
                    folders.push(path.clone());
                }
                out.insert(path, node);
            }
        }
        Ok(out)
    }
}

/// The paths in the folder `within` of `top`, git's own folder left out.
fn names(top: &Path, within: &Path) -> Result<Vec<PathBuf>, String> {
    let dir = top.join(within);
    let entries = fs::read_dir(&dir).and_then(|all| all.collect::<Result<Vec<_>, _>>());
    let entries = entries.map_err(|e| format!("{}: {e}", dir.display()))?;
    let paths = entries.iter().map(|e| within.join(e.file_name()));
    Ok(paths.filter(|p| p != Path::new(".git")).collect())
}

/// The file or the link at `at`, whose look is `m`.
fn read(at: &Path, m: &fs::Metadata) -> std::io::Result<Node> {
    if m.is_symlink() {
        return fs::read_link(at).map(Node::Link);
    }
    if !m.is_file() {
        return Err(std::io::Error::other("it is no file, folder or link"));
    }
    Ok(Node::File {
        bytes: fs::read(at)?,
        mode: m.mode() & 0o7777,
    })
}

/// Make `into`, which must not be there yet, the checkout at `top` as the
/// commit `to` will leave it, as far as the settings in its folder `within`
/// and the commit go. The checkout is only read. Err says what is in the
/// way, as git's merge would be stopped by it.
pub fn stage<R: Runner>(
    r: &R,
    top: &Path,
    within: &Path,
    to: &str,
    into: &Path,
) -> Result<Staged, String> {
    let (from, to) = ends(r, top, to)?;
    let live = index_of(r, top)?;
    let was = fs::read(&live).map_err(|e| format!("{}: {e}", live.display()))?;
    let comes = touched(r, top, &from, &to)?;
    let mut needs = Needs {
        within: within.to_owned(),
        touched: comes.iter().map(|t| t.path.clone()).collect(),
        apart: BTreeSet::new(),
    };
    for c in &comes {
        let link = |b: &Option<Blob>| b.as_ref().is_none_or(|b| b.mode == "160000");
        let full = fs::read_dir(top.join(&c.path)).is_ok_and(|mut d| d.next().is_some());
        let alone = !needs
            .touched
            .iter()
            .any(|t| t != &c.path && t.starts_with(&c.path));
        let known = c.from.is_some() || c.to.is_some();
        if link(&c.from) && link(&c.to) && known && full && alone {
            needs.apart.insert(c.path.clone());
        }
    }
    let before = needs.look(top)?;
    step();
    // Asked after the look: what a person writes from here on is either seen
    // in these answers or found by [`bring`], which looks once more.
    idle(r, top)?;
    let changes = changes(r, top, &from, &to)?;
    fs::create_dir_all(into).map_err(|e| format!("{}: {e}", into.display()))?;
    for (path, node) in &before {
        make(&into.join(path), node)?;
    }
    let mut index = into.as_os_str().to_owned();
    index.push(".index");
    let index = PathBuf::from(index);
    whole(&index, &was)?;

    // Whether a person changed a file is told here, before git writes: it
    // reads a file again that was written in the second in which the index
    // was, by the attributes of today, and one that nobody touched can look
    // changed then.
    let stands = unchanged(&own_bytes(r, top, &["ls-files", "--debug", "-z"])?, top);
    let goes: BTreeSet<&Path> = changes
        .iter()
        .filter(|c| c.to.is_none())
        .map(|c| &*c.path)
        .collect();
    let mut files = Vec::new();
    for c in &changes {
        // A file gives way to a folder, or a folder with all that is in it to
        // a file: each of those is a change of its own.
        let turns = match before.get(&c.path) {
            Some(Node::Folder) => below(&before, &c.path)
                .all(|(p, n)| matches!(n, Node::Folder) || goes.contains(&**p)),
            _ => c.path.ancestors().skip(1).any(|p| goes.contains(p)),
        };
        let folder = match turns {
            true => &Held::Nothing,
            false => &c.folder,
        };
        let (from, to) = (c.from.as_ref(), c.to.as_ref());
        if needs.apart.contains(&c.path) && (c.index.is(from) || c.index.is(to)) {
            continue;
        }
        if to.is_some() && folder.is(to) && (c.index.is(from) || c.index.is(to)) {
            files.push(c.path.display().to_string());
        } else if c.index.is(to) && folder.is(to) {
            // It is gone already, from the index too.
        } else if !c.index.is(from)
            || !(*folder == Held::Nothing
                || folder.is(from)
                || stands.contains(&c.path)
                || cleaned(r, top, c)?)
        {
            return Err(format!(
                "{} holds a change that is not the one that comes in",
                c.path.display()
            ));
        }
    }

    // Git works on the copy with the checkout's own settings.
    let folder = format!("--work-tree={}", into.display());
    let env = [("GIT_INDEX_FILE".to_owned(), index.display().to_string())];
    let read = ["read-tree", "--reset", "-u", from.as_str(), to.as_str()];
    own_set(r, top, &[&folder], &read, &env)?;
    let mut after = needs.look(into)?;
    for (path, node) in &before {
        // It stands in the checkout with what is in it. The check finds
        // nothing there, as it would find what it cannot read.
        let Node::Named(folder) = node else {
            continue;
        };
        let at = into.join(path);
        let gone = match folder {
            true => fs::remove_dir(&at),
            false => fs::remove_file(&at),
        };
        match gone {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(format!("{}: {e}", at.display()));
            }
            _ => after.insert(path.clone(), node.clone()),
        };
    }
    let bytes = fs::read(&index).map_err(|e| format!("{}: {e}", index.display()))?;
    let _ = fs::remove_file(&index);
    Ok(Staged {
        from,
        to,
        needs,
        before,
        after,
        index_was: sum(&was),
        index: bytes,
        files,
    })
}

/// The files that stand in `top` just as the index has them, by its own
/// listing `debug`: their times to the nanosecond, their size and inode.
fn unchanged(debug: &[u8], top: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let mut rest = debug;
    while let Some(end) = rest.iter().position(|b| *b == 0) {
        let path = PathBuf::from(OsStr::from_bytes(&rest[..end]));
        rest = &rest[end + 1..];
        // Five lines of numbers with a word before each.
        let mut numbers = Vec::new();
        for _ in 0..5 {
            let end = rest.iter().position(|b| *b == b'\n').unwrap_or(rest.len());
            let line = String::from_utf8_lossy(&rest[..end]).into_owned();
            let words = line.split(|c: char| !c.is_ascii_alphanumeric());
            numbers.extend(words.filter_map(|w| w.parse::<u64>().ok()));
            rest = rest.get(end + 1..).unwrap_or_default();
        }
        let [cs, cn, ms, mn, _, ino, _, _, size, ..] = numbers[..] else {
            continue;
        };
        // The index has 32 bits for each.
        let low = |n: u64| n & 0xffff_ffff;
        let is = |m: fs::Metadata| {
            let has = [m.ctime(), m.ctime_nsec(), m.mtime(), m.mtime_nsec()];
            let has = has.map(|n| low(n.cast_unsigned()));
            has == [cs, cn, ms, mn] && low(m.ino()) == ino && low(m.len()) == size
        };
        if fs::symlink_metadata(top.join(&path)).is_ok_and(is) {
            out.insert(path);
        }
    }
    out
}

/// One path of the checkout that is another one after the commit: a file, a
/// link, or a folder with all that is in it, by its sum. None: nothing there.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Change {
    path: PathBuf,
    was: Option<String>,
    is: Option<String>,
    /// Neither is a folder: the one is renamed over the other.
    over: bool,
}

/// What a pull is about to do, as [`Work`] keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Plan {
    from: String,
    to: String,
    index_was: String,
    changes: Vec<Change>,
}

impl Plan {
    fn of(s: &Staged) -> Plan {
        let mut changes: Vec<Change> = Vec::new();
        let paths: BTreeSet<&PathBuf> = s.before.keys().chain(s.after.keys()).collect();
        for path in paths {
            let (was, is) = (s.before.get(path), s.after.get(path));
            let stays = was.zip(is).is_some_and(|(a, b)| a.is(b));
            if stays || changes.iter().any(|c| path.starts_with(&c.path)) {
                continue;
            }
            let folder = |n: Option<&Node>| matches!(n, Some(Node::Folder));
            changes.push(Change {
                path: path.clone(),
                was: was.map(|_| sum_of(&s.before, path)),
                is: is.map(|_| sum_of(&s.after, path)),
                over: was.is_some() && is.is_some() && !folder(was) && !folder(is),
            });
        }
        // What comes before what goes.
        changes.sort_by_key(|c| c.is.is_none());
        Plan {
            from: s.from.clone(),
            to: s.to.clone(),
            index_was: s.index_was.clone(),
            changes,
        }
    }

    /// Words with a NUL after each, as a path can hold any other byte.
    fn text(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut say = |word: &[u8]| {
            out.extend(word);
            out.push(0);
        };
        for word in [&self.from, &self.to, &self.index_was] {
            say(word.as_bytes());
        }
        for c in &self.changes {
            say(c.path.as_os_str().as_bytes());
            say(c.was.as_deref().unwrap_or("-").as_bytes());
            say(c.is.as_deref().unwrap_or("-").as_bytes());
            say(if c.over { b"over" } else { b"apart" });
        }
        out
    }

    fn read(text: &[u8]) -> Option<Plan> {
        let words: Vec<&[u8]> = text.strip_suffix(&[0])?.split(|b| *b == 0).collect();
        let word = |w: &[u8]| String::from_utf8(w.to_vec()).ok();
        let some = |w: &[u8]| word(w).map(|w| (w != "-").then_some(w));
        let (head, rest) = words.split_at_checked(3)?;
        let changes = rest.chunks(4).map(|c| {
            let [path, was, is, over] = c else {
                return None;
            };
            Some(Change {
                path: PathBuf::from(OsStr::from_bytes(path)),
                was: some(was)?,
                is: some(is)?,
                over: *over == b"over",
            })
        });
        Some(Plan {
            from: word(head[0])?,
            to: word(head[1])?,
            index_was: word(head[2])?,
            changes: changes.collect::<Option<_>>()?,
        })
    }
}

/// The pull's own folder in git's folder of the checkout, on the file system
/// of the checkout, held by this process alone while it lives.
pub struct Work {
    dir: PathBuf,
    /// Git's index of the checkout.
    index: PathBuf,
    /// The commit that a pull before this was on its way to when it was cut,
    /// which this one has brought live.
    pub ended: Option<String>,
    left: RefCell<Vec<PathBuf>>,
    _alone: settings::Held,
}

/// How many times something can be left that cannot be deleted.
const LEFT_MOST: usize = 16;

/// The folder's name in git's.
const WORK: &str = "industry-settings-pull";

/// Take the pull's folder of the checkout at `top`, bring a pull that was cut
/// to its end, and clear what it left.
pub fn open<R: Runner>(r: &R, top: &Path) -> Result<Work, String> {
    let git = own_bytes(r, top, &["rev-parse", "--absolute-git-dir"])?;
    let git = git.strip_suffix(b"\n").unwrap_or(&git);
    let dir = Path::new(OsStr::from_bytes(git)).join(WORK);
    let said = |e: std::io::Error| format!("{}: {e}", dir.display());
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(said)?;
    let alone = settings::lock_as(&dir, "lock").map_err(|e| match e {
        settings::Locked::Held(_) => "another settings pull is at work in it".to_owned(),
        settings::Locked::Failed(e) => e,
    })?;
    let mut work = Work {
        index: index_of(r, top)?,
        dir,
        ended: None,
        left: RefCell::default(),
        _alone: alone,
    };
    // Nobody else holds the folder, so a lock on the index that is the
    // folder's own is one that a killed pull left.
    work.let_go();
    let at = work.dir.join("plan");
    match fs::read(&at) {
        Ok(text) => {
            let plan = Plan::read(&text).ok_or(format!("{}: it does not read", at.display()))?;
            work.end(r, top, &plan)?;
        }
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", at.display())),
    }
    work.clear()?;
    Ok(work)
}

/// Bring the checkout at `top` to what `s` holds. One that is not as
/// [`stage`] read it is left as it is. Returns the files that already held
/// what comes in.
pub fn bring<R: Runner>(r: &R, top: &Path, work: &Work, s: &Staged) -> Result<Vec<String>, String> {
    let as_it_is = |e: String| format!("the settings checkout is left as it is: {e}");
    let _held = work.hold().map_err(as_it_is)?;
    // Git can begin nothing now that needs the index.
    idle(r, top).map_err(as_it_is)?;
    let was = fs::read(&work.index).map_err(|e| as_it_is(e.to_string()))?;
    if ends(r, top, &s.to).map_err(as_it_is)?.0 != s.from
        || sum(&was) != s.index_was
        || !same(&s.needs.look(top).map_err(as_it_is)?, &s.before)
    {
        return Err(as_it_is(
            "it was changed while the commit was checked".to_owned(),
        ));
    }
    let plan = Plan::of(s);
    if let Err(e) = work.prepare(top, &plan, s) {
        let _ = work.clear();
        return Err(as_it_is(e));
    }
    work.go(r, top, &plan, false)?;
    let _ = work.clear();
    Ok(s.files.clone())
}

impl Work {
    /// The folders that this pull took away and could not delete, each told
    /// once.
    pub fn left(&self) -> Vec<PathBuf> {
        self.left.take()
    }

    /// The place `n` for what cannot be deleted.
    fn left_at(&self, n: usize) -> PathBuf {
        self.dir.join("left").join(n.to_string())
    }

    /// The first such place that is free.
    fn left_free(&self) -> Option<PathBuf> {
        let mut all = (0..LEFT_MOST).map(|n| self.left_at(n));
        all.find(|at| at.symlink_metadata().is_err())
    }

    /// Delete the folder `at`, and of one that cannot be deleted whole all
    /// that can be.
    fn delete(at: &Path) -> std::io::Result<()> {
        match fs::remove_dir_all(at) {
            Err(e) if e.kind() != ErrorKind::NotFound => {}
            _ => return Ok(()),
        }
        for entry in fs::read_dir(at)? {
            let at = entry?.path();
            let _ = fs::remove_dir_all(&at).or_else(|_| fs::remove_file(&at));
        }
        fs::remove_dir(at)
    }

    fn new_at(&self, n: usize) -> PathBuf {
        self.dir.join("new").join(n.to_string())
    }

    fn old_at(&self, n: usize) -> PathBuf {
        self.dir.join("old").join(n.to_string())
    }

    /// Take git's lock on the index. It is a second name of a file of this
    /// folder, so it is there whole or not at all, and is known for this
    /// folder's own. One that git holds is left.
    fn hold(&self) -> Result<Holds<'_>, String> {
        let (own, lock) = (self.dir.join("held"), self.index_lock());
        whole(&own, b"industry settings pull\n")?;
        step();
        fs::hard_link(&own, &lock).map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => {
                format!("another git is at work in it: {} is there", lock.display())
            }
            _ => format!("{}: {e}", lock.display()),
        })?;
        step();
        Ok(Holds(self))
    }

    fn index_lock(&self) -> PathBuf {
        let mut at = self.index.as_os_str().to_owned();
        at.push(".lock");
        PathBuf::from(at)
    }

    /// Let the index go, if it is this folder that holds it.
    fn let_go(&self) {
        let (own, lock) = (self.dir.join("held"), self.index_lock());
        let id = |at: &Path| fs::symlink_metadata(at).ok().map(|m| (m.dev(), m.ino()));
        if id(&own).is_some() && id(&own) == id(&lock) {
            let _ = fs::remove_file(&lock);
            step();
        }
        let _ = fs::remove_file(&own);
    }

    /// Take away what a move was made of, the plan first. A folder that went
    /// from the checkout can hold one that this user may not empty: it is put
    /// aside then, so that it is in the way of no other pull, and each one
    /// tries again.
    fn clear(&self) -> Result<(), String> {
        for n in 0..LEFT_MOST {
            let _ = Work::delete(&self.left_at(n));
        }
        // Only an empty one goes.
        let _ = fs::remove_dir(self.dir.join("left"));
        for name in ["plan", "plan.new", "index", "index.lock", "new", "old"] {
            let at = self.dir.join(name);
            let gone = match name {
                "new" | "old" => Work::delete(&at).or_else(|e| self.put_aside(&at).ok_or(e)),
                _ => fs::remove_file(&at),
            };
            match gone {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    return Err(format!("{}: {e}", at.display()));
                }
                _ => step(),
            }
        }
        Ok(())
    }

    /// Move `at`, which cannot be deleted, to a free place. None if it stays.
    fn put_aside(&self, at: &Path) -> Option<()> {
        let to = self.left_free()?;
        fs::create_dir_all(parent(&to)).ok()?;
        fs::rename(at, &to).ok()?;
        self.left.borrow_mut().push(to);
        Some(())
    }

    /// Make all that `plan` moves, and then write the plan. Nothing of the
    /// checkout is touched, and all that needs room on the disk is done.
    fn prepare(&self, top: &Path, plan: &Plan, s: &Staged) -> Result<(), String> {
        let device = |at: &Path| {
            let m = fs::symlink_metadata(at).map_err(|e| format!("{}: {e}", at.display()));
            m.map(|m| m.dev())
        };
        let own = device(&self.dir)?;
        if plan.changes.iter().any(|c| c.was.is_some() && !c.over) && self.left_free().is_none() {
            return Err(format!(
                "{} holds {LEFT_MOST} folders that earlier pulls could not delete: delete them",
                self.dir.join("left").display()
            ));
        }
        for name in ["new", "old"] {
            let at = self.dir.join(name);
            fs::create_dir(&at).map_err(|e| format!("{}: {e}", at.display()))?;
            step();
        }
        for (n, c) in plan.changes.iter().enumerate() {
            let folder = parent(&top.join(&c.path));
            for at in [folder, top.join(&c.path)] {
                // A folder that comes with this commit is on no device yet.
                if at.symlink_metadata().is_ok() && device(&at)? != own {
                    return Err(format!(
                        "{} is on another file system than {}, so nothing can be moved there \
                         whole",
                        at.display(),
                        self.dir.display()
                    ));
                }
            }
            if c.is.is_some() {
                make_all(&self.new_at(n), &s.after, &c.path)?;
            }
            // The rest that goes is moved here, not copied.
            if c.over {
                make_all(&self.old_at(n), &s.before, &c.path)?;
            }
        }
        let mode = fs::metadata(&self.index).map(|m| m.mode() & 0o7777);
        let mode = mode.map_err(|e| format!("{}: {e}", self.index.display()))?;
        let index = self.dir.join("index");
        whole(&index, &s.index)?;
        fs::set_permissions(&index, fs::Permissions::from_mode(mode))
            .map_err(|e| format!("{}: {e}", index.display()))?;
        for at in [self.dir.join("new"), self.dir.join("old")] {
            sync(&at)?;
        }
        step();
        whole(&self.dir.join("plan.new"), &plan.text())?;
        step();
        rename(&self.dir.join("plan.new"), &self.dir.join("plan"))?;
        sync(&self.dir)
    }

    /// Bring a pull that was cut after its plan stood to its end.
    fn end<R: Runner>(&mut self, r: &R, top: &Path, plan: &Plan) -> Result<(), String> {
        let head = own(r, top, &["rev-parse", "--verify", "HEAD^{commit}"])?;
        // At the commit, all but the clearing was done. At a third one, a
        // person has taken the checkout elsewhere since.
        if head.trim() != plan.from {
            return Ok(());
        }
        let held = self.hold()?;
        idle(r, top)?;
        self.go(r, top, plan, true)?;
        drop(held);
        self.ended = Some(plan.to.clone());
        Ok(())
    }

    /// Do what `plan` says from where it stands: the files, git's index, the
    /// branch. `again`: a pull before this was cut on the way. A failure among
    /// the files takes them back; one after them leaves the plan, and the
    /// next pull goes on.
    fn go<R: Runner>(&self, r: &R, top: &Path, plan: &Plan, again: bool) -> Result<(), String> {
        for (n, c) in plan.changes.iter().enumerate() {
            step();
            if let Err(e) = self.change(top, n, c, again) {
                let back = plan.changes.iter().enumerate().rev();
                let back: Vec<String> = back
                    .filter_map(|(n, c)| self.back(top, n, c).err())
                    .collect();
                return Err(match back.join("; ") {
                    b if b.is_empty() => {
                        self.clear()?;
                        format!("the settings checkout is left as it is: {e}")
                    }
                    b => format!(
                        "the settings checkout did not move, and not all of it is back: {e}; {b}. \
                         The next settings pull goes on from it"
                    ),
                });
            }
        }
        let stop = |e: String| did_not_move(r, top, &plan.from, &plan.to, &e);
        for at in plan.changes.iter().map(|c| parent(&top.join(&c.path))) {
            // One that a person took away has nothing to be kept.
            if at.is_dir() {
                sync(&at).map_err(stop)?;
            }
        }
        step();
        let index = self.dir.join("index");
        let now = fs::read(&self.index).map(|now| sum(&now));
        if index.exists() && now.is_ok_and(|now| now == plan.index_was) {
            // Git takes in the files that moved. It knows by the time of the
            // index before which others it has to look at again, and says so
            // in this one; where it cannot, it looks at them the next time.
            let time = fs::metadata(&self.index).and_then(|m| m.modified());
            if let Ok(time) = time {
                keep_time(&index, time).map_err(stop)?;
            }
            let env = [("GIT_INDEX_FILE".to_owned(), index.display().to_string())];
            // The lock of a git that was killed here, which was this folder's.
            let _ = fs::remove_file(self.dir.join("index.lock"));
            let _ = own_set(r, top, &[], &["update-index", "-q", "--refresh"], &env);
            step();
            rename(&index, &self.index).map_err(stop)?;
        }
        step();
        let why = "settings pull: Fast-forward";
        let words = ["update-ref", "-m", why, "HEAD", &plan.to, &plan.from];
        moved(r, top, &words).map_err(stop)?;
        step();
        Ok(())
    }

    /// Make the one change `c`, the `n`th of the plan.
    fn change(&self, top: &Path, n: usize, c: &Change, again: bool) -> Result<(), String> {
        let (at, new, old) = (top.join(&c.path), self.new_at(n), self.old_at(n));
        let now = stands(&at)?;
        if now == c.is {
            return Ok(());
        }
        // A folder that gives its name away went first, and the pull was cut.
        let half = now.is_none() && !c.over && old.symlink_metadata().is_ok();
        if now != c.was && !half {
            // Somebody wrote there since: what they wrote stays.
            return match again {
                true => Ok(()),
                false => Err(format!("{} was changed meanwhile", c.path.display())),
            };
        }
        // A machine that lost its power may have kept the plan and not all that
        // was made for it.
        if again && c.is.is_some() && stands(&new)? != c.is {
            return Err(format!("{} was not kept whole", new.display()));
        }
        if now.is_some() && !c.over {
            // Refused for a folder that this user may not write, whoever owns
            // the one around it. It would stay live, so the pull stops.
            fs::rename(&at, &old).map_err(|e| {
                format!(
                    "{} cannot be moved away: {e}. Give it and the folder it is in, with all that \
                     is in them, to the user whose checkout this is, with the right to write",
                    at.display()
                )
            })?;
            step();
        }
        match c.is {
            Some(_) => rename(&new, &at),
            None => Ok(()),
        }
    }

    /// Take the change `c` back, where the checkout holds what the pull put
    /// there. What anybody else wrote stays.
    fn back(&self, top: &Path, n: usize, c: &Change) -> Result<(), String> {
        let (at, new, old) = (top.join(&c.path), self.new_at(n), self.old_at(n));
        let now = stands(&at)?;
        if now == c.was || (now != c.is && now.is_some()) {
            return Ok(());
        }
        step();
        if c.over {
            return match now.is_some() {
                true => rename(&old, &at),
                false => Ok(()),
            };
        }
        if now.is_some() {
            rename(&at, &new)?;
            step();
        }
        match old.symlink_metadata() {
            Ok(_) => rename(&old, &at),
            Err(_) => Ok(()),
        }
    }
}

/// Git's lock on the index, held by the pull's folder. Dropped, it is gone.
struct Holds<'a>(&'a Work);

impl Drop for Holds<'_> {
    fn drop(&mut self) {
        self.0.let_go();
    }
}

fn index_of<R: Runner>(r: &R, top: &Path) -> Result<PathBuf, String> {
    let at = own_bytes(r, top, &["rev-parse", "--git-path", "index"])?;
    let at = at.strip_suffix(b"\n").unwrap_or(&at).to_vec();
    Ok(top.join(std::ffi::OsString::from_vec(at)))
}

fn parent(at: &Path) -> PathBuf {
    at.parent().unwrap_or(Path::new("/")).to_owned()
}

fn rename(from: &Path, to: &Path) -> Result<(), String> {
    fs::rename(from, to).map_err(|e| format!("{}: {e}", to.display()))
}

fn sync(at: &Path) -> Result<(), String> {
    let done = fs::File::open(at).and_then(|f| f.sync_all());
    done.map_err(|e| format!("{}: {e}", at.display()))
}

fn keep_time(at: &Path, written: std::time::SystemTime) -> Result<(), String> {
    fs::File::open(at)
        .and_then(|f| f.set_modified(written))
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// Write the file `at` whole and to the disk, for this user alone.
fn whole(at: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut open = fs::OpenOptions::new();
    let file = open.write(true).create(true).truncate(true).mode(0o600);
    file.open(at)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        })
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// Make `node` at `at`, where nothing stands. What was not read is empty.
fn make(at: &Path, node: &Node) -> Result<(), String> {
    let said = |e: std::io::Error| format!("{}: {e}", at.display());
    match node {
        Node::Folder | Node::Named(true) => fs::create_dir(at).map_err(said),
        Node::Link(to) => symlink(to, at).map_err(said),
        Node::Named(false) => whole(at, b""),
        Node::File { bytes, mode } => {
            whole(at, bytes)?;
            fs::set_permissions(at, fs::Permissions::from_mode(*mode)).map_err(said)
        }
    }
}

/// What `tree` has below `path`.
fn below<'a>(tree: &'a Tree, path: &'a Path) -> impl Iterator<Item = (&'a PathBuf, &'a Node)> {
    let from = tree.range(path.to_owned()..);
    from.take_while(move |(p, _)| p.starts_with(path))
}

/// Make at `at` what `tree` has at `path`, with all that is in it.
fn make_all(at: &Path, tree: &Tree, path: &Path) -> Result<(), String> {
    for (p, node) in below(tree, path) {
        let within = p.strip_prefix(path).unwrap_or(p);
        let to = match within.as_os_str().is_empty() {
            true => at.to_owned(),
            false => at.join(within),
        };
        make(&to, node)?;
        step();
    }
    Ok(())
}

fn sum(bytes: &[u8]) -> String {
    let sum = Sha256::digest(bytes);
    sum.iter().map(|b| format!("{b:02x}")).collect()
}

/// The sum of what `tree` has at `path`, with all that is in it: names,
/// kinds, the files' bits and bytes.
fn sum_of(tree: &Tree, path: &Path) -> String {
    let mut all = Sha256::new();
    for (p, node) in below(tree, path) {
        let within = p.strip_prefix(path).unwrap_or(p).as_os_str().as_bytes();
        let (kind, bytes) = match node {
            Node::Folder => ("folder".to_owned(), &[][..]),
            Node::Named(_) => ("named".to_owned(), &[][..]),
            Node::Link(to) => ("link".to_owned(), to.as_os_str().as_bytes()),
            Node::File { bytes, mode } => (format!("file {mode:o}"), &bytes[..]),
        };
        for part in [within, kind.as_bytes(), bytes] {
            all.update((part.len() as u64).to_be_bytes());
            all.update(part);
        }
    }
    all.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The sum of what stands at `at`, None where nothing does.
fn stands(at: &Path) -> Result<Option<String>, String> {
    let said = |at: &Path, e: std::io::Error| format!("{}: {e}", at.display());
    let m = match fs::symlink_metadata(at) {
        Ok(m) => m,
        // A name on the way that is no folder has nothing below it.
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(None);
        }
        Err(e) => return Err(said(at, e)),
    };
    // As a tree in which `at` itself is the one name at the top.
    let top = PathBuf::from("at");
    let mut tree = Tree::new();
    let mut left = vec![(top.clone(), at.to_owned(), m)];
    while let Some((path, at, m)) = left.pop() {
        if !m.is_dir() {
            tree.insert(path, read(&at, &m).map_err(|e| said(&at, e))?);
            continue;
        }
        for entry in fs::read_dir(&at).map_err(|e| said(&at, e))? {
            let entry = entry.map_err(|e| said(&at, e))?;
            let below = entry.path();
            let m = fs::symlink_metadata(&below).map_err(|e| said(&below, e))?;
            left.push((path.join(entry.file_name()), below, m));
        }
        tree.insert(path, Node::Folder);
    }
    Ok(Some(sum_of(&tree, &top)))
}
