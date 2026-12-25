//! The millwright's twelve neutral verbs: `change`, `changes`, `issue`,
//! `branch`, `epics`, `list`, `search`, `edit`, `comment`, `mark`, `open`
//! and `close`. Each answers itself on tehas's ports as the operator, one
//! pass over the repository's site, and prints in industry's own words, so
//! the skills can name these verbs and no command line of a provider.
//! `CodeHost` answers `change`, `changes` and `branch`, `Blueprints` and
//! `BlueprintWrites` answer `issue`, `edit`, `comment` and `open`, and
//! `Tickets` and `TicketWrites` answer `epics`, `list`, `search`, `mark`
//! and `close`. No verb merges, tags, releases or pushes, and none offers
//! it.
//!
//! The repository a verb acts on is its `--repo` or `MW_REPO`, and it
//! must be `MW_REPO`, `MW_BACKLOG` or one the `MW_COMPONENTS` names:
//! any other name is a malformed setting and stops the verb before it
//! reads or writes anything (rule 2). `search` is the one verb that names
//! its own repository, the backlog its call gives, for the case where the
//! settings name no backlog; its name must still be one repository. A
//! write asked for from an audit's agent (`MW_AUDIT` set) is refused, as
//! `file_issue` refuses a filing from one; the reads keep working.

use std::io::Write;
use std::num::{NonZeroU32, NonZeroU64};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tehas_ports::{
    Act, BlueprintNo, Body, Bound, Branch, ChangeFilter, ChangeNo, ChangeState, ChangeStates,
    CloseReason, Comment, Depth, Filter, Got, Happened, HappenedKind, Mark, MarkerEdit, Marks,
    NewBlueprint, Outcome, PortName, Review, Site, TicketKey, TicketState, Verdict, Window, Within,
};

use crate::by_hand;
use crate::file_issue::{BAD_USAGE, secret};
use crate::pulls::{checks_of, iso};
use crate::site::{self, OPERATOR, Said};

/// The exit of a write that failed, the one every other write of this
/// program gives.
pub const WRITE_FAILED: u8 = 1;
/// The exit of a read that was not answered: the question stands
/// unanswered, and nothing prints as if it had been.
pub const NOT_READ: u8 = 2;
/// The most items one list read takes: past it the read fails, never a
/// short answer.
const LIST_MAX: u32 = 200;
/// The hits one search asks for, the most the site gives in one answer.
const SEARCH_FIRST: NonZeroU32 = NonZeroU32::new(100).unwrap();
/// The comments one read of an item prints, its newest: one page of the
/// site's.
const COMMENTS_LAST: NonZeroU32 = NonZeroU32::new(100).unwrap();
/// The events one epic's history read takes.
const EVENTS_MAX: u32 = 200;
/// The files, reviews and comments one change read takes.
const CHANGE_MAX: u32 = 200;

/// What `issue` prints of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// Its state and title on one line.
    Line,
    /// Its body alone.
    Body,
    /// Its newest comments, oldest first.
    Comments,
}

/// One of the twelve verbs, with what its arguments gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verb {
    /// One line for a change, its checks read at its head.
    Change {
        /// The change's number.
        change: u64,
    },
    /// The changes whose head is a branch, in every state.
    Changes {
        /// The branch's name.
        name: String,
    },
    /// The state and title of an item, its body or its comments.
    Issue {
        /// The item's number.
        no: u64,
        /// What to print of it.
        show: Show,
    },
    /// The commit a branch stands at.
    Branch {
        /// The branch's name.
        name: String,
    },
    /// The open epics whose approve mark moved, with who and when.
    Epics,
    /// The open items, oldest filed first.
    List {
        /// A mark's word: items carrying it drop out.
        without: Option<String>,
    },
    /// The open and closed items of a backlog the call names, holding
    /// the words in their title or text.
    Search {
        /// The backlog's name, `owner/repo`: the repository to search,
        /// which the settings need not name.
        backlog: String,
        /// The words to search for, one question's worth.
        words: String,
    },
    /// Replace an item's body, at the revision just read.
    Edit {
        /// The item's number.
        no: u64,
        /// The file holding the new body.
        file: PathBuf,
    },
    /// Add one note to an item.
    Comment {
        /// The item's number.
        no: u64,
        /// The file holding the note's text.
        file: PathBuf,
    },
    /// Put a word on an item, or take it off.
    Mark {
        /// The item's number.
        no: u64,
        /// `true` puts the word on, `false` takes it off.
        on: bool,
        /// The word, without its `+` or `-`.
        word: String,
    },
    /// File a new item from a title and a body file.
    Open {
        /// The item's title.
        title: String,
        /// The file holding the body.
        file: PathBuf,
    },
    /// Close an item, done or dropped.
    Close {
        /// The item's number.
        no: u64,
        /// `true` closes it dropped, `false` done.
        dropped: bool,
    },
}

impl Verb {
    /// Whether this verb writes: an audit's agent asks the writes and
    /// never makes them, while the reads keep working.
    pub fn writes(&self) -> bool {
        matches!(
            self,
            Verb::Edit { .. }
                | Verb::Comment { .. }
                | Verb::Mark { .. }
                | Verb::Open { .. }
                | Verb::Close { .. }
        )
    }
}

/// One call: the repository it names, if any, and its verb.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// The repository, from `--repo`, or `MW_REPO` when it names none.
    pub repo: Option<String>,
    /// The verb to run.
    pub verb: Verb,
}

impl Call {
    /// The repository the call acts on, and whether the settings' three
    /// must name it: `search` acts on the backlog its own arguments give,
    /// which the settings need not name; the rest take `--repo` or
    /// `MW_REPO` and must be `MW_REPO`, `MW_BACKLOG` or one of
    /// `MW_COMPONENTS`.
    pub fn target(&self, default: &str) -> (String, bool) {
        match &self.verb {
            Verb::Search { backlog, .. } => (backlog.clone(), false),
            _ => (
                self.repo.clone().unwrap_or_else(|| default.to_owned()),
                true,
            ),
        }
    }
}

/// The verb and its arguments: `--repo` anywhere, then the verb's own
/// words. Anything malformed is one line of why, answered 64 by the
/// command before anything reads or writes.
pub fn parse(verb: &str, args: &[String]) -> Result<Call, String> {
    let mut repo = None;
    let mut show = Show::Line;
    let mut without = None;
    let mut body_file = None;
    let mut pos: Vec<&String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--repo" if repo.is_none() => {
                repo = Some(take(a, &mut it)?.clone());
            }
            "--body" if verb == "issue" && show == Show::Line => show = Show::Body,
            "--comments" if verb == "issue" && show == Show::Line => show = Show::Comments,
            "--without" if verb == "list" && without.is_none() => {
                without = Some(take(a, &mut it)?.clone());
            }
            "--body-file" if verb == "edit" && body_file.is_none() => {
                body_file = Some(PathBuf::from(take(a, &mut it)?));
            }
            s if !s.starts_with("--") => pos.push(a),
            other => return Err(format!("{verb}: not a flag of it: {other}")),
        }
    }
    let verb = match (verb, pos.as_slice()) {
        ("change", [n]) => Verb::Change { change: number(n)? },
        ("issue", [n]) => Verb::Issue {
            no: number(n)?,
            show,
        },
        ("branch", [name]) => Verb::Branch {
            name: (*name).clone(),
        },
        ("changes", [name]) => Verb::Changes {
            name: (*name).clone(),
        },
        ("epics", []) => Verb::Epics,
        ("list", []) => Verb::List { without },
        ("search", [backlog, rest @ ..]) => {
            if !queue::login::is_repo(backlog) {
                return Err(format!("search: the backlog is owner/repo: {backlog}"));
            }
            let words = rest
                .iter()
                .map(|w| w.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if words.trim().is_empty() {
                return Err("search: needs words to search for".to_owned());
            }
            if let Some(shape) = redact::holds_secret(&words) {
                return Err(format!(
                    "search: the words look like a token or key ({shape:?})"
                ));
            }
            Verb::Search {
                backlog: (*backlog).clone(),
                words,
            }
        }
        ("edit", [n]) => Verb::Edit {
            no: number(n)?,
            file: body_file.ok_or("edit: --body-file is needed")?,
        },
        ("comment", [n, f]) => Verb::Comment {
            no: number(n)?,
            file: f.as_str().into(),
        },
        ("mark", [n, word]) => {
            let (on, word) = match word.as_bytes().first() {
                Some(b'+') => (true, &word[1..]),
                Some(b'-') => (false, &word[1..]),
                _ => {
                    return Err(format!(
                        "mark: a word starts with + to put it on or - to take it off: {word}"
                    ));
                }
            };
            Verb::Mark {
                no: number(n)?,
                on,
                word: word.to_owned(),
            }
        }
        ("open", [title, f]) => Verb::Open {
            title: (*title).clone(),
            file: f.as_str().into(),
        },
        ("close", [n, how]) => Verb::Close {
            no: number(n)?,
            dropped: match how.as_str() {
                "done" => false,
                "dropped" => true,
                other => return Err(format!("close: how it ended is done or dropped: {other}")),
            },
        },
        _ => return Err(format!("{verb}: wrong arguments, see the help")),
    };
    if matches!(verb, Verb::Search { .. }) && repo.is_some() {
        return Err("search: it names its backlog itself: --repo is not its flag".to_owned());
    }
    Ok(Call { repo, verb })
}

/// The value a flag needs, or one line of why it has none.
fn take<'a>(flag: &str, it: &mut impl Iterator<Item = &'a String>) -> Result<&'a String, String> {
    it.next().ok_or_else(|| format!("{flag}: needs a value"))
}

/// Digits only, as the adapter's check: no sign, no leading zero.
fn number(n: &str) -> Result<u64, String> {
    match n.parse::<u64>() {
        Ok(v) if !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()) => Ok(v),
        _ => Err(format!("not an item number: {n}")),
    }
}

/// The settings the verbs read: the repository they act on and the
/// repositories they may act on. A malformed one stops a verb before it
/// reads anything (rule 2), answered 78 by the command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// `MW_REPO`: the repository a verb acts on when it names none.
    pub repo: String,
    /// `MW_BACKLOG`, when the environment names one.
    pub backlog: Option<String>,
    /// The repositories `MW_COMPONENTS` names, apart from its `-` ones.
    pub components: Vec<String>,
}

impl Settings {
    /// Read the settings from `var`, refusing a malformed one:
    /// `MW_REPO` must name one repository, and `MW_BACKLOG` and each
    /// `MW_COMPONENTS` entry must name one or stand as `-`.
    pub fn read(var: impl Fn(&str) -> Option<String>) -> Result<Settings, String> {
        let get = |key: &str| var(key).filter(|v| !v.trim().is_empty());
        let Some(repo) = get("MW_REPO") else {
            return Err("the verbs need MW_REPO: the repository they act on".to_owned());
        };
        if !queue::login::is_repo(&repo) {
            return Err(format!("MW_REPO is not owner/repo: {repo}"));
        }
        let (backlog, components) = settings::view::millwright_repos(&var)?;
        Ok(Settings {
            repo,
            backlog,
            components,
        })
    }

    /// Whether a verb may act on `repo`: it must be `MW_REPO`,
    /// `MW_BACKLOG` or one `MW_COMPONENTS` names.
    pub fn allows(&self, repo: &str) -> bool {
        self.repo == repo
            || self.backlog.as_deref() == Some(repo)
            || self.components.iter().any(|c| c == repo)
    }
}

/// Why a write is refused from an audit's agent, in `file_issue`'s
/// words, when `MW_AUDIT` marks the environment: the finding goes back
/// as text and the pass that started the audit writes it. Reads are
/// never refused.
pub fn refused_in_audit(verb: &Verb, var: impl Fn(&str) -> Option<String>) -> Option<String> {
    let in_audit = var(crate::audit_agent::MARK).is_some_and(|v| !v.is_empty());
    (verb.writes() && in_audit).then(|| {
        "millwright: an audit's agent writes nothing (MW_AUDIT is set): return what you would write as text, and the pass that started the audit writes it".to_owned()
    })
}

/// Run one verb against `repo`'s site: its answer on `out`, any refusal
/// on `err`, and the exit code. What the reads met is said once, as the
/// other verbs say it.
pub async fn run(
    verb: &Verb,
    repo: &str,
    site: &Arc<dyn Site>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let said = Said::default();
    let code = run_on(verb, repo, site, &said, out, err).await;
    site::say(repo, &said);
    code
}

/// The verb's answer, with its reports kept in `said`.
async fn run_on(
    verb: &Verb,
    repo: &str,
    site: &Arc<dyn Site>,
    said: &Said,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    match verb {
        Verb::Change { change } => {
            let Some(no) = ChangeNo::new(*change) else {
                return BAD_USAGE;
            };
            let got: Got<tehas_ports::Change> = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut host = match h.code_host(&OPERATOR) {
                    Ok(host) => host,
                    Err(o) => return (Err(o), reports),
                };
                let got = host.change(no, bound(CHANGE_MAX));
                reports.extend(site::taken(PortName::CodeHost, &mut *host));
                (got, reports)
            })
            .await;
            let head = got.as_ref().ok().map(|c| c.digest.head_commit.clone());
            let checks: Got<tehas_ports::Checks> = match head {
                Some(head) => {
                    site::pass(site, said, move |h| {
                        let mut reports = Vec::new();
                        let mut host = match h.code_host(&OPERATOR) {
                            Ok(host) => host,
                            Err(o) => return (Err(o), reports),
                        };
                        let got = host.checks(&head, None);
                        reports.extend(site::taken(PortName::CodeHost, &mut *host));
                        (got, reports)
                    })
                    .await
                }
                None => Err(Outcome::NotFound),
            };
            match got {
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(&format!("{repo}: change {change}"), &o)
                    );
                    NOT_READ
                }
                Ok(ch) => {
                    let word = if checks.is_err() {
                        "unread"
                    } else {
                        checks_of(&checks).word()
                    };
                    let d = &ch.digest;
                    let _ = writeln!(
                        out,
                        "state={} merged={} draft={} conflict={} head={} reviews={} checks={} {}",
                        state_word(&d.state),
                        yes_no(matches!(d.state, ChangeState::Merged { .. })),
                        yes_no(d.draft),
                        conflict_word(&d.merge_state),
                        d.head_commit.as_str(),
                        reviews_word(&ch.reviews),
                        word,
                        d.title,
                    );
                    0
                }
            }
        }
        Verb::Changes { name } => {
            let Ok(branch) = Branch::new(name.clone()) else {
                let _ = writeln!(err, "millwright: not a branch name: {name}");
                return BAD_USAGE;
            };
            let shown = branch.as_str().to_owned();
            let filter = ChangeFilter {
                states: ChangeStates::All,
                author: None,
                head: Some(branch),
                carrying: Vec::new(),
                closing: Vec::new(),
                merged_since: None,
                updated_since: None,
                numbers: Vec::new(),
                bodies: false,
            };
            let changes = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut host = match h.code_host(&OPERATOR) {
                    Ok(host) => host,
                    Err(o) => return (Err(o), reports),
                };
                let got = host.changes(&filter, bound(LIST_MAX));
                reports.extend(site::taken(PortName::CodeHost, &mut *host));
                (got, reports)
            })
            .await
            .map(|whole| whole.into_items());
            match changes {
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(&format!("{repo}: the changes of branch {shown}"), &o)
                    );
                    NOT_READ
                }
                Ok(mut changes) => {
                    // Oldest filed first, ties broken by number: the
                    // order never depends on what the site's own list
                    // happens to give.
                    changes.sort_by(|a, b| {
                        a.created
                            .cmp(&b.created)
                            .then_with(|| a.no.get().cmp(&b.no.get()))
                    });
                    for c in changes {
                        let _ = writeln!(
                            out,
                            "#{} state={} draft={} {}",
                            c.no.get(),
                            state_word(&c.state),
                            yes_no(c.draft),
                            c.title,
                        );
                    }
                    0
                }
            }
        }
        Verb::Issue { no, show } => {
            let Some(which) = BlueprintNo::new(*no) else {
                return BAD_USAGE;
            };
            let depth = match show {
                Show::Comments => Depth::Last {
                    notes: COMMENTS_LAST,
                },
                Show::Line | Show::Body => Depth::Cut { notes: 0 },
            };
            let got = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut bps = match h.blueprints(&OPERATOR) {
                    Ok(bps) => bps,
                    Err(o) => return (Err(o), reports),
                };
                let got = bps.blueprint(which, depth);
                reports.extend(site::taken(PortName::Blueprints, &mut *bps));
                (got, reports)
            })
            .await;
            match got {
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(&format!("{repo}: item {}", which.get()), &o)
                    );
                    NOT_READ
                }
                Ok(b) => {
                    match show {
                        Show::Body => {
                            let _ = write!(out, "{}", b.body);
                        }
                        Show::Line => {
                            let _ = writeln!(
                                out,
                                "#{} state={} {}",
                                which.get(),
                                if b.open { "open" } else { "closed" },
                                b.title,
                            );
                        }
                        Show::Comments => {
                            for c in &b.comments.items {
                                let _ = write!(out, "{}", comment_text(c));
                            }
                            if b.comments.more {
                                let _ = writeln!(
                                    err,
                                    "millwright: {repo}: item {}: it has older comments than the newest {COMMENTS_LAST}",
                                    which.get()
                                );
                            }
                        }
                    }
                    0
                }
            }
        }
        Verb::Branch { name } => {
            let Ok(branch) = Branch::new(name.clone()) else {
                let _ = writeln!(err, "millwright: not a branch name: {name}");
                return BAD_USAGE;
            };
            let shown = branch.as_str().to_owned();
            let got = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut host = match h.code_host(&OPERATOR) {
                    Ok(host) => host,
                    Err(o) => return (Err(o), reports),
                };
                let got = host.branch(&branch);
                reports.extend(site::taken(PortName::CodeHost, &mut *host));
                (got, reports)
            })
            .await;
            match got {
                Ok(Some(commit)) => {
                    let _ = writeln!(out, "{}", commit.as_str());
                    0
                }
                Ok(None) => {
                    let _ = writeln!(err, "millwright: {repo}: no branch {shown}");
                    1
                }
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(&format!("{repo}: branch {shown}"), &o)
                    );
                    NOT_READ
                }
            }
        }
        Verb::Epics => {
            let filter = Filter {
                open: Some(true),
                carrying: vec![Mark::Epic],
                ..Filter::default()
            };
            let eps = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut ts = match h.tickets(&OPERATOR) {
                    Ok(ts) => ts,
                    Err(o) => return (Err(o), reports),
                };
                let got = ts.list(&filter, bound(LIST_MAX));
                reports.extend(site::taken(PortName::Tickets, &mut *ts));
                (got, reports)
            })
            .await
            .map(|whole| whole.into_items());
            let eps = match eps {
                Ok(eps) => eps,
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(&format!("{repo}: the open epics"), &o)
                    );
                    return NOT_READ;
                }
            };
            for d in eps {
                let (key, title) = (d.key.clone(), d.title.clone());
                let events = site::pass(site, said, move |h| {
                    let mut reports = Vec::new();
                    let mut ts = match h.tickets(&OPERATOR) {
                        Ok(ts) => ts,
                        Err(o) => return (Err(o), reports),
                    };
                    let got = ts.history(
                        &key,
                        Window::Whole(bound(EVENTS_MAX)),
                        Some(&[HappenedKind::Marked, HappenedKind::Unmarked]),
                    );
                    reports.extend(site::taken(PortName::Tickets, &mut *ts));
                    (got, reports)
                })
                .await
                .map(|took| took.items);
                match events {
                    Ok(events) => {
                        for e in events.iter().filter(|e| is_approve(&e.what)) {
                            let _ = writeln!(
                                out,
                                "{} {} by={} at={} {title}",
                                key_word(&d.key),
                                if matches!(e.what, Happened::Marked(_)) {
                                    "approved"
                                } else {
                                    "set back"
                                },
                                e.by.as_ref().map_or("-", |a| a.login.as_str()),
                                e.at.map_or_else(|| "-".to_owned(), |at| iso(at.secs())),
                            );
                        }
                    }
                    Err(o) => {
                        let _ = writeln!(
                            err,
                            "millwright: {}",
                            site::failed(
                                &format!("{repo}: the history of {}", key_word(&d.key)),
                                &o
                            )
                        );
                        return NOT_READ;
                    }
                }
            }
            0
        }
        Verb::List { without } => {
            let want = match without {
                Some(w) => match Marks::open(site.as_ref()).word(w) {
                    Some(m) => Some(m),
                    None => {
                        let _ = writeln!(err, "millwright: {w}: not a mark's word");
                        return BAD_USAGE;
                    }
                },
                None => None,
            };
            let filter = Filter {
                open: Some(true),
                ..Filter::default()
            };
            let items = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut ts = match h.tickets(&OPERATOR) {
                    Ok(ts) => ts,
                    Err(o) => return (Err(o), reports),
                };
                let got = ts.list(&filter, bound(LIST_MAX));
                reports.extend(site::taken(PortName::Tickets, &mut *ts));
                (got, reports)
            })
            .await
            .map(|whole| whole.into_items());
            let mut items = match items {
                Ok(items) => items,
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(&format!("{repo}: the open items"), &o)
                    );
                    return NOT_READ;
                }
            };
            if let Some(want) = &want {
                items.retain(|d| !d.marks.contains(want));
            }
            // Oldest filed first, ties broken by key: the order never
            // depends on what the site's own list happens to give.
            items.sort_by(|a, b| {
                a.created
                    .cmp(&b.created)
                    .then_with(|| match (&a.key, &b.key) {
                        (TicketKey::Number(x), TicketKey::Number(y)) => x.cmp(y),
                        (TicketKey::Number(_), TicketKey::Key(_)) => std::cmp::Ordering::Less,
                        (TicketKey::Key(_), TicketKey::Number(_)) => std::cmp::Ordering::Greater,
                        (TicketKey::Key(x), TicketKey::Key(y)) => x.as_str().cmp(y.as_str()),
                    })
            });
            for d in items {
                let marks = if d.marks.is_empty() {
                    "-".to_owned()
                } else {
                    d.marks
                        .iter()
                        .map(|m| site.mark_name(m))
                        .collect::<Vec<_>>()
                        .join(",")
                };
                let _ = writeln!(out, "{} {marks} {}", key_word(&d.key), d.title);
            }
            0
        }
        Verb::Search { words, .. } => {
            let asked = words.clone();
            let took = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut ts = match h.tickets(&OPERATOR) {
                    Ok(ts) => ts,
                    Err(o) => return (Err(o), reports),
                };
                let got = ts.search(&asked, Within::Everything, None, SEARCH_FIRST);
                reports.extend(site::taken(PortName::Tickets, &mut *ts));
                (got, reports)
            })
            .await;
            match took {
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(&format!("{repo}: the search for {words:?}"), &o)
                    );
                    NOT_READ
                }
                Ok(took) => {
                    // The site's own order of relevance, as `file_issue
                    // search` keeps it.
                    for d in took.items {
                        let _ = writeln!(
                            out,
                            "{} state={} {}",
                            key_word(&d.key),
                            if d.state == TicketState::Open {
                                "open"
                            } else {
                                "closed"
                            },
                            d.title,
                        );
                    }
                    if took.more {
                        let _ = writeln!(
                            err,
                            "millwright: {repo}: the search for {words:?}: more items hold these words than the first {SEARCH_FIRST}, search with more words"
                        );
                    }
                    0
                }
            }
        }
        Verb::Edit { no, file } => {
            let Some(which) = BlueprintNo::new(*no) else {
                return BAD_USAGE;
            };
            let Some(text) = read_body(file) else {
                let _ = writeln!(
                    err,
                    "millwright: the body file cannot be read: {}",
                    file.display()
                );
                return BAD_USAGE;
            };
            let since = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut bps = match h.blueprints(&OPERATOR) {
                    Ok(bps) => bps,
                    Err(o) => return (Err(o), reports),
                };
                let got = bps
                    .blueprint(which, Depth::Cut { notes: 0 })
                    .map(|b| (b.revision, b.body));
                reports.extend(site::taken(PortName::Blueprints, &mut *bps));
                (got, reports)
            })
            .await;
            let (since, old) = match since {
                Ok(read) => read,
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(
                            &format!(
                                "{repo}: item {}: the revision to write against",
                                which.get()
                            ),
                            &o
                        )
                    );
                    return WRITE_FAILED;
                }
            };
            if let Some(code) = holds_key("the body", &added(&text, &old), err) {
                return code;
            }
            let words = by_hand::edit(repo, *no, None, &text);
            let link = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut bps = match h.blueprint_writes(&OPERATOR) {
                    Ok(bps) => bps,
                    Err(o) => return (Err(o), reports),
                };
                let got = bps.edit(which, None, Some(&text), &MarkerEdit::default(), &since);
                reports.extend(site::taken(PortName::Blueprints, &mut *bps));
                (got, reports)
            })
            .await;
            if refused_in_public(&link, site, said).await {
                return by_hand::hand(&words, repo, out, err);
            }
            write_link(link, "the edit", repo, *no, out, err)
        }
        Verb::Comment { no, file } => {
            let Some(which) = BlueprintNo::new(*no) else {
                return BAD_USAGE;
            };
            let Some(text) = read_body(file) else {
                let _ = writeln!(
                    err,
                    "millwright: the body file cannot be read: {}",
                    file.display()
                );
                return BAD_USAGE;
            };
            if let Some(code) = holds_key("the comment", &text, err) {
                return code;
            }
            let words = by_hand::comment(repo, *no, &text);
            let posted = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut bps = match h.blueprint_writes(&OPERATOR) {
                    Ok(bps) => bps,
                    Err(o) => return (Err(o), reports),
                };
                let got = bps.comment(which, &text, &[]);
                reports.extend(site::taken(PortName::Blueprints, &mut *bps));
                (got, reports)
            })
            .await
            .map(|posted| posted.link);
            if refused_in_public(&posted, site, said).await {
                return by_hand::hand(&words, repo, out, err);
            }
            write_link(posted, "the note", repo, *no, out, err)
        }
        Verb::Mark { no, on, word } => {
            let Some(key) = NonZeroU64::new(*no).map(TicketKey::Number) else {
                return BAD_USAGE;
            };
            let Some(mark) = Marks::open(site.as_ref()).word(word) else {
                let _ = writeln!(err, "millwright: {word}: not a mark's word");
                return BAD_USAGE;
            };
            let (on, mark) = (*on, mark);
            let did = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut ts = match h.ticket_writes(&OPERATOR) {
                    Ok(ts) => ts,
                    Err(o) => return (Err(o), reports),
                };
                let got = if on {
                    ts.mark(&key, &mark)
                } else {
                    ts.unmark(&key, &mark)
                };
                reports.extend(site::taken(PortName::Tickets, &mut *ts));
                (got, reports)
            })
            .await;
            failed_write(did, "the mark", repo, *no, err)
        }
        Verb::Open { title, file } => {
            if title.trim().is_empty() {
                let _ = writeln!(err, "millwright: open: the title is not empty");
                return BAD_USAGE;
            }
            let Some(text) = read_body(file) else {
                let _ = writeln!(
                    err,
                    "millwright: the body file cannot be read: {}",
                    file.display()
                );
                return BAD_USAGE;
            };
            let held = holds_key("the title", title, err);
            if let Some(code) = held.or_else(|| holds_key("the body", &text, err)) {
                return code;
            }
            let words = by_hand::issue(repo, title, &[], &text, false);
            let new = NewBlueprint {
                title: title.clone(),
                body: Body::Text(text),
                markers: Vec::new(),
            };
            let posted = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut bps = match h.blueprint_writes(&OPERATOR) {
                    Ok(bps) => bps,
                    Err(o) => return (Err(o), reports),
                };
                let got = bps.open(&new);
                reports.extend(site::taken(PortName::Blueprints, &mut *bps));
                (got, reports)
            })
            .await;
            if refused_in_public(&posted, site, said).await {
                return by_hand::hand(&words, repo, out, err);
            }
            match posted {
                Ok(posted) => {
                    let _ = writeln!(out, "{}", posted.link.as_str());
                    0
                }
                Err(o) => {
                    let _ = writeln!(
                        err,
                        "millwright: {}",
                        site::failed(&format!("{repo}: the new item {title:?}"), &o)
                    );
                    WRITE_FAILED
                }
            }
        }
        Verb::Close { no, dropped } => {
            let Some(key) = NonZeroU64::new(*no).map(TicketKey::Number) else {
                return BAD_USAGE;
            };
            let reason = if *dropped {
                CloseReason::NotPlanned
            } else {
                CloseReason::Done
            };
            let did = site::pass(site, said, move |h| {
                let mut reports = Vec::new();
                let mut ts = match h.ticket_writes(&OPERATOR) {
                    Ok(ts) => ts,
                    Err(o) => return (Err(o), reports),
                };
                let got = ts.close(&key, &reason);
                reports.extend(site::taken(PortName::Tickets, &mut *ts));
                (got, reports)
            })
            .await;
            if refused_in_public(&did, site, said).await {
                return by_hand::hand(&by_hand::close(repo, *no, *dropped), repo, out, err);
            }
            failed_write(did, "the close", repo, *no, err)
        }
    }
}

/// Whether the write that gave `got` was refused for being text on a public
/// repository ([`by_hand::shut`]): it is then the person's to post.
async fn refused_in_public<T>(got: &Got<T>, site: &Arc<dyn Site>, said: &Said) -> bool {
    matches!(got, Err(Outcome::Forbidden))
        && by_hand::shut(
            &site::pass(site, said, |h| {
                let mut host = match h.code_host(&OPERATOR) {
                    Ok(host) => host,
                    Err(o) => return (Err(o), Vec::new()),
                };
                let got = host.facts();
                (got, site::taken(PortName::CodeHost, &mut *host))
            })
            .await,
        )
}

/// The link a write gave, printed when it made one: a write that
/// failed is 1, the same exit every other write of this program gives.
fn write_link(
    link: Got<tehas_ports::WebLink>,
    what: &str,
    repo: &str,
    no: u64,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    match link {
        Ok(link) => {
            let _ = writeln!(out, "{}", link.as_str());
            0
        }
        Err(o) => {
            let _ = writeln!(
                err,
                "millwright: {}{}",
                site::failed(&format!("{repo}: item {no}: {what}"), &o),
                by_hand::nothing(&o)
            );
            WRITE_FAILED
        }
    }
}

/// A write that answered nothing: 1 with why, as every other write of
/// this program fails.
fn failed_write(did: Got<()>, what: &str, repo: &str, no: u64, err: &mut impl Write) -> u8 {
    match did {
        Ok(()) => 0,
        Err(o) => {
            let _ = writeln!(
                err,
                "millwright: {}{}",
                site::failed(&format!("{repo}: item {no}: {what}"), &o),
                by_hand::nothing(&o)
            );
            WRITE_FAILED
        }
    }
}

/// One bound, as the other reads take theirs.
fn bound(n: u32) -> Bound {
    Bound::from(NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN))
}

/// The code a write ends with where `text`, its `place`, looks like it holds
/// a secret, once `err` has heard why and in which line: `file_issue`'s own
/// check and words.
fn holds_key(place: &str, text: &str, err: &mut impl Write) -> Option<u8> {
    secret(place, text, "written")?;
    let ends: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
    let before = ends.partition_point(|end| secret(place, &text[..*end], "").is_none());
    let line = format!("{place}, line {}", before + 1);
    let stop = secret(&line, text, "written")?;
    let _ = writeln!(err, "millwright: {}", stop.why);
    Some(stop.code)
}

/// `text` with each line that `old` has left empty, so that a line keeps its
/// number: what an edit brings in. A private key counts as there before only
/// where all of it was.
fn added(text: &str, old: &str) -> String {
    let lines = |t: &str| -> Vec<String> { t.lines().map(|l| l.trim_end().to_owned()).collect() };
    let (text, old) = (lines(text), lines(old));
    let kept = |at: usize| {
        let mut whole = &text[at..=at];
        if text[at].contains("-----BEGIN") {
            let end = text[at..].iter().position(|l| l.contains("-----END"));
            whole = &text[at..end.map_or(text.len(), |n| at + n + 1)];
        }
        old.windows(whole.len()).any(|had| had == whole)
    };
    let new = (0..text.len()).map(|at| if kept(at) { "" } else { &text[at] });
    new.collect::<Vec<_>>().join("\n")
}

/// The body of a file, lossy as `file_issue` reads one.
fn read_body(path: &Path) -> Option<String> {
    std::fs::read(path)
        .ok()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// A comment: who wrote it and when, then its text as it was written, each
/// line set in by two spaces. A line at the margin is so never a comment's
/// own, whatever its author wrote.
fn comment_text(c: &Comment) -> String {
    let mut text = format!(
        "comment by={} at={}\n",
        c.author.as_ref().map_or("-", |a| a.login.as_str()),
        iso(c.created.secs())
    );
    for line in c.raw.as_deref().unwrap_or(&c.body).lines() {
        text.push_str(&format!("  {line}\n"));
    }
    text
}

/// The item's number, or its key when it has one.
fn key_word(key: &TicketKey) -> String {
    match key {
        TicketKey::Number(n) => format!("#{}", n.get()),
        TicketKey::Key(k) => k.as_str().to_owned(),
    }
}

/// The change's state, in the words the line uses.
fn state_word(state: &ChangeState) -> &'static str {
    match state {
        ChangeState::Open => "open",
        ChangeState::Merged { .. } => "merged",
        ChangeState::Closed { .. } => "closed",
    }
}

/// `yes` or `no`, for the two words that have no third.
fn yes_no(yes: bool) -> &'static str {
    if yes { "yes" } else { "no" }
}

/// Whether the head conflicts: `yes` of a read that says it does,
/// `unknown` of one that cannot say.
fn conflict_word(mergeable: &tehas_ports::Mergeable) -> &'static str {
    match mergeable {
        tehas_ports::Mergeable::Yes => "no",
        tehas_ports::Mergeable::No(_) => "yes",
        tehas_ports::Mergeable::Unknown => "unknown",
    }
}

/// The latest word of each reviewer, folded to one: any last answer
/// asks for changes, else any approved, else any commented, else none.
fn reviews_word(reviews: &[Review]) -> &'static str {
    let mut latest: Vec<(String, &Verdict)> = Vec::new();
    for r in reviews {
        let who = r.by.as_ref().map_or("-", |a| a.login.as_str()).to_owned();
        match latest.iter_mut().find(|(w, _)| *w == who) {
            Some(slot) => slot.1 = &r.verdict,
            None => latest.push((who, &r.verdict)),
        }
    }
    if latest
        .iter()
        .any(|(_, v)| matches!(v, Verdict::ChangesAsked))
    {
        "changes"
    } else if latest.iter().any(|(_, v)| matches!(v, Verdict::Approved)) {
        "approved"
    } else if latest.is_empty() {
        "none"
    } else {
        "commented"
    }
}

/// Whether this event moved the approve mark: what `epics` reads for.
fn is_approve(what: &Happened) -> bool {
    matches!(
        what,
        Happened::Marked(Mark::Act(Act::Approve)) | Happened::Unmarked(Mark::Act(Act::Approve))
    )
}
