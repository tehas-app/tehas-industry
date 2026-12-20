//! The folder one run's copy of the cycles arrives in, and its move into the
//! history.
//!
//! The folder is the run's own, beside `cycles`, and the name the copy goes
//! to inside it is not there yet, so what the machine holds under `cycles`
//! lands right there and never one folder deeper. What arrived is looked at
//! whole before any of it moves, and then moves by renames.
//!
//! Each step here asks the kind of the name itself. The run holds the
//! project's lock, so no other run works in the history meanwhile. A path in
//! an error is quoted as Rust quotes it.

use std::ffi::OsString;
use std::fs::{self, DirBuilder, FileType, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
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
    fn at(path: &Path) -> Result<Option<Kind>, String> {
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
fn entries(at: &Path) -> Result<Vec<(OsString, Kind)>, String> {
    fs::read_dir(at)
        .and_then(|all| {
            all.map(|e| e.and_then(|e| Ok((e.file_name(), Kind::of(e.file_type()?)))))
                .collect()
        })
        .map_err(|e| said(at, &e))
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
        for (name, _) in entries(history)? {
            if name.as_encoded_bytes().starts_with(FRESH.as_bytes())
                && let Err(e) = clear(&history.join(name))
            {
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

    /// Move what arrived into `history`. Nothing moves unless all of it is
    /// folders and files and each has its place there.
    pub(super) fn put_in(&self, history: &Path) -> Result<(), String> {
        self.look()?;
        put(&moves(&self.0, history, false)?)
    }

    /// What arrived is a folder, and it holds folders and files alone.
    fn look(&self) -> Result<(), String> {
        let top = self.target();
        arrived(&top, Kind::Folder)?;
        let mut left = vec![top];
        while let Some(folder) = left.pop() {
            open_up(&folder)?;
            for (name, kind) in entries(&folder)? {
                let at = folder.join(name);
                match kind {
                    Kind::Folder => left.push(at),
                    Kind::File => {}
                    Kind::Link | Kind::Other => {
                        let at = at.strip_prefix(&self.0).unwrap_or(&at);
                        return Err(format!(
                            "{at:?} on the machine is {kind}: the history takes folders and \
                             files alone, so nothing of this copy was kept"
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

impl Drop for Arrival {
    fn drop(&mut self) {
        // The next run clears what stays.
        let _ = clear(&self.0);
    }
}

/// The cycles of `history` in one folder. An earlier release left the first
/// copy in `cycles` and each later one in `cycles/cycles`: what stands in the
/// deeper folder moves up, a file there taking the place of the first copy's.
/// A `cycles` that is there and is no folder, or a link at `cycles/cycles`,
/// stops the run and stays as it is.
pub(super) fn one_layout(history: &Path, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let cycles = history.join(CYCLES);
    match Kind::at(&cycles)? {
        None => return Ok(()),
        Some(Kind::Folder) => {}
        Some(kind) => return Err(in_the_way(&cycles, kind, Kind::Folder)),
    }
    let deeper = cycles.join(CYCLES);
    match Kind::at(&deeper)? {
        Some(Kind::Folder) => {}
        Some(Kind::Link) => return Err(in_the_way(&deeper, Kind::Link, Kind::Folder)),
        _ => return Ok(()),
    }
    put(&moves(&deeper, &cycles, true)?)?;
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

fn put(all: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    all.iter()
        .try_for_each(|(at, place)| fs::rename(at, place).map_err(|e| said(place, &e)))
}

/// The folder `at` opened to its owner, whatever mode it came down with.
fn open_up(at: &Path) -> Result<(), String> {
    fs::symlink_metadata(at)
        .and_then(|m| {
            let mode = m.permissions().mode();
            fs::set_permissions(at, Permissions::from_mode(mode | 0o700))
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
            open_up(at)?;
            for (name, _) in entries(at)? {
                clear(&at.join(name))?;
            }
            fs::remove_dir(at)
        }
        Some(_) => fs::remove_file(at),
    };
    gone.map_err(|e| said(at, &e))
}
