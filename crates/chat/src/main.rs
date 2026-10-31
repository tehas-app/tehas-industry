//! `industry-chat`: a millwright per factory, as a chat beside its queue.
//!
//! `serve` reads the settings and the secrets, refuses to start with any
//! missing or malformed (78), then runs one pi per factory of `[chat]`, the
//! watch, the queue's sync and the web server. `queue` is how millwright's
//! pi reads and moves a factory's queue: it asks the server on this machine.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use chat::config::{self, FactoryConfig};
use chat::github::Gh;
use chat::pages::Known;
use chat::session::{self, Reach, Session, Spec};
use chat::shift::{self, Shift};
use chat::store::Store;
use chat::watch::{self, Gate, Watched};
use chat::web::{App, Sink};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Method, Request};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use tokio::sync::broadcast;

const USAGE: &str =
    "usage: industry-chat serve --repo DIR --state DIR --secrets DIR [--pi PROGRAM] [--gate HOST]
                           [--github-api URL]
       industry-chat queue <factory> [<move json>]
  serve   run a millwright per factory of [chat], and the chat's web server
          --repo     the settings repository
          --state    where the chat keeps its lines, transcripts and gh's token
          --secrets  the secrets as files of mode 600, each named by its
                     variable: INDUSTRY_CHAT_APP_KEY, the gateway key,
                     each factory's MCP key and INDUSTRY_CHAT_GATE_KEY
          --pi       pi's program (pi)
          --gate     the SSH host of industry's gate (gate)
          --github-api  GitHub's API root (https://api.github.com), for a
                     stand-in in tests
  queue   the factory's queue as JSON; with a move, make it first. The
          server is at INDUSTRY_CHAT_LISTEN, which serve gives pi
exit: 0 done, 1 failed or refused, 64 bad argument, 78 a setting or secret
      missing or wrong";

/// The secret file of the gate's SSH key.
const GATE_KEY: &str = "INDUSTRY_CHAT_GATE_KEY";
/// Where `queue` finds the server; serve puts it in pi's environment.
const LISTEN_ENV: &str = "INDUSTRY_CHAT_LISTEN";
const QUEUE_TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 4 << 20;

struct Serve {
    repo: PathBuf,
    state: PathBuf,
    secrets: PathBuf,
    pi: PathBuf,
    gate: String,
    github_api: Option<String>,
}

enum Command {
    Serve(Serve),
    Queue {
        factory: String,
        m: Option<queue::Move>,
    },
}

fn parse(args: &[String]) -> Result<Command, String> {
    match args {
        [verb, rest @ ..] if verb == "serve" => {
            let mut flags: BTreeMap<&str, &str> = BTreeMap::new();
            let mut it = rest.iter();
            while let Some(flag) = it.next() {
                let name = match flag.as_str() {
                    f @ ("--repo" | "--state" | "--secrets" | "--pi" | "--gate"
                    | "--github-api") => f,
                    _ => return Err(USAGE.into()),
                };
                let value = it
                    .next()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("{name} needs a value"))?;
                if flags.insert(name, value).is_some() {
                    return Err(format!("{name} is given twice"));
                }
            }
            let need = |n: &str| {
                flags
                    .get(n)
                    .map(PathBuf::from)
                    .ok_or_else(|| format!("serve needs {n}"))
            };
            if let Some(api) = flags.get("--github-api")
                && !(api.starts_with("https://") || api.starts_with("http://"))
            {
                return Err(format!("--github-api {api:?} is not an http or https URL"));
            }
            Ok(Command::Serve(Serve {
                repo: need("--repo")?,
                state: need("--state")?,
                secrets: need("--secrets")?,
                pi: flags.get("--pi").map_or_else(|| "pi".into(), PathBuf::from),
                gate: flags.get("--gate").map_or("gate", |g| g).to_owned(),
                github_api: flags.get("--github-api").map(|a| (*a).to_owned()),
            }))
        }
        [verb, factory, rest @ ..] if verb == "queue" && rest.len() <= 1 => {
            if !settings::is_name(factory) {
                return Err(format!("not a factory name: {factory:?}"));
            }
            let m = match rest.first() {
                None => None,
                Some(text) => Some(
                    serde_json::from_str::<queue::Move>(text)
                        .map_err(|e| format!("not a queue move: {e}"))?,
                ),
            };
            Ok(Command::Queue {
                factory: factory.clone(),
                m,
            })
        }
        _ => Err(USAGE.into()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse(&args) {
        Ok(c) => c,
        Err(why) => {
            eprintln!("industry-chat: {why}");
            return ExitCode::from(64);
        }
    };
    match command {
        Command::Queue { factory, m } => queue_command(&factory, m).await,
        Command::Serve(s) => serve(s).await,
    }
}

// --- queue -------------------------------------------------------------------

async fn queue_command(factory: &str, m: Option<queue::Move>) -> ExitCode {
    let addr = std::env::var(LISTEN_ENV)
        .ok()
        .and_then(|a| a.parse::<SocketAddr>().ok());
    let Some(addr) = addr else {
        eprintln!("industry-chat: {LISTEN_ENV} is not an address and port");
        return ExitCode::from(78);
    };
    let (method, body) = match &m {
        None => (Method::GET, String::new()),
        Some(m) => match serde_json::to_string(m) {
            Ok(b) => (Method::POST, b),
            Err(e) => {
                eprintln!("industry-chat: {e}");
                return ExitCode::from(1);
            }
        },
    };
    let req = Request::builder()
        .method(method)
        .uri(format!("http://{addr}/api/{factory}/queue"))
        // The server answers the chat by the Host's first label.
        .header(hyper::header::HOST, "chat.localhost")
        .header(hyper::header::CONTENT_TYPE, "application/json")
        .body(Full::new(Bytes::from(body)));
    let req = match req {
        Ok(r) => r,
        Err(e) => {
            eprintln!("industry-chat: {e}");
            return ExitCode::from(1);
        }
    };
    let client: Client<_, Full<Bytes>> =
        Client::builder(TokioExecutor::new()).build_http::<Full<Bytes>>();
    let answer = async {
        let resp = client
            .request(req)
            .await
            .map_err(|e| format!("industry-chat at {addr} could not be reached: {e}"))?;
        let status = resp.status();
        let body = Limited::new(resp.into_body(), ANSWER_MAX)
            .collect()
            .await
            .map_err(|_| "the answer could not be read".to_owned())?
            .to_bytes();
        Ok::<_, String>((status, body))
    };
    let (status, body) = match tokio::time::timeout(QUEUE_TIMEOUT, answer).await {
        Ok(Ok(a)) => a,
        Ok(Err(e)) => {
            eprintln!("industry-chat: {e}");
            return ExitCode::from(1);
        }
        Err(_) => {
            eprintln!("industry-chat: industry-chat at {addr} did not answer in time");
            return ExitCode::from(1);
        }
    };
    if status.is_success() {
        println!("{}", String::from_utf8_lossy(&body));
        return ExitCode::SUCCESS;
    }
    let why = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v["error"].as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("the server answered {status}"));
    eprintln!("industry-chat: {why}");
    ExitCode::from(1)
}

// --- serve -------------------------------------------------------------------

/// Everything serve needs, read and checked before anything starts.
struct Ready {
    chat: settings::Chat,
    known: Known,
    factories: Vec<(FactoryConfig, Spec, settings::Schedule, String)>,
    shift: Shift,
    gh: Gh,
    gate: Gate,
}

fn ready(s: &Serve) -> Result<Ready, Vec<String>> {
    let settings = settings::load(&s.repo).map_err(|p| p.0)?;
    let Some(chat) = settings.chat.clone() else {
        return Err(vec!["industry.toml: no [chat]".to_owned()]);
    };
    let Some(gateway) = settings.gateway.clone() else {
        return Err(vec!["industry.toml: [chat] needs a [gateway]".to_owned()]);
    };
    let mut problems = Vec::new();
    let secret = |name: &str, problems: &mut Vec<String>| {
        config::secret(&s.secrets.join(name))
            .map_err(|e| problems.push(e))
            .ok()
    };
    let pem = secret(settings::CHAT_APP_KEY, &mut problems);
    if let Some(pem) = &pem
        && let Err(e) = github_app::jwt(chat.app_id, pem, github_app::now())
    {
        problems.push(format!("{}: {e}", settings::CHAT_APP_KEY));
    }
    let gateway_key = settings::gateway_key_env(settings::MILLWRIGHT);
    secret(&gateway_key, &mut problems);
    secret(GATE_KEY, &mut problems);
    let providers = config::providers(&gateway.models).unwrap_or_else(|e| {
        problems.push(e);
        Vec::new()
    });
    let listen = config::loopback(chat.listen).to_string();

    let mut known = Known {
        tags: settings
            .factories
            .iter()
            .map(|(n, f)| (n.clone(), f.tag.clone()))
            .collect(),
        repos: BTreeMap::new(),
    };
    let mut factories = Vec::new();
    for name in &chat.factories {
        let Some(f) = settings.factories.get(name) else {
            problems.push(format!("factories/{name}: missing"));
            continue;
        };
        let read = |file: &str, problems: &mut Vec<String>| {
            std::fs::read_to_string(f.dir.join(file))
                .map_err(|e| problems.push(format!("factories/{name}/{file}: {e}")))
                .unwrap_or_default()
        };
        let instance = read("instance.env", &mut problems);
        let millwright = read("millwright.env", &mut problems);
        let lanes = settings.sizes.get(&f.size).map_or(0, |z| z.concurrency);
        let schedule =
            settings::schedule(name, &millwright, chat.pass_minutes).unwrap_or_else(|p| {
                problems.extend(p);
                settings::Schedule::default()
            });
        let c = match config::factory_config(name, &instance, &millwright, lanes, &chat.login) {
            Ok(c) => c,
            Err(p) => {
                problems.extend(p);
                continue;
            }
        };
        known.repos.insert(name.clone(), c.repo.clone());
        let mcp_key_name = settings::mcp_key_env(name);
        let Some(mcp_key) = secret(&mcp_key_name, &mut problems) else {
            continue;
        };
        let reach = Reach {
            mcp_url: c.mcp_url.clone(),
            mcp_key_file: s.secrets.join(&mcp_key_name),
            instance_env: f.dir.join("instance.env"),
            gh_config_dir: s.state.join("gh"),
            gateway_key_file: s.secrets.join(&gateway_key),
            providers: providers.clone(),
        };
        let mut env = match session::pi_env(name, &reach) {
            Ok(e) => e,
            Err(e) => {
                problems.push(e);
                continue;
            }
        };
        env.push((LISTEN_ENV.to_owned(), listen.clone()));
        let spec = Spec {
            factory: name.clone(),
            program: s.pi.clone(),
            args: session::pi_args(&s.state, &chat.model),
            env,
            state: s.state.clone(),
        };
        factories.push((c, spec, schedule, mcp_key));
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let gate = Gate {
        program: "ssh".into(),
        args: vec![
            "-i".into(),
            s.secrets.join(GATE_KEY).display().to_string(),
            "-o".into(),
            "BatchMode=yes".into(),
            "-o".into(),
            "IdentitiesOnly=yes".into(),
            s.gate.clone(),
        ],
    };
    let mut gh = Gh::new(chat.app_id, chat.installation, pem.unwrap_or_default());
    if let Some(api) = &s.github_api {
        gh = gh.with_api(api);
    }
    let shift = shift::millwright(chat.shift_hours, chat.shift_context_tokens);
    Ok(Ready {
        gh,
        shift,
        chat,
        known,
        factories,
        gate,
    })
}

async fn serve(s: Serve) -> ExitCode {
    let r = match ready(&s) {
        Ok(r) => r,
        Err(problems) => {
            for p in problems {
                eprintln!("industry-chat: {p}");
            }
            return ExitCode::from(78);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&s.state) {
        eprintln!("industry-chat: {}: {e}", s.state.display());
        return ExitCode::from(1);
    }
    let store = match Store::open(&s.state.join("chat.db")) {
        Ok(st) => Arc::new(st),
        Err(e) => {
            eprintln!("industry-chat: {e}");
            return ExitCode::from(1);
        }
    };
    // Bound before any pi starts: a chat no one can reach runs no session.
    let listener = match tokio::net::TcpListener::bind(r.chat.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("industry-chat: listen {}: {e}", r.chat.listen);
            return ExitCode::from(1);
        }
    };
    let gh = Arc::new(r.gh);
    tokio::spawn(watch::keep_token(Arc::clone(&gh), s.state.join("gh")));

    let (notify, _) = broadcast::channel(1024);
    let mut tabs: Vec<(String, Arc<dyn Sink>)> = Vec::new();
    let mut watched = Vec::new();
    for (c, spec, schedule, mcp_key) in r.factories {
        let session: Arc<dyn Sink> = Arc::new(Session::start(
            spec,
            Arc::clone(&store),
            schedule,
            r.shift,
            notify.clone(),
        ));
        let mcp = match mcp::Client::new(&c.mcp_url, mcp_key) {
            Ok(m) => Arc::new(m),
            Err(e) => {
                eprintln!("industry-chat: {}: {e}", c.name);
                return ExitCode::from(78);
            }
        };
        tabs.push((c.name.clone(), Arc::clone(&session)));
        watched.push((
            Arc::new(Watched {
                name: c.name,
                repo: c.repo,
                lanes: c.lanes,
                reserved: c.reserved,
                markers: c.markers,
                mcp,
            }),
            session,
        ));
    }
    let app = App::new(Arc::clone(&store), notify, tabs);
    app.set_known(r.known);
    for (w, session) in watched {
        tokio::spawn(watch::watch(
            Arc::clone(&app),
            Arc::clone(&store),
            Arc::clone(&w),
            session,
        ));
        tokio::spawn(watch::keep_queue(
            Arc::clone(&app),
            Arc::clone(&store),
            Arc::clone(&gh),
            w,
        ));
    }
    tokio::spawn(watch::keep_status(Arc::clone(&app), r.gate));
    eprintln!("industry-chat: listening on {}", r.chat.listen);
    app.serve(listener).await;
    ExitCode::SUCCESS
}
