//! `industry-millwright`: the millwright skill's verbs that hold logic, for
//! its scripts. The verbs reach GitHub through tehas's ports as the
//! operator, the login `gh` has (`millwright::OPERATOR`, on
//! `millwright::Operator`'s sites): `gh auth token` gives the token, asked
//! once, and `MW_GITHUB_API` may point them at a test's stand-in. `held`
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

use std::io::Read;
use std::process::ExitCode;

use millwright::approvals;
use millwright::factory;
use millwright::file_issue;
use millwright::hold;
use millwright::mem;
use millwright::overlap;
use millwright::pseudonym;
use millwright::pulls;
use millwright::release;
use millwright::reserved;
use millwright::stale;
use millwright::sweep;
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
  exit: 0 no overlap, 1 an overlap, 2 GitHub could not be read or the issue
        is not there, 3 the issue names no paths so nothing was compared,
        64 bad argument
  stuck    the factory's open pull requests that are stopped, one a line:
             stuck #<pr> issue=<n> cap=<cap> draft=<yes|no> checks=<checks> since=<ISO> for=<age> <title>
             left #<pr> <why its state was not read>
           cap, since and for are - when GitHub does not say. since is when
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
             left #<pr> <why>         the state was not read, nothing written
  exit: 0 read, 2 GitHub could not be read, 3 (titles) tehas api could not
        be read or is of another repository so nothing was written, 64 bad
        argument, 78 the login is not one
  stale    the stopped or questioned issues with no open pull request, and the
           factory's pull requests, that nobody but the --ignore logins has
           touched for H hours (1 to 720), oldest first, one a line:
             stale issue #<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> <title>
             stale pull #<n> issue=<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> draft=<yes|no> conflict=<yes|no|unknown> also=<n,...|-> closed=<yes|no|-> takeover=<yes|no> <title>
           mw=: an --ignore login's touch since the last other one, so it has
           acted already. conflict=unknown: GitHub has not worked it out
           yet. also=: the other open pull requests that close the issue.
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
  exit: 0 read, 2 GitHub could not be read or its answer lacks a list or a
        field asked for, so no line is printed, 64 bad argument, 78 a login
        or the hours are not one
  held     whether a person holds the issue on GitHub: a hold comment with
           no {label::READY} added after it. When it is held, one line:
             held #<n> by=<login> <reason>
  exit: 0 held, 1 not held, 2 GitHub could not be read, the issue is not
        there or a hold's time does not read, 64 bad argument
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
  exit: 0 read, 2 GitHub could not be read, 3 the queue on standard input
        did not read, 64 bad argument, 78 FILE does not read or could not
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
  exit: 0 done, 1 GitHub failed, 3 an open backlog issue has the title, 64 bad
        usage, 65 the body looks like it holds a token, 77 new or comment
        from an audit's agent (MW_AUDIT set), 78 a setting missing
        or malformed, or the backlog is one of the components' repositories
  release  the release tracked in one issue, as scripts/release documents
           it: show, take, drop, tick and shipped. take, drop and shipped
           log what they did through `PATH act`, the mw-mem script.
  exit: 0 done (show: can be tagged), 1 show: parts still open, or a GitHub
        call failed, 64 bad argument or a refused take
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "factory") {
        let env = match factory::Env::from_process() {
            Ok(env) => env,
            Err(why) => {
                eprintln!("{why}");
                return ExitCode::from(78);
            }
        };
        return match factory::run(&args[1..], &env) {
            factory::Next::Exit(code) => ExitCode::from(code),
            factory::Next::Verb { args, stdin } => dispatch(&args, stdin),
        };
    }
    dispatch(&args, None)
}

/// One of the verbs, with `stdin` as the input of one that reads it, where
/// given, and standard input otherwise.
fn dispatch(args: &[String], stdin: Option<String>) -> ExitCode {
    // The whole environment through the one reader before a verb runs: a
    // millwright setting that is not UTF-8 stops every verb here with 78,
    // naming it and never printing its value, before a parse or a read
    // (IND-G10 A7, #2013).
    if let Err(why) = millwright::process_vars() {
        eprintln!("{why}");
        return ExitCode::from(78);
    }
    // Their own usage and exit codes, the scripts': their settings come from
    // the environment `mw-env.sh` left, not from flags.
    match args.split_first().map(|(v, r)| (v.as_str(), r)) {
        Some(("mem", rest)) => return mem_verb(rest),
        Some(("reserved", rest)) => {
            return ExitCode::from(reserved::run(rest, &|k| millwright::setting(k), &held_line));
        }
        Some(("file-issue", rest)) => return file_issue_verb(rest),
        Some(("industry", rest)) => {
            let env = match millwright::process_vars() {
                Ok(env) => env.into_iter().collect(),
                Err(why) => {
                    eprintln!("{why}");
                    return ExitCode::from(78);
                }
            };
            return ExitCode::from(sweep::run(rest, &env, &held_line));
        }
        Some(("audit-agent", rest)) => {
            return ExitCode::from(millwright::audit_agent::run(rest, |k| {
                millwright::setting(k)
            }));
        }
        Some(("pseudonym", rest)) => {
            let places = pseudonym::Places::read(|k| millwright::setting(k));
            return ExitCode::from(pseudonym::run(rest, &places));
        }
        _ => {}
    }
    match parse(args) {
        Ok(Verb::Overlap(o)) => overlap_verb(&o),
        Ok(Verb::Held(o)) => held_verb(&o),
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

/// Settings first, so a missing or malformed one stops the verb before the
/// memory is opened (rule 2); then the verb, whose arguments are all checked
/// before it writes.
fn mem_verb(args: &[String]) -> ExitCode {
    let operator = millwright::Operator::default();
    let subjects = mem::subject::SiteSubjects::new(tehas_ports::Actor::Operator, move |repo| {
        operator.site(repo)
    });
    let done = mem::Settings::read(|k| millwright::setting(k))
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

/// The settings come first, so a missing one stops even a malformed call
/// before anything is read (rule 2), as the script did.
fn file_issue_verb(args: &[String]) -> ExitCode {
    let settings = match file_issue::Settings::read(|k| millwright::setting(k)) {
        Ok(s) => s,
        Err(why) => {
            eprintln!("millwright: {why}");
            return ExitCode::from(file_issue::SETTINGS);
        }
    };
    let Some(verb) = file_issue::parse(args) else {
        eprintln!("{}", file_issue::USAGE);
        return ExitCode::from(file_issue::BAD_USAGE);
    };
    if let Some(why) = file_issue::refused_in_audit(&verb, |k| millwright::setting(k)) {
        eprintln!("{why}");
        return ExitCode::from(file_issue::IN_AUDIT);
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
            return ExitCode::from(file_issue::GH_FAILED);
        }
    };
    let code = rt.block_on(file_issue::run(
        &verb,
        &settings,
        &millwright::Operator::default(),
        &mut std::io::stdout(),
        &mut std::io::stderr(),
    ));
    ExitCode::from(code)
}

/// A malformed setting stops a verb before it reads anything (rule 2).
fn login_ok(f: &Factory) -> Result<(), ExitCode> {
    if pulls::is_login(&f.login) {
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
    eprintln!("industry-millwright: {repo}: {verb}: GitHub not read: {why}");
    ExitCode::from(2)
}

fn stuck_verb(f: &Factory) -> ExitCode {
    if let Err(code) = login_ok(f) {
        return code;
    }
    on_operator(&f.repo, "stuck", |site, said| async move {
        let found = pulls::factorys(&site, &said, &f.login).await?;
        Ok(pulls::stuck(&site, &said, &found, now()).await)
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
        let site = millwright::Operator::default().site(repo)?;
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

impl release::Memory for MwMem {
    fn act(&self, n: u64, kind: &str, note: &str) {
        let mut cmd = std::process::Command::new(&self.0);
        cmd.args(["act", &n.to_string(), kind, note]);
        let bound = std::time::Duration::from_secs(60);
        let stderr = match millwright::bounded::run(
            "mw-mem act",
            &mut cmd,
            None,
            bound,
            millwright::bounded::Kill::Group,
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

/// The release tracker reads and writes as the operator's own `gh` login,
/// on the repository's site (I4 slice 15), made when the verb first reaches
/// GitHub.
fn release_verb(r: &Release) -> ExitCode {
    let operator = millwright::Operator::default();
    let repo = r.repo.clone();
    let gh = release::Tracker::new(tehas_ports::Actor::Operator, move || operator.site(&repo));
    let now = now();
    let today = chrono::DateTime::from_timestamp(now, 0)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default();
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    let mut io = release::Io {
        out: &mut out,
        err: &mut err,
        today,
        now,
    };
    ExitCode::from(release::run(&r.args, &gh, &MwMem(r.mem.clone()), &mut io))
}

fn stale_verb(s: &Stale, stdin: Option<String>) -> ExitCode {
    // A malformed setting stops the verb before it reads anything (rule 2).
    let hours = match stale::hours(&s.hours) {
        Ok(h) => h,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return ExitCode::from(78);
        }
    };
    for l in std::iter::once(&s.login).chain(&s.ignore) {
        if !pulls::is_login(l) {
            eprintln!("industry-millwright: a login is <name> or <slug>[bot], not {l:?}");
            return ExitCode::from(78);
        }
    }
    // No ask read is no takeover: said once, and the rest is read as ever.
    let asks = match &s.industry {
        None => Err("no --industry-stdin".to_owned()),
        Some(factory) => match stdin {
            Some(text) => stale::asks(&text, factory),
            None => {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                    .map_err(|e| e.to_string())
                    .and_then(|_| stale::asks(&text, factory))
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
        let (items, ignore) = stale::read(&site, &said, &s.login, &s.ignore).await?;
        Ok(stale::stale(&items, &asks, &ignore, hours, now()))
    })
}

/// The queue's order and view out of `industry-workshop queue`'s answer.
fn queue_of(text: &str) -> Result<(queue::Order, queue::View), String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let order = serde_json::from_value(v["order"].clone()).map_err(|e| format!("order: {e}"))?;
    // Null before the workshop's first read of GitHub: nothing is known yet,
    // which is not the same as nothing waiting.
    let view = serde_json::from_value(v["view"].clone()).map_err(|e| format!("view: {e}"))?;
    Ok((order, view))
}

fn approvals_verb(a: &Approvals) -> ExitCode {
    let shown = a.record.display();
    // A record that does not read stops the verb before it reads anything:
    // asking without it would ask again for a body that changed (rule 2).
    let asked = match std::fs::read_to_string(&a.record) {
        Ok(text) => approvals::parse_record(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
    };
    let asked = match asked {
        Ok(r) => r,
        Err(why) => {
            eprintln!("industry-millwright: approvals: {shown}: {why}");
            return ExitCode::from(78);
        }
    };
    let mut input = String::new();
    let read = std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|e| e.to_string())
        .and_then(|_| queue_of(&input));
    let (order, view) = match read {
        Ok(q) => q,
        Err(why) => {
            eprintln!("industry-millwright: approvals: the queue did not read: {why}");
            return ExitCode::from(3);
        }
    };
    let awaiting = queue::awaiting(&order, &view);
    let (read, unread) = approvals::split(&awaiting);
    let numbers = read.to_vec();
    let waiting = if numbers.is_empty() {
        Ok(Vec::new())
    } else {
        read_waiting(&a.repo, &numbers)
    };
    let waiting = match waiting {
        Ok(w) => w,
        Err(why) => return not_read(&a.repo, "approvals", &why),
    };
    let digest = approvals::digest(&waiting, unread, &asked);
    // Written before anything is printed: a digest the record does not hold
    // would be asked again as if new.
    if let Err(why) = write_record(&a.record, &digest.record_text()) {
        eprintln!("industry-millwright: approvals: {shown}: {why}");
        return ExitCode::from(78);
    }
    for line in digest.lines() {
        println!("{line}");
    }
    ExitCode::SUCCESS
}

/// The waiting issues `numbers` of `repo`, read as the operator; what the
/// read met is said once.
fn read_waiting(repo: &str, numbers: &[u64]) -> Result<Vec<approvals::Waiting>, String> {
    let rt = millwright::site_runtime()?;
    let said = millwright::Said::default();
    let got = rt.block_on(async {
        let site = millwright::Operator::default().site(repo)?;
        approvals::read(&site, &said, numbers).await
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
        .and_then(|_| pulls::api_of(&api, &f.repo))
    {
        eprintln!("industry-millwright: no title written: {why}");
        return ExitCode::from(3);
    }
    on_operator(&f.repo, "titles", |site, said| async move {
        let found = pulls::factorys(&site, &said, &f.login).await?;
        Ok(pulls::keep(&site, &said, &found).await)
    })
}

/// The hold `held` prints, for `reserved`.
fn held_line(repo: &str, issue: u64) -> Result<Option<String>, String> {
    let hold = millwright::read_hold(repo, issue)?;
    Ok(hold.map(|h| hold::line(issue, &h)))
}

fn held_verb(o: &OneIssue) -> ExitCode {
    let found = millwright::read_hold(&o.repo, o.issue);
    match found {
        Ok(Some(h)) => {
            println!("{}", hold::line(o.issue, &h));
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
fn read_line(repo: &str, issue: u64) -> Result<overlap::Line, String> {
    let rt = millwright::site_runtime()?;
    let said = millwright::Said::default();
    let got = rt.block_on(async {
        let site = millwright::Operator::default().site(repo)?;
        overlap::line(&site, &said, issue).await
    });
    millwright::say_once(repo, &said);
    got
}

fn overlap_verb(o: &OneIssue) -> ExitCode {
    let line = match read_line(&o.repo, o.issue) {
        Ok(l) => l,
        Err(why) => return not_read(&o.repo, "overlap", &why),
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
