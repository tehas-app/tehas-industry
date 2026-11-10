//! `industry-engineer`: the industrial engineer's service (spec
//! `docs/specs/2026-11-09-cycle-scoring.md`). The library holds the logic;
//! this reads the arguments, the settings and the secrets, and gives the
//! finder the workshop's App and each factory's MCP server.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use engineer::config::{self, Setup};
use engineer::decide::{self, Pull, Run};
use engineer::finder::{self, FactoryApi, Github, Target};
use engineer::store::Store;
use serde_json::json;
use workshop::github::Gh;

const USAGE: &str = "usage: industry-engineer check --settings DIR [--secrets DIR]
       industry-engineer once  --settings DIR [--state DIR] [--secrets DIR] [--github-api URL]
       industry-engineer run   --settings DIR [--state DIR] [--secrets DIR] [--github-api URL]

  check  load [engineer] and what it needs of each factory, and the
         secrets; print what it would read
  once   one pass: per factory, the pull requests merged since its
         cursor, matched to the cycles that opened them, into the store
  run    a pass every five minutes, until stopped

  --settings    the folder that holds industry.toml
  --state       where the store is (default /var/lib/industry-engineer)
  --secrets     the secrets as files of mode 600, each named by its
                variable: INDUSTRY_GITHUB_APP_KEY (the app's key; the old
                name INDUSTRY_WORKSHOP_APP_KEY is read if it is absent) and each factory's MCP
                key (default <state>/secrets)
  --github-api  GitHub's API root, for a stand-in in tests

Nothing is scored yet: the scoring and its model calls come later.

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
struct AppGithub(Gh);

impl Github for AppGithub {
    async fn merged_since(&self, repo: &str, since: i64) -> Result<Vec<Pull>, String> {
        let pulls = self.0.merged_pulls(repo, since).await?;
        Ok(pulls.iter().filter_map(Pull::from_rest).collect())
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
            let sessions = page["sessions"]
                .as_array()
                .ok_or("factory_sessions: the answer has no sessions")?;
            runs.extend(sessions.iter().filter_map(Run::from_session));
            match page["next"].as_str() {
                Some(n) if before.as_deref() != Some(n) => before = Some(n.to_owned()),
                _ => return Ok(runs),
            }
        }
        Err(format!(
            "factory_sessions: issue {issue} runs past {SESSION_PAGES_MAX} pages"
        ))
    }
}

struct Ready {
    engineer: settings::Engineer,
    setups: Vec<(Setup, String)>,
    app: Option<(u64, String)>,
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
    if s.workshop.is_none() {
        return Err(vec![
            "industry.toml: [engineer] needs a [workshop]".to_owned(),
        ]);
    }
    let mut problems = Vec::new();
    // The service has no old secret to fall back on: [github] it is.
    let app_id = s.github.map_or_else(
        || {
            problems.push(settings::NO_GITHUB.to_owned());
            0
        },
        |g| g.app_id,
    );
    let secrets = a.secrets.clone().unwrap_or_else(|| a.state.join("secrets"));
    let setups = config::setups(&s, &engineer).unwrap_or_else(|p| {
        problems.extend(p);
        Vec::new()
    });
    // The old name is read when the new one is absent.
    let key_file = if secrets.join(settings::GITHUB_APP_KEY).exists() {
        settings::GITHUB_APP_KEY
    } else {
        settings::WORKSHOP_APP_KEY
    };
    let pem = workshop::config::secret(&secrets.join(key_file))
        .map_err(|e| problems.push(e))
        .ok();
    if let Some(pem) = &pem
        && let Err(e) = github_app_check(app_id, pem)
    {
        problems.push(format!("{key_file}: {e}"));
    }
    let mut with_keys = Vec::new();
    for setup in setups {
        let name = settings::mcp_key_env(&setup.target.name);
        match workshop::config::secret(&secrets.join(&name)) {
            Ok(key) => with_keys.push((setup, key)),
            Err(e) => problems.push(e),
        }
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(Ready {
        engineer,
        setups: with_keys,
        app: pem.map(|p| (app_id, p)),
    })
}

fn github_app_check(app_id: u64, pem: &str) -> Result<(), String> {
    github_app::jwt(app_id, pem, github_app::now()).map(|_| ())
}

/// Seconds since the epoch.
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// One pass over every factory. A factory that fails is said and the others
/// go on; the pass fails when any did.
async fn pass(
    store: &mut Store,
    r: &Ready,
    gh: &AppGithub,
    targets: &[Target],
    clients: &[Mcp],
) -> bool {
    let mut ok = true;
    for (target, api) in targets.iter().zip(clients) {
        match finder::pass(store, gh, api, target, now()).await {
            Ok(rep) => println!(
                "{}: merged {} found {} queued {} unscored {} waiting {}",
                target.name, rep.merged, rep.found, rep.queued, rep.unscored, rep.waiting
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
    ok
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
    let repos: Vec<String> = r
        .setups
        .iter()
        .map(|(s, _)| s.target.repo.clone())
        .collect();
    let mut gh = Gh::new(github_app::App { id, pem }).as_agent(&repos);
    if let Some(api) = &a.github_api {
        gh = gh.with_api(api);
    }
    // The factories' cycles open pull requests as the App itself.
    let login = gh.login().await?;
    let targets: Vec<Target> = r
        .setups
        .iter()
        .map(|(s, _)| Target {
            login: Some(login.clone()),
            ..s.target.clone()
        })
        .collect();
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
    loop {
        let ok = pass(&mut store, r, &gh, &targets, &clients).await;
        if a.verb == "once" {
            for (state, n) in store.counts()? {
                println!("{state}: {n}");
            }
            return if ok {
                Ok(())
            } else {
                Err("a factory could not be read".to_owned())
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
            println!(
                "factory {} repo {} mcp {}",
                s.target.name, s.target.repo, s.mcp_url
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
