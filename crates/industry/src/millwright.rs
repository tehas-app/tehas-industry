//! `industry millwright`: one run of millwright over the factories it decides
//! for (spec, "Millwright"). Millwright acts as the industry's GitHub App,
//! the account the factories post as too: its login is `GET /app`, its token
//! an installation token narrowed to the factories' repositories. Comments
//! are told apart by marker, not by author. Its gateway key comes from
//! industry's secrets.

use std::path::Path;

use millwright::facts::Factory;
use millwright::github::Gh;
use millwright::run;
use millwright::tickets::Index;
use settings::Settings;

use crate::create::{self, Runner};
use crate::github::{self, App, Scope};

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

/// Why the run could not start: a setting or token is missing or wrong (78),
/// or GitHub could not be asked (1).
#[derive(Debug)]
pub enum Stop {
    Settings(String),
    Failed(String),
}

/// Who the batch millwright acts as and the token it acts with.
pub struct Acts {
    /// The app's login, `<slug>[bot]`: millwright's, and the factories' that
    /// have no app of their own.
    pub me: String,
    pub token: String,
}

/// The app's login, and an installation token of it over the repositories of
/// `b`'s factories, nothing wider. The `MW_MILLWRIGHT_LOGIN` that mcp verbs
/// need is `me`; the batch run asks no mcp verb itself.
pub fn act_as<R: Runner>(r: &R, b: &settings::Millwright, app: &App) -> Result<Acts, Stop> {
    let me = github::login(r, app).map_err(Stop::Failed)?;
    let repos: Vec<&str> = b.factories.values().map(|d| d.repo.as_str()).collect();
    let anchor = repos
        .first()
        .ok_or_else(|| Stop::Settings("[millwright] names no factory".into()))?;
    let owner = anchor.split_once('/').map(|(o, _)| o).unwrap_or_default();
    let mut names: Vec<String> = repos
        .iter()
        .filter_map(|r| r.split_once('/'))
        .filter(|(o, _)| *o == owner)
        .map(|(_, n)| n.to_owned())
        .collect();
    names.sort();
    names.dedup();
    let token = github::mint(r, app, anchor, Some(&Scope::agents(&names))).map_err(Stop::Failed)?;
    Ok(Acts { me, token })
}

/// The factories millwright decides for. Every comment of theirs and of
/// millwright's is the app's, so `bot` is `me`.
pub fn factories(b: &settings::Millwright, me: &str) -> Vec<Factory> {
    b.factories
        .iter()
        .map(|(name, d)| Factory {
            project: name.clone(),
            repo: d.repo.clone(),
            bot: me.to_owned(),
            me: me.to_owned(),
            allowed: d.allowed.clone(),
            control: d.control,
            max_starts: d.max_starts,
            gives_files: d.gives_files,
        })
        .collect()
}

/// The line millwright says when it skips `name` this run, none when it
/// runs. A factory on a tehas release older than [`create::MIN_TEHAS`]
/// gives its cycles a token of the same app, so a comment there that is the
/// app's and carries millwright's marker may be a cycle's, and its old
/// dispatcher ignores what millwright does. A tag that is no release, a
/// branch of a checkout, counts as new.
pub fn skipped(s: &Settings, name: &str) -> Option<String> {
    let tag = &s.factories.get(name)?.tag;
    create::check_min_tehas(tag).err().map(|_| {
        format!(
            "{name}: skipped: tehas {tag} is older than {}, so the app's comments there are not \
             millwright's to trust; upgrade the factory",
            create::MIN_TEHAS
        )
    })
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
    let key_env = settings::gateway_key_env(settings::MILLWRIGHT);
    let key = token(&own, &key_env)
        .ok_or_else(|| Stop::Settings(format!("{key_env} is not in industry's secrets")))?;
    let app = settings::app_id(s, &own)
        .and_then(|id| App::from(id, &settings::app_key(&own)?))
        .map_err(Stop::Settings)?;
    let acts = act_as(&create::System, b, &app)?;
    let gh = Gh::new(acts.token);
    let mut factories = factories(b, &acts.me);
    // A factory with an app of its own posts as that app, not as millwright.
    for f in &mut factories {
        f.bot = s.bot_of(&f.project, &acts.me);
    }

    let mut index = Index::open(&b.tickets).map_err(Stop::Settings)?;
    let model = run::gateway(&g.url, &b.pool, key, &b.model);
    let mut all = true;
    for f in &factories {
        if let Some(line) = skipped(s, &f.project) {
            say(&line);
            continue;
        }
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
