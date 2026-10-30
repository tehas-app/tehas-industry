//! `industry-millwright`: the millwright skill's verbs that hold logic, for
//! its scripts. `overlap` reads GitHub through `gh` as `gh` is logged in.
//! `takeover` reads a factory's kept workspace over SSH and works beside the
//! local checkout.

use std::process::ExitCode;

use millwright::github::Gh;
use millwright::overlap;
use millwright::takeover::{self, Request, Ssh};

const USAGE: &str = "usage: industry-millwright overlap --repo OWNER/NAME <issue>
       industry-millwright takeover --repo OWNER/NAME <issue> [--ci-red-on RUNNER]...
  overlap  each running cycle, ready issue and open pull request whose
           paths meet the paths the issue names in backticks, one a line:
             running #<n> <shared paths>
             ready #<n> <shared paths>
             pull #<n> <shared paths>
  exit: 0 no overlap, 1 an overlap, 2 GitHub could not be read or the issue
        is not there, 3 the issue names no paths so nothing was compared,
        64 bad argument
  takeover  from a checkout of the repository, takes the stopped cycle's work
           from its kept workspace (MW_SSH_HOST, MW_SSH_USER, optional
           MW_SSH_KEY) onto a new branch takeover/issue-<n> off the default
           branch, in a new worktree beside the checkout, runs the test files
           the failing lines name and scripts/verify.sh --changed with a
           clean HOME, and prints the worktree, the branch, the verdict and
           the pull request's text. It pushes nothing and opens nothing.
           --ci-red-on names a runner CI is red on: it reads no CI itself.
  exit: 0 applied, the checks pass and the failure is outside the change,
        1 applied but a check failed or could not run (the worktree stays),
        2 the patch did not apply (nothing kept), 3 the cycle still runs,
        the work could not be read, there is none, or it is already on the
        default branch (nothing kept), 4 the checkout could not take it
        (nothing of this run kept), 5 applied and the checks pass but the
        failure is not shown to be outside, or the cycle left a pull request
        (the worktree stays), 64 bad argument, 78 a setting missing or the
        checkout is of another repository";

struct Overlap {
    repo: String,
    issue: u64,
}

enum Verb {
    Overlap(Overlap),
    Takeover(Request),
}

fn parse(args: &[String]) -> Result<Verb, String> {
    let [verb, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    if verb != "overlap" && verb != "takeover" {
        return Err(USAGE.into());
    }
    let takeover = verb == "takeover";
    let (mut repo, mut issue, mut red_on) = (None, None, Vec::new());
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        if a == "--repo" && repo.is_none() {
            let r = it.next().ok_or("--repo needs a value")?;
            repo = Some(checked_repo(r)?);
        } else if a == "--ci-red-on" && takeover {
            let runner = it.next().filter(|r| !r.trim().is_empty());
            red_on.push(runner.ok_or("--ci-red-on needs a value")?.clone());
        } else if issue.is_none() && !a.starts_with('-') {
            issue = Some(number(a)?);
        } else {
            return Err(USAGE.into());
        }
    }
    let (Some(repo), Some(issue)) = (repo, issue) else {
        return Err(USAGE.into());
    };
    Ok(if takeover {
        Verb::Takeover(Request {
            repo,
            issue,
            red_on,
        })
    } else {
        Verb::Overlap(Overlap { repo, issue })
    })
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
    match parse(&args) {
        Ok(Verb::Overlap(o)) => overlap_verb(&o),
        Ok(Verb::Takeover(r)) => takeover_verb(&r),
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            ExitCode::from(64)
        }
    }
}

fn takeover_verb(req: &Request) -> ExitCode {
    let ssh = match Ssh::from_env() {
        Ok(s) => s,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return ExitCode::from(takeover::SETTINGS);
        }
    };
    match takeover::run(req, &ssh) {
        Ok(done) => {
            print!("{}", done.report);
            ExitCode::from(done.code)
        }
        Err(stop) => {
            eprintln!("industry-millwright: {}", stop.why);
            ExitCode::from(stop.code)
        }
    }
}

fn overlap_verb(o: &Overlap) -> ExitCode {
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
