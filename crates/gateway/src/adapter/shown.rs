//! What the settings give the rows while the gateway runs, by
//! [`settings::view::rows`], which the writers of the rows ask too. A row of
//! the workshop is served for the projects: the repositories of the factories
//! `[workshop]` shows, and the annex's that takes the workshop's reports. A
//! row of the host is given the files of a repository whose files the host
//! reads.
//!
//! The first is asked with each request of a row of the workshop, the second
//! when a row of the host asks for the files, and neither for a factory's
//! certificate. Each question looks at the settings files
//! ([`settings::files_now`]) and loads them again only when one changed. Files
//! that change while they are loaded, or that a git run may be writing, are
//! between two states: what the last reading gave stands, and the next
//! question looks again. Settings that do not load give neither, and settings
//! that name no factory give no project.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use settings::Settings;
use settings::view::{Named, Place, annex, rows};

/// The least between two readings of settings that gave nothing and whose
/// files stand as they were: what stopped it can lie outside them, as a
/// certificate or git's lock does.
const AGAIN: Duration = Duration::from_secs(10);

/// What the rows are given, from the settings folder `root`.
pub(crate) struct Shown {
    /// The settings folder. None leaves the state as it is for good.
    root: Option<PathBuf>,
    state: Mutex<State>,
}

/// Repositories, or why there are none.
type Repos = Result<Vec<String>, String>;

/// What one kind of row is given.
struct List {
    now: Repos,
    /// What the log said last.
    said: Repos,
    /// The log's words before the repositories, and its words for none.
    words: (&'static str, &'static str),
}

/// What the last reading saw.
struct State {
    /// The files it was of.
    files: String,
    at: Option<Instant>,
    /// The projects of the workshop's rows.
    projects: List,
    /// The repositories whose files the host reads, beside the settings'.
    on_host: List,
    #[cfg(test)]
    said: Vec<String>,
    #[cfg(test)]
    reads: usize,
}

impl Shown {
    pub(crate) fn of(root: Option<PathBuf>) -> Shown {
        Shown {
            root,
            state: Mutex::new(State {
                files: String::new(),
                at: None,
                projects: List::of((
                    "the workshop is served",
                    "the workshop is served the files of the settings repository and nothing else",
                )),
                on_host: List::of((
                    "the host is given the files of the settings repository and of",
                    "the host is given the files of the settings repository alone",
                )),
                #[cfg(test)]
                said: Vec::new(),
                #[cfg(test)]
                reads: 0,
            }),
        }
    }

    /// Whether `repo` is one of the projects, by the settings as they stand.
    pub(crate) fn has(&self, repo: &str) -> bool {
        self.gives(|state| &mut state.projects, repo)
    }

    /// Whether the settings as they stand have the host read `repo`'s files.
    pub(crate) fn on_host(&self, repo: &str) -> bool {
        self.gives(|state| &mut state.on_host, repo)
    }

    /// Whether `repo` is on `list`, by the settings as they stand.
    fn gives(&self, list: fn(&mut State) -> &mut List, repo: &str) -> bool {
        let mut state = self.state.lock().unwrap();
        if let Some(root) = &self.root {
            state.refresh(root);
        }
        if let Some(line) = list(&mut state).news() {
            eprintln!("adapter listener: {line}");
            #[cfg(test)]
            state.said.push(line);
        }
        let repos = list(&mut state).now.as_deref().unwrap_or_default();
        repos.iter().any(|r| r.eq_ignore_ascii_case(repo))
    }
}

impl List {
    fn of(words: (&'static str, &'static str)) -> List {
        List {
            now: Err(String::new()),
            said: Err(String::new()),
            words,
        }
    }

    /// The line for the log, where the list is another one than it said last.
    fn news(&mut self) -> Option<String> {
        if self.now == self.said {
            return None;
        }
        self.said.clone_from(&self.now);
        let (some, none) = self.words;
        Some(match &self.now {
            Ok(repos) if repos.is_empty() => none.to_owned(),
            Ok(repos) => format!("{some} {}", repos.join(", ")),
            Err(why) => format!(
                "{none}, until this is put right there and pulled (no restart is needed): {}",
                why.replace('\n', "; ")
            ),
        })
    }
}

impl State {
    fn refresh(&mut self, root: &Path) {
        let (files, git) = settings::files_now(root);
        let gave = self.projects.now.is_ok() || self.on_host.now.is_ok();
        let stands = gave || self.at.is_some_and(|at| at.elapsed() < AGAIN);
        if stands && files == self.files {
            return;
        }
        let read = match git {
            Ok(true) => return,
            Ok(false) => settings::load(root).map_err(|problems| problems.to_string()),
            Err(left) => Err(left),
        };
        #[cfg(test)]
        {
            self.reads += 1;
        }
        let (after, git) = settings::files_now(root);
        if after != files || git == Ok(true) {
            return;
        }
        (self.files, self.at) = (files, Some(Instant::now()));
        (self.projects.now, self.on_host.now) = match read {
            Ok(s) => (projects(&s), on_host(&s)),
            Err(why) => (Err(why.clone()), Err(why)),
        };
    }
}

/// The projects the settings `s` give the workshop.
fn projects(s: &Settings) -> Repos {
    if s.workshop.as_ref().is_none_or(|w| w.factories.is_empty()) {
        return Err("[workshop] factories names no factory".to_owned());
    }
    let shown = rows(s, Place::Workshop, &Named::default())
        .map_err(|why| format!("the workshop's rows: {why}"))?;
    let annex = annex::spec(annex::NAME).map(|a| a.repo.to_owned());
    Ok(shown
        .into_iter()
        .map(|r| r.repository)
        .chain(annex)
        .collect())
}

/// The repositories whose files the settings `s` have the host read.
fn on_host(s: &Settings) -> Repos {
    let rows =
        rows(s, Place::Host, &Named::default()).map_err(|why| format!("the host's rows: {why}"))?;
    let read = rows.into_iter().filter(|row| row.files);
    Ok(read.map(|row| row.repository).collect())
}

#[cfg(test)]
impl Shown {
    /// The projects `projects`, and the files of `on_host` for the host,
    /// whatever the settings say.
    pub(crate) fn fixed(projects: &[&str], on_host: &[&str]) -> Shown {
        let shown = Shown::of(None);
        let list = |repos: &[&str]| Ok(repos.iter().map(|r| (*r).to_owned()).collect());
        let mut state = shown.state.lock().unwrap();
        (state.projects.now, state.on_host.now) = (list(projects), list(on_host));
        drop(state);
        shown
    }

    /// Every line said so far.
    pub(crate) fn said(&self) -> Vec<String> {
        self.state.lock().unwrap().said.clone()
    }

    /// How often the settings were read.
    pub(crate) fn reads(&self) -> usize {
        self.state.lock().unwrap().reads
    }

    /// As if the last reading were as old as one that is made again.
    pub(crate) fn wait(&self) {
        self.state.lock().unwrap().at = Instant::now().checked_sub(AGAIN);
    }
}
