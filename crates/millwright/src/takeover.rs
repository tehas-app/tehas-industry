//! Takeover: a cycle built its change and stopped on a failure outside it, so
//! the change moves to a new branch off the default branch and a person's
//! session opens the pull request. This reads the factory's kept workspace
//! over SSH, applies the work in a worktree of its own beside the local
//! checkout, runs the checks and prints the pull request's text. It pushes
//! nothing and opens nothing.
//!
//! GAP: the kept workspace is the factory's files, not its API, which has no
//! way to get this work out. A factory with the API feature `finish` opens
//! the pull request itself when asked on the issue, which is the chat's path.
//!
//! The rules are pure functions here: [`choose`], [`test_files`],
//! [`classify`] and [`render_pr`].

use std::ffi::OsString;
use std::fmt::Write as _;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::bounded::{self, Kill};
use crate::overlap;

/// Applied, the checks passed, and the failure is outside the change.
pub const APPLIED: u8 = 0;
/// Applied, but a check failed or could not run.
pub const CHECKS_FAILED: u8 = 1;
/// The patch did not apply. Nothing is kept.
pub const CONFLICT: u8 = 2;
/// The cycle still runs, the work could not be read, there is none, or it is
/// already on the default branch.
pub const UNREADABLE: u8 = 3;
/// The local checkout could not take the work. Nothing of this run is kept.
pub const CHECKOUT: u8 = 4;
/// Applied and the checks passed, but the failure is not shown to be outside,
/// or the cycle left a pull request.
pub const NOT_SHOWN: u8 = 5;
/// A setting is missing, or the checkout is of another repository.
pub const SETTINGS: u8 = 78;

/// Lines of a failed check's output the report keeps.
const TAIL: usize = 20;
/// Failing lines the pull request's text shows. Only the text is cut: the rules
/// read them all.
const SHOWN: usize = 40;

/// How long one script on the host gets. The read runs git over each kept
/// worktree, which takes seconds; a stalled one is ended here, as ssh's own
/// keepalive ends only a peer that stops answering.
const SSH_BOUND: Duration = Duration::from_secs(300);
/// How long one local git call gets, a fetch included.
const GIT_BOUND: Duration = Duration::from_secs(60);
/// How long one check gets when `MW_TAKEOVER_CHECK_SECONDS` is unset.
pub const CHECK_BOUND: Duration = Duration::from_secs(1800);
/// The most `MW_TAKEOVER_CHECK_SECONDS` may be: four hours.
const CHECK_BOUND_MAX: u64 = 14_400;

/// The bound on one check, from `MW_TAKEOVER_CHECK_SECONDS`: whole seconds
/// from 1 to 14400, [`CHECK_BOUND`] when unset. Any other value is an error.
pub fn check_bound(value: Option<&str>) -> Result<Duration, String> {
    let Some(v) = value else {
        return Ok(CHECK_BOUND);
    };
    v.parse::<u64>()
        .ok()
        .filter(|s| (1..=CHECK_BOUND_MAX).contains(s))
        .map(Duration::from_secs)
        .ok_or(format!(
            "MW_TAKEOVER_CHECK_SECONDS is {v:?}, not whole seconds from 1 to {CHECK_BOUND_MAX}"
        ))
}

/// The factory's host, as this module needs it.
pub trait Host {
    /// Runs `script` as the factory's user with its settings loaded, and
    /// answers its stdout. A script that fails or a host that does not
    /// answer is an error.
    fn run(&self, script: &str) -> Result<Vec<u8>, String>;
}

/// `ssh` with the options of the tehas adapter. The key is a path, so no
/// secret reaches a command line (rule 5).
pub struct Ssh {
    host: String,
    user: String,
    key: Option<String>,
}

impl Ssh {
    /// From `MW_SSH_HOST`, `MW_SSH_USER` and the optional `MW_SSH_KEY`.
    pub fn from_env() -> Result<Ssh, String> {
        let need = |v: &str| {
            std::env::var(v)
                .ok()
                .filter(|s| !s.is_empty())
                .ok_or(format!("takeover needs {v}"))
        };
        let key = std::env::var("MW_SSH_KEY")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|k| match (k.strip_prefix('~'), std::env::var("HOME")) {
                (Some(rest), Ok(home)) => format!("{home}{rest}"),
                _ => k,
            });
        Ok(Ssh {
            host: need("MW_SSH_HOST")?,
            user: need("MW_SSH_USER")?,
            key,
        })
    }

    fn args(&self, script: &str) -> Vec<String> {
        let mut a: Vec<String> = ["-l", &self.user]
            .iter()
            .chain(&["-o", "BatchMode=yes", "-o", "ConnectTimeout=20"])
            .chain(&[
                "-o",
                "ServerAliveInterval=60",
                "-o",
                "ServerAliveCountMax=4",
            ])
            .map(|s| (*s).to_owned())
            .collect();
        if let Some(key) = &self.key {
            a.extend(["-i".into(), key.clone()]);
            a.extend(["-o".into(), "IdentitiesOnly=yes".into()]);
        }
        a.push(self.host.clone());
        a.push(format!("source ~/tehas/env.sh; {script}"));
        a
    }
}

impl Host for Ssh {
    fn run(&self, script: &str) -> Result<Vec<u8>, String> {
        let mut ssh = Command::new("ssh");
        ssh.args(self.args(script));
        let out = bounded::run("ssh", &mut ssh, None, SSH_BOUND, Kill::Child).map_err(|f| f.why)?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(format!(
                "the host did not answer: {}",
                first_line(&out.stderr)
            ))
        }
    }
}

fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.lines().next().unwrap_or("").trim().to_owned()
}

/// What one kept workspace holds of the issue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// Its path on the host.
    pub workspace: String,
    /// The commit its work is counted from.
    pub base: String,
    /// The branches `feature/issue-<n>-*`, with their commits over `base`.
    pub branches: Vec<(String, u64)>,
    /// The inner worktrees, with what each holds.
    pub worktrees: Vec<Worktree>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Worktree {
    pub path: String,
    /// The commit its work is read against: where its HEAD meets the branch
    /// or the default branch. The workspace's `origin/<default>` has moved
    /// past the cycle's start, and a diff against it would undo what moved.
    pub base: String,
    /// Commits made in it over `base`.
    pub commits: u64,
    /// Files changed.
    pub files: u64,
}

/// What the work has been through, for what the text must say of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// Commits on the cycle's branch.
    Branch,
    /// In an inner worktree, committed there, at least in part.
    InWorktree,
    /// In an inner worktree, never committed.
    Uncommitted,
}

/// Where the patch comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Commits {
        workspace: String,
        base: String,
        branch: String,
        commits: u64,
    },
    Worktree {
        workspace: String,
        worktree: String,
        base: String,
        commits: u64,
        files: u64,
    },
}

impl Source {
    fn line(&self) -> String {
        match self {
            Source::Commits {
                workspace,
                branch,
                commits,
                ..
            } => format!("{commits} commits on {branch} in {workspace}"),
            Source::Worktree {
                worktree,
                commits: 0,
                files,
                ..
            } => format!("{files} changed files uncommitted in {worktree}"),
            Source::Worktree {
                worktree,
                commits,
                files,
                ..
            } => format!("{files} changed files, with {commits} commits, in {worktree}"),
        }
    }

    fn workspace(&self) -> &str {
        match self {
            Source::Commits { workspace, .. } | Source::Worktree { workspace, .. } => workspace,
        }
    }

    /// The commits the cycle made of this work.
    fn commits(&self) -> u64 {
        match self {
            Source::Commits { commits, .. } | Source::Worktree { commits, .. } => *commits,
        }
    }

    fn work(&self) -> Work {
        match self {
            Source::Commits { .. } => Work::Branch,
            Source::Worktree { commits: 0, .. } => Work::Uncommitted,
            Source::Worktree { .. } => Work::InWorktree,
        }
    }
}

/// The patch source, and a line for each other piece of work found. Commits
/// on a branch win over an inner worktree's work, which no gate has seen,
/// wherever each lies.
/// Among equals the first workspace wins, so the newest attempt comes before
/// its `.before-retry` copy, and then the most commits or files.
pub fn choose(seen: &[Seen]) -> (Option<Source>, Vec<String>) {
    let mut all: Vec<Source> = Vec::new();
    for s in seen {
        let mut commits: Vec<&(String, u64)> = s.branches.iter().filter(|(_, c)| *c > 0).collect();
        commits.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
        all.extend(commits.into_iter().map(|(branch, c)| Source::Commits {
            workspace: s.workspace.clone(),
            base: s.base.clone(),
            branch: branch.clone(),
            commits: *c,
        }));
    }
    for s in seen {
        let mut trees: Vec<&Worktree> = s.worktrees.iter().filter(|t| t.files > 0).collect();
        trees.sort_by_key(|t| std::cmp::Reverse(t.files));
        all.extend(trees.into_iter().map(|t| Source::Worktree {
            workspace: s.workspace.clone(),
            worktree: t.path.clone(),
            base: t.base.clone(),
            commits: t.commits,
            files: t.files,
        }));
    }
    let mut all = all.into_iter();
    let first = all.next();
    (first, all.map(|s| s.line()).collect())
}

/// What the host's read found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Read {
    pub seen: Vec<Seen>,
    /// Paths on the host that could not be read.
    pub unreadable: Vec<String>,
    /// The gate's failing lines of the newest run.
    pub failing: Vec<String>,
    /// Lines of the newest run that say a review lane ran out of time or disk.
    pub lanes: Vec<String>,
}

/// Parses [`READ_SCRIPT`]'s output. Only lines it marks count, so what
/// `env.sh` prints cannot pass for a finding, and a read cut short is an
/// error: without its last line, what is missing is unknown.
pub fn parse_read(text: &str) -> Result<Read, String> {
    let mut read = Read::default();
    let mut ended = false;
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("mw ") else {
            continue;
        };
        let (key, value) = rest.split_once(' ').unwrap_or((rest, ""));
        match key {
            "workspace" => read.seen.push(Seen {
                workspace: value.to_owned(),
                ..Seen::default()
            }),
            "base" => {
                if let Some(s) = read.seen.last_mut() {
                    value.clone_into(&mut s.base);
                }
            }
            "branch" => {
                if let (Some(s), Some((count, name))) =
                    (read.seen.last_mut(), value.split_once(' '))
                {
                    let count = count.parse().map_err(|_| "a bad count of commits")?;
                    s.branches.push((name.to_owned(), count));
                }
            }
            "worktree" => {
                let mut w = value.splitn(4, ' ');
                if let (Some(s), Some(files), Some(commits), Some(base), Some(path)) =
                    (read.seen.last_mut(), w.next(), w.next(), w.next(), w.next())
                {
                    s.worktrees.push(Worktree {
                        path: path.to_owned(),
                        base: base.to_owned(),
                        commits: commits.parse().map_err(|_| "a bad count of commits")?,
                        files: files.parse().map_err(|_| "a bad count of files")?,
                    });
                }
            }
            "unreadable" => read.unreadable.push(value.to_owned()),
            "failing" => read.failing.push(value.to_owned()),
            "lane" => read.lanes.push(value.to_owned()),
            "end" => ended = true,
            _ => {}
        }
    }
    if ended {
        Ok(read)
    } else {
        Err("the host's read was cut short".into())
    }
}

/// The repository files the failing lines name, sorted and each once. The
/// gate prints `FAILED: <file>: <case>`; a `FAIL  <step>` line names a file
/// only sometimes. These lines come from a run's log, so a path that leaves
/// the repository is dropped: it would be handed to `bash`.
pub fn test_files(lines: &[String]) -> Vec<String> {
    let mut out: Vec<String> = lines
        .iter()
        .filter_map(|l| {
            let at = ["FAILED: ", "FAIL  "]
                .iter()
                .find_map(|m| l.find(m).map(|i| i + m.len()))?;
            let word = l[at..].split(": ").next()?.split_whitespace().next()?;
            overlap::path(word).filter(|p| !p.split('/').any(|c| c == ".."))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// What the rules of "outside the change" read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    pub cap: Option<String>,
    /// See [`Read::lanes`].
    pub lanes: Vec<String>,
    /// Commits the cycle made; 0 for uncommitted work.
    pub commits: u64,
    /// The work is from an attempt before the newest run, which is the run
    /// everything here but `changed` was read from.
    pub earlier: bool,
    /// See [`test_files`].
    pub failing: Vec<String>,
    /// The change's files.
    pub changed: Vec<String>,
    /// The failing files passed on the change. `None` when not run.
    pub on_change: Option<bool>,
    /// The failing files passed on the default branch. `None` when not run.
    pub on_main: Option<bool>,
    /// The runners CI is red on, as the caller read them.
    pub red_on: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Outside(String),
    /// The failure is the change's own: a resume note, not a takeover.
    Inside(String),
    NotShown(String),
}

/// Whether the failure is outside the change. Evidence of another run than
/// the one that made the work says nothing, whatever it holds. Then a failing
/// file in the change settles it, whatever the cap says. Anything the rules do
/// not cover is [`Verdict::NotShown`]: only a rule that holds says outside.
pub fn classify(e: &Evidence) -> Verdict {
    if e.earlier {
        return Verdict::NotShown(
            "the work is from an earlier attempt, and the newest run's evidence does not speak for it"
                .into(),
        );
    }
    let hit: Vec<&str> = e
        .failing
        .iter()
        .filter(|f| e.changed.contains(f))
        .map(String::as_str)
        .collect();
    if !hit.is_empty() {
        return Verdict::Inside(format!("the change touches {}", hit.join(", ")));
    }
    if e.cap.as_deref() == Some("review-incomplete") && !e.lanes.is_empty() {
        return Verdict::Outside(format!(
            "a review lane ran out of time or disk: {}",
            e.lanes[0]
        ));
    }
    if e.cap.as_deref() == Some("child-timeout:develop") && e.commits > 0 {
        return Verdict::Outside(format!(
            "develop ran out of time with {} commits on the branch",
            e.commits
        ));
    }
    let mut runners = e.red_on.clone();
    runners.sort();
    runners.dedup();
    if let [one] = runners.as_slice() {
        return Verdict::Outside(format!("CI is red only on {one}"));
    }
    if e.failing.is_empty() {
        return Verdict::NotShown("the failing lines name no file".into());
    }
    let files = e.failing.join(", ");
    match (e.on_change, e.on_main) {
        (Some(true), Some(true)) => Verdict::Outside(format!(
            "the change does not touch {files}, which pass here on the default branch and on the change"
        )),
        (Some(true), Some(false)) => {
            Verdict::NotShown(format!("{files} did not pass on the default branch"))
        }
        (Some(true), None) => {
            Verdict::NotShown(format!("{files} were not run on the default branch"))
        }
        _ => Verdict::NotShown(format!("{files} did not pass on the change")),
    }
}

/// How one check ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    Passed,
    Failed(String),
    /// The file or script is not there.
    Missing,
    /// There is no known way to run it.
    NotRun,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub ending: Ending,
    /// The end of its output, when it failed.
    pub tail: Vec<String>,
}

impl Check {
    fn passed(&self) -> bool {
        self.ending == Ending::Passed
    }

    fn line(&self) -> String {
        match &self.ending {
            Ending::Passed => format!("{}: passed", self.name),
            Ending::Failed(how) => format!("{}: FAILED, {how}", self.name),
            Ending::Missing => format!("{}: NOT RUN, it is not there", self.name),
            Ending::NotRun => format!("{}: NOT RUN, no way known to run it", self.name),
        }
    }
}

/// What the pull request's text says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pr {
    pub issue: u64,
    /// The subjects of the commits applied, oldest first.
    pub subjects: Vec<String>,
    pub cap: Option<String>,
    pub failing: Vec<String>,
    pub verdict: Verdict,
    /// The default branch and commit it was applied onto.
    pub onto: String,
    pub work: Work,
    /// The work is from an attempt before the newest run, so `cap` is of a
    /// run that did not make it.
    pub earlier: bool,
    /// The pull request the cycle left, by the run's record.
    pub replaces: Option<String>,
    pub left_out: Vec<String>,
    pub checks: Vec<Check>,
}

/// The pull request's title and body, in the adapter README's template.
pub fn render_pr(p: &Pr) -> (String, String) {
    let title = p
        .subjects
        .first()
        .cloned()
        .unwrap_or_else(|| format!("Take over #{}", p.issue));
    let cap = p.cap.as_deref().unwrap_or("a cap not read");
    let mut body = format!("Fixes #{}.\n", p.issue);
    if let Some(url) = &p.replaces {
        let _ = writeln!(body, "Replaces {url}.");
    }
    let built = p.subjects.join("; ");
    if p.earlier {
        let _ = write!(
            body,
            "\nAn earlier attempt of #{} built {built}. The newest run stopped on {cap}, which does not speak for this work.",
            p.issue
        );
    } else {
        let _ = write!(
            body,
            "\nThe cycle of #{} built {built} and stopped on {cap}.",
            p.issue
        );
        for line in p.failing.iter().take(SHOWN) {
            let _ = write!(body, "\n{line}");
        }
        if p.failing.len() > SHOWN {
            let _ = write!(body, "\nand {} more failing lines", p.failing.len() - SHOWN);
        }
    }
    let why = match &p.verdict {
        Verdict::Outside(why) => format!("Outside the change: {why}."),
        Verdict::Inside(why) => format!("NOT outside the change: {why}."),
        Verdict::NotShown(why) => format!("Not shown to be outside the change: {why}."),
    };
    let _ = write!(
        body,
        "\n\n{why} Taken from the kept workspace onto {}.",
        p.onto
    );
    match p.work {
        Work::Branch => {}
        Work::InWorktree => {
            body.push_str(" This work was left in the inner worktree, and no gate has seen it.");
        }
        Work::Uncommitted => {
            body.push_str(" This work was never committed or checked by the cycle.");
        }
    }
    body.push_str("\n\nChanged on top: unchanged.\n");
    if p.left_out.is_empty() {
        body.push_str("Left out: nothing.\n\n");
    } else {
        let _ = write!(body, "Left out: {}.\n\n", p.left_out.join("; "));
    }
    body.push_str("Checks, with a clean HOME:\n");
    for c in &p.checks {
        let _ = writeln!(body, "- {}", c.line());
    }
    (title, body)
}

/// `text` from the first line that opens a patch: `ssh` or `env.sh` may print
/// before it, and `git am` then fails with "Patch format detection failed".
/// `None` when no line does.
pub fn from_first_mail(text: &[u8]) -> Option<&[u8]> {
    let opens = |line: &[u8]| {
        line.strip_prefix(b"From ").is_some_and(|rest| {
            rest.len() > 41 && rest[..40].iter().all(u8::is_ascii_hexdigit) && rest[40] == b' '
        })
    };
    from_line(text, opens)
}

fn from_line(text: &[u8], opens: impl Fn(&[u8]) -> bool) -> Option<&[u8]> {
    let mut at = 0;
    while at < text.len() {
        if opens(&text[at..]) {
            return Some(&text[at..]);
        }
        at += text[at..].iter().position(|b| *b == b'\n')? + 1;
    }
    None
}

/// A diff as a mail, so `git am -3` is the one way in. `None` when there is
/// no diff in `text`.
pub fn mail_of_diff(work: Work, issue: u64, ident: &str, text: &[u8]) -> Option<Vec<u8>> {
    let diff = from_line(text, |l| l.starts_with(b"diff --git "))?;
    let (what, how) = match work {
        Work::Uncommitted => ("the uncommitted work", "uncommitted"),
        Work::Branch | Work::InWorktree => ("the work left in a worktree", "in an inner worktree"),
    };
    let head = format!(
        "From 0000000000000000000000000000000000000000 Mon Sep 17 00:00:00 2001\n\
         From: {ident}\n\
         Subject: [PATCH] Take over {what} of #{issue}\n\n\
         The cycle left this {how}. No gate has seen it.\n---\n\n"
    );
    let mut mail = head.into_bytes();
    mail.extend_from_slice(diff);
    Some(mail)
}

/// The default branch in `git ls-remote --symref origin HEAD`.
pub fn default_branch(ls_remote: &str) -> Option<String> {
    ls_remote.lines().find_map(|l| {
        let (reference, head) = l.strip_prefix("ref: ")?.split_once('\t')?;
        (head == "HEAD")
            .then(|| reference.strip_prefix("refs/heads/"))
            .flatten()
            .map(str::to_owned)
    })
}

/// `OWNER/NAME` of a remote's URL: https, ssh or a path.
pub fn origin_repo(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    let (rest, name) = url.rsplit_once('/')?;
    let owner = rest.rsplit(['/', ':']).next()?;
    (!owner.is_empty() && !name.is_empty()).then(|| format!("{owner}/{name}"))
}

fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Before every script on the host. `$n` and `$d` are set above it.
const COMMON_SCRIPT: &str = r#"
skip="':!target' ':!console/target*' ':!.pi' ':!tmp'"
# Reads a kept worktree against commit $3 with a scratch index and object
# store: its .git link names the container's path, and a read changes nothing
# in the workspace. add -N puts new files in the diff.
kept_diff() {
  s=$(mktemp -d) || return 1
  mkdir "$s/objects"
  (
    cd "$2" || exit 1
    export GIT_DIR=$1/.git GIT_WORK_TREE=. GIT_INDEX_FILE=$s/index
    export GIT_OBJECT_DIRECTORY=$s/objects GIT_ALTERNATE_OBJECT_DIRECTORIES=$1/.git/objects
    git read-tree "$3" || exit 1
    eval "git add -N -- . $skip" || exit 1
    eval "git diff --binary --full-index \"\$3\" -- . $skip"
  )
  rc=$?
  rm -rf "$s"
  return "$rc"
}
"#;

/// Prints what [`parse_read`] reads.
const READ_SCRIPT: &str = r#"
for w in ~/tehas/work/*-$n ~/tehas/work/*-$n.before-retry; do
  [ -d "$w/.git" ] || continue
  echo "mw workspace $w"
  base=$(git -C "$w" rev-parse -q --verify "origin/$d^{commit}" || git -C "$w" rev-parse -q --verify "$d^{commit}") || { echo "mw unreadable $w"; continue; }
  echo "mw base $base"
  tip=$base most=0
  for b in $(git -C "$w" for-each-ref --format='%(refname:short)' "refs/heads/feature/issue-$n" "refs/heads/feature/issue-$n-*"); do
    c=$(git -C "$w" rev-list --count --no-merges "$base..$b") || { echo "mw unreadable $w $b"; continue; }
    echo "mw branch $c $b"
    [ "$c" -le "$most" ] || { most=$c; tip=$(git -C "$w" rev-parse "$b"); }
  done
  for t in "$w"/.worktrees/issue-$n-*; do
    [ -d "$t" ] || continue
    # The worktree's .git link names the container's path; only its last part
    # holds here.
    g=$(sed -n 's|^gitdir: .*/||p' "$t/.git")
    { head=$(git --git-dir="$w/.git/worktrees/$g" rev-parse -q --verify 'HEAD^{commit}') &&
      from=$(git -C "$w" merge-base "$head" "$tip") &&
      c=$(git -C "$w" rev-list --count --no-merges "$from..$head") &&
      out=$(kept_diff "$w" "$t" "$from"); } || { echo "mw unreadable $t"; continue; }
    echo "mw worktree $(printf '%s\n' "$out" | grep -c '^diff --git ') $c $from $t"
  done
done
w=$(ls -d ~/tehas/work/*-$n ~/tehas/work/*-$n.before-retry 2>/dev/null | head -1)
r=$(ls -t ~/tehas/logs/work-$n-*.jsonl 2>/dev/null | head -1)
if [ -n "$r" ]; then
  grep -rhoE 'FAILED: [^\\"]{0,200}|FAIL  [^\\"]{0,120}' "$w/.pi/work-state" "$r" "$r.err" 2>/dev/null |
    sed -E 's/\\n.*//; s/ +(ok|skip|FAIL) {2,}.*//' | grep -v 'marker found)' | sort -u | sed 's/^/mw failing /'
  {
    grep -hoE '[^"\\]{0,80}(ENOSPC|timed out|inactivity)[^"\\]{0,80}' "$r.err" "$w"/tmp/issue-$n/status-*.md 2>/dev/null
    grep -hoE '[^"\\]{0,80}ENOSPC[^"\\]{0,40}' "$r" 2>/dev/null
  } | sort -u | head -5 | sed 's/^/mw lane /'
fi
echo "mw end"
"#;

fn with_vars(issue: u64, default: &str, script: &str) -> String {
    format!(
        "n={issue}; d={}\n{COMMON_SCRIPT}{script}",
        sh_quote(default)
    )
}

fn export_script(source: &Source, issue: u64, default: &str) -> String {
    let line = match source {
        Source::Commits {
            workspace,
            base,
            branch,
            ..
        } => format!(
            "git -C {} format-patch --stdout --binary --no-merges {}",
            sh_quote(workspace),
            sh_quote(&format!("{base}..{branch}")),
        ),
        Source::Worktree {
            workspace,
            worktree,
            base,
            ..
        } => format!(
            "kept_diff {} {} {}",
            sh_quote(workspace),
            sh_quote(worktree),
            sh_quote(base),
        ),
    };
    with_vars(issue, default, &line)
}

/// The text from the first `{`, so a line `env.sh` printed does not hide the
/// JSON after it.
fn json_of(text: &str) -> Option<&str> {
    text.find('{').map(|at| &text[at..])
}

/// Why the issue's workspace may not be read, from `tehas status --json`: the
/// cycle still writes it, or what runs is not known.
pub fn refuse_running(status: &str, issue: u64) -> Result<(), String> {
    let unknown = format!("the factory's status does not say whether #{issue} runs");
    let status = json_of(status)
        .and_then(|j| factory_api::Status::parse(j).ok())
        .ok_or(&unknown)?;
    if status.running.iter().any(|r| r.issue == issue) {
        return Err(format!(
            "the cycle of #{issue} is running: its workspace is still being written"
        ));
    }
    if status.stale {
        return Err(unknown);
    }
    Ok(())
}

/// The issue's newest work run, as `tehas history --json` has it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LastRun {
    pub cap: Option<String>,
    pub pr: Option<String>,
}

/// An issue with no work run yet has an empty [`LastRun`]; history that cannot
/// be read is an error, as a pull request may be missing from it. So the list
/// must be there, every line must say what kind it is, and the newest work
/// line must read in full: an older run's cap and pull request are not the
/// newest run's.
pub fn last_run(history: &str) -> Result<LastRun, String> {
    let bad = "the run's history could not be read";
    let json = json_of(history).ok_or(bad)?;
    let lines = factory_api::HistoryLines::parse(json).map_err(|_| bad)?;
    let listed = serde_json::from_str::<serde_json::Value>(json)
        .map(|v| v["cycles"].is_array())
        .unwrap_or(false);
    if !listed || lines.cycles.iter().any(|c| !c["kind"].is_string()) {
        return Err(bad.to_owned());
    }
    let Some(newest) = lines.cycles.into_iter().rfind(|c| c["kind"] == "work") else {
        return Ok(LastRun::default());
    };
    let cycle = serde_json::from_value::<factory_api::Cycle>(newest).map_err(|_| bad)?;
    Ok(LastRun {
        cap: cycle.cap,
        pr: cycle.pr,
    })
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let name = format!("git {}", args.first().copied().unwrap_or(""));
    let mut git = Command::new("git");
    // A fetch that wants a password fails at once instead of waiting for one.
    git.args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0");
    let out = bounded::run(&name, &mut git, None, GIT_BOUND, Kill::Child).map_err(|f| f.why)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
    } else {
        Err(format!("{name}: {}", first_line(&out.stderr)))
    }
}

/// A private directory for the patch, each check's HOME and the default
/// branch's worktree, gone when this drops.
struct Scratch {
    dir: PathBuf,
    checkout: PathBuf,
    homes: u32,
    main: Option<PathBuf>,
    /// How long each check gets.
    bound: Duration,
}

impl Scratch {
    fn new(issue: u64, checkout: &Path, bound: Duration) -> Result<Scratch, String> {
        let dir = std::env::temp_dir().join(format!(
            "industry-millwright-takeover-{issue}-{}",
            std::process::id()
        ));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(Scratch {
            dir,
            checkout: checkout.to_owned(),
            homes: 0,
            main: None,
            bound,
        })
    }

    fn home(&mut self) -> Result<PathBuf, String> {
        self.homes += 1;
        let home = self.dir.join(format!("home-{}", self.homes));
        std::fs::create_dir(&home).map_err(|e| format!("{}: {e}", home.display()))?;
        Ok(home)
    }

    /// The default branch, checked out here, for the failing files' run.
    fn main_tree(&mut self, start: &str) -> Result<PathBuf, String> {
        let at = self.dir.join("main");
        let path = at.to_str().ok_or("a scratch path that is not UTF-8")?;
        // Before the add: one that fails part way can still leave a worktree.
        self.main = Some(at.clone());
        git(
            &self.checkout,
            &["worktree", "add", "-q", "--detach", path, start],
        )?;
        Ok(at)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(path) = self.main.take().and_then(|p| p.to_str().map(str::to_owned)) {
            let _ = git(&self.checkout, &["worktree", "remove", "--force", &path]);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What a check may see: the tools, a HOME of its own, and no token or agent
/// of the session that runs it.
fn clean_env(home: &Path) -> Vec<(&'static str, OsString)> {
    let real = std::env::var_os("HOME").map(PathBuf::from);
    let tool = |var: &str, dir: &str| {
        std::env::var_os(var).or_else(|| real.as_ref().map(|h| h.join(dir).into_os_string()))
    };
    let mut env = vec![("HOME", home.as_os_str().to_owned())];
    let kept = [
        ("PATH", std::env::var_os("PATH")),
        ("TMPDIR", std::env::var_os("TMPDIR")),
        ("CARGO_HOME", tool("CARGO_HOME", ".cargo")),
        ("RUSTUP_HOME", tool("RUSTUP_HOME", ".rustup")),
    ];
    env.extend(kept.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))));
    env
}

/// The last [`TAIL`] lines of what a check printed.
fn tail(stdout: Vec<u8>, stderr: Vec<u8>) -> Vec<String> {
    let text = [stdout, stderr].concat();
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.len().saturating_sub(TAIL);
    lines[from..].iter().map(|l| (*l).to_owned()).collect()
}

/// A check that outlives `bound` is killed with all it started and counts as
/// failed, not as a stop, so its worktree is kept as the work to fix.
fn run_check(name: &str, dir: &Path, args: &[&str], home: &Path, bound: Duration) -> Check {
    let mut bash = Command::new("bash");
    bash.args(args)
        .current_dir(dir)
        .env_clear()
        .envs(clean_env(home));
    let out = bounded::run(name, &mut bash, None, bound, Kill::Group);
    let name = name.to_owned();
    match out {
        Ok(o) if o.status.success() => Check {
            name,
            ending: Ending::Passed,
            tail: Vec::new(),
        },
        Ok(o) => Check {
            name,
            ending: Ending::Failed(match o.status.code() {
                Some(code) => format!("exit {code}"),
                None => "killed".to_owned(),
            }),
            tail: tail(o.stdout, o.stderr),
        },
        Err(f) if f.timed_out => Check {
            name,
            ending: Ending::Failed(format!("timed out after {bound:?}")),
            tail: tail(f.stdout, f.stderr),
        },
        Err(f) => Check {
            name,
            ending: Ending::Failed(f.why),
            tail: Vec::new(),
        },
    }
}

fn run_test_files(
    dir: &Path,
    files: &[String],
    scratch: &mut Scratch,
) -> Result<Vec<Check>, String> {
    let mut checks = Vec::new();
    for f in files {
        let ending = if !dir.join(f).is_file() {
            Some(Ending::Missing)
        } else if !f.ends_with(".sh") {
            Some(Ending::NotRun)
        } else {
            None
        };
        checks.push(match ending {
            Some(ending) => Check {
                name: f.clone(),
                ending,
                tail: Vec::new(),
            },
            None => run_check(f, dir, &[f.as_str()], &scratch.home()?, scratch.bound),
        });
    }
    Ok(checks)
}

const VERIFY: &str = "scripts/verify.sh";

fn run_verify(dir: &Path, scratch: &mut Scratch) -> Result<Check, String> {
    let name = format!("{VERIFY} --changed");
    if !dir.join(VERIFY).is_file() {
        return Ok(Check {
            name,
            ending: Ending::Missing,
            tail: Vec::new(),
        });
    }
    Ok(run_check(
        &name,
        dir,
        &[VERIFY, "--changed"],
        &scratch.home()?,
        scratch.bound,
    ))
}

/// One takeover, as the verb's arguments give it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub repo: String,
    pub issue: u64,
    /// The runners CI is red on, as the caller read them. This reads no CI.
    pub red_on: Vec<String>,
    /// How long each check gets, see [`check_bound`].
    pub check_bound: Duration,
}

/// A takeover that stopped before a report, with its exit code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub code: u8,
    pub why: String,
}

fn stop(code: u8) -> impl Fn(String) -> Stop {
    move |why| Stop { code, why }
}

/// A takeover that applied the work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub code: u8,
    pub report: String,
}

/// The local checkout in the current directory, checked against the request.
struct Checkout {
    root: PathBuf,
    default: String,
}

impl Checkout {
    fn open(req: &Request) -> Result<Checkout, Stop> {
        let here = Path::new(".");
        let settings = stop(SETTINGS);
        let url = git(here, &["remote", "get-url", "origin"])
            .map_err(|why| settings(format!("not a checkout of {}: {why}", req.repo)))?;
        let origin = origin_repo(&url);
        if !origin
            .as_deref()
            .is_some_and(|o| o.eq_ignore_ascii_case(&req.repo))
        {
            return Err(settings(format!(
                "this checkout's origin is {}, not {}",
                origin.as_deref().unwrap_or("not a repository"),
                req.repo
            )));
        }
        let root = git(here, &["rev-parse", "--show-toplevel"]).map_err(stop(CHECKOUT))?;
        let refs =
            git(here, &["ls-remote", "--symref", "origin", "HEAD"]).map_err(stop(CHECKOUT))?;
        let default = default_branch(&refs).ok_or_else(|| Stop {
            code: CHECKOUT,
            why: "origin names no default branch".into(),
        })?;
        Ok(Checkout {
            root: PathBuf::from(root),
            default,
        })
    }
}

fn branch_name(issue: u64) -> String {
    format!("takeover/issue-{issue}")
}

/// Beside the checkout, so it stays out of the checkout's own tree.
fn worktree_path(req: &Request, root: &Path) -> Option<PathBuf> {
    let name = req.repo.rsplit('/').next()?;
    Some(
        root.parent()?
            .join(format!("{name}-takeover-{}", req.issue)),
    )
}

/// What the host holds of the issue.
struct Found {
    read: Read,
    last: LastRun,
}

fn read_host(req: &Request, default: &str, host: &dyn Host) -> Result<Found, Stop> {
    let unreadable = stop(UNREADABLE);
    // tehas exits 1 with the object still printed on a fail or a stale file.
    let status = host
        .run("tehas/bin/tehas status --json || [ $? -eq 1 ]")
        .map_err(&unreadable)?;
    refuse_running(&String::from_utf8_lossy(&status), req.issue).map_err(&unreadable)?;
    let text = host
        .run(&with_vars(req.issue, default, READ_SCRIPT))
        .map_err(&unreadable)?;
    let read = parse_read(&String::from_utf8_lossy(&text)).map_err(&unreadable)?;
    let history = host
        .run(&format!(
            "tehas/bin/tehas history --json --issue {}",
            req.issue
        ))
        .map_err(&unreadable)?;
    let last = last_run(&String::from_utf8_lossy(&history)).map_err(&unreadable)?;
    Ok(Found { read, last })
}

fn export(
    req: &Request,
    default: &str,
    source: &Source,
    root: &Path,
    host: &dyn Host,
) -> Result<Vec<u8>, Stop> {
    let unreadable = stop(UNREADABLE);
    let text = host
        .run(&export_script(source, req.issue, default))
        .map_err(&unreadable)?;
    let mail = match source {
        Source::Commits { .. } => from_first_mail(&text).map(<[u8]>::to_vec),
        Source::Worktree { .. } => {
            let ident = git(root, &["var", "GIT_COMMITTER_IDENT"]).map_err(stop(CHECKOUT))?;
            let who: Vec<&str> = ident.rsplitn(3, ' ').collect();
            let who = who.last().copied().unwrap_or("");
            mail_of_diff(source.work(), req.issue, who, &text)
        }
    };
    mail.ok_or_else(|| unreadable("the export held no patch".into()))
}

/// Applies the patch on a new branch in a worktree of its own. On any
/// failure the worktree and the branch go again: nothing half-applied stays.
fn apply(root: &Path, tree: &Path, branch: &str, start: &str, patch: &Path) -> Result<(), Stop> {
    let not_utf8 = |what: &str| Stop {
        code: CHECKOUT,
        why: format!("a {what} path that is not UTF-8"),
    };
    let path = tree.to_str().ok_or_else(|| not_utf8("worktree"))?;
    let patch = patch.to_str().ok_or_else(|| not_utf8("patch"))?;
    // No upstream: a bare push from this branch must never reach the default
    // branch.
    git(
        root,
        &[
            "worktree",
            "add",
            "-q",
            "--no-track",
            "-b",
            branch,
            path,
            start,
        ],
    )
    .map_err(stop(CHECKOUT))?;
    let Err(why) = git(tree, &["am", "-3", "--quiet", patch]) else {
        return Ok(());
    };
    let files = git(tree, &["diff", "--name-only", "--diff-filter=U"]).unwrap_or_default();
    let _ = git(tree, &["am", "--abort"]);
    let mut why = format!("the patch did not apply on {start}: {why}");
    if !files.is_empty() {
        let _ = write!(why, "; conflicts in {}", files.replace('\n', ", "));
    }
    Err(discard(
        root,
        tree,
        branch,
        Stop {
            code: CONFLICT,
            why,
        },
    ))
}

/// Removes the worktree and the branch, and says so in the stop.
fn discard(root: &Path, tree: &Path, branch: &str, mut stop: Stop) -> Stop {
    let path = tree.to_string_lossy();
    let removed = git(root, &["worktree", "remove", "--force", &path])
        .and_then(|_| git(root, &["branch", "-D", branch]));
    match removed {
        Ok(_) => stop.why.push_str("; nothing kept"),
        Err(e) => {
            let _ = write!(
                stop.why,
                "; and the cleanup failed, remove {path} and {branch}: {e}"
            );
        }
    }
    stop
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

/// The takeover. It runs in the current directory, a checkout of the
/// request's repository. The checks run the work it took, so they get
/// neither this session's HOME nor its environment.
pub fn run(req: &Request, host: &dyn Host) -> Result<Done, Stop> {
    let local = Checkout::open(req)?;
    let root = local.root.as_path();
    let branch = branch_name(req.issue);
    let taken = stop(CHECKOUT);
    let tree = worktree_path(req, root).ok_or_else(|| taken("no place for the worktree".into()))?;
    let reference = format!("refs/heads/{branch}");
    if git(root, &["rev-parse", "-q", "--verify", &reference]).is_ok() {
        return Err(taken(format!("{branch} already exists")));
    }
    if tree.exists() {
        return Err(taken(format!("{} already exists", tree.display())));
    }

    let found = read_host(req, &local.default, host)?;
    let unreadable = stop(UNREADABLE);
    if found.read.seen.is_empty() {
        return Err(unreadable(format!("no kept workspace for #{}", req.issue)));
    }
    let (source, left_out) = choose(&found.read.seen);
    let Some(source) = source else {
        return Err(unreadable(match found.read.unreadable.first() {
            Some(p) => format!("no work found for #{}; not readable: {p}", req.issue),
            None => format!("no work found for #{}", req.issue),
        }));
    };
    let patch = export(req, &local.default, &source, root, host)?;

    git(root, &["fetch", "-q", "origin"]).map_err(&taken)?;
    let start = format!("origin/{}", local.default);
    let mut scratch = Scratch::new(req.issue, root, req.check_bound).map_err(&taken)?;
    let patch_file = scratch.dir.join("work.patch");
    std::fs::write(&patch_file, patch).map_err(|e| taken(e.to_string()))?;
    apply(root, &tree, &branch, &start, &patch_file)?;
    finish(req, &local, &tree, &source, found, left_out, &mut scratch)
        .map_err(|s| discard(root, &tree, &branch, s))
}

/// From the applied patch to the report. Whatever stops here takes the
/// worktree and the branch with it, so a stop never leaves them to block the
/// next run. A check that fails is no stop: its worktree is the work to fix.
fn finish(
    req: &Request,
    local: &Checkout,
    tree: &Path,
    source: &Source,
    found: Found,
    mut left_out: Vec<String>,
    scratch: &mut Scratch,
) -> Result<Done, Stop> {
    let taken = stop(CHECKOUT);
    let Found { read, last } = found;
    let start = format!("origin/{}", local.default);
    let range = format!("{start}..HEAD");
    // `git am -3` skips a patch that is already applied, and exits 0.
    let count = git(tree, &["rev-list", "--count", &range]).map_err(&taken)?;
    if count == "0" {
        return Err(Stop {
            code: UNREADABLE,
            why: format!("the work of #{} is already on {}", req.issue, local.default),
        });
    }
    let sha = git(tree, &["rev-parse", "--short", &start]).map_err(&taken)?;
    let subjects = git(tree, &["log", "--reverse", "--format=%s", &range]).map_err(&taken)?;
    let changed = lines(&git(tree, &["diff", "--name-only", &range]).map_err(&taken)?);
    let failing = test_files(&read.failing);
    let mut checks = run_test_files(tree, &failing, scratch).map_err(&taken)?;
    let on_change = (!failing.is_empty()).then(|| checks.iter().all(Check::passed));
    let on_main = if on_change == Some(true) && !failing.iter().any(|f| changed.contains(f)) {
        let main = scratch.main_tree(&start).map_err(&taken)?;
        let runs = run_test_files(&main, &failing, scratch).map_err(&taken)?;
        Some(runs.iter().all(Check::passed))
    } else {
        None
    };
    checks.push(run_verify(tree, scratch).map_err(&taken)?);

    let earlier = source.workspace().ends_with(".before-retry");
    let verdict = classify(&Evidence {
        cap: last.cap.clone(),
        lanes: read.lanes,
        commits: source.commits(),
        earlier,
        failing,
        changed,
        on_change,
        on_main,
        red_on: req.red_on.clone(),
    });
    let code = if !checks.iter().all(Check::passed) {
        CHECKS_FAILED
    } else if matches!(verdict, Verdict::Outside(_)) && last.pr.is_none() {
        APPLIED
    } else {
        NOT_SHOWN
    };
    left_out.extend(read.unreadable.iter().map(|p| format!("not readable: {p}")));
    let pr = Pr {
        issue: req.issue,
        subjects: lines(&subjects),
        cap: last.cap,
        failing: read.failing,
        verdict,
        onto: format!("{} {sha}", local.default),
        work: source.work(),
        earlier,
        replaces: last.pr,
        left_out,
        checks,
    };
    let mut head = format!(
        "worktree: {}\nbranch: {}\nfrom: {}\n",
        tree.display(),
        branch_name(req.issue),
        source.line()
    );
    head.push_str(&report(&pr));
    Ok(Done { code, report: head })
}

fn report(pr: &Pr) -> String {
    let mut out = String::new();
    match pr.work {
        Work::Branch => {}
        Work::InWorktree => out.push_str("work left in the inner worktree, no gate has seen it\n"),
        Work::Uncommitted => out.push_str(
            "this work was never committed or checked: the cycle left it uncommitted and no gate has seen it\n",
        ),
    }
    for c in &pr.checks {
        let _ = writeln!(out, "check: {}", c.line());
        for l in &c.tail {
            let _ = writeln!(out, "  {l}");
        }
    }
    let outside = match &pr.verdict {
        Verdict::Outside(why) => format!("yes, {why}"),
        Verdict::Inside(why) => format!("no, {why}"),
        Verdict::NotShown(why) => format!("not shown, {why}"),
    };
    if let Some(url) = &pr.replaces {
        let _ = writeln!(
            out,
            "open pull request: {url}, by the run's record; GitHub was not read"
        );
    }
    let (title, body) = render_pr(pr);
    let _ = write!(
        out,
        "outside: {outside}\nnothing pushed, nothing opened\npr title: {title}\npr body:\n{body}"
    );
    out
}
