//! `industry-millwright`: the millwright skill's verbs that hold logic, for
//! its scripts. It reads GitHub through `gh` as `gh` is logged in.

use std::process::ExitCode;

use millwright::github::Gh;
use millwright::overlap;

const USAGE: &str = "usage: industry-millwright overlap --repo OWNER/NAME <issue>
  overlap  each running cycle, ready issue and open pull request whose
           paths meet the paths the issue names in backticks, one a line:
             running #<n> <shared paths>
             ready #<n> <shared paths>
             pull #<n> <shared paths>
exit: 0 no overlap, 1 an overlap, 2 GitHub could not be read or the issue
      is not there, 3 the issue names no paths so nothing was compared,
      64 bad argument";

struct Overlap {
    repo: String,
    issue: u64,
}

fn parse(args: &[String]) -> Result<Overlap, String> {
    let [verb, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    if verb != "overlap" {
        return Err(USAGE.into());
    }
    let (mut repo, mut issue) = (None, None);
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if a == "--repo" && repo.is_none() {
            let r = it.next().ok_or("--repo needs a value")?;
            repo = Some(checked_repo(r)?);
        } else if issue.is_none() && !a.starts_with('-') {
            issue = Some(number(a)?);
        } else {
            return Err(USAGE.into());
        }
    }
    match (repo, issue) {
        (Some(repo), Some(issue)) => Ok(Overlap { repo, issue }),
        _ => Err(USAGE.into()),
    }
}

fn checked_repo(r: &str) -> Result<String, String> {
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    match r.split_once('/') {
        Some((owner, name)) if word(owner) && word(name) => Ok(r.to_owned()),
        _ => Err(format!("not OWNER/NAME: {r}")),
    }
}

/// Digits only, as the adapter's check: no sign, no leading zero.
fn number(n: &str) -> Result<u64, String> {
    match n.parse::<u64>() {
        Ok(v) if !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) => Ok(v),
        _ => Err(format!("not an issue number: {n}")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let o = match parse(&args) {
        Ok(o) => o,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return ExitCode::from(64);
        }
    };
    let line = match Gh::ambient().line(&o.repo, o.issue) {
        Ok(l) => l,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return ExitCode::from(2);
        }
    };
    // Not 0: a caller that goes by the code alone must not take "nothing
    // compared" for "no overlap" (rule 2).
    if overlap::paths(&line.body).is_empty() {
        eprintln!(
            "industry-millwright: #{} names no paths in backticks; nothing compared",
            o.issue
        );
        return ExitCode::from(3);
    }
    let found = overlap::overlap(o.issue, &line);
    for f in &found {
        println!("{}", f.line());
    }
    if found.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
