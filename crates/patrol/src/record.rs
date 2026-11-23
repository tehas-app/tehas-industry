//! The record a patrol keeps (spec, "The record a patrol keeps"):
//! `record.db` in the patrol's folder, beside the copy. It is the
//! industry's own, not `mw-mem`'s.
//!
//! Two tables, one row per target in each. `scans` holds what the last
//! `industry-patrol scan` of a target read: the reference, the copy, a
//! sha256 per lockfile and every package. `patrols` holds what the last
//! finished patrol was against, which `industry-patrol done` writes from
//! that scan. `done` refuses lockfiles or a copy other than the scan's, so
//! the packages recorded are the ones those lockfiles hold.
//!
//! The lockfiles the scan found and the scanner does not read are kept too,
//! each with its sha256, so `next` can tell when one changes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

// Which target is due is read from the records (next.rs).
pub use crate::next::{Due, Lockfiles, Target, check, due, new_advisories};

/// The record's file in the patrol's folder.
pub const FILE: &str = "record.db";

/// What one scan of a target read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub target: String,
    /// The release tag read, or the default branch when it has none.
    pub tag: String,
    pub commit: String,
    /// When the copy the scan read was synced, in seconds since the epoch.
    pub copy_synced_at: i64,
    /// A sha256 per lockfile the scanner read, by path in the target.
    pub lockfiles: BTreeMap<String, String>,
    /// Every package those lockfiles name, each `<ecosystem>/<name>`.
    pub packages: BTreeSet<String>,
    /// A sha256 per lockfile found that the scanner does not read, by
    /// path. [`UNKNOWN`] in a row written before the hashes were kept.
    pub not_covered: BTreeMap<String, String>,
}

/// A target's last finished patrol.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub target: String,
    pub tag: String,
    pub commit: String,
    pub copy_synced_at: i64,
    pub lockfiles: BTreeMap<String, String>,
    pub packages: BTreeSet<String>,
    pub not_covered: BTreeMap<String, String>,
    /// The backlog items it filed, as given (`backlog#12`).
    pub filed: Vec<String>,
    /// When it was recorded, in seconds since the epoch.
    pub done_at: i64,
}

/// The hash of a not-covered lockfile in a row written before the hashes
/// were kept. It matches no sha256, so that lockfile counts as changed once.
pub const UNKNOWN: &str = "";

/// `record.db`, open.
pub struct Store {
    db: Connection,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS scans (
    target TEXT PRIMARY KEY,
    tag TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    copy_synced_at INTEGER NOT NULL,
    lockfiles TEXT NOT NULL,
    packages TEXT NOT NULL,
    not_covered TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS patrols (
    target TEXT PRIMARY KEY,
    tag TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    copy_synced_at INTEGER NOT NULL,
    lockfiles TEXT NOT NULL,
    packages TEXT NOT NULL,
    not_covered TEXT NOT NULL,
    filed TEXT NOT NULL,
    done_at INTEGER NOT NULL
);
";

fn sqlerr(e: rusqlite::Error) -> String {
    format!("{FILE}: {e}")
}

fn json<T: serde::Serialize>(v: &T) -> String {
    // Maps and lists of strings always serialize.
    serde_json::to_string(v).unwrap_or_default()
}

/// `not_covered` as a map of path to sha256, or as the list of paths that
/// older rows hold.
fn hashes_or_paths(text: &str, what: &str) -> Result<BTreeMap<String, String>, String> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Stored {
        Hashes(BTreeMap<String, String>),
        Paths(BTreeSet<String>),
    }
    Ok(match from_json(text, what)? {
        Stored::Hashes(m) => m,
        Stored::Paths(p) => p.into_iter().map(|p| (p, UNKNOWN.to_owned())).collect(),
    })
}

fn from_json<T: serde::de::DeserializeOwned>(text: &str, what: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("{FILE}: {what} does not read: {e}"))
}

impl Store {
    /// The record in the patrol's folder `dir`, made when missing.
    pub fn open(dir: &Path) -> Result<Store, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let at = dir.join(FILE);
        let db = Connection::open(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        db.busy_timeout(Duration::from_secs(5)).map_err(sqlerr)?;
        db.execute_batch(SCHEMA).map_err(sqlerr)?;
        Ok(Store { db })
    }

    /// Keep what a scan read, in place of the target's last one.
    pub fn save_scan(&self, s: &Scan) -> Result<(), String> {
        self.db
            .execute(
                "INSERT OR REPLACE INTO scans
                 (target, tag, commit_id, copy_synced_at, lockfiles, packages, not_covered)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    s.target,
                    s.tag,
                    s.commit,
                    s.copy_synced_at,
                    json(&s.lockfiles),
                    json(&s.packages),
                    json(&s.not_covered)
                ],
            )
            .map_err(sqlerr)?;
        Ok(())
    }

    /// The target's last scan, if any.
    pub fn scan(&self, target: &str) -> Result<Option<Scan>, String> {
        let row = self
            .db
            .query_row(
                "SELECT tag, commit_id, copy_synced_at, lockfiles, packages, not_covered
                 FROM scans WHERE target = ?1",
                params![target],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(sqlerr)?;
        let Some((tag, commit, copy_synced_at, lockfiles, packages, not_covered)) = row else {
            return Ok(None);
        };
        Ok(Some(Scan {
            target: target.to_owned(),
            tag,
            commit,
            copy_synced_at,
            lockfiles: from_json(&lockfiles, "a scan's lockfiles")?,
            packages: from_json(&packages, "a scan's packages")?,
            not_covered: hashes_or_paths(&not_covered, "a scan's lockfiles not covered")?,
        }))
    }

    /// Record a finished patrol of `target` from its last scan. The copy
    /// and the lockfiles given must be the ones that scan saw: every
    /// lockfile it read, and any it found and did not read, each with the
    /// sha256 the scan gave. Anything else is refused: otherwise the record
    /// would say it looked at something it did not.
    pub fn done(
        &self,
        target: &str,
        copy_synced_at: i64,
        lockfiles: &BTreeMap<String, String>,
        filed: &[String],
        at: i64,
    ) -> Result<Record, String> {
        let scan = self.scan(target)?.ok_or_else(|| {
            format!("no scan of {target} is recorded; run industry-patrol scan first")
        })?;
        if scan.copy_synced_at != copy_synced_at {
            return Err(format!(
                "the last scan of {target} read the copy synced at {}, not {copy_synced_at}",
                scan.copy_synced_at
            ));
        }
        let seen = |(p, h): (&String, &String)| {
            scan.lockfiles.get(p).or_else(|| scan.not_covered.get(p)) == Some(h)
        };
        let all_read = scan.lockfiles.keys().all(|p| lockfiles.contains_key(p));
        if !all_read || !lockfiles.iter().all(seen) {
            let list = |m: &BTreeMap<String, String>| {
                m.iter()
                    .map(|(p, h)| format!("{p}={h}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let mut why = format!(
                "the last scan of {target} read other lockfiles: {}",
                list(&scan.lockfiles)
            );
            if !scan.not_covered.is_empty() {
                why.push_str(&format!(
                    "; it found and did not read: {}",
                    list(&scan.not_covered)
                ));
            }
            return Err(why);
        }
        let r = Record {
            target: target.to_owned(),
            tag: scan.tag,
            commit: scan.commit,
            copy_synced_at,
            lockfiles: scan.lockfiles,
            packages: scan.packages,
            not_covered: scan.not_covered,
            filed: filed.to_vec(),
            done_at: at,
        };
        self.db
            .execute(
                "INSERT OR REPLACE INTO patrols
                 (target, tag, commit_id, copy_synced_at, lockfiles, packages, not_covered,
                  filed, done_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    r.target,
                    r.tag,
                    r.commit,
                    r.copy_synced_at,
                    json(&r.lockfiles),
                    json(&r.packages),
                    json(&r.not_covered),
                    json(&r.filed),
                    r.done_at
                ],
            )
            .map_err(sqlerr)?;
        Ok(r)
    }

    /// Every target's last finished patrol, by target.
    pub fn records(&self) -> Result<BTreeMap<String, Record>, String> {
        let mut q = self
            .db
            .prepare(
                "SELECT target, tag, commit_id, copy_synced_at, lockfiles, packages, not_covered,
                        filed, done_at
                 FROM patrols",
            )
            .map_err(sqlerr)?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                ))
            })
            .map_err(sqlerr)?;
        let mut out = BTreeMap::new();
        for row in rows {
            let (
                target,
                tag,
                commit,
                copy_synced_at,
                lockfiles,
                packages,
                not_covered,
                filed,
                done_at,
            ) = row.map_err(sqlerr)?;
            out.insert(
                target.clone(),
                Record {
                    target,
                    tag,
                    commit,
                    copy_synced_at,
                    lockfiles: from_json(&lockfiles, "a record's lockfiles")?,
                    packages: from_json(&packages, "a record's packages")?,
                    not_covered: hashes_or_paths(&not_covered, "a record's lockfiles not covered")?,
                    filed: from_json(&filed, "a record's filed items")?,
                    done_at,
                },
            );
        }
        Ok(out)
    }
}

/// A `<lockfile>=<sha256>` argument: a plain relative path, and 64
/// lowercase hex digits.
pub fn lockfile_arg(arg: &str) -> Result<(String, String), String> {
    let bad = || format!("{arg:?} is not LOCKFILE=SHA256 (64 lowercase hex digits)");
    let (path, sha) = arg.rsplit_once('=').ok_or_else(bad)?;
    if sha.len() != 64 || !sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(bad());
    }
    let plain = !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !plain {
        return Err(format!("{arg:?}: {path:?} is not a path in the target"));
    }
    Ok((path.to_owned(), sha.to_owned()))
}

/// A backlog item a patrol filed, such as `backlog#12`: a name, `#` and a
/// number. None when `arg` is not one.
pub fn filed_arg(arg: &str) -> Option<String> {
    let (name, n) = arg.split_once('#')?;
    let name_ok = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'));
    let n_ok = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    (name_ok && n_ok).then(|| arg.to_owned())
}

/// The copy's sync time as `scan` prints it (`2026-11-08T12:00:00Z`, any
/// RFC 3339 time) or as `scan --json` gives it (seconds since the epoch).
pub fn copy_date(arg: &str) -> Result<i64, String> {
    if !arg.is_empty() && arg.bytes().all(|b| b.is_ascii_digit()) {
        return arg
            .parse()
            .map_err(|_| format!("{arg:?} is not a copy date"));
    }
    chrono::DateTime::parse_from_rfc3339(arg)
        .map(|d| d.timestamp())
        .map_err(|_| {
            format!("{arg:?} is not a copy date: give it as scan printed it, 2026-11-08T12:00:00Z")
        })
}
