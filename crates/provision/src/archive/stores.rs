//! Whether the factory still has the store its history was archived from.
//!
//! A factory made again under the same name has a new store, whose places
//! begin at 1 again, so the archive's cursor says nothing of it. Two things
//! tell the stores apart. tehas gives each store an id of its own
//! (`tehas api --json`), which the archive keeps in [`STORE`]. And a line of
//! the history never changes its cursor, so a place held under two cursors is
//! of two stores: that finds an archive made before the ids were kept, and a
//! store brought back from an older copy, which keeps its id and gives its
//! places out again.
//!
//! The history of another store is moved aside ([`set_aside`]), never deleted,
//! with what its cut runs left, and the archive begins at the start. The lock stays where it is, so what
//! moves is what the folder holds and not the folder.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fs, io};

use factory_api::{cursor_seq, store_id};

use super::arrival::{self, Kind};
use super::{CURSOR, CYCLES, HISTORY_DIR_MODE, make_folder, set_mode, sync, write_in};

/// The id of the store the history is of, one line, beside the cursor.
pub(super) const STORE: &str = "store";
/// Where a history is being moved to, one line, there only while it moves.
const MOVING: &str = "moving";
/// What of a history moves aside.
const MOVES: [&str; 3] = [CYCLES, CURSOR, STORE];

/// What the archive's cursors and the factory's say of the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Same,
    /// The same store, whose history ends before the archive's: it was
    /// brought back from an older copy.
    Shorter,
    Another,
}

/// Whether the lines a factory `held` are of the store that `archived` came
/// from, both told by their cursors. With `same_id`, tehas gives the store the
/// id that the archive keeps; else one of the two ids is not known.
pub(super) fn judge(same_id: bool, archived: &BTreeSet<String>, held: &[String]) -> Verdict {
    let mut places: BTreeMap<u64, bool> = BTreeMap::new();
    for cursor in archived {
        if let Some(place) = cursor_seq(cursor) {
            places.insert(place, false);
        }
    }
    let mut last = 0;
    for cursor in held {
        let Some(place) = cursor_seq(cursor) else {
            continue;
        };
        last = last.max(place);
        if let Some(common) = places.get_mut(&place) {
            if !archived.contains(cursor) {
                return Verdict::Another;
            }
            *common = true;
        }
    }
    let ends_before = places.keys().next_back().is_some_and(|top| last < *top);
    match (
        ends_before,
        same_id || places.values().any(|common| *common),
    ) {
        (false, _) => Verdict::Same,
        (true, true) => Verdict::Shorter,
        (true, false) => Verdict::Another,
    }
}

/// The cursors of the cycles `history` holds, by the names of their folders.
/// An earlier release kept some one folder deeper ([`arrival::one_layout`]).
pub(super) fn archived(history: &Path) -> Result<BTreeSet<String>, String> {
    let cycles = history.join(CYCLES);
    let mut all = BTreeSet::new();
    for at in [cycles.clone(), cycles.join(CYCLES)] {
        // What is no folder here is said where the copy is to go in.
        if Kind::at(&at)? != Some(Kind::Folder) {
            break;
        }
        let names = arrival::entries(&at)?.into_iter();
        all.extend(names.filter_map(|(name, _)| name.into_string().ok()));
    }
    all.retain(|name| cursor_seq(name).is_some());
    Ok(all)
}

/// The one line of the file `name` in `history`, None when there is none.
fn line_of(history: &Path, name: &str) -> Result<Option<String>, String> {
    let at = history.join(name);
    match fs::read_to_string(&at) {
        Ok(text) => Ok(Some(text.trim().to_owned())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", at.display())),
    }
}

/// The id kept in `history`, None when there is none. One that is no id is as
/// good as none: the lines are then compared.
pub(super) fn kept_id(history: &Path) -> Result<Option<String>, String> {
    let line = line_of(history, STORE)?;
    Ok(line.as_deref().and_then(store_id).map(str::to_owned))
}

pub(super) fn keep_id(history: &Path, id: &str) -> Result<(), String> {
    write_in(history, STORE, format!("{id}\n").as_bytes())
}

/// Move what `history` holds of another store aside, into a folder beside it
/// named for the place where it ends, and say where. The name is written down
/// before anything moves, so [`finish`] ends a move that was cut.
pub(super) fn set_aside(history: &Path, ends: &str) -> Result<PathBuf, String> {
    let project = history.file_name().unwrap_or_default().to_string_lossy();
    let mut name = format!("{project}.until-{ends}");
    let mut n = 1;
    while Kind::at(&history.with_file_name(&name))?.is_some() {
        n += 1;
        name = format!("{project}.until-{ends}.{n}");
    }
    write_in(history, MOVING, format!("{name}\n").as_bytes())?;
    finish(history)?.ok_or_else(|| format!("{}: nothing moved", history.display()))
}

/// End a move aside that began, and say where to; None when none did. Nothing
/// new is copied into a history before this, so all it holds is the old one.
/// That the marker stands until all has moved and is synced, only a crash
/// between two steps would show, and no test makes one.
pub(super) fn finish(history: &Path) -> Result<Option<PathBuf>, String> {
    let Some(name) = line_of(history, MOVING)? else {
        return Ok(None);
    };
    let project = history.file_name().unwrap_or_default().to_string_lossy();
    let marker = history.join(MOVING);
    // The name has a dot, as no project's has, and leads nowhere else.
    if !name.starts_with(&format!("{project}.until-")) || name.contains('/') {
        return Err(format!(
            "{}: names no folder of an old history",
            marker.display()
        ));
    }
    let aside = history.with_file_name(name);
    make_folder(&aside)?;
    set_mode(&aside, HISTORY_DIR_MODE)?;
    let cut = arrival::left(history)?;
    for item in MOVES.map(OsString::from).into_iter().chain(cut) {
        let (from, to) = (history.join(&item), aside.join(&item));
        if Kind::at(&from)?.is_none() {
            continue;
        }
        if Kind::at(&to)?.is_some() {
            return Err(format!("{} is there already", to.display()));
        }
        fs::rename(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    let synced = |at: &Path| sync(at).map_err(|e| format!("{}: {e}", at.display()));
    synced(&aside)?;
    if let Some(up) = history.parent() {
        synced(up)?;
    }
    fs::remove_file(&marker).map_err(|e| format!("{}: {e}", marker.display()))?;
    synced(history)?;
    Ok(Some(aside))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn set(all: &[&str]) -> BTreeSet<String> {
        all.iter().map(|c| (*c).to_owned()).collect()
    }

    fn says(same_id: bool, archived: &[&str], held: &[&str]) -> Verdict {
        let held: Vec<String> = held.iter().map(|c| (*c).to_owned()).collect();
        judge(same_id, &set(archived), &held)
    }

    /// The table of tehas-app/tehas-industry#3413, each case with the ids the
    /// same and with one not known.
    #[test]
    fn the_places_tell_two_stores_apart() {
        use Verdict::{Another, Same, Shorter};
        // Its name, the two histories, and what is said with and without ids.
        type Case<'a> = (&'a str, &'a [&'a str], &'a [&'a str], Verdict, Verdict);
        let old = ["10-1-1", "20-2-2", "30-3-3"];
        let table: [Case<'_>; 9] = [
            ("empty", &old, &[], Shorter, Another),
            (
                "as long",
                &old,
                &["90-1-1", "91-2-2", "92-3-3"],
                Another,
                Another,
            ),
            (
                "longer",
                &old,
                &["90-1-1", "91-2-2", "92-3-3", "93-3-4"],
                Another,
                Another,
            ),
            (
                "only its last place is new",
                &old,
                &["10-1-1", "20-2-2", "92-3-3"],
                Another,
                Another,
            ),
            // The cursor's own line is the new store's, the others are not.
            (
                "mixed already",
                &["10-1-1", "20-2-2", "30-3-3", "93-3-4"],
                &["90-1-1", "91-2-2", "92-3-3", "93-3-4"],
                Another,
                Another,
            ),
            ("the old lines cleaned", &old, &["40-4-4"], Same, Same),
            ("some cleaned", &old, &["30-3-3", "40-4-4"], Same, Same),
            (
                "from an older copy",
                &old,
                &["10-1-1", "20-2-2"],
                Shorter,
                Shorter,
            ),
            ("nothing archived", &[], &["90-1-1"], Same, Same),
        ];
        for (case, archived, held, same_id, no_id) in table {
            assert_eq!(says(true, archived, held), same_id, "{case}, the same id");
            assert_eq!(says(false, archived, held), no_id, "{case}, no id");
        }
    }

    /// Every pair of short histories: a store goes on as itself however many
    /// of its lines were cleaned, and one that shares a place under another
    /// cursor never does.
    #[test]
    fn no_place_is_ever_taken_for_another_store_s() {
        let of = |store: u64, mask: u32| -> Vec<String> {
            (1..=4)
                .filter(|p| mask & (1 << (p - 1)) != 0)
                .map(|p| format!("{store}{p}-7-{p}"))
                .collect()
        };
        for a in 0..16 {
            for h in 0..16 {
                for same_id in [true, false] {
                    let archived: BTreeSet<String> = of(1, a).into_iter().collect();
                    let own = judge(same_id, &archived, &of(1, h));
                    let common = a & h != 0;
                    if same_id || common || h >= a {
                        assert_ne!(own, Verdict::Another, "{a:04b} {h:04b}");
                    }
                    let other = judge(same_id, &archived, &of(2, h));
                    assert!(!common || other == Verdict::Another, "{a:04b} {h:04b}");
                }
            }
        }
    }

    fn laid(d: &Path) -> PathBuf {
        let history = d.join("history/acme-web");
        fs::create_dir_all(history.join("cycles/1-1-1")).unwrap();
        fs::write(history.join("cursor"), "1-1-1\n").unwrap();
        fs::write(history.join("store"), "ab\n").unwrap();
        fs::write(history.join("archive.lock"), "").unwrap();
        history
    }

    fn names(at: &Path) -> Vec<String> {
        let mut all: Vec<_> = arrival::entries(at)
            .unwrap()
            .into_iter()
            .map(|(name, _)| name.into_string().unwrap())
            .collect();
        all.sort();
        all
    }

    /// A move that is cut after any of its steps is ended by the next run, and
    /// the lock never moves.
    #[test]
    fn a_move_that_was_cut_is_ended() {
        for done in 0..=MOVES.len() {
            let d = testing::TestDir::new("industry-stores-cut");
            let history = laid(d.path());
            let aside = d.path().join("history/acme-web.until-1-1-1");
            fs::write(history.join(MOVING), "acme-web.until-1-1-1\n").unwrap();
            if done > 0 {
                fs::create_dir(&aside).unwrap();
            }
            for item in &MOVES[..done] {
                fs::rename(history.join(item), aside.join(item)).unwrap();
            }
            assert_eq!(finish(&history), Ok(Some(aside.clone())), "{done}");
            assert_eq!(names(&aside), ["cursor", "cycles", "store"], "{done}");
            assert_eq!(names(&history), ["archive.lock"], "{done}");
            assert_eq!(finish(&history), Ok(None));
        }
    }

    #[test]
    fn a_name_that_is_taken_is_left_as_it_is() {
        let d = testing::TestDir::new("industry-stores-taken");
        let history = laid(d.path());
        let taken = d.path().join("history/acme-web.until-1-1-1");
        fs::create_dir(&taken).unwrap();
        let aside = set_aside(&history, "1-1-1").unwrap();
        assert_eq!(aside, d.path().join("history/acme-web.until-1-1-1.2"));
        assert!(names(&taken).is_empty());
        let mode = fs::metadata(&aside).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode, HISTORY_DIR_MODE, "{mode:o}");
        assert_eq!(names(&aside), ["cursor", "cycles", "store"]);
    }

    /// A move writes over nothing that stands in the folder it goes to.
    #[test]
    fn a_move_writes_over_nothing() {
        for item in MOVES {
            let d = testing::TestDir::new("industry-stores-over");
            let history = laid(d.path());
            fs::write(history.join(MOVING), "acme-web.until-1-1-1\n").unwrap();
            let stands = d.path().join("history/acme-web.until-1-1-1").join(item);
            fs::create_dir_all(stands.parent().unwrap()).unwrap();
            fs::write(&stands, "older").unwrap();
            let e = finish(&history).unwrap_err();
            assert!(e.contains("is there already"), "{e}");
            assert_eq!(fs::read_to_string(&stands).unwrap(), "older");
            assert!(history.join(item).exists() && history.join(MOVING).exists());
        }
    }

    /// What an earlier release kept one folder deeper is of the archive too.
    #[test]
    fn the_deeper_cycles_of_an_earlier_release_count() {
        let d = testing::TestDir::new("industry-stores-deeper");
        let history = laid(d.path());
        fs::create_dir_all(history.join("cycles/cycles/2-1-2")).unwrap();
        assert_eq!(archived(&history), Ok(set(&["1-1-1", "2-1-2"])));
    }

    /// The marker is a file an operator can edit: a name that leads elsewhere
    /// moves nothing.
    #[test]
    fn a_marker_that_leads_elsewhere_moves_nothing() {
        for bad in [
            "",
            "acme-api",
            "acme-web.until-/../../x",
            "../acme-web.until-1",
        ] {
            let d = testing::TestDir::new("industry-stores-marker");
            let history = laid(d.path());
            fs::write(history.join(MOVING), bad).unwrap();
            assert!(finish(&history).is_err(), "{bad}");
            assert_eq!(names(&history).len(), 5, "{bad}");
        }
    }
}
