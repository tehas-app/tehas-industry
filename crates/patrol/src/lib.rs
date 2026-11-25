//! The night guard's patrol (spec `docs/specs/2026-11-08-night-guard.md`):
//! a local copy of the advisory data, and a scan of a target's lockfiles
//! against it by a pinned scanner in a sandbox.
//!
//! `industry-patrol sync` has the network and no credentials. It brings the
//! copy up to date, and downloads the scanner when the pin changed, checking
//! its sha256 and its provenance. `industry-patrol scan` has no network and
//! no credentials. It reads the target's lockfiles at its newest release
//! tag from a local clone, and prints the candidates. `industry-patrol
//! next` names the target that is due, and `industry-patrol done` records a
//! finished patrol in `record.db`.
//!
//! Every command fails closed: it stops before it reports anything when it
//! could not look, and never says "nothing found" then.

//! Five modules are public, one for each thing the patrol knows: `copy`
//! (what a sync brings: the advisory copy, its downloads and the scanner's
//! provenance), `scan` (a target's scan: its lockfiles, and the crates and
//! binaries of a Rust one), `severity` (the scanner's output
//! read into candidates, and their grade), `record` (what a patrol keeps,
//! and which target is due) and `sandbox`. The files beside them are
//! private, and the module that owns their knowledge names their items.
//! Which targets the settings allow (`check`, `patrolled`) is asked here at
//! the root, by every command.

mod binaries;
mod clone;
pub mod copy;
mod crates;
mod fetch;
mod next;
mod parse;
mod provenance;
pub mod record;
pub mod sandbox;
pub mod scan;
pub mod severity;
mod targets;

pub use targets::{NO_PATROL, check, patrol, patrolled, toolchain};

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;
use settings::secrets::hex;
use sha2::{Digest, Sha256};

/// The patrol's folder in the workshop's container: the copy, the pinned
/// binaries and the record. One per industry host. It is the
/// workshop user's, and its group is the sandbox's user, which reads the
/// scanner, the copy and a scan's lockfiles through it. That user cannot
/// enter the workshop's state, so the folder is not in it.
pub const DIR: &str = "/var/lib/industry-patrol";

/// The settings clone in the workshop's container. It holds `industry.toml`
/// when the settings are at the clone's top; a host whose settings are in a
/// folder of the repository has them below it, and [`SETTINGS_FILE`] says
/// where.
pub const SETTINGS: &str = "/var/lib/industry-workshop/settings";

/// Where `industry workshop create` writes the folder that holds
/// `industry.toml` in the container: the clone, or the folder of it the
/// settings are in. Read by [`default_settings`].
pub const SETTINGS_FILE: &str = "/var/lib/industry-patrol/settings-dir";

/// The settings folder when no `--settings` is given: the one named in
/// `file` (one absolute path, on its first line), or [`SETTINGS`] when the
/// file is missing or names nothing usable. A workshop from before this file
/// has the settings at the clone's top or nowhere this could find.
pub fn default_settings(file: &Path) -> PathBuf {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| t.lines().next().map(|l| l.trim().to_owned()))
        .filter(|l| l.starts_with('/'))
        .map_or_else(|| PathBuf::from(SETTINGS), PathBuf::from)
}

/// A release of a program, trusted only through what is committed here.
/// Changing it is a reviewed pull request.
#[derive(Clone, Copy, Debug)]
pub struct Pin {
    pub version: &'static str,
    pub sha256_amd64: &'static str,
    pub sha256_arm64: &'static str,
}

impl Pin {
    /// The sha256 of the Linux binary for an architecture as Rust names it.
    pub fn sha256(&self, arch: &str) -> Option<&'static str> {
        match arch {
            "x86_64" => Some(self.sha256_amd64),
            "aarch64" => Some(self.sha256_arm64),
            _ => None,
        }
    }
}

/// OSV-Scanner v2, from `osv-scanner_SHA256SUMS` of its release.
pub const SCANNER: Pin = Pin {
    version: "v2.7.0",
    sha256_amd64: "160c6253e2922e9e0a6a9771c5c4c40a4b3c6090b34a3cdd5e80c96cc2e4218b",
    sha256_arm64: "4061ef4c021ed3c47f203b818f337e351336cc5cd67c0274fc36bd1dfc728dd7",
};

/// The repository OSV-Scanner's provenance must name.
pub const SCANNER_SOURCE: &str = "github.com/google/osv-scanner";

/// slsa-verifier, from `SHA256SUM.md` in its repository, which lists the
/// sha256 of each release's binaries.
pub const VERIFIER: Pin = Pin {
    version: "v2.7.1",
    sha256_amd64: "946dbec729094195e88ef78e1734324a27869f03e2c6bd2f61cbc06bd5350339",
    sha256_arm64: "5d3b2349ede7bfec19e7a21569f18b9f7410145ad12e9584b175370669e14061",
};

/// The advisory ids the copy keeps, by prefix. Everything else in OSV's
/// files is dropped, so no source comes in under a licence nobody read
/// (spec, "Licences"):
///
/// | Prefix | Source | Licence |
/// | --- | --- | --- |
/// | `RUSTSEC-` | RustSec | CC0 |
/// | `GHSA-` | GitHub Advisory Database | CC-BY 4.0 |
/// | `MAL-` | OpenSSF Malicious Packages | Apache 2.0 |
///
/// CC-BY 4.0's attribution is the advisory's id and source link, which
/// every candidate carries. Apache 2.0's notice is the source link and
/// [`NOTICE`], which the sync writes into the copy.
pub const ALLOWED: [&str; 3] = ["RUSTSEC-", "GHSA-", "MAL-"];

/// The copy's `NOTICE`, for the data under Apache 2.0.
pub const NOTICE: &str = "This copy holds records of OpenSSF Malicious Packages \
(https://github.com/ossf/malicious-packages), (c) the OpenSSF Malicious Packages \
authors, licensed under the Apache License, Version 2.0 \
(https://www.apache.org/licenses/LICENSE-2.0).\n";

/// The OSV ecosystems of the targets' lockfiles: Cargo, and npm and bun.
pub const ECOSYSTEMS: [&str; 2] = ["crates.io", "npm"];

/// A scan refuses a copy older than this.
pub const MAX_AGE: i64 = 7 * 24 * 3600;

/// Whether an advisory id has an allowed prefix.
pub fn allowed(id: &str) -> bool {
    ALLOWED.iter().any(|p| id.starts_with(p))
}

/// Where an advisory's source publishes it: the attribution a finding
/// carries.
pub fn source_url(id: &str) -> String {
    if id.starts_with("RUSTSEC-") {
        format!("https://rustsec.org/advisories/{id}.html")
    } else if id.starts_with("GHSA-") {
        format!("https://github.com/advisories/{id}")
    } else {
        format!("https://osv.dev/vulnerability/{id}")
    }
}

/// One advisory that names a locked package version, in one lockfile. Not
/// yet a finding: the session checks it first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Candidate {
    /// The advisory's id, an allowed prefix first when it has one.
    pub advisory: String,
    /// The other ids of the same advisory (a CVE, the other database's).
    pub aliases: Vec<String>,
    /// The attribution: where the advisory's source publishes it.
    pub source_url: String,
    pub summary: String,
    pub package: String,
    pub version: String,
    pub ecosystem: String,
    /// The lockfile's path in the target.
    pub lockfile: String,
    /// The lowest version that fixes it above the locked one, when the
    /// advisory names one.
    pub fixed: Option<String>,
    /// Whether our code calls what the advisory names, from the scanner's
    /// call analysis.
    pub reach: Reach,
    pub severity_inputs: SeverityInputs,
    /// The backlog's level, from [`severity::of`]: what the finding is
    /// filed with.
    pub severity: severity::Severity,
}

/// Whether a target's code reaches an advisory (spec, "What a finding
/// says"). Only Rust has call analysis; everything else is unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// The build calls a function the advisory names.
    Reached,
    /// The build was analysed and calls none of the functions the
    /// advisory names.
    NotReached,
    /// Not known: the advisory names no function, the ecosystem has no
    /// call analysis, or the build could not be made or read.
    Unknown,
}

impl Reach {
    /// Unknown counts as reached: only an analysis that looked and found
    /// no call says otherwise.
    pub fn counts_as_reached(self) -> bool {
        self != Reach::NotReached
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Reach::Reached => "reached",
            Reach::NotReached => "not reached",
            Reach::Unknown => "unknown",
        }
    }
}

/// What the severity is worked out from (spec, "Severity").
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct SeverityInputs {
    /// The scanner's highest CVSS base score for the advisory, as it wrote
    /// it, when it gave one.
    pub max_severity: Option<String>,
    /// The CVSS vectors the advisory gives.
    pub cvss: Vec<String>,
    /// Whether one of its ids is in CISA's Known Exploited
    /// Vulnerabilities. The parse leaves it false; the scan sets it from
    /// the copy.
    pub kev: bool,
}

/// A program the patrol runs, and the sha256 it must have.
#[derive(Clone, Debug)]
pub struct Binary {
    pub path: PathBuf,
    pub sha256: String,
}

impl Binary {
    /// Missing, unreadable or another sha256 is an error naming which.
    pub fn check(&self) -> Result<(), String> {
        let got = sha256_file(&self.path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("{}: missing", self.path.display())
            } else {
                format!("{}: {e}", self.path.display())
            }
        })?;
        if got != self.sha256 {
            return Err(format!(
                "{}: sha256 {got} is not the pinned {}",
                self.path.display(),
                self.sha256
            ));
        }
        Ok(())
    }
}

/// The pinned scanner in the patrol's folder, for this machine.
pub fn scanner(dir: &Path) -> Result<Binary, String> {
    let arch = std::env::consts::ARCH;
    let sha256 = SCANNER
        .sha256(arch)
        .ok_or_else(|| format!("no pinned scanner for {arch}"))?;
    Ok(Binary {
        path: dir.join("bin/osv-scanner"),
        sha256: sha256.to_owned(),
    })
}

/// The sha256 of bytes, in hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The sha256 of a file, in hex, read in pieces.
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Runs a command to its end. A program written just before can be busy
/// for a moment while another thread forks, so that is tried again.
pub fn output(cmd: &mut std::process::Command) -> std::io::Result<std::process::Output> {
    let mut tries = 0;
    loop {
        match cmd.output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 50 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            r => return r,
        }
    }
}
