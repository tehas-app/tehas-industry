//! `industry millwright`: one run of millwright over the factories it decides
//! for (spec, "Millwright"). Millwright acts as the industry's GitHub App,
//! the account the factories post as too: its login is the App's bot
//! account, read through the adapter's `Identity::me` (I4 slice 21). It reads
//! and writes each factory through the adapter's site of that repository,
//! as the App's agent (`millwright::BATCH`, I4 slice 14), whose
//! token the adapter mints narrowed to that one repository. Comments are
//! told apart by marker, not by author. Its gateway key comes from
//! industry's secrets.
//!
//! Every start is the factory's own `tehas start <n>`, run as its user
//! (tehas-industry#819), on the approval of the person whose act it is:
//! authority stays with a person. Millwright applies no `tehas:ready`. A
//! factory whose `tehas api` lacks `host-start`, or whose answer does not
//! read, is skipped and nothing starts there this run.

use std::io;
use std::path::Path;

use std::sync::Arc;

use millwright::Said;
use millwright::facts::Factory;
use millwright::run::{self, HostStart};
use millwright::tickets::Index;
use settings::Settings;
use tehas_ports::Site;

use provision::backend::{Backend, Incus, Output};
use provision::create;
use provision::github::App;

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

/// Who the batch millwright acts as.
pub struct Acts {
    /// The app's login, `<slug>[bot]`: millwright's, and the factories' that
    /// have no app of their own.
    pub me: String,
}

/// The App's login, `<slug>[bot]`, read through the adapter as the batch
/// run's actor (`millwright::BATCH`) on `site`, a factory's site: the App's
/// bot account `Identity::me` answers (I4 slice 21). The
/// `MW_MILLWRIGHT_LOGIN` that mcp verbs need is `me`; the batch run asks no
/// mcp verb itself. No token is minted here: each factory's site mints its
/// own, an agent's over that repository alone.
pub async fn act_as(site: &Arc<dyn Site>, b: &settings::Millwright) -> Result<Acts, Stop> {
    if b.factories.is_empty() {
        return Err(Stop::Settings("[millwright] names no factory".into()));
    }
    let me = github_client::ports::blocking(site, github_client::ports::MILLWRIGHT, |h| {
        h.identity(&millwright::BATCH)?.me()
    })
    .await
    .map_err(|o| Stop::Failed(format!("the App's account: {}", o.line())))?;
    Ok(Acts {
        me: queue::login::bot_login(me.login.as_str()),
    })
}

/// The adapter's site of `repo`, as the App: the batch run's one site per
/// factory, its tokens minted with the App's key.
fn site_of(app: &App, repo: &str) -> Result<Arc<dyn Site>, Stop> {
    github_client::ports::app_site(
        "industry-millwright",
        repo,
        github_client::app::App {
            id: app.id,
            pem: app.pem.clone(),
        },
        None,
        None,
    )
    .map_err(Stop::Settings)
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
            bot_id: None,
        })
        .collect()
}

/// The line millwright says when it skips `name` this run, none when it
/// runs. A factory on a tehas release older than [`factory_api::LOWEST`] is
/// not one industry manages, so millwright does not act on it (AGENTS.md
/// rule 2). A tag that is no release, a branch of a checkout, counts as new.
pub fn skipped(s: &Settings, name: &str) -> Option<String> {
    let tag = &s.factories.get(name)?.tag;
    provision::lifecycle::check_supported(tag)
        .err()
        .map(|e| format!("{name}: skipped: {e}; upgrade the factory"))
}

/// Whether millwright may start work at a factory, from what its `tehas api
/// --json` gave: only where it lists every feature in
/// [`factory_api::NEEDED`], `host-start` among them, since every start is
/// the factory's `tehas start`. A command that failed, an answer that does
/// not read or a factory that lacks a feature is an error, and nothing
/// starts there: no label stands in (rule 2).
pub fn can_start(answer: io::Result<Output>) -> Result<(), String> {
    let out = answer.map_err(|e| format!("tehas api: {e}"))?;
    if !out.ok() {
        return Err(format!("tehas api: {}", out.failure()));
    }
    let text = std::str::from_utf8(&out.stdout).map_err(|_| "tehas api: not UTF-8".to_owned())?;
    let api = factory_api::Api::parse(text.trim()).map_err(|e| format!("tehas api: {e}"))?;
    api.check_manageable()
        .map_err(|e| format!("tehas api: {e}"))
}

/// Ask factory `project` whether millwright may start work there, by its
/// `tehas api --json`.
pub async fn ask_can_start<B: Backend>(backend: &B, project: &str) -> Result<(), String> {
    can_start(
        provision::backend::Factory::new(backend, project)
            .api()
            .await,
    )
}

/// Whether what `tehas start <n> --json` gave records the host's approval
/// of `issue`. Anything else is an error, which the run reports: the
/// decision comment stays, and the next run leaves the issue to a person.
pub fn started(answer: io::Result<Output>, issue: u64) -> Result<(), String> {
    let out = answer.map_err(|e| format!("tehas start {issue}: {e}"))?;
    let code = out.status.unwrap_or(-1);
    match factory_api::StartAsk::from_exit(code, &out.stderr) {
        factory_api::StartAsk::Approved => {}
        factory_api::StartAsk::Refused(why) => {
            return Err(format!("tehas start {issue}: refused: {why}"));
        }
        // Broken, or an answer industry does not know: nothing it can
        // count on was recorded.
        _ => {
            return Err(format!("tehas start {issue}: {}", out.failure()));
        }
    }
    let text = std::str::from_utf8(&out.stdout)
        .map_err(|_| format!("tehas start {issue}: its answer is not UTF-8"))?;
    let answer =
        factory_api::Start::parse(text.trim()).map_err(|e| format!("tehas start {issue}: {e}"))?;
    if !answer.approved(issue) {
        return Err(format!(
            "tehas start {issue}: its answer records no host approval of #{issue}"
        ));
    }
    Ok(())
}

/// The host start through a factory backend.
pub struct ByBackend<'a, B>(pub &'a B);

impl<B: Backend + Sync> HostStart for ByBackend<'_, B> {
    async fn start(&self, project: &str, issue: u64) -> Result<(), String> {
        let factory = provision::backend::Factory::new(self.0, project);
        started(factory.start(issue).await, issue)
    }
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
    let app = settings::app_id(s)
        .and_then(|id| App::from(id, &settings::app_key(&own)?))
        .map_err(Stop::Settings)?;
    let first = b
        .factories
        .values()
        .next()
        .ok_or_else(|| Stop::Settings("[millwright] names no factory".into()))?;
    let acts = act_as(&site_of(&app, &first.repo)?, b).await?;
    let mut factories = factories(b, &acts.me);
    // A factory with an app of its own posts as that app, not as millwright.
    for f in &mut factories {
        f.bot = s.bot_of(&f.project, &acts.me);
    }

    let settings::Backend::Incus { user, project, .. } = &s.backend;
    let backend = Incus {
        user: user.clone(),
        project: project.clone(),
    };
    let host = ByBackend(&backend);

    let mut index = Index::open(&b.tickets).map_err(Stop::Settings)?;
    let model = run::gateway(&g.url, &b.pool, key, &b.model);
    let mut all = true;
    for f in &mut factories {
        if let Some(line) = skipped(s, &f.project) {
            say(&line);
            continue;
        }
        if let Err(e) = ask_can_start(&backend, &f.project).await {
            say(&format!(
                "{}: skipped: {e}, so nothing starts there this run",
                f.project
            ));
            all = false;
            continue;
        }
        let site = site_of(&app, &f.repo)?;
        let said = Said::default();
        let synced = run::sync(&site, &said, &mut index, &f.project, run::DELTA_MAX).await;
        let ran = match synced {
            Ok(n) => {
                let more = if n.more { "; more next run" } else { "" };
                say(&format!(
                    "{}: index: {} tickets, {} comments new or changed{more}",
                    f.project, n.tickets, n.comments
                ));
                Some(run::run(&site, &said, &model, &index, f, &host).await)
            }
            Err(e) => {
                say(&format!("{}: failed: the index: {e}", f.project));
                all = false;
                None
            }
        };
        match ran {
            Some(Ok(report)) => say(&report.line(&f.project)),
            Some(Err(e)) => {
                say(&format!("{}: failed: {e}", f.project));
                all = false;
            }
            None => {}
        }
        // What the factory's site met, once each.
        for line in said.lines() {
            say(&format!("{}: {line}", f.project));
        }
    }
    Ok(all)
}
