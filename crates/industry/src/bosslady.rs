//! `industry bosslady`: one run of bosslady over the factories it decides
//! for (spec, "Bosslady"). The tokens come from industry's secrets: its own
//! GitHub token and gateway key, and each factory's GitHub token only to
//! learn who the factory's bot is.

use std::path::Path;

use bosslady::facts::Factory;
use bosslady::github::{Gh, GitHub};
use bosslady::model::Gateway;
use bosslady::run;
use bosslady::tickets::Index;
use settings::Settings;

use crate::create;

/// The lock that lets only one run go at a time.
pub const LOCK: &str = "bosslady.lock";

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
        .bosslady
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [bosslady]".into()))?;
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [gateway]".into()))?;
    let own = create::tokens(secrets, repo, settings::BOSSLADY).map_err(Stop::Settings)?;
    let gh_token = token(&own, settings::BOSSLADY_TOKEN).ok_or_else(|| {
        Stop::Settings(format!(
            "{} is not in industry's secrets",
            settings::BOSSLADY_TOKEN
        ))
    })?;
    let key_env = settings::gateway_key_env(settings::BOSSLADY);
    let key = token(&own, &key_env)
        .ok_or_else(|| Stop::Settings(format!("{key_env} is not in industry's secrets")))?;

    let gh = Gh::new(gh_token);
    let me = gh.login().map_err(Stop::Failed)?;
    if me != b.login {
        return Err(Stop::Settings(format!(
            "{} is the token of {me:?}, not of bosslady's login {:?}",
            settings::BOSSLADY_TOKEN,
            b.login
        )));
    }

    let mut factories = Vec::new();
    for (name, d) in &b.factories {
        let theirs = create::tokens(secrets, repo, name).map_err(Stop::Settings)?;
        let bot_token = token(&theirs, "GH_TOKEN").ok_or_else(|| {
            Stop::Settings(format!("{name}: GH_TOKEN is not in industry's secrets"))
        })?;
        let bot = Gh::new(bot_token).login().map_err(Stop::Failed)?;
        if bot == me {
            return Err(Stop::Settings(format!(
                "{name}: the factory's bot is {bot}, bosslady's own account; bosslady must be an account of its own"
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
