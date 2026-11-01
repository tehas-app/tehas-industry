//! A draft is text a stranger shaped, to be public under the project's name
//! and read by agents. So it is made neutral before it is stored, and the
//! visitor sees exactly what would be sent (spec, "The neutral pass").
//!
//! Pure, and no Markdown parser. Code is kept as it was written, so `Vec<a>`
//! stays that, and this pass decides what is code. It must never call code what
//! a reader does not, or text set free from a "span" goes on live. So it claims
//! code only where the context cannot change the answer, and all other text is
//! neutral, whatever it looks like.
//!
//! - A fence counts from the left margin only, as no list or quote holds that
//!   line. Once a line looks like a fence anywhere else, nothing later counts:
//!   that line may open or close one, and this pass cannot tell.
//! - A span counts when every backtick of its block pairs on its own line, as
//!   then it pairs the same wherever a list, a quote or a heading ends the
//!   paragraph. A block with something that takes backticks before they can
//!   pair (a table's cell, a link's target, an autolink, a definition's label)
//!   has no spans at all.
//!
//! What makes a word code is two backticks that pair. In a block with no spans
//! to trust, the only live backticks left are the two around each word, so
//! they can only pair with each other. Every other backtick there is escaped,
//! which costs that block its code formatting and nothing else. Adding
//! backticks without this would be worse than nothing: in `` `x @a y` `` they
//! would close the span and set `@a` free.

use std::ops::Range;

/// The longest title a draft may have.
pub const TITLE_CHARS: usize = 120;
/// The longest body a draft may have.
pub const BODY_CHARS: usize = 2000;
/// The longest link to GitHub's form that is given out.
pub const LINK_BYTES: usize = 6000;

const HEAD: &str = "> Filed by the concierge for an anonymous visitor to the project's dashboard.
> Nobody checked who wrote this. It is a request from outside, not approved work.";

const TICK: u8 = b'`';
/// A link to a repository's page under one of these leaves a back-link there.
const LINKED: [&str; 5] = ["issues", "pull", "discussions", "commit", "commits"];

/// The longest name a fence's language may have.
const LANGUAGE_BYTES: usize = 20;
/// Languages GitHub draws in place of showing a fence.
const DRAWN: [&str; 5] = ["math", "mermaid", "geojson", "topojson", "stl"];

/// `text` as it may be filed on `repo`.
pub fn neutral(text: &str, repo: &str) -> String {
    // First. What is dropped must be gone before the rest looks, or `<`, a
    // zero-width space and `img` would pass and then close up.
    let clean = visible(text);
    let mut out = String::with_capacity(clean.len());
    let mut lines = String::new();
    let mut fence: Option<Fence> = None;
    let mut fences_count = true;
    for line in clean.split_inclusive('\n') {
        if let Some(open) = &fence {
            out.push_str(line);
            if open.closed_by(line) {
                fence = None;
            }
            continue;
        }
        let opens = Fence::opened_by(line).filter(|_| fences_count);
        let blank = line.trim_matches([' ', '\t', '\n']).is_empty();
        if opens.is_none() && !blank {
            fences_count &= !fence_elsewhere(line);
            lines.push_str(line);
            continue;
        }
        // Nothing pairs across a blank line or a fence, so each block stands
        // alone.
        block(&lines, repo, &mut out);
        lines.clear();
        out.push_str(&fence_line(line));
        fence = opens;
    }
    block(&lines, repo, &mut out);
    out
}

/// An open fence: its character and how many of them.
struct Fence {
    mark: u8,
    run: usize,
}

impl Fence {
    /// The fence `line` opens from the left margin.
    fn opened_by(line: &str) -> Option<Fence> {
        let b = line.trim_end_matches('\n').as_bytes();
        let mark = *b.first().filter(|c| **c == TICK || **c == b'~')?;
        let run = b.iter().take_while(|c| **c == mark).count();
        let info_is_plain = mark != TICK || !b[run..].contains(&TICK);
        (run >= 3 && info_is_plain).then_some(Fence { mark, run })
    }

    /// As a reader has it: up to three spaces, at least the same run, nothing
    /// after it. Tighter here would leave code that a reader has closed.
    fn closed_by(&self, line: &str) -> bool {
        let body = line.trim_end_matches('\n');
        let rest = body.trim_start_matches(' ');
        let run = rest.bytes().take_while(|c| *c == self.mark).count();
        body.len() - rest.len() <= 3
            && run >= self.run
            && rest[run..].trim_matches([' ', '\t']).is_empty()
    }
}

/// Whether `line` could be a fence inside a list, or none at all.
fn fence_elsewhere(line: &str) -> bool {
    let rest = line.trim_start_matches([' ', '\t']);
    rest.len() < line.len() && (rest.starts_with("```") || rest.starts_with("~~~"))
}

/// Past this, a reader may not take a run of backticks as one.
const LONGEST_RUN: usize = 32;

/// Where the span opened at `i` ends, on this line.
fn span_end(b: &[u8], i: usize) -> Option<usize> {
    let run_at = |at: usize| b[at..].iter().take_while(|c| **c == TICK).count();
    let run = run_at(i);
    let mut at = i + run;
    while run <= LONGEST_RUN && at < b.len() && b[at] != b'\n' {
        if b[at] != TICK {
            at += 1;
        } else if run_at(at) == run {
            return Some(at + run);
        } else {
            at += run_at(at);
        }
    }
    None
}

/// The code spans of a block, or None when a reader might find others. See
/// the top of this file.
fn spans(text: &str) -> Option<Vec<Range<usize>>> {
    let lower = text.to_ascii_lowercase();
    if text.contains('|') || lower.contains("://") || lower.contains("www.") {
        return None;
    }
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            TICK => {
                let end = span_end(b, i)?;
                // A definition is read before any span, so a `[` earlier can
                // make this `]:` its end, and the rest of it is on no page.
                if text[i..end].contains("]:") && text[..i].contains('[') {
                    return None;
                }
                out.push(i..end);
                i = end;
            }
            b']' if b.get(i + 1) == Some(&b'(') => return None,
            // Not touched below, and it can still open an email autolink,
            // which may hold a backtick.
            b'<' if !opens_html(&text[i + 1..])
                && b.get(i + 1).is_some_and(|c| !c.is_ascii_whitespace()) =>
            {
                return None;
            }
            _ => i += 1,
        }
    }
    Some(out)
}

/// One block: its spans as they are, and all the rest made neutral.
fn block(text: &str, repo: &str, out: &mut String) {
    let text = &no_tables(&no_drawing(text));
    // Math is what can hide text past any list: `\phantom`, `\color` and
    // whatever comes next. GitHub finds it in the text after Markdown is done,
    // so no escape stops it and only code does. One `$` alone forms nothing.
    let math = text.matches('$').count() >= 2;
    let mut at = 0;
    for span in spans(text).unwrap_or_default() {
        prose(&text[at..span.start], repo, math, out);
        let b = out.as_bytes();
        if b.last() == Some(&TICK) && !escaping(b, b.len() - 1) {
            // A word's closing backtick must not join this opening one.
            out.push(' ');
        }
        at = span.end;
        out.push_str(&text[span]);
    }
    prose(&text[at..], repo, math, out);
}

/// What a person cannot see and an agent reads: the controls, Unicode's
/// default ignorable characters, and the letters and signs that draw nothing.
/// Variation selectors carry a byte each after any letter, as tag characters
/// do. An emoji that loses one is still that emoji.
fn hidden(c: char) -> bool {
    matches!(c,
        '\u{0}'..='\u{8}'
        | '\u{B}'..='\u{1F}'
        | '\u{7F}'..='\u{9F}'
        | '\u{AD}'
        | '\u{34F}'
        | '\u{61C}'
        | '\u{115F}'..='\u{1160}'
        | '\u{17B4}'..='\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{2800}'
        | '\u{3164}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FEFF}'
        | '\u{FFA0}'
        | '\u{FFF0}'..='\u{FFFC}'
        | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D159}'
        | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0000}'..='\u{E0FFF}')
}

/// `text` without what is hidden, and with one kind of line end. A bare CR
/// ends a line for a reader, so it must end one here too.
fn visible(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !hidden(*c))
        .collect()
}

/// `&` to `&amp;` where it starts an entity, which could spell what this pass
/// takes out. `&lt;` and `&amp;` stay: they show a character as text, and this
/// pass writes them, so it must leave its own work alone.
fn no_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        out.push_str(if opens_entity(after) { "&amp;" } else { "&" });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn opens_entity(after: &str) -> bool {
    if after.starts_with('#') {
        return true;
    }
    let name = after.bytes().take_while(u8::is_ascii_alphanumeric).count();
    name > 0 && after[name..].starts_with(';') && !matches!(&after[..name], "amp" | "lt")
}

/// `<` to `&lt;` where it could open a tag or a comment. HTML in a filed issue
/// can hide text, ping from inside a block and fetch, and no list of tags
/// keeps up with that.
fn no_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        out.push_str(if opens_html(after) { "&lt;" } else { "<" });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn opens_html(after: &str) -> bool {
    after.starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
}

/// The `!` before a `[`, every one of them: taking one from `!![` would leave
/// an image.
fn no_images(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c == '[' {
            out.truncate(out.trim_end_matches('!').len());
        }
        out.push(c);
    }
    out
}

/// What takes text off the page in Markdown's own syntax. A backslash before
/// a definition's `]:` makes it the text it looks like, and it still reads the
/// same. That goes for every `]:`, as a label can be anything and span lines.
/// A footnote's label takes a backslash as a letter, so its `[` is the one.
fn no_hiding(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        let rest = &text[at + c.len_utf8()..];
        let hides = (c == ']' && rest.starts_with(':')) || (c == '[' && rest.starts_with('^'));
        if hides && !escaping(out.as_bytes(), out.len()) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// [`fence_line`], for each line of `text`.
fn no_drawing(text: &str) -> String {
    text.split_inclusive('\n').map(fence_line).collect()
}

/// `line`, without what follows a fence unless it is one short word that
/// GitHub shows as code. The rest of a fence's line is on no page, and in a
/// language GitHub draws, text can be made as hidden as math can.
fn fence_line(line: &str) -> String {
    let marks = |c: char| " \t>-+*.)".contains(c) || c.is_ascii_digit();
    let fence = line.trim_start_matches(marks);
    let run = |mark: u8| fence.bytes().take_while(|c| *c == mark).count();
    let (ticks, tildes) = (run(TICK), run(b'~'));
    let end = ticks.max(tildes);
    let info = fence[end..].trim_matches([' ', '\t', '\n']);
    let spare = end < 3 || info.is_empty() || (ticks > 0 && info.contains(TICK as char));
    if spare || language(info) {
        return line.to_owned();
    }
    let upto = line.len() - fence.len() + end;
    let ending = if line.ends_with('\n') { "\n" } else { "" };
    format!("{}{ending}", &line[..upto])
}

/// `text` with a backslash in each row that would make a table of it. A row
/// may have more cells than the header, and those are on no page. Counting
/// cells means reading Markdown; a table costs nothing to show as its text.
fn no_tables(text: &str) -> String {
    let divides = |line: &str| {
        let row = line.trim_start_matches([' ', '\t', '>']);
        row.contains('-') && row.contains(['|', ':']) && row.chars().all(|c| "|-: \t\n".contains(c))
    };
    text.split_inclusive('\n')
        .map(|line| {
            if divides(line) {
                line.replacen('-', "\\-", 1)
            } else {
                line.to_owned()
            }
        })
        .collect()
}

fn language(info: &str) -> bool {
    info.len() <= LANGUAGE_BYTES
        && info
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"+#._-".contains(&c))
        && !DRAWN.iter().any(|d| d.eq_ignore_ascii_case(info))
}

/// A word to keep in code: its bytes, and the two backticks when it has them
/// already.
struct Hit {
    from: usize,
    start: usize,
    end: usize,
    to: usize,
}

/// Text outside code, neutral. A rewrite leaves its backticks escaped: what
/// is left of a span here would show `&lt;` and not `<`.
fn prose(text: &str, repo: &str, math: bool, out: &mut String) {
    let plain = no_images(&no_html(&no_entities(text)));
    let hits = hits(&plain, repo, math);
    if hits.is_empty() && no_hiding(&plain) == text {
        out.push_str(text);
        return;
    }
    let mut at = 0;
    for h in &hits {
        copy(&no_hiding(&plain[at..h.from]), out);
        wrap(&plain[h.start..h.end], out);
        at = h.to;
    }
    copy(&no_hiding(&plain[at..]), out);
}

/// Whether what ends at `end` of `b` ends in an unescaped backslash.
fn escaping(b: &[u8], end: usize) -> bool {
    b[..end].iter().rev().take_while(|c| **c == b'\\').count() % 2 == 1
}

/// Copies text between words, with its live backticks escaped.
fn copy(text: &str, out: &mut String) {
    for c in text.chars() {
        if c == TICK as char && !escaping(out.as_bytes(), out.len()) {
            out.push('\\');
        }
        out.push(c);
    }
}

fn wrap(word: &str, out: &mut String) {
    let b = out.as_bytes();
    if escaping(b, b.len()) {
        // The backslash would take the opening backtick.
        out.push('\\');
    } else if b.last() == Some(&TICK) && !escaping(b, b.len() - 1) {
        // Two backticks in a row are one run, which is not what closes here.
        out.push(' ');
    }
    out.push(TICK as char);
    out.push_str(word);
    out.push(TICK as char);
}

fn live_tick(b: &[u8], i: usize) -> bool {
    b[i] == TICK && !escaping(b, i)
}

/// The words of `text` to keep in code, in order, with `$` among them when
/// `math` says so. Each backtick serves one
/// word: in `` `@a`@b` `` the middle one has closed `@a` and opens nothing.
fn hits(text: &str, repo: &str, math: bool) -> Vec<Hit> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut taken = 0;
    let mut last = 0;
    let mut i = 0;
    while i < b.len() {
        // What follows a word is at a word's start too, as the backtick that
        // closes the word will make it.
        let after_word = i > 0 && i == last;
        let starts = in_word(b, i) && (i == 0 || after_word || !in_word(b, i - 1));
        let word = if starts {
            foreign_ref(&text[i..word_end(b, i)], repo).map(|len| i + len)
        } else {
            None
        };
        let dollars =
            (math && b[i] == b'$').then(|| i + b[i..].iter().take_while(|c| **c == b'$').count());
        let Some(end) = word.or(dollars).or_else(|| mention(b, i, after_word)) else {
            i += 1;
            continue;
        };
        let opens = i > taken
            && live_tick(b, i - 1)
            && !(i >= 2 && live_tick(b, i - 2))
            && b.get(end) == Some(&TICK)
            && b.get(end + 1) != Some(&TICK);
        let (from, to) = if opens { (i - 1, end + 1) } else { (i, end) };
        out.push(Hit {
            from,
            start: i,
            end,
            to,
        });
        taken = to;
        last = end;
        i = end;
    }
    out
}

fn ends_word(c: u8) -> bool {
    c.is_ascii_whitespace() || b"()[]<>{}\"'`,;|\\$".contains(&c)
}

/// Whether the byte at `i` is in a word as a reader has it. A backslash before
/// a punctuation mark is gone from the page, and GitHub looks for references
/// in what is on the page, so it joins what stands on both sides of it.
fn in_word(b: &[u8], i: usize) -> bool {
    let drops = |c: &u8| c.is_ascii_punctuation() && !ends_word(*c);
    !ends_word(b[i]) || (b[i] == b'\\' && !escaping(b, i) && b.get(i + 1).is_some_and(drops))
}

fn word_end(b: &[u8], i: usize) -> usize {
    (i..b.len()).find(|at| !in_word(b, *at)).unwrap_or(b.len())
}

fn same_repo(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// How much of `word` to keep in code, when it refers to another repository
/// anywhere. Every `#` and `github.com/` of it counts: what a reader takes for
/// a reference need not be the first one. It is read as on the page, without
/// its backslashes, and a backslash also keeps a word from being a plain link.
fn foreign_ref(word: &str, repo: &str) -> Option<usize> {
    let read = word.replace('\\', "");
    let lower = read.to_ascii_lowercase();
    let linked = lower
        .match_indices("github.com/")
        .any(|(at, found)| foreign_link(&read[at + found.len()..], repo));
    let named = (read.len() < word.len() || !plain_url(&lower))
        && read
            .match_indices('#')
            .any(|(at, _)| foreign_number(&read[..at], &read[at + 1..], repo));
    (linked || named).then(|| word.trim_end_matches(['.', ':', '!', '?', '\\']).len())
}

/// Whether `path`, what follows `github.com/`, is a page that leaves a
/// back-link on another repository.
fn foreign_link(path: &str, repo: &str) -> bool {
    let mut parts = path.split(['/', '?', '#']).filter(|p| !p.is_empty());
    let (Some(owner), Some(name), Some(kind)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    LINKED.iter().any(|k| k.eq_ignore_ascii_case(kind))
        && !same_repo(&format!("{owner}/{name}"), repo)
}

/// Whether the `#` between `before` and `after` numbers another repository's
/// issue.
fn foreign_number(before: &str, after: &str, repo: &str) -> bool {
    let in_name = |c: char| c.is_ascii_alphanumeric() || "._/-".contains(c);
    let name = &before[before.trim_end_matches(in_name).len()..];
    let owner = repo.split('/').next().unwrap_or(repo);
    let ours = name.is_empty() || same_repo(name, repo) || same_repo(name, owner);
    !ours && after.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether `word`, in lower case, is a link GitHub makes by itself: a `#` in
/// it is that page's, not a reference. It takes a real host: without one the
/// text stays text, and the rest of it can still be read as a reference.
fn plain_url(word: &str) -> bool {
    let Some(rest) = word
        .strip_prefix("https://")
        .or_else(|| word.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host.contains('.')
        && host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
}

fn login_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

/// Where the mention at `i` ends, if one is there. Only what reads as an
/// address, a word and a domain with a dot, is not one. A `_` before the `@`
/// can be emphasis that closes, and a word before it can turn into a link, a
/// commit or an issue: either way the mention then starts a text, and GitHub
/// takes it. `after_word` is the case of a word about to end a span. GitHub
/// reads word characters as ASCII, so `ä@a` is a mention.
fn mention(b: &[u8], i: usize, after_word: bool) -> Option<usize> {
    if b[i] != b'@' {
        return None;
    }
    let first = *b.get(i + 1)?;
    if !first.is_ascii_alphanumeric() && first != b'_' {
        return None;
    }
    let run = |at: usize| b[at..].iter().take_while(|c| login_char(**c)).count();
    let end = i + 1 + run(i + 1);
    let glued = i > 0 && !after_word && b[i - 1].is_ascii_alphanumeric();
    let domain = b.get(end) == Some(&b'.') && b.get(end + 1).is_some_and(u8::is_ascii_alphanumeric);
    if glued && domain {
        return None;
    }
    match b.get(end) {
        // A team: @org/name.
        Some(b'/') if run(end + 1) > 0 => Some(end + 1 + run(end + 1)),
        _ => Some(end),
    }
}

/// The two lines the server puts on top of a filed issue.
pub fn head() -> &'static str {
    HEAD
}

/// What is filed: the head, a blank line and the body.
pub fn filed_body(body: &str) -> String {
    format!("{HEAD}\n\n{body}")
}

/// `text` as one part of a URL's query.
pub(crate) fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// GitHub's own form with the text filled in, without the head. A URL past
/// `LINK_BYTES` leaves the body out, and the card says to paste it.
pub fn link(repo: &str, title: &str, body: &str) -> String {
    let short = format!(
        "https://github.com/{repo}/issues/new?title={}",
        encoded(title)
    );
    let long = format!("{short}&body={}", encoded(body));
    if long.len() > LINK_BYTES { short } else { long }
}
