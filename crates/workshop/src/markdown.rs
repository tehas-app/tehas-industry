//! Markdown as a GitHub comment writes it, rendered to HTML on the server:
//! the one Markdown renderer of the workshop's pages. The chat page shows
//! replies with it, the ticket page its logbook and the assistant's answers.
//!
//! The sanitiser is the renderer itself. Every run of text goes through
//! web-kit's one escape, so markup in the text is shown as that text; the
//! only elements are the ones this file writes, and a link goes to http and
//! https only. No HTML from the text, GitHub or a model reaches the page.

use web_kit::escape;

/// What a run of plain text may hold besides text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refs {
    /// Text alone.
    Plain,
    /// Each `#N` a link to that ticket's page of the same factory. The link
    /// is relative, `N`, so it works on every site the ticket page is
    /// served at: each serves ticket `n` at a base followed by `n`.
    Tickets,
    /// No link at all: a link or an address is shown as the text written.
    Unlinked,
}

/// `text` as HTML.
pub fn render(text: &str, refs: Refs) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = String::new();
    Renderer { refs }.blocks(&lines, 0, &mut out);
    out
}

/// A run of plain text as HTML, with no Markdown in it: escaped, and with
/// each `#N` a link where `refs` asks for them. The ticket page's chat says
/// a person's message and a line of the factory this way.
pub fn text(text: &str, refs: Refs) -> String {
    let mut out = String::new();
    match refs {
        Refs::Tickets => linked(text, &mut out),
        Refs::Plain | Refs::Unlinked => out.push_str(&escape(text)),
    }
    out
}

/// How deep quotes and lists nest, and inline marks inside each other.
/// Each level is a call, and text may hold thousands of `>`: on a worker's
/// stack that overflows, which aborts the whole workshop, not one answer.
/// Past this depth the rest is text, as plenty for anything written to be
/// read.
const DEPTH: usize = 16;

struct Renderer {
    refs: Refs,
}

/// A list item's first line: how far in it starts, whether it is numbered,
/// its number, and its text.
struct Item<'a> {
    indent: usize,
    ordered: bool,
    number: u64,
    rest: &'a str,
}

fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// `line` after up to three leading spaces; None after four or more.
fn indented(line: &str) -> Option<&str> {
    let rest = line.trim_start_matches(' ');
    (line.len() - rest.len() <= 3).then_some(rest)
}

/// The fence a code block opens with, ```` ``` ```` or `~~~`.
fn fence(line: &str) -> Option<&'static str> {
    let rest = indented(line)?;
    ["```", "~~~"].into_iter().find(|f| rest.starts_with(f))
}

/// A heading's level and text. `## C#` reads as `C`, as a run of `#` at
/// the end closes a heading.
fn heading(line: &str) -> Option<(usize, &str)> {
    let rest = indented(line)?;
    let text = rest.trim_start_matches('#');
    let level = rest.len() - text.len();
    if !(1..=6).contains(&level) || !text.starts_with(char::is_whitespace) {
        return None;
    }
    Some((level, text.trim().trim_end_matches('#').trim_end()))
}

/// Three or more of one of `-`, `*` or `_`, spaces between allowed.
fn rule(line: &str) -> bool {
    let Some(rest) = indented(line) else {
        return false;
    };
    let Some(c) = rest.chars().next().filter(|c| matches!(c, '-' | '*' | '_')) else {
        return false;
    };
    let marks: Vec<char> = rest.chars().filter(|c| !c.is_whitespace()).collect();
    marks.len() >= 3 && marks.iter().all(|m| *m == c)
}

/// A quoted line's text, after its `>` and one space.
fn quoted(line: &str) -> Option<&str> {
    let rest = indented(line)?.strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn item(line: &str) -> Option<Item<'_>> {
    let body = line.trim_start();
    let indent = line[..line.len() - body.len()].chars().count();
    let (ordered, number, after) = if let Some(after) = body.strip_prefix(['-', '*', '+']) {
        (false, 0, after)
    } else {
        let digits = body.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=9).contains(&digits) {
            return None;
        }
        let after = body[digits..].strip_prefix(['.', ')'])?;
        (true, body[..digits].parse().ok()?, after)
    };
    if !after.starts_with(char::is_whitespace) {
        return None;
    }
    Some(Item {
        indent,
        ordered,
        number,
        rest: after.trim_start(),
    })
}

fn row(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 2 && t.starts_with('|') && t.ends_with('|')
}

/// A table's second line: its cells are dashes, with a colon at either end.
fn divider(line: &str) -> bool {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').all(|cell| {
        let c = cell.trim();
        let c = c.strip_prefix(':').unwrap_or(c);
        let c = c.strip_suffix(':').unwrap_or(c);
        !c.is_empty() && c.bytes().all(|b| b == b'-')
    })
}

fn cells(line: &str) -> Vec<&str> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = t.strip_suffix('|').unwrap_or(t);
    t.split('|').map(str::trim).collect()
}

fn starts_block(line: &str) -> bool {
    fence(line).is_some()
        || heading(line).is_some()
        || rule(line)
        || quoted(line).is_some()
        || item(line).is_some()
}

/// What the inline Markdown at one place in a line is.
enum Inline<'a> {
    Code(&'a str),
    Strong(&'a str),
    Del(&'a str),
    Link(&'a str, &'a str),
    Url(&'a str),
    Em(&'a str),
}

/// Whether the byte before `i` is an ASCII letter or digit, which keeps a
/// `_` inside a word from starting emphasis.
fn word_before(b: &[u8], i: usize) -> bool {
    i > 0 && b[i - 1].is_ascii_alphanumeric()
}

fn word_at(b: &[u8], i: usize) -> bool {
    b.get(i).is_some_and(u8::is_ascii_alphanumeric)
}

/// Where the text of a span that opens at `from` may first end: one
/// character in, since a span holds at least one.
fn one_in(text: &str, from: usize) -> Option<usize> {
    text[from..].chars().next().map(|c| from + c.len_utf8())
}

/// `open`, text, `open` again: the first close after one character.
fn pair<'a>(text: &'a str, i: usize, open: &str) -> Option<(usize, &'a str)> {
    let from = i + open.len();
    if !text[i..].starts_with(open) {
        return None;
    }
    let first = one_in(text, from)?;
    let end = first + text[first..].find(open)?;
    Some((end + open.len(), &text[from..end]))
}

/// `__text__`, not inside a word on either side.
fn underscores(text: &str, i: usize) -> Option<(usize, &str)> {
    let b = text.as_bytes();
    if word_before(b, i) || !text[i..].starts_with("__") {
        return None;
    }
    let mut at = one_in(text, i + 2)?;
    while let Some(p) = text[at..].find("__") {
        let end = at + p;
        if !word_at(b, end + 2) {
            return Some((end + 2, &text[i + 2..end]));
        }
        at = end + 1;
    }
    None
}

/// `*text*` or `_text_`: text up to the next mark, with no space just
/// inside either mark.
fn single(text: &str, i: usize, mark: u8) -> Option<(usize, &str)> {
    let b = text.as_bytes();
    if b[i] != mark {
        return None;
    }
    let end = i + 1 + text[i + 1..].find(char::from(mark))?;
    let inner = &text[i + 1..end];
    let bare = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace());
    (bare(inner.chars().next()) && bare(inner.chars().next_back())).then_some((end + 1, inner))
}

/// `http://` or `https://` at `i`, and where what follows it starts.
fn scheme(text: &str, i: usize) -> Option<usize> {
    ["https://", "http://"]
        .into_iter()
        .find(|s| text[i..].starts_with(s))
        .map(|s| i + s.len())
}

/// `[text](https://...)`.
fn link(text: &str, i: usize) -> Option<(usize, &str, &str)> {
    if text.as_bytes()[i] != b'[' {
        return None;
    }
    let close = i + 1 + text[i + 1..].find(']')?;
    if close == i + 1 || !text[close..].starts_with("](") {
        return None;
    }
    let href = close + 2;
    let path = scheme(text, href)?;
    let len = text[path..]
        .find(|c: char| c.is_whitespace() || c == ')')
        .unwrap_or(text.len() - path);
    let end = path + len;
    if len == 0 || !text[end..].starts_with(')') {
        return None;
    }
    Some((end + 1, &text[i + 1..close], &text[href..end]))
}

/// A bare address of the web, without the stop or bracket that ends the
/// sentence around it.
fn url(text: &str, i: usize) -> Option<(usize, &str)> {
    let path = scheme(text, i)?;
    let run = text[path..]
        .find(|c: char| c.is_whitespace() || c == '<' || c == '>')
        .map_or(text.len(), |n| path + n);
    let (last, c) = text[path..run]
        .char_indices()
        .rev()
        .find(|(_, c)| !".,;:!?)]'\"".contains(*c))?;
    let end = path + last + c.len_utf8();
    Some((end, &text[i..end]))
}

/// The inline Markdown that starts at `i`, and where it ends. The forms are
/// tried in this order, so `**` is strong before it is two `*`.
fn inline_at(text: &str, i: usize) -> Option<(usize, Inline<'_>)> {
    let b = text.as_bytes();
    if b[i] == b'`' {
        let end = i + 1 + text[i + 1..].find('`')?;
        return (end > i + 1).then(|| (end + 1, Inline::Code(&text[i + 1..end])));
    }
    if let Some((end, t)) = pair(text, i, "**").or_else(|| underscores(text, i)) {
        return Some((end, Inline::Strong(t)));
    }
    if let Some((end, t)) = pair(text, i, "~~") {
        return Some((end, Inline::Del(t)));
    }
    if let Some((end, t, href)) = link(text, i) {
        return Some((end, Inline::Link(t, href)));
    }
    if let Some((end, u)) = url(text, i) {
        return Some((end, Inline::Url(u)));
    }
    if let Some((end, t)) = single(text, i, b'*') {
        return Some((end, Inline::Em(t)));
    }
    if !word_before(b, i)
        && let Some((end, t)) = single(text, i, b'_')
        && !word_at(b, end)
    {
        return Some((end, Inline::Em(t)));
    }
    None
}

fn anchor(href: &str, out: &mut String) {
    out.push_str("<a href=\"");
    out.push_str(&escape(href));
    out.push_str("\" target=\"_blank\" rel=\"noopener noreferrer\">");
}

/// What may stand just before a `#N`. Anything else makes it part of
/// something bigger: a URL's fragment, another repository's issue, an
/// entity. Kept with kit.js's `linked`, which says the same of text the
/// page writes itself.
fn may_precede(c: char) -> bool {
    c.is_whitespace() || "([{\"',;:".contains(c)
}

fn may_follow(c: char) -> bool {
    !(c.is_alphanumeric() || "_/#-".contains(c))
}

/// `text`, escaped, with each `#N` a link to that ticket's page.
fn linked(text: &str, out: &mut String) {
    let b = text.as_bytes();
    let (mut from, mut at) = (0, 0);
    while let Some(p) = text[at..].find('#') {
        let hash = at + p;
        let digits = b[hash + 1..]
            .iter()
            .take(9)
            .take_while(|d| d.is_ascii_digit())
            .count();
        if digits == 0 || b[hash + 1] == b'0' {
            at = hash + 1;
            continue;
        }
        let end = hash + 1 + digits;
        let before = text[..hash].chars().next_back().is_none_or(may_precede);
        let after = text[end..].chars().next().is_none_or(may_follow);
        if before && after {
            out.push_str(&escape(&text[from..hash]));
            let n = &text[hash + 1..end];
            out.push_str(&format!("<a href=\"{n}\">#{n}</a>"));
            from = end;
        }
        at = end;
    }
    out.push_str(&escape(&text[from..]));
}

impl Renderer {
    fn plain(&self, text: &str, in_link: bool, out: &mut String) {
        if self.refs == Refs::Tickets && !in_link {
            linked(text, out);
        } else {
            out.push_str(&escape(text));
        }
    }

    /// One line's inline Markdown. Inside a link's text no other link is
    /// made, since a link cannot hold one.
    fn inline(&self, text: &str, in_link: bool, depth: usize, out: &mut String) {
        if depth >= DEPTH {
            self.plain(text, in_link, out);
            return;
        }
        let (mut from, mut i) = (0, 0);
        while i < text.len() {
            let Some((end, what)) = inline_at(text, i) else {
                i += text[i..].chars().next().map_or(1, char::len_utf8);
                continue;
            };
            self.plain(&text[from..i], in_link, out);
            match what {
                Inline::Link(..) | Inline::Url(_) if self.refs == Refs::Unlinked => {
                    out.push_str(&escape(&text[i..end]));
                }
                Inline::Code(t) => {
                    out.push_str("<code>");
                    out.push_str(&escape(t));
                    out.push_str("</code>");
                }
                Inline::Strong(t) => self.wrap("strong", t, in_link, depth + 1, out),
                Inline::Del(t) => self.wrap("del", t, in_link, depth + 1, out),
                Inline::Em(t) => self.wrap("em", t, in_link, depth + 1, out),
                Inline::Link(t, href) if !in_link => {
                    anchor(href, out);
                    self.inline(t, true, depth + 1, out);
                    out.push_str("</a>");
                }
                Inline::Link(t, _) => self.inline(t, true, depth + 1, out),
                Inline::Url(u) if !in_link => {
                    anchor(u, out);
                    out.push_str(&escape(u));
                    out.push_str("</a>");
                }
                Inline::Url(u) => out.push_str(&escape(u)),
            }
            (from, i) = (end, end);
        }
        self.plain(&text[from..], in_link, out);
    }

    fn wrap(&self, tag: &str, text: &str, in_link: bool, depth: usize, out: &mut String) {
        out.push_str(&format!("<{tag}>"));
        self.inline(text, in_link, depth, out);
        out.push_str(&format!("</{tag}>"));
    }

    /// Lines of a paragraph keep their breaks, as a GitHub comment does.
    fn with_breaks(&self, lines: &[&str], out: &mut String) {
        for (n, l) in lines.iter().enumerate() {
            if n > 0 {
                out.push_str("<br>");
            }
            self.inline(l, false, 0, out);
        }
    }

    /// A list from `lines[i]` on, its items nested by indent. Returns the
    /// index of the first line after it. At the deepest list, a deeper item
    /// goes on with the item before it, as text.
    fn list(&self, lines: &[&str], mut i: usize, depth: usize, out: &mut String) -> usize {
        let Some(first) = item(lines[i]) else {
            return i + 1;
        };
        let (indent, ordered) = (first.indent, first.ordered);
        let tag = if ordered { "ol" } else { "ul" };
        if ordered && first.number != 1 {
            out.push_str(&format!("<ol start=\"{}\">", first.number));
        } else {
            out.push_str(&format!("<{tag}>"));
        }
        let mut open = false;
        let mut text: Vec<&str> = Vec::new();
        let close = |text: &mut Vec<&str>, open: bool, out: &mut String| {
            if open && !text.is_empty() {
                self.with_breaks(text, out);
            }
            text.clear();
        };
        while i < lines.len() {
            let line = lines[i];
            if blank(line) {
                let next = lines.get(i + 1).and_then(|l| item(l));
                if next.is_some_and(|m| m.indent >= indent) {
                    i += 1;
                    continue;
                }
                break;
            }
            let m = item(line);
            if let Some(m) = &m {
                if m.indent > indent && open {
                    if depth + 1 >= DEPTH {
                        text.push(line.trim());
                        i += 1;
                        continue;
                    }
                    close(&mut text, open, out);
                    i = self.list(lines, i, depth + 1, out);
                    continue;
                }
                if m.indent == indent && m.ordered == ordered {
                    close(&mut text, open, out);
                    if open {
                        out.push_str("</li>");
                    }
                    out.push_str("<li>");
                    open = true;
                    text.push(m.rest);
                    i += 1;
                    continue;
                }
            }
            // Any other line goes on with the item, as in Markdown.
            if m.is_some() || starts_block(line) {
                break;
            }
            text.push(line.trim());
            i += 1;
        }
        close(&mut text, open, out);
        if open {
            out.push_str("</li>");
        }
        out.push_str(&format!("</{tag}>"));
        i
    }

    /// Blocks `depth` quotes and lists in. At the deepest, a quote is a
    /// paragraph of its text, `>` and all.
    fn blocks(&self, lines: &[&str], depth: usize, out: &mut String) {
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            if blank(line) {
                i += 1;
                continue;
            }
            if let Some(f) = fence(line) {
                let mut body = Vec::new();
                i += 1;
                while i < lines.len() && !lines[i].trim().starts_with(f) {
                    body.push(lines[i]);
                    i += 1;
                }
                i += 1;
                out.push_str("<pre><code>");
                out.push_str(&escape(&body.join("\n")));
                out.push_str("</code></pre>");
                continue;
            }
            if let Some((level, text)) = heading(line) {
                let tag = if level <= 2 { "h3" } else { "h4" };
                self.wrap(tag, text, false, 0, out);
                i += 1;
                continue;
            }
            if rule(line) {
                out.push_str("<hr>");
                i += 1;
                continue;
            }
            if depth + 1 < DEPTH && quoted(line).is_some() {
                let mut body = Vec::new();
                while let Some(q) = lines.get(i).and_then(|l| quoted(l)) {
                    body.push(q);
                    i += 1;
                }
                out.push_str("<blockquote>");
                self.blocks(&body, depth + 1, out);
                out.push_str("</blockquote>");
                continue;
            }
            if item(line).is_some() {
                i = self.list(lines, i, depth + 1, out);
                continue;
            }
            if row(line) && lines.get(i + 1).is_some_and(|l| divider(l)) {
                let head = cells(line);
                out.push_str("<div class=\"table\"><table><thead><tr>");
                for c in &head {
                    self.wrap("th", c, false, 0, out);
                }
                out.push_str("</tr></thead><tbody>");
                i += 2;
                while i < lines.len() && row(lines[i]) {
                    let r = cells(lines[i]);
                    out.push_str("<tr>");
                    for j in 0..head.len() {
                        self.wrap("td", r.get(j).copied().unwrap_or(""), false, 0, out);
                    }
                    out.push_str("</tr>");
                    i += 1;
                }
                out.push_str("</tbody></table></div>");
                continue;
            }
            let mut para = Vec::new();
            while i < lines.len()
                && !blank(lines[i])
                && (para.is_empty() || !starts_block(lines[i]))
            {
                para.push(lines[i]);
                i += 1;
            }
            out.push_str("<p>");
            self.with_breaks(&para, out);
            out.push_str("</p>");
        }
    }
}
