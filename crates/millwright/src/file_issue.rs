//! `file-issue`: files a finding about any component in the backlog, the one
//! repository the millwright may open issues in. A person triages it from
//! there: a component's own tracker may be public, and a finding may be a
//! security problem.
//!
//! The rules are here and the reads and writes go through [`Tracker`], so the
//! tests drive every verb without GitHub. `skills/millwright/scripts/file-issue`
//! loads the settings and hands its arguments to `industry-millwright
//! file-issue`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use queue::ticket::industry;
use regex::Regex;
use serde_json::Value;

/// The verb's usage, as the script's header says it.
pub const USAGE: &str = "Usage: MW_FACTORY=<name> file-issue <verb> [args]
  search <words>                       open and closed issues matching the
                                       words, in the backlog and in every
                                       component's repository
  new <component> <severity> <title> <body-file> [security]
      [improvement] [cross-project]    files one issue in the backlog;
                                       prints its URL. security adds
                                       that label, for triage's rule;
                                       improvement and cross-project
                                       add industry's labels of a cycle
                                       finding
  comment <backlog-issue> <body-file>  comments on one backlog issue; it
                                       never writes anywhere else
  visibility <component>               prints private or public: private
                                       only when GitHub answers a plain
                                       \"private\": true for its repository
Severity: critical, high, medium or low.";

/// GitHub failed.
pub const GH_FAILED: u8 = 1;
/// An open backlog issue has this title.
pub const ALREADY_OPEN: u8 = 3;
pub const BAD_USAGE: u8 = 64;
/// The body looks like it holds a token.
pub const TOKEN: u8 = 65;
/// A setting is missing or malformed, or the backlog is one of the
/// components' repositories.
pub const SETTINGS: u8 = 78;
/// A write asked for from an audit's agent (`MW_AUDIT`), which files nothing.
pub const IN_AUDIT: u8 = 77;

/// Why `verb` is refused, when it writes and `var` says it runs in an
/// audit's agent ([`crate::audit_agent`]). The agent returns its findings as
/// text, and the parent, which holds the search and the private and public
/// rule, files them (#1159).
pub fn refused_in_audit(verb: &Verb, var: impl Fn(&str) -> Option<String>) -> Option<String> {
    let writes = matches!(verb, Verb::New { .. } | Verb::Comment { .. });
    let in_audit = var(crate::audit_agent::MARK).is_some_and(|v| !v.is_empty());
    (writes && in_audit).then(|| {
        "millwright: an audit's agent files nothing (MW_AUDIT is set): return the finding as text, and the pass that started the audit files it".to_owned()
    })
}

pub const SEVERITIES: [&str; 4] = ["critical", "high", "medium", "low"];

/// The settings the verb runs on, read from the environment the script's
/// `mw_load` set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    pub factory: String,
    pub industry: String,
    /// Where new issues go.
    pub backlog: String,
    /// Each component a finding can be about, with its repository, which is
    /// only searched and its visibility read, never written. `None` for one
    /// with no repository (`name=-`).
    pub components: Vec<(String, Option<String>)>,
}

impl Settings {
    /// Every setting is checked before anything is read or written (rule 2).
    /// `var` reads one setting; an empty one counts as missing.
    pub fn read(var: impl Fn(&str) -> Option<String>) -> Result<Settings, String> {
        let get = |k: &str| var(k).filter(|v| !v.is_empty());
        let (Some(backlog), Some(list)) = (get("MW_BACKLOG"), get("MW_COMPONENTS")) else {
            return Err("file-issue needs MW_BACKLOG and MW_COMPONENTS in the settings".into());
        };
        let (Some(repo), Some(factory), Some(industry)) =
            (get("MW_REPO"), get("MW_FACTORY"), get("MW_INDUSTRY"))
        else {
            return Err(
                "file-issue needs MW_REPO, MW_FACTORY and MW_INDUSTRY (scripts/mw-env.sh)".into(),
            );
        };
        if !queue::login::is_repo(&backlog) {
            return Err(format!("MW_BACKLOG is not owner/repo: {backlog}"));
        }
        // Filing in the backlog must never reach a component's tracker.
        if repo == backlog {
            return Err(format!("MW_BACKLOG is the factory's repository: {backlog}"));
        }
        let mut components: Vec<(String, Option<String>)> = Vec::new();
        for pair in list.split_whitespace() {
            let entry = pair
                .split_once('=')
                .filter(|(n, r)| !n.is_empty() && (*r == "-" || queue::login::is_repo(r)));
            let Some((name, r)) = entry else {
                return Err(format!(
                    "MW_COMPONENTS entry is not name=owner/repo: {pair}"
                ));
            };
            if r == backlog {
                return Err(format!("MW_BACKLOG is a component's repository: {backlog}"));
            }
            let r = (r != "-").then(|| r.to_owned());
            // A name given twice keeps its last repository, as the script did.
            match components.iter_mut().find(|(n, _)| n == name) {
                Some(c) => c.1 = r,
                None => components.push((name.to_owned(), r)),
            }
        }
        if components.is_empty() {
            return Err("MW_COMPONENTS names no component".into());
        }
        Ok(Settings {
            factory,
            industry,
            backlog,
            components,
        })
    }

    /// `Some(repository)` of a known component, `None` inside for one with
    /// no repository; `None` when it is not a component.
    fn component(&self, name: &str) -> Option<Option<&str>> {
        self.components
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, r)| r.as_deref())
    }
}

/// One issue a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub number: u64,
    pub state: String,
    pub title: String,
}

/// GitHub, as `file-issue` reads and writes it. Each error is the reason in
/// one line.
pub trait Tracker {
    /// The issues of `repo` in `state` (`all` or `open`) that match `search`,
    /// at most `limit`.
    fn issues(
        &self,
        repo: &str,
        state: &str,
        search: &str,
        limit: u32,
    ) -> Result<Vec<Found>, String>;
    /// Makes the label, or updates it if `repo` has it.
    fn label(&self, repo: &str, name: &str, color: &str) -> Result<(), String>;
    /// Opens an issue with `body`; returns the issue's URL on a line of its
    /// own.
    fn create(
        &self,
        repo: &str,
        title: &str,
        body: &str,
        labels: &[String],
    ) -> Result<String, String>;
    /// Comments with the body in the file; returns the comment's URL on a
    /// line of its own.
    fn comment(&self, repo: &str, issue: u64, body_file: &Path) -> Result<String, String>;
    /// The repository as `GET repos/<repo>` answers it, raw.
    fn repository(&self, repo: &str) -> Result<String, String>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verb {
    Search(String),
    New {
        component: String,
        severity: String,
        title: String,
        body: PathBuf,
        security: bool,
        /// The labels the issue also gets, `tehas:improvement` or
        /// `cross-project`, in the order given. Never `tehas:ready`.
        marks: Vec<&'static str>,
    },
    Comment {
        issue: u64,
        body: PathBuf,
    },
    Visibility(String),
}

/// The verb's shape. What a component or a body file holds is checked when
/// it runs; `None` is bad usage.
pub fn parse(args: &[String]) -> Option<Verb> {
    let (verb, rest) = args.split_first()?;
    match (verb.as_str(), rest) {
        ("search", words) if !words.is_empty() && !words.join(" ").is_empty() => {
            Some(Verb::Search(words.join(" ")))
        }
        ("new", [c, s, t, b, more @ ..]) => {
            let mut security = false;
            let mut marks = Vec::new();
            for w in more {
                let mark = match w.as_str() {
                    "security" if !security => {
                        security = true;
                        continue;
                    }
                    "improvement" => industry::IMPROVEMENT,
                    w if w == industry::CROSS_PROJECT => industry::CROSS_PROJECT,
                    _ => return None,
                };
                if marks.contains(&mark) {
                    return None;
                }
                marks.push(mark);
            }
            Some(Verb::New {
                component: c.clone(),
                severity: s.clone(),
                title: t.clone(),
                body: b.into(),
                security,
                marks,
            })
        }
        ("comment", [n, b]) => Some(Verb::Comment {
            issue: issue_number(n)?,
            body: b.into(),
        }),
        ("visibility", [c]) => Some(Verb::Visibility(c.clone())),
        _ => None,
    }
}

/// Digits only, no leading zero.
fn issue_number(n: &str) -> Option<u64> {
    let digits = !n.starts_with('0') && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| n.parse().ok()).flatten()
}

static TOKEN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|sk-[A-Za-z0-9_-]{20,}|-----BEGIN [A-Z ]*PRIVATE KEY",
    )
    .expect("the token pattern compiles")
});

/// The text looks like it holds a GitHub token, an API key or a private key.
/// Both verbs that write refuse such a body through this one check, so the
/// two cannot drift apart.
pub fn holds_token(text: &str) -> bool {
    TOKEN_RE.is_match(text)
}

/// The labels a new issue gets, in the order triage reads them, then
/// industry's `marks`.
pub fn labels(component: &str, severity: &str, security: bool, marks: &[&str]) -> Vec<String> {
    let mut l = vec![
        industry::component(component),
        industry::severity(severity),
        industry::FROM_MILLWRIGHT.to_owned(),
        industry::UNTRIAGED.to_owned(),
    ];
    if security {
        l.push(industry::SECURITY.to_owned());
    }
    l.extend(marks.iter().map(|m| (*m).to_owned()));
    l
}

/// The body as filed: the finding, then who filed it. A cycle finding
/// (`tehas:improvement` among `marks`) says it came from industry's cycle
/// findings, not the millwright.
pub fn filed_body(body: &str, s: &Settings, component: &str, marks: &[&str]) -> String {
    let by = if marks.contains(&industry::IMPROVEMENT) {
        "the cycle findings"
    } else {
        "the millwright"
    };
    format!(
        "{body}\n\n---\nFiled by {by} of {} ({}). Component: {component}. Untriaged.\n",
        s.factory, s.industry
    )
}

/// Triage may route an approved security fix to a private component's own
/// tracker, so a wrong "private" could show a weakness in public. Only the
/// boolean `true` reads private; `None` when the answer is not JSON at all.
pub fn is_private(answer: &str) -> Option<bool> {
    let v: Value = serde_json::from_str(answer).ok()?;
    Some(v.get("private") == Some(&Value::Bool(true)))
}

/// Runs one verb: what it prints goes to `out`, what it says to `err`, and
/// the exit code is returned.
pub fn run(
    verb: &Verb,
    s: &Settings,
    gh: &impl Tracker,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let say = |e: &mut dyn Write, line: &str| {
        let _ = writeln!(e, "millwright: {line}");
    };
    let usage = |e: &mut dyn Write| {
        let _ = writeln!(e, "{USAGE}");
        BAD_USAGE
    };
    match verb {
        Verb::Search(words) => {
            let repos = std::iter::once(s.backlog.as_str())
                .chain(s.components.iter().filter_map(|(_, r)| r.as_deref()));
            for r in repos {
                match gh.issues(r, "all", words, 10) {
                    Ok(found) => {
                        for f in found {
                            let _ = writeln!(out, "{r}#{} {} {}", f.number, f.state, f.title);
                        }
                    }
                    Err(why) => {
                        say(err, &why);
                        return GH_FAILED;
                    }
                }
            }
            0
        }
        Verb::New {
            component,
            severity,
            title,
            body,
            security,
            marks,
        } => {
            if s.component(component).is_none() {
                say(
                    err,
                    &format!("not a component: {component} (MW_COMPONENTS)"),
                );
                return BAD_USAGE;
            }
            if !SEVERITIES.contains(&severity.as_str()) || title.is_empty() {
                return usage(err);
            }
            let Some(text) = read_body(body) else {
                return usage(err);
            };
            if holds_token(&text) {
                say(
                    err,
                    &format!(
                        "{} looks like it holds a token or key; not filed",
                        body.display()
                    ),
                );
                return TOKEN;
            }
            let open = match gh.issues(&s.backlog, "open", &format!("{title} in:title"), 20) {
                Ok(found) => found,
                Err(why) => {
                    say(err, &why);
                    return GH_FAILED;
                }
            };
            let same: Vec<String> = open
                .iter()
                .filter(|f| f.title == *title)
                .map(|f| format!("#{}", f.number))
                .collect();
            if !same.is_empty() {
                say(
                    err,
                    &format!("already open in {}: {}", s.backlog, same.join(" ")),
                );
                return ALREADY_OPEN;
            }
            let labels = labels(component, severity, *security, marks);
            let made = gh.label(&s.backlog, &labels[0], "1d76db").and_then(|()| {
                gh.create(
                    &s.backlog,
                    title,
                    &filed_body(&text, s, component, marks),
                    &labels,
                )
            });
            match made {
                Ok(url) => {
                    let _ = write!(out, "{url}");
                    0
                }
                Err(why) => {
                    say(err, &why);
                    GH_FAILED
                }
            }
        }
        Verb::Comment { issue, body } => {
            let Some(text) = read_body(body) else {
                return usage(err);
            };
            if holds_token(&text) {
                say(
                    err,
                    &format!(
                        "{} looks like it holds a token or key; not posted",
                        body.display()
                    ),
                );
                return TOKEN;
            }
            match gh.comment(&s.backlog, *issue, body) {
                Ok(printed) => {
                    let _ = write!(out, "{printed}");
                    0
                }
                Err(why) => {
                    say(err, &why);
                    GH_FAILED
                }
            }
        }
        Verb::Visibility(component) => {
            let Some(repo) = s.component(component) else {
                say(
                    err,
                    &format!("not a component: {component} (MW_COMPONENTS)"),
                );
                return BAD_USAGE;
            };
            // An error, a component with no repository, or any answer but the
            // boolean true counts as public, which keeps the finding in the
            // backlog.
            if let Some(r) = repo {
                match gh.repository(r).ok().as_deref().and_then(is_private) {
                    Some(true) => {
                        let _ = writeln!(out, "private");
                        return 0;
                    }
                    Some(false) => {}
                    None => say(
                        err,
                        &format!("cannot read the visibility of {r}; counting it as public"),
                    ),
                }
            }
            let _ = writeln!(out, "public");
            0
        }
    }
}

/// The body file's text, or `None` when it does not read. Bytes that are not
/// UTF-8 are replaced, and still checked for a token.
fn read_body(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}
