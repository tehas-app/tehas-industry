//! What the patrol's tests share: downloads from a table instead of the
//! network, OSV files made here, and a copy synced from them.

#![allow(dead_code)]

pub mod setup;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use patrol::copy::{self, KEV_URL, OSV_BASE};
use patrol::fetch::{Fetch, Got};
use serde_json::{Value, json};

/// When the tests' clock says it is: 2026-11-08T12:00:00Z.
pub const NOW: i64 = 1_794_139_200;

/// What a URL answers.
#[derive(Clone)]
pub enum Answer {
    /// A body, and the tag the server gives it. Asked again with that tag,
    /// the server says nothing changed.
    Body(Vec<u8>, Option<String>),
    Fail(String),
}

/// Downloads from a table. A URL not in it is an error, as an unreachable
/// server would be.
#[derive(Default)]
pub struct Table {
    pub answers: RefCell<BTreeMap<String, Answer>>,
    pub asked: RefCell<Vec<(String, Option<String>)>>,
}

impl Table {
    pub fn set(&self, url: &str, a: Answer) -> &Self {
        self.answers.borrow_mut().insert(url.to_owned(), a);
        self
    }

    pub fn body(&self, url: &str, bytes: &[u8], etag: &str) -> &Self {
        self.set(url, Answer::Body(bytes.to_vec(), Some(etag.to_owned())))
    }
}

impl Fetch for Table {
    fn get(&self, url: &str, etag: Option<&str>, to: &Path) -> Result<Got, String> {
        self.asked
            .borrow_mut()
            .push((url.to_owned(), etag.map(str::to_owned)));
        match self.answers.borrow().get(url) {
            None => Err(format!("{url}: unreachable")),
            Some(Answer::Fail(why)) => Err(format!("{url}: {why}")),
            Some(Answer::Body(_, Some(tag))) if etag == Some(tag.as_str()) => Ok(Got::NotModified),
            Some(Answer::Body(bytes, tag)) => {
                std::fs::write(to, bytes).map_err(|e| e.to_string())?;
                Ok(Got::Fresh { etag: tag.clone() })
            }
        }
    }
}

/// An OSV record of `id` that names `package` in `ecosystem`.
pub fn record(id: &str, ecosystem: &str, package: &str, modified: &str) -> Value {
    json!({
        "id": id,
        "modified": modified,
        "summary": format!("{id} in {package}"),
        "affected": [{
            "package": {"name": package, "ecosystem": ecosystem},
            "ranges": [{"type": "SEMVER", "events": [{"introduced": "0"}, {"fixed": "9.9.9"}]}]
        }]
    })
}

/// An OSV `all.zip` of these records, each `<id>.json`.
pub fn osv_zip(records: &[Value]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for r in records {
        let id = r["id"].as_str().unwrap();
        w.start_file(format!("{id}.json"), o).unwrap();
        w.write_all(r.to_string().as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// The names in a zip file.
pub fn zip_names(path: &Path) -> Vec<String> {
    let mut a = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    (0..a.len())
        .map(|i| a.by_index(i).unwrap().name().unwrap().to_string())
        .collect()
}

pub fn kev(cves: &[&str]) -> Vec<u8> {
    let list: Vec<Value> = cves.iter().map(|c| json!({"cveID": c})).collect();
    json!({"title": "CISA Catalog of Known Exploited Vulnerabilities", "vulnerabilities": list})
        .to_string()
        .into_bytes()
}

pub fn osv_url(eco: &str) -> String {
    format!("{OSV_BASE}/{eco}/all.zip")
}

/// A table with good files of every source.
pub fn sources() -> Table {
    let t = Table::default();
    t.body(
        &osv_url("crates.io"),
        &osv_zip(&[
            record(
                "RUSTSEC-2024-0421",
                "crates.io",
                "idna",
                "2025-10-28T06:02:18Z",
            ),
            record(
                "GHSA-h97m-ww89-6jmq",
                "crates.io",
                "idna",
                "2026-09-10T03:50:21Z",
            ),
            record("PYSEC-2026-1", "crates.io", "evil", "2026-01-01T00:00:00Z"),
        ]),
        "\"c1\"",
    );
    t.body(
        &osv_url("npm"),
        &osv_zip(&[
            record(
                "GHSA-xvch-5gv4-984h",
                "npm",
                "minimist",
                "2026-03-13T22:11:59Z",
            ),
            record("MAL-2026-2", "npm", "stealer", "2026-01-01T00:00:00Z"),
        ]),
        "\"n1\"",
    );
    t.body(KEV_URL, &kev(&["CVE-2021-44906"]), "\"k1\"");
    t
}

/// A copy in the patrol's folder `dir`, synced at `at`.
pub fn synced(dir: &Path, at: i64) -> copy::Copy {
    sync(dir, &sources(), at).unwrap()
}

/// `copy::sync` for a test that syncs a folder it synced before. The sync
/// takes its lock before anything else, and the lock the last sync let go
/// can still be held for a moment by a process another test forked.
pub fn sync(dir: &Path, fetch: &dyn Fetch, at: i64) -> Result<copy::Copy, String> {
    testing::take_released(|| copy::sync(dir, fetch, at))
}
