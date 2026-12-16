//! What waits on the administrator, as a deck of rows with buttons.
//!
//! Two sources say what waits, and both are read here. The millwright records
//! a decision only a person can make with `mw-mem ask add <issue>
//! "<question>" "<choice> | <choice>"`, and `ask open` prints one ask a line;
//! `parse_row` reads that. The millwright's report also says what waits, one
//! line a wait under `What waits:`, and `parse_waits` reads that. The page
//! reads the same lines itself, out of the transcript it already holds; its
//! reader and that reader's cases are the Interface's. This one is held to
//! workshop's `tests/fixtures/waits.json`.
//!
//! It is deliberately the only shape a waiting row can take: the hourly report
//! is prose, and prose is hard to act on, so a row says its issue, its
//! question and its choices, and nothing else.
//!
//! The chat never writes the millwright's memory. A button sends the choice as
//! the administrator's message, and the millwright answers the ask with
//! `mw-mem ask answer`. An ask answered on the way back from that message
//! leaves the deck with the next pass, which is what keeps a button honest: a
//! row that comes back every hour was never settled.

use serde::{Deserialize, Serialize};

/// The most choices one ask may answer with. Past it the choices are not a
/// decision a button answers, so the ask gets no choices at all rather than
/// a list cut short: the skill says a person's answer is as few choices as
/// the work allows, so a long list is the ask told badly.
///
/// It is the one limit on choices, held by the reader rather than by the
/// record. The page reads the same rows and must reach the same answer on
/// its own, so a rule split between the two readers is a rule that drifts.
pub const OPTIONS_MAX: usize = 4;

/// The most rows the deck holds. Longer than any factory's open asks, so a
/// cut is a broken record rather than a full queue.
pub const ROWS_MAX: usize = 50;

/// Longest question or choice that reads, in characters. What a person can
/// read off a button is short, and a wall of text on a button is the report
/// problem again.
pub const TEXT_MAX: usize = 160;

/// Longest link the page will open.
const LINK_MAX: usize = 256;

/// What `ask open` puts between its fields. A tab, which `ask add` refuses
/// in a question and in a choice, so a row is always its five fields and no
/// text can imitate a separator.
const SEP: char = '\t';

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// The ask's id in the millwright's memory, which its answer records
    /// against. `None` for a waiting step the memory has no row for, such
    /// as a merge or a close the harness refused.
    #[serde(default)]
    pub id: Option<u64>,
    /// The issue it is about. `None` when it is about the factory itself.
    #[serde(default)]
    pub issue: Option<u64>,
    pub question: String,
    /// The choices, in the order the millwright wrote them. Its own pick,
    /// when it has one, is named in a choice's text, as the skill's report
    /// rule says.
    #[serde(default)]
    pub options: Vec<String>,
    /// Where the administrator acts, when that is GitHub rather than a
    /// reply to the millwright. `None` when there is no such page, which is
    /// the common case and never a reason to leave the row out.
    #[serde(default)]
    pub link: Option<String>,
    /// When the ask was recorded, as its own store keeps it. A step with no
    /// ask row has no time of its own and waits beside the oldest.
    #[serde(default)]
    pub at: Option<String>,
}

impl Ask {
    /// A step with no ask row and no choices: listed, with its link, and no
    /// buttons, because there is nothing to choose.
    pub fn step(issue: Option<u64>, text: &str, link: Option<String>) -> Ask {
        let question = clip(text, TEXT_MAX);
        Ask {
            id: None,
            issue,
            question: if question.is_empty() {
                "A step for you".to_owned()
            } else {
                question
            },
            options: Vec::new(),
            link,
            at: None,
        }
    }

    /// Whether the row can be shown at all: its number, its question and its
    /// link read. A row that does not is left out of the deck and named,
    /// never shown half.
    pub fn reads(&self) -> bool {
        self.issue.is_none_or(|n| n > 0)
            && self.id.is_none_or(|n| n > 0)
            // The question is what a person reads, and markup in it would be
            // the report problem back again, so a question that does not read
            // is no row. It is not clipped here: the row is read whole or not
            // at all, and a row whose text was cut is one whose choices were
            // too, which is a wrong answer rather than a short one.
            && reads_text(&self.question)
            && !self.question.is_empty()
            // The link is checked where it is taken: `link` keeps only a
            // plain issue or pull request URL and nothing with markup in it.
            // It is not held against the question a second time, because a
            // question that names its own pull request is the common case,
            // and losing the row for that is the wrong trade.
            && self.link.as_deref().is_none_or(reads_link)
    }

    /// Whether a button may answer it: the row reads, and its choices read
    /// too, and are few enough to offer. A row that reads but not this is
    /// Whether a button may answer it: the row reads and its choices read too.
    /// A row that reads but not this is still listed, with the typed box as
    /// the way to answer it, so an ask recorded badly never hides a wait
    /// behind the buttons. A choice is text, so `reads_text` holds on it: a
    /// choice carrying markup is a choice no button may carry into the page.
    pub fn reads_fully(&self) -> bool {
        self.reads() && self.options.iter().all(|o| reads_text(o))
    }
}

/// A question or a choice that reads: short, and with no markup or control
/// character that could reach the page as anything but words. `@`, `#` and
/// `:` are left alone on purpose: an ask names issues, logins and URLs, and
/// a rule that refused them would hide the rows a person most needs to see.
fn reads_text(text: &str) -> bool {
    text.chars().count() <= TEXT_MAX
        && !text.contains(['<', '>', '`'])
        && !text
            .chars()
            .any(|c| (c as u32) < 0x20 || matches!(c, '\u{85}' | '\u{2028}' | '\u{2029}'))
}

/// One ask's `<options>`: the choices separated by ` | `, each with its ends
/// trimmed and cut to what a button holds. A list past what a button answers,
/// a part that reads as nothing, or a part carrying markup means the ask was
/// recorded wrongly, so it gets no choices at all rather than a list with a
/// hole in it: a half-read choice is a wrong answer sent as a person's. A `|`
/// inside a choice is only a separator when spaced, so "a | b" is the
/// separator and `a|b` is one character of text.
pub fn options(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let parts: Vec<String> = raw.split(" | ").map(|p| clip(p, TEXT_MAX)).collect();
    // Checked after the cut, which trims: a part that is nothing once trimmed
    // is the list written with a hole in it, and `reads_text` on its own
    // would let it through as an empty string.
    if parts.len() > OPTIONS_MAX || parts.iter().any(|p| p.is_empty() || !reads_text(p)) {
        return Vec::new();
    }
    parts
}

/// The `ask open` row for one ask: id, time, issue, question and options,
/// separated by a tab, exactly as the tool prints them.
pub fn open_row(id: u64, at: &str, issue: u64, question: &str, options: &str) -> String {
    format!("{id}\t{at}\t{issue}\t{question}\t{options}")
}

/// The fields of one `ask open` row. `None` when the row is not one the tool
/// could have printed, which is the only way a row is left out here: the
/// record is the millwright's, and a row nobody can read is the thing the
/// administrator most needs named.
pub fn parse_row(line: &str) -> Option<Ask> {
    // Five fields, split from the front so a question holding a pipe, a
    // colon or anything else stays one field. The tool prints no trailing
    // separator, so a sixth field means this is not one of its rows.
    let mut fields = line.splitn(5, SEP);
    // The memory's own integer, printed as sqlite prints it: digits only, so
    // a `#21` or a `+21` is not a row the tool printed.
    let id: u64 = fields.next()?.parse().ok().filter(|n| *n > 0)?;
    let at = fields.next()?.trim();
    if !is_stamp(at) {
        return None;
    }
    let issue: u64 = fields.next()?.parse().ok().filter(|n| *n > 0)?;
    let question = fields.next()?;
    let choice_list = fields.next()?;
    let ask = Ask {
        id: Some(id),
        issue: Some(issue),
        // Trimmed here, so a question that is only spaces is the empty
        // question `reads_text` refuses rather than a row of blanks.
        question: question.trim().to_owned(),
        options: options(choice_list),
        link: link(question, Some(issue)),
        at: Some(at.to_owned()),
    };
    ask.reads().then_some(ask)
}

/// The time field of an `ask open` row: the memory's UTC stamp
/// (`YYYY-MM-DDTHH:MM:SSZ`) printed to the minute, as the tool cuts it. Both
/// forms read alike, since they agree for their first sixteen characters and
/// differ only in what follows.
fn is_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    // 2026-11-04T12:49, which is what `ask open` prints, or the memory's own
    // 2026-11-04T12:49:00Z. The two agree for their first sixteen bytes.
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let date_and_time = (0..=3).all(digit)
        && b.get(4) == Some(&b'-')
        && (5..=6).all(digit)
        && b.get(7) == Some(&b'-')
        && (8..=9).all(digit)
        && b.get(10) == Some(&b'T')
        && (11..=12).all(digit)
        && b.get(13) == Some(&b':')
        && (14..=15).all(digit);
    match b.len() {
        16 => date_and_time,
        20 => date_and_time && b[16] == b':' && (17..=18).all(digit) && b[19] == b'Z',
        _ => false,
    }
}

/// Seconds between two of the memory's stamps, `then` from `now`. A date or
/// a time out of range gives no wait rather than a wrong one, and `then`
/// after `now` is a host's clock disagreeing rather than a wait.
pub fn waited_seconds(then: &str, now: &str) -> Option<i64> {
    let days = |text: &str| -> Option<i64> {
        let y: i64 = text.get(0..4)?.parse().ok()?;
        let m: u32 = text.get(5..7)?.parse().ok()?;
        let d: u32 = text.get(8..10)?.parse().ok()?;
        if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
            return None;
        }
        // Days from 1970-01-01: Howard Hinnant's algorithm, no clock needed.
        let y = y - i64::from(m <= 2);
        let era = (if y >= 0 { y } else { y - 399 }) / 400;
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * i64::from(mp) + 2) / 5 + i64::from(d) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        Some(era * 146097 + doe - 719468)
    };
    let clock = |text: &str| -> Option<i64> {
        let h: u32 = text.get(11..13)?.parse().ok()?;
        let mi: u32 = text.get(14..16)?.parse().ok()?;
        // To the minute, as `ask open` prints it: no seconds to read.
        let s: u32 = match text.get(17..19) {
            Some(t) => t.parse().ok()?,
            None => 0,
        };
        if h > 23 || mi > 59 || s > 60 {
            return None;
        }
        Some(i64::from(h) * 3600 + i64::from(mi) * 60 + i64::from(s))
    };
    if !(is_stamp(then) && is_stamp(now)) {
        return None;
    }
    let (then, now) = (
        days(then)? * 86400 + clock(then)?,
        days(now)? * 86400 + clock(now)?,
    );
    (now >= then).then_some(now - then)
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        _ => 28,
    }
}

/// Whether a kept link reads. `link` stores the path of a GitHub issue or
/// pull request (`owner/repo/pull/1260`), which is what the page turns into
/// an address, so there is no scheme to check; what must not be in it is a
/// fragment that could leave the site or reach the page as anything but text.
fn reads_link(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= LINK_MAX
        && path.matches('/').count() == 3
        && !path.contains(char::is_whitespace)
        && !path.contains(['<', '>', '"', '`', '\\', '\'', ':'])
        && !path.contains("//")
        && !path.starts_with('.')
}

/// A GitHub URL from an ask's question or a report line, so a row can offer
/// the page it belongs to. The punctuation that cannot belong to a URL is
/// cut from both ends of the word, which is what lets
/// "merge https://github.com/o/r/pull/1260, then close it" offer its page.
/// Only a plain `github.com/<owner>/<repo>/issues|pull/<n>` is taken, so a
/// link the page offers cannot point somewhere else.
/// The GitHub page an ask names, which is only ever the ask's own issue or
/// pull request. `issue` is the ask's own, from the same row. A question
/// naming no page, or a second one besides it, leaves `None`: pressing a
/// button for this ask and landing on another issue's page misleads the
/// person reading it, and a row with no link still tells the truth about the
/// wait. A step has no id, so `None` asks no question of the link.
pub fn link(text: &str, issue: Option<u64>) -> Option<String> {
    let mut found: Option<String> = None;
    for word in text.split_ascii_whitespace() {
        let word = word
            .trim_start_matches(['<', '(', '[', '"', '\'', '|'])
            .trim_end_matches(['>', ')', ']', '"', '\'', '|', ',', '.', ';', ':', '?']);
        let Some(tail) = word.strip_prefix("https://github.com/") else {
            continue;
        };
        // A tail with markup in it is not a URL, so it is no link at all.
        // Checked here, where the answer is known, rather than against the
        // question, which names its own pull request as often as not.
        if tail.contains(['<', '>', '"', '`', '\\', '\'']) || tail.len() > LINK_MAX {
            continue;
        }
        // owner / repo / kind / number, and nothing more: a URL with a fifth
        // segment is a page this row has no business opening. The owner and
        // repository are not checked beyond being there; the kind and the
        // number are what says this is an issue or a pull request, and a
        // number that is not the ask's own is a page this row will not open.
        let mut parts = tail.split('/');
        let (Some(owner), Some(repo), Some(kind), Some(number)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if owner.is_empty()
            || repo.is_empty()
            || !matches!(kind, "issues" | "pull")
            || number.is_empty()
            || !number.bytes().all(|b| b.is_ascii_digit())
            || parts.next().is_some()
        {
            continue;
        }
        let Ok(number) = number.parse::<u64>() else {
            continue;
        };
        if issue.is_some_and(|own| own != number) {
            return None;
        }
        found = Some(tail.to_owned());
    }
    found
}

/// A row of the deck: what the page draws. `waiting` is how long it has
/// waited, in whole seconds, when both stamps read; `None` when the wait is
/// not known, which the page says rather than guesses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub id: Option<u64>,
    pub issue: Option<u64>,
    pub question: String,
    pub options: Vec<String>,
    pub link: Option<String>,
    pub waiting: Option<i64>,
    /// A younger row is listed above this one: the deck is newest first.
    pub newer_above: bool,
}

/// The deck: every ask that reads, newest first, then the steps no ask
/// covers in the order given. A row that does not read is left out and named
/// in `broken`.
pub fn deck(asks: &[Ask], steps: &[Ask], now: &str) -> (Vec<Row>, Vec<String>) {
    let mut rows: Vec<Row> = Vec::new();
    let mut broken = Vec::new();
    for a in asks.iter().chain(steps) {
        // A row that reads is listed even when its choices do not read: the
        // fact that something waits is what must not be hidden. Only a row
        // whose own fields fail is left out and named.
        if !a.reads() {
            broken.push(match a.id {
                Some(id) => format!("ask #{id}"),
                None => match a.issue {
                    Some(n) => format!("a step for #{n}"),
                    None => "a step with no issue".to_owned(),
                },
            });
            continue;
        }
        rows.push(Row {
            id: a.id,
            issue: a.issue,
            question: a.question.clone(),
            // The choices a button may answer, which is nothing when one of
            // them does not read. `options()` already refused a list too long
            // to be a decision, so only markup or a control character is left
            // to fail here.
            options: if a.reads_fully() {
                a.options.clone()
            } else {
                Vec::new()
            },
            link: a.link.clone(),
            waiting: a.at.as_deref().and_then(|at| waited_seconds(at, now)),
            newer_above: false,
        });
    }
    // Newest first. A row that cannot be timed is the one whose stamp does
    // not read, and a long-running step: it goes at the bottom rather than
    // the top, so it is never shown as though it had just arrived. The sort
    // is stable, so rows that waited the same keep the order they were
    // recorded in.
    rows.sort_by(|a, b| match (a.waiting, b.waiting) {
        // Newest first, so the row that waited the shortest time comes first.
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    rows.truncate(ROWS_MAX);
    for (at, row) in rows.iter_mut().enumerate() {
        row.newer_above = at > 0;
    }
    (rows, broken)
}

/// Where a reply says what waits. The skill's report rule points the model
/// here, so a row is found by structure and not by guessing at prose.
pub const WAITS_HEAD: &str = "What waits:";

/// Between a row's question and its choices. A question is what a person
/// reads and a choice is what a button sends, so the two are never mistaken
/// for each other: a line without the marker is no row, and a row is only
/// ever drawn from a line written the one way the skill teaches.
pub const CHOICES: &str = "choices:";

/// One waits-line of a report, and `None` when it is not one the model was
/// told to write. The chat reads these lines out of its own transcript, so
/// this is the only place a report's shape is known; `parse_row` reads the
/// millwright's tool and this reads the model.
///
/// It is as strict as `parse_row`, and for the same reason: a row the page
/// draws is a claim that something waits, and text that only looks the part
/// must not become a button. Every part of the line is where the skill says
/// it is, and a line that is short of any of them is refused rather than
/// guessed at.
pub fn parse_waits(line: &str) -> Option<Ask> {
    let trimmed = line.trim();
    let body = trimmed
        .strip_prefix('-')
        .or_else(|| trimmed.strip_prefix('*'))?
        .trim_start();
    // "#1260 https://github.com/o/r/pull/1260 <question> choices: <choices>"
    // The issue and its page come first, so a row always names what it is
    // about and the page it belongs to.
    let (number, rest) = body.split_once(' ')?;
    let number = number.strip_prefix('#')?;
    let issue: u64 = number.parse().ok().filter(|n| *n > 0)?;
    // Split once, then trimmed on both sides: the space that parts the page
    // from the question belongs to neither, and a question whose first word
    // was eaten by it would fail the check on text it was never given.
    let (url, rest) = rest.split_once(' ')?;
    let url = url.trim();
    let rest = rest.trim();
    // The row's own page, or nothing. A row that would open another issue's
    // page is refused outright rather than drawn without its link: the page
    // is where the person goes to read what the wait is, and a row whose link
    // does not belong to it invites them to the wrong one. The page checks it
    // the same way, and one rule held twice is a rule that drifts.
    if !is_page(url) || !url.ends_with(&format!("/{issue}")) {
        return None;
    }
    // The question is everything up to the marker, so a question that holds
    // one is refused with the row rather than split into choices nobody
    // wrote. The marker keeps a question and its choices apart.
    let (question, choices) = rest.split_once(CHOICES)?;
    let ask = Ask {
        // The row is the report's, not the memory's, so it carries no id:
        // the millwright knows the ask its question belongs to and answers
        // that one. A button sends the question back, which is what settles it.
        id: None,
        issue: Some(issue),
        question: clip(question, TEXT_MAX),
        options: options(choices),
        link: link(url, Some(issue)),
        at: None,
    };
    ask.reads().then_some(ask)
}

/// Whether `url` is the plain GitHub page of issue or pull request `number`
/// or of any number, which is what a row's own page must be.
fn is_page(url: &str) -> bool {
    let Some(tail) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    let mut parts = tail.split('/');
    let (Some(owner), Some(repo), Some(kind), Some(number)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && matches!(kind, "issues" | "pull")
        && !number.is_empty()
        && number.bytes().all(|b| b.is_ascii_digit())
        && parts.next().is_none()
        && tail.len() <= LINK_MAX
        && !tail.contains(['<', '>', '"', '`', '\\', '\''])
}

/// The rows of a report, read from the lines the chat already holds. Rows
/// whose issue repeats are taken once, keeping the first: a report that
/// names a wait twice is one wait.
pub fn from_report(text: &str) -> Vec<Ask> {
    let mut asks: Vec<Ask> = Vec::new();
    let mut seen: Vec<u64> = Vec::new();
    for line in text.lines() {
        // The report keeps asking after its waits run out, and a line past
        // that point is whatever the model wrote next.
        if let Some(head) = line.find(WAITS_HEAD) {
            let rest = &line[head + WAITS_HEAD.len()..];
            if !rest.trim().is_empty() {
                // "What waits: - #1 ..." on one line is one row, read now.
                if let Some(a) = parse_waits(rest) {
                    push_once(&mut asks, &mut seen, a);
                }
            }
            continue;
        }
        let Some(a) = parse_waits(line) else {
            continue;
        };
        push_once(&mut asks, &mut seen, a);
    }
    asks
}

/// What a report says waits, as the server holds it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WaitRow {
    pub issue: u64,
    pub question: String,
    pub options: Vec<String>,
    /// The path of the wait's own page (`owner/repo/pull/1260`), which is
    /// what the page turns into an address.
    pub link: String,
    pub at: i64,
}

/// What a report says waits, as the server holds it: the rows of
/// `from_report`, with the time of the report that named them. A row that
/// names no page of its own is left out, because the page is where a person
/// goes to read what the wait is, and a row without one is a row they cannot
/// check. `at` is when the report was said, which is what ages a row out.
pub fn waits_of(text: &str, at: i64) -> Vec<WaitRow> {
    from_report(text)
        .into_iter()
        .filter_map(|a| {
            let issue = a.issue?;
            let link = a.link?;
            Some(WaitRow {
                issue,
                question: a.question,
                options: a.options,
                link,
                at,
            })
        })
        .collect()
}

fn push_once(asks: &mut Vec<Ask>, seen: &mut Vec<u64>, a: Ask) {
    let Some(issue) = a.issue else { return };
    if seen.contains(&issue) || asks.len() >= ROWS_MAX {
        return;
    }
    seen.push(issue);
    asks.push(a);
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// How long a row is held after the report that named it. Longer than a
/// shift's hour, so a quiet hour still leaves the row a person can press,
/// and short enough that a row cannot outlive the report's usefulness.
pub const WAITS_HOLD_SECONDS: i64 = 4 * 3600;

/// What the page says waits, for one factory.
///
/// The rows are the reports' own: a report names what waits, and only a press
/// takes a row away. A row that comes back with the next report was never
/// settled, which is what keeps a row honest and a press from claiming more
/// than it did.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waits {
    rows: Vec<WaitRow>,
}

impl Waits {
    /// The report said these waits. A row the report did not name is left as
    /// it stands, so a report that names part of the waits does not silently
    /// drop the rest. Each row carries the time of the report that named it,
    /// which is what ages it out.
    pub fn record(&mut self, rows: Vec<WaitRow>) {
        for r in rows {
            match self.rows.iter_mut().find(|h| h.issue == r.issue) {
                Some(h) => *h = r,
                None => self.rows.push(r),
            }
        }
        if self.rows.len() > ROWS_MAX {
            self.rows.truncate(ROWS_MAX);
        }
    }

    /// The rows still held: those named by a report no older than the hold. A
    /// row whose report has gone quiet ages out rather than sitting there for
    /// ever looking unanswered. A stamp ahead of `now` is a clock disagreeing,
    /// and is held too rather than dropped for it.
    pub fn kept(&self, now: i64) -> Vec<&WaitRow> {
        self.rows
            .iter()
            .filter(|r| (now - r.at).abs() <= WAITS_HOLD_SECONDS)
            .collect()
    }

    /// A row was pressed, so it is no longer held, and `true` when there was
    /// one to take. It returns with the next report that names the wait: the
    /// press sent the choice, and nothing here knows whether it was acted on.
    pub fn pressed(&mut self, issue: u64) -> bool {
        let before = self.rows.len();
        self.rows.retain(|r| r.issue != issue);
        self.rows.len() != before
    }
}
