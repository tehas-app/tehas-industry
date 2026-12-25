//! A release of the factory's product, tracked in one issue: what is in it,
//! where each part stands, and what would ship without being on it.
//!
//! The tracking issue is the record. Its `## Parts` section lists what is in
//! the release, one `- [ ] ... #N` line each; its `## Moved out` section
//! lists what was taken out, `- #N: reason`. `take` and `drop` edit only
//! those two sections and log the change in the memory, so the target moves
//! only that way. The body rules are pure functions here; [`run`] reads and
//! writes GitHub through a [`Tracker`], tehas's ports over the repository's
//! site (I4 slice 15). Each edit is held to the revision it was composed
//! from: one that lost to another's edit is composed again from a new read
//! and tried once more, then refused.

mod tracker;

use std::io::Write;

use crate::by_hand;

use tehas_ports::{Act, At, Mark, Outcome, State};

pub use tracker::{
    Closer, Edited, Failed, MERGED_COUNTED, MERGED_MAX, Merged, Part, Published, Stands, Text,
    Tracker,
};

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

/// A tag and its release, as the code host has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagFacts {
    pub name: String,
    /// When the tag was made: an annotated tag's tagger date; none for a
    /// lightweight tag, which is never read as stuck. Read only while there
    /// is no published release.
    pub made: Option<At>,
    pub release: Option<Published>,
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

/// A time as the lines print it, `2026-11-05T10:20:56Z`.
pub fn stamp(at: At) -> String {
    chrono::DateTime::from_timestamp(at.secs(), 0).map_or_else(
        || at.secs().to_string(),
        |d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
    )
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
        return (
            TagState::Published,
            format!("published {} at {}", t.name, stamp(*at)),
        );
    }
    let Some(made) = t.made else {
        return (
            TagState::NotRead,
            format!(
                "not-read {}: no time of its own (a lightweight tag), so its age is not known",
                t.name
            ),
        );
    };
    let minutes = u64::try_from(now.saturating_sub(made.secs()) / 60).unwrap_or(0);
    let draft = if t.release.is_some() {
        ", a draft is there"
    } else {
        ""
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
            "{word} {}: {minutes} min old, no release yet{draft} (stuck after {stuck_after_minutes} min)",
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

/// Patch, minor or major from the first `vX.Y.Z` in the tracker's title
/// (`queue::milestone::version_in`): a patch number above 0 is a patch, a
/// minor above 0 or a major of 0 a minor.
pub fn kind_of(title: &str) -> Kind {
    let Some((_, v)) = queue::milestone::version_in(title) else {
        return Kind::None;
    };
    if v.patch != 0 {
        Kind::Patch
    } else if v.minor != 0 || v.major == 0 {
        Kind::Minor
    } else {
        Kind::Major
    }
}

/// Whether `s` is exactly a final release tag, `vX.Y.Z`
/// (`queue::milestone::release_tag`).
fn is_final(s: &str) -> bool {
    queue::milestone::release_tag(s).is_some_and(|t| t.pre.is_none())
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

/// One part's state, one line: `<n> <state> <title>`.
pub fn state_line(n: u64, part: &Part) -> String {
    let (title, st) = match part {
        Part::Missing => return format!("{n} missing -"),
        Part::Pull {
            title,
            stands,
            draft,
        } => {
            let st = match (stands, draft) {
                (Stands::Merged, _) => "done",
                (Stands::Closed, _) => "closed-unmerged",
                (Stands::Open, true) => "draft-pr",
                (Stands::Open, false) => "in-review",
            };
            (title, st.to_owned())
        }
        Part::Issue {
            title,
            open,
            closer,
            subs,
            marks,
        } => {
            let has = |m: Mark| marks.contains(&m);
            let st = if !open {
                "done".to_owned()
            } else if let Some(c) = closer {
                let draft = if c.draft { "(draft)" } else { "" };
                format!("in-review:#{}{draft}", c.number)
            } else if !subs.is_empty() {
                let open = subs.iter().filter(|(_, open)| *open).count();
                format!("epic:{open}-of-{}-open", subs.len())
            } else if has(Mark::State(State::Running)) {
                "running".to_owned()
            } else if has(Mark::State(State::NeedsPerson)) {
                "stopped".to_owned()
            } else if has(Mark::Act(Act::Block)) {
                "blocked".to_owned()
            } else if has(Mark::Act(Act::Approve)) {
                "queued".to_owned()
            } else {
                "not-labelled".to_owned()
            };
            (title, st)
        }
    };
    format!("{n} {st} {}", cut(title))
}

/// An issue's sub-issues, the parts an epic covers.
pub fn sub_issues(part: &Part) -> Vec<u64> {
    match part {
        Part::Issue { subs, .. } => subs.iter().map(|(n, _)| *n).collect(),
        Part::Missing | Part::Pull { .. } => Vec::new(),
    }
}

fn title_of(part: &Part) -> Option<&str> {
    match part {
        Part::Issue { title, .. } | Part::Pull { title, .. } => Some(title),
        Part::Missing => None,
    }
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
            Err(f) => return failed($io, &Failed::line(&f)),
        }
    };
}

/// What an edit of the tracker is to write, decided from one read of it.
enum Plan {
    /// The new title, text or both.
    Write {
        title: Option<String>,
        body: Option<String>,
    },
    /// Nothing to write; the verb ends with this exit.
    Stop(Exit),
    /// What the edit would write is there already, as a run whose answer
    /// was lost may have left it: nothing to write, and the verb ends as
    /// done, its memory logged.
    Already,
}

/// How an edit of the tracker ended.
enum Rewrote {
    /// Written.
    Done,
    /// The plan wrote nothing; its exit.
    Stopped(Exit),
    /// What the edit would write was there already.
    Already,
}

/// Whether a failed edit may have been written all the same: its request
/// went out and no answer that reads came back.
fn may_have_landed(o: &tehas_ports::Outcome) -> bool {
    use tehas_ports::{Outcome, Sent};
    matches!(
        o,
        Outcome::Unavailable {
            sent: Sent::Maybe,
            ..
        } | Outcome::Unread(_)
    )
}

/// Reads tracker `n`, plans the edit from what it read, and writes it held
/// to that read's revision. An edit that lost to another's is planned again
/// from a new read and tried once more; a second loss is refused, with
/// nothing written.
fn rewrite(
    gh: &Tracker,
    n: u64,
    io: &mut Io,
    mut plan: impl FnMut(&Text, &mut Io) -> Plan,
) -> Result<Rewrote, Exit> {
    for _ in 0..2 {
        let text = match gh.text(n) {
            Ok(t) => t,
            Err(f) => return Err(failed(io, &f.line())),
        };
        let (title, body) = match plan(&text, io) {
            Plan::Write { title, body } => (title, body),
            Plan::Stop(exit) => return Ok(Rewrote::Stopped(exit)),
            Plan::Already => return Ok(Rewrote::Already),
        };
        let (new_title, new_body) = (title.clone(), body.clone());
        match gh.edit(n, title, body, text.revision.clone()) {
            Ok(Edited::Done) => return Ok(Rewrote::Done),
            Ok(Edited::Changed) => continue,
            Err(f) if may_have_landed(&f.outcome) => {
                return Err(failed(
                    io,
                    &format!(
                        "{}: it may have been written; run the verb again, which finds what was written",
                        f.line()
                    ),
                ));
            }
            Err(f) => {
                if f.outcome == Outcome::Forbidden
                    && let Some(repo) = gh.shut()
                {
                    let body = new_body.unwrap_or(text.body);
                    let words = by_hand::edit(&repo, n, new_title.as_deref(), &body);
                    return Err(by_hand::hand(&words, &repo, io.out, io.err));
                }
                let why = format!("{}{}", f.line(), by_hand::nothing(&f.outcome));
                return Err(failed(io, &why));
            }
        }
    }
    Err(failed(
        io,
        &format!("#{n} changed while it was edited, twice: nothing written; run the verb again"),
    ))
}

/// The verb in `args`, as `release <verb> <tracker> [args]` takes it. Exit:
/// 0 done (show: can be tagged); 1 show: parts still open, or a GitHub call
/// failed, or the tracker changed under two edits; 64 bad usage or a
/// refused take. `tag` has its own: 0 published or pending, 1 stuck, 2 not
/// read.
pub fn run(args: &[String], gh: &Tracker, mem: &dyn Memory, io: &mut Io) -> Exit {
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
        "tick" => tick(tracker, gh, io),
        "shipped" => shipped(tracker, rest, gh, mem, io),
        _ => usage(io),
    }
}

/// `tag [<tag>] [--stuck-after <minutes>]`. A bound that is not a whole
/// number of minutes above 0 stops the verb before it reads anything.
fn tag(rest: &[String], gh: &Tracker, io: &mut Io) -> Exit {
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
    let read = tag_facts(gh, name).map_err(|f| match f.outcome {
        tehas_ports::Outcome::NotFound => format!("{}: no such tag", f.what),
        _ => f.line(),
    });
    let (state, line) = tag_reading(&read, io.now, bound);
    let _ = writeln!(io.out, "tag       {line}");
    state.exit()
}

/// The tag, or the newest when none is named, then its release, in that
/// order: a release published between the two reads is read as published.
/// Its age is read only when no release is published.
fn tag_facts(gh: &Tracker, name: Option<&str>) -> Result<TagFacts, Failed> {
    let (tag, made) = match name {
        Some(n) => (gh.resolve(n)?, None),
        None => {
            let t = gh.last_tag()?;
            (t.name, Some(t.at))
        }
    };
    let release = gh.release_of(&tag)?;
    let made = match (&release, made) {
        (Some(Published { at: Some(_) }), m) => m.flatten(),
        (_, Some(m)) => m,
        (_, None) => gh.made(&tag)?,
    };
    Ok(TagFacts {
        name: tag.as_str().to_owned(),
        made,
        release,
    })
}

/// When `--since <tag>` starts: its release's publication, or, with none
/// published, when the tag itself was made. A lightweight tag with no
/// published release has no time to start from.
fn since_of(gh: &Tracker, name: &str) -> Result<At, String> {
    let tag = gh.resolve(name).map_err(|f| f.line())?;
    if let Some(Published { at: Some(at) }) = gh.release_of(&tag).map_err(|f| f.line())? {
        return Ok(at);
    }
    gh.made(&tag).map_err(|f| f.line())?.ok_or_else(|| {
        format!(
            "since {name}: a lightweight tag with no published release has no time to start from"
        )
    })
}

/// What `show` read of the pull requests merged since: the list, or why
/// it was not read whole, a line that never stops the verb.
enum MergedRead {
    Read(Vec<Merged>),
    NotRead(String),
}

/// The pull requests merged since `at`, at most [`MERGED_MAX`]. Past it,
/// a second read up to [`MERGED_COUNTED`] tells how many merged from more
/// changed than one read takes. A list that moved while it was read is read
/// once more. Any other failure is the verb's.
fn merged_read(gh: &Tracker, at: At, since: &str) -> Result<MergedRead, Failed> {
    use tehas_ports::{Outcome, Unread};
    let cut = Outcome::Unread(Unread::Cut);
    let moved = Outcome::Unread(Unread::Inconsistent);
    for again in [false, true] {
        match gh.merged_since(at, MERGED_MAX) {
            Ok(m) => return Ok(MergedRead::Read(m)),
            Err(f) if f.outcome == moved && !again => {}
            Err(f) if f.outcome == moved => {
                return Ok(MergedRead::NotRead(format!(
                    "the pull requests merged since {since} moved while they were read, twice"
                )));
            }
            Err(f) if f.outcome == cut => {
                let why = match gh.merged_since(at, MERGED_COUNTED) {
                    Ok(m) => format!(
                        "more than {MERGED_MAX} merged since {since} ({} in all)",
                        m.len()
                    ),
                    Err(f) if f.outcome == cut => format!(
                        "more pull requests changed since {since} than one read of the code host takes"
                    ),
                    Err(f) => format!(
                        "more than {MERGED_MAX} merged since {since}; counting them: {}",
                        f.line()
                    ),
                };
                return Ok(MergedRead::NotRead(why));
            }
            Err(f) => return Err(f),
        }
    }
    Ok(MergedRead::NotRead(format!(
        "the pull requests merged since {since} were not read"
    )))
}

fn show(tracker: u64, rest: &[String], gh: &Tracker, io: &mut Io) -> Exit {
    let mut since = None;
    if rest.first().map(String::as_str) == Some("--since") {
        match rest.get(1).filter(|s| !s.is_empty()) {
            Some(s) => since = Some(s.clone()),
            None => return usage(io),
        }
    }
    let text = read!(io, gh.text(tracker));
    let _ = writeln!(
        io.out,
        "release   #{tracker} {} ({})",
        text.title,
        kind_of(&text.title).word()
    );
    let parts = parts_of(&text.body);
    let mut open = 0;
    let mut covered = Vec::new();
    for (n, part) in read!(io, gh.parts(&parts)) {
        let line = state_line(n, &part);
        let _ = writeln!(io.out, "part      {line}");
        if !line.starts_with(&format!("{n} done ")) {
            open += 1;
        }
        covered.push(n);
        covered.extend(sub_issues(&part));
    }
    for n in moved_of(&text.body) {
        let _ = writeln!(io.out, "moved-out #{n}");
    }
    // What ships though no part names it: merged since the last release.
    // A list not read whole is said and never stops the verdict below.
    let since = match since {
        Some(s) => match since_of(gh, &s) {
            Ok(at) => Some((s, at)),
            Err(why) => return failed(io, &why),
        },
        None => read!(io, gh.latest_release()),
    };
    match since {
        Some((since, at)) => {
            match read!(io, merged_read(gh, at, &since)) {
                MergedRead::Read(merged) => {
                    for line in untracked(&merged, &covered) {
                        let _ = writeln!(io.out, "{line}");
                    }
                }
                MergedRead::NotRead(why) => {
                    let _ = writeln!(io.out, "untracked not-read: {why}");
                }
            }
            let _ = writeln!(io.out, "since     {since} ({})", stamp(at));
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

fn take(tracker: u64, rest: &[String], gh: &Tracker, mem: &dyn Memory, io: &mut Io) -> Exit {
    let n = match num(rest.first()) {
        Ok(n) => n,
        Err(why) => return refuse(io, &why),
    };
    let Some(reason) = rest.get(1).filter(|r| !r.is_empty()) else {
        return usage(io);
    };
    let epic = rest.get(2).map(String::as_str) == Some("--epic");
    let part = read!(io, gh.parts(&[n]))
        .pop()
        .map_or(Part::Missing, |(_, p)| p);
    let Some(t) = title_of(&part).map(str::to_owned) else {
        return failed(
            io,
            &format!("#{n}: no issue or pull request of that number"),
        );
    };
    let subs = sub_issues(&part).len();
    // The tracker's kind is read on the same read the edit is held to.
    let wrote = rewrite(gh, tracker, io, |text, io| {
        let kind = kind_of(&text.title);
        if kind.owners() {
            return Plan::Stop(refuse(
                io,
                &format!(
                    "#{tracker} is a {} release: the owner decides what is in it",
                    kind.word()
                ),
            ));
        }
        if subs > 0 && !epic {
            return Plan::Stop(refuse(
                io,
                &format!("#{n} is an epic ({subs} parts): take it with --epic, into a minor only"),
            ));
        }
        if subs > 0 && kind == Kind::Patch {
            return Plan::Stop(refuse(
                io,
                &format!("#{n} is an epic and #{tracker} a patch: a patch takes single tickets"),
            ));
        }
        if parts_of(&text.body).contains(&n) {
            let _ = writeln!(io.out, "#{n} is already a part");
            return Plan::Already;
        }
        Plan::Write {
            title: None,
            body: Some(take_body(&text.body, n, &t)),
        }
    });
    match wrote {
        Ok(Rewrote::Done) => {
            let _ = writeln!(io.out, "took #{n} into #{tracker}");
        }
        Ok(Rewrote::Already) => {}
        Ok(Rewrote::Stopped(exit)) | Err(exit) => return exit,
    }
    mem.act(n, "release-take", &format!("#{tracker}: {reason}"));
    0
}

fn drop_part(tracker: u64, rest: &[String], gh: &Tracker, mem: &dyn Memory, io: &mut Io) -> Exit {
    let n = match num(rest.first()) {
        Ok(n) => n,
        Err(why) => return refuse(io, &why),
    };
    let Some(reason) = rest.get(1).filter(|r| !r.is_empty()) else {
        return usage(io);
    };
    let note = format!("- #{n}: {reason} ({})", io.today);
    let wrote = rewrite(gh, tracker, io, |text, io| {
        if kind_of(&text.title).owners() {
            return Plan::Stop(refuse(
                io,
                &format!(
                    "#{tracker} is not a patch or minor release: the owner decides what is in it"
                ),
            ));
        }
        if !parts_of(&text.body).contains(&n) {
            if moved_of(&text.body).contains(&n) {
                let _ = writeln!(io.out, "#{n} is already moved out of #{tracker}");
                return Plan::Already;
            }
            return Plan::Stop(refuse(io, &format!("#{n} is not a part of #{tracker}")));
        }
        Plan::Write {
            title: None,
            body: Some(drop_body(&text.body, n, &note)),
        }
    });
    match wrote {
        Ok(Rewrote::Done) => {
            let _ = writeln!(io.out, "moved #{n} out of #{tracker}");
        }
        Ok(Rewrote::Already) => {}
        Ok(Rewrote::Stopped(exit)) | Err(exit) => return exit,
    }
    mem.act(n, "release-drop", &format!("#{tracker}: {reason}"));
    0
}

/// The parts of `body` that are done, as one read of them says.
fn done_parts(gh: &Tracker, body: &str) -> Result<Vec<u64>, Failed> {
    Ok(gh
        .parts(&parts_of(body))?
        .into_iter()
        .filter(|(n, p)| state_line(*n, p).starts_with(&format!("{n} done ")))
        .map(|(n, _)| n)
        .collect())
}

/// The body as `lines` and `join` give it back, unchanged.
fn same(body: &str) -> String {
    join(
        &lines(body)
            .iter()
            .map(|l| (*l).to_owned())
            .collect::<Vec<_>>(),
    )
}

/// Checks the box of every part that is done.
fn tick(tracker: u64, gh: &Tracker, io: &mut Io) -> Exit {
    let mut ticked = Vec::new();
    let wrote = rewrite(gh, tracker, io, |text, io| {
        let done = match done_parts(gh, &text.body) {
            Ok(d) => d,
            Err(f) => return Plan::Stop(failed(io, &f.line())),
        };
        let body = tick_body(&text.body, &done);
        if body == same(&text.body) {
            let _ = writeln!(io.out, "nothing to tick");
            return Plan::Stop(0);
        }
        ticked = done;
        Plan::Write {
            title: None,
            body: Some(body),
        }
    });
    match wrote {
        Ok(Rewrote::Done | Rewrote::Already) => {}
        Ok(Rewrote::Stopped(exit)) | Err(exit) => return exit,
    }
    let list: Vec<String> = ticked.iter().map(u64::to_string).collect();
    let _ = writeln!(io.out, "ticked: {}", list.join(" "));
    0
}

/// Ticks the parts that are done, moves them under `## Shipped in <tag>`
/// and renames the tracker to the next version, in one edit.
fn shipped(tracker: u64, rest: &[String], gh: &Tracker, mem: &dyn Memory, io: &mut Io) -> Exit {
    let (Some(tag), Some(next)) = (rest.first(), rest.get(1)) else {
        return usage(io);
    };
    if !is_final(tag) || !is_final(next) {
        return usage(io);
    }
    let wrote = rewrite(gh, tracker, io, |text, io| {
        if kind_of(&text.title).owners() {
            return Plan::Stop(refuse(
                io,
                &format!("#{tracker} is not a patch or minor release"),
            ));
        }
        let done = match done_parts(gh, &text.body) {
            Ok(d) => d,
            Err(f) => return Plan::Stop(failed(io, &f.line())),
        };
        let old = queue::milestone::version_in(&text.title).map_or("", |(written, _)| written);
        Plan::Write {
            title: Some(text.title.replacen(old, next, 1)),
            body: Some(shipped_body(&tick_body(&text.body, &done), tag)),
        }
    });
    match wrote {
        Ok(Rewrote::Done | Rewrote::Already) => {}
        Ok(Rewrote::Stopped(exit)) | Err(exit) => return exit,
    }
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

    /// The first version in a title, as it is written there.
    fn written_version(title: &str) -> Option<&str> {
        queue::milestone::version_in(title).map(|(written, _)| written)
    }

    #[test]
    fn the_kind_comes_from_the_first_version_in_the_title() {
        assert_eq!(kind_of("v1.2.1 fixes"), Kind::Patch);
        assert_eq!(kind_of("Release v1.3.0, then v1.3.1"), Kind::Minor);
        assert_eq!(kind_of("v0.0.0"), Kind::Minor);
        assert_eq!(kind_of("v2.0.0 the big one"), Kind::Major);
        assert_eq!(kind_of("vnext and v1.2"), Kind::None);
        assert_eq!(written_version("ship v10.20.30-rc"), Some("v10.20.30"));
        assert!(is_final("v1.2.3"));
        assert!(!is_final("v1.2"));
        assert!(!is_final("v1.2.3x"));
    }

    #[test]
    fn a_title_version_is_the_first_v_and_three_numbers() {
        assert_eq!(written_version("xv1.2.3.4 then v2.0.0"), Some("v1.2.3"));
        assert_eq!(written_version("v1.2. then v1.2.3"), Some("v1.2.3"));
        // A number with a leading zero is no version (`Version::parse`).
        assert_eq!(written_version("v01.2.3"), None);
        assert_eq!(written_version("1.2.3 only"), None);
        assert_eq!(kind_of("tag v1.2.3-rc.1"), Kind::Patch);
        assert_eq!(kind_of("v01.0.0"), Kind::None);
        assert!(!is_final("v01.2.3"));
        assert!(!is_final("1.2.3"));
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
