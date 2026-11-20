//! A release of the factory's product, tracked in one issue: what is in it,
//! where each part stands, and what would ship without being on it.
//!
//! The tracking issue is the record. Its `## Parts` section lists what is in
//! the release, one `- [ ] ... #N` line each; its `## Moved out` section
//! lists what was taken out, `- #N: reason`. `take` and `drop` edit only
//! those two sections and log the change in the memory, so the target moves
//! only that way. The body rules are pure functions here; [`run`] reads and
//! writes GitHub through a [`Tracker`].

use std::io::Write;

use queue::ticket::label;
use serde_json::Value;

pub const USAGE: &str = "Usage: MW_FACTORY=<name> release <verb> [args]
  show <tracker> [--since <tag>]
                 each part's state, then the pull requests merged since the
                 last release (or <tag>) that no part covers, and whether
                 the release can be tagged
  take <tracker> <n> <reason> [--epic]
                 put issue n in the release; an epic only with --epic, and
                 never into a patch
  drop <tracker> <n> <reason>
                 move part n out of the release, with the reason
  tick <tracker> check the box of every part that is done
  shipped <tracker> <tag> <next-version>
                 after tagging what is on the default branch: the parts that
                 are done move to \"## Shipped in <tag>\", and the tracker is
                 renamed to <next-version> for the parts still open
  tag [<tag>] [--stuck-after <minutes>]
                 the tag (the newest when none is named) and its release:
                 published, pending while the release workflow may still run,
                 stuck once the tag is older than the minutes (default 60)
                 with no release, or not read; exit 0 published or pending,
                 1 stuck, 2 not read
The release's kind comes from the tracker's title: \"v1.2.3\" with a patch";

/// How long a tag may wait for its release before the wait is a finding.
/// The release workflow takes minutes; an hour is far past it, and the line
/// says the bound, so a report can name it.
pub const STUCK_AFTER_MINUTES: u64 = 60;

/// A tag and its release, as GitHub has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagFacts {
    pub name: String,
    /// When the tag was made, in seconds since the epoch: the tagger's date
    /// of an annotated tag, or its commit's date of a lightweight one.
    pub tagged_at: i64,
    /// Whether `tagged_at` is the commit's date, which may be far older
    /// than the tag.
    pub lightweight: bool,
    pub release: Option<Published>,
}

/// The release of a tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    /// When it was published, as GitHub wrote it; none for a draft.
    pub at: Option<String>,
}

/// What a pass reads of a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagState {
    Published,
    /// No release yet, and the tag is younger than the bound.
    Pending,
    /// No release, and the tag is older than the bound.
    Stuck,
    /// GitHub could not be read: neither of the two above.
    NotRead,
}

impl TagState {
    pub fn exit(self) -> u8 {
        match self {
            TagState::Published | TagState::Pending => 0,
            TagState::Stuck => 1,
            TagState::NotRead => 2,
        }
    }
}

/// The line for a tag read at `now` (seconds since the epoch), and its
/// state. A failed read is its own state, never a pending or a stuck one.
pub fn tag_reading(
    read: &Result<TagFacts, String>,
    now: i64,
    stuck_after_minutes: u64,
) -> (TagState, String) {
    let t = match read {
        Ok(t) => t,
        Err(why) => return (TagState::NotRead, format!("not-read {why}")),
    };
    if let Some(Published { at: Some(at) }) = &t.release {
        return (TagState::Published, format!("published {} at {at}", t.name));
    }
    let minutes = u64::try_from(now.saturating_sub(t.tagged_at) / 60).unwrap_or(0);
    let draft = if t.release.is_some() {
        ", a draft is there"
    } else {
        ""
    };
    let since = if t.lightweight {
        "its commit is"
    } else {
        "tagged"
    };
    let state = if minutes >= stuck_after_minutes {
        TagState::Stuck
    } else {
        TagState::Pending
    };
    let word = if state == TagState::Stuck {
        "stuck"
    } else {
        "pending"
    };
    (
        state,
        format!(
            "{word} {}: {since} {minutes} min old, no release yet{draft} (stuck after {stuck_after_minutes} min)",
            t.name
        ),
    )
}

/// Bad usage or a refused take: the script's 64.
pub const USAGE_EXIT: u8 = 64;

const PARTS: &str = "## Parts";
const MOVED: &str = "## Moved out";

/// The most parts read from one tracker.
const MAX_PARTS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Patch,
    Minor,
    Major,
    None,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Patch => "patch",
            Kind::Minor => "minor",
            Kind::Major => "major",
            Kind::None => "none",
        }
    }

    /// A major, or a tracker with no version, is the owner's to fill.
    fn owners(self) -> bool {
        matches!(self, Kind::Major | Kind::None)
    }
}

/// The digits at the start of `s`.
fn digits(s: &str) -> &str {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    &s[..end]
}

/// `vX.Y.Z` at the start of `s`, as its three numbers' text.
fn version_at(s: &str) -> Option<(&str, &str, &str, usize)> {
    let rest = s.strip_prefix('v')?;
    let ma = digits(rest);
    let rest = rest[ma.len()..].strip_prefix('.')?;
    let mi = digits(rest);
    let rest = rest[mi.len()..].strip_prefix('.')?;
    let pa = digits(rest);
    if ma.is_empty() || mi.is_empty() || pa.is_empty() {
        return None;
    }
    Some((ma, mi, pa, 3 + ma.len() + mi.len() + pa.len()))
}

/// The first `vX.Y.Z` in `title`.
pub fn version_in(title: &str) -> Option<&str> {
    title
        .match_indices('v')
        .find_map(|(i, _)| version_at(&title[i..]).map(|(.., len)| &title[i..i + len]))
}

/// Whether `s` is exactly `vX.Y.Z`.
pub fn is_version(s: &str) -> bool {
    version_at(s).is_some_and(|(.., len)| len == s.len())
}

/// Patch, minor or major from the first `vX.Y.Z` in the tracker's title: a
/// patch number above 0 is a patch, a minor above 0 or a major of 0 a minor.
pub fn kind_of(title: &str) -> Kind {
    let Some((ma, mi, pa, _)) = version_in(title).and_then(version_at) else {
        return Kind::None;
    };
    if pa != "0" {
        Kind::Patch
    } else if mi != "0" || ma == "0" {
        Kind::Minor
    } else {
        Kind::Major
    }
}

/// The body's lines, as the script's `<<<"$body"` gave them to awk.
fn lines(body: &str) -> Vec<&str> {
    body.trim_end_matches('\n').split('\n').collect()
}

fn join(lines: &[String]) -> String {
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Each line with the section it is in: the last `## ` line at or before it.
fn sections<'a>(lines: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    let mut sec = "";
    lines
        .iter()
        .map(|l| {
            if l.starts_with("## ") {
                sec = l.trim_end();
            }
            (sec, *l)
        })
        .collect()
}

/// What follows a list marker (`-`, `*` or `N.`) after leading spaces.
fn after_marker(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(' ');
    if let Some(r) = rest.strip_prefix(['-', '*']) {
        return Some(r);
    }
    let n = digits(rest);
    if n.is_empty() {
        return None;
    }
    rest[n.len()..].strip_prefix('.')
}

/// A list item: a marker and a space.
fn is_item(line: &str) -> bool {
    after_marker(line).is_some_and(|r| r.starts_with(' '))
}

/// The box of a checklist item, ` `, `x` or `X`, and what follows it.
fn checkbox(line: &str) -> Option<(char, &str)> {
    let r = after_marker(line)?.trim_start_matches(' ');
    let r = r.strip_prefix('[')?;
    let mut chars = r.chars();
    let c = chars.next().filter(|c| matches!(c, ' ' | 'x' | 'X'))?;
    let rest = chars.as_str().strip_prefix(']')?;
    Some((c, rest))
}

/// The numbers after each `#` in `line` that has digits after it.
fn refs(line: &str) -> impl Iterator<Item = &str> {
    line.match_indices('#')
        .map(|(i, _)| digits(&line[i + 1..]))
        .filter(|d| !d.is_empty())
}

fn first_ref(line: &str) -> Option<u64> {
    refs(line).next().and_then(|d| d.parse().ok())
}

/// `line` names `#n`, and no longer number that starts with it.
fn names(line: &str, n: u64) -> bool {
    let n = n.to_string();
    refs(line).any(|d| d == n)
}

/// The parts: the first `#N` of each checklist line of `## Parts`. Later
/// numbers on the line are context ("#744 depends on it"), not parts.
pub fn parts_of(body: &str) -> Vec<u64> {
    let mut out = Vec::new();
    for (sec, l) in sections(&lines(body)) {
        if sec != PARTS || checkbox(l).is_none() {
            continue;
        }
        if let Some(n) = first_ref(l)
            && !out.contains(&n)
        {
            out.push(n);
        }
    }
    out.truncate(MAX_PARTS);
    out
}

/// The `- #N` number of a `## Moved out` line.
fn moved_number(line: &str) -> Option<u64> {
    let d = digits(line.strip_prefix("- #")?);
    d.parse().ok()
}

pub fn moved_of(body: &str) -> Vec<u64> {
    sections(&lines(body))
        .into_iter()
        .filter(|(sec, _)| *sec == MOVED)
        .filter_map(|(_, l)| moved_number(l))
        .collect()
}

/// `line` after the last list item of section `want`, or under its heading,
/// or in a new section at the end.
fn insert_after(lines: &[&str], want: &str, line: &str) -> Vec<String> {
    let (mut head, mut last) = (None, None);
    for (i, (sec, l)) in sections(lines).into_iter().enumerate() {
        if l.starts_with("## ") && sec == want {
            head = Some(i);
        }
        if sec == want && is_item(l) {
            last = Some(i);
        }
    }
    let mut out = Vec::new();
    let at = last.or(head);
    for (i, l) in lines.iter().enumerate() {
        out.push((*l).to_owned());
        if Some(i) == at {
            if last.is_none() {
                out.push(String::new());
            }
            out.push(line.to_owned());
        }
    }
    if at.is_none() {
        out.extend([
            String::new(),
            want.to_owned(),
            String::new(),
            line.to_owned(),
        ]);
    }
    out
}

/// The body with `#n` out of `## Moved out` and at the end of `## Parts`.
pub fn take_body(body: &str, n: u64, title: &str) -> String {
    let kept: Vec<&str> = sections(&lines(body))
        .into_iter()
        .filter(|(sec, l)| !(*sec == MOVED && moved_number(l) == Some(n)))
        .map(|(_, l)| l)
        .collect();
    join(&insert_after(&kept, PARTS, &format!("- [ ] #{n} {title}")))
}

/// The body with part `#n` out of `## Parts` and `note` under `## Moved out`.
pub fn drop_body(body: &str, n: u64, note: &str) -> String {
    let kept: Vec<&str> = sections(&lines(body))
        .into_iter()
        .filter(|(sec, l)| {
            let boxed = l.contains("[ ]") || l.contains("[x]") || l.contains("[X]");
            !(*sec == PARTS && boxed && names(l, n))
        })
        .map(|(_, l)| l)
        .collect();
    join(&insert_after(&kept, MOVED, note))
}

/// The body with the box of every part in `done` checked.
pub fn tick_body(body: &str, done: &[u64]) -> String {
    let out: Vec<String> = sections(&lines(body))
        .into_iter()
        .map(|(sec, l)| match first_ref(l) {
            Some(k) if sec == PARTS && l.contains("[ ]") && done.contains(&k) => {
                l.replacen("[ ]", "[x]", 1)
            }
            _ => l.to_owned(),
        })
        .collect();
    join(&out)
}

/// The body with the checked parts moved out of `## Parts` into a
/// `## Shipped in <tag>` section of their own, right after it.
pub fn shipped_body(body: &str, tag: &str) -> String {
    let head = format!("## Shipped in {tag}");
    let mut moved: Vec<String> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    let flush = |out: &mut Vec<String>, moved: &[String]| {
        if !moved.is_empty() {
            out.push(head.clone());
            out.push(String::new());
            out.extend(moved.iter().cloned());
            out.push(String::new());
        }
    };
    let (mut sec, mut done) = ("", false);
    for l in lines(body) {
        if l.starts_with("## ") {
            if sec == PARTS && !done {
                flush(&mut out, &moved);
                done = true;
            }
            sec = l.trim_end();
        }
        if sec == PARTS
            && let Some((c, rest)) = checkbox(l)
            && c != ' '
        {
            moved.push(format!("- [x]{rest}"));
            continue;
        }
        out.push(l.to_owned());
    }
    if !done {
        out.push(String::new());
        flush(&mut out, &moved);
    }
    join(&out)
}

/// The first 60 characters, as the script's jq cut them.
fn cut(s: &str) -> String {
    s.chars().take(60).collect()
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn nodes(v: &Value) -> &[Value] {
    v["nodes"].as_array().map_or(&[], Vec::as_slice)
}

/// One part's state, one line: `<n> <state> <title>`, from GitHub's
/// `issueOrPullRequest`, null when there is none.
pub fn state_line(n: u64, node: &Value) -> String {
    if node.is_null() {
        return format!("{n} missing -");
    }
    let title = cut(text(node, "title"));
    if text(node, "__typename") == "PullRequest" {
        let st = match text(node, "state") {
            "MERGED" => "done",
            "CLOSED" => "closed-unmerged",
            _ if node["isDraft"].as_bool() == Some(true) => "draft-pr",
            _ => "in-review",
        };
        return format!("{n} {st} {title}");
    }
    let labels: Vec<&str> = nodes(&node["labels"])
        .iter()
        .filter_map(|l| l["name"].as_str())
        .collect();
    let has = |l: &str| labels.contains(&l);
    let subs = nodes(&node["subIssues"]);
    let closing = nodes(&node["closedByPullRequestsReferences"]);
    let st = if text(node, "state") == "CLOSED" {
        "done".to_owned()
    } else if let Some(pr) = closing.first() {
        let draft = if pr["isDraft"].as_bool() == Some(true) {
            "(draft)"
        } else {
            ""
        };
        format!("in-review:#{}{draft}", pr["number"].as_u64().unwrap_or(0))
    } else if !subs.is_empty() {
        let open = subs.iter().filter(|s| text(s, "state") == "OPEN").count();
        format!("epic:{open}-of-{}-open", subs.len())
    } else if has(label::RUNNING) {
        "running".to_owned()
    } else if has(label::NEEDS_PERSON) {
        "stopped".to_owned()
    } else if has(label::BLOCKED) {
        "blocked".to_owned()
    } else if has(label::READY) {
        "queued".to_owned()
    } else {
        "not-labelled".to_owned()
    };
    format!("{n} {st} {title}")
}

/// An issue's sub-issues, the parts an epic covers.
pub fn sub_issues(node: &Value) -> Vec<u64> {
    nodes(&node["subIssues"])
        .iter()
        .filter_map(|s| s["number"].as_u64())
        .collect()
}

/// A pull request merged since the last release.
#[derive(Clone, Debug)]
pub struct Merged {
    pub number: u64,
    pub closes: Vec<u64>,
    pub title: String,
}

/// The pull requests that ship though no part covers them or the issues
/// they close, one line each.
pub fn untracked(merged: &[Merged], covered: &[u64]) -> Vec<String> {
    merged
        .iter()
        .filter(|m| {
            !std::iter::once(&m.number)
                .chain(&m.closes)
                .any(|c| covered.contains(c))
        })
        .map(|m| {
            let closes = if m.closes.is_empty() {
                "-".to_owned()
            } else {
                m.closes
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            };
            format!(
                "untracked #{} (closes {closes}) {}",
                m.number,
                cut(&m.title)
            )
        })
        .collect()
}

/// GitHub, as the tracker reads and writes it, all in one repository.
pub trait Tracker {
    fn body(&self, n: u64) -> Result<String, String>;
    fn title(&self, n: u64) -> Result<String, String>;
    fn set_body(&self, n: u64, body: &str) -> Result<(), String>;
    fn set_title(&self, n: u64, title: &str) -> Result<(), String>;
    /// The issue or pull request: type, state, draft, title, labels, the
    /// pull requests that close it and its sub-issues. Null when there is
    /// none of that number.
    fn node(&self, n: u64) -> Result<Value, String>;
    /// The newest release that is not a draft or a prerelease.
    fn latest_release(&self) -> Result<Option<String>, String>;
    fn published_at(&self, tag: &str) -> Result<String, String>;
    fn merged_since(&self, at: &str) -> Result<Vec<Merged>, String>;
    /// The tag, or the newest tag when none is named, and its release. A
    /// tag that is not there is an error.
    fn tag(&self, tag: Option<&str>) -> Result<TagFacts, String>;
}

/// The memory, where `take`, `drop` and `shipped` log what they did. A log
/// that fails does not undo the edit.
pub trait Memory {
    fn act(&self, n: u64, kind: &str, note: &str);
}

/// Where a verb writes, and what day it is.
pub struct Io<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    /// `YYYY-MM-DD`, UTC: the date on a moved-out line.
    pub today: String,
    /// Seconds since the epoch: what a tag's age is counted from.
    pub now: i64,
}

/// How a verb ended: its exit code.
type Exit = u8;

fn usage(io: &mut Io) -> Exit {
    let _ = writeln!(io.err, "{USAGE}");
    USAGE_EXIT
}

fn failed(io: &mut Io, why: &str) -> Exit {
    let _ = writeln!(io.err, "millwright: {why}");
    1
}

fn refuse(io: &mut Io, why: &str) -> Exit {
    let _ = writeln!(io.err, "millwright: {why}");
    USAGE_EXIT
}

/// An issue number: digits, not starting with 0.
fn num(s: Option<&String>) -> Result<u64, String> {
    let s = s.map_or("", String::as_str);
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("not an issue number: {s}"));
    }
    s.parse().map_err(|_| format!("not an issue number: {s}"))
}

macro_rules! read {
    ($io:expr, $e:expr) => {
        match $e {
            Ok(v) => v,
            Err(why) => return failed($io, &why),
        }
    };
}

/// The verb in `args`, as `release <verb> <tracker> [args]` takes it. Exit:
/// 0 done (show: can be tagged); 1 show: parts still open, or a GitHub call
/// failed; 64 bad usage or a refused take. `tag` has its own: 0 published or
/// pending, 1 stuck, 2 not read.
pub fn run(args: &[String], gh: &dyn Tracker, mem: &dyn Memory, io: &mut Io) -> Exit {
    let Some(verb) = args.first().filter(|v| !v.is_empty()) else {
        return usage(io);
    };
    if verb == "tag" {
        return tag(&args[1..], gh, io);
    }
    let tracker = match num(args.get(1)) {
        Ok(t) => t,
        Err(why) => return refuse(io, &why),
    };
    let rest = &args[2.min(args.len())..];
    match verb.as_str() {
        "show" => show(tracker, rest, gh, io),
        "take" => take(tracker, rest, gh, mem, io),
        "drop" => drop_part(tracker, rest, gh, mem, io),
        "tick" => match tick(tracker, gh) {
            Ok(line) => {
                let _ = writeln!(io.out, "{line}");
                0
            }
            Err(why) => failed(io, &why),
        },
        "shipped" => shipped(tracker, rest, gh, mem, io),
        _ => usage(io),
    }
}

/// `tag [<tag>] [--stuck-after <minutes>]`. A bound that is not a whole
/// number of minutes above 0 stops the verb before it reads anything.
fn tag(rest: &[String], gh: &dyn Tracker, io: &mut Io) -> Exit {
    let mut name = None;
    let mut bound = STUCK_AFTER_MINUTES;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--stuck-after" => {
                match rest
                    .get(i + 1)
                    .filter(|m| m.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|m| m.parse::<u64>().ok())
                {
                    Some(m) if m > 0 => bound = m,
                    _ => return usage(io),
                }
                i += 2;
            }
            t if name.is_none() && !t.is_empty() && !t.starts_with('-') => {
                name = Some(t);
                i += 1;
            }
            _ => return usage(io),
        }
    }
    let read = gh.tag(name);
    let (state, line) = tag_reading(&read, io.now, bound);
    let _ = writeln!(io.out, "tag       {line}");
    state.exit()
}

fn show(tracker: u64, rest: &[String], gh: &dyn Tracker, io: &mut Io) -> Exit {
    let mut since = None;
    if rest.first().map(String::as_str) == Some("--since") {
        match rest.get(1).filter(|s| !s.is_empty()) {
            Some(s) => since = Some(s.clone()),
            None => return usage(io),
        }
    }
    let body = read!(io, gh.body(tracker));
    let title = read!(io, gh.title(tracker));
    let _ = writeln!(
        io.out,
        "release   #{tracker} {title} ({})",
        kind_of(&title).word()
    );
    let parts = parts_of(&body);
    let mut open = 0;
    let mut covered = Vec::new();
    for &n in &parts {
        let node = read!(io, gh.node(n));
        let line = state_line(n, &node);
        let _ = writeln!(io.out, "part      {line}");
        if !line.starts_with(&format!("{n} done ")) {
            open += 1;
        }
        covered.push(n);
        covered.extend(sub_issues(&node));
    }
    for n in moved_of(&body) {
        let _ = writeln!(io.out, "moved-out #{n}");
    }
    // What ships though no part names it: merged since the last release.
    let since = match since {
        Some(s) => Some(s),
        None => read!(io, gh.latest_release()),
    };
    match since {
        Some(since) => {
            let at = read!(io, gh.published_at(&since));
            let merged = read!(io, gh.merged_since(&at));
            for line in untracked(&merged, &covered) {
                let _ = writeln!(io.out, "{line}");
            }
            let _ = writeln!(io.out, "since     {since} ({at})");
        }
        None => {
            let _ = writeln!(io.out, "since     no earlier release");
        }
    }
    if open == 0 && !parts.is_empty() {
        let _ = writeln!(io.out, "tag       ready: every part is done");
        0
    } else {
        let _ = writeln!(
            io.out,
            "tag       not yet: {open} of {} parts open",
            parts.len()
        );
        1
    }
}

fn take(tracker: u64, rest: &[String], gh: &dyn Tracker, mem: &dyn Memory, io: &mut Io) -> Exit {
    let n = match num(rest.first()) {
        Ok(n) => n,
        Err(why) => return refuse(io, &why),
    };
    let Some(reason) = rest.get(1).filter(|r| !r.is_empty()) else {
        return usage(io);
    };
    let epic = rest.get(2).map(String::as_str) == Some("--epic");
    let title = read!(io, gh.title(tracker));
    let kind = kind_of(&title);
    if kind.owners() {
        return refuse(
            io,
            &format!(
                "#{tracker} is a {} release: the owner decides what is in it",
                kind.word()
            ),
        );
    }
    let subs = sub_issues(&read!(io, gh.node(n))).len();
    if subs > 0 && !epic {
        return refuse(
            io,
            &format!("#{n} is an epic ({subs} parts): take it with --epic, into a minor only"),
        );
    }
    if subs > 0 && kind == Kind::Patch {
        return refuse(
            io,
            &format!("#{n} is an epic and #{tracker} a patch: a patch takes single tickets"),
        );
    }
    let body = read!(io, gh.body(tracker));
    if parts_of(&body).contains(&n) {
        let _ = writeln!(io.out, "#{n} is already a part");
        return 0;
    }
    let t = read!(io, gh.title(n));
    read!(io, gh.set_body(tracker, &take_body(&body, n, &t)));
    mem.act(n, "release-take", &format!("#{tracker}: {reason}"));
    let _ = writeln!(io.out, "took #{n} into #{tracker}");
    0
}

fn drop_part(
    tracker: u64,
    rest: &[String],
    gh: &dyn Tracker,
    mem: &dyn Memory,
    io: &mut Io,
) -> Exit {
    let n = match num(rest.first()) {
        Ok(n) => n,
        Err(why) => return refuse(io, &why),
    };
    let Some(reason) = rest.get(1).filter(|r| !r.is_empty()) else {
        return usage(io);
    };
    let title = read!(io, gh.title(tracker));
    if kind_of(&title).owners() {
        return refuse(
            io,
            &format!("#{tracker} is not a patch or minor release: the owner decides what is in it"),
        );
    }
    let body = read!(io, gh.body(tracker));
    if !parts_of(&body).contains(&n) {
        return refuse(io, &format!("#{n} is not a part of #{tracker}"));
    }
    let note = format!("- #{n}: {reason} ({})", io.today);
    read!(io, gh.set_body(tracker, &drop_body(&body, n, &note)));
    mem.act(n, "release-drop", &format!("#{tracker}: {reason}"));
    let _ = writeln!(io.out, "moved #{n} out of #{tracker}");
    0
}

/// Checks the box of every part that is done; the line to print.
fn tick(tracker: u64, gh: &dyn Tracker) -> Result<String, String> {
    let body = gh.body(tracker)?;
    let mut done = Vec::new();
    for n in parts_of(&body) {
        if state_line(n, &gh.node(n)?).starts_with(&format!("{n} done ")) {
            done.push(n);
        }
    }
    let ticked = tick_body(&body, &done);
    if ticked
        == join(
            &lines(&body)
                .iter()
                .map(|l| (*l).to_owned())
                .collect::<Vec<_>>(),
        )
    {
        return Ok("nothing to tick".to_owned());
    }
    gh.set_body(tracker, &ticked)?;
    let list: Vec<String> = done.iter().map(u64::to_string).collect();
    Ok(format!("ticked: {}", list.join(" ")))
}

fn shipped(tracker: u64, rest: &[String], gh: &dyn Tracker, mem: &dyn Memory, io: &mut Io) -> Exit {
    let (Some(tag), Some(next)) = (rest.first(), rest.get(1)) else {
        return usage(io);
    };
    if !is_version(tag) || !is_version(next) {
        return usage(io);
    }
    let title = read!(io, gh.title(tracker));
    if kind_of(&title).owners() {
        return refuse(io, &format!("#{tracker} is not a patch or minor release"));
    }
    read!(io, tick(tracker, gh));
    let body = read!(io, gh.body(tracker));
    read!(io, gh.set_body(tracker, &shipped_body(&body, tag)));
    let old = version_in(&title).unwrap_or_default();
    read!(io, gh.set_title(tracker, &title.replacen(old, next, 1)));
    mem.act(
        tracker,
        "release-shipped",
        &format!("{tag} shipped; tracker is now {next}"),
    );
    let _ = writeln!(
        io.out,
        "#{tracker}: done parts under Shipped in {tag}; renamed to {next}"
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kind_comes_from_the_first_version_in_the_title() {
        assert_eq!(kind_of("v1.2.1 fixes"), Kind::Patch);
        assert_eq!(kind_of("Release v1.3.0, then v1.3.1"), Kind::Minor);
        assert_eq!(kind_of("v0.0.0"), Kind::Minor);
        assert_eq!(kind_of("v2.0.0 the big one"), Kind::Major);
        assert_eq!(kind_of("vnext and v1.2"), Kind::None);
        assert_eq!(version_in("ship v10.20.30-rc"), Some("v10.20.30"));
        assert!(is_version("v1.2.3"));
        assert!(!is_version("v1.2"));
        assert!(!is_version("v1.2.3x"));
    }

    #[test]
    fn parts_are_the_first_number_of_checklist_lines_in_parts_only() {
        let body = "## Parts\n\n- [ ] #1 needs #9\n  * [x] two #2\n3. [X] #3\n- not a box #4\n- [ ] #1 again\n\n## Moved out\n\n- #5: later\n- [ ] #6\n";
        assert_eq!(parts_of(body), [1, 2, 3]);
        assert_eq!(moved_of(body), [5]);
    }

    #[test]
    fn a_part_is_named_by_its_whole_number() {
        let body = "## Parts\n\n- [ ] #123 a\n- [ ] #23 b\n";
        assert_eq!(
            drop_body(body, 23, "- #23: x"),
            "## Parts\n\n- [ ] #123 a\n\n## Moved out\n\n- #23: x\n"
        );
        let moved = "## Parts\n\n- [ ] #1 a\n\n## Moved out\n\n- #230: y\n- #23: x\n";
        assert_eq!(
            take_body(moved, 23, "t"),
            "## Parts\n\n- [ ] #1 a\n- [ ] #23 t\n\n## Moved out\n\n- #230: y\n"
        );
    }

    #[test]
    fn shipped_with_parts_last_puts_the_section_at_the_end() {
        let body = "Intro\n\n## Parts\n\n- [x] #1 a\n- [ ] #2 b\n";
        assert_eq!(
            shipped_body(body, "v1.0.1"),
            "Intro\n\n## Parts\n\n- [ ] #2 b\n\n## Shipped in v1.0.1\n\n- [x] #1 a\n\n"
        );
    }

    #[test]
    fn a_merged_pull_request_is_covered_by_itself_or_what_it_closes() {
        let m = |number, closes: &[u64]| Merged {
            number,
            closes: closes.to_vec(),
            title: "t".into(),
        };
        let lines = untracked(&[m(1, &[]), m(2, &[7, 8]), m(3, &[9])], &[1, 9]);
        assert_eq!(lines, ["untracked #2 (closes 7,8) t"]);
    }
}
