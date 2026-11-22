//! The inventory of a factory's product (issue #658, part 1): count its
//! modules and rank the old ones, so a later work order can bring the top
//! one to how the product is built today.
//!
//! Everything here is pure (AGENTS.md rule 4): no network, clock or files.
//! [`read`] runs git against a local clone and hands its answers to these
//! functions; the caller passes the time. [`factory`] is the command's
//! edge: a factory of the settings, its clone and its record on disk.

pub mod factory;
pub mod read;
pub mod sent;

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

/// Unix time in seconds.
pub type Seconds = i64;

const DAY: Seconds = 86_400;

/// The root module: files that sit at the top of the repository.
pub const ROOT: &str = ".";

/// One module of the product at the commit read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Module {
    /// Its directory, relative to the repository, or [`ROOT`].
    pub path: String,
    /// The files in it, text or not.
    pub files: u32,
    /// The lines of its text files.
    pub lines: u64,
    /// When the newest commit that touched it was made. None when no
    /// commit that is not a merge touched it.
    pub last_commit: Option<Seconds>,
    /// The commits that touched it in the window ([`WINDOW_DAYS`]).
    pub recent_commits: u32,
    /// How many other modules name it in their text: its directory's name,
    /// with `-` and `_` taken as one. A rough sign that something reads it.
    pub referenced_by: u32,
}

/// The days back that [`Module::recent_commits`] counts.
pub const WINDOW_DAYS: Seconds = 90;

/// What [`rank`] says of a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// Bring it to how the product is built today.
    Remanufacture,
    /// Nothing has touched it in a long time and nothing names it: report it
    /// for removal, do not remanufacture it.
    Remove,
}

/// How [`rank`] decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The idle days after which a module that nothing names is a removal
    /// candidate.
    pub remove_after_days: Seconds,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            remove_after_days: 365,
        }
    }
}

/// A module with its place in the ranking.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ranked {
    #[serde(flatten)]
    pub module: Module,
    /// Whole days since its last commit; 0 when that is not known.
    pub idle_days: Seconds,
    /// Idle days times lines: old and large ranks high.
    pub score: u64,
    pub verdict: Verdict,
    /// The backlog issue the module was sent as, while it is unchanged
    /// since ([`sent::mark`]). None from [`rank`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sent: Option<u64>,
}

/// The modules ranked: remanufacture candidates first, highest score first,
/// then removal candidates, longest idle first. Ties go by more lines, then
/// by path, so the order never depends on the input's.
///
/// A module whose last commit is unknown counts as touched `now`: it is never
/// called old on a guess. The root is never a removal candidate, as it holds
/// what the build itself reads.
pub fn rank(modules: &[Module], now: Seconds, rule: Rule) -> Vec<Ranked> {
    let mut ranked: Vec<Ranked> = modules
        .iter()
        .map(|m| {
            let idle_days = m.last_commit.map_or(0, |t| (now - t).max(0) / DAY);
            let remove =
                m.path != ROOT && m.referenced_by == 0 && idle_days >= rule.remove_after_days;
            Ranked {
                module: m.clone(),
                idle_days,
                score: u64::try_from(idle_days)
                    .unwrap_or(0)
                    .saturating_mul(m.lines),
                verdict: if remove {
                    Verdict::Remove
                } else {
                    Verdict::Remanufacture
                },
                sent: None,
            }
        })
        .collect();
    ranked.sort_by(|a, b| {
        (a.verdict == Verdict::Remove)
            .cmp(&(b.verdict == Verdict::Remove))
            .then(match a.verdict {
                Verdict::Remanufacture => b.score.cmp(&a.score),
                Verdict::Remove => b.idle_days.cmp(&a.idle_days),
            })
            .then(b.module.lines.cmp(&a.module.lines))
            .then(a.module.path.cmp(&b.module.path))
    });
    ranked
}

/// The module a file belongs to: its directory, cut at `depth` levels.
/// A file at the top belongs to [`ROOT`].
pub fn module_of(path: &str, depth: u8) -> &str {
    let Some((dir, _)) = path.rsplit_once('/') else {
        return ROOT;
    };
    match dir.match_indices('/').nth(usize::from(depth.max(1)) - 1) {
        Some((i, _)) => &dir[..i],
        None => dir,
    }
}

/// The newest release tag, `vX.Y.Z`, among `tags`. Anything else, a
/// pre-release among them, is not a release.
pub fn newest_tag<'a>(tags: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    tags.into_iter()
        .filter_map(|t| version(t).map(|v| (v, t)))
        .max()
        .map(|(_, t)| t)
}

fn version(tag: &str) -> Option<(u64, u64, u64)> {
    let mut parts = tag.strip_prefix('v')?.split('.');
    let mut next = || {
        let p = parts.next()?;
        (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .then(|| p.parse().ok())
            .flatten()
    };
    let v = (next()?, next()?, next()?);
    parts.next().is_none().then_some(v)
}

/// `owner/name` of a GitHub remote URL: https, ssh, or scp-like.
pub fn repo_of_url(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let (owner, name) = rest.split_once('/')?;
    let ok = |p: &str| {
        !p.is_empty()
            && p != "."
            && p != ".."
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
    };
    (ok(owner) && ok(name)).then(|| format!("{owner}/{name}"))
}

/// One commit of `git log -z --format=%x01%ct --name-only`: its time and the
/// paths it touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub time: Seconds,
    pub paths: Vec<String>,
}

/// The commits of `git log -z --format=%x01%ct --name-only`, or None when
/// the output is not that.
pub fn parse_log(out: &[u8]) -> Option<Vec<Commit>> {
    let mut commits: Vec<Commit> = Vec::new();
    for field in out.split(|&b| b == 0) {
        if let Some(time) = field.strip_prefix(b"\x01") {
            let time = std::str::from_utf8(time).ok()?.trim().parse().ok()?;
            commits.push(Commit {
                time,
                paths: Vec::new(),
            });
            continue;
        }
        let path = field.strip_prefix(b"\n").unwrap_or(field);
        if path.is_empty() {
            continue;
        }
        commits
            .last_mut()?
            .paths
            .push(String::from_utf8_lossy(path).into_owned());
    }
    Some(commits)
}

/// Per module of `modules`, its newest commit time and the commits made at
/// or after `since`, from `commits`. Paths of modules that are gone are left
/// out.
pub fn history(
    modules: &BTreeSet<String>,
    commits: &[Commit],
    depth: u8,
    since: Seconds,
) -> BTreeMap<String, (Option<Seconds>, u32)> {
    let mut seen: BTreeMap<String, (Option<Seconds>, u32)> =
        modules.iter().map(|m| (m.clone(), (None, 0))).collect();
    for c in commits {
        let touched: BTreeSet<&str> = c.paths.iter().map(|p| module_of(p, depth)).collect();
        for m in touched {
            if let Some((last, recent)) = seen.get_mut(m) {
                *last = Some(last.map_or(c.time, |l| l.max(c.time)));
                if c.time >= since {
                    *recent += 1;
                }
            }
        }
    }
    seen
}

/// A file's content as the inventory counts it: None when it is binary (a
/// NUL in its first 8000 bytes, git's own test), else its lines.
pub fn lines_of(content: &[u8]) -> Option<u64> {
    if content[..content.len().min(8000)].contains(&0) {
        return None;
    }
    let newlines = content.iter().filter(|&&b| b == b'\n').count() as u64;
    Some(newlines + u64::from(!content.is_empty() && !content.ends_with(b"\n")))
}

/// The words of a text, as module names are matched against it: runs of
/// letters, digits, `-` and `_`, with `-` taken as `_`.
pub fn words(content: &[u8]) -> impl Iterator<Item = String> + '_ {
    content
        .split(|&b| !(b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .filter(|w| !w.is_empty())
        .map(|w| {
            w.iter()
                .map(|&b| if b == b'-' { '_' } else { char::from(b) })
                .collect()
        })
}

/// The name a module is matched by in [`words`]: its last directory, with
/// `-` taken as `_`. None for [`ROOT`].
pub fn name_of(module: &str) -> Option<String> {
    (module != ROOT).then(|| {
        module
            .rsplit('/')
            .next()
            .unwrap_or(module)
            .replace('-', "_")
    })
}

/// The whole inventory as `industry remanufacture count` prints it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Report {
    pub factory: String,
    /// `owner/name` of the product.
    pub repo: String,
    /// What was read: a release tag, or the default branch.
    pub at: At,
    /// The module depth the factory sets.
    pub depth: u8,
    /// When the inventory was taken.
    pub now: Seconds,
    pub modules: Vec<Ranked>,
}

/// The commit an inventory read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct At {
    /// `tag` or `branch`.
    pub kind: &'static str,
    /// The tag, or the branch's name.
    pub name: String,
    pub commit: String,
}

/// The report as a plain table, one module a line.
pub fn table(r: &Report) -> String {
    let mut out = format!(
        "{} ({}) at {} {} ({}), modules {} levels deep\n",
        r.factory,
        r.repo,
        r.at.kind,
        r.at.name,
        &r.at.commit[..r.at.commit.len().min(12)],
        r.depth
    );
    let width = r
        .modules
        .iter()
        .map(|m| m.module.path.len())
        .max()
        .unwrap_or(0)
        .max("module".len());
    out.push_str(&format!(
        "{:>4}  {:<width$}  {:>8}  {:>6}  {:<10}  {:>5}  {:>4}  {:<13}  {}\n",
        "rank", "module", "lines", "files", "last", "90d", "refs", "verdict", "sent"
    ));
    for (i, m) in r.modules.iter().enumerate() {
        let last = m
            .module
            .last_commit
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
            .map_or_else(|| "-".to_owned(), |d| d.format("%Y-%m-%d").to_string());
        let verdict = match m.verdict {
            Verdict::Remanufacture => "remanufacture",
            Verdict::Remove => "remove",
        };
        let sent = m.sent.map_or_else(String::new, |n| format!("#{n}"));
        let row = format!(
            "{:>4}  {:<width$}  {:>8}  {:>6}  {:<10}  {:>5}  {:>4}  {:<13}  {}",
            i + 1,
            m.module.path,
            m.module.lines,
            m.module.files,
            last,
            m.module.recent_commits,
            m.module.referenced_by,
            verdict,
            sent
        );
        out.push_str(row.trim_end());
        out.push('\n');
    }
    out
}
