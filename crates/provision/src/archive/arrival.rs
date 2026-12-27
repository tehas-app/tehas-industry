//! The folder one run's copy of the cycles arrives in, and its move into the
//! history.
//!
//! The folder is the run's own, beside `cycles`, and the name the copy goes
//! to inside it is not there yet, so what the machine holds under `cycles`
//! lands right there and never one folder deeper. What arrived is looked at
//! whole before any of it moves, and then moves by renames. It is synced
//! before they begin, and each folder they put a name in after them, so the
//! cursor, written next, is never on the disk before the copies. All of it
//! belongs to the history's owner, also when root runs the copy.
//!
//! Each step here asks the kind of the name itself. The run holds the
//! project's lock, so no other run works in the history meanwhile. A path in
//! an error is quoted as Rust quotes it.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, DirBuilder, FileType, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::CYCLES;

/// How the name of a run's folder begins; the run's process ends it.
const FRESH: &str = ".cycles.new.";

/// What stands at a name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Folder,
    File,
    Link,
    Other,
}

impl Kind {
    fn of(t: FileType) -> Kind {
        if t.is_symlink() {
            Kind::Link
        } else if t.is_dir() {
            Kind::Folder
        } else if t.is_file() {
            Kind::File
        } else {
            Kind::Other
        }
    }

    /// What stands at `path`, or None when nothing does.
    pub(super) fn at(path: &Path) -> Result<Option<Kind>, String> {
        match fs::symlink_metadata(path) {
            Ok(m) => Ok(Some(Kind::of(m.file_type()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(said(path, &e)),
        }
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Kind::Folder => "a folder",
            Kind::File => "a file",
            Kind::Link => "a link",
            Kind::Other => "neither a folder nor a file",
        })
    }
}

fn said(path: &Path, e: &io::Error) -> String {
    format!("{path:?}: {e}")
}

/// What the folder `at` holds, each name with its kind.
pub(super) fn entries(at: &Path) -> Result<Vec<(OsString, Kind)>, String> {
    fs::read_dir(at)
        .and_then(|all| {
            all.map(|e| e.and_then(|e| Ok((e.file_name(), Kind::of(e.file_type()?)))))
                .collect()
        })
        .map_err(|e| said(at, &e))
}

/// The names in `history` of the folders that cut runs left, each the copy of a
/// run that did not end.
pub(super) fn left(history: &Path) -> Result<Vec<OsString>, String> {
    let ours = |name: &OsString| name.as_encoded_bytes().starts_with(FRESH.as_bytes());
    let names = entries(history)?.into_iter().map(|(name, _)| name);
    Ok(names.filter(ours).collect())
}

/// A copy came down to `at`, and it is `want`.
pub(super) fn arrived(at: &Path, want: Kind) -> Result<(), String> {
    match Kind::at(at)? {
        Some(kind) if kind == want => Ok(()),
        Some(kind) => Err(format!("what arrived is {kind}, not {want}")),
        None => Err("nothing arrived".to_owned()),
    }
}

/// The fresh folder of one run, mode 700. It goes with its holder, and what
/// is still in it goes too.
pub(super) struct Arrival(PathBuf);

impl Arrival {
    /// The run's folder in `history`, made new once the folders that cut
    /// runs left there are gone. One that does not go is said, and stays.
    pub(super) fn new(history: &Path, say: &mut impl FnMut(&str)) -> Result<Arrival, String> {
        for name in left(history)? {
            if let Err(e) = clear(&history.join(name)) {
                say(&format!("a folder that a cut run left stays: {e}"));
            }
        }
        let at = history.join(format!("{FRESH}{}", std::process::id()));
        DirBuilder::new()
            .mode(0o700)
            .create(&at)
            .map_err(|e| said(&at, &e))?;
        Ok(Arrival(at))
    }

    /// Where the copy of the machine's `cycles` goes.
    pub(super) fn target(&self) -> PathBuf {
        self.0.join(CYCLES)
    }

    /// Where a copy of the one cycle `name` goes, its folder made.
    pub(super) fn place(&self, name: &str) -> Result<PathBuf, String> {
        let top = self.target();
        fs::create_dir(&top).map_err(|e| said(&top, &e))?;
        Ok(top.join(name))
    }

    /// Move what arrived into `history`, on the disk once this returns.
    /// Nothing moves unless all of it is folders and files and each has its
    /// place there.
    pub(super) fn put_in(&self, history: &Path) -> Result<(), String> {
        self.put_in_by(history, &mut super::sync)
    }

    /// [`Arrival::put_in`], each file and folder synced by `sync`.
    fn put_in_by(
        &self,
        history: &Path,
        sync: &mut impl FnMut(&Path) -> io::Result<()>,
    ) -> Result<(), String> {
        let all = self.look(super::owner(history)?)?;
        let moves = moves(&self.0, history, false)?;
        for at in &all {
            sync(at).map_err(|e| said(at, &e))?;
        }
        put(&moves, sync)
    }

    /// What arrived is a folder, and it holds folders and files alone: each
    /// of them, opened to its owner, who is now `owner`.
    fn look(&self, owner: super::Owner) -> Result<Vec<PathBuf>, String> {
        let top = self.target();
        arrived(&top, Kind::Folder)?;
        let mut all = Vec::new();
        let mut left = vec![top];
        while let Some(folder) = left.pop() {
            open_up(&folder, 0o700)?;
            super::give(&folder, owner)?;
            for (name, kind) in entries(&folder)? {
                let at = folder.join(name);
                match kind {
                    Kind::Folder => left.push(at),
                    Kind::File => {
                        open_up(&at, 0o400)?;
                        super::give(&at, owner)?;
                        all.push(at);
                    }
                    Kind::Link | Kind::Other => {
                        let at = at.strip_prefix(&self.0).unwrap_or(&at);
                        return Err(format!(
                            "{at:?} on the machine is {kind}: the history takes folders and \
                             files alone, so nothing of this copy was kept"
                        ));
                    }
                }
            }
            all.push(folder);
        }
        Ok(all)
    }
}

impl Drop for Arrival {
    fn drop(&mut self) {
        // The next run clears what stays.
        let _ = clear(&self.0);
    }
}

/// The number of the file system that `at` stands on.
fn device(at: &Path) -> Result<u64, String> {
    fs::metadata(at).map(|m| m.dev()).map_err(|e| said(at, &e))
}

/// Whether `history` takes a copy, read and nothing changed: a `cycles` that
/// is there is a folder, and no link is at `cycles/cycles`, and a folder there
/// stands on the file system of `history`, as a rename needs. True when
/// `cycles/cycles` is a folder too, whose copies move up first.
pub(super) fn takes_copies(history: &Path) -> Result<bool, String> {
    takes_copies_by(history, &device)
}

/// [`takes_copies`], each file system told by `device`.
fn takes_copies_by(
    history: &Path,
    device: &impl Fn(&Path) -> Result<u64, String>,
) -> Result<bool, String> {
    let same = |at: &Path| {
        if device(at)? == device(history)? {
            return Ok(());
        }
        Err(format!(
            "{at:?} stands on another file system than {history:?}: \
             put the folder itself there, then run the copy again"
        ))
    };
    let cycles = history.join(CYCLES);
    match Kind::at(&cycles)? {
        None => return Ok(false),
        Some(Kind::Folder) => same(&cycles)?,
        Some(kind) => return Err(in_the_way(&cycles, kind, Kind::Folder)),
    }
    let deeper = cycles.join(CYCLES);
    match Kind::at(&deeper)? {
        Some(Kind::Folder) => same(&deeper).map(|()| true),
        Some(Kind::Link) => Err(in_the_way(&deeper, Kind::Link, Kind::Folder)),
        _ => Ok(false),
    }
}

/// The names of the folders in the cycles of `history`, which are in one folder
/// ([`one_layout`]).
pub(super) fn folders(history: &Path) -> Result<BTreeSet<String>, String> {
    let all = entries(&history.join(CYCLES))?.into_iter();
    let folders = all.filter(|(_, kind)| *kind == Kind::Folder);
    Ok(folders
        .filter_map(|(name, _)| name.into_string().ok())
        .collect())
}

/// The cycles of `history` in one folder. An earlier release left the first
/// copy in `cycles` and each later one in `cycles/cycles`: what stands in the
/// deeper folder moves up, a file there taking the place of the first copy's.
/// A history that does not take a copy ([`takes_copies`]) stops the run and
/// stays as it is.
pub(super) fn one_layout(history: &Path, say: &mut impl FnMut(&str)) -> Result<(), String> {
    if !takes_copies(history)? {
        return Ok(());
    }
    let cycles = history.join(CYCLES);
    let deeper = cycles.join(CYCLES);
    put(&moves(&deeper, &cycles, true)?, &mut super::sync)?;
    remove_folders(&deeper)?;
    say(&format!(
        "the later copies in {} moved up to the first in {}, and where both held a file \
         the later one stays",
        deeper.display(),
        cycles.display()
    ));
    Ok(())
}

/// The renames that bring what the folder `from` holds into the folder `to`:
/// a name that is not there yet moves whole, a folder joins the folder of its
/// name, and a file takes the place of the file of its name. Anything else
/// stops the move, and so does a name whose place is `from` itself. The error
/// names what stands at the place. With `stays`, what does not move stays in
/// `from`, and the error names that one when it is neither a folder nor a
/// file, or a folder stands at its place.
fn moves(from: &Path, to: &Path, stays: bool) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let mut all = Vec::new();
    for (name, kind) in entries(from)? {
        let (at, place) = (from.join(&name), to.join(&name));
        match (kind, Kind::at(&place)?) {
            (_, None) | (Kind::File, Some(Kind::File)) => all.push((at, place)),
            (Kind::Folder, Some(Kind::Folder)) if place != from => {
                all.extend(moves(&at, &place, stays)?);
            }
            (Kind::Link | Kind::Other, Some(stands)) | (_, Some(stands @ Kind::Folder))
                if stays =>
            {
                return Err(format!(
                    "{at:?} is {kind}, and it has no place at {place:?}, where {stands} stands: \
                     put it somewhere else, then run the copy again"
                ));
            }
            (_, Some(stands)) => return Err(in_the_way(&place, stands, kind)),
        }
    }
    Ok(all)
}

/// Why a copy stops at `place`, where `stands` is and not `belongs`.
fn in_the_way(place: &Path, stands: Kind, belongs: Kind) -> String {
    format!(
        "{place:?} is {stands}, where {belongs} of the copies belongs: \
         put it somewhere else, then run the copy again"
    )
}

/// The renames done, then each folder that took a name synced, once.
fn put(
    all: &[(PathBuf, PathBuf)],
    sync: &mut impl FnMut(&Path) -> io::Result<()>,
) -> Result<(), String> {
    let mut folders = BTreeSet::new();
    for (at, place) in all {
        fs::rename(at, place).map_err(|e| said(place, &e))?;
        folders.extend(place.parent());
    }
    folders
        .into_iter()
        .try_for_each(|at| sync(at).map_err(|e| said(at, &e)))
}

/// `at` opened to its owner by the bits `to`, whatever mode it came down with.
fn open_up(at: &Path, to: u32) -> Result<(), String> {
    fs::symlink_metadata(at)
        .and_then(|m| {
            let mode = m.permissions().mode();
            fs::set_permissions(at, Permissions::from_mode(mode | to))
        })
        .map_err(|e| said(at, &e))
}

/// `at` and the folders under it taken away. A file among them stops it and
/// stays.
fn remove_folders(at: &Path) -> Result<(), String> {
    for (name, _) in entries(at)? {
        remove_folders(&at.join(name))?;
    }
    fs::remove_dir(at).map_err(|e| said(at, &e))
}

/// Nothing at `at`: a folder goes with all it holds, and a link goes itself.
fn clear(at: &Path) -> Result<(), String> {
    let gone = match Kind::at(at)? {
        None => return Ok(()),
        Some(Kind::Folder) => {
            open_up(at, 0o700)?;
            for (name, _) in entries(at)? {
                clear(&at.join(name))?;
            }
            fs::remove_dir(at)
        }
        Some(_) => fs::remove_file(at),
    };
    gone.map_err(|e| said(at, &e))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the copies on a file system of its own is named, and no
    /// other folder is asked. `/proc` is one on every host.
    #[test]
    fn the_copies_stand_on_the_file_system_of_the_history() {
        let d = testing::TestDir::new("industry-arrival-device");
        let history = d.path();
        assert_eq!(device(history), device(&history.join(".")));
        assert_ne!(device(Path::new("/")), device(Path::new("/proc")));
        assert_eq!(takes_copies_by(history, &device), Ok(false));
        let deeper = history.join("cycles/cycles");
        fs::create_dir_all(&deeper).unwrap();
        assert_eq!(takes_copies_by(history, &device), Ok(true));
        for other in [history.join("cycles"), deeper] {
            let e = takes_copies_by(history, &|at| Ok(u64::from(at == other))).unwrap_err();
            let named = format!("{other:?} stands on another file system than {history:?}: ");
            assert!(e.starts_with(&named), "{e}");
        }
    }

    /// What arrived is synced before any of it moves, and each folder that
    /// takes a name after the moves, with nothing else of the history.
    #[test]
    fn what_a_run_brings_is_synced_and_then_the_folders_that_hold_it() {
        let d = testing::TestDir::new("industry-arrival-sync");
        let history = d.path().join("history");
        fs::create_dir_all(history.join("cycles/1-1-1")).unwrap();
        fs::create_dir(history.join("cycles/0-1-1")).unwrap();
        fs::write(history.join("cycles/1-1-1/kept"), "first").unwrap();
        let fresh = Arrival::new(&history, &mut |_: &str| {}).unwrap();
        let top = fresh.target();
        for (cycle, file) in [("1-1-1", "log"), ("2-1-1", "log")] {
            fs::create_dir_all(top.join(cycle)).unwrap();
            fs::write(top.join(cycle).join(file), "new").unwrap();
        }

        let (mut before, mut after) = (Vec::new(), Vec::new());
        let moved = [
            history.join("cycles/1-1-1/log"),
            history.join("cycles/2-1-1/log"),
        ];
        let mut sync = |at: &Path| {
            let name = |top: &Path| at.strip_prefix(top).ok().map(|p| p.display().to_string());
            match moved.iter().filter(|p| p.exists()).count() {
                0 => before.push(name(&fresh.0).expect("of what arrived")),
                2 => after.push(name(&history).expect("of the history")),
                _ => panic!("a sync between the moves: {at:?}"),
            }
            Ok(())
        };
        fresh.put_in_by(&history, &mut sync).unwrap();
        before.sort();
        assert_eq!(
            before,
            [
                "cycles",
                "cycles/1-1-1",
                "cycles/1-1-1/log",
                "cycles/2-1-1",
                "cycles/2-1-1/log"
            ]
        );
        assert_eq!(after, ["cycles", "cycles/1-1-1"]);
    }
}
