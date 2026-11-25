//! `industry-concierge`: the concierge's server, and its counts for the
//! operator.
//!
//! `serve` reads its config and secrets and refuses to start with any missing
//! or malformed (78). Then it answers, every factory closed until the first
//! round of the gate has looked at it.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use concierge::config::{self, Config};
use concierge::gate::Rounds;
use concierge::keeper::keep_gate;
use concierge::reach::Live;
use concierge::store::{self, Store};
use concierge::web::{App, Options, wall_clock};
use github_client::anonymous::Anonymous;
use model_client::Gateway;
use serde_json::json;
use tokio::time::{MissedTickBehavior, interval};

const USAGE: &str = "usage: industry-concierge serve --config FILE --secrets DIR --state DIR
                          [--github-api URL]
       industry-concierge stats --state DIR
       industry-concierge answers --config FILE --wait SECONDS
  serve   answer visitors on the address the config names
          --config   the config.json of `industry concierge create`
          --secrets  the secrets as files of mode 600, or 640 and root's, each
                     named by its variable: the gateway key and each factory's
                     dashboard key
          --state    where the store is kept
          --github-api  GitHub's API root (https://api.github.com), for a
                     stand-in in tests
  stats   each factory's counts for today and yesterday and its gate, as JSON
  answers whether the service on the config's address answers /health, asked
          until it does or SECONDS have gone
exit: 0 done, 1 failed, 64 bad argument, 78 a setting or secret missing or
      wrong";

/// The name of the store under `--state`.
const STORE: &str = "concierge.db";
const GATE_ROUNDS: Rounds = Rounds {
    every: 600,
    soonest: 60,
};
const SWEEP_EVERY: Duration = Duration::from_secs(3600);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);
const HEALTH_EVERY: Duration = Duration::from_millis(250);

struct Serve {
    config: PathBuf,
    secrets: PathBuf,
    state: PathBuf,
    github_api: Option<String>,
}

enum Command {
    Serve(Serve),
    Stats { state: PathBuf },
    Answers { config: PathBuf, wait: Duration },
}

fn flags<'a>(rest: &'a [String], allowed: &[&str]) -> Result<BTreeMap<&'a str, &'a str>, String> {
    let mut flags = BTreeMap::new();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        if !allowed.contains(&flag.as_str()) {
            return Err(USAGE.to_owned());
        }
        let value = it
            .next()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("{flag} needs a value"))?;
        if flags.insert(flag.as_str(), value.as_str()).is_some() {
            return Err(format!("{flag} is given twice"));
        }
    }
    Ok(flags)
}

fn parse(args: &[String]) -> Result<Command, String> {
    let need = |flags: &BTreeMap<&str, &str>, name: &str| {
        flags
            .get(name)
            .map(PathBuf::from)
            .ok_or_else(|| format!("{name} is needed"))
    };
    match args {
        [verb, rest @ ..] if verb == "serve" => {
            let allowed = ["--config", "--secrets", "--state", "--github-api"];
            let flags = flags(rest, &allowed)?;
            let github_api = flags.get("--github-api").map(|a| (*a).to_owned());
            if let Some(api) = &github_api
                && !net::safe_hosts::is_server_url(api)
            {
                return Err(format!("--github-api {api:?} is not an http(s) URL"));
            }
            Ok(Command::Serve(Serve {
                config: need(&flags, "--config")?,
                secrets: need(&flags, "--secrets")?,
                state: need(&flags, "--state")?,
                github_api,
            }))
        }
        [verb, rest @ ..] if verb == "stats" => {
            let flags = flags(rest, &["--state"])?;
            Ok(Command::Stats {
                state: need(&flags, "--state")?,
            })
        }
        [verb, rest @ ..] if verb == "answers" => {
            let flags = flags(rest, &["--config", "--wait"])?;
            let wait = flags
                .get("--wait")
                .and_then(|w| w.parse().ok())
                .map(Duration::from_secs)
                .ok_or_else(|| "--wait needs a whole number of seconds".to_owned())?;
            Ok(Command::Answers {
                config: need(&flags, "--config")?,
                wait,
            })
        }
        _ => Err(USAGE.to_owned()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse(&args) {
        Ok(c) => c,
        Err(why) => {
            eprintln!("industry-concierge: {why}");
            return ExitCode::from(64);
        }
    };
    match command {
        Command::Serve(s) => serve(s).await,
        Command::Stats { state } => stats(&state),
        Command::Answers { config, wait } => answers(&config, wait),
    }
}

/// What listens on `listen` from inside the same machine.
fn local(listen: SocketAddr) -> SocketAddr {
    let ip = match listen.ip() {
        IpAddr::V4(a) if a.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(a) if a.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, listen.port())
}

/// One `GET /health`. Only the service's own 200 and `ok` count: anything
/// else on the port is not it.
fn health(at: SocketAddr) -> bool {
    let ask = || -> std::io::Result<String> {
        let mut c = TcpStream::connect_timeout(&at, HEALTH_TIMEOUT)?;
        c.set_read_timeout(Some(HEALTH_TIMEOUT))?;
        c.set_write_timeout(Some(HEALTH_TIMEOUT))?;
        c.write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
        let mut text = String::new();
        c.read_to_string(&mut text)?;
        Ok(text)
    };
    ask().is_ok_and(|text| {
        let status = text.lines().next().unwrap_or("");
        status.split(' ').nth(1) == Some("200") && text.ends_with("\r\n\r\nok")
    })
}

/// `concierge create`'s last look. `systemctl restart` says 0 for a service
/// that goes on to refuse its settings, which only its answer tells apart.
fn answers(path: &Path, wait: Duration) -> ExitCode {
    let config = match config::load(path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("industry-concierge: {e}");
            return ExitCode::from(78);
        }
    };
    let at = local(config.concierge.listen);
    let end = Instant::now() + wait;
    loop {
        if health(at) {
            return ExitCode::SUCCESS;
        }
        if Instant::now() >= end {
            eprintln!(
                "industry-concierge: no answer on {at} in {}s",
                wait.as_secs()
            );
            return ExitCode::from(1);
        }
        std::thread::sleep(HEALTH_EVERY);
    }
}

fn stats(state: &Path) -> ExitCode {
    // Not opened when it is not there: this must not make a store for a
    // service that has not started.
    let path = state.join(STORE);
    if !path.exists() {
        eprintln!("industry-concierge: {}: no store", path.display());
        return ExitCode::from(78);
    }
    let day = store::day(wall_clock()());
    let printed = Store::open(&path).and_then(|s| {
        Ok(json!({
            "today": s.stats(day)?,
            "yesterday": s.stats(day - 1)?,
            "gates": s.gates()?,
        }))
    });
    match printed {
        Ok(v) => {
            println!("{v}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("industry-concierge: {e}");
            ExitCode::from(1)
        }
    }
}

/// Everything serve needs, read and checked before anything starts.
struct Ready {
    config: Config,
    gateway: Gateway,
    live: Live,
}

fn ready(s: &Serve) -> Result<Ready, Vec<String>> {
    let config = config::load(&s.config).map_err(|e| vec![e])?;
    let mut problems = Vec::new();
    let mut secret = |name: &str| {
        config::secret(&s.secrets.join(name))
            .map_err(|e| problems.push(e))
            .ok()
    };
    let gateway_key = secret(&settings::gateway_key_env(settings::CONCIERGE));
    let mut keys = BTreeMap::new();
    for name in config.concierge.factories.keys() {
        if let Some(key) = secret(&settings::concierge_mcp_key_env(name)) {
            keys.insert(name.clone(), key);
        }
    }
    let (Some(gateway_key), true) = (gateway_key, problems.is_empty()) else {
        return Err(problems);
    };
    let github = s
        .github_api
        .as_deref()
        .map_or_else(Anonymous::new, Anonymous::new_at);
    let live = Live::at(&config, keys, github).map_err(|e| vec![e])?;
    let c = &config.concierge;
    let gateway = Gateway::new(&config.gateway_url, &c.pool, gateway_key, &c.model);
    Ok(Ready {
        config,
        gateway,
        live,
    })
}

async fn keep_swept(store: Arc<Store>) {
    let mut tick = interval(SWEEP_EVERY);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        if store.sweep(wall_clock()()).is_err() {
            eprintln!("industry-concierge: sweep-failed");
        }
    }
}

async fn serve(s: Serve) -> ExitCode {
    let r = match ready(&s) {
        Ok(r) => r,
        Err(problems) => {
            for p in problems {
                eprintln!("industry-concierge: {p}");
            }
            return ExitCode::from(78);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&s.state) {
        eprintln!("industry-concierge: {}: {e}", s.state.display());
        return ExitCode::from(1);
    }
    let store = match Store::open(&s.state.join(STORE)) {
        Ok(st) => Arc::new(st),
        Err(e) => {
            eprintln!("industry-concierge: {e}");
            return ExitCode::from(1);
        }
    };
    // Before the listener, so no turn of this run can look cut.
    match store.end_cut_turns(wall_clock()()) {
        Ok(0) => {}
        Ok(cut) => eprintln!("industry-concierge: ended {cut} cut turns"),
        Err(e) => {
            eprintln!("industry-concierge: {e}");
            return ExitCode::from(1);
        }
    }
    let listener = match tokio::net::TcpListener::bind(r.config.concierge.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("industry-concierge: listen: {e}");
            return ExitCode::from(1);
        }
    };
    let live = Arc::new(r.live);
    let factories = r.config.concierge.factories.keys().cloned().collect();
    tokio::spawn(keep_gate(
        Arc::clone(&live),
        Arc::clone(&store),
        factories,
        GATE_ROUNDS,
        Options::default().log,
    ));
    tokio::spawn(keep_swept(Arc::clone(&store)));
    let app = App::new(r.config, store, Arc::new(r.gateway), live, wall_clock());
    eprintln!("industry-concierge: listening");
    app.serve(listener).await;
    ExitCode::SUCCESS
}
