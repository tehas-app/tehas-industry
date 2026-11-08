//! The scanner's download in the sync (spec, "Supply chain"). A binary the
//! sync downloads replaces the one in the patrol's folder only when its
//! sha256 is the pinned one and its SLSA provenance verifies, by the
//! pinned `slsa-verifier`, against the scanner's repository and the pinned
//! tag. Any failure stops the sync and keeps the binary already there.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::fetch::{Fetch, Got};
use crate::{Binary, SCANNER, SCANNER_SOURCE, VERIFIER, output};

/// A file to download and the sha256 it must have.
#[derive(Clone, Debug)]
pub struct Tool {
    pub url: String,
    pub sha256: String,
}

/// What the sync downloads and checks for the scanner.
#[derive(Clone, Debug)]
pub struct Tools {
    pub scanner: Tool,
    /// The provenance published beside the scanner in its release.
    pub provenance_url: String,
    pub verifier: Tool,
    /// The repository and tag the provenance must name.
    pub source: String,
    pub tag: String,
}

impl Tools {
    /// The pinned releases, for an architecture as Rust names it.
    pub fn pinned(arch: &str) -> Result<Tools, String> {
        let goarch = match arch {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            _ => return Err(format!("no pinned scanner for {arch}")),
        };
        let pin = |p: crate::Pin| p.sha256(arch).unwrap_or_default().to_owned();
        let release = format!(
            "https://github.com/google/osv-scanner/releases/download/{}",
            SCANNER.version
        );
        Ok(Tools {
            scanner: Tool {
                url: format!("{release}/osv-scanner_linux_{goarch}"),
                sha256: pin(SCANNER),
            },
            provenance_url: format!("{release}/multiple.intoto.jsonl"),
            verifier: Tool {
                url: format!(
                    "https://github.com/slsa-framework/slsa-verifier/releases/download/{}/slsa-verifier-linux-{goarch}",
                    VERIFIER.version
                ),
                sha256: pin(VERIFIER),
            },
            source: SCANNER_SOURCE.to_owned(),
            tag: SCANNER.version.to_owned(),
        })
    }
}

/// Whether the scanner was already the pinned one.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Kept,
    Replaced,
}

/// Removes a half-done download when dropped.
struct Partial(PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Make `bin/osv-scanner` in the patrol's folder `dir` the pinned scanner,
/// downloading it only when the one there is missing or another.
pub fn sync_scanner(dir: &Path, tools: &Tools, fetch: &dyn Fetch) -> Result<Outcome, String> {
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let scanner = Binary {
        path: bin.join("osv-scanner"),
        sha256: tools.scanner.sha256.clone(),
    };
    if scanner.check().is_ok() {
        return Ok(Outcome::Kept);
    }
    let verifier = Binary {
        path: bin.join("slsa-verifier"),
        sha256: tools.verifier.sha256.clone(),
    };
    if verifier.check().is_err() {
        let new = download(&tools.verifier, &bin.join("slsa-verifier.new"), fetch)
            .map_err(|e| format!("the verifier: {e}"))?;
        install(&new.0, &verifier.path)?;
    }
    verifier.check().map_err(|e| format!("the verifier: {e}"))?;

    let new = download(&tools.scanner, &bin.join("osv-scanner.new"), fetch)
        .map_err(|e| format!("the scanner: {e}"))?;
    let provenance = Partial(bin.join("osv-scanner.intoto.jsonl"));
    match fetch.get(&tools.provenance_url, None, &provenance.0) {
        Ok(Got::Fresh { .. }) => {}
        Ok(Got::NotModified) => {
            return Err(format!(
                "{}: answered \"not modified\"",
                tools.provenance_url
            ));
        }
        Err(e) => return Err(format!("the scanner's provenance: {e}")),
    }
    let home = dir.join("verifier-home");
    std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let out = output(
        Command::new(&verifier.path)
            .arg("verify-artifact")
            .arg(&new.0)
            .arg("--provenance-path")
            .arg(&provenance.0)
            .arg("--source-uri")
            .arg(&tools.source)
            .arg("--source-tag")
            .arg(&tools.tag)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home),
    )
    .map_err(|e| format!("the verifier cannot run: {e}"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        let why = why
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        return Err(format!(
            "the scanner's provenance does not verify for {} at {}: {why}",
            tools.source, tools.tag
        ));
    }
    install(&new.0, &scanner.path)?;
    scanner.check()?;
    Ok(Outcome::Replaced)
}

/// `tool` into `to`, checked against its sha256. The file is removed when
/// the result is dropped, unless it was moved into place.
fn download(tool: &Tool, to: &Path, fetch: &dyn Fetch) -> Result<Partial, String> {
    let p = Partial(to.to_path_buf());
    match fetch.get(&tool.url, None, to)? {
        Got::Fresh { .. } => {}
        Got::NotModified => return Err(format!("{}: answered \"not modified\"", tool.url)),
    }
    Binary {
        path: to.to_path_buf(),
        sha256: tool.sha256.clone(),
    }
    .check()?;
    Ok(p)
}

fn install(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::set_permissions(from, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("{}: {e}", from.display()))?;
    std::fs::rename(from, to).map_err(|e| format!("{}: {e}", to.display()))
}
