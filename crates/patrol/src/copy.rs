//! The local copy of the advisory data (spec, "The advisory data"), in the
//! patrol's folder:
//!
//! ```text
//! copy/                         the copy a scan reads
//!   osv/osv-scalibr/<ecosystem>/all.zip   OSV's file, the allowed ids only
//!   kev.json                    CISA KEV, as downloaded
//!   NOTICE                      the notice of the data under Apache 2.0
//!   copy.json                   when it was synced, each source's tag, and
//!                               per advisory its modified time and packages
//! copy.new/                     a sync under way
//! sync.lock                     held while a sync runs
//! ```
//!
//! The sync writes the new copy beside the old one and then moves it into
//! place, so a scan never reads half a copy. Anything that fails leaves the
//! old copy as it was.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

// What a sync brings beside the copy: the downloads (fetch.rs) and the
// scanner, taken only when its provenance verifies (provenance.rs).
pub use crate::fetch::{Fetch, Got, Https};
pub use crate::provenance::{Outcome, Tool, Tools, sync_scanner};
use crate::{ECOSYSTEMS, allowed};

/// Where OSV publishes each ecosystem's `all.zip`.
pub const OSV_BASE: &str = "https://osv-vulnerabilities.storage.googleapis.com";
/// CISA's Known Exploited Vulnerabilities, as JSON.
pub const KEV_URL: &str =
    "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json";

/// The largest single record read from OSV's file.
const RECORD_MAX: u64 = 16 << 20;

/// `copy.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    /// When the sync that made this copy ended, in seconds since the epoch.
    pub synced_at: i64,
    /// Each source by name (an ecosystem, or `kev`): where it came from and
    /// the server's tag for what was downloaded.
    pub sources: BTreeMap<String, SourceMeta>,
    /// Per ecosystem, each advisory kept, by id.
    pub advisories: BTreeMap<String, BTreeMap<String, Advisory>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceMeta {
    pub url: String,
    pub etag: Option<String>,
}

/// What the index keeps of an advisory: enough to tell which targets a new
/// or changed one concerns.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advisory {
    /// Its `modified` time, as OSV writes it.
    pub modified: String,
    /// The packages it names, each `<ecosystem>/<name>`.
    pub packages: Vec<String>,
}

/// A copy a scan may read.
#[derive(Debug)]
pub struct Copy {
    dir: PathBuf,
    meta: Meta,
}

impl Copy {
    /// The current copy in the patrol's folder `dir`.
    pub fn open(dir: &Path) -> Result<Copy, String> {
        let at = dir.join("copy");
        let text = match std::fs::read_to_string(at.join("copy.json")) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(format!(
                    "no advisory copy in {}: run industry-patrol sync",
                    dir.display()
                ));
            }
            Err(e) => return Err(format!("{}/copy.json: {e}", at.display())),
        };
        let meta: Meta =
            serde_json::from_str(&text).map_err(|e| format!("{}/copy.json: {e}", at.display()))?;
        for eco in ECOSYSTEMS {
            let zip = at.join(format!("osv/osv-scalibr/{eco}/all.zip"));
            if !zip.is_file() {
                return Err(format!("{}: missing", zip.display()));
            }
        }
        Ok(Copy { dir: at, meta })
    }

    /// Seconds since the copy was synced.
    pub fn age(&self, now: i64) -> i64 {
        now - self.meta.synced_at
    }

    pub fn synced_at(&self) -> i64 {
        self.meta.synced_at
    }

    pub fn meta(&self) -> &Meta {
        &self.meta
    }

    /// Every advisory kept, by id, with the packages it names in every
    /// ecosystem.
    pub fn index(&self) -> BTreeMap<String, Advisory> {
        let mut out: BTreeMap<String, Advisory> = BTreeMap::new();
        for list in self.meta.advisories.values() {
            for (id, a) in list {
                let e = out.entry(id.clone()).or_default();
                if a.modified > e.modified {
                    e.modified = a.modified.clone();
                }
                for p in &a.packages {
                    if !e.packages.contains(p) {
                        e.packages.push(p.clone());
                    }
                }
            }
        }
        out
    }

    /// The directory the scanner's `OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY`
    /// names: it reads `osv-scalibr/<ecosystem>/all.zip` under it.
    pub fn db(&self) -> PathBuf {
        self.dir.join("osv")
    }

    /// The CVE ids in KEV.
    pub fn kev(&self) -> Result<BTreeSet<String>, String> {
        let at = self.dir.join("kev.json");
        let text = std::fs::read(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        kev_ids(&text).map_err(|e| format!("{}: {e}", at.display()))
    }
}

/// The CVE ids of a KEV file. One that does not read, or lists none, is an
/// error: an empty list would hide every known exploited advisory.
pub fn kev_ids(json: &[u8]) -> Result<BTreeSet<String>, String> {
    let v: Value = serde_json::from_slice(json).map_err(|e| format!("not JSON: {e}"))?;
    let ids: BTreeSet<String> = v["vulnerabilities"]
        .as_array()
        .ok_or("no vulnerabilities list")?
        .iter()
        .filter_map(|e| e["cveID"].as_str())
        .map(str::to_owned)
        .collect();
    if ids.is_empty() {
        return Err("lists no CVE".to_owned());
    }
    Ok(ids)
}

/// Bring the copy in `dir` up to date: download what changed since the last
/// sync, keep only the allowed ids, and move the new copy into place.
/// `now` is when it ends, in seconds since the epoch.
pub fn sync(dir: &Path, fetch: &dyn Fetch, now: i64) -> Result<Copy, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let lock_path = dir.join("sync.lock");
    let lock = File::create(&lock_path).map_err(|e| format!("{}: {e}", lock_path.display()))?;
    lock.try_lock()
        .map_err(|_| "another sync is running".to_owned())?;
    let _held = Unlock(lock);
    let old = Copy::open(dir).ok();
    let new = dir.join("copy.new");
    let _ = std::fs::remove_dir_all(&new);
    let made = build(&new, old.as_ref(), fetch, now);
    let meta = match made {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&new);
            return Err(e);
        }
    };
    let current = dir.join("copy");
    let gone = dir.join("copy.old");
    let _ = std::fs::remove_dir_all(&gone);
    if current.exists() {
        std::fs::rename(&current, &gone).map_err(|e| format!("{}: {e}", current.display()))?;
    }
    if let Err(e) = std::fs::rename(&new, &current) {
        // Put the old copy back rather than leave none.
        let _ = std::fs::rename(&gone, &current);
        return Err(format!("{}: {e}", new.display()));
    }
    let _ = std::fs::remove_dir_all(&gone);
    Ok(Copy { dir: current, meta })
}

/// Unlocks the sync's `flock` when it drops, before the file closes: a
/// child another thread forks in that moment holds a copy of the open file
/// until it execs, and the lock with it, but an unlock through any copy
/// frees it for all.
struct Unlock(File);

impl Drop for Unlock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn build(new: &Path, old: Option<&Copy>, fetch: &dyn Fetch, now: i64) -> Result<Meta, String> {
    let mkdir = |p: &Path| std::fs::create_dir_all(p).map_err(|e| format!("{}: {e}", p.display()));
    mkdir(new)?;
    let mut meta = Meta {
        synced_at: now,
        ..Meta::default()
    };
    for eco in ECOSYSTEMS {
        let url = format!("{OSV_BASE}/{eco}/all.zip");
        let rel = format!("osv/osv-scalibr/{eco}/all.zip");
        let out = new.join(&rel);
        mkdir(out.parent().unwrap_or(new))?;
        let before = old.and_then(|c| {
            let s = c.meta.sources.get(eco)?;
            let list = c.meta.advisories.get(eco)?;
            Some((c.dir.join(&rel), s.etag.clone()?, list.clone()))
        });
        let download = new.join(format!("{eco}.download"));
        let (etag, list) =
            match fetch.get(&url, before.as_ref().map(|b| b.1.as_str()), &download)? {
                Got::NotModified => {
                    let (file, etag, list) = before.ok_or_else(|| {
                        format!(
                            "{url}: answered \"not modified\" to a sync that asked for all of it"
                        )
                    })?;
                    std::fs::copy(&file, &out).map_err(|e| format!("{}: {e}", file.display()))?;
                    (Some(etag), list)
                }
                Got::Fresh { etag } => {
                    let list = filter(&download, &out).map_err(|e| format!("{url}: {e}"))?;
                    let _ = std::fs::remove_file(&download);
                    (etag, list)
                }
            };
        if list.is_empty() {
            return Err(format!(
                "{url}: kept no advisory; its records may have changed shape"
            ));
        }
        meta.sources
            .insert(eco.to_owned(), SourceMeta { url, etag });
        meta.advisories.insert(eco.to_owned(), list);
    }
    let kev = new.join("kev.json");
    let before = old.and_then(|c| {
        let etag = c.meta.sources.get("kev")?.etag.clone()?;
        Some((c.dir.join("kev.json"), etag))
    });
    let etag = match fetch.get(KEV_URL, before.as_ref().map(|b| b.1.as_str()), &kev)? {
        Got::NotModified => {
            let (file, etag) = before.ok_or_else(|| {
                format!("{KEV_URL}: answered \"not modified\" to a sync that asked for all of it")
            })?;
            std::fs::copy(&file, &kev).map_err(|e| format!("{}: {e}", file.display()))?;
            Some(etag)
        }
        Got::Fresh { etag } => etag,
    };
    let text = std::fs::read(&kev).map_err(|e| format!("{}: {e}", kev.display()))?;
    kev_ids(&text).map_err(|e| format!("{KEV_URL}: {e}"))?;
    meta.sources.insert(
        "kev".to_owned(),
        SourceMeta {
            url: KEV_URL.to_owned(),
            etag,
        },
    );
    let notice = new.join("NOTICE");
    std::fs::write(&notice, crate::NOTICE).map_err(|e| format!("{}: {e}", notice.display()))?;
    let json = serde_json::to_string(&meta).map_err(|e| e.to_string())?;
    let at = new.join("copy.json");
    std::fs::write(&at, json).map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(meta)
}

/// Copy the records of OSV's `src` whose id has an allowed prefix into the
/// zip `out`, as they are, and index them. A record whose file name and id
/// disagree is dropped: it could not be told apart by name.
pub fn filter(src: &Path, out: &Path) -> Result<BTreeMap<String, Advisory>, String> {
    let file = File::open(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("not a zip file: {e}"))?;
    let target = File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let mut writer = zip::ZipWriter::new(target);
    let mut index = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("entry {i}: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("entry {i}: {e}"))?
            .to_string();
        let Some(id) = name.strip_suffix(".json") else {
            continue;
        };
        if !allowed(id) || id.contains('/') {
            continue;
        }
        let mut text = Vec::new();
        (&mut entry)
            .take(RECORD_MAX)
            .read_to_end(&mut text)
            .map_err(|e| format!("{name}: {e}"))?;
        drop(entry);
        let Ok(v) = serde_json::from_slice::<Value>(&text) else {
            return Err(format!("{name}: not JSON"));
        };
        if v["id"].as_str() != Some(id) {
            continue;
        }
        let mut packages = Vec::new();
        for a in v["affected"].as_array().into_iter().flatten() {
            if let (Some(eco), Some(n)) = (
                a["package"]["ecosystem"].as_str(),
                a["package"]["name"].as_str(),
            ) {
                let p = format!("{eco}/{n}");
                if !packages.contains(&p) {
                    packages.push(p);
                }
            }
        }
        index.insert(
            id.to_owned(),
            Advisory {
                modified: v["modified"].as_str().unwrap_or("").to_owned(),
                packages,
            },
        );
        let entry = archive.by_index(i).map_err(|e| format!("entry {i}: {e}"))?;
        writer
            .raw_copy_file(entry)
            .map_err(|e| format!("{name}: {e}"))?;
    }
    let f = writer
        .finish()
        .map_err(|e| format!("{}: {e}", out.display()))?;
    f.sync_all()
        .map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(index)
}
