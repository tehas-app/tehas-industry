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

use crate::Settings;
use crate::view::annex::sha256sum_of;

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

/// One repository that needs a host of its own at one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: RowId,
    pub place: Place,
    pub repository: String,
}

/// The repositories the settings name outside industry.toml, given by the
/// caller that holds them: `init` reads the settings repository's name from
/// its answers and the backlog and the components from the millwright's
/// layer, so this function stays free of files.
#[derive(Clone, Copy, Debug, Default)]
pub struct Named<'a> {
    /// The repository the settings live in, `owner/name`.
    pub settings: &'a str,
    /// The backlog `file-issue` files findings in, when named.
    pub backlog: Option<&'a str>,
    /// The components `file-issue` reads labels from.
    pub components: &'a [&'a str],
}

/// Every repository the settings name that a program at `place` reaches,
/// each a row, in a stable order and no row twice:
///
/// - the host: every factory's repository, every `[[skills]]` repository
///   and the settings repository;
/// - the workshop: every factory the workshop shows, the settings
///   repository, the annex that takes the debug reports, and the backlog
///   and the components `file-issue` names.
///
/// A repository name that is no `owner/name` is refused, and so are two
/// different repositories whose rows share one identifier.
pub fn rows(s: &Settings, place: Place, named: &Named) -> Result<Vec<Row>, String> {
    let mut repos: Vec<String> = Vec::new();
    let mut push = |name: &str| {
        // as the identifier does: one repository spelled two ways is one row.
        if !name.is_empty() && !repos.iter().any(|r| r.eq_ignore_ascii_case(name)) {
            repos.push(name.to_owned());
        }
    };
    match place {
        Place::Host => {
            for f in s.factories.values() {
                push(&f.repo);
            }
            // The lent eye of a skills repository mints through the row
            // of that repository: a hidden one needs its row to stand.
            for k in &s.skills {
                push(&k.repo);
            }
            push(named.settings);
        }
        Place::Workshop => {
            if let Some(w) = &s.workshop {
                for name in &w.factories {
                    if let Some(f) = s.factories.get(name) {
                        push(&f.repo);
                    }
                }
            }
            push(named.settings);
            // Debug reports are filed in the annex registry's repository
            // of the annex industry runs in the container.
            if crate::view::annex::registered(s, crate::view::annex::NAME).is_some()
                && let Some(spec) = crate::view::annex::spec(crate::view::annex::NAME)
            {
                push(spec.repo);
            }
            if let Some(b) = named.backlog {
                push(b);
            }
            for c in named.components {
                push(c);
            }
        }
    }
    for r in &repos {
        if !queue::login::is_repo(r) {
            return Err(format!("{r:?} is not a repository name of owner/name"));
        }
    }
    let mut out: Vec<Row> = Vec::new();
    for repository in repos {
        let id = row_id(place, &repository);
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
        });
    }
    Ok(out)
}
