//! What `industry-wizard serve` reads before it starts anything: its
//! `config.json` and the secrets. The file is written from the settings on
//! another machine, so what `settings` checked is checked again here.
//! Anything missing or malformed is refused, and the service does not start
//! (AGENTS rule 2).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use settings::Wizard;

use crate::workshop::authority;

/// The variable in the secrets that holds the App's private key, as the
/// `.pem` file. The App is the workshop's (the millwright's), so the key is
/// the workshop's too. Its tokens are asked read-only, see [`crate::app::READ_ONLY`].
pub const APP_KEY: &str = settings::WORKSHOP_APP_KEY;
/// The gateway caller whose key the wizard uses: millwright's, as the workshop
/// does, so the wizard's pool must be millwright's.
pub const CALLER: &str = settings::MILLWRIGHT;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub wizard: Wizard,
    pub gateway_url: String,
    pub workshop: WorkshopReach,
    /// The workshop's App, `[workshop] app_id` and `installation`, which the
    /// wizard reads repositories as. None: every repository is read as a
    /// stranger reads it.
    pub app: Option<AppId>,
    pub factories: BTreeMap<String, Factory>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkshopReach {
    /// Where the workshop listens, on this machine.
    pub url: String,
    /// The landing site's origin, `[workshop] url`: the workshop serves the
    /// wizard's routes only to its host.
    pub landing: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppId {
    pub id: u64,
    pub installation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Factory {
    /// `owner/name`.
    pub repo: String,
    /// The project whose memory is searched.
    pub project: String,
    /// The one origin that may frame its page. None: no page may.
    pub dashboard: Option<String>,
}

/// The config at `path`, or every problem it has.
pub fn load(path: &Path) -> Result<Config, String> {
    let at = path.display();
    let text = std::fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let config: Config = serde_json::from_str(&text).map_err(|e| format!("{at}: {e}"))?;
    let problems = problems(&config);
    if problems.is_empty() {
        Ok(config)
    } else {
        Err(format!("{at}: {}", problems.join("; ")))
    }
}

/// The host of an origin, without its scheme and port.
fn host(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, r)| r);
    rest.split(':').next().unwrap_or(rest)
}

pub fn problems(c: &Config) -> Vec<String> {
    let mut out = Vec::new();
    let mut check = |ok: bool, what: String| {
        if !ok {
            out.push(what);
        }
    };
    let w = &c.wizard;
    check(
        settings::is_server_url(&c.gateway_url),
        "gateway_url is not an http(s) URL without a user or a query".to_owned(),
    );
    check(w.listen.port() != 0, "wizard listen has no port".to_owned());
    check(
        settings::is_origin(&w.url),
        "wizard url is not an origin".to_owned(),
    );
    check(
        settings::is_model(&w.model),
        "wizard model is not a model id".to_owned(),
    );
    check(
        settings::is_name(&w.pool),
        "wizard pool is not a name".to_owned(),
    );
    let l = &w.limits;
    check(
        l.messages_per_10_minutes != 0
            && l.drafts_per_person != 0
            && l.filed_per_person_per_day != 0
            && l.tokens_per_factory_per_day != 0
            && l.messages_per_draft != 0
            && l.tokens_per_draft != 0,
        "a wizard limit of 0 lets no one in".to_owned(),
    );
    check(
        settings::is_server_url(&c.workshop.url),
        "workshop url is not an http(s) URL without a user or a query".to_owned(),
    );
    check(
        settings::is_origin(&c.workshop.landing) && authority(&c.workshop.landing).is_some(),
        "workshop landing is not an origin".to_owned(),
    );
    if let Some(app) = &c.app {
        check(
            app.id != 0 && app.installation != 0,
            "app id and installation must be IDs".to_owned(),
        );
    }
    check(!c.factories.is_empty(), "no factory is named".to_owned());
    for (name, f) in &c.factories {
        let problem = |what: &str| format!("factory {name:?}: {what}");
        check(settings::is_name(name), problem("not a factory's name"));
        check(
            settings::is_repo(&f.repo) && crate::valid_repo(&f.repo),
            problem("repo is not owner/name"),
        );
        check(
            settings::is_name(&f.project),
            problem("project is not a name"),
        );
        if let Some(d) = &f.dashboard {
            check(
                settings::is_origin(d),
                problem("dashboard is not an origin"),
            );
            check(
                host(d) != host(&w.url),
                problem("dashboard is on the wizard's own host"),
            );
        }
    }
    out
}

/// A secret from its file: readable by its owner only, and not empty. The
/// error names the file, never what is in it.
pub fn secret(path: &Path) -> Result<String, String> {
    concierge::config::secret(path)
}
