//! What the workshop alone reads of the settings: the endpoints its landing
//! page lists, built from `[workshop] url`, `[gateway]` and the developers,
//! and the repositories the chat's verbs may act on beside each factory's
//! own: `MW_BACKLOG`, and each repository that `MW_COMPONENTS` names. The
//! verbs read those by [`millwright_repos`], and the workshop's rows and the
//! gateway by [`workshop_millwright_repos`], so a repository a verb takes is
//! one that the workshop has a row for, and one the verbs refuse has none.
//!
//! The rest the workshop reads stays at the crate's root, each for another
//! reason. `[workshop]`, `[gateway]` and the pools are sections
//! other crates read too. `app_id` and its message `NO_ADAPTER` are how
//! every command finds the app's ID, and the private `adapter_app_id` is how
//! Obeya's view reaches it.
//! `command_timeout` is a check the loader runs on each factory's
//! `millwright.env`, and the loader never imports from a view.

use crate::{GATEWAY_NAME, Models, Settings, dashboard_origin, env_value};

/// One pool as a person points a tool at it: the base URL on the tailnet
/// and the models there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    pub pool: String,
    pub url: String,
    pub models: Vec<String>,
}

/// The endpoints the landing page lists (spec
/// `2026-11-02-developer-callers.md`, "The endpoint list"): each pool with a
/// server, at `[workshop] url` with `industry` replaced by `gateway`. None
/// without `[workshop] url` or without a person to call it, since then no name
/// answers there.
pub fn endpoints(s: &Settings) -> Vec<Endpoint> {
    let (Some(url), Some(g)) = (
        s.workshop.as_ref().and_then(|c| c.url.as_deref()),
        &s.gateway,
    ) else {
        return Vec::new();
    };
    if s.developers.is_empty() {
        return Vec::new();
    }
    let Some(origin) = dashboard_origin(url, GATEWAY_NAME) else {
        return Vec::new();
    };
    let models = g.catalog.as_ref().map(Models::ids).unwrap_or_default();
    g.servers
        .iter()
        .filter(|(_, servers)| !servers.is_empty())
        .map(|(pool, _)| Endpoint {
            pool: pool.clone(),
            url: format!("{origin}/{pool}/v1"),
            models: models.clone(),
        })
        .collect()
}

/// The two settings from `var`, where an empty or blank one is not set:
/// `MW_BACKLOG`, when set, and the repositories of `MW_COMPONENTS` apart from
/// its `-` ones, each once as it is first written. `MW_BACKLOG` must name
/// one repository, and each word of `MW_COMPONENTS` be `name=owner/repo` or
/// `name=-`: a value of another shape is refused whole, and names nothing.
pub fn millwright_repos(
    var: impl Fn(&str) -> Option<String>,
) -> Result<(Option<String>, Vec<String>), String> {
    let get = |key: &str| var(key).filter(|v| !v.trim().is_empty());
    let backlog = get("MW_BACKLOG");
    if let Some(b) = backlog.as_deref().filter(|b| !queue::login::is_repo(b)) {
        return Err(format!("MW_BACKLOG is not owner/repo: {b}"));
    }
    let mut components: Vec<String> = Vec::new();
    for pair in get("MW_COMPONENTS").unwrap_or_default().split_whitespace() {
        match pair.split_once('=') {
            Some((_, "-")) => {}
            Some((_, repo)) if queue::login::is_repo(repo) => {
                if !components.iter().any(|c| c == repo) {
                    components.push(repo.to_owned());
                }
            }
            _ => {
                return Err(format!(
                    "MW_COMPONENTS is a list of name=owner/repo: {pair}"
                ));
            }
        }
    }
    Ok((backlog, components))
}

/// What the `millwright.env` of each factory that `[workshop] factories`
/// names gives the chat's verbs beside the factory's repository
/// ([`millwright_repos`]): every repository named, in the order of the
/// factories, each once however it is spelled, and then a line for each
/// file whose value is refused, which names nothing. A file that cannot be
/// read is an error: what it names is not known.
pub fn workshop_millwright_repos(s: &Settings) -> Result<(Vec<String>, Vec<String>), String> {
    let (mut repos, mut refused): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let shown = s.workshop.iter().flat_map(|w| w.factories.iter());
    for (name, f) in shown.filter_map(|name| Some((name, s.factories.get(name)?))) {
        let at = format!("factories/{name}/millwright.env");
        let text = std::fs::read_to_string(f.dir.join("millwright.env"))
            .map_err(|e| format!("{at}: {e}"))?;
        match millwright_repos(|key| env_value(&text, key)) {
            Ok((backlog, components)) => {
                for repo in backlog.into_iter().chain(components) {
                    if !repos.iter().any(|r| r.eq_ignore_ascii_case(&repo)) {
                        repos.push(repo);
                    }
                }
            }
            Err(e) => refused.push(format!(
                "{at}: {e}; the chat reaches no repository that this file names"
            )),
        }
    }
    Ok((repos, refused))
}

/// All the workshop works on: the repositories of the factories that
/// `[workshop] factories` names with each backlog and component of theirs,
/// and then the names of the components, with a repository or without. A
/// value of another shape is an error too: it may name one that is not known
/// here.
pub fn workshop_repos(s: &Settings) -> Result<(Vec<String>, Vec<String>), String> {
    let (mut repos, refused) = workshop_millwright_repos(s)?;
    if !refused.is_empty() {
        return Err(refused.join("; "));
    }
    let mut components = Vec::new();
    let shown = s.workshop.iter().flat_map(|w| w.factories.iter());
    for (name, f) in shown.filter_map(|name| Some((name, s.factories.get(name)?))) {
        if !repos.iter().any(|r| r.eq_ignore_ascii_case(&f.repo)) {
            repos.push(f.repo.clone());
        }
        let text = std::fs::read_to_string(f.dir.join("millwright.env"))
            .map_err(|e| format!("factories/{name}/millwright.env: {e}"))?;
        let named = env_value(&text, "MW_COMPONENTS").unwrap_or_default();
        let names = named.split_whitespace().filter_map(|c| c.split_once('='));
        components.extend(names.map(|(name, _)| name.to_owned()));
    }
    Ok((repos, components))
}

#[cfg(test)]
mod tests {
    use super::millwright_repos;

    type Named = (Option<String>, Vec<String>);

    fn of(lines: &[(&str, &str)]) -> Result<Named, String> {
        millwright_repos(|key| {
            lines
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn the_backlog_and_each_component_once_and_no_dash() {
        let got = of(&[
            ("MW_BACKLOG", "acme/backlog"),
            (
                "MW_COMPONENTS",
                "web=acme/web host=- parts=acme/parts more=acme/web",
            ),
        ])
        .unwrap();
        assert_eq!(got.0.as_deref(), Some("acme/backlog"));
        assert_eq!(got.1, ["acme/web", "acme/parts"]);
    }

    #[test]
    fn blank_settings_name_nothing() {
        assert_eq!(of(&[]).unwrap(), (None, Vec::new()));
        let blank = of(&[("MW_BACKLOG", " "), ("MW_COMPONENTS", "  ")]).unwrap();
        assert_eq!(blank, (None, Vec::new()));
    }

    #[test]
    fn a_value_of_another_shape_is_refused_whole() {
        for (key, value, says) in [
            (
                "MW_BACKLOG",
                "backlog",
                "MW_BACKLOG is not owner/repo: backlog",
            ),
            ("MW_BACKLOG", "a/b/c", "MW_BACKLOG is not owner/repo: a/b/c"),
            (
                "MW_COMPONENTS",
                "web=acme/web acme/parts",
                "MW_COMPONENTS is a list of name=owner/repo: acme/parts",
            ),
            (
                "MW_COMPONENTS",
                "web=acme",
                "MW_COMPONENTS is a list of name=owner/repo: web=acme",
            ),
        ] {
            assert_eq!(of(&[(key, value)]), Err(says.to_owned()), "{value}");
        }
    }
}
