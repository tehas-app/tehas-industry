//! Which repositories need an adapter host, and where its callers run.
//!
//! One pure function answers, for a caller's place, every repository the
//! settings name that a program at that place reaches. The renderer of the
//! adapter hosts' units, the gateway's laws and `settings check` read it;
//! nothing here touches a file, a clock or the network.
//!
//! Each row carries an identifier: the start of the SHA-256 of the place's
//! word, a slash and the lower-cased repository name, eight lower-case hex
//! digits. Two rows with one identifier are a settings error: the answer
//! says so, and the command that reads it answers with its refusal exit.

use crate::view::annex::sha256sum_of;
use crate::{Backend, RELEASE_REPO_DEFAULT, Settings, Source};

/// Where a program that reaches a repository runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// On the industry host, as the `industry` user.
    Host,
    /// In the workshop's container.
    Workshop,
}

impl Place {
    /// The word of the place, the one its rows' identifiers are built over.
    pub fn word(&self) -> &'static str {
        match self {
            Place::Host => "host",
            Place::Workshop => "workshop",
        }
    }
}

/// The identifier of one row: eight lower-case hex digits.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowId(String);

impl RowId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The identifier of one repository at one place: the first eight hex
/// digits of the SHA-256 of `<place>/<repository>`, the repository name
/// lower-cased first.
pub fn row_id(place: Place, repository: &str) -> RowId {
    let text = format!("{}/{}", place.word(), repository.to_lowercase());
    RowId(sha256sum_of(text.as_bytes()).chars().take(8).collect())
}

/// The identifier of the credential host: the same rule over the word
/// `credential`.
pub fn credential_row() -> RowId {
    RowId(sha256sum_of(b"credential").chars().take(8).collect())
}

/// What a row is for, as [`rows`] gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// A factory's repository, or the one the workshop's reports go to.
    Project,
    /// The settings repository, whatever else it is.
    Settings,
    /// A backlog or a component of a factory, for the chat's verbs.
    Verbs,
    /// A repository whose files alone the host reads.
    Files,
}

/// One repository that needs a host of its own at one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: RowId,
    pub place: Place,
    pub repository: String,
    /// What the row is for. A repository that is several things has one row,
    /// and [`rows`] says which of them the row is for.
    pub purpose: Purpose,
    /// Whether the adapter host of the row may ask the token that reads this
    /// repository's files alone: the settings repository's at either place,
    /// and on the host also each repository whose files it reads. Any other
    /// host refuses that ask by itself, with nothing asked of the gateway.
    pub files: bool,
}

/// The repositories the settings name outside industry.toml, given by the
/// caller that holds them: `init` reads the settings repository's name from
/// its answers, and `provision::workshop_rows` the backlogs and the components
/// from each factory's `millwright.env`, so this module stays free of files.
#[derive(Clone, Copy, Debug, Default)]
pub struct Named<'a> {
    /// The repository the settings live in, `owner/name`.
    pub settings: &'a str,
    /// The backlog `file-issue` files findings in, when the caller has one.
    pub backlog: Option<&'a str>,
    /// The components `file-issue` searches, and the backlogs of a caller
    /// that has several (`provision::workshop_rows`): their rows are alike.
    pub components: &'a [&'a str],
    /// Where the code host of the adapter's app keeps its repositories,
    /// `https://<host>/`. None names no plugin's repository.
    pub code_host: Option<&'a str>,
}

/// The repositories whose files a command on the host reads, beside the
/// settings repository: every `[[skills]]` repository, the release repository
/// that `[backend] release_repo` names, and the repository of each annex the
/// settings hold. Each is read as a stranger where it is public, else with a
/// token that reads its files alone, minted over its row of the host.
/// tehas's own release repository is public, so it is not among them. So is
/// the repository of each plugin that is on for a factory, where it is on the
/// code host at `code_host`: industry hands a factory the code of one that is
/// not public. A repository may stand here twice, or be a factory's too.
fn file_repos<'a>(s: &'a Settings, code_host: Option<&str>) -> Vec<&'a str> {
    let Backend::Incus { source, .. } = &s.backend;
    let release = match source {
        Source::Release { repo } if !repo.eq_ignore_ascii_case(RELEASE_REPO_DEFAULT) => {
            Some(repo.as_str())
        }
        Source::Release { .. } | Source::Checkout { .. } => None,
    };
    let annexes = s
        .registry
        .iter()
        .filter(|spec| crate::view::annex::registered(s, spec.name).is_some())
        .map(|spec| spec.repo);
    let skills = s.skills.iter().map(|k| k.repo.as_str());
    let plugins = s
        .plugins
        .iter()
        .filter(|p| !p.factories.is_empty())
        .filter_map(|p| queue::login::project_at(code_host?, &p.repo));
    skills
        .chain(release)
        .chain(annexes)
        .chain(plugins)
        .collect()
}

/// Every repository the settings name that a program at `place` reaches,
/// each a row, in a stable order and no row twice:
///
/// - the host: every factory's repository, every repository whose files
///   alone it reads ([`file_repos`]) and the settings repository;
/// - the workshop: every factory the workshop shows, the settings
///   repository, the annex that takes the debug reports, and the backlog
///   and the components `file-issue` names.
///
/// A repository named more than once is one row, for the first [`Purpose`] in
/// the order above, except that the settings repository's row is always
/// [`Purpose::Settings`]: root on the host loads what is in it.
///
/// A repository name that is no `owner/name` is refused, and so are two
/// different repositories whose rows share one identifier.
pub fn rows(s: &Settings, place: Place, named: &Named) -> Result<Vec<Row>, String> {
    let mut repos: Vec<(String, Purpose)> = Vec::new();
    let mut push = |name: &str, purpose: Purpose| {
        // as the identifier does: one repository spelled two ways is one row.
        let stands = repos.iter_mut().find(|(r, _)| r.eq_ignore_ascii_case(name));
        match stands {
            Some((_, first)) if purpose == Purpose::Settings => *first = purpose,
            Some(_) => {}
            None if name.is_empty() => {}
            None => repos.push((name.to_owned(), purpose)),
        }
    };
    match place {
        Place::Host => {
            for f in s.factories.values() {
                push(&f.repo, Purpose::Project);
            }
            // The files token of a repository that is not public is minted
            // over the row of that repository.
            for repo in file_repos(s, named.code_host) {
                push(repo, Purpose::Files);
            }
            push(named.settings, Purpose::Settings);
        }
        Place::Workshop => {
            if let Some(w) = &s.workshop {
                for name in &w.factories {
                    if let Some(f) = s.factories.get(name) {
                        push(&f.repo, Purpose::Project);
                    }
                }
            }
            push(named.settings, Purpose::Settings);
            // Debug reports are filed in the annex registry's repository
            // of the annex industry runs in the container.
            if crate::view::annex::registered(s, crate::view::annex::NAME).is_some()
                && let Some(spec) = s.registry.spec(crate::view::annex::NAME)
            {
                push(spec.repo, Purpose::Project);
            }
            if let Some(b) = named.backlog {
                push(b, Purpose::Verbs);
            }
            for c in named.components {
                push(c, Purpose::Verbs);
            }
        }
    }
    for (r, _) in &repos {
        if !queue::login::is_repo(r) {
            return Err(format!("{r:?} is not a repository name of owner/name"));
        }
    }
    let mut reads = match place {
        Place::Host => file_repos(s, named.code_host),
        Place::Workshop => Vec::new(),
    };
    reads.push(named.settings);
    let mut out: Vec<Row> = Vec::new();
    for (repository, purpose) in repos {
        let id = row_id(place, &repository);
        let files = reads
            .iter()
            .any(|read| read.eq_ignore_ascii_case(&repository));
        if let Some(other) = out.iter().find(|row| row.id == id) {
            return Err(format!(
                "two rows share the identifier {}: {:?} and {:?}",
                id.as_str(),
                other.repository,
                repository
            ));
        }
        out.push(Row {
            id,
            place,
            repository,
            purpose,
            files,
        });
    }
    Ok(out)
}
