//! `industry millwright`: one run of millwright over the factories it decides
//! for (spec, "Millwright"). The tokens come from industry's secrets: its own
//! GitHub token and gateway key, and each factory's GitHub token only to
//! learn who the factory's bot is. A factory that acts as a GitHub App names
//! its bot in its `instance.env`.

use std::path::Path;

use millwright::facts::Factory;
use millwright::github::{Gh, GitHub};
use millwright::model::Gateway;
use millwright::run;
use millwright::tickets::Index;
use settings::Settings;

use crate::create;

/// The lock that lets only one run go at a time.
pub const LOCK: &str = "millwright.lock";

/// The value `tokens` gives `name`, without quotes.
pub fn token(tokens: &str, name: &str) -> Option<String> {
    tokens
        .lines()
        .filter_map(|l| {
            let l = l.trim_start();
            let l = l.strip_prefix("export ").unwrap_or(l);
            let (n, v) = l.split_once('=')?;
            (n.trim() == name).then(|| v.trim().trim_matches(['"', '\'']).to_owned())
        })
        .next_back()
        .filter(|v| !v.is_empty())
}

/// The GitHub App factory `name` acts as, from its `instance.env`.
fn factory_app(s: &Settings, name: &str) -> Result<Option<settings::GithubApp>, Stop> {
    let f = s
        .factories
        .get(name)
        .ok_or_else(|| Stop::Settings(format!("{name}: no such factory")))?;
    let path = f.dir.join("instance.env");
    let text = std::fs::read_to_string(&path)
        .map_err(|e| Stop::Settings(format!("{}: {e}", path.display())))?;
    settings::github_app_in_env(&text)
        .map_err(|p| Stop::Settings(format!("{}: {}", path.display(), p.join("; "))))
}

/// Why the run could not start: a setting or token is missing or wrong (78),
/// or GitHub could not be asked (1).
pub enum Stop {
    Settings(String),
    Failed(String),
}

/// One run. Returns a line per factory, and whether every factory's run went
/// through.
pub async fn once(
    s: &Settings,
    repo: &Path,
    secrets: &Path,
    say: &mut impl FnMut(&str),
) -> Result<bool, Stop> {
    let b = s
        .millwright
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [millwright]".into()))?;
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [gateway]".into()))?;
    let own = create::tokens(secrets, repo, settings::MILLWRIGHT).map_err(Stop::Settings)?;
    let gh_token = token(&own, settings::MILLWRIGHT_TOKEN).ok_or_else(|| {
        Stop::Settings(format!(
            "{} is not in industry's secrets",
            settings::MILLWRIGHT_TOKEN
        ))
    })?;
    let key_env = settings::gateway_key_env(settings::MILLWRIGHT);
    let key = token(&own, &key_env)
        .ok_or_else(|| Stop::Settings(format!("{key_env} is not in industry's secrets")))?;

    let gh = Gh::new(gh_token);
    let me = gh.login().map_err(Stop::Failed)?;
    if me != b.login {
        return Err(Stop::Settings(format!(
            "{} is the token of {me:?}, not of millwright's login {:?}",
            settings::MILLWRIGHT_TOKEN,
            b.login
        )));
    }

    let mut factories = Vec::new();
    for (name, d) in &b.factories {
        let bot = match factory_app(s, name)? {
            // An app's token cannot ask GitHub who it is; its login is set.
            Some(app) => app.slug().to_owned(),
            None => {
                let theirs = create::tokens(secrets, repo, name).map_err(Stop::Settings)?;
                let bot_token = token(&theirs, "GH_TOKEN").ok_or_else(|| {
                    Stop::Settings(format!("{name}: GH_TOKEN is not in industry's secrets"))
                })?;
                Gh::new(bot_token).login().map_err(Stop::Failed)?
            }
        };
        if bot == me {
            return Err(Stop::Settings(format!(
                "{name}: the factory's bot is {bot}, millwright's own account; millwright must be an account of its own"
            )));
        }
        factories.push(Factory {
            project: name.clone(),
            repo: d.repo.clone(),
            bot,
            me: me.clone(),
            allowed: d.allowed.clone(),
            control: d.control,
            max_starts: d.max_starts,
            gives_files: d.gives_files,
        });
    }

    let mut index = Index::open(&b.tickets).map_err(Stop::Settings)?;
    let model = Gateway::new(&g.url, &b.pool, key, &b.model);
    let mut all = true;
    for f in &factories {
        match run::sync(&gh, &mut index, &f.project, &f.repo) {
            Ok((t, c)) => say(&format!(
                "{}: index: {t} tickets, {c} comments new or changed",
                f.project
            )),
            Err(e) => {
                say(&format!("{}: failed: the index: {e}", f.project));
                all = false;
                continue;
            }
        }
        match run::run(&gh, &model, &index, f).await {
            Ok(report) => say(&report.line(&f.project)),
            Err(e) => {
                say(&format!("{}: failed: {e}", f.project));
                all = false;
            }
        }
    }
    Ok(all)
}
