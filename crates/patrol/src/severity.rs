//! A candidate's severity, as the backlog's four levels (spec, "Severity").
//! Pure: the inputs are passed in, so the rules are tested alone.
//!
//! 1. From the advisory's CVSS base score: 9 or more critical, 7 to 8.9
//!    high, 4 to 6.9 medium, under 4 low. No score: medium.
//! 2. Not reached, and fixed by a plain version bump: low.
//! 3. On KEV: at least high. Known exploitation is a fact, and the call
//!    analysis is an estimate, so KEV wins over not reached (decided by
//!    the owner on 2026-11-08).
//!
//! The score is the scanner's highest base score for the advisory. Where
//! it gives none, it is computed from a CVSS 3.0 or 3.1 vector. A vector of
//! another version, or one that does not read, counts as no score.

use std::cmp::Ordering;

use serde::Serialize;

// The candidates are read from the scanner's output (parse.rs) with their
// grade, and the grade reads the versions as the parser does.
pub use crate::parse::{Output, ParseError, candidates, compare, output};
use crate::{Candidate, Reach, SeverityInputs, parse};

/// The backlog's levels, lowest first, as `file-issue new` takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Low => "low",
            Severity::Medium => "medium",
            Severity::High => "high",
            Severity::Critical => "critical",
        }
    }
}

/// The level of a finding from its CVSS base score (None when it has
/// none), whether it is on KEV, whether our code reaches it, and whether a
/// plain version bump fixes it.
pub fn severity(cvss: Option<f64>, kev: bool, reach: Reach, plain_bump: bool) -> Severity {
    let mut level = match cvss {
        None => Severity::Medium,
        Some(s) if s >= 9.0 => Severity::Critical,
        Some(s) if s >= 7.0 => Severity::High,
        Some(s) if s >= 4.0 => Severity::Medium,
        Some(_) => Severity::Low,
    };
    if !reach.counts_as_reached() && plain_bump {
        level = Severity::Low;
    }
    if kev {
        level = level.max(Severity::High);
    }
    level
}

/// A candidate's level, from what the parse and the scan found.
pub fn of(c: &Candidate) -> Severity {
    severity(
        score(&c.severity_inputs),
        c.severity_inputs.kev,
        c.reach,
        plain_bump(&c.version, c.fixed.as_deref()),
    )
}

/// The base score: the scanner's when it gave one that reads, else the
/// highest computed from the vectors. None when neither gives one.
pub fn score(inputs: &SeverityInputs) -> Option<f64> {
    if let Some(s) = inputs
        .max_severity
        .as_deref()
        .and_then(|m| m.trim().parse::<f64>().ok())
        .filter(|s| (0.0..=10.0).contains(s))
    {
        return Some(s);
    }
    inputs
        .cvss
        .iter()
        .filter_map(|v| cvss3_base(v))
        .max_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal))
}

/// Whether moving from the locked version to the fixed one is a plain
/// bump: a version the lockfile can take without a manifest change, as
/// Cargo's and npm's default (caret) requirements allow. Their leftmost
/// non-zero part is the same: `1.2.3` to `1.4.0`, `0.3.1` to `0.3.5`, not
/// `0.3.1` to `0.4.0`. No fixed version, or one that does not read, is
/// not a plain bump.
pub fn plain_bump(version: &str, fixed: Option<&str>) -> bool {
    let Some(fixed) = fixed else {
        return false;
    };
    let (Some(a), Some(b)) = (core(version), core(fixed)) else {
        return false;
    };
    if parse::compare(version, fixed) != Some(Ordering::Less) {
        return false;
    }
    match a {
        [0, 0, _] => a == b,
        [0, minor, _] => b[0] == 0 && b[1] == minor,
        [major, ..] => b[0] == major,
    }
}

fn core(v: &str) -> Option<[u64; 3]> {
    let v = v.trim().trim_start_matches('v');
    let v = v.split(['+', '-']).next()?;
    let mut parts = v.split('.');
    let mut n = [0u64; 3];
    for slot in &mut n {
        *slot = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(n)
}

/// The base score of a CVSS 3.0 or 3.1 vector, as its specification
/// computes it. None for any other version, a base metric missing, given
/// twice or with an unknown value.
pub fn cvss3_base(vector: &str) -> Option<f64> {
    let mut parts = vector.trim().split('/');
    let v31 = match parts.next()? {
        "CVSS:3.1" => true,
        "CVSS:3.0" => false,
        _ => return None,
    };
    let mut m: [Option<&str>; 8] = [None; 8];
    const NAMES: [&str; 8] = ["AV", "AC", "PR", "UI", "S", "C", "I", "A"];
    for p in parts {
        let (k, v) = p.split_once(':')?;
        if let Some(i) = NAMES.iter().position(|n| *n == k)
            && m[i].replace(v).is_some()
        {
            return None;
        }
    }
    let [av, ac, pr, ui, s, c, i, a] = m;
    let changed = match s? {
        "U" => false,
        "C" => true,
        _ => return None,
    };
    let av = match av? {
        "N" => 0.85,
        "A" => 0.62,
        "L" => 0.55,
        "P" => 0.2,
        _ => return None,
    };
    let ac = match ac? {
        "L" => 0.77,
        "H" => 0.44,
        _ => return None,
    };
    let pr = match (pr?, changed) {
        ("N", _) => 0.85,
        ("L", false) => 0.62,
        ("L", true) => 0.68,
        ("H", false) => 0.27,
        ("H", true) => 0.5,
        _ => return None,
    };
    let ui = match ui? {
        "N" => 0.85,
        "R" => 0.62,
        _ => return None,
    };
    let cia = |x: Option<&str>| match x? {
        "H" => Some(0.56),
        "L" => Some(0.22),
        "N" => Some(0.0),
        _ => None,
    };
    let (c, i, a) = (cia(c)?, cia(i)?, cia(a)?);
    let iss = 1.0 - (1.0 - c) * (1.0 - i) * (1.0 - a);
    let impact = if changed {
        7.52 * (iss - 0.029) - 3.25 * (iss - 0.02f64).powi(15)
    } else {
        6.42 * iss
    };
    if impact <= 0.0 {
        return Some(0.0);
    }
    let exploitability = 8.22 * av * ac * pr * ui;
    let sum = if changed {
        1.08 * (impact + exploitability)
    } else {
        impact + exploitability
    };
    let up = if v31 { roundup31 } else { roundup30 };
    Some(up(sum.min(10.0)))
}

/// CVSS 3.0's round up: the smallest number of one decimal at or above.
fn roundup30(x: f64) -> f64 {
    (x * 10.0).ceil() / 10.0
}

/// CVSS 3.1's round up, which avoids floating point's error at the edges.
fn roundup31(x: f64) -> f64 {
    let n = (x * 100_000.0).round() as i64;
    if n % 10_000 == 0 {
        n as f64 / 100_000.0
    } else {
        ((n / 10_000) + 1) as f64 / 10.0
    }
}
