//! Overlap: which running cycles, readied issues and open pull requests
//! change the files an issue names, so the millwright queues the issue
//! behind them instead of readying it into a conflict. It reads only GitHub; the rules are pure
//! functions here.

/// What GitHub says of the line, as [`overlap`] needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    /// The body of the issue that may be readied.
    pub body: String,
    /// Open issues labelled `tehas:running`.
    pub running: Vec<Running>,
    /// Open issues labelled `tehas:ready`: queued, and may start beside
    /// the issue once it is readied too.
    pub ready: Vec<Running>,
    /// Open pull requests.
    pub pulls: Vec<Pull>,
}

/// An open issue ahead of the one checked, with its body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub number: u64,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    /// The changed files.
    pub files: Vec<String>,
    /// The issues it closes.
    pub closes: Vec<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Running,
    Ready,
    Pull,
}

/// A running cycle, a readied issue or an open pull request whose paths
/// meet the issue's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub number: u64,
    pub shared: Vec<String>,
}

impl Found {
    /// One line of `industry-millwright overlap`.
    pub fn line(&self) -> String {
        let kind = match self.kind {
            Kind::Running => "running",
            Kind::Ready => "ready",
            Kind::Pull => "pull",
        };
        format!("{kind} #{} {}", self.number, self.shared.join(" "))
    }
}

/// The paths a body names: each inline code span (text between matching
/// backtick runs) that reads as a path in the repository. A span is a path
/// when it is made only of letters, digits and `. _ - / + @`, holds no
/// whitespace, and either has a `/` or ends in a dot extension that starts
/// with a letter (`bootstrap.sh`, not `v0.18.0`). A trailing `:<line>` is
/// dropped and a leading `./` too. Absolute and home paths (`/usr/...`,
/// `~/...`) and URLs are not the repository's, so they are not paths. A
/// directory (`libexec/`, `crates/millwright`) stands for the files under
/// it: see [`meets`]. Spans over several lines (fenced blocks) are not
/// read. The paths come back sorted, each once.
pub fn paths(body: &str) -> Vec<String> {
    let mut out: Vec<String> = spans(body).filter_map(path).collect();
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

pub(crate) fn path(span: &str) -> Option<String> {
    let mut p = span.strip_prefix("./").unwrap_or(span);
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

/// Each running cycle, readied issue and open pull request whose paths
/// meet those `issue`'s body names. An issue's paths are its body's and the
/// changed files of the open pull requests that close it; those pull
/// requests are not listed again. An issue both running and ready is listed
/// as running. The issue itself and the pull requests that close it are
/// left out: they are its own work, not the change ahead.
pub fn overlap(issue: u64, line: &Line) -> Vec<Found> {
    let ours = paths(&line.body);
    if ours.is_empty() {
        return Vec::new();
    }
    let is_running = |n: u64| line.running.iter().any(|r| r.number == n);
    let ahead: Vec<(Kind, &Running)> = line
        .running
        .iter()
        .map(|r| (Kind::Running, r))
        .chain(
            line.ready
                .iter()
                .filter(|r| !is_running(r.number))
                .map(|r| (Kind::Ready, r)),
        )
        .filter(|(_, r)| r.number != issue)
        .collect();
    let mut found = Vec::new();
    for (kind, r) in &ahead {
        let mut theirs = paths(&r.body);
        for p in line.pulls.iter().filter(|p| p.closes.contains(&r.number)) {
            theirs.extend(p.files.iter().cloned());
        }
        let shared = shared(&ours, &theirs);
        if !shared.is_empty() {
            found.push(Found {
                kind: *kind,
                number: r.number,
                shared,
            });
        }
    }
    for p in &line.pulls {
        let taken =
            p.closes.contains(&issue) || ahead.iter().any(|(_, r)| p.closes.contains(&r.number));
        if taken {
            continue;
        }
        let shared = shared(&ours, &p.files);
        if !shared.is_empty() {
            found.push(Found {
                kind: Kind::Pull,
                number: p.number,
                shared,
            });
        }
    }
    found
}
