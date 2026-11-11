//! The paths an issue says it changes, and where two such lists meet: the
//! one reading behind industry's overlap hold. The queue holds an issue
//! whose paths meet running work, and `industry-millwright overlap` names
//! what an issue would meet before it is readied. Pure functions.

/// What opens a list of paths in the factory's grammar:
/// `[paths: `lib/a.sh`, docs/ (new)]`.
const LIST: &str = "[paths:";

/// The marker such a list puts after a path that is to be created.
const NEW: &str = "(new)";

/// The paths a body names, sorted, each once. Two forms are read, and when
/// a body has a `[paths: ...]` list only the lists are read, as they say
/// what the work changes and a code span elsewhere may only mention a file:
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
///
/// In both, a trailing `:<line>` is dropped and a leading `./` too. Absolute
/// and home paths (`/usr/...`, `~/...`) and URLs are not the repository's,
/// so they are not paths. A directory (`libexec/`, `crates/millwright`)
/// stands for the files under it: see [`meets`].
pub fn paths(body: &str) -> Vec<String> {
    let mut out: Vec<String> = if body.contains(LIST) {
        listed(body).filter_map(item).collect()
    } else {
        spans(body).filter_map(path).collect()
    };
    out.sort();
    out.dedup();
    out
}

fn spans(body: &str) -> impl Iterator<Item = &str> {
    let mut rest = body;
    std::iter::from_fn(move || {
        loop {
            let start = rest.find('`')?;
            let run = rest[start..].bytes().take_while(|&b| b == b'`').count();
            let after = &rest[start + run..];
            let Some(close) = closing(after, run) else {
                // A run with no match is text, as Markdown has it.
                rest = after;
                continue;
            };
            let span = &after[..close];
            rest = &after[close + run..];
            if !span.contains('\n') {
                return Some(span.trim());
            }
        }
    })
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
            break;
        }
    }
    repo_path(s).map(str::to_owned)
}

/// A code span as a path, or `None` when it does not read as one. The
/// millwright reads a log line's words by the same rule.
pub fn path(span: &str) -> Option<String> {
    let p = repo_path(span)?;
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

/// `a` and `b` are the same path, or one is a directory the other is under:
/// `libexec/` and `libexec` both meet `libexec/work`.
pub fn meets(a: &str, b: &str) -> bool {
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
