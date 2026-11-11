//! `industry-engineer`: the industrial engineer's service (spec
//! `docs/specs/2026-11-09-cycle-scoring.md`). The library holds the logic;
//! this reads the arguments, the settings and the secrets, and gives the
//! finder and the scoring the workshop's App, each factory's MCP server and
//! the two models through industry's gateway.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use engineer::config::{self, Setup};
use engineer::decide::{self, Pull, Run};
use engineer::finder::{self, FactoryApi, Github};
use engineer::record::Pr;
use engineer::score;
use engineer::scoring::{self, CycleApi, Factory, Models, PullApi};
use engineer::store::Store;
use factory_api::mcp::Sessions;
use github_client::Method;
use model_client::Gateway;
use rubrics::RubricSet;
use serde_json::{Value, json};
use web_kit::now;

const USAGE: &str = "usage: industry-engineer check --settings DIR [--secrets DIR]
       industry-engineer once  --settings DIR [--state DIR] [--secrets DIR] [--github-api URL]
       industry-engineer run   --settings DIR [--state DIR] [--secrets DIR] [--github-api URL]

  check  load [engineer] and what it needs of each factory, and the
         secrets; print what it would read
  once   one pass: per factory, the pull requests merged since its
         cursor, matched to the cycles that opened them, into the store;
         then the queued cycles, each scored against the rubrics of its
         factory's MW_TRAITS, until the day's token limit
  run    a pass every five minutes, until stopped

  --settings    the folder that holds industry.toml
  --state       where the store is (default /var/lib/industry-engineer)
  --secrets     the secrets as files of mode 600, each named by its
                variable: INDUSTRY_WORKSHOP_APP_KEY,
                INDUSTRY_ENGINEER_GATEWAY_KEY and each factory's MCP key
                (default <state>/secrets)
  --github-api  GitHub's API root, for a stand-in in tests

A model that does not answer leaves the cycles queued; nothing is scored
with another model.

Exit: 0 done, 1 stopped, 64 a bad argument.";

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

/// GitHub as the workshop's App.
struct AppGithub(github_client::Client);

impl Github for AppGithub {
    async fn merged_since(&self, repo: &str, since: i64) -> Result<Vec<Pull>, String> {
        let pulls = self.0.merged_pulls(repo, since).await?;
        Ok(pulls.iter().filter_map(Pull::from_rest).collect())
    }
}

impl PullApi for AppGithub {
    async fn pull(&self, repo: &str, number: u64) -> Result<Pr, String> {
        github_client::split_repo(repo)?;
        let token = self.0.token().await?;
        let what = format!("pull request {number}");
        let body = self
            .0
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}/pulls/{number}"),
                None,
                &[200],
                &what,
            )
            .await?;
        let pull: Value =
            serde_json::from_slice(&body).map_err(|_| format!("{what} could not be read"))?;
        let files = self
            .0
            .list(
                &format!("/repos/{repo}/pulls/{number}/files?"),
                &format!("files of {what}"),
            )
            .await?;
        let comments = self
            .0
            .list(
                &format!("/repos/{repo}/pulls/{number}/comments?"),
                &format!("review comments of {what}"),
            )
            .await?;
        Pr::from_rest(&pull, &files, &comments).ok_or(format!("{what} has no title"))
    }
}

/// A factory's read-only MCP server.
struct Mcp(mcp::Client);

impl FactoryApi for Mcp {
    async fn work_runs(&self, issue: u64) -> Result<Vec<Run>, String> {
        let mut runs = Vec::new();
        let mut before: Option<String> = None;
        for _ in 0..SESSION_PAGES_MAX {
            let mut args = json!({"issue": issue, "kind": "work", "limit": 200});
            if let Some(b) = &before {
                args["before"] = json!(b);
            }
            let page = self
                .0
                .call("factory_sessions", args)
                .await
                .map_err(|e| e.to_string())?;
            let page = Sessions::read(&page)?;
            let sessions = page
                .sessions
                .ok_or("factory_sessions: the answer has no sessions")?;
            runs.extend(sessions.iter().filter_map(Run::from_session));
            match page.next {
                Some(n) if before.as_deref() != Some(n.as_str()) => before = Some(n),
                _ => return Ok(runs),
            }
        }
        Err(format!(
            "factory_sessions: issue {issue} runs past {SESSION_PAGES_MAX} pages"
        ))
    }
}

impl CycleApi for Mcp {
    async fn session(&self, id: &str) -> Result<Value, String> {
        let mut answer = self
            .0
            .call("factory_session", json!({"id": id}))
            .await
            .map_err(|e| format!("factory_session: {e}"))?;
        match answer.get_mut("session").map(Value::take) {
            Some(s) if s.is_object() => Ok(s),
            _ => Err(format!("factory_session {id}: the answer has no session")),
        }
    }

    async fn log_tail(&self, id: &str, word: &str, bytes: usize) -> Result<String, String> {
        // The size is of the masked text, which the offset counts in: ask
        // for one byte to learn it, then for the end.
        let first = self
            .0
            .call("factory_log", json!({"id": id, "file": word, "bytes": 1}))
            .await
            .map_err(|e| format!("factory_log: {e}"))?;
        let size = first["size"]
            .as_u64()
            .ok_or(format!("factory_log {id} {word}: the answer has no size"))?;
        let offset = size.saturating_sub(bytes as u64);
        let tail = self
            .0
            .call(
                "factory_log",
                json!({"id": id, "file": word, "offset": offset, "bytes": bytes}),
            )
            .await
            .map_err(|e| format!("factory_log: {e}"))?;
        tail["text"]
            .as_str()
            .map(str::to_owned)
            .ok_or(format!("factory_log {id} {word}: the answer has no text"))
    }
}

struct Ready {
    engineer: settings::Engineer,
    setups: Vec<(Setup, String)>,
    app: Option<(u64, u64, String)>,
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
    let Some(engineer) = s.engineer.clone() else {
        return Err(vec![
            "industry.toml: no [engineer]; nothing is scored".to_owned(),
        ]);
    };
    // load refuses [engineer] without [workshop].
    let Some(workshop) = s.workshop.clone() else {
        return Err(vec![
            "industry.toml: [engineer] needs a [workshop]".to_owned(),
        ]);
    };
    // load refuses [engineer] without [gateway].
    let Some(gateway) = s.gateway.clone() else {
        return Err(vec![
            "industry.toml: [engineer] needs a [gateway]".to_owned(),
        ]);
    };
    let secrets = a.secrets.clone().unwrap_or_else(|| a.state.join("secrets"));
    let mut problems = Vec::new();
    let rubrics = scoring::shipped()
        .map_err(|e| problems.push(format!("rubrics: {e}")))
        .ok();
    let gateway_key = web_kit::secret(&secrets.join(settings::ENGINEER_GATEWAY_KEY))
        .map_err(|e| problems.push(e))
        .ok();
    let setups = config::setups(&s, &engineer).unwrap_or_else(|p| {
        problems.extend(p);
        Vec::new()
    });
    let pem = web_kit::secret(&secrets.join(settings::WORKSHOP_APP_KEY))
        .map_err(|e| problems.push(e))
        .ok();
    if let Some(pem) = &pem
        && let Err(e) = github_app_check(workshop.app_id, pem)
    {
        problems.push(format!("{}: {e}", settings::WORKSHOP_APP_KEY));
    }
    let mut with_keys = Vec::new();
    for setup in setups {
        if let Some(set) = &rubrics
            && let Err(e) = set.select(&setup.traits)
        {
            problems.push(format!("factories/{}: rubrics: {e}", setup.target.name));
        }
        let name = settings::mcp_key_env(&setup.target.name);
        match web_kit::secret(&secrets.join(&name)) {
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
        engineer,
        setups: with_keys,
        app: pem.map(|p| (workshop.app_id, workshop.installation, p)),
        gateway: (gateway.url, gateway_key),
        rubrics,
    })
}

fn github_app_check(app_id: u64, pem: &str) -> Result<(), String> {
    github_app::jwt(app_id, pem, github_app::now()).map(|_| ())
}

/// The two models through industry's gateway, under the engineer's key.
struct Pair {
    scorer: Gateway,
    checker: Gateway,
}

/// One pass over every factory, then the scoring of what is queued. A
/// factory that fails is said and the others go on; the pass fails when any
/// did, or a model did not answer.
async fn pass(
    store: &mut Store,
    r: &Ready,
    gh: &AppGithub,
    clients: &[Mcp],
    models: &Pair,
) -> bool {
    let mut ok = true;
    for ((setup, _), api) in r.setups.iter().zip(clients) {
        match finder::pass(store, gh, api, &setup.target, now()).await {
            Ok(rep) => println!(
                "{}: merged {} found {} queued {} unscored {} waiting {}",
                setup.target.name, rep.merged, rep.found, rep.queued, rep.unscored, rep.waiting
            ),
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
    let factories: Vec<Factory<'_, Mcp>> = r
        .setups
        .iter()
        .zip(clients)
        .map(|((setup, _), api)| Factory {
            target: &setup.target,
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
        gh,
        &factories,
        &pair,
        &r.rubrics,
        r.engineer.limits.tokens_per_day,
        now(),
    )
    .await
    {
        Ok(rep) => {
            println!("scored {} unscored {}", rep.scored, rep.unscored);
            if let Some(why) = rep.held {
                println!("held: {why}");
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
    ok
}

fn store_at(state: &Path) -> Result<Store, String> {
    std::fs::create_dir_all(state).map_err(|e| format!("{}: {e}", state.display()))?;
    Store::open(&state.join(engineer::STORE))
}

async fn serve(a: &Args, r: &Ready) -> Result<(), String> {
    let mut store = store_at(&a.state)?;
    let (id, installation, pem) = r.app.clone().ok_or("no App key")?;
    let mut gh = github_client::Client::new("industry-engineer", id, installation, pem);
    if let Some(api) = &a.github_api {
        gh = gh.with_api(api);
    }
    let gh = AppGithub(gh);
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
        let ok = pass(&mut store, r, &gh, &clients, &models).await;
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
