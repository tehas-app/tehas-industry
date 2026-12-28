//! The analytics copies (spec `2026-10-17-industry.md`, "The analytics copy",
//! and #58): the archive job fetches each factory's `state/analytics.db`
//! into `<archive>/analytics/copies/`. Industry sends them nowhere. A program
//! that wants the numbers reads the files there, by the layout
//! `docs/contract.md` gives, "The analytics copies": a name says the project
//! and the time, a file has its name only once it is whole, and none is
//! changed after.
//!
//! The fetch from the factory is in [`crate::archive`], beside the export it
//! follows. This module owns the layout under `analytics/`, how long a copy is
//! kept ([`past_bound`]), and what `industry status` says of them.

use std::collections::BTreeMap;
use std::fs::Permissions;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::archive;

/// The feature a factory's `tehas api --json` names when it has the command.
pub use factory_api::ANALYTICS as FEATURE;
/// What tehas 1.x says on standard error when the factory has
/// `TEHAS_ANALYTICS=off`, with exit 78 (its `tehas analytics` usage and the
/// Analytics page: it "says analytics is off and exits 78"). 78 is also
/// settings that are missing or malformed, and no `tehas api` field says
/// whether analytics is on, so only a 78 that says this is skipped. A tehas
/// that words it otherwise fails the run, which is the safe side.
pub const SAYS_OFF: &str = "analytics is off";
/// The exit tehas 1.x gives for missing or malformed settings, and for a
/// feature switched off.
pub const SETTINGS: i32 = 78;
/// A last copy older than this is shown on `industry status`.
pub const STALE_AFTER: u64 = 7 * 24 * 60 * 60;
/// Every copy this young is kept. Of the older ones the last of each month is.
pub const KEEP_ALL: u64 = 14 * 24 * 60 * 60;
/// The mode of the analytics directories, as the history's.
const DIR_MODE: u32 = 0o750;
/// The mode of a copy: its folder's group reads it, and only industry writes.
pub(crate) const COPY_MODE: u32 = 0o640;
/// Where a copy waited for its post up to 2.3.
const WAITED: &str = "pending";

/// `<archive>/analytics`, where the state files are.
pub fn analytics_dir(dir: &Path) -> PathBuf {
    dir.join("analytics")
}

/// `<archive>/analytics/copies`, where the copies are kept. Its path and the
/// names in it are public: `docs/contract.md`, "The analytics copies".
pub fn copies_dir(dir: &Path) -> PathBuf {
    analytics_dir(dir).join("copies")
}

/// A name that is not a factory's keeps the project out of the path, as
/// [`crate::archive::history_dir`] does.
fn safe(project: &str) -> &str {
    if settings::is_name(project) {
        project
    } else {
        "-"
    }
}

/// What the job keeps of `project`'s copies: `<archive>/analytics/<project>.json`.
pub fn state_path(dir: &Path, project: &str) -> PathBuf {
    analytics_dir(dir).join(state_name(project))
}

fn state_name(project: &str) -> String {
    format!("{}.json", safe(project))
}

/// The name of a copy fetched at `at`: the time is ten digits, so
/// the names sort as the times do.
pub fn copy_name(project: &str, at: u64) -> String {
    format!("{}-{at:010}.db", safe(project))
}

/// The project and the time in the name of a copy, or None for a name that
/// [`copy_name`] does not make: a partial copy, or one a person left. The time
/// is read from the end, since a project's name may hold dashes and digits.
fn copy_of(name: &str) -> Option<(&str, u64)> {
    let (project, digits) = name.strip_suffix(".db")?.rsplit_once('-')?;
    let ten = digits.len() == 10 && digits.bytes().all(|b| b.is_ascii_digit());
    (ten && settings::is_name(project)).then_some(())?;
    Some((project, digits.parse().ok()?))
}

/// The time of a copy of `project` named `name`, or None for a file that is
/// not one, another factory's among them.
pub fn copy_at(project: &str, name: &str) -> Option<u64> {
    copy_of(name)
        .filter(|(of, _)| *of == project)
        .map(|(_, at)| at)
}

/// The names in the folder `at` that a copy has, each a plain file, sorted. A
/// folder not there yet holds none.
fn names_in(at: &Path) -> Result<Vec<String>, String> {
    let entries = match std::fs::read_dir(at) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", at.display()))?;
        let plain = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", at.display()))?
            .is_file();
        if plain
            && let Ok(name) = entry.file_name().into_string()
            && copy_of(&name).is_some()
        {
            out.push(name);
        }
    }
    out.sort();
    Ok(out)
}

/// The copies of `project` in the folder `at`, oldest first.
fn copies_in(at: &Path, project: &str) -> Result<Vec<(u64, PathBuf)>, String> {
    let names = names_in(at)?;
    let of = |n: &String| copy_at(project, n).map(|t| (t, at.join(n)));
    Ok(names.iter().filter_map(of).collect())
}

/// The kept copies of `project`, oldest first.
pub fn copies(dir: &Path, project: &str) -> Result<Vec<(u64, PathBuf)>, String> {
    copies_in(&copies_dir(dir), project)
}

/// Where a copy of `project` fetched at `at` goes in the folder `kept`: the
/// name of its time, or where that one is taken the name of the next second
/// that is free, since no copy is written over.
pub(crate) fn free_place(kept: &Path, project: &str, mut at: u64) -> PathBuf {
    loop {
        let to = kept.join(copy_name(project, at));
        if std::fs::symlink_metadata(&to).is_err() {
            return to;
        }
        at += 1;
    }
}

/// Move what waited for a post in 2.3's `analytics/pending/` to the kept
/// copies, and answer how many moved. None is dropped or written over
/// ([`free_place`]); one that does not move is said, waits for the next run and
/// holds up no other. What is no copy of `project` stays. The caller holds the
/// project's archive lock.
pub fn keep_waiting(
    dir: &Path,
    project: &str,
    say: &mut impl FnMut(&str),
) -> Result<usize, String> {
    let from = analytics_dir(dir).join(WAITED);
    let waiting = copies_in(&from, project)?;
    if waiting.is_empty() {
        return Ok(0);
    }
    let kept = copies_dir(dir);
    make_dir(&kept)?;
    let mut moved = 0;
    for (at, file) in waiting {
        // A filesystem that takes no mode still keeps the copy.
        let _ = archive::set_mode(&file, COPY_MODE);
        match std::fs::rename(&file, free_place(&kept, project, at)) {
            Ok(()) => moved += 1,
            Err(e) => say(&format!(
                "analytics: an earlier copy stays where it is: {}: {e}",
                file.display()
            )),
        }
    }
    // Only an empty folder goes: another factory's copies may still wait.
    let _ = std::fs::remove_dir(&from);
    Ok(moved)
}

/// Says once, with the folder, how many copies wait in 2.3's
/// `analytics/pending/` for a project that no factory of the settings is
/// (`ours` takes those that are). No run moves them, so a person has to know.
pub(crate) fn say_left_waiting(
    dir: &Path,
    ours: impl Fn(&str) -> bool,
    say: &mut impl FnMut(&str),
) {
    let from = analytics_dir(dir).join(WAITED);
    // A folder that cannot be read is said by the move ([`keep_waiting`]).
    let names = names_in(&from).unwrap_or_default();
    let left = |name: &&String| copy_of(name).is_some_and(|(project, _)| !ours(project));
    let left = names.iter().filter(left).count();
    if left > 0 {
        say(&format!(
            "analytics: copies of projects that are no longer in the settings stay in {}: {left}",
            from.display()
        ));
    }
}

/// The names among `names` that are past the bound at `now`: a copy older than
/// [`KEEP_ALL`] that is not the last one of its month (UTC). So the newest copy
/// of each project is kept whatever its age, since it is the last of its month.
/// A time still to come, after a clock that went back, is no age. A name that no
/// copy has is never answered.
pub fn past_bound<'a>(names: &[&'a str], now: u64) -> Vec<&'a str> {
    let month = |at: u64| {
        let day = DateTime::from_timestamp(i64::try_from(at).ok()?, 0)?;
        Some((day.year(), day.month()))
    };
    let copies: Vec<(&str, &str, u64)> = names
        .iter()
        .filter_map(|name| copy_of(name).map(|(project, at)| (*name, project, at)))
        .collect();
    let mut last = BTreeMap::new();
    for (_, project, at) in &copies {
        let of = last.entry((*project, month(*at))).or_insert(*at);
        *of = (*of).max(*at);
    }
    copies
        .into_iter()
        .filter(|(_, project, at)| {
            now.saturating_sub(*at) > KEEP_ALL && last[&(*project, month(*at))] != *at
        })
        .map(|(name, ..)| name)
        .collect()
}

/// Delete the kept copies that are past the bound ([`past_bound`]), of each
/// project that `whose` takes. Never fails: what is not deleted is said, and the
/// next run tries again.
pub(crate) fn delete_past_bound(
    dir: &Path,
    now: u64,
    whose: impl Fn(&str) -> bool,
    say: &mut impl FnMut(&str),
) {
    let kept = copies_dir(dir);
    let names = match names_in(&kept) {
        Ok(names) => names,
        Err(e) => return say(&format!("analytics: no old copy is deleted: {e}")),
    };
    let ours = |name: &&str| copy_of(name).is_some_and(|(project, _)| whose(project));
    let names: Vec<&str> = names.iter().map(String::as_str).filter(ours).collect();
    for name in past_bound(&names, now) {
        match std::fs::remove_file(kept.join(name)) {
            Ok(()) => say(&format!(
                "analytics: deleted {name}: older than 14 days and not the last of its month"
            )),
            // Another factory's run deleted it: a project that is gone has none.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => say(&format!("analytics: {name} is not deleted: {e}")),
        }
    }
}

/// What the job keeps of one factory's copies and of its last good run.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// When a copy last came off the factory.
    #[serde(default)]
    pub fetched: Option<u64>,
    /// When the last run of the archive that did not fail began, None when an
    /// earlier release's was the last. `industry doctor` says it.
    #[serde(default)]
    pub archived: Option<u64>,
    /// When a release that keeps `archived` first began a run for this factory
    /// ([`first_try`]), so that one that was never good has a time to count from.
    #[serde(default)]
    pub tried: Option<u64>,
    /// What that run said a person is to know though it did not fail, such as
    /// a first cycle it could not bring.
    #[serde(default)]
    pub left: Vec<String>,
}

/// The JSON in `path`, or None when the file is not there. The one way a
/// state file is read: absent means none, and a file that does not parse,
/// or cannot be read at all, names its path.
pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// `project`'s state, or the empty one when the job never kept any.
pub fn read_state(dir: &Path, project: &str) -> Result<State, String> {
    Ok(read_json(&state_path(dir, project))?.unwrap_or_default())
}

/// Write `project`'s state: staged at mode 600 under a name of this process,
/// then renamed, so a reader sees the old state or the new one.
pub fn write_state(dir: &Path, project: &str, state: &State) -> Result<(), String> {
    let at = analytics_dir(dir);
    make_dir(&at)?;
    let text = serde_json::to_vec(state).map_err(|e| e.to_string())?;
    archive::write_in(&at, &state_name(project), &text)
}

/// Keep that a run of `project`'s archive begins at `now`, where no earlier one
/// is on record. No update, no failure and no new store of the factory moves that
/// time; one that is still to come cannot be true and is written anew. The caller
/// holds the archive's lock.
pub fn first_try(dir: &Path, project: &str, now: u64) -> Result<(), String> {
    let state = read_state(dir, project)?;
    if state.tried.is_some_and(|at| at <= now) {
        return Ok(());
    }
    let tried = Some(now);
    write_state(dir, project, &State { tried, ..state })
}

/// Make `path` and put it at the analytics directories' mode.
pub fn make_dir(path: &Path) -> Result<(), String> {
    archive::make_folder(path)?;
    std::fs::set_permissions(path, Permissions::from_mode(DIR_MODE))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// What `industry status` says of a factory's copies, or None when there is
/// nothing to say. A factory never copied says nothing: the job has not been
/// run for it, or its tehas has no analytics.
pub fn note(fetched: Option<u64>, now: u64) -> Option<String> {
    let age = now.saturating_sub(fetched?);
    (age > STALE_AFTER).then(|| format!("analytics: last copied {} days ago", age / (24 * 60 * 60)))
}

/// [`note`] for `project`, read from the archive `dir`. A state that cannot
/// be read is said, not hidden.
pub fn read_note(dir: &Path, project: &str, now: u64) -> Option<String> {
    match read_state(dir, project) {
        Ok(state) => note(state.fetched, now),
        Err(e) => Some(format!("analytics: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy that cannot be deleted is said and stays, and a folder that cannot
    /// be read loses none. Root may do both, so there is nothing to show as root.
    #[test]
    fn a_deletion_that_fails_is_said() {
        let d = testing::TestDir::new("industry-copies");
        let kept = copies_dir(d.path());
        make_dir(&kept).unwrap();
        let old = [1_788_220_800, 1_788_220_801].map(|at| copy_name("acme", at));
        for name in &old {
            std::fs::write(kept.join(name), "x").unwrap();
        }
        let run = |mode| {
            std::fs::set_permissions(&kept, Permissions::from_mode(mode)).unwrap();
            let root = std::fs::write(kept.join("probe"), "x").is_ok() && mode == 0o500;
            let mut said = Vec::new();
            if !root {
                delete_past_bound(d.path(), 1_792_800_000, |_| true, &mut |l: &str| {
                    said.push(l.to_owned());
                });
            }
            std::fs::set_permissions(&kept, Permissions::from_mode(DIR_MODE)).unwrap();
            (!root).then_some(said)
        };
        let Some(closed) = run(0o500) else {
            return eprintln!("run as root: nothing to show");
        };
        let blind = run(0o300).unwrap();
        let first = format!("analytics: {} is not deleted: ", old[0]);
        assert!(
            closed.len() == 1 && closed[0].starts_with(&first),
            "{closed:?}"
        );
        assert!(
            blind.len() == 1 && blind[0].starts_with("analytics: no old copy is deleted: "),
            "{blind:?}"
        );
        assert!(old.iter().all(|name| kept.join(name).exists()));
        assert_eq!(run(DIR_MODE).unwrap().len(), 1);
        assert!(!kept.join(&old[0]).exists() && kept.join(&old[1]).exists());
    }
}
