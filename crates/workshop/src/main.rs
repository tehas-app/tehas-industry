//! `industry-workshop`: a millwright per factory, as a chat beside its queue,
//! and the landing page.
//!
//! `serve` reads the settings and the secrets, refuses to start with any
//! missing or malformed (78), then runs one pi per factory of `[workshop]`, the
//! watch, the queue's sync and the web server. `queue` is how millwright's
//! pi reads and moves a factory's queue: it asks the server on this machine.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{Method, Request};
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use nix::sys::prctl;
use nix::unistd::{ROOT, User, getuid, setgid, setgroups, setuid};
use tokio::sync::{broadcast, mpsc};
use workshop::FactoryConfig;
use workshop::record;
use workshop::web::{self, App};
use workshop_auth as auth;
use workshop_sessions::PiShell;
use workshop_sessions::Relay;
use workshop_sessions::Shift;
use workshop_sessions::{Passed, Reach, Session, Sink, Spec};
use workshop_sync::Known;
use workshop_sync::Store;
use workshop_sync::{Gate, Watched};

const USAGE: &str =
    "usage: industry-workshop serve --repo DIR --state DIR --secrets DIR [--pi PROGRAM] [--gate HOST]
                              [--relay URL] [--github-api URL] [--github-web URL]
                              [--keys DIR --user NAME]
       industry-workshop queue <factory> [<move json>]
       industry-workshop relay --listen ADDRESS --gateway URL --key-file FILE
       industry-workshop -c COMMAND
  serve   run a millwright per factory of [workshop], and the web server
          of the chat and the landing page
          --repo     the settings repository
          --state    where the workshop keeps the chat's lines, transcripts and gh's token
          --secrets  the secrets as files of mode 600, each named by its
                     variable: INDUSTRY_GITHUB_APP_KEY (the app's key),
                     each factory's MCP key, INDUSTRY_WORKSHOP_GATE_KEY, and the App's
                     INDUSTRY_GITHUB_CLIENT_ID and INDUSTRY_GITHUB_CLIENT_SECRET
                     for the GitHub sign-in, each sender's
                     INDUSTRY_WORKSHOP_SENDER_<NAME>, and
                     INDUSTRY_ANNEX_OBEYA_KEY when [annex.obeya] is set. The gateway key must not be
                     here: pi could read it
          --keys     the sign-in as root's files of mode 600, in a folder of
                     mode 700: with it serve must start as root, reads the
                     three there, and becomes --user before anything else
                     runs; any of the three still in --secrets stops the
                     start, as does a start that is not root
          --user     the user to become; belongs with --keys, and one without
                     the other stops the start
          --pi       pi's program (pi)
          --gate     the SSH host of industry's gate (gate)
          --relay    the relay's URL on this machine, for the assistant in
                     the ticket chats; without it the chats answer nothing
          --github-api  GitHub's API root (https://api.github.com), for a
                     stand-in in tests
          --github-web  GitHub's sign-in root (https://github.com), for a
                     stand-in in tests
  queue   with no move, read the factory's queue: one line of JSON with
          order, view, next and paused, generatedAt, when GitHub was last
          read for it, and age, its seconds now (both null before the first
          read). With a move, make it, then print the same. The server is at
          INDUSTRY_WORKSHOP_LISTEN, which serve gives pi
  relay   pi's way to the model gateway, under a user pi cannot read
          --listen    the loopback address and port to listen on
          --gateway   the gateway's root URL
          --key-file  the gateway key, a file of mode 600
  -c      run COMMAND with bash for at most MW_COMMAND_TIMEOUT seconds (600
          when unset), then kill it with all it started: the shell serve
          names in pi's settings. It exits as the command does, 137 when
          killed, and 2 without running it when the bound does not read or
          it does not lead a process group of its own
exit: 0 done, 1 failed or refused, 64 bad argument, 78 a setting or secret
      missing or wrong";

/// The shapes of a queue move, for a move that does not read as one.
const MOVES: &str = r#"A move is one of
  {"kind":"pin","pin":{"issue":9},"at":0}
  {"kind":"pin","pin":{"epic":1},"at":0}
  {"kind":"unpin","pin":{"issue":9}}
  {"kind":"epic","epic":1,"at":0}
  {"kind":"loose","issue":9,"at":0}
"at" counts from 0; past the end is last. With no move, queue reads the queue"#;

/// The secret file of the gate's SSH key.
const GATE_KEY: &str = "INDUSTRY_WORKSHOP_GATE_KEY";
/// Where `queue` finds the server; serve puts it in pi's environment.
const LISTEN_ENV: &str = "INDUSTRY_WORKSHOP_LISTEN";
const QUEUE_TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 4 << 20;
/// The user agent the ticket pages' site sends.
const TICKETS_AGENT: &str = "tehas-industry-workshop";

struct Serve {
    repo: PathBuf,
    state: PathBuf,
    secrets: PathBuf,
    /// The root's folder of the three sign-in files, for the root start of
    /// [`start_as_root`]; with it the process reads them as root, becomes
    /// `user`, and runs everything else as that user. Without them serve
    /// reads the three from `secrets` itself, as the user it was started as.
    keys: Option<PathBuf>,
    user: Option<String>,
    pi: PathBuf,
    gate: String,
    relay: Option<String>,
    github_api: Option<String>,
    github_web: Option<String>,
}

struct RelayArgs {
    listen: String,
    gateway: String,
    key_file: PathBuf,
}

enum Command {
    Serve(Serve),
    Relay(RelayArgs),
    Queue {
        factory: String,
        m: Option<queue::Move>,
    },
    Shell(String),
}

fn parse(args: &[String]) -> Result<Command, String> {
    match args {
        // As pi calls its shell: `-c` and the command, one argument.
        [flag, command] if flag == "-c" => Ok(Command::Shell(command.clone())),
        [verb, rest @ ..] if verb == "serve" => {
            let mut flags: BTreeMap<&str, &str> = BTreeMap::new();
            let mut it = rest.iter();
            while let Some(flag) = it.next() {
                let name = match flag.as_str() {
                    f @ ("--repo" | "--state" | "--secrets" | "--keys" | "--user" | "--pi"
                    | "--gate" | "--relay" | "--github-api" | "--github-web") => f,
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
            if let Some(relay) = flags.get("--relay")
                && !relay_url(relay)
            {
                return Err(format!(
                    "--relay {relay:?} is not an http URL of a loopback address and port"
                ));
            }
            Ok(Command::Serve(Serve {
                repo: need("--repo")?,
                state: need("--state")?,
                secrets: need("--secrets")?,
                keys: flags.get("--keys").map(|k| PathBuf::from(*k)),
                user: flags.get("--user").map(|u| (*u).to_owned()),
                pi: flags.get("--pi").map_or_else(|| "pi".into(), PathBuf::from),
                gate: flags.get("--gate").map_or("gate", |g| g).to_owned(),
                relay: flags.get("--relay").map(|r| (*r).to_owned()),
                github_api: flags.get("--github-api").map(|a| (*a).to_owned()),
                github_web: flags.get("--github-web").map(|a| (*a).to_owned()),
            }))
        }
        [verb, rest @ ..] if verb == "relay" => {
            let mut listen = None;
            let mut gateway = None;
            let mut key_file = None;
            let mut it = rest.iter();
            while let Some(flag) = it.next() {
                let slot = match flag.as_str() {
                    "--listen" => &mut listen,
                    "--gateway" => &mut gateway,
                    "--key-file" => &mut key_file,
                    _ => return Err(USAGE.into()),
                };
                let value = it
                    .next()
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| format!("{flag} needs a value"))?;
                if slot.replace(value.clone()).is_some() {
                    return Err(format!("{flag} is given twice"));
                }
            }
            let (Some(listen), Some(gateway), Some(key_file)) = (listen, gateway, key_file) else {
                return Err("relay needs --listen, --gateway and --key-file".into());
            };
            Ok(Command::Relay(RelayArgs {
                listen,
                gateway,
                key_file: key_file.into(),
            }))
        }
        [verb, factory, rest @ ..] if verb == "queue" && rest.len() <= 1 => {
            if !settings::is_name(factory) {
                return Err(format!("not a factory name: {factory:?}"));
            }
            let m = match rest.first() {
                None => None,
                Some(text) => Some(serde_json::from_str::<queue::Move>(text).map_err(|e| {
                    let what = if e.is_data() {
                        "the move is JSON but not a queue move"
                    } else {
                        "the move is not JSON"
                    };
                    format!("{what} ({e}). {MOVES}")
                })?),
            };
            Ok(Command::Queue {
                factory: factory.clone(),
                m,
            })
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse(&args) {
        Ok(c) => c,
        Err(why) => {
            eprintln!("industry-workshop: {why}");
            return ExitCode::from(64);
        }
    };
    match command {
        Command::Queue { factory, m } => run(|| queue_command(&factory, m)),
        Command::Serve(s) => {
            // The drop happens here, before the runtime and every thread of
            // it exist: the sign-in is read as root before it, and nothing
            // that runs after it runs as root.
            let handed = match start_as_root(&s) {
                Ok(h) => h,
                Err(code) => return code,
            };
            run(|| serve(s, handed))
        }
        Command::Relay(r) => run(|| relay_command(r)),
        Command::Shell(c) => ExitCode::from(workshop_sessions::run(&c)),
    }
}

/// `f` on a tokio runtime of its own; the main of each waiting command.
fn run<F: std::future::Future<Output = ExitCode>>(f: impl FnOnce() -> F) -> ExitCode {
    match tokio::runtime::Runtime::new() {
        Ok(rt) => rt.block_on(f()),
        Err(e) => {
            eprintln!("industry-workshop: the runtime: {e}");
            ExitCode::from(1)
        }
    }
}

// --- relay -------------------------------------------------------------------

/// Whether `url` names the relay as the workshop reaches it: plain http to a
/// loopback address and port, with nothing after. The relay listens on
/// loopback only, so anything else is not it.
fn relay_url(url: &str) -> bool {
    url.strip_prefix("http://")
        .and_then(|a| a.parse::<SocketAddr>().ok())
        .is_some_and(|a| a.ip().is_loopback())
}

async fn relay_command(a: RelayArgs) -> ExitCode {
    let checked = workshop_sessions::listen_addr(&a.listen).and_then(|at| {
        let key = workshop_sessions::key(&a.key_file)?;
        Ok((at, Relay::new(&a.gateway, &key)?))
    });
    let (at, relay) = match checked {
        Ok(c) => c,
        Err(e) => {
            eprintln!("industry-workshop: relay: {e}");
            return ExitCode::from(78);
        }
    };
    let listener = match tokio::net::TcpListener::bind(at).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("industry-workshop: relay: listen {at}: {e}");
            return ExitCode::from(1);
        }
    };
    eprintln!("industry-workshop: relay listening on {at}");
    relay.serve(listener).await;
    ExitCode::SUCCESS
}

// --- queue -------------------------------------------------------------------

async fn queue_command(factory: &str, m: Option<queue::Move>) -> ExitCode {
    let addr = std::env::var(LISTEN_ENV)
        .ok()
        .and_then(|a| a.parse::<SocketAddr>().ok());
    let Some(addr) = addr else {
        eprintln!("industry-workshop: {LISTEN_ENV} is not an address and port");
        return ExitCode::from(78);
    };
    let (method, body) = match &m {
        None => (Method::GET, String::new()),
        Some(m) => match serde_json::to_string(m) {
            Ok(b) => (Method::POST, b),
            Err(e) => {
                eprintln!("industry-workshop: {e}");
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
            eprintln!("industry-workshop: {e}");
            return ExitCode::from(1);
        }
    };
    let client: Client<_, Full<Bytes>> =
        Client::builder(TokioExecutor::new()).build_http::<Full<Bytes>>();
    let answer = async {
        let resp = client
            .request(req)
            .await
            .map_err(|e| format!("industry-workshop at {addr} could not be reached: {e}"))?;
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
            eprintln!("industry-workshop: {e}");
            return ExitCode::from(1);
        }
        Err(_) => {
            eprintln!("industry-workshop: industry-workshop at {addr} did not answer in time");
            return ExitCode::from(1);
        }
    };
    if status.is_success() {
        println!("{}", String::from_utf8_lossy(&body));
        return ExitCode::SUCCESS;
    }
    // A refusal says its sentence as its problem's title (#2093).
    let why = serde_json::from_slice::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v["title"].as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("the server answered {status}"));
    eprintln!("industry-workshop: {why}");
    ExitCode::from(1)
}

// --- serve -------------------------------------------------------------------

/// One factory's entry in `Ready`, by name: the two `String`s of an earlier
/// shape were an MCP key and a project name, and a pair transposed at a tuple
/// compiles - the gate would be asked for a factory that is not one, or the
/// secret's name handed to it as a project.
struct ReadyFactory {
    c: FactoryConfig,
    spec: Spec,
    schedule: settings::Schedule,
    mcp_key: redact::Secret,
    /// The name the gate's `factory history <p>` is asked for, checked in
    /// `ready` where it is read.
    project: String,
    tickets: settings::Tickets,
    milestones: settings::Milestones,
    /// The login of the factory's own app, when it has one: its pull
    /// requests and comments are that app's, not industry's.
    own_login: Option<String>,
}

/// GitHub's web flow as the settings and the secrets give it.
struct WebFlow {
    web: String,
    client_id: String,
    client_secret: redact::Secret,
}

/// The sites the workshop's own tokens are minted through, one per
/// repository, each the App's site on the workshop's `program`, built once
/// and kept.
fn token_sites(
    program: &Arc<github_client::ports::Program>,
    app: &github_client::app::App,
    api: Option<String>,
) -> workshop_sync::SiteOf {
    let (program, app) = (Arc::clone(program), app.clone());
    let kept: std::sync::Mutex<BTreeMap<String, Arc<dyn tehas_ports::Site>>> =
        std::sync::Mutex::new(BTreeMap::new());
    Arc::new(move |repo: &str| {
        let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(site) = kept.get(repo) {
            return Ok(Arc::clone(site));
        }
        let (site, _) = program.app_site(TICKETS_AGENT, repo, app.clone(), api.as_deref(), None)?;
        kept.insert(repo.to_owned(), Arc::clone(&site));
        Ok(site)
    })
}

/// The App's login, `<slug>[bot]`, as github-client's App setup reads it
/// (`GET /app` as the App), off the runtime. Which account is the factory's
/// own is decided by its numeric id and type in the ports, never by this.
async fn app_login(app: &github_client::app::App, api: Option<String>) -> Result<String, String> {
    let app = app.clone();
    let api = api.unwrap_or_else(|| github_client::API.to_owned());
    tokio::task::spawn_blocking(move || github_client::app::login(&api, TICKETS_AGENT, &app))
        .await
        .map_err(|e| format!("who the App is: {e}"))?
}

/// The numeric id of the App's bot account, read with `Identity::me` on
/// `home`'s site (`ports::bot_id`): what the workshop gives every site of
/// its program, so the factory's own account is told by GitHub's type and
/// that id, never by a login.
async fn bot_id(sites: &workshop_sync::SiteOf, home: Option<&str>) -> Result<u64, String> {
    let home = home.ok_or_else(|| "no factory to ask on".to_owned())?;
    let site = sites(home)?;
    github_client::ports::bot_id(&site, github_client::ports::WORKSHOP_TOKENS)
        .await
        .map_err(|o| workshop_sync::github::outcome_says("its read", &o))
}

/// Everything serve needs, read and checked before anything starts.
struct Ready {
    workshop: settings::Workshop,
    known: Known,
    factories: Vec<ReadyFactory>,
    shift: Shift,
    /// The App, for the ticket pages' sites (tehas's ports), and the API
    /// root they reach when the command line names one.
    app: github_client::app::App,
    github_api: Option<String>,
    gate: Gate,
    /// Whether industry.toml has `[archive]`: the gate's `factory history
    /// <p>` refuses without one, so the achievements history is read only
    /// when it is there.
    archive: bool,
    scrub: redact::Known,
    sites: auth::Sites,
    /// The App's side of GitHub's web flow: where people sign in, and its
    /// client id and secret, for the sign-in sites ([`github_client::ports::SignInClient`]).
    web_flow: WebFlow,
    obeya: Option<workshop_sync::obeya::ObeyaAccess>,
    /// The door's key table for the annex routes (#2261), read at boot.
    annex_keys: workshop_sync::obeya::AnnexKeys,
    /// The annexes the view-list poll asks, from the registry (#2262).
    view_list_annexes: web::ViewListAnnexes,
    /// The factories whose tickets industry manages, for their milestones.
    milestones: Vec<workshop_sync::milestones::Setup>,
    /// The programs that may message the sessions, with their keys.
    senders: Vec<web::Sender>,
    /// What each factory's line record takes from the settings, and the
    /// passes its session tells of.
    lines: BTreeMap<String, record::Setup>,
    passed: mpsc::UnboundedReceiver<Passed>,
}

/// The settings pull's gh directory under the state, as
/// `industry-workshop-pull.service` names it.
const PULL_GH: &str = "pull-gh";

/// The `owner/name` the settings clone at `repo` was cloned from.
fn settings_repo(repo: &Path) -> Result<String, String> {
    let dir = repo.to_string_lossy();
    let words = argv_owners::git_argv(&["-C", &dir, "remote", "get-url", "origin"]);
    let out = std::process::Command::new(words[0])
        .args(&words[1..])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("{}: no origin", repo.display()));
    }
    let url = String::from_utf8_lossy(&out.stdout);
    workshop_sync::github::repo_of_remote(&url)
        .ok_or_else(|| format!("{}: origin is not a GitHub repository", repo.display()))
}

fn ready(s: &Serve, sign_in: SignIn) -> Result<Ready, Vec<String>> {
    let settings = settings::load(&s.repo).map_err(|p| p.0)?;
    for note in &settings.notes {
        eprintln!("industry-workshop: {note}");
    }
    let Some(workshop) = settings.workshop.clone() else {
        return Err(vec!["industry.toml: no [workshop]".to_owned()]);
    };
    if settings.gateway.is_none() {
        return Err(vec![
            "industry.toml: [workshop] needs a [gateway]".to_owned(),
        ]);
    }
    let mut problems = Vec::new();
    let app_id = settings::app_id(&settings).unwrap_or_else(|e| {
        problems.push(e);
        0
    });
    let scrub = redact::Known::default();
    let secret = |name: &str, problems: &mut Vec<String>| {
        kept(&scrub, workshop::secret(&s.secrets.join(name)), problems)
    };
    // The sign-in is handed, not read here: as root from the keys folder
    // before the drop, or as the user from the secrets folder.
    let pem = kept(&scrub, sign_in.app_key, &mut problems);
    // Nothing is served without a sign-in (spec 2026-11-05-ticket-state.md),
    // so the workshop does not start without one.
    let client_id = kept(&scrub, sign_in.client_id, &mut problems);
    let client_secret = kept(&scrub, sign_in.client_secret, &mut problems);
    if workshop.url.is_none() {
        problems.push(
            "industry.toml: [workshop] url is needed: GitHub sends people back to <url>/auth/callback"
                .to_owned(),
        );
    }
    if let Some(pem) = &pem
        && let Err(e) = github_client::app::jwt(app_id, pem, u64::try_from(net::now()).unwrap_or(0))
    {
        problems.push(format!("{}: {e}", settings::GITHUB_APP_KEY));
    }
    // Under the workshop's user pi could read it. Only the relay holds this key.
    let gateway_key = settings::gateway_key_env(settings::MILLWRIGHT);
    if std::fs::symlink_metadata(s.secrets.join(&gateway_key)).is_ok() {
        problems.push(format!(
            "{gateway_key}: must not be in {}, where pi can read it",
            s.secrets.display()
        ));
    }
    secret(GATE_KEY, &mut problems);
    // A sender with no key stops the start. Scrubbed like every other
    // secret.
    let senders = match workshop::sender_keys(&s.secrets, workshop.senders.keys()) {
        Ok(keys) => keys
            .into_iter()
            .map(|(name, key)| {
                scrub.add(&key);
                web::Sender {
                    factories: workshop.senders[&name].factories.iter().cloned().collect(),
                    name,
                    key: redact::Secret::new(key),
                }
            })
            .collect(),
        Err(p) => {
            problems.extend(p);
            Vec::new()
        }
    };
    // Obeya's routes take only its key, so without one they stay shut and
    // the workshop does not start. Its bridge fragments are
    // asked of it on the bridge, so a workshop that cannot tell where
    // Obeya's container is does not start either. The annex's own key
    // (epic #2155 item 4, #2261) is the one variable read (#2263): the
    // door takes it and the workshop's own asks send it, and 2.0's is
    // read nowhere ([`workshop::obeya_boot`]). It is read whether or not
    // the annex is on, so the known-values guard holds it either way.
    let workshop::ObeyaBoot {
        key: annex_key,
        access: obeya,
        keys: annex_keys,
    } = workshop::obeya_boot(&settings, &s.secrets, &mut problems);
    if let Some(v) = &annex_key {
        scrub.add(v);
    }
    let listen = workshop::loopback(workshop.listen).to_string();

    let mut known = Known {
        factories: settings.factories.keys().cloned().collect(),
        repos: BTreeMap::new(),
        endpoints: settings::view::endpoints(&settings),
    };
    let mut factories = Vec::new();
    let mut milestones = Vec::new();
    let mut lines = BTreeMap::new();
    let (passed_tx, passed) = mpsc::unbounded_channel();
    // pi's home is read once here, at the edge: the session's builders take
    // it as a value.
    let pi_home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    // pi runs each command through this program's `-c`, which bounds it. A
    // workshop that cannot name itself runs no pi without that bound.
    let shell = match std::env::current_exe() {
        Ok(program) => Some(PiShell {
            settings: workshop_sessions::pi_settings(&pi_home),
            program,
        }),
        Err(e) => {
            problems.push(format!("this program's own path, for pi's shell: {e}"));
            None
        }
    };
    for name in &workshop.factories {
        let Some(f) = settings.factories.get(name) else {
            problems.push(format!("factories/{name}: missing"));
            continue;
        };
        // The gate names the factory by its directory under `factories/`,
        // which is the key the settings read it under and so a name of
        // `settings::is_name`: no space, no shell word. The gate matches the
        // request whole and only for a factory of [workshop]; this is the name
        // it must find there. Where the name comes from is stated once, on
        // `Watched::project`.
        let project = f.name.clone();
        let read = |file: &str, problems: &mut Vec<String>| {
            std::fs::read_to_string(f.dir.join(file))
                .map_err(|e| problems.push(format!("factories/{name}/{file}: {e}")))
                .unwrap_or_default()
        };
        let instance = read("instance.env", &mut problems);
        let millwright = read("millwright.env", &mut problems);
        let lanes = f.limits.concurrency;
        let schedule =
            settings::schedule(name, &millwright, workshop.pass_minutes).unwrap_or_else(|p| {
                problems.extend(p);
                settings::Schedule::default()
            });
        let fresh_for = settings::pass_max_age(name, &millwright, &schedule).unwrap_or_else(|p| {
            problems.push(p);
            0
        });
        let command_timeout = settings::command_timeout(name, &millwright).unwrap_or_else(|p| {
            problems.push(p);
            0
        });
        let c = match workshop::factory_config(name, &instance, &millwright, lanes) {
            Ok(c) => c,
            Err(p) => {
                problems.extend(p);
                continue;
            }
        };
        known.repos.insert(name.clone(), c.repo.clone());
        let mode = settings.milestones(name);
        if settings.tickets(name) == settings::Tickets::Managed
            && mode != settings::Milestones::None
        {
            milestones.push(workshop_sync::milestones::Setup {
                factory: name.clone(),
                repo: c.repo.clone(),
                release: f.release.clone(),
                mode,
                control: settings::instance_in_env(&instance)
                    .control
                    .parse::<u64>()
                    .ok()
                    .filter(|n| *n > 0),
            });
        }
        let mcp_key_name = settings::mcp_key_env(name);
        let Some(mcp_key) = secret(&mcp_key_name, &mut problems) else {
            continue;
        };
        let reach = Reach {
            mcp_url: c.mcp_url.clone(),
            mcp_key_file: s.secrets.join(&mcp_key_name),
            gh_config_dir: s.state.join("gh"),
        };
        lines.insert(
            name.clone(),
            record::Setup {
                fresh_for: i64::from(fresh_for),
                lanes,
            },
        );
        let mut env = workshop_sessions::pi_env(name, &reach);
        env.push((LISTEN_ENV.to_owned(), listen.clone()));
        env.push((
            "MW_CHAT_DB".to_owned(),
            s.state.join("chat.db").display().to_string(),
        ));
        env.push((
            workshop_sessions::BOUND_ENV.to_owned(),
            command_timeout.to_string(),
        ));
        let spec = Spec {
            factory: name.clone(),
            program: s.pi.clone(),
            args: workshop_sessions::pi_args(&s.state, &workshop.model),
            env,
            state: s.state.clone(),
            skills: workshop_sessions::skills_dir(&pi_home),
            scrub: scrub.clone(),
            passed: Some(passed_tx.clone()),
            shell: shell.clone(),
            pass_max_age: Some(fresh_for),
        };
        factories.push(ReadyFactory {
            c,
            spec,
            schedule,
            mcp_key: redact::Secret::new(mcp_key),
            project,
            tickets: settings.tickets(name),
            milestones: settings.milestones(name),
            own_login: f.app.as_ref().map(settings::FactoryGithub::login),
        });
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let gate = Gate::ssh(&s.secrets.join(GATE_KEY), &s.gate);
    let app = github_client::app::App {
        id: app_id,
        pem: pem.unwrap_or_default(),
    };
    let shift = workshop_sessions::millwright(workshop.shift_hours, workshop.shift_context_tokens);
    let web_flow = WebFlow {
        client_id: client_id.unwrap_or_default(),
        client_secret: redact::Secret::new(client_secret.unwrap_or_default()),
        web: s
            .github_web
            .clone()
            .unwrap_or_else(|| "https://github.com".to_owned()),
    };
    let sites = auth::Sites {
        origin: workshop.url.clone().unwrap_or_default(),
    };
    Ok(Ready {
        senders,
        milestones,
        sites,
        web_flow,
        obeya,
        annex_keys,
        view_list_annexes: web::ViewListAnnexes::of(&settings, &s.repo),
        app,
        github_api: s.github_api.clone(),
        shift,
        workshop,
        known,
        factories,
        gate,
        archive: settings.archive.is_some(),
        scrub,
        lines,
        passed,
    })
}

async fn serve(s: Serve, handed: Option<SignIn>) -> ExitCode {
    // The root start read the three as root before the drop; the plain
    // start reads them here, as the user it was started as.
    let sign_in = handed.unwrap_or_else(|| read_sign_in(&s.secrets));
    let r = match ready(&s, sign_in) {
        Ok(r) => r,
        Err(problems) => {
            for p in problems {
                eprintln!("industry-workshop: {p}");
            }
            return ExitCode::from(78);
        }
    };
    if let Err(e) = std::fs::create_dir_all(&s.state) {
        eprintln!("industry-workshop: {}: {e}", s.state.display());
        return ExitCode::from(1);
    }
    let store = match Store::open(&s.state.join("chat.db")) {
        Ok(st) => Arc::new(st),
        Err(e) => {
            eprintln!("industry-workshop: {e}");
            return ExitCode::from(1);
        }
    };
    // No pi runs yet, so scratch of a factory no longer here is no one's.
    // Each session empties its own as it starts.
    let live: Vec<String> = r.factories.iter().map(|f| f.spec.factory.clone()).collect();
    for removed in workshop_sessions::clear_stale(&workshop_sessions::root(&s.state), &live) {
        match removed {
            Ok(p) => eprintln!("industry-workshop: removed stale scratch {}", p.display()),
            Err(e) => eprintln!("industry-workshop: stale scratch: {e}"),
        }
    }
    // Bound before any pi starts: a chat no one can reach runs no session.
    let listener = match tokio::net::TcpListener::bind(r.workshop.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("industry-workshop: listen {}: {e}", r.workshop.listen);
            return ExitCode::from(1);
        }
    };
    // Every GitHub site of the workshop is on its one program: the ledger
    // under its state, its notices, the factory's tokens and the board's
    // cache, so one outage or spent pool holds them all and is said once
    // (I4 slices 18 and 20a).
    let program = Arc::new(github_client::ports::Program::new(&s.state));
    let sites_of = token_sites(&program, &r.app, r.github_api.clone());
    // The App's bot account by its numeric id, read once and given to
    // every site, so the factory's own account is told by GitHub's type
    // and that id, never by a login. Every site of the program holds it in
    // one cell of the App's (I4 slice 19). Not read, no account is ours
    // (fail closed): the queues' sites ask again at the start of each sync
    // until one reads it (`github::ask_me`), and every site of the
    // workshop takes it from that read, the ticket pages' among them.
    let bot = match bot_id(&sites_of, r.factories.first().map(|f| f.c.repo.as_str())).await {
        Ok(id) => Some(id),
        Err(e) => {
            eprintln!(
                "industry-workshop: the App's bot account could not be read, so no account counts as the App's until a sync reads it: {e}"
            );
            None
        }
    };
    // One flag for every queue: once one sync reads the App's account, no
    // other queue asks again, since the program's sites share its id.
    let me = if bot.is_some() {
        workshop_sync::github::Me::known()
    } else {
        workshop_sync::github::Me::unread()
    };
    // Each queue reads and writes through the workshop's own site of its
    // repository, on the seam's pass: the same site the workshop's tokens
    // are minted through, so one outage or spent pool is said once. The
    // seam keeps no reads, so a sync asks its own.
    let mut queues = BTreeMap::new();
    for f in &r.factories {
        match sites_of(&f.c.repo) {
            Ok(site) => {
                queues.insert(
                    f.c.repo.clone(),
                    workshop_sync::github::QueueSite {
                        site,
                        // Not read at the start: each sync asks again
                        // until one reads it, quietly, and says it once read.
                        me: me.clone(),
                    },
                );
            }
            Err(e) => {
                eprintln!("industry-workshop: {}: the queue's site: {e}", f.c.name);
                return ExitCode::from(78);
            }
        }
    }
    // The workshop acts as the App, whose login is what GitHub says it is.
    let login = match app_login(&r.app, r.github_api.clone()).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("industry-workshop: who the App is: {e}");
            return ExitCode::from(1);
        }
    };
    tokio::spawn(workshop_sync::keep_token(
        Arc::clone(&sites_of),
        s.state.join("gh"),
        r.scrub.clone(),
        r.factories.iter().map(|f| f.c.repo.clone()).collect(),
        workshop_sync::TOKEN_EVERY,
    ));
    // The settings pull has a gh directory and a token of its own, which only
    // reads the settings repository: pi's token covers the factories alone.
    match settings_repo(&s.repo) {
        Ok(repo) => {
            tokio::spawn(workshop_sync::keep_pull_token(
                Arc::clone(&sites_of),
                s.state.join(PULL_GH),
                r.scrub.clone(),
                repo,
                workshop_sync::TOKEN_EVERY,
            ));
        }
        Err(e) => eprintln!("industry-workshop: the settings pull gets no token: {e}"),
    }
    // The gate is asked for the status, the token use, the live stream and
    // each factory's history: one handle, cloned for each loop that needs it.
    let gate = r.gate.clone();
    // Without [archive] the gate refuses every history read, so none is
    // asked for, and the log says so once rather than on every pass.
    let history = r.archive.then(|| gate.clone());
    if history.is_none() {
        eprintln!("industry-workshop: achievements history is off: industry.toml has no [archive]");
    }

    let (notify, _) = broadcast::channel(1024);
    let mut tabs: Vec<(String, Arc<dyn Sink>)> = Vec::new();
    let mut watched = Vec::new();
    let mut sessions = Vec::new();
    let mut machines = BTreeMap::new();
    // What pi gets of this process's environment, read once, here.
    let kept_env = workshop_sessions::KeptEnv::read(|k| std::env::var(k).ok());
    let of = r.factories.len();
    for (index, ready) in r.factories.into_iter().enumerate() {
        let ReadyFactory {
            mut c,
            mut spec,
            schedule,
            mcp_key,
            project,
            tickets,
            milestones,
            own_login,
        } = ready;
        // The App's own touches do not keep a ticket from going stale, and
        // the factory's bot is the same app unless it has one of its own,
        // whose touches do not either.
        spec.env.extend(workshop_sessions::app_logins(
            &login,
            own_login.as_deref().unwrap_or(&login),
        ));
        machines.insert(
            c.name.clone(),
            workshop_sync::obeya::Machine {
                millwright: login.clone(),
                factory: own_login.clone().unwrap_or_else(|| login.clone()),
            },
        );
        // tehas counts a blocked marker from its allowed labellers and from
        // its millwright, TEHAS_MILLWRIGHT_LOGIN, and from nobody else. That
        // is industry's app either way: a factory with an app of its own is
        // given it as TEHAS_MILLWRIGHT_APP, which takes the place of the
        // factory's own login. So a marker the factory's own app wrote holds
        // nothing in tehas, and the queue does not count it either (#1195).
        c.markers.insert(login.clone());
        let started = Arc::new(Session::start(
            spec,
            kept_env.clone(),
            store.clone(),
            schedule,
            r.shift,
            notify.clone(),
        ));
        sessions.push(Arc::clone(&started));
        let session: Arc<dyn Sink> = started;
        let mcp = match mcp::Client::new(&c.mcp_url, mcp_key.expose().to_owned()) {
            Ok(m) => Arc::new(m),
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", c.name);
                return ExitCode::from(78);
            }
        };
        tabs.push((c.name.clone(), Arc::clone(&session)));
        // The start order goes through the gate, by the project name it
        // takes for this factory.
        let ordering = workshop_sync::Ordering::new(Arc::new(workshop_sync::GateOrders {
            gate: gate.clone(),
            project: project.clone(),
        }));
        let queue = queues[&c.repo].clone();
        watched.push((
            Arc::new(Watched {
                name: c.name,
                repo: c.repo,
                project,
                lanes: c.lanes,
                reserved: c.reserved,
                markers: c.markers,
                tickets,
                milestones,
                login: login.clone(),
                mcp,
                queue,
                ordering,
                index,
                of,
            }),
            session,
        ));
    }
    // Each factory of [workshop] has a site of its own for its ticket pages.
    let sites: Vec<String> = tabs.iter().map(|(name, _)| name.clone()).collect();
    let app = App::new(Arc::clone(&store), notify, tabs);
    if history.is_none() {
        app.history_off();
    }
    // The landing site and the chat's each start a GitHub sign-in, so each
    // has a site of its own with its own callback; the people signed in
    // are held once for those and the ticket pages' sites.
    let people = github_client::ports::People::new();
    let sign_in_origins = [r.sites.site(false), r.sites.site(true)];
    let mut sign_in_sites = BTreeMap::new();
    if let Some(home) = watched.first().map(|(w, _)| w.repo.clone()) {
        for origin in sign_in_origins.into_iter().filter(|o| !o.is_empty()) {
            // The link a browser is sent to is `https`, as the port's links
            // are: a stand-in on plain http (a test's) trades the code, and
            // the link names GitHub's own root.
            let link_root = if r.web_flow.web.starts_with("https://") {
                r.web_flow.web.clone()
            } else {
                "https://github.com".to_owned()
            };
            let client = github_client::ports::SignInClient {
                web: link_root,
                exchange: r.web_flow.web.clone(),
                id: r.web_flow.client_id.clone(),
                secret: tehas_ports::Secret::new(r.web_flow.client_secret.expose()),
                callback: auth::callback(&origin),
            };
            match program.person_site(
                TICKETS_AGENT,
                &home,
                r.app.clone(),
                r.github_api.as_deref(),
                bot,
                &people,
                Some(client),
            ) {
                Ok(site) => {
                    sign_in_sites.insert(origin, site);
                }
                Err(e) => {
                    eprintln!("industry-workshop: the sign-in's site: {e}");
                    return ExitCode::from(78);
                }
            }
        }
    }
    app.sign_in_with(Arc::new(
        auth::Auth::new(r.sites)
            .with_factories(sites)
            .with_host_sites(r.workshop.url.is_some()),
    ));
    app.sign_in_sites(sign_in_sites, people.clone());
    app.senders_with(r.senders);
    // The annexes the list poll asks, and those whose view site is
    // served, for every annex of the registry, not only Obeya's (#2528):
    // the poll itself runs only with Obeya's access below.
    app.view_list_annexes(r.view_list_annexes);
    if let Some(o) = r.obeya {
        app.obeya_with(o);
        app.annex_keys_with(r.annex_keys);
        app.view_lists_dir(s.state.clone());
        tokio::spawn(Arc::clone(&app).keep_fragments());
        tokio::spawn(Arc::clone(&app).keep_view_lists());
    }
    // Each factory's ticket pages read and press through tehas's ports, on
    // a site of its repository; the people signed in are held once for all.
    let mut ticket_sites = BTreeMap::new();
    for (w, _) in &watched {
        match program.person_site(
            TICKETS_AGENT,
            &w.repo,
            r.app.clone(),
            r.github_api.as_deref(),
            bot,
            &people,
            None,
        ) {
            Ok(site) => {
                ticket_sites.insert(w.name.clone(), site);
            }
            Err(e) => {
                eprintln!("industry-workshop: {}: the ticket pages' site: {e}", w.name);
                return ExitCode::from(78);
            }
        }
    }
    // The milestones of each managed factory: its pass through its queue's
    // site, a person's press through its ticket pages' site (I4 slice 19).
    let milestone_sites: BTreeMap<String, workshop_sync::milestones::Sites> = r
        .milestones
        .iter()
        .filter_map(|m| {
            let queue = queues.get(&m.repo)?.clone();
            let person = ticket_sites.get(&m.factory).cloned();
            Some((
                m.factory.clone(),
                workshop_sync::milestones::Sites { queue, person },
            ))
        })
        .collect();
    // Obeya's debug output is filed in its repository as the person, on a
    // site of that repository with the same people (I4 slice 20b).
    match program.person_site(
        TICKETS_AGENT,
        workshop::report::REPO,
        r.app.clone(),
        r.github_api.as_deref(),
        bot,
        &people,
        None,
    ) {
        Ok(site) => app.keep_report_site(site),
        Err(e) => {
            eprintln!("industry-workshop: the debug report's site: {e}");
            return ExitCode::from(78);
        }
    }
    app.keep_tickets(
        watched
            .iter()
            .map(|(w, _)| workshop_sync::ticket_chat::Setup {
                factory: w.name.clone(),
                repo: w.repo.clone(),
                tickets: w.tickets,
                markers: w.markers.clone(),
                machine: machines.get(&w.name).cloned().unwrap_or_default(),
            })
            .collect(),
        ticket_sites,
        Some(people),
    );
    app.keep_floor(Arc::new(workshop_sync::GateFloor {
        gate: gate.clone(),
        projects: watched
            .iter()
            .map(|(w, _)| (w.name.clone(), w.project.clone()))
            .collect(),
    }));
    app.keep_consoles(
        watched
            .iter()
            .map(|(w, _)| {
                let c: Arc<dyn workshop::Consoles> = Arc::clone(&w.mcp) as _;
                (w.name.clone(), c)
            })
            .collect(),
    );
    if let Some(relay) = &s.relay {
        // An image attached in a ticket chat goes to the vision model when
        // one is set, and to OCR after it (#970).
        let vision = r.workshop.vision_model.as_deref().map(|m| {
            let gw = workshop_sync::assistant::through_relay(relay, &r.workshop.pool, m)
                .timeout(workshop::VISION_WAIT);
            Box::new(workshop::Vision(gw)) as Box<dyn workshop::See>
        });
        app.keep_images(workshop::Images {
            vision,
            ocr: Box::new(workshop::Ocr::default()),
        });
        let ask =
            workshop_sync::assistant::through_relay(relay, &r.workshop.pool, &r.workshop.model);
        app.keep_assistant(
            Arc::new(workshop_sync::assistant::Patient::new(ask)),
            watched
                .iter()
                .map(|(w, _)| {
                    let runs: Arc<dyn workshop_sync::assistant::Runs> = Arc::clone(&w.mcp) as _;
                    (w.name.clone(), runs)
                })
                .collect(),
        );
    }
    app.set_known(r.known);
    app.keep_milestones(r.milestones.clone(), milestone_sites.clone());
    for setup in r.milestones {
        let Some(sites) = milestone_sites.get(&setup.factory).cloned() else {
            eprintln!(
                "industry-workshop: {}: milestones: the factory has no queue's site",
                setup.factory
            );
            continue;
        };
        tokio::spawn(workshop_sync::keep_milestones(
            Arc::clone(&app),
            Arc::clone(&store),
            sites,
            setup,
            s.state.clone(),
        ));
    }
    for (w, session) in watched {
        tokio::spawn(workshop_sync::watch(
            Arc::clone(&app),
            Arc::clone(&store),
            Arc::clone(&w),
            session,
        ));
        tokio::spawn(workshop_sync::keep_queue(
            Arc::clone(&app),
            Arc::clone(&store),
            Arc::clone(&w),
        ));
        tokio::spawn(workshop_sync::keep_achievements(
            Arc::clone(&app),
            history.clone(),
            w,
            r.scrub.clone(),
        ));
    }
    tokio::spawn(workshop_sync::keep_status(
        Arc::clone(&app),
        gate.clone(),
        s.state.clone(),
        r.workshop.factories.clone(),
    ));
    tokio::spawn(record::keep(
        Arc::clone(&app),
        s.state.clone(),
        r.lines,
        r.passed,
    ));
    tokio::spawn(workshop_sync::keep_live(Arc::clone(&app), gate.clone()));
    tokio::spawn(workshop_sync::keep_scratch(
        Arc::clone(&app),
        PathBuf::from(workshop_sessions::MEMORY_TMP),
        workshop_sessions::root(&s.state),
    ));
    // The gate answers for one factory's settings, so the landing page's
    // token use is read of the first of [workshop] factories: the verb names
    // one, and an answer cannot hold another. `[workshop]` has a factory or
    // `Loaded` refused the settings.
    let usage_factory = r.workshop.factories.first().cloned().unwrap_or_default();
    tokio::spawn(workshop_sync::keep_usage(
        Arc::clone(&app),
        gate,
        usage_factory,
    ));
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    tokio::spawn(workshop_sync::keep_activity(
        Arc::clone(&app),
        workshop_sync::memory_path(&home),
    ));
    eprintln!("industry-workshop: listening on {}", r.workshop.listen);
    tokio::select! {
        () = app.serve(listener) => {}
        why = stop_signal() => {
            // systemd stops the service with SIGTERM. Each pi is stopped in
            // order before the process ends: a pi whose reader is gone dies
            // on a write into a closed pipe, mid-action.
            eprintln!("industry-workshop: {why}: stopping each millwright");
            let stopping: Vec<_> = sessions
                .into_iter()
                .map(|s| tokio::spawn(async move { s.shutdown().await }))
                .collect();
            for s in stopping {
                let _ = s.await;
            }
        }
    }
    ExitCode::SUCCESS
}

/// The App's side of the sign-in, as three reads: the App's key, its client
/// id and its client secret. `ready` takes these handed: read as root from
/// the keys folder before the drop, or from the secrets folder as the user.
struct SignIn {
    app_key: Result<String, String>,
    client_id: Result<String, String>,
    client_secret: Result<String, String>,
}

/// The three, read from `dir` as the settings' writes name them.
fn read_sign_in(dir: &Path) -> SignIn {
    SignIn {
        app_key: workshop::secret(&dir.join(settings::GITHUB_APP_KEY)),
        client_id: workshop::secret(&dir.join(settings::GITHUB_CLIENT_ID)),
        client_secret: workshop::secret(&dir.join(settings::GITHUB_CLIENT_SECRET)),
    }
}

/// A secret's value kept for the redaction guard, its read error said as a
/// problem instead.
fn kept(
    scrub: &redact::Known,
    value: Result<String, String>,
    problems: &mut Vec<String>,
) -> Option<String> {
    match value {
        Ok(v) => {
            scrub.add(&v);
            Some(v)
        }
        Err(e) => {
            problems.push(e);
            None
        }
    }
}

/// The root start of `serve --keys`: refuse what cannot drop, read the
/// sign-in as root, then become the named user before anything else runs.
/// `None` when no root start was asked for: the plain start, where serve
/// reads every secret as the user it was started as. Fails closed: nothing
/// of the runtime exists while these lines run, and a drop that cannot be
/// proved stops the start.
fn start_as_root(s: &Serve) -> Result<Option<SignIn>, ExitCode> {
    let (keys, name) = match (&s.keys, &s.user) {
        (Some(keys), Some(name)) => (keys, name),
        (None, None) => return Ok(None),
        // One without the other is no start anyone meant.
        _ => {
            eprintln!("industry-workshop: serve: --keys and --user belong together");
            return Err(ExitCode::from(78));
        }
    };
    let left: Vec<&'static str> = [
        settings::GITHUB_APP_KEY,
        settings::GITHUB_CLIENT_ID,
        settings::GITHUB_CLIENT_SECRET,
    ]
    .into_iter()
    .filter(|n| std::fs::symlink_metadata(s.secrets.join(n)).is_ok())
    .collect();
    let problems = serve_refusal(getuid().as_raw(), &left);
    if !problems.is_empty() {
        for p in problems {
            eprintln!("industry-workshop: {p}");
        }
        return Err(ExitCode::from(78));
    }
    // Read as root, before the drop: after it these files are not this
    // process's to read.
    let sign_in = read_sign_in(keys);
    let user = match User::from_name(name) {
        Ok(Some(u)) => u,
        Ok(None) => {
            eprintln!("industry-workshop: serve: no user {name:?}");
            return Err(ExitCode::from(78));
        }
        Err(e) => {
            eprintln!("industry-workshop: serve: {name:?}: {e}");
            return Err(ExitCode::from(78));
        }
    };
    // The user's own groups and none else: the container's user is made by
    // useradd with no extra group, so the cleared list is what initgroups
    // would have set. Then the identity, then a core dump that could carry
    // what was just read away.
    let drop = setgroups(&[])
        .and_then(|()| setgid(user.gid))
        .and_then(|()| setuid(user.uid))
        .and_then(|()| prctl::set_dumpable(false));
    if let Err(e) = drop {
        eprintln!("industry-workshop: serve: cannot become {name:?}: {e}");
        return Err(ExitCode::from(1));
    }
    // Prove the drop: not root now, and no longer able to be.
    if getuid() == ROOT || setuid(ROOT).is_ok() {
        eprintln!("industry-workshop: serve: still able to be root, so nothing was dropped");
        return Err(ExitCode::from(1));
    }
    Ok(Some(sign_in))
}

/// Why a `serve --keys` must not start, as sentences naming no value: the
/// three sign-in secrets are read as root and the process becomes the named
/// user before anything else runs, so a start that is not root cannot do
/// that, and a sign-in file still lying in `--secrets` means the move is
/// half-done.
/// Pure: the uid it is handed stands for the process's own.
fn serve_refusal(uid: u32, still_in_secrets: &[&'static str]) -> Vec<String> {
    let mut problems = Vec::new();
    if uid != 0 {
        problems.push(
            "serve --keys must be started as root: it reads the sign-in folder, then becomes the user"
                .to_owned(),
        );
    }
    for name in still_in_secrets {
        problems.push(format!(
            "{name}: still in --secrets; industry workshop create moves it into --keys"
        ));
    }
    problems
}

/// The first of SIGTERM and SIGINT, by name. A signal that cannot be
/// watched never comes.
async fn stop_signal() -> &'static str {
    use tokio::signal::unix::{SignalKind, signal};
    let wait = |kind| async move {
        match signal(kind) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(e) => {
                eprintln!("industry-workshop: cannot watch for a signal: {e}");
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        () = wait(SignalKind::terminate()) => "SIGTERM",
        () = wait(SignalKind::interrupt()) => "SIGINT",
    }
}

#[cfg(test)]
mod tests {
    use super::serve_refusal;

    const THREE: [&str; 3] = [
        "INDUSTRY_GITHUB_APP_KEY",
        "INDUSTRY_GITHUB_CLIENT_ID",
        "INDUSTRY_GITHUB_CLIENT_SECRET",
    ];

    /// A root start whose --secrets holds none of the three reads the sign-in
    /// folder and becomes the user: nothing refuses it.
    #[test]
    fn a_root_start_with_the_sign_in_moved_is_not_refused() {
        assert!(serve_refusal(0, &[]).is_empty());
    }

    /// A start that is not root cannot read the root's folder and drop: it is
    /// refused with its sentence, whatever the folder holds.
    #[test]
    fn a_start_that_is_not_root_is_refused() {
        let why = serve_refusal(1000, &[]);
        assert_eq!(why.len(), 1, "{why:?}");
        assert!(why[0].contains("root"), "{why:?}");
    }

    /// A sign-in file still lying in the secrets stops the start; the
    /// sentence names the variable, never a value.
    #[test]
    fn a_sign_in_still_lying_in_the_secrets_is_refused() {
        let why = serve_refusal(0, &[THREE[1]]);
        assert_eq!(why.len(), 1, "{why:?}");
        assert!(why[0].contains(THREE[1]), "{why:?}");
        assert!(!why[0].contains("client-secret"), "{why:?}");
    }

    /// Both at once say both.
    #[test]
    fn both_problems_are_said() {
        let why = serve_refusal(1000, &THREE);
        assert_eq!(why.len(), 1 + THREE.len(), "{why:?}");
    }
}
