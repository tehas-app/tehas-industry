//! `industry-millwright`: the millwright skill's verbs that hold logic, for
//! its scripts. The verbs reach the code host through tehas's ports as the
//! operator (`millwright::OPERATOR`), on the sites the rows file gives
//! (`millwright::Operator`'s sites): no rows file, no
//! read. `held`
//! moved in I4 slice 14, `file-issue` in 12, `release` and `mem`'s
//! subjects in 15, `overlap`, `stuck`, `titles`, `stale` and `approvals`
//! in 16.
//! `overlap` reads an issue's line.
//! `stuck` and `titles` read a factory's pull requests, and `titles` writes
//! their titles. `stale` reads the stopped
//! issues and the factory's pull requests nobody has touched for some hours.
//! `held` reads whether a person holds an issue on GitHub,
//! for `scripts/reserved is`. `reserved` is `scripts/reserved` itself: the
//! reserved list in the settings `mw-env.sh` loaded, and that hold. `approvals` reads the queue on standard input
//! and GitHub, and keeps its own record file, for one approval digest a pass.
//! `file-issue` files findings in the backlog and reads it, for
//! `scripts/file-issue`. `release` reads and edits a release's tracking
//! issue, for `scripts/release`.
//! `mem` is the millwright's memory, every verb of `mw-mem`, run by that
//! script as a shim. `industry` is the industry sweep of `scripts/industry`,
//! and `pseudonym` is `scripts/pseudonym`.

use std::collections::HashMap;
use std::io::Read;
use std::process::ExitCode;

use millwright::mem;
use millwright::{
    ADAPTER_FAILED, BAD_USAGE, Env, FileIssueSettings, IN_AUDIT, Io, ItemSettings, Line, Memory,
    NOT_READ, Next, PseudonymPlaces, SETTINGS, Stop, Tracker, WRITE_FAILED, Waiting, api_of,
    approvals_read, asks, exit, factory_run, factorys, file_issue_run, hold_line, hours, is_login,
    item_parse, item_refused_in_audit, item_run, keep, overlap, overlap_line, pseudonym_run,
    refused_in_audit, release_run, reserved_run, stale, stale_read, stuck_of, sweep_run, verb,
};
use net::now;

const USAGE: &str = queue::fill!("usage: industry-millwright factory <verb> [args]
       industry-millwright overlap --repo OWNER/NAME <issue>
       industry-millwright stuck --repo OWNER/NAME --login FACTORY-LOGIN
       industry-millwright titles --repo OWNER/NAME --login FACTORY-LOGIN --api-stdin
       industry-millwright stale --repo OWNER/NAME --login FACTORY-LOGIN --hours H [--ignore LOGIN]... [--industry-stdin FACTORY]
       industry-millwright held --repo OWNER/NAME <issue>
       industry-millwright approvals --repo OWNER/NAME --record FILE
       industry-millwright mem <command> [args]
       industry-millwright reserved list|is|add|drop|why [args]
       industry-millwright file-issue <verb> [args]
       industry-millwright change <change> [--repo OWNER/NAME]
       industry-millwright changes <branch> [--repo OWNER/NAME]
       industry-millwright issue <issue> [--body|--comments] [--repo OWNER/NAME]
       industry-millwright branch <branch> [--repo OWNER/NAME]
       industry-millwright epics [--repo OWNER/NAME]
       industry-millwright list [--without <mark>] [--repo OWNER/NAME]
       industry-millwright search <backlog> <words...>
       industry-millwright edit <issue> --body-file <file> [--repo OWNER/NAME]
       industry-millwright comment <issue> <file> [--repo OWNER/NAME]
       industry-millwright mark <issue> +<word>|-<word> [--repo OWNER/NAME]
       industry-millwright open <title> <file> [--repo OWNER/NAME]
       industry-millwright close <issue> done|dropped [--repo OWNER/NAME]
       industry-millwright release --repo OWNER/NAME --mw-mem PATH <verb> <tracker> [args]
       industry-millwright industry status [industry]
       industry-millwright pseudonym <name...> | list
       industry-millwright audit-agent <clone> <brief-file>
  factory  one verb of the millwright's adapter against the factory
           scripts/factory loaded the settings of; `factory` alone prints
           its verbs, their lines and their exits
  overlap  each running cycle, ready issue and open pull request whose
           paths meet the paths the issue names (its `[paths: ...]`
           lists, else its backticked paths), one a line:
             running #<n> <shared paths>
             ready #<n> <shared paths>
             pull #<n> <shared paths>
  exit: 0 no overlap, 1 an overlap, 2 the adapter could not be read or the
        issue is not there, 3 the issue names no paths so nothing was compared,
        64 bad argument
  stuck    the factory's open pull requests that are stopped, one a line:
             stuck #<pr> issue=<n> cap=<cap> draft=<yes|no> checks=<checks> since=<ISO> for=<age> <title>
             left #<pr> <why its state was not read>
           cap, since and for are - when the adapter does not say. since is when
           {label::NEEDS_PERSON} last went on the issue. checks is ok,
           failing (a check failed or was cancelled), pending, none (no
           check on the head) or unreadable (the read failed, or a check
           ended in a word industry does not know), never a pass it did not
           read.
  titles   with the output of `tehas api --json` on standard input, gives
           each of the factory's pull requests the state label of its issue
           ({label::RUNNING}, {label::NEEDS_PERSON} or {label::AWAITING_MERGE}),
           takes the other two off, and takes an old WIP:/HALT:/STUCK: prefix
           off its title, as the operator, one a line:
             labelled #<pr> <label>   put on
             unlabelled #<pr> <label> taken off
             titled #<pr> <title>     an old prefix taken off
             failed #<pr> <why>       not written; the rest go on
             left #<pr> <why>         nothing written: the state was not read, or
                                      the title stays as the reason says
  exit: 0 read, 2 the adapter could not be read, 3 (titles) tehas api could
        not be read or is of another repository so nothing was written, 64 bad
        argument, 78 the login is not one
  stale    the stopped or questioned issues with no open pull request, and the
           factory's pull requests, that nobody but the --ignore logins has
           touched for H hours (1 to 720), oldest first, one a line:
             stale issue #<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> <title>
             stale pull #<n> issue=<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> draft=<yes|no> conflict=<yes|no|unknown> also=<n,...|-> closed=<yes|no|-> takeover=<yes|no> <title>
           mw=: an --ignore login's touch since the last other one, so it has
           acted already. conflict=unknown: the code host has not worked it
           out yet. also=: the other open pull requests that close the issue.
           closed=: whether that issue is closed, - when the pull request
           does not close it. takeover=yes: it conflicts at a head industry
           asked FACTORY to refresh, and the factory took or declined that
           ask H hours ago or more; no refresh is queued, no other pull
           request closes the issue and the issue is open. Industry asks
           only while the issue carries {label::AWAITING_MERGE} or
           {label::NEEDS_PERSON}, so one with neither is never
           takeover=yes. --industry-stdin reads the asks from `industry
           status --json` on standard input. Without it, or when it does
           not read, every pull request is takeover=no and standard error
           says why. An issue a run owns, or one whose last touch cannot be
           known, is left out.
  exit: 0 read, 2 the adapter could not be read or its answer lacks a list
        or a field asked for, so no line is printed, 64 bad argument, 78 a login
        or the hours are not one
  held     whether a person holds the issue: a hold comment with
           no {label::READY} added after it. When it is held, one line:
             held #<n> by=<login> <reason>
           A hold of somebody the factory takes no work from and who may
           not set labels does not count. MW_SETTINGS_DIR says whom it
           takes work from; without it every hold counts.
  exit: 0 held, 1 not held, 2 the adapter could not be read, the issue is
        not there or a hold's time does not read, 64 bad argument
  approvals  with the output of `industry-workshop queue <factory>` on
           standard input, the digest of the issues that wait for the
           owner's approval: the first 5 in the order the queue would start
           them, leaving out one closed or already labelled {label::READY} or
           {label::REFINE}, one a line, then the count:
             approve #<n> <url> <title>
             changed #<n> <url> <title>
             waiting <n> shown <k>
           changed: a digest listed it before and its body was edited since,
           so it is not asked for approval this time. FILE is the verb's own
           record of what it listed, read first and written after; a missing
           FILE is the first digest.
  exit: 0 read, 2 the adapter could not be read, 3 the queue on standard
        input did not read, 64 bad argument, 78 FILE does not read or could not
        be written
  mem      the millwright's memory, as `mw-mem` runs it after loading the
           factory's settings: every verb of mw-mem, with its arguments,
           output and exit codes (`industry-millwright mem` with no command
           lists them). MW_INDUSTRY and MW_FACTORY name the factory,
           MW_MEMORY the file ($HOME/.local/share/millwright/memory.db
           unset).
  exit: 0 done, 1 a failed query or no such row, 2 held (hold free), 64
        bad command, 78 a setting missing or malformed
  reserved  scripts/reserved: the issues the millwright leaves alone, from
           MW_RESERVED as scripts/mw-env.sh loaded it, and a person's hold
           as held reads it. `reserved` alone prints its own usage.
  exit: 0 done, reserved or held, 1 neither, 2 the hold was not read,
        64 bad usage, 78 MW_RESERVED or MW_REPO not set or malformed
  file-issue  for skills/millwright/scripts/file-issue, which loads the
           settings first: search, new, comment and visibility on the
           backlog (MW_BACKLOG, MW_COMPONENTS, MW_REPO, MW_FACTORY,
           MW_INDUSTRY). Its usage is the script's.
  exit: 0 done, 1 the code host could not be read, 3 an open backlog issue
        has the title, 64 bad usage, 65 the title, the body or the search
        words look like they hold a token or key, 76 not posted: the backlog
        is public beside a private repository, and what is printed is for the
        person, 77 new or comment from an audit's agent (MW_AUDIT set), 78 a setting missing or malformed, or
        the backlog is one of the components' repositories
  change   one line for one change, its head's checks read with it:
             state=<open|merged|closed> merged=<yes|no> draft=<yes|no> conflict=<yes|no|unknown> head=<commit> reviews=<approved|changes|commented|none> checks=<checks> <title>
           checks is ok, failing, pending, none or unreadable, as `stuck`
           says; a field whose own read failed prints unread, and the rest
           of the line prints. reviews is the latest word of each reviewer,
           folded to one.
  changes  the changes whose head is that branch, open, merged and closed,
           oldest filed first, one a line:
             #<n> state=<open|merged|closed> draft=<yes|no> <title>
  issue    one item, its state and its title:
             #<n> state=<open|closed> <title>
           with --body, its body alone. With --comments, its comments,
           oldest first, each as
             comment by=<login> at=<ISO>
           with its text under it, set in by two spaces; nothing when it has
           none, and past the newest 100 standard error says there are
           older. A change has no such read.
  branch   the commit a branch stands at, alone on a line; 1 when there
           is no such branch.
  epics    the open epics whose approve mark moved, one event a line,
           oldest epics first:
             #<n> approved by=<login> at=<ISO> <title>
             #<n> set back by=<login> at=<ISO> <title>
  list     the open items, oldest filed first, one a line:
             #<n> <marks|-> <title>
           marks are the item's mark words, comma joined, or - for none.
           --without drops the items carrying that mark's word.
  search   the open and closed items of one backlog whose title or text
           holds the words, one a line, in the site's order of relevance:
             #<n> state=<open|closed> <title>
           The backlog is the OWNER/NAME the call gives, not --repo or
           MW_REPO, for the case where the settings name no backlog; words
           that look like a token or key are refused.
  edit     replace an item's body with the file's, at the revision just
           read; prints the link.
  comment  one note, read from the file, on the item; prints the link.
  mark     put a word on an item (+word) or take it off (-word); a word
           no mark answers to is refused; prints nothing.
  open     file an item with that title and the file's text as its body;
           prints the link.
  close    close an item: done, or dropped when nothing will come of it;
           prints nothing.
  exit: 0 read or written, 1 a write failed or (branch) no such branch,
        2 a read not answered, 64 bad argument, 65 the text or the title
        looks like it holds a token or key, 76 not posted: the repository
        is public beside a private one, and what is printed is for the person
        to post, so it is not tried again, 77 a write from an audit's
        agent (MW_AUDIT set), 78 a setting missing or malformed, or the
        repository is not MW_REPO, MW_BACKLOG or one of MW_COMPONENTS
        (`search` names its backlog in its own arguments, which the
        settings need not name).
        None of the twelve merges, tags, releases or pushes.
  release  the release tracked in one issue, as scripts/release documents
           it: show, take, drop, tick and shipped. take, drop and shipped
           log what they did through `PATH act`, the mw-mem script.
  exit: 0 done (show: can be tagged), 1 show: parts still open, or a call
        to the adapter failed, 64 bad argument or a refused take, 76 not
        written: the repository is public, and the change is the person's
  industry  the industry sweep, as scripts/industry documents it: one line
           per factory of the industry, its reasons for a pass and why.
           MW_SCRIPTS_DIR names the skill's scripts folder, whose mw-env.sh
           loads each factory's settings.
  exit: 0 read a factory, 1 read none, 64 bad usage, 78 a setting missing
        or malformed, or a settings file that does not load
  pseudonym  scripts/pseudonym: a stable private pseudonym for a real name,
           and the table of them.
  exit: 0 printed, 64 no name given, 78 the salt or table cannot be made
  audit-agent  starts an audit's agent, MW_AUDIT_AGENT, in the audit's own
           clone, in a bubblewrap sandbox with no credential of the pass and
           MW_AUDIT=1 (`audit-agent` alone prints the details).
  exit: the agent's own; 64 bad usage, clone or brief, 78 MW_AUDIT_AGENT not
        set, MW_AUDIT_AGENT_KEEP or MW_AUDIT_AGENT_ENV refused, a descriptor
        left open or no sandbox, 127 the agent did not start");

/// A verb on one issue of one repository.
struct OneIssue {
    repo: String,
    issue: u64,
}

struct Factory {
    repo: String,
    login: String,
}

enum Verb {
    Overlap(OneIssue),
    Held(OneIssue),
    Stuck(Factory),
    Titles(Factory),
    Stale(Stale),
    Approvals(Approvals),
    Release(Release),
}

/// The tracker's verb and its arguments, as `scripts/release` takes them.
struct Release {
    repo: String,
    mem: std::path::PathBuf,
    args: Vec<String>,
}

struct Approvals {
    repo: String,
    record: std::path::PathBuf,
}

struct Stale {
    repo: String,
    login: String,
    hours: String,
    ignore: Vec<String>,
    /// The factory whose refresh asks `industry status --json` on standard
    /// input holds.
    industry: Option<String>,
}

fn parse(args: &[String]) -> Result<Verb, String> {
    let [verb, rest @ ..] = args else {
        return Err(USAGE.into());
    };
    if verb == "stale" {
        return parse_stale(rest);
    }
    if verb == "approvals" {
        return parse_approvals(rest);
    }
    if verb == "release" {
        return parse_release(rest);
    }
    if verb == "stuck" || verb == "titles" {
        return parse_factory(verb, rest);
    }
    if verb != "overlap" && verb != "held" {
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
    let (Some(repo), Some(issue)) = (repo, issue) else {
        return Err(USAGE.into());
    };
    Ok(if verb == "held" {
        Verb::Held(OneIssue { repo, issue })
    } else {
        Verb::Overlap(OneIssue { repo, issue })
    })
}

fn parse_factory(verb: &str, args: &[String]) -> Result<Verb, String> {
    let titles = verb == "titles";
    let (mut repo, mut login, mut stdin) = (None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" if repo.is_none() => {
                repo = Some(checked_repo(it.next().ok_or("--repo needs a value")?)?);
            }
            "--login" if login.is_none() => {
                login = Some(it.next().ok_or("--login needs a value")?.clone());
            }
            "--api-stdin" if titles => stdin = true,
            _ => return Err(USAGE.into()),
        }
    }
    let (Some(repo), Some(login), true) = (repo, login, stdin || !titles) else {
        return Err(USAGE.into());
    };
    let factory = Factory { repo, login };
    Ok(if titles {
        Verb::Titles(factory)
    } else {
        Verb::Stuck(factory)
    })
}

fn parse_stale(args: &[String]) -> Result<Verb, String> {
    let (mut repo, mut login, mut hours, mut ignore) = (None, None, None, Vec::new());
    let mut industry = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--repo" if repo.is_none() => repo = Some(checked_repo(&value()?)?),
            "--login" if login.is_none() => login = Some(value()?),
            "--hours" if hours.is_none() => hours = Some(value()?),
            "--ignore" => ignore.push(value()?),
            "--industry-stdin" if industry.is_none() => industry = Some(value()?),
            _ => return Err(USAGE.into()),
        }
    }
    let (Some(repo), Some(login), Some(hours)) = (repo, login, hours) else {
        return Err(USAGE.into());
    };
    Ok(Verb::Stale(Stale {
        repo,
        login,
        hours,
        ignore,
        industry,
    }))
}

fn parse_approvals(args: &[String]) -> Result<Verb, String> {
    let (mut repo, mut record) = (None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--repo" if repo.is_none() => repo = Some(checked_repo(&value()?)?),
            "--record" if record.is_none() => {
                record = Some(value()?).filter(|r| !r.is_empty());
            }
            _ => return Err(USAGE.into()),
        }
    }
    let (Some(repo), Some(record)) = (repo, record) else {
        return Err(USAGE.into());
    };
    Ok(Verb::Approvals(Approvals {
        repo,
        record: record.into(),
    }))
}

fn parse_release(args: &[String]) -> Result<Verb, String> {
    let [r, repo, m, mem, args @ ..] = args else {
        return Err(USAGE.into());
    };
    if r != "--repo" || m != "--mw-mem" || mem.is_empty() {
        return Err(USAGE.into());
    }
    Ok(Verb::Release(Release {
        repo: checked_repo(repo)?,
        mem: mem.into(),
        args: args.to_vec(),
    }))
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
    // The test host names the rows file with the hidden argument; the sites
    // open there, over that file's folder, before any verb reads a setting.
    // The cutter is the seam's, the one every program that reads a rows
    // file cuts with.
    let (args, rows) = match port_site::sites::adapter_rows(std::env::args().skip(1)) {
        Ok(got) => got,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return ExitCode::from(64);
        }
    };
    millwright::set_adapter_rows(rows);
    // The whole environment through the one reader before any verb runs: a
    // millwright setting that is not UTF-8 stops every verb here with 78,
    // naming it and never printing its value, before a parse or a read
    // (IND-G10 A7, #2013). The pairs it keeps are the verbs' settings map,
    // the factory's among them: a getter reads the map, never the
    // environment again, so the scan runs once per process (#2131).
    let env: HashMap<String, String> = match millwright::process_vars() {
        Ok(vars) => vars.into_iter().collect(),
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(78);
        }
    };
    if args.first().is_some_and(|a| a == "factory") {
        return match factory_run(&args[1..], &Env::of(env.clone())) {
            Next::Exit(code) => ExitCode::from(code),
            Next::Verb { args, stdin } => dispatch(&args, stdin, env),
        };
    }
    dispatch(&args, None, env)
}

/// One of the verbs, with `stdin` as the input of one that reads it, where
/// given, and standard input otherwise, over the settings map `main` read.
fn dispatch(args: &[String], stdin: Option<String>, env: HashMap<String, String>) -> ExitCode {
    // The one getter of the scan's pairs: every read of a setting, the
    // operator's API root among them, goes through it.
    let get = |k: &str| env.get(k).cloned();
    // The hold `held` prints, for `reserved` and the sweep: read as the
    // operator, on the row's site.
    let held_line = |repo: &str, issue: u64, dir: Option<&std::path::Path>| {
        let found = millwright::read_hold(repo, issue, dir)?;
        Ok(found.map(|h| hold_line(issue, &h)))
    };
    // Their own usage and exit codes, the scripts': their settings come from
    // the environment `mw-env.sh` left, not from flags.
    match args.split_first().map(|(v, r)| (v.as_str(), r)) {
        Some(("mem", rest)) => return mem_verb(rest, &get),
        // Of `industry workshop create` alone, so in no usage.
        Some(("memory-part", rest)) => return memory_part(rest),
        Some(("reserved", rest)) => {
            return ExitCode::from(reserved_run(rest, &get, &held_line));
        }
        Some(("file-issue", rest)) => return file_issue_verb(rest, &get),
        Some(("industry", rest)) => {
            return ExitCode::from(sweep_run(rest, &env, &held_line));
        }
        Some(("audit-agent", rest)) => {
            return ExitCode::from(millwright::audit_agent_run(rest, get));
        }
        Some(("pseudonym", rest)) => {
            let places = PseudonymPlaces::read(get);
            return ExitCode::from(pseudonym_run(rest, &places));
        }
        Some((
            v @ ("change" | "changes" | "issue" | "branch" | "epics" | "list" | "search" | "edit"
            | "comment" | "mark" | "open" | "close"),
            rest,
        )) => {
            return item_verb(v, rest, &get);
        }
        _ => {}
    }
    match parse(args) {
        Ok(Verb::Overlap(o)) => overlap_verb(&o),
        Ok(Verb::Held(o)) => held_verb(
            &o,
            get("MW_SETTINGS_DIR").as_deref().map(std::path::Path::new),
        ),
        Ok(Verb::Stuck(f)) => stuck_verb(&f),
        Ok(Verb::Titles(f)) => titles_verb(&f, stdin),
        Ok(Verb::Stale(s)) => stale_verb(&s, stdin),
        Ok(Verb::Approvals(a)) => approvals_verb(&a),
        Ok(Verb::Release(r)) => release_verb(&r),
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            ExitCode::from(64)
        }
    }
}

/// The operator's sites: the rows file's, opened when a verb first
/// reaches the code host.
fn operator() -> millwright::Operator {
    millwright::Operator::default()
}

/// Settings first, so a missing or malformed one stops the verb before the
/// memory is opened (rule 2); then the verb, whose arguments are all checked
/// before it writes.
fn mem_verb(args: &[String], get: &impl Fn(&str) -> Option<String>) -> ExitCode {
    let operator = operator();
    let subjects = mem::SiteSubjects::new(tehas_ports::Actor::Operator, move |repo| {
        operator.site(repo)
    });
    let done = mem::Settings::read(get)
        .and_then(|s| mem::run(args, &s, &subjects, &mut std::io::stderr()));
    match done {
        Ok(out) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Err(stop) => {
            print!("{}", stop.out);
            if !stop.why.is_empty() {
                eprintln!("{}", stop.why);
            }
            ExitCode::from(stop.code)
        }
    }
}

/// One factory's part of a memory that several wrote, given on standard
/// output or taken from standard input.
fn memory_part(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["give", factory, from, scratch] => {
            let (from, scratch) = (from.as_ref(), scratch.as_ref());
            mem::give_part(from, scratch, factory, &mut std::io::stdout().lock())
        }
        ["holds", at] => mem::standing_holds(at.as_ref()).map(|holds| print!("{holds}")),
        ["take", factory, to] => mem::take_part(to.as_ref(), factory, &mut std::io::stdin().lock()),
        _ => Err(mem::Stop::usage()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(stop) => {
            eprintln!("industry-millwright: memory-part: {}", stop.why);
            ExitCode::from(stop.code)
        }
    }
}

/// The settings come first, so a missing one stops even a malformed call
/// before anything is read (rule 2), as the script did.
fn file_issue_verb(args: &[String], get: &impl Fn(&str) -> Option<String>) -> ExitCode {
    let settings = match FileIssueSettings::read(get) {
        Ok(s) => s,
        Err(why) => {
            eprintln!("millwright: {why}");
            return ExitCode::from(SETTINGS);
        }
    };
    let Some(verb) = millwright::parse(args) else {
        eprintln!("{}", millwright::USAGE);
        return ExitCode::from(BAD_USAGE);
    };
    if let Some(why) = refused_in_audit(&verb, get) {
        eprintln!("{why}");
        return ExitCode::from(IN_AUDIT);
    }
    if let Some(notice) = settings.left_out_notice() {
        eprintln!("millwright: {notice}");
    }
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("millwright: {e}");
            return ExitCode::from(ADAPTER_FAILED);
        }
    };
    let code = rt.block_on(file_issue_run(
        &verb,
        &settings,
        &operator(),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    ));
    ExitCode::from(code)
}

/// The settings come first, so a missing or malformed one stops even a
/// malformed call before anything is read (rule 2); then the verb's own
/// arguments; then the audit's refusal, before a site is opened; then the
/// repository: a name the settings do not give is a malformed setting,
/// answered 78 like the rest of them. A site that cannot be opened fails
/// a write as a failed write and a read as a failed read.
fn item_verb(verb: &str, args: &[String], get: &impl Fn(&str) -> Option<String>) -> ExitCode {
    let settings = match ItemSettings::read(get) {
        Ok(s) => s,
        Err(why) => {
            eprintln!("millwright: {why}");
            return ExitCode::from(SETTINGS);
        }
    };
    let call = match item_parse(verb, args) {
        Ok(call) => call,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return ExitCode::from(BAD_USAGE);
        }
    };
    if let Some(why) = item_refused_in_audit(&call.verb, get) {
        eprintln!("{why}");
        return ExitCode::from(IN_AUDIT);
    }
    // `search` acts on the backlog its own arguments name, which the
    // settings need not; every other verb is held to the three.
    let (repo, held_to_settings) = call.target(&settings.repo);
    if held_to_settings && !settings.allows(&repo) {
        eprintln!(
            "millwright: {repo}: not MW_REPO, MW_BACKLOG or one of MW_COMPONENTS: the verbs act only on the millwright's own repositories"
        );
        return ExitCode::from(SETTINGS);
    }
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("millwright: {e}");
            return ExitCode::from(WRITE_FAILED);
        }
    };
    let site = match operator().site(&repo) {
        Ok(site) => site,
        Err(why) => {
            eprintln!("industry-millwright: {repo}: {why}");
            // A write that never reached the code host is a failed write;
            // a read that was not answered is 2, as the read verbs say it.
            return ExitCode::from(if call.verb.writes() {
                WRITE_FAILED
            } else {
                NOT_READ
            });
        }
    };
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    ExitCode::from(rt.block_on(item_run(&call.verb, &repo, &site, &mut out, &mut err)))
}

/// A malformed setting stops a verb before it reads anything (rule 2).
fn login_ok(f: &Factory) -> Result<(), ExitCode> {
    if is_login(&f.login) {
        return Ok(());
    }
    eprintln!(
        "industry-millwright: the factory's login is <name> or <slug>[bot], not {:?}",
        f.login
    );
    Err(ExitCode::from(78))
}

/// A read GitHub refused, or whose answer did not read: one line naming the
/// repository, the verb and why, and exit 2. Each of these verbs prints
/// nothing when it finds nothing, so a caller must never take this for that.
fn not_read(repo: &str, verb: &str, why: &str) -> ExitCode {
    eprintln!("industry-millwright: {repo}: {verb}: the adapter was not read: {why}");
    ExitCode::from(2)
}

fn stuck_verb(f: &Factory) -> ExitCode {
    if let Err(code) = login_ok(f) {
        return code;
    }
    on_operator(&f.repo, "stuck", |site, said| async move {
        stuck_of(&site, &said, &f.login, now()).await
    })
}

/// One verb's passes over the operator's site of `repo`, on a runtime of
/// its own: its lines printed, or why it read nothing and exit 2. What its
/// handles met is said once on stderr either way.
fn on_operator<F, Fut>(repo: &str, verb: &str, run: F) -> ExitCode
where
    F: FnOnce(std::sync::Arc<dyn tehas_ports::Site>, std::rc::Rc<millwright::Said>) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<String>, String>>,
{
    let rt = match millwright::site_runtime() {
        Ok(rt) => rt,
        Err(why) => return not_read(repo, verb, &why),
    };
    let said = std::rc::Rc::new(millwright::Said::default());
    let done = rt.block_on(async {
        let site = operator().site(repo)?;
        run(site, std::rc::Rc::clone(&said)).await
    });
    millwright::say_once(repo, &said);
    match done {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(why) => not_read(repo, verb, &why),
    }
}

/// The memory script, run as `mw-mem act <n> <kind> <note>`. What it prints
/// on stdout is its record's id, not the verb's; its stderr is the caller's.
struct MwMem(std::path::PathBuf);

impl Memory for MwMem {
    fn act(&self, n: u64, kind: &str, note: &str) {
        let mut cmd = std::process::Command::new(&self.0);
        cmd.args(["act", &n.to_string(), kind, note]);
        let bound = std::time::Duration::from_secs(60);
        let stderr = match bounded::run(
            "mw-mem act",
            &mut cmd,
            None,
            bound,
            bounded::Kill::Group,
            bounded::Out::Capture(1 << 20),
        ) {
            Ok(ran) => ran.stderr,
            Err(f) => {
                eprintln!("millwright: {}", f.why);
                f.stderr
            }
        };
        let _ = std::io::Write::write_all(&mut std::io::stderr(), &stderr);
    }
}

/// The release tracker reads and writes as the operator, on the
/// repository's row site (I4 slice 15), made when the verb first reaches
/// the code host.
fn release_verb(r: &Release) -> ExitCode {
    let operator = operator();
    let repo = r.repo.clone();
    let gh = Tracker::new(tehas_ports::Actor::Operator, move || operator.site(&repo));
    let now = now();
    let today = chrono::DateTime::from_timestamp(now, 0)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    let mut io = Io {
        out: &mut out,
        err: &mut err,
        today,
        now,
    };
    ExitCode::from(release_run(&r.args, &gh, &MwMem(r.mem.clone()), &mut io))
}

fn stale_verb(s: &Stale, stdin: Option<String>) -> ExitCode {
    // A malformed setting stops the verb before it reads anything (rule 2).
    let hours = match hours(&s.hours) {
        Ok(h) => h,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return ExitCode::from(78);
        }
    };
    for l in std::iter::once(&s.login).chain(&s.ignore) {
        if !is_login(l) {
            eprintln!("industry-millwright: a login is <name> or <slug>[bot], not {l:?}");
            return ExitCode::from(78);
        }
    }
    // No ask read is no takeover: said once, and the rest is read as ever.
    let asks = match &s.industry {
        None => Err("no --industry-stdin".to_owned()),
        Some(factory) => match stdin {
            Some(text) => asks(&text, factory),
            None => {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                    .map_err(|e| e.to_string())
                    .and_then(|_| asks(&text, factory))
            }
        },
    };
    let asks = asks.unwrap_or_else(|why| {
        eprintln!(
            "industry-millwright: refresh asks not read: {why}; takeover=no on every pull request"
        );
        Vec::new()
    });
    on_operator(&s.repo, "stale", |site, said| async move {
        let (items, ignore) = stale_read(&site, &said, &s.login, &s.ignore).await?;
        Ok(stale(&items, &asks, &ignore, hours, now()))
    })
}

fn approvals_verb(a: &Approvals) -> ExitCode {
    let shown = a.record.display();
    let record_failed = |why: &str| {
        eprintln!("industry-millwright: approvals: {shown}: {why}");
        ExitCode::from(78)
    };
    // Read before the queue: a record that does not read stops the verb
    // before anything else is read.
    let record = match std::fs::read_to_string(&a.record) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return record_failed(&e.to_string()),
    };
    let mut queue = String::new();
    let got = std::io::stdin()
        .read_to_string(&mut queue)
        .map_err(|e| Stop::Queue(e.to_string()))
        .and_then(|_| verb(&record, &queue, |numbers| read_waiting(&a.repo, numbers)));
    match got {
        Ok(done) => {
            if let Err(why) = write_record(&a.record, &done.record) {
                return record_failed(&why);
            }
            for line in done.lines {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(Stop::Record(why)) => record_failed(&why),
        Err(Stop::Queue(why)) => {
            eprintln!("industry-millwright: approvals: the queue did not read: {why}");
            ExitCode::from(3)
        }
        Err(Stop::NotRead(why)) => not_read(&a.repo, "approvals", &why),
    }
}

/// The waiting issues `numbers` of `repo`, read as the operator; what the
/// read met is said once.
fn read_waiting(repo: &str, numbers: &[u64]) -> Result<Vec<Waiting>, String> {
    let rt = millwright::site_runtime()?;
    let said = millwright::Said::default();
    let got = rt.block_on(async {
        let site = operator().site(repo)?;
        approvals_read(&site, &said, numbers).await
    });
    millwright::say_once(repo, &said);
    got
}

/// Replaces `path` whole, through a file beside it, so a reader never sees
/// half a record.
fn write_record(path: &std::path::Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    settings::write_atomic(path, text.as_bytes(), 0o666).map_err(|e| e.to_string())
}

fn titles_verb(f: &Factory, stdin: Option<String>) -> ExitCode {
    if let Err(code) = login_ok(f) {
        return code;
    }
    let mut api = String::new();
    let read = match stdin {
        Some(given) => {
            api = given;
            Ok(0)
        }
        None => std::io::stdin().read_to_string(&mut api),
    };
    if let Err(why) = read
        .map_err(|e| e.to_string())
        .and_then(|_| api_of(&api, &f.repo))
    {
        eprintln!("industry-millwright: no title written: {why}");
        return ExitCode::from(3);
    }
    on_operator(&f.repo, "titles", |site, said| async move {
        let found = factorys(&site, &said, &f.login).await?;
        Ok(keep(&site, &said, &found).await)
    })
}

fn held_verb(o: &OneIssue, dir: Option<&std::path::Path>) -> ExitCode {
    let found = millwright::read_hold(&o.repo, o.issue, dir);
    match found {
        Ok(Some(h)) => {
            println!("{}", hold_line(o.issue, &h));
            ExitCode::SUCCESS
        }
        Ok(None) => ExitCode::from(1),
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            ExitCode::from(2)
        }
    }
}

/// The line of issue `issue` of `repo`, read as the operator; what the
/// read met is said once.
fn read_line(repo: &str, issue: u64) -> Result<Line, String> {
    let rt = millwright::site_runtime()?;
    let said = millwright::Said::default();
    let got = rt.block_on(async {
        let site = operator().site(repo)?;
        overlap_line(&site, &said, issue).await
    });
    millwright::say_once(repo, &said);
    got
}

fn overlap_verb(o: &OneIssue) -> ExitCode {
    let line = match read_line(&o.repo, o.issue) {
        Ok(l) => l,
        Err(why) => return not_read(&o.repo, "overlap", &why),
    };
    let found = overlap(o.issue, &line);
    let code = exit(&line, &found);
    if code == 3 {
        eprintln!(
            "industry-millwright: #{} names no paths in backticks; nothing compared",
            o.issue
        );
    }
    for f in &found {
        println!("{}", f.line());
    }
    ExitCode::from(code)
}
