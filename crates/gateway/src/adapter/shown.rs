//! What the settings give the rows while the gateway runs, by
//! [`settings::view::rows`], which the writers of the rows ask too. A row of
//! the workshop is served for the projects: the repositories of the factories
//! `[workshop]` shows, and the annex's that takes the workshop's reports. A
//! row of the workshop is given the agent's scope and the reads alone for a
//! repository that is no project and that the `millwright.env` of a factory it
//! shows names, as the chat's verbs need
//! ([`settings::view::workshop_millwright_repos`]). A
//! row of the host is given the files of a repository whose files the host
//! reads. One whose repository is only a plugin's, or that nothing names, is
//! given nothing beside them ([`Shown::host_works`]).
//!
//! The first two are asked together, by one reading, with each request of a
//! row of the workshop ([`Shown::kind`]). Whether the host works on more than
//! the files is asked with each request of a row of the host, and the files
//! when it asks for them; a factory's certificate asks none of this. Each
//! question looks at the settings files ([`settings::files_now`]) and loads
//! them again only when one changed. Files that change while they are loaded,
//! or that a git run may be writing, are between two states: what the last
//! reading gave stands, and the next question looks again. Settings that do
//! not load give no project and no files, and leave what the host works on as
//! the last that loaded had it; settings that name no factory give no project.

use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::Arc;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use settings::Settings;
use settings::view::{Named, Place, Purpose, annex, rows, workshop_repos};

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

/// The workshop's repositories, its components' names and `[workshop]
/// public_text`, or why the settings do not say.
type Chat = Result<(Vec<String>, Vec<String>, bool), String>;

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
    /// The repositories the host's commands work on: the factories', and
    /// those whose files it reads for more than a plugin.
    works: Repos,
    /// The repositories the factories of the workshop name for the chat's
    /// verbs, beside the projects.
    named: List,
    /// All the workshop works on, and whether its chat may write text on a
    /// public one beside a private one.
    chat: Chat,
    #[cfg(test)]
    said: Vec<String>,
    #[cfg(test)]
    reads: usize,
    #[cfg(test)]
    script: Option<Script>,
}

/// The projects and the named repositories a law sets before each question,
/// one pair a question, as a pull that lands between two of them would.
#[cfg(test)]
pub(crate) type Script = Arc<Mutex<std::collections::VecDeque<(Vec<String>, Vec<String>)>>>;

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
                works: Err(String::new()),
                named: List::of((
                    "the workshop's chat is given the agent's scope and the reads alone on",
                    "the workshop's chat reaches no repository beside the projects",
                )),
                chat: Err(String::new()),
                #[cfg(test)]
                said: Vec::new(),
                #[cfg(test)]
                reads: 0,
                #[cfg(test)]
                script: None,
            }),
        }
    }

    /// The settings at `root`, of which the gateway loaded `loaded` as it
    /// started. That says what the host works on until a reading of its own
    /// does: a git lock that a crash left can hold the first one up for long.
    pub(crate) fn begun(root: &Path, loaded: &Settings) -> Shown {
        let shown = Shown::of(Some(root.to_owned()));
        shown.state.lock().unwrap().works = works(loaded);
        shown
    }

    /// The settings folder, where there is one.
    pub(crate) fn root(&self) -> Option<PathBuf> {
        self.root.clone()
    }

    /// What `repo` is to a row of the workshop, by one reading of the
    /// settings as they stand: one of the projects, a repository the
    /// factories of the workshop name for the chat's verbs, or neither. A
    /// request asks this once, so a pull that lands while it is judged gives
    /// it the one answer or the other, never half of each.
    pub(crate) fn kind(&self, repo: &str) -> Kind {
        let mut state = self.now();
        if state.gives(|state| &mut state.projects, repo) {
            Kind::Project
        } else if state.gives(|state| &mut state.named, repo) {
            Kind::Named
        } else {
            Kind::Neither
        }
    }

    /// Whether the settings as they stand have the host read `repo`'s files.
    pub(crate) fn on_host(&self, repo: &str) -> bool {
        self.now().gives(|state| &mut state.on_host, repo)
    }

    /// Whether a command of the host works on `repo` beside reading a
    /// plugin's code there, by the settings that loaded last. No answer is
    /// a no, and the log says why there is no newer one.
    pub(crate) fn host_works(&self, repo: &str) -> bool {
        let mut state = self.now();
        let works = |r: &String| r.eq_ignore_ascii_case(repo);
        let yes = state.works.as_ref().is_ok_and(|all| all.iter().any(works));
        if !yes {
            state.say(|state| &mut state.on_host);
        }
        yes
    }

    /// All the workshop works on and `[workshop] public_text`, by the
    /// settings as they stand.
    pub(crate) fn chat(&self) -> Chat {
        self.now().chat.clone()
    }

    /// The state, of the settings as they stand.
    fn now(&self) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap();
        if let Some(root) = &self.root {
            state.refresh(root);
        }
        #[cfg(test)]
        state.next();
        state
    }
}

/// What a repository is to a row of the workshop ([`Shown::kind`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// One of the projects.
    Project,
    /// No project, and named for the chat's verbs.
    Named,
    /// Neither of the two.
    Neither,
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
    /// Name `list` in the log, when it is another one than it said last.
    fn say(&mut self, list: fn(&mut State) -> &mut List) {
        if let Some(line) = list(self).news() {
            eprintln!("adapter listener: {line}");
            #[cfg(test)]
            self.said.push(line);
        }
    }

    /// Whether `repo` is on `list`, which the log names ([`State::say`]).
    fn gives(&mut self, list: fn(&mut State) -> &mut List, repo: &str) -> bool {
        self.say(list);
        let repos = list(self).now.as_deref().unwrap_or_default();
        repos.iter().any(|r| r.eq_ignore_ascii_case(repo))
    }

    fn refresh(&mut self, root: &Path) {
        let (files, git) = settings::files_now(root);
        let gave = self.projects.now.is_ok() || self.on_host.now.is_ok() || self.named.now.is_ok();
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
        // Kept where the settings do not load, so that a plugin's row grows no
        // wider by that.
        if let Ok(works) = read.as_ref().map_err(String::clone).and_then(works) {
            self.works = Ok(works);
        }
        self.chat = read.as_ref().map_err(Clone::clone).and_then(|s| {
            let public_text = s.workshop.as_ref().is_some_and(|w| w.public_text);
            workshop_repos(s).map(|(repos, components)| (repos, components, public_text))
        });
        (self.projects.now, self.on_host.now, self.named.now) = match read {
            Ok(s) => (projects(&s), on_host(&s), named(&s)),
            Err(why) => (Err(why.clone()), Err(why.clone()), Err(why)),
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
    let annex = s.registry.spec(annex::NAME).map(|a| a.repo.to_owned());
    Ok(shown
        .into_iter()
        .filter(|r| r.purpose == Purpose::Project)
        .map(|r| r.repository)
        .chain(annex)
        .collect())
}

/// The repositories that the factories the settings `s` give the workshop
/// name for the chat's verbs, and that are no project of it. A file that
/// cannot be read gives none, as the create gives them no row; a value that
/// is refused names nothing, as the verbs refuse it.
fn named(s: &Settings) -> Repos {
    let (named, _) = settings::view::workshop_millwright_repos(s)
        .map_err(|why| format!("the workshop's rows: {why}"))?;
    let projects = projects(s).unwrap_or_default();
    let project = |repo: &String| projects.iter().any(|p| p.eq_ignore_ascii_case(repo));
    Ok(named.into_iter().filter(|r| !project(r)).collect())
}

/// The repositories whose files the settings `s` have the host read.
fn on_host(s: &Settings) -> Repos {
    use port_site::entry;
    let entry = entry::adapter(
        entry::SHIPPED_LIST,
        entry::SHIPPED_PIN,
        entry::SHIPPED_WORLD,
    )?;
    let named = Named {
        code_host: entry.git_root.as_deref(),
        ..Named::default()
    };
    let rows = rows(s, Place::Host, &named).map_err(|why| format!("the host's rows: {why}"))?;
    let read = rows.into_iter().filter(|row| row.files);
    Ok(read.map(|row| row.repository).collect())
}

/// The repositories of the host's rows but those that stand for a plugin's
/// code alone.
fn works(s: &Settings) -> Repos {
    let rows =
        rows(s, Place::Host, &Named::default()).map_err(|why| format!("the host's rows: {why}"))?;
    Ok(rows.into_iter().map(|row| row.repository).collect())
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

    /// The same, with `named` named for the chat's verbs whatever the
    /// settings say.
    pub(crate) fn with_named(self, named: &[&str]) -> Shown {
        let list = named.iter().map(|r| (*r).to_owned()).collect();
        self.state.lock().unwrap().named.now = Ok(list);
        self
    }

    /// The same, with `works` what the host works on; None: no settings loaded
    /// since the start.
    pub(crate) fn with_works(self, works: Option<&str>) -> Shown {
        self.state.lock().unwrap().works = works
            .map(|repo| vec![repo.to_owned()])
            .ok_or_else(String::new);
        self
    }

    /// Whether `repo` is one of the projects, by the settings as they stand.
    pub(crate) fn has(&self, repo: &str) -> bool {
        self.now().gives(|state| &mut state.projects, repo)
    }

    /// No settings, and before each question the next pair of `script`, the
    /// projects and the named repositories, while it holds one.
    pub(crate) fn scripted(script: &Script) -> Shown {
        let shown = Shown::fixed(&[], &[]).with_named(&[]);
        shown.state.lock().unwrap().script = Some(Arc::clone(script));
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

#[cfg(test)]
impl State {
    /// The next pair of the script, if a law set one.
    fn next(&mut self) {
        let next = self
            .script
            .as_ref()
            .and_then(|s| s.lock().unwrap().pop_front());
        if let Some((projects, named)) = next {
            (self.projects.now, self.named.now) = (Ok(projects), Ok(named));
        }
    }
}
