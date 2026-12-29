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

use millwright::Said;
use millwright::facts::Factory;
use millwright::tickets::Index;
use millwright::{DELTA_MAX, HostStart, NotStarted, gateway, run, sync};
use port_site::callers;
use port_site::pass;
use port_site::sites::Sites;
use settings::Settings;

use provision::create;
use provision::{Backend, Incus, Output};

/// The lock that lets only one run go at a time.
pub const LOCK: &str = "millwright.lock";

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
/// run's actor (`millwright::BATCH`) on the first factory's site: the App's
/// bot account `Identity::me` answers (I4 slice 21). Its id is given to
/// `sites`, so every read of the run after it tells the App's own comments,
/// which the start limit and the questions asked are counted from. The
/// `MW_MILLWRIGHT_LOGIN` that mcp verbs need is `me`; the batch run asks no
/// mcp verb itself. No token is minted here: the host of the row holds the
/// tokens and lends them to each pass.
pub async fn act_as(sites: &Sites, b: &settings::Millwright) -> Result<Acts, Stop> {
    let first = b
        .factories
        .values()
        .next()
        .ok_or_else(|| Stop::Settings("[millwright] names no factory".into()))?;
    let site = sites.site(&first.repo).map_err(Stop::Settings)?;
    let (id, login) = pass::bot_id_as(&site, callers::MILLWRIGHT, millwright::BATCH)
        .await
        .map_err(|o| Stop::Failed(format!("the account of the adapter's app: {}", o.line())))?;
    sites.bot(id);
    Ok(Acts {
        me: queue::login::bot_login(&login),
    })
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
            bot_id: None,
            needs_spec: false,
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
/// starts there: no label stands in (rule 2). What it gives is whether the
/// factory starts an issue only with a `pi-spec v1` block
/// ([`factory_api::LEAN`]).
pub fn can_start(answer: io::Result<Output>) -> Result<bool, String> {
    // The reader reads the answer and applies factory-api's own rule for
    // what a manageable factory is; its words say how the probe failed.
    factory_api::factory::api_read_ok(answer)
        .map(|api| api.has(factory_api::LEAN))
        .map_err(|e| e.to_string())
}

/// Ask factory `project` whether millwright may start work there, by its
/// `tehas api --json`.
pub async fn ask_can_start<B: Backend>(backend: &B, project: &str) -> Result<bool, String> {
    can_start(provision::Factory::new(backend, project).api().await)
}

/// Whether what `tehas start <n> --json` gave records the host's approval
/// of `issue`. Anything else is an error, which the run reports: the
/// decision comment stays, and the next run leaves the issue to a person.
pub fn started(answer: io::Result<Output>, issue: u64) -> Result<(), NotStarted> {
    // Every exit but 0 records nothing (`factory_api::StartAsk`); a command
    // that did not come to its end, or an answer that does not read, may
    // stand beside an approval that was recorded.
    let refused = matches!(&answer, Ok(out) if out.status.is_some_and(|code| code != 0));
    // The reader takes a start only from an answer that records the host's
    // approval of the issue asked for; its words say why nothing was.
    factory_api::StartAsk::recorded(issue, answer).map_err(|why| {
        if refused {
            NotStarted::Refused(why)
        } else {
            NotStarted::Unknown(why)
        }
    })
}

/// The host start through a factory backend.
pub struct ByBackend<'a, B>(pub &'a B);

impl<B: Backend + Sync> HostStart for ByBackend<'_, B> {
    async fn start(&self, project: &str, issue: u64) -> Result<(), NotStarted> {
        let factory = provision::Factory::new(self.0, project);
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
    let key = settings::envfile::value_of(&own, &key_env)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Stop::Settings(format!("{key_env} is not in industry's secrets")))?;
    // The seam's sites: the rows file names each repository with a host,
    // and the row's sockets reach it. A file that does not read stops the
    // run before anything is asked (rule 2).
    let sites = Sites::open().map_err(Stop::Settings)?;
    let acts = act_as(&sites, b).await?;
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
    let model = gateway(&g.url, &b.pool, key, &b.model);
    let mut all = true;
    for f in &mut factories {
        if let Some(line) = skipped(s, &f.project) {
            say(&line);
            continue;
        }
        match ask_can_start(&backend, &f.project).await {
            Ok(needs_spec) => f.needs_spec = needs_spec,
            Err(e) => {
                say(&format!(
                    "{}: skipped: {e}, so nothing starts there this run",
                    f.project
                ));
                all = false;
                continue;
            }
        }
        let site = sites.site(&f.repo).map_err(Stop::Settings)?;
        let said = Said::default();
        let synced = sync(&site, &said, &mut index, &f.project, DELTA_MAX).await;
        let ran = match synced {
            Ok(n) => {
                let more = if n.more { "; more next run" } else { "" };
                say(&format!(
                    "{}: index: {} tickets, {} comments new or changed{more}",
                    f.project, n.tickets, n.comments
                ));
                Some(run(&site, &said, &model, &index, f, &host).await)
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
