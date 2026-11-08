//! The scanner's JSON output, read into candidates (spec, "The scan"). Pure:
//! bytes in, candidates out, so it is tested on recorded output.
//!
//! The output is OSV-Scanner v2's `--format json`: per source (a lockfile)
//! its packages, each with the OSV records that name it and the groups of
//! records that are one advisory under several ids. One candidate per
//! group, package version and lockfile. Anything that does not read as
//! that is an error, never an empty list: a scan that could not read the
//! output reports nothing.
//!
//! With `--call-analysis=rust` a group also says, per id, whether the
//! functions the advisory names were called (`experimental_analysis`).
//! An id is there only when its advisory names functions and the build
//! was analysed; without one the candidate's reach is unknown.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;
use serde_json::Value;

use crate::severity::{self, Severity};
use crate::{Candidate, Reach, SeverityInputs, allowed, source_url};

#[derive(Debug, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the scanner's output does not read: {}", self.0)
    }
}

impl std::error::Error for ParseError {}

/// What one run of the scanner says.
#[derive(Debug, PartialEq, Eq)]
pub struct Output {
    /// Every source the scanner read, as it named them. With
    /// `--all-packages` a lockfile with no advisory is here too.
    pub sources: Vec<String>,
    pub candidates: Vec<Candidate>,
    /// Every package named, each `<ecosystem>/<name>` as the copy's index
    /// names them: what a later advisory must name to make the target due.
    pub packages: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Root {
    results: Vec<Source>,
}

#[derive(Deserialize)]
struct Source {
    source: SourceInfo,
    #[serde(default)]
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct SourceInfo {
    path: String,
}

#[derive(Deserialize)]
struct Package {
    package: PackageInfo,
    #[serde(default)]
    vulnerabilities: Vec<Value>,
    #[serde(default)]
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct PackageInfo {
    name: String,
    version: String,
    ecosystem: String,
}

#[derive(Deserialize)]
struct Group {
    ids: Vec<String>,
    #[serde(default)]
    aliases: Option<Vec<String>>,
    #[serde(default)]
    max_severity: Option<String>,
    #[serde(default)]
    experimental_analysis: Option<BTreeMap<String, Analysis>>,
}

#[derive(Deserialize)]
struct Analysis {
    called: bool,
}

impl Group {
    /// Called by one id is reached. Analysed and called by none is not
    /// reached: the ids of a group are one advisory, and the analysis is
    /// given for the id whose record names the functions. No analysis is
    /// unknown.
    fn reach(&self) -> Reach {
        let found: Vec<bool> = self
            .experimental_analysis
            .iter()
            .flatten()
            .filter(|(id, _)| self.ids.contains(id))
            .map(|(_, a)| a.called)
            .collect();
        if found.iter().any(|c| *c) {
            Reach::Reached
        } else if found.is_empty() {
            Reach::Unknown
        } else {
            Reach::NotReached
        }
    }
}

/// The candidates of one run's output.
pub fn candidates(json: &[u8]) -> Result<Vec<Candidate>, ParseError> {
    output(json).map(|o| o.candidates)
}

/// The sources and candidates of one run's output.
pub fn output(json: &[u8]) -> Result<Output, ParseError> {
    let root: Root = serde_json::from_slice(json).map_err(|e| ParseError(e.to_string()))?;
    let mut sources = Vec::new();
    let mut out = Vec::new();
    let mut packages = BTreeSet::new();
    for s in root.results {
        if s.source.path.is_empty() {
            return Err(ParseError("a source without a path".to_owned()));
        }
        for p in &s.packages {
            out.extend(package(&s.source.path, p)?);
            packages.insert(format!("{}/{}", p.package.ecosystem, p.package.name));
        }
        sources.push(s.source.path);
    }
    Ok(Output {
        sources,
        candidates: out,
        packages,
    })
}

fn package(lockfile: &str, p: &Package) -> Result<Vec<Candidate>, ParseError> {
    let info = &p.package;
    if info.name.is_empty() || info.ecosystem.is_empty() {
        return Err(ParseError(format!(
            "{lockfile}: a package without a name or an ecosystem"
        )));
    }
    let mut records = Vec::new();
    for v in &p.vulnerabilities {
        let id = v["id"].as_str().filter(|i| !i.is_empty()).ok_or_else(|| {
            ParseError(format!("{lockfile}: {}: a record without an id", info.name))
        })?;
        records.push((id, v));
    }
    // A record no group names is an advisory of its own.
    type Grouped = (Vec<String>, Vec<String>, Option<String>, Reach);
    let mut groups: Vec<Grouped> = p
        .groups
        .iter()
        .map(|g| {
            (
                g.ids.clone(),
                g.aliases.clone().unwrap_or_default(),
                g.max_severity.clone().filter(|m| !m.is_empty()),
                g.reach(),
            )
        })
        .collect();
    for (id, _) in &records {
        if !groups.iter().any(|(ids, ..)| ids.iter().any(|i| i == id)) {
            groups.push((vec![(*id).to_owned()], Vec::new(), None, Reach::Unknown));
        }
    }
    let mut out = Vec::new();
    for (ids, aliases, max_severity, reach) in groups {
        let members: Vec<&Value> = records
            .iter()
            .filter(|(id, _)| ids.iter().any(|i| i == id))
            .map(|(_, v)| *v)
            .collect();
        if members.is_empty() {
            return Err(ParseError(format!(
                "{lockfile}: {}: a group of {} names no record given",
                info.name,
                ids.join(", ")
            )));
        }
        let advisory = pick(&ids);
        let mut others = BTreeSet::new();
        for i in ids.iter().chain(aliases.iter()) {
            if *i != advisory {
                others.insert(i.clone());
            }
        }
        for m in &members {
            for a in m["aliases"].as_array().into_iter().flatten() {
                if let Some(a) = a.as_str().filter(|a| *a != advisory) {
                    others.insert(a.to_owned());
                }
            }
        }
        let summary = members
            .iter()
            .find(|m| m["id"] == advisory.as_str())
            .and_then(|m| m["summary"].as_str())
            .or_else(|| members.iter().find_map(|m| m["summary"].as_str()))
            .unwrap_or("")
            .to_owned();
        let mut cvss = Vec::new();
        for m in &members {
            for s in m["severity"].as_array().into_iter().flatten() {
                let is_cvss = s["type"].as_str().is_some_and(|t| t.starts_with("CVSS_"));
                if let (true, Some(score)) = (is_cvss, s["score"].as_str())
                    && !cvss.iter().any(|c| c == score)
                {
                    cvss.push(score.to_owned());
                }
            }
        }
        let fixed = members
            .iter()
            .filter_map(|m| fixed_in(m, info))
            .min_by(|a, b| compare(a, b).unwrap_or(Ordering::Equal));
        let mut c = Candidate {
            source_url: source_url(&advisory),
            advisory,
            aliases: others.into_iter().collect(),
            summary,
            package: info.name.clone(),
            version: info.version.clone(),
            ecosystem: info.ecosystem.clone(),
            lockfile: lockfile.to_owned(),
            fixed,
            reach,
            severity_inputs: SeverityInputs {
                max_severity,
                cvss,
                kev: false,
            },
            severity: Severity::Medium,
        };
        c.severity = severity::of(&c);
        out.push(c);
    }
    Ok(out)
}

/// The id a candidate goes by: RustSec's, then GitHub's, then the first.
fn pick(ids: &[String]) -> String {
    ids.iter()
        .find(|i| i.starts_with("RUSTSEC-"))
        .or_else(|| ids.iter().find(|i| allowed(i)))
        .or_else(|| ids.first())
        .cloned()
        .unwrap_or_default()
}

/// The lowest version a record says fixes the package at its locked
/// version: the end of a range the version is in. None when no range
/// holds the version or the versions do not compare.
fn fixed_in(record: &Value, p: &PackageInfo) -> Option<String> {
    let mut best: Option<String> = None;
    for a in record["affected"].as_array().into_iter().flatten() {
        if a["package"]["name"].as_str() != Some(p.name.as_str())
            || a["package"]["ecosystem"].as_str() != Some(p.ecosystem.as_str())
        {
            continue;
        }
        for r in a["ranges"].as_array().into_iter().flatten() {
            if !matches!(r["type"].as_str(), Some("SEMVER" | "ECOSYSTEM")) {
                continue;
            }
            let mut introduced: Option<&str> = None;
            for e in r["events"].as_array().into_iter().flatten() {
                if let Some(i) = e["introduced"].as_str() {
                    introduced = Some(i);
                } else if let Some(f) = e["fixed"].as_str() {
                    let start = introduced.take();
                    let from = match start {
                        Some("0") => true,
                        Some(i) => compare(i, &p.version) != Some(Ordering::Greater),
                        None => false,
                    };
                    if from
                        && compare(&p.version, f) == Some(Ordering::Less)
                        && best
                            .as_deref()
                            .is_none_or(|b| compare(f, b) == Some(Ordering::Less))
                    {
                        best = Some(f.to_owned());
                    }
                }
            }
        }
    }
    best
}

/// Two versions as semver orders them (Cargo's and npm's), build metadata
/// left out. None when either is not one.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let (a, b) = (version(a)?, version(b)?);
    Some(a.0.cmp(&b.0).then_with(|| pre_cmp(&a.1, &b.1)))
}

type Version<'a> = ([u64; 3], Vec<&'a str>);

fn version(s: &str) -> Option<Version<'_>> {
    let s = s.trim().trim_start_matches('v');
    let s = s.split('+').next()?;
    let (core, pre) = match s.split_once('-') {
        Some((c, p)) => (c, p.split('.').collect()),
        None => (s, Vec::new()),
    };
    let mut parts = core.split('.');
    let mut n = [0u64; 3];
    for slot in &mut n {
        *slot = parts.next()?.parse().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some((n, pre))
}

/// A release is above its pre-releases; identifiers compare one by one,
/// numbers as numbers and below words.
fn pre_cmp(a: &[&str], b: &[&str]) -> Ordering {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    for (x, y) in a.iter().zip(b.iter()) {
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(x), Ok(y)) => x.cmp(&y),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}
