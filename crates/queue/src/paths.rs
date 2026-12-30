//! The paths an issue says it changes, and where two such lists meet: the
//! one reading behind industry's overlap hold. The queue holds an issue
//! whose paths meet running work, and `industry-millwright overlap` names
//! what an issue would meet before it is readied. Pure functions.

/// What opens a list of paths in the factory's grammar:
/// `[paths: `lib/a.sh`, docs/ (new)]`.
const LIST: &str = "[paths:";

/// The marker such a list puts after a path that is to be created.
const NEW: &str = "(new)";

/// The info string of the block that a cycle of tehas 2.4 works from.
const SPEC: &str = "pi-spec v1";

/// The paths a body names, sorted, each once. Three forms are read. When a
/// body has a `[paths: ...]` list, or a `pi-spec v1` block whose scope names
/// a path, those two alone are read, as they say what the work changes and a
/// code span elsewhere may only mention a file:
///
/// - Each inline code span (text between matching backtick runs) that reads
///   as a path in the repository. A span is a path when it is made only of
///   letters, digits and `. _ - / + @`, holds no whitespace, and either has a
///   `/` or ends in a dot extension that starts with a letter
///   (`bootstrap.sh`, not `v0.18.0`). Spans over several lines (fenced
///   blocks) are not read.
/// - Each item of a `[paths: ...]` list, the form the factory's own hold
///   read, so a body written for it is held here too. A list ends at the
///   first `]` outside backticks, its items are split at the commas outside
///   backticks, and an item is trimmed of white space, a trailing ` (new)`
///   and its backticks. An item needs no slash or extension (`Makefile`): the
///   list says it is a path.
/// - Each of `scope.paths` in a `pi-spec v1` block, which is JSON. The
///   driver takes any text there, so a pattern (`src/**`) stands for the
///   folder it is in. Its `scope.out` says what the work leaves alone.
///
/// In all, a trailing `:<line>` is dropped and a leading `./` too. Absolute
/// and home paths (`/usr/...`, `~/...`) and URLs are not the repository's,
/// so they are not paths. A directory (`libexec/`, `crates/millwright`)
/// stands for the files under it, except a folder of fragments: see
/// [`meets`].
///
/// A span that says what the work leaves alone is not read: one after "Out
/// of scope" on its line, and one in the lines such a line or heading opens
/// (see [`out_of_scope`]). One body that fenced off "any file under `src/`"
/// held every other issue of its factory behind it (#1413).
pub fn paths(body: &str) -> Vec<String> {
    let scope = scope(body);
    let mut out: Vec<String> = if body.contains(LIST) || !scope.is_empty() {
        listed(body).filter_map(item).chain(scope).collect()
    } else {
        let fenced = out_of_scope(body);
        spans(body)
            .filter(|(at, _)| !fenced.iter().any(|r| r.contains(at)))
            .filter_map(|(_, span)| path(span))
            .collect()
    };
    out.sort();
    out.dedup();
    out
}

/// The JSON in a `pi-spec v1` block: one with a scope, or any other. Untagged,
/// so every part of it is read, and what the factory's reader refuses (a number
/// out of range, half a surrogate) is refused here too.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Block {
    Scoped(Spec),
    Other(serde::de::IgnoredAny),
}

#[derive(serde::Deserialize)]
struct Spec {
    scope: Scope,
}

#[derive(serde::Deserialize)]
struct Scope {
    paths: Vec<String>,
}

/// The paths in the scope of each `pi-spec v1` block of `body`. A block that is
/// not JSON, or has no list of paths, names none.
fn scope(body: &str) -> Vec<String> {
    spec_blocks(body)
        .into_iter()
        .filter_map(|block| match block? {
            Block::Scoped(spec) => Some(spec.scope.paths),
            Block::Other(_) => None,
        })
        .flatten()
        .filter_map(|path| scoped(&path))
        .collect()
}

/// A path of a scope, or the folder that a pattern is in; `None` for a pattern
/// at the root, which is in none. What a writer puts around a path in a
/// `[paths: ...]` list is taken off here too.
fn scoped(text: &str) -> Option<String> {
    let text = bare(text);
    let named = match text.find(['*', '?', '[', '{']) {
        Some(at) => &text[..=text[..at].rfind('/')?],
        None => text,
    };
    repo_path(named).map(str::to_owned)
}

/// Whether `body` has what a factory of tehas 2.4 starts an issue for: one
/// `pi-spec v1` block and no more, of valid JSON. What it holds is the driver's
/// to judge.
pub fn has_spec(body: &str) -> bool {
    matches!(spec_blocks(body).as_slice(), [Some(_)])
}

/// The JSON of each fenced block of `body` named [`SPEC`], `None` for one that
/// does not read, by what the factory's `spec_block` does (its
/// console/core/src/plan.rs; its comment says that tildes make no block, its
/// code takes them). One inside a longer fence is an example, a fence with no
/// name opens nothing, and a line of a fence inside a block is no part of it.
/// A line of dashes or stars at its start is a rule that pi-rukas writes there.
fn spec_blocks(body: &str) -> Vec<Option<Block>> {
    let mut out = Vec::new();
    let mut open: Option<(char, usize, bool, Vec<&str>)> = None;
    for line in body.lines() {
        match (fence(line), open.as_mut()) {
            (None, Some((_, _, _, lines))) => lines.push(line),
            (Some((ch, run, "")), Some((of, len, _, _))) if ch == *of && run >= *len => {
                if let Some((_, _, true, lines)) = open.take() {
                    let from = usize::from(lines.first().is_some_and(|l| rule(l)));
                    let mut text = &lines[from..];
                    // An empty line may hold what JSON takes for no space.
                    while let [first, rest @ ..] = text
                        && first.trim().is_empty()
                    {
                        text = rest;
                    }
                    while let [rest @ .., last] = text
                        && last.trim().is_empty()
                    {
                        text = rest;
                    }
                    out.push(serde_json::from_str(&text.join("\n")).ok());
                }
            }
            (Some((ch, run, info)), None) if !info.is_empty() => {
                open = Some((ch, run, info == SPEC, Vec::new()));
            }
            _ => {}
        }
    }
    out
}

/// The character, the length and the info string of a line that opens or
/// closes a fence.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let text = line.trim_start_matches(' ');
    let ch = text.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let info = text.trim_start_matches(ch);
    let run = text.len() - info.len();
    (line.len() - text.len() <= 3 && run >= 3).then(|| (ch, run, info.trim()))
}

/// A line of three dashes or stars, or more.
fn rule(line: &str) -> bool {
    let text = line.trim();
    text.len() >= 3 && text.chars().all(|c| matches!(c, '-' | '*'))
}

/// Each single-line code span of `body`, trimmed, with where its opening
/// backticks start.
fn spans(body: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut from = 0;
    std::iter::from_fn(move || {
        loop {
            let start = from + body[from..].find('`')?;
            let run = body[start..].bytes().take_while(|&b| b == b'`').count();
            let open = start + run;
            let Some(close) = closing(&body[open..], run) else {
                // A run with no match is text, as Markdown has it.
                from = open;
                continue;
            };
            let span = &body[open..open + close];
            from = open + close + run;
            if !span.contains('\n') {
                return Some((start, span.trim()));
            }
        }
    })
}

/// What a body marks as left alone, in either spelling, matched without case.
const OUT_OF_SCOPE: [&str; 2] = ["out of scope", "out-of-scope"];

/// The stretches of `body` that name what the work does not change, as byte
/// ranges:
///
/// - on a line that says "Out of scope", the rest of the line after it;
/// - after a heading that says it, every line up to the next heading;
/// - after such a line with nothing after the words but a colon, or whose
///   rest ends in a colon (a list follows), every line up to the next blank
///   line or heading.
fn out_of_scope(body: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut open: Option<(usize, bool)> = None;
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let text = line.trim_end_matches(['\n', '\r']);
        let heading = text.trim_start().starts_with('#');
        if let Some((from, to_heading)) = open {
            let ends = heading || (!to_heading && text.trim().is_empty());
            if ends {
                out.push(from..start);
                open = None;
            }
        }
        if open.is_some() {
            continue;
        }
        // ASCII lowering keeps every byte where it was, so an index into the
        // lowered line is one into the line.
        let lower = text.to_ascii_lowercase();
        let Some(i) = OUT_OF_SCOPE.iter().filter_map(|m| lower.find(m)).min() else {
            continue;
        };
        if heading {
            open = Some((at, true));
            continue;
        }
        out.push(start + i..at);
        let rest = text[i..]
            .split_once(':')
            .map_or("", |(_, r)| r)
            .trim()
            .trim_matches('*')
            .trim();
        if text[i..].contains(':') && (rest.is_empty() || rest.ends_with(':')) {
            open = Some((at, false));
        }
    }
    if let Some((from, _)) = open {
        out.push(from..body.len());
    }
    out
}

/// Where the next run of exactly `run` backticks starts in `text`.
fn closing(text: &str, run: usize) -> Option<usize> {
    let mut from = 0;
    loop {
        let at = from + text[from..].find('`')?;
        let len = text[at..].bytes().take_while(|&b| b == b'`').count();
        if len == run {
            return Some(at);
        }
        from = at + len;
    }
}

/// The raw items of every `[paths: ...]` list in `body`.
fn listed(body: &str) -> impl Iterator<Item = &str> {
    let mut rest = body;
    let mut items: Vec<&str> = Vec::new();
    while let Some(at) = rest.find(LIST) {
        rest = &rest[at + LIST.len()..];
        let mut quoted = false;
        let mut start = 0;
        let mut end = rest.len();
        for (i, ch) in rest.char_indices() {
            match ch {
                '`' => quoted = !quoted,
                ',' if !quoted => {
                    items.push(&rest[start..i]);
                    start = i + 1;
                }
                ']' if !quoted => {
                    end = i;
                    break;
                }
                _ => {}
            }
        }
        items.push(&rest[start..end]);
        rest = &rest[(end + 1).min(rest.len())..];
    }
    items.into_iter()
}

/// A list item as the path it names, or `None` when it names none.
fn item(raw: &str) -> Option<String> {
    repo_path(bare(raw)).map(str::to_owned)
}

/// `raw` without the space, the backticks and the ` (new)` around a path.
fn bare(raw: &str) -> &str {
    let mut s = raw.trim();
    loop {
        let before = s;
        s = s.trim();
        if let Some(t) = s.strip_suffix(NEW) {
            s = t;
        }
        if let Some(t) = s.strip_prefix('`').and_then(|t| t.strip_suffix('`')) {
            s = t;
        }
        if s == before {
            return s;
        }
    }
}

/// The prefixes of a git ref written as a span: `origin/main` names a
/// branch, not a folder of the repository.
const REFS: [&str; 3] = ["origin/", "upstream/", "refs/"];

/// A code span as a path, or `None` when it does not read as one. The
/// millwright reads a log line's words by the same rule. A git ref is not a
/// path: bodies quote `origin/main` to say what they were checked against,
/// and read as a path it met every other body that did (#1413).
pub fn path(span: &str) -> Option<String> {
    let p = repo_path(span)?;
    if REFS.iter().any(|r| p.starts_with(r)) {
        return None;
    }
    let last = p.rsplit('/').next().unwrap_or(p);
    let extension = last
        .rsplit_once('.')
        .map(|(stem, ext)| {
            !stem.is_empty()
                && ext.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        })
        .unwrap_or(false);
    (p.contains('/') || extension).then(|| p.to_owned())
}

/// `text` without a leading `./` or a trailing `:<line>`, when what is left
/// could be a path inside the repository.
fn repo_path(text: &str) -> Option<&str> {
    let mut p = text.strip_prefix("./").unwrap_or(text);
    if let Some((head, line)) = p.rsplit_once(':')
        && !line.is_empty()
        && line.bytes().all(|b| b.is_ascii_digit())
    {
        p = head;
    }
    if p.is_empty() || p.starts_with('/') {
        return None;
    }
    let allowed = |b: u8| b.is_ascii_alphanumeric() || b"._-/+@".contains(&b);
    if !p.bytes().all(allowed) || !p.bytes().any(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    Some(p)
}

/// The folders of per-change fragments: each change adds a file of its
/// own there (`changelog.d/<issue>.md`), and a release collects them.
const FRAGMENTS: [&str; 1] = ["changelog.d"];

/// Where `p` stands in a folder of [`FRAGMENTS`]: the folder itself, a file
/// in it, or neither.
#[derive(PartialEq)]
enum Fragment {
    Folder,
    File,
    No,
}

fn fragment(p: &str) -> Fragment {
    let mut parts = p.trim_end_matches('/').rsplit('/');
    let last = parts.next().unwrap_or("");
    if FRAGMENTS.contains(&last) {
        Fragment::Folder
    } else if parts.next().is_some_and(|dir| FRAGMENTS.contains(&dir)) {
        Fragment::File
    } else {
        Fragment::No
    }
}

/// `a` and `b` are the same path, or one is a directory the other is under:
/// `libexec/` and `libexec` both meet `libexec/work`.
///
/// A folder of fragments (`changelog.d/`) is the exception: each change
/// writes a file of its own there, so two paths in it meet only when they
/// are the same file, and the folder meets nothing. Else every change that
/// adds its fragment would meet every other, and the release's collector
/// that removes them, and hold a whole epic behind it (#1289).
pub fn meets(a: &str, b: &str) -> bool {
    match (fragment(a), fragment(b)) {
        (Fragment::Folder, _) | (_, Fragment::Folder) => return false,
        (Fragment::File, Fragment::File) => {
            return a.trim_end_matches('/') == b.trim_end_matches('/');
        }
        _ => {}
    }
    let under = |dir: &str, file: &str| {
        let dir = dir.trim_end_matches('/');
        file.len() > dir.len() && file.starts_with(dir) && file[dir.len()..].starts_with('/')
    };
    a.trim_end_matches('/') == b.trim_end_matches('/') || under(a, b) || under(b, a)
}

/// The paths where `ours` meets `theirs`, the deeper of each pair, sorted
/// and each once.
pub fn shared(ours: &[String], theirs: &[String]) -> Vec<String> {
    let mut out: Vec<String> = ours
        .iter()
        .flat_map(|a| {
            theirs.iter().filter(|b| meets(a, b)).map(move |b| {
                if b.len() > a.len() {
                    b.clone()
                } else {
                    a.clone()
                }
            })
        })
        .collect();
    out.sort();
    out.dedup();
    out
}
