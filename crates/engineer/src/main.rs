//! `industry-engineer`: the industrial engineer's service (spec
//! `docs/specs/2026-11-09-cycle-scoring.md`). The library holds the logic;
//! this reads the arguments, the settings and the secrets, and gives the
//! finder and the scoring the App, each factory's MCP server and the two
//! models through industry's gateway.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use engineer::Said;
use engineer::config::{self, Setup};
use engineer::decide::{self, Run};
use engineer::finder::{self, FactoryApi, Target};
use engineer::findings::{self, FactoryReads, Stopped};
use engineer::score;
use engineer::scoring::{self, CycleApi, Factory, Models};
use engineer::store::Store;
use factory_api::mcp::SessionDetail;
use mcp::{FactoryTool, McpError, SessionsAsk};
use model_client::Gateway;
use net::now;
use rubrics::RubricSet;
use settings::view::engineer::Engineer;
use tehas_ports::{PortName, Site};

const USAGE: &str = queue::fill!(
    "usage: industry-engineer check --settings DIR [--secrets DIR] [--github-api URL]
       industry-engineer once  --settings DIR [--state DIR] [--secrets DIR] [--github-api URL]
       industry-engineer run   --settings DIR [--state DIR] [--secrets DIR] [--github-api URL]

  check  load [engineer] and what it needs of each factory, and the
         secrets; print what it would read, and each component's
         repository the App cannot read, whose findings are not searched
  once   one pass: per factory, the pull requests merged since its
         cursor, matched to the cycles that opened them, into the store;
         then the queued cycles, each scored against the rubrics of its
         factory's MW_TRAITS, until the day's token limit; then cycle
         findings: per factory, the
         cycles that parked or failed since its cursor, put to the score
         model, and what is not already tracked filed in the factory's
         MW_BACKLOG labelled {label::IMPROVEMENT}
  run    a pass every five minutes, until stopped

  --settings    the folder that holds industry.toml
  --state       where the store is (default /var/lib/industry-engineer)
  --secrets     the secrets as files of mode 600, each named by its
                variable: INDUSTRY_GITHUB_APP_KEY (the app's key),
                INDUSTRY_ENGINEER_GATEWAY_KEY, and each factory's MCP key
                (default <state>/secrets)
  --github-api  GitHub's API root, for a stand-in in tests

A model that does not answer leaves the cycles queued; nothing is scored
with another model.

Exit: 0 done, 1 stopped, 64 a bad argument."
);

/// How often `run` makes a pass.
const EVERY: Duration = Duration::from_secs(300);
/// The most pages of `factory_sessions` read for one issue.
const SESSION_PAGES_MAX: usize = 10;

struct Args {
    verb: String,
    settings: PathBuf,
    state: PathBuf,
    secrets: Option<PathBuf>,
    github_api: Option<String>,
}

fn args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let verb = it.next().ok_or("no command")?;
    if !["check", "once", "run"].contains(&verb.as_str()) {
        return Err(format!("{verb:?} is not a command"));
    }
    let mut settings = None;
    let mut state = PathBuf::from(engineer::STATE);
    let mut secrets = None;
    let mut github_api = None;
    while let Some(x) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match x.as_str() {
            "--settings" => settings = Some(PathBuf::from(value("--settings")?)),
            "--state" => state = PathBuf::from(value("--state")?),
            "--secrets" => secrets = Some(PathBuf::from(value("--secrets")?)),
            "--github-api" => github_api = Some(value("--github-api")?),
            other => return Err(format!("{other:?} is not an option")),
        }
    }
    Ok(Args {
        verb,
        settings: settings.ok_or("--settings is needed")?,
        state,
        secrets,
        github_api,
    })
}

/// The site of `repo` the engineer reads through: the adapter's GitHub
/// site, as the App, its tokens minted with the App's key and narrowed to
/// an agent's over `repo` alone. The settings hold no id of the App's bot
/// account, and the engineer decides nothing by `Ours` (a cycle's change
/// is kept by its branch and its author's login), so none is given.
fn site(app: &(u64, String), api: Option<&str>, repo: &str) -> Result<Arc<dyn Site>, String> {
    let (id, pem) = app.clone();
    github_client::ports::app_site(
        "industry-engineer",
        repo,
        github_client::app::App { id, pem },
        api,
        None,
    )
}

/// Each component's repository of a factory's cycle findings that the
/// App cannot read, one line each: its findings are not searched there.
/// One read of its newest issue on the site a pass would search it on.
fn components_unread(a: &Args, r: &Ready) -> Vec<String> {
    let Some(app) = r.app.clone() else {
        return Vec::new();
    };
    let wanted: Vec<(String, String, String)> = r
        .setups
        .iter()
        .filter_map(|(s, _)| s.filing.as_ref().ok().map(|f| (s, f)))
        .flat_map(|(s, f)| {
            f.components.iter().filter_map(move |(name, repo)| {
                repo.clone()
                    .map(|repo| (s.target.name.clone(), name.clone(), repo))
            })
        })
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => return vec![format!("components not checked: {e}")],
    };
    let api = a.github_api.as_deref();
    rt.block_on(async {
        let mut out = Vec::new();
        for (factory, name, repo) in wanted {
            let why = match site(&app, api, &repo) {
                Err(e) => Some(e),
                Ok(site) => {
                    let read = github_client::ports::blocking(
                        &site,
                        github_client::ports::ENGINEER,
                        |h| {
                            let mut t = h.tickets(&engineer::ACTOR)?;
                            t.recent(
                                &tehas_ports::Filter::default(),
                                std::num::NonZeroU32::MIN,
                            )
                        },
                    )
                    .await;
                    read.err().map(|o| o.line().to_owned())
                }
            };
            if let Some(why) = why {
                out.push(format!(
                    "factory {factory} component {name} ({repo}) cannot be read by the App ({why}): its findings are not searched there"
                ));
            }
        }
        out
    })
}

/// What a pass's reads met, said once each.
fn say(said: &Said) {
    for r in said.take() {
        let port = match r.port {
            PortName::CodeHost => "the code host",
            PortName::Tickets => "the tickets",
            _ => "a port",
        };
        eprintln!(
            "industry-engineer: {port}: {} ({} calls this pass)",
            r.outcome.line(),
            r.calls
        );
    }
}

/// A factory's read-only MCP server.
struct Mcp(mcp::Client);

const SESSIONS: &str = FactoryTool::Sessions.name();
const LOG: &str = FactoryTool::Log.name();

/// A read's failure, named by its tool as the reads always were. An answer
/// that does not read names its tool already.
fn said(tool: FactoryTool, e: McpError) -> String {
    match e {
        McpError::Unreadable(why) => why,
        e => format!("{}: {e}", tool.name()),
    }
}

impl FactoryApi for Mcp {
    async fn work_runs(&self, issue: u64) -> Result<Vec<Run>, String> {
        let mut runs = Vec::new();
        let mut before: Option<String> = None;
        for _ in 0..SESSION_PAGES_MAX {
            let ask = SessionsAsk {
                issue: Some(issue),
                work_only: true,
                limit: Some(200),
                before: before.clone(),
                ..SessionsAsk::default()
            };
            let page = self.0.sessions(&ask).await.map_err(|e| e.to_string())?;
            let sessions = page
                .sessions
                .ok_or(format!("{SESSIONS}: the answer has no sessions"))?;
            runs.extend(sessions.iter().filter_map(Run::from_session));
            match page.next {
                Some(n) if before.as_deref() != Some(n.as_str()) => before = Some(n),
                _ => return Ok(runs),
            }
        }
        Err(format!(
            "{SESSIONS}: issue {issue} runs past {SESSION_PAGES_MAX} pages"
        ))
    }
}

impl CycleApi for Mcp {
    async fn session(&self, id: &str) -> Result<SessionDetail, String> {
        self.0
            .session(id)
            .await
            .map_err(|e| said(FactoryTool::Session, e))
    }

    async fn log_tail(&self, id: &str, word: &str, bytes: usize) -> Result<String, String> {
        // The size is of the masked text, which the offset counts in: ask
        // for one byte to learn it, then for the end.
        let first = self
            .0
            .log(id, word, None, 1)
            .await
            .map_err(|e| said(FactoryTool::Log, e))?;
        let size = first
            .size
            .ok_or(format!("{LOG} {id} {word}: the answer has no size"))?;
        let offset = size.saturating_sub(bytes as u64);
        let tail = self
            .0
            .log(id, word, Some(offset), bytes)
            .await
            .map_err(|e| said(FactoryTool::Log, e))?;
        tail.text
            .ok_or(format!("{LOG} {id} {word}: the answer has no text"))
    }
}

/// One factory as cycle findings read it: its MCP server.
struct Reads<'a> {
    mcp: &'a Mcp,
}

impl CycleApi for Reads<'_> {
    async fn session(&self, id: &str) -> Result<SessionDetail, String> {
        self.mcp.session(id).await
    }

    async fn log_tail(&self, id: &str, word: &str, bytes: usize) -> Result<String, String> {
        self.mcp.log_tail(id, word, bytes).await
    }
}

impl FactoryReads for Reads<'_> {
    async fn stopped_since(&self, since: i64) -> Result<Vec<Stopped>, String> {
        let mut out = Vec::new();
        for outcome in findings::STOPPED {
            let mut before: Option<String> = None;
            for _ in 0..SESSION_PAGES_MAX {
                let ask = SessionsAsk {
                    work_only: true,
                    outcome: Some(outcome.to_owned()),
                    limit: Some(50),
                    before: before.clone(),
                    ..SessionsAsk::default()
                };
                let page = self
                    .mcp
                    .0
                    .sessions(&ask)
                    .await
                    .map_err(|e| said(FactoryTool::Sessions, e))?;
                let sessions = page
                    .sessions
                    .ok_or(format!("{SESSIONS}: the answer has no sessions"))?;
                let read: Vec<Stopped> =
                    sessions.iter().filter_map(Stopped::from_session).collect();
                // Newest first: a page that reaches back to the cursor is the last.
                let reached = read.iter().any(|s| s.ended <= since) || read.is_empty();
                out.extend(read.into_iter().filter(|s| s.ended > since));
                match page.next {
                    Some(n) if !reached && before.as_deref() != Some(n.as_str()) => {
                        before = Some(n);
                    }
                    _ => break,
                }
            }
        }
        Ok(out)
    }
}

struct Ready {
    engineer: Engineer,
    setups: Vec<(Setup, String)>,
    app: Option<(u64, String)>,
    /// Industry's gateway and the engineer's key at it.
    gateway: (String, String),
    rubrics: RubricSet,
}

/// The settings, each factory's setup with its MCP key, and the App: every
/// problem, or all of it.
fn ready(a: &Args) -> Result<Ready, Vec<String>> {
    let s = settings::load(&a.settings).map_err(|p| p.0)?;
    for note in &s.notes {
        eprintln!("industry-engineer: {note}");
    }
    let engineer = Engineer::of(&s).map_err(|e| vec![e])?;
    let mut problems = Vec::new();
    let secrets = a.secrets.clone().unwrap_or_else(|| a.state.join("secrets"));
    let rubrics = scoring::shipped()
        .map_err(|e| problems.push(format!("rubrics: {e}")))
        .ok();
    let gateway_key = settings::secrets::secret(&secrets.join(settings::ENGINEER_GATEWAY_KEY))
        .map_err(|e| problems.push(e))
        .ok();
    let app_id = engineer.app_id().unwrap_or_else(|e| {
        problems.push(e);
        0
    });
    let setups = config::setups(&engineer).unwrap_or_else(|p| {
        problems.extend(p);
        Vec::new()
    });
    let pem = settings::secrets::secret(&secrets.join(settings::GITHUB_APP_KEY))
        .map_err(|e| problems.push(e))
        .ok();
    if let Some(pem) = &pem
        && let Err(e) = github_app_check(app_id, pem)
    {
        problems.push(format!("{}: {e}", settings::GITHUB_APP_KEY));
    }
    let mut with_keys = Vec::new();
    for setup in setups {
        if let Some(set) = &rubrics
            && let Err(e) = set.select(&setup.traits)
        {
            problems.push(format!("factories/{}: rubrics: {e}", setup.target.name));
        }
        let name = settings::mcp_key_env(&setup.target.name);
        match settings::secrets::secret(&secrets.join(&name)) {
            Ok(key) => with_keys.push((setup, key)),
            Err(e) => problems.push(e),
        }
    }
    let (Some(rubrics), Some(gateway_key)) = (rubrics, gateway_key) else {
        return Err(problems);
    };
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Ready {
        gateway: (engineer.gateway.clone(), gateway_key),
        engineer,
        setups: with_keys,
        app: pem.map(|p| (app_id, p)),
        rubrics,
    })
}

fn github_app_check(app_id: u64, pem: &str) -> Result<(), String> {
    github_client::app::jwt(app_id, pem, u64::try_from(now()).unwrap_or(0)).map(|_| ())
}

/// The two models through industry's gateway, under the engineer's key.
struct Pair {
    scorer: Gateway,
    checker: Gateway,
}

/// The sites a pass reads: each factory's project, and its backlog's when
/// it has one.
struct Sites {
    factories: Vec<Arc<dyn Site>>,
    backlogs: Vec<Option<Arc<dyn Site>>>,
    /// Each factory's components' sites, by repository: where its cycle
    /// findings are searched for beside the backlog.
    components: Vec<Vec<(String, Arc<dyn Site>)>>,
}

/// One pass over every factory, then the scoring of what is queued. A
/// factory that fails is said and the others go on; the pass fails when any
/// did, or a model did not answer. What the sites met is said once, at the
/// end.
async fn pass(
    store: &mut Store,
    r: &Ready,
    sites: &Sites,
    targets: &[Target],
    clients: &[Mcp],
    models: &Pair,
) -> bool {
    let said = Said::default();
    let mut ok = true;
    for ((target, api), site) in targets.iter().zip(clients).zip(&sites.factories) {
        match finder::pass(store, site, api, target, now(), &said).await {
            Ok(rep) => {
                println!(
                    "{}: merged {} found {} queued {} unscored {} waiting {}",
                    target.name, rep.merged, rep.found, rep.queued, rep.unscored, rep.waiting
                );
                if rep.cut {
                    println!(
                        "{}: more than {} merged since the cursor: it moves to now, and those are not scored",
                        target.name,
                        finder::MERGED_MAX
                    );
                }
            }
            Err(e) => {
                eprintln!("industry-engineer: {e}");
                ok = false;
            }
        }
    }
    let t = now();
    let spent = store.spent(decide::utc_day(t)).unwrap_or(u64::MAX);
    match finder::expire(store, t, spent, r.engineer.limits.tokens_per_day) {
        Ok(0) => {}
        Ok(n) => println!("too old: {n}"),
        Err(e) => {
            eprintln!("industry-engineer: {e}");
            ok = false;
        }
    }
    let factories: Vec<Factory<'_, Mcp>> = targets
        .iter()
        .zip(&r.setups)
        .zip(clients)
        .zip(&sites.factories)
        .map(|(((target, (setup, _)), api), site)| Factory {
            target,
            site,
            traits: &setup.traits,
            api,
        })
        .collect();
    let pair = Models {
        scorer: &models.scorer,
        checker: &models.checker,
    };
    match scoring::pass(
        store,
        &factories,
        &pair,
        &r.rubrics,
        r.engineer.limits.tokens_per_day,
        now(),
        &said,
    )
    .await
    {
        Ok(rep) => {
            println!("scored {} unscored {}", rep.scored, rep.unscored);
            if let Some(why) = rep.held {
                println!("held: {why}");
            }
            for e in rep.no_log {
                println!("scored without the console: {e}");
            }
            for e in rep.failed {
                eprintln!("industry-engineer: {e}");
                ok = false;
            }
            if let Some(e) = rep.stopped {
                eprintln!("industry-engineer: scoring stopped: {e}");
                ok = false;
            }
        }
        Err(e) => {
            eprintln!("industry-engineer: {e}");
            ok = false;
        }
    }
    for ((((target, (setup, _)), api), backlog), components) in targets
        .iter()
        .zip(&r.setups)
        .zip(clients)
        .zip(&sites.backlogs)
        .zip(&sites.components)
    {
        let to = Findings {
            target,
            setup,
            api,
            backlog: backlog.clone(),
            components: components.clone(),
        };
        if !findings_pass(store, r, &to, &models.scorer, &said).await {
            ok = false;
        }
    }
    say(&said);
    ok
}

/// One factory as its cycle findings read it and file from it.
struct Findings<'a> {
    target: &'a Target,
    setup: &'a Setup,
    api: &'a Mcp,
    backlog: Option<Arc<dyn Site>>,
    components: Vec<(String, Arc<dyn Site>)>,
}

/// One factory's cycle findings: what it did, or why it held, is said and
/// kept in the store. False when it failed.
async fn findings_pass(
    store: &mut Store,
    r: &Ready,
    to: &Findings<'_>,
    model: &Gateway,
    said: &Said,
) -> bool {
    let Findings {
        target, setup, api, ..
    } = *to;
    let reads = Reads { mcp: api };
    let t = findings::Target {
        name: &target.name,
        repo: &target.repo,
        filing: setup.filing.clone(),
        backlog: to.backlog.clone(),
        components: to.components.clone(),
        api: &reads,
    };
    match findings::pass(
        store,
        &t,
        model,
        r.engineer.limits.tokens_per_day,
        now(),
        said,
    )
    .await
    {
        Ok(d) => {
            match &d.held {
                Some(why) => println!("{}: findings held: {why}", target.name),
                None => println!(
                    "{}: findings read {} filed {} commented {} dropped {}",
                    target.name, d.read, d.filed, d.commented, d.dropped
                ),
            }
            for n in &d.notices {
                eprintln!("industry-engineer: {}: findings: {n}", target.name);
            }
            for e in &d.failed {
                eprintln!("industry-engineer: {}: findings: {e}", target.name);
            }
            d.failed.is_empty()
        }
        Err(e) => {
            eprintln!("industry-engineer: {}: findings: {e}", target.name);
            false
        }
    }
}

fn store_at(state: &Path) -> Result<Store, String> {
    std::fs::create_dir_all(state).map_err(|e| format!("{}: {e}", state.display()))?;
    Store::open(&state.join(engineer::STORE))
}

async fn serve(a: &Args, r: &Ready) -> Result<(), String> {
    let mut store = store_at(&a.state)?;
    let (id, pem) = r.app.clone().ok_or("no App key")?;
    // The engineer is an agent of the host: its token is narrowed to what an
    // agent may do over the factories it scores.
    let mut repos: Vec<String> = r
        .setups
        .iter()
        .map(|(s, _)| s.target.repo.clone())
        .collect();
    // Cycle findings file in each factory's backlog and search its
    // components.
    for (s, _) in &r.setups {
        if let Ok(f) = &s.filing {
            repos.push(f.backlog.clone());
            repos.extend(f.components.iter().filter_map(|(_, r)| r.clone()));
        }
    }
    repos.sort();
    repos.dedup();
    let mut gh = github_client::Client::new(
        "industry-engineer",
        github_client::app::App {
            id,
            pem: pem.clone(),
        },
    )
    .as_agent(&repos);
    if let Some(api) = &a.github_api {
        gh = gh.with_api(api);
    }
    // The factories' cycles open pull requests as the App itself, unless a
    // factory has an app of its own, whose login its target already holds.
    let login = gh.login().await?;
    let targets: Vec<Target> = r
        .setups
        .iter()
        .map(|(s, _)| Target {
            login: Some(s.target.login.clone().unwrap_or_else(|| login.clone())),
            ..s.target.clone()
        })
        .collect();
    let app = (id, pem);
    let api = a.github_api.as_deref();
    let sites = Sites {
        factories: targets
            .iter()
            .map(|t| site(&app, api, &t.repo))
            .collect::<Result<_, _>>()?,
        backlogs: r
            .setups
            .iter()
            .map(|(s, _)| match &s.filing {
                Ok(f) => site(&app, api, &f.backlog).map(Some),
                Err(_) => Ok(None),
            })
            .collect::<Result<_, String>>()?,
        components: r
            .setups
            .iter()
            .map(|(s, _)| match &s.filing {
                Ok(f) => f
                    .components
                    .iter()
                    .filter_map(|(_, repo)| repo.clone())
                    .map(|repo| site(&app, api, &repo).map(|site| (repo, site)))
                    .collect::<Result<Vec<_>, String>>(),
                Err(_) => Ok(Vec::new()),
            })
            .collect::<Result<_, String>>()?,
    };
    let clients = r
        .setups
        .iter()
        .map(|(s, key)| {
            mcp::Client::new(&s.mcp_url, key.clone())
                .map(Mcp)
                .map_err(|e| format!("{}: {e}", s.target.name))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (url, key) = &r.gateway;
    let e = &r.engineer;
    let models = Pair {
        scorer: score::gateway(url, &e.pool, key.clone(), &e.score_model),
        checker: score::gateway(url, &e.pool, key.clone(), &e.check_model),
    };
    loop {
        let ok = pass(&mut store, r, &sites, &targets, &clients, &models).await;
        if a.verb == "once" {
            for (state, n) in store.counts()? {
                println!("{state}: {n}");
            }
            return if ok {
                Ok(())
            } else {
                Err("a factory could not be read or a model did not answer".to_owned())
            };
        }
        tokio::time::sleep(EVERY).await;
    }
}

fn main() -> ExitCode {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("industry-engineer: {e}\n{USAGE}");
            return ExitCode::from(64);
        }
    };
    let r = match ready(&a) {
        Ok(r) => r,
        Err(problems) => {
            for p in problems {
                eprintln!("industry-engineer: {p}");
            }
            return ExitCode::from(1);
        }
    };
    if a.verb == "check" {
        println!(
            "score_model {} check_model {} pool {} tokens_per_day {}",
            r.engineer.score_model,
            r.engineer.check_model,
            r.engineer.pool,
            r.engineer.limits.tokens_per_day
        );
        for (s, _) in &r.setups {
            let names: Vec<&str> = r
                .rubrics
                .select(&s.traits)
                .unwrap_or_default()
                .iter()
                .map(|r| r.name.as_str())
                .collect();
            println!(
                "factory {} repo {} mcp {} rubrics {}",
                s.target.name,
                s.target.repo,
                s.mcp_url,
                names.join(", ")
            );
            match &s.filing {
                Ok(f) => {
                    println!("factory {} findings to {}", s.target.name, f.backlog);
                    if let Some(notice) = f.left_out_notice() {
                        println!("factory {} {notice}", s.target.name);
                    }
                }
                Err(e) => println!("factory {} no cycle findings: {e}", s.target.name),
            }
        }
        for line in components_unread(&a, &r) {
            println!("{line}");
        }
        return ExitCode::SUCCESS;
    }
    let rt = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("industry-engineer: {e}");
            return ExitCode::from(1);
        }
    };
    match rt.block_on(serve(&a, &r)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("industry-engineer: {e}");
            ExitCode::from(1)
        }
    }
}
