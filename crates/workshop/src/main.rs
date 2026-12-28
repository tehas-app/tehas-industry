//! `industry-workshop`: a millwright per factory, as a chat beside its queue,
//! and the landing page.
//!
//! `serve` reads the settings and the secrets, refuses to start with any
//! missing or malformed (78), then runs one pi per factory of `[workshop]`, the
//! watch, the queue's sync and the web server. `queue` is how millwright's
//! pi reads and moves a factory's queue: it asks the server on this machine,
//! on the socket for the agent's user (`queue_command`).

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use nix::sys::prctl;
use nix::unistd::{ROOT, getuid, setgid, setgroups, setuid};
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

mod agent;
mod fence;
mod queue_command;
mod read_keys;

use queue_command::LISTEN_ENV;
use tokio::task::JoinSet;
use workshop::ServedBy;

const USAGE: &str =
    "usage: industry-workshop serve --repo DIR --state DIR --secrets DIR [--pi PROGRAM] [--gate HOST]
                              [--relay URL] [--github-api URL] [--github-web URL]
                              [--keys DIR --user NAME] [--agent SOCKET] [--memory FILE]
       industry-workshop agent --factory NAME --pi PROGRAM --home DIR --scratch DIR --keys DIR
                               --shared DIR --memory FILE --refused ADDRESS
                               [--unreached OWNER/REPO]...
       industry-workshop fence --refused ADDRESS
       industry-workshop look --socket PATH
       industry-workshop queue <factory> [<move json>]
       industry-workshop read-keys list|clear --folder DIR <factory>
       industry-workshop read-keys factories --folder DIR
       industry-workshop read-keys show|holds|put|remove --folder DIR <file>
       industry-workshop relay --listen ADDRESS --gateway URL --key-file FILE
       industry-workshop -c COMMAND
  serve   run a millwright per factory of [workshop], and the web server
          of the chat and the landing page
          --repo     the settings repository
          --state    where the workshop keeps the chat's lines and transcripts
          --secrets  the secrets as files of mode 600, each named by its
                     variable: INDUSTRY_ADAPTER_APP_KEY (the app's key),
                     each factory's MCP key, INDUSTRY_WORKSHOP_GATE_KEY, each sender's
                     INDUSTRY_WORKSHOP_SENDER_<NAME>, and
                     INDUSTRY_ANNEX_OBEYA_KEY when [annex.obeya] is set. The gateway key must not be
                     here: pi could read it
          --keys     the sign-in as root's files of mode 600, in a folder of
                     mode 700: with it serve must start as root, reads the
                     adapter's app's key there, and becomes --user before
                     anything else runs; the app's key or its client ID still in
                     --secrets stops the start, as does a start that is not root
          --user     the user to become; belongs with --keys, and one without
                     the other stops the start
          --pi       pi's program (pi)
          --agent    the socket each pi is started on, as the user of its
                     factory's sessions, and never by serve itself. {mill} in it
                     stands for the factory's identifier
          --memory   the millwright's memory the landing page's activity is
                     read from ($HOME/.local/share/millwright/memory.db);
                     a link in its place is not followed
          --gate     the SSH host of industry's gate (gate)
          --relay    the relay's URL on this machine. Nothing reads it since
                     the assistant left the ticket's page in 2.3; pi has the
                     relay's address from its own models.json
          --github-api, --github-web  each a URL. They do nothing any more, and
                     may come out
  agent   one agent session of a factory, as its unit starts it on the
          factory's socket: reads one line, then runs pi on the same stream
          with its home, scratch and key in these folders, the skills and
          extensions of --shared linked in, and MW_MEMORY the --memory file. It
          starts no pi for another factory, and none where fence says no. It
          ends with 77 where it sees the processes of other users.
          --unreached   a repository of the factory's that this session has
                        no way to, which it says when it starts
  fence   whether the container's network fence holds for the user who asks
          --refused   an address the fence opens only the user's own ports of
  look    whether an agent that starts on the socket is kept from seeing the
          processes of other users: 0 it is, 77 it is not, 75 no agent answered
  queue   with no move, read the factory's queue: one line of JSON with
          order, view, next and paused, generatedAt, when the adapter was
          last read for it, and age, its seconds now (both null before the first
          read). With a move, make it, then print the same. It asks on
          the factory's socket in /run/industry, which answers the user of
          that factory's sessions alone; where there is no such socket, at INDUSTRY_WORKSHOP_LISTEN, which
          serve gives pi
  read-keys   one step in a folder of the user who asks with keys to the
          factories' read interface, for the host. put takes the key on
          standard input, and show alone prints one. It ends with 66 where
          the file is not there, 77 where it is not the user's own with
          mode 600, 65 where it does not hold the key of its name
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
struct Serve {
    repo: PathBuf,
    state: PathBuf,
    secrets: PathBuf,
    /// The root's folder of the sign-in files, for the root start of
    /// [`start_as_root`]; with it the process reads the App's key from
    /// there as root, becomes `user`, and runs everything else as that
    /// user. Without it serve reads the App's key from `secrets` itself,
    /// as the user it was started as.
    keys: Option<PathBuf>,
    user: Option<String>,
    pi: PathBuf,
    /// The socket pi is started on, as the user of its factory's sessions
    /// ([`of_mill`]).
    agent: Option<PathBuf>,
    /// The millwright's memory, where pi's verbs log their actions. Unset,
    /// the default under the workshop's own home.
    memory: Option<PathBuf>,
    gate: String,
    /// The `/tmp` that is measured, where the hidden `--tmp` gave another
    /// than the container's: a test's own, so its run does not depend on
    /// what the machine's holds. It stands in no help.
    tmp: Option<PathBuf>,
    /// The rows file the hidden `--adapter-rows` gave, when a test's host
    /// named one: the sites then open over that file and its folder. It is
    /// cut in `main` before the verb parses, and stands in no help.
    rows: Option<PathBuf>,
}

struct RelayArgs {
    listen: String,
    gateway: String,
    key_file: PathBuf,
}

enum Command {
    Serve(Serve),
    Agent(agent::Args),
    Fence(std::net::IpAddr),
    Look(PathBuf),
    ReadKeys(read_keys::Args),
    Relay(RelayArgs),
    Queue {
        factory: String,
        m: Option<queue::Move>,
    },
    Shell(String),
}

fn parse(args: &[String], rows: Option<PathBuf>) -> Result<Command, String> {
    match args {
        // As pi calls its shell: `-c` and the command, one argument.
        [flag, command] if flag == "-c" => Ok(Command::Shell(command.clone())),
        [verb, rest @ ..] if verb == "serve" => {
            let mut flags: BTreeMap<&str, &str> = BTreeMap::new();
            let mut it = rest.iter();
            while let Some(flag) = it.next() {
                let name = match flag.as_str() {
                    f @ ("--repo" | "--state" | "--secrets" | "--keys" | "--user" | "--pi"
                    | "--agent" | "--memory" | "--gate" | "--relay" | "--github-api"
                    | "--github-web" | "--tmp") => f,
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
            // The flag does nothing: it is taken so that a start that names it
            // still starts, and is held to its form.
            if let Some(api) = flags.get("--github-api")
                && !(api.starts_with("https://") || api.starts_with("http://"))
            {
                return Err(format!("--github-api {api:?} is not an http or https URL"));
            }
            // As the flag above.
            if let Some(web) = flags.get("--github-web")
                && !(web.starts_with("https://") || web.starts_with("http://"))
            {
                return Err(format!("--github-web {web:?} is not an http or https URL"));
            }
            // The assistant that asked through the relay is gone: the flag
            // stays so a unit of 2.2 that names it still starts, and is held
            // to its shape.
            if let Some(relay) = flags.get("--relay")
                && !relay_url(relay)
            {
                return Err(format!(
                    "--relay {relay:?} is not an http URL of a loopback address and port"
                ));
            }
            for line in gone_flag_notices(&flags) {
                eprintln!("industry-workshop: {line}");
            }
            Ok(Command::Serve(Serve {
                repo: need("--repo")?,
                state: need("--state")?,
                secrets: need("--secrets")?,
                keys: flags.get("--keys").map(|k| PathBuf::from(*k)),
                user: flags.get("--user").map(|u| (*u).to_owned()),
                pi: flags.get("--pi").map_or_else(|| "pi".into(), PathBuf::from),
                agent: flags.get("--agent").map(PathBuf::from),
                memory: flags.get("--memory").map(PathBuf::from),
                gate: flags.get("--gate").map_or("gate", |g| g).to_owned(),
                tmp: flags.get("--tmp").map(PathBuf::from),
                rows,
            }))
        }
        [verb, rest @ ..] if verb == "agent" => agent::parse(rest).map(Command::Agent),
        [verb, rest @ ..] if verb == "fence" => fence::parse(rest).map(Command::Fence),
        [verb, rest @ ..] if verb == "look" => agent::parse_look(rest).map(Command::Look),
        [verb, rest @ ..] if verb == "read-keys" => read_keys::parse(rest).map(Command::ReadKeys),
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
    // The test host names the rows file with the hidden argument; the seam's
    // cutter takes it out before any verb parses its arguments, and twice
    // or without a value stops the start here, before anything opens.
    let (args, rows) = match port_site::sites::adapter_rows(std::env::args().skip(1)) {
        Ok(got) => got,
        Err(why) => {
            eprintln!("industry-workshop: {why}");
            return ExitCode::from(64);
        }
    };
    let command = match parse(&args, rows) {
        Ok(c) => c,
        Err(why) => {
            eprintln!("industry-workshop: {why}");
            return ExitCode::from(64);
        }
    };
    match command {
        Command::Queue { factory, m } => {
            run(|| async { ExitCode::from(queue_command::command(&factory, m).await) })
        }
        Command::Serve(s) => {
            // First of all, while no program was started that could inherit
            // a descriptor systemd handed over.
            let mills = workshop::mill_sockets();
            // A socket's name is its user's too.
            let mills: Vec<_> = mills.iter().map(|m| (m.as_str(), m.as_str())).collect();
            let sockets =
                workshop::sockets_to_serve(workshop::PROGRAM_USER, &mills, s.user.as_deref());
            let (served_by, sockets) = match sockets {
                Ok(got) => got,
                Err(why) => {
                    eprintln!("industry-workshop: {why}");
                    return ExitCode::from(78);
                }
            };
            // The drop happens here, before the runtime and every thread of
            // it exist: the sign-in is read as root before it, and nothing
            // that runs after it runs as root.
            let handed = match start_as_root(&s) {
                Ok(h) => h,
                Err(code) => return code,
            };
            serve_to_the_end(serve(s, handed, served_by, sockets))
        }
        Command::Agent(a) => ExitCode::from(agent::command(a)),
        Command::Fence(refused) => ExitCode::from(fence::command(refused)),
        Command::ReadKeys(args) => ExitCode::from(read_keys::command(&args)),
        Command::Look(at) => ExitCode::from(agent::look(&at)),
        Command::Relay(r) => run(|| relay_command(r)),
        Command::Shell(c) => ExitCode::from(workshop_sessions::run(&c)),
    }
}

/// `path` for `factory`: `{mill}` in it stands for the factory's identifier.
fn of_mill(path: &Path, factory: &str) -> PathBuf {
    let id = port_site::sites::mill_id(factory);
    PathBuf::from(path.to_string_lossy().replace("{mill}", &id))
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

/// How long the end of `serve` waits for work already begun, such as a pass to
/// the code host, once every pi is down. A pi may take its grace twice, where the
/// stop comes as its shift ends. With that it stays under the `TimeoutStopSec`
/// of the unit, so the program says what it left before systemd kills it.
const END_LIMIT: std::time::Duration = std::time::Duration::from_secs(75);

/// `serving` on a runtime of its own, whose end waits [`END_LIMIT`] at most.
fn serve_to_the_end(serving: impl std::future::Future<Output = ExitCode>) -> ExitCode {
    match tokio::runtime::Runtime::new() {
        Ok(rt) => {
            let code = rt.block_on(serving);
            if let Some(left) = end_within(rt, END_LIMIT) {
                eprintln!("industry-workshop: {left}");
            }
            code
        }
        Err(e) => {
            eprintln!("industry-workshop: the runtime: {e}");
            ExitCode::from(1)
        }
    }
}

/// Ends `rt`, waiting `limit` at most for the blocking work already begun.
/// Some: it was not done by then, and what is known of it.
fn end_within(rt: tokio::runtime::Runtime, limit: std::time::Duration) -> Option<String> {
    let from = std::time::Instant::now();
    rt.shutdown_timeout(limit);
    if from.elapsed() < limit {
        return None;
    }
    let passes = port_site::pass::under_way();
    let what = if passes.is_empty() {
        "no pass on record among it".to_owned()
    } else {
        format!("these passes among it: {}", passes.join(", "))
    };
    Some(format!(
        "ended after {} seconds with work unfinished, {what}",
        limit.as_secs()
    ))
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
    /// The name the gate's `factory` requests are asked for, checked in
    /// `ready` where it is read.
    project: String,
    tickets: settings::Tickets,
    milestones: settings::Milestones,
    /// The login of the factory's own app, when it has one: its pull
    /// requests and comments are that app's, not industry's.
    own_login: Option<String>,
}

/// The numeric id of the App's bot account and its login, read with
/// `Identity::me` on `home`'s site (`port_site::pass::bot_id`): the id is
/// what the workshop gives every row's host, so the factory's own account
/// is told by GitHub's type and that id, never by a login; the login is
/// what pi is told as the App's own word.
async fn bot_id(
    sites: &workshop_sync::SiteOf,
    home: Option<&str>,
) -> Result<(u64, String), String> {
    let home = home.ok_or_else(|| "no factory to ask on".to_owned())?;
    let site = sites(home)?;
    port_site::pass::bot_id(&site, port_site::callers::WORKSHOP_TOKENS)
        .await
        .map_err(|o| workshop_sync::open_work::outcome_says("its read", &o))
}

/// Everything serve needs, read and checked before anything starts.
struct Ready {
    workshop: settings::Workshop,
    /// Where Caddy's calls come from, the bridge's own address, or why the
    /// settings do not say it.
    asked_from: Result<Ipv4Addr, String>,
    known: Known,
    chatless: Vec<web::Chatless>,
    factories: Vec<ReadyFactory>,
    shift: Shift,
    gate: Gate,
    scrub: redact::Known,
    sites: auth::Sites,
    /// The host's bridge, whose address its Caddy answers on, and the word
    /// that Caddy sends, where `workshop create` gave one.
    proxy: Option<(Ipv4Addr, redact::Secret)>,
    /// The client id the sign-in's authorize link names. Not a secret;
    /// the secret of the pair is the gateway's to hold.
    client_id: String,
    obeya: Option<workshop_sync::obeya::ObeyaAccess>,
    /// Whether the settings register the Obeya annex: only then do they
    /// give the workshop a row for `workshop::report::REPO`
    /// (`settings::view::reach`), where debug reports are filed.
    obeya_annex: bool,
    /// The door's key table for the annex routes (#2261), read at boot.
    annex_keys: workshop_sync::obeya::AnnexKeys,
    /// The annexes beside Obeya whose door is open, by name.
    annexes: BTreeMap<String, workshop::AnnexAccess>,
    /// The other annexes' doors that stay shut, for `industry status`.
    shut: wire::ShutDoors,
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

/// The settings pull's folder under the state, as
/// `industry-workshop-pull.service` names it.
const PULL_ADAPTER: &str = "pull-adapter";

/// The remote the settings clone at `repo` was cloned from, as `git remote
/// get-url origin` prints it. The project it names is the sites' to read
/// (`workshop_sync::open_work::project_of_origin_kept`).
fn settings_origin(repo: &Path) -> Result<String, String> {
    let dir = repo.to_string_lossy();
    let words = argv_owners::git_argv(&["-C", &dir, "remote", "get-url", "origin"]);
    let out = bounded::program(words[0])
        .args(&words[1..])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!("{}: no origin", repo.display()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn ready(s: &Serve, sign_in: SignIn) -> Result<Ready, Vec<String>> {
    let settings = settings::load(&s.repo).map_err(|p| p.0)?;
    for note in &settings.notes {
        eprintln!("industry-workshop: {note}");
    }
    let Some(workshop) = settings.workshop.clone() else {
        return Err(vec!["industry.toml: no [workshop]".to_owned()]);
    };
    let mut problems = Vec::new();
    // The App's reads are cut, so nothing mints with the ID; the setting
    // is still read, and a start that lost it stops here as it did.
    let _app_id = settings::app_id(&settings).unwrap_or_else(|e| {
        problems.push(e);
        0
    });
    let scrub = redact::Known::default();
    let secret = |name: &str, problems: &mut Vec<String>| {
        kept(&scrub, workshop::secret(&s.secrets.join(name)), problems)
    };
    // The App's key is handed, not read here: as root from the keys
    // folder before the drop, or as the user from the secrets folder.
    // It is read for the redaction and the start's own check; nothing
    // mints with it until the credential port returns it (I-P15b,
    // I-P17b, I-P18b).
    let _ = kept(&scrub, sign_in.app_key, &mut problems);
    // The client id the sign-in's link names: no secret, but a start
    // that lost it can send no one to GitHub, so it stops here too.
    let client_id = kept(&scrub, sign_in.client_id, &mut problems);
    if workshop.url.is_none() {
        problems.push(
            "industry.toml: [workshop] url is needed: the landing page and the chats answer under it"
                .to_owned(),
        );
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
    // Absent where industry writes no Caddyfile: people are then not told
    // apart by address.
    let word = settings::bridge::CALLER_WORD;
    let word = std::fs::symlink_metadata(s.secrets.join(word))
        .is_ok()
        .then(|| secret(word, &mut problems))
        .flatten();
    let proxy = settings::bridge::bridge(&settings)
        .ok()
        .and_then(|(ip, _)| Some((ip, redact::Secret::new(word?))));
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
    // Every other annex's door (#3225): one with no key of its own stays
    // shut, and the workshop starts all the same.
    let (doors, annex_keys) =
        workshop::annex_doors(&settings, &s.secrets, annex_key.as_deref(), annex_keys);
    for v in &doors.read {
        scrub.add(v.expose());
    }
    for (name, why) in &doors.shut {
        eprintln!("industry-workshop: annex {name}'s door stays shut: {why}");
    }
    let listen = workshop::loopback(workshop.listen).to_string();

    let mut known = Known {
        factories: settings.factories.keys().cloned().collect(),
        repos: BTreeMap::new(),
        endpoints: settings::view::endpoints(&settings),
    };
    // The factories without a chat, whose pages answer their labellers.
    let others = settings.factories.iter();
    let chatless = others
        .filter(|(name, _)| !workshop.factories.contains(name))
        .map(|(name, f)| web::Chatless {
            setup: workshop_sync::ticket_chat::Setup {
                factory: name.clone(),
                repo: String::new(),
                tickets: settings.tickets(name),
                markers: Default::default(),
                machine: Default::default(),
            },
            instance: f.dir.join("instance.env"),
        })
        .collect();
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
                allowed: c.markers.clone(),
            });
        }
        let mcp_key_name = settings::mcp_key_env(name);
        let Some(mcp_key) = secret(&mcp_key_name, &mut problems) else {
            continue;
        };
        let reach = Reach {
            mcp_url: c.mcp_url.clone(),
            mcp_key_file: s.secrets.join(&mcp_key_name),
            repo: c.repo.clone(),
            backlog: c.backlog.clone(),
            components: c.components.clone(),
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
            // pi's own unit names its shell in its own settings.
            shell: shell.clone().filter(|_| s.agent.is_none()),
            pass_max_age: Some(fresh_for),
            agent: s
                .agent
                .as_ref()
                .map(|socket| workshop_sessions::AgentLaunch {
                    socket: of_mill(socket, name),
                    model: workshop.model.clone(),
                }),
            logins: Default::default(),
        };
        factories.push(ReadyFactory {
            c,
            spec,
            schedule,
            mcp_key: redact::Secret::new(mcp_key),
            project,
            tickets: settings.tickets(name),
            milestones: settings.milestones(name),
            own_login: f.app.as_ref().map(settings::FactoryAdapter::login),
        });
    }
    if !problems.is_empty() {
        return Err(problems);
    }
    let gate = Gate::ssh(&s.secrets.join(GATE_KEY), &s.gate);
    let shift = workshop_sessions::millwright(workshop.shift_hours, workshop.shift_context_tokens);
    let sites = auth::Sites {
        origin: workshop.url.clone().unwrap_or_default(),
    };
    Ok(Ready {
        asked_from: settings::bridge::bridge(&settings).map(|(at, _)| at),
        senders,
        milestones,
        sites,
        proxy,
        client_id: client_id.unwrap_or_default(),
        obeya,
        obeya_annex: settings::view::annex::registered(&settings, settings::view::annex::NAME)
            .is_some(),
        annex_keys,
        annexes: doors.access,
        shut: doors.shut,
        view_list_annexes: web::ViewListAnnexes::of(&settings, &s.repo),
        shift,
        workshop,
        known,
        chatless,
        factories,
        gate,
        scrub,
        lines,
        passed,
    })
}

/// Answers the Interface's program, the agent, and the annexes with the
/// senders from now on, each where systemd handed its socket over; else
/// nothing asks there. The last come from `bridge`, where there is one. Each
/// is answered for ever: one that ends gives its reason to
/// [`a_socket_ended`].
fn answer_sockets(
    app: &Arc<App>,
    sockets: workshop::HandedSockets,
    listen: SocketAddr,
    bridge: Option<Ipv4Addr>,
) -> JoinSet<String> {
    let why = |socket: &str, ended: std::io::Result<()>| match ended {
        Ok(()) => format!("{socket} is answered no more"),
        Err(e) => format!("{socket}: {e}"),
    };
    let mut answering = JoinSet::new();
    if let Some(program) = sockets.program {
        let app = Arc::clone(app);
        answering.spawn(async move {
            let handles = workshop::handles_of(app.people());
            let ended = workshop::serve_program(app, program, listen, handles).await;
            why("the program's socket", ended)
        });
    }
    for mill in sockets.mills {
        let serving = workshop::serve_mill(Arc::clone(app), mill);
        answering.spawn(async move { why("the queue's socket", serving.await) });
    }
    if let Some(annex) = sockets.annex {
        let serving = workshop::serve_annexes(Arc::clone(app), annex, bridge);
        answering.spawn(async move { why("the annexes' port", serving.await) });
    }
    answering
}

/// Waits until one of the sockets is answered no more, and says why; with
/// none, waits for ever.
async fn a_socket_ended(answering: &mut JoinSet<String>) -> String {
    match answering.join_next().await {
        Some(Ok(why)) => why,
        Some(Err(e)) => format!("a socket is answered no more: {e}"),
        None => std::future::pending().await,
    }
}

/// Whose tokens the sites are lent: of the people signed in on the web and of
/// those of the program, whose ended sign-ins are freed from now on.
fn people_of(app: &Arc<App>, auth: &Arc<auth::Auth>) -> Arc<dyn tehas_adapter_api::site::Lender> {
    tokio::spawn(Arc::clone(app).keep_people());
    web::people_lender(Arc::clone(auth), app.people())
}

/// The listener on the people's address `at`, or none where the Interface's
/// program has it: then the workshop does not touch it.
async fn people_s_listener(
    by: ServedBy,
    at: SocketAddr,
) -> std::io::Result<Option<tokio::net::TcpListener>> {
    match by {
        ServedBy::Workshop => tokio::net::TcpListener::bind(at).await.map(Some),
        ServedBy::Program => Ok(None),
    }
}

/// Answers people on `listener` for ever; with none, waits for ever.
async fn answer_people(app: Arc<App>, listener: Option<tokio::net::TcpListener>) {
    match listener {
        Some(listener) => app.serve(listener).await,
        None => std::future::pending().await,
    }
}

async fn serve(
    s: Serve,
    handed: Option<SignIn>,
    served_by: ServedBy,
    sockets: workshop::HandedSockets,
) -> ExitCode {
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
    let listener = match people_s_listener(served_by, r.workshop.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("industry-workshop: listen {}: {e}", r.workshop.listen);
            return ExitCode::from(1);
        }
    };
    // Every site of the workshop comes from the seam: the rows file names
    // the repositories a host stands for, and each site's passes go on that
    // host's sockets (DS2). The rows not reading stops the start before
    // anything runs, as any missing setting does (fail closed).
    let opened = match &s.rows {
        Some(rows) => port_site::sites::Sites::at(rows, rows.parent().unwrap_or(Path::new("."))),
        None => port_site::sites::Sites::open(),
    };
    let sites = match opened {
        Ok(sites) => sites,
        Err(why) => {
            eprintln!("industry-workshop: {why}");
            return ExitCode::from(78);
        }
    };
    let sites_of: workshop_sync::SiteOf = {
        let sites = sites.clone();
        Arc::new(move |repo: &str| sites.site(repo))
    };
    // The App's bot account by its numeric id, read once and given to
    // every site, so the factory's own account is told by GitHub's type
    // and that id, never by a login. Not read, no account is ours
    // (fail closed): the queues' sites ask again at the start of each sync
    // until one reads it and gives it to every site (`open_work::ask_me`).
    // Its login goes with it, to each place that holds `login`.
    let login = workshop_sessions::AppLogin::default();
    let hand = {
        let (sites, login) = (sites.clone(), login.clone());
        move |id: u64, read: &str| {
            sites.bot(id);
            login.learn(read);
        }
    };
    // One flag for every queue: once one sync reads the App's account, no
    // other queue asks again, since every site of a row answers from the
    // same host.
    let home = r.factories.first().map(|f| f.c.repo.as_str());
    let me = match bot_id(&sites_of, home).await {
        Ok((id, read)) => {
            hand(id, &read);
            workshop_sync::open_work::Me::known()
        }
        Err(e) => {
            eprintln!(
                "industry-workshop: the adapter's app's bot account could not be read, so no account counts as the adapter's app's until a sync reads it: {e}"
            );
            workshop_sync::open_work::Me::unread(hand)
        }
    };
    // Each queue reads and writes through the seam's site of its
    // repository. The seam keeps no reads, so a sync asks its own.
    let mut queues = BTreeMap::new();
    for f in &r.factories {
        match sites_of(&f.c.repo) {
            Ok(site) => {
                queues.insert(
                    f.c.repo.clone(),
                    workshop_sync::open_work::QueueSite {
                        site,
                        // Not read at the start: each sync asks again
                        // until one reads it, quietly, and says it once read.
                        me: me.clone(),
                        holders: Default::default(),
                    },
                );
            }
            Err(e) => {
                eprintln!("industry-workshop: {}: the queue's site: {e}", f.c.name);
                return ExitCode::from(78);
            }
        }
    }
    // The settings pull has a folder and a token of its own, which only
    // reads the settings repository. No other token is written to a file, and
    // pi is given none.
    // The project the settings clone's origin names is read by the rows'
    // sites, which name nothing while the adapter is not up yet, as on a
    // host's start: it is asked again apart from the start until one names
    // it, and the keeper starts then.
    match settings_origin(&s.repo) {
        Ok(origin) => {
            let rows = sites.repositories();
            let rows = rows.iter().filter_map(|row| sites.site(row).ok()).collect();
            let (clone, sites_of) = (s.repo.clone(), Arc::clone(&sites_of));
            let (held, dir, scrub) = (s.rows.clone(), s.state.join(PULL_ADAPTER), r.scrub.clone());
            tokio::spawn(async move {
                let waits = |why: &str| {
                    eprintln!(
                        "industry-workshop: the settings pull has no token until the adapter names the project: {}: {why}",
                        clone.display()
                    );
                };
                let every = workshop_sync::TOKEN_EVERY;
                match workshop_sync::open_work::project_of_origin_kept(rows, &origin, every, waits)
                    .await
                {
                    Ok(repo) => {
                        workshop_sync::keep_pull_token(sites_of, held, dir, scrub, repo, every)
                            .await;
                    }
                    Err(why) => eprintln!(
                        "industry-workshop: the settings pull gets no token: {}: {why}",
                        clone.display()
                    ),
                }
            });
        }
        Err(e) => eprintln!("industry-workshop: the settings pull gets no token: {e}"),
    }
    // The gate is asked for the status, the token use, the live stream and
    // each ticket's history: one handle, cloned for each loop that needs it.
    let gate = r.gate.clone();

    let (notify, _) = broadcast::channel(1024);
    let mut tabs: Vec<(String, Arc<dyn Sink>)> = Vec::new();
    let mut watched = Vec::new();
    let mut sessions = Vec::new();
    let mut machines = BTreeMap::new();
    // What pi gets of this process's environment, read once, here.
    let kept_env = workshop_sessions::KeptEnv::read(|k| std::env::var(k).ok());
    // The row the sign-in's code is traded on: the first factory's
    // repository, the same row the App's bot id was read from.
    let home = r.factories.first().map(|f| f.c.repo.clone());
    for ready in r.factories {
        let ReadyFactory {
            c,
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
        let factory = own_login
            .as_deref()
            .map_or_else(|| login.clone(), Into::into);
        spec.logins = [login.clone(), factory.clone()];
        machines.insert(
            c.name.clone(),
            workshop_sync::obeya::Machine {
                millwright: login.clone(),
                factory,
            },
        );
        // tehas counts a blocked marker from its allowed labellers and from
        // its millwright, TEHAS_MILLWRIGHT_LOGIN, and from nobody else. That
        // is industry's app either way: a factory with an app of its own is
        // given it as TEHAS_MILLWRIGHT_APP, which takes the place of the
        // factory's own login. So a marker the factory's own app wrote holds
        // nothing in tehas, and the queue does not count it either (#1195).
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
            factory: c.name.clone(),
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
            }),
            session,
        ));
    }
    // Each factory of [workshop] has a site of its own for its ticket pages.
    let page_sites: Vec<String> = tabs.iter().map(|(name, _)| name.clone()).collect();
    let app = App::new(Arc::clone(&store), notify, tabs);
    // A person signs in, and the code the sign-in carries is traded on the
    // credential host of the home row (I-P15b): the workshop asks no secret
    // of the sign-in and holds none, and the token of a signed-in person
    // lives in this process's memory alone.
    // The seam's sites lend persons from these sessions: a press asks its
    // host, the host asks the lender, and the lender answers with the
    // session's own token, for that pass alone.
    let auth = Arc::new(
        auth::Auth::new(r.sites)
            .with_factories(page_sites)
            .with_host_sites(r.workshop.url.is_some()),
    );
    sites.lend_people(people_of(&app, &auth));
    app.sign_in_with(auth);
    app.sign_in_via(r.client_id);
    if let Some((ip, word)) = r.proxy {
        app.behind(ip, word);
    }
    // Where industry has no row yet, the opener's refusal answers the one
    // plain sentence and nobody signs in (fail closed).
    app.credential_via(Arc::new(HomeCredentials {
        sites: sites.clone(),
        repo: home,
    }));
    app.senders_with(r.senders);
    // The annexes the list poll asks, and those whose view site is
    // served, for every annex of the registry, not only Obeya's (#2528):
    // the poll itself runs only with Obeya's access below.
    app.view_list_annexes(r.view_list_annexes);
    app.annex_keys_with(r.annex_keys);
    app.annexes_with(r.annexes);
    // Written at every start, with none shut too, so a reason that is no
    // more goes with the next start.
    let at = s.state.join(wire::SHUT_DOORS_FILE);
    let written = serde_json::to_vec(&r.shut)
        .map_err(|e| e.to_string())
        .and_then(|body| settings::write_atomic(&at, &body, 0o644).map_err(|e| e.to_string()));
    if let Err(e) = written {
        eprintln!("industry-workshop: {}: {e}", at.display());
    }
    if let Some(o) = r.obeya {
        app.obeya_with(o);
        app.view_lists_dir(s.state.clone());
        tokio::spawn(Arc::clone(&app).keep_fragments());
        tokio::spawn(Arc::clone(&app).keep_view_lists());
    }
    // Each factory's ticket pages read through tehas's ports, on the seam's
    // site of its repository. A person's press goes to that site as the
    // person, its host lending nothing the workshop does not lend (I-P15b).
    let mut ticket_sites = BTreeMap::new();
    for (w, _) in &watched {
        match sites_of(&w.repo) {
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
    // Obeya's debug output is filed in its repository, on the seam's site
    // of that repository, as the person who presses. The settings give the
    // workshop a row for it only when they register the Obeya annex, which
    // the guide makes optional. With the annex, that site missing is a fault
    // of the settings and stops the start (78). Without it, the workshop
    // keeps no report site and starts: a debug report pressed is refused
    // with words that say no Obeya is set up here (fail closed).
    if r.obeya_annex {
        match sites_of(workshop::report::REPO) {
            Ok(site) => app.keep_report_site(site),
            Err(e) => {
                eprintln!("industry-workshop: the debug report's site: {e}");
                return ExitCode::from(78);
            }
        }
    }
    let public_sites = ticket_sites.clone();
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
    );
    let floor = workshop_sync::GateFloor {
        gate: gate.clone(),
        projects: watched
            .iter()
            .map(|(w, _)| (w.name.clone(), w.project.clone()))
            .collect(),
    };
    app.keep_floor(Arc::new(floor), Arc::clone(gate.places()));
    app.keep_consoles(
        watched
            .iter()
            .map(|(w, _)| {
                let c: Arc<dyn workshop::Consoles> = Arc::clone(&w.mcp) as _;
                (w.name.clone(), c)
            })
            .collect(),
    );
    app.set_known(r.known);
    app.read_labellers(&r.chatless);
    tokio::spawn(Arc::clone(&app).keep_labellers(r.chatless));
    tokio::spawn(Arc::clone(&app).keep_public_words(public_sites));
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
            r.scrub.clone(),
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
            w,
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
        s.tmp
            .clone()
            .unwrap_or_else(|| workshop_sessions::MEMORY_TMP.into()),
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
    let memory = s.memory.clone().unwrap_or_else(|| {
        workshop_sync::memory_path(&PathBuf::from(std::env::var_os("HOME").unwrap_or_default()))
    });
    let memory_of = move |factory: &str| of_mill(&memory, factory);
    tokio::spawn(workshop_sync::keep_activity(Arc::clone(&app), memory_of));
    let bridge = r.asked_from.as_ref().ok().copied();
    if let Some(said) = root_alone(served_by, &r.asked_from) {
        eprintln!("industry-workshop: {said}");
    }
    let mut answering = answer_sockets(&app, sockets, r.workshop.listen, bridge);
    match served_by {
        ServedBy::Workshop => eprintln!("industry-workshop: listening on {}", r.workshop.listen),
        ServedBy::Program => eprintln!(
            "industry-workshop: answering the Interface's program, which has {}",
            r.workshop.listen
        ),
    }
    let shut_down = async {
        let stopping: Vec<_> = sessions
            .into_iter()
            .map(|s| tokio::spawn(async move { s.shutdown().await }))
            .collect();
        for s in stopping {
            let _ = s.await;
        }
    };
    until_the_end(
        answer_people(app, listener),
        stop_signal(),
        &mut answering,
        shut_down,
    )
    .await
}

/// What the log says where the annexes' port is served and has no bridge to be
/// asked from.
fn root_alone(by: ServedBy, asked_from: &Result<Ipv4Addr, String>) -> Option<String> {
    let why = asked_from.as_ref().err()?;
    let said = || format!("only root here may ask on the annexes' port: {why}");
    (by == ServedBy::Program).then(said)
}

/// Waits for the end of `people`, the people's address, of systemd's word to
/// `stop`, or of one of the sockets that are `answering`, and ends the sessions
/// by `shut_down`. The exit code: a failure where a socket was lost.
async fn until_the_end(
    people: impl Future<Output = ()>,
    stop: impl Future<Output = &'static str>,
    answering: &mut JoinSet<String>,
    shut_down: impl Future<Output = ()>,
) -> ExitCode {
    let (why, code) = tokio::select! {
        () = people => return ExitCode::SUCCESS,
        // systemd stops the service with SIGTERM.
        why = stop => (why.to_owned(), ExitCode::SUCCESS),
        // Whoever asks there would wait for ever, and with the program at the
        // people's address that is everybody: systemd starts it all again.
        why = a_socket_ended(answering) => (why, ExitCode::FAILURE),
    };
    // Each pi is stopped in order before the process ends: a pi whose reader
    // is gone dies on a write into a closed pipe, mid-action.
    eprintln!("industry-workshop: {why}: stopping each millwright");
    shut_down.await;
    code
}

/// What the workshop reads from the sign-in folder: the App's key, and
/// the client id the sign-in's link names. The client secret served the
/// gateway's exchange, a road that is gone; the sign-in's code is traded
/// on a credential host and needs no secret here (I-P15b, #2926).
/// `ready` takes this handed: read as root from the keys folder before
/// the drop, or from the secrets folder as the user.
struct SignIn {
    app_key: Result<String, String>,
    client_id: Result<String, String>,
}

/// Opens the credential port of the row industry calls home: the first
/// factory's repository. Each open is one connection to that row's
/// console socket, under the vetted entry; the workshop keeps nothing
/// between two. A row that never stood is refused in plain words, and
/// the sign-in answers its one plain sentence (fail closed).
struct HomeCredentials {
    sites: port_site::sites::Sites,
    repo: Option<String>,
}

/// How long a sign-in waits for the row's sockets: as long as a pass to the
/// code host does. A person asks again sooner than a host starts.
const SIGN_IN_OPEN: Duration = Duration::from_secs(5);

impl web::CredentialOpener for HomeCredentials {
    fn open(&self) -> Result<Box<dyn tehas_ports::Credentials>, String> {
        let Some(repo) = &self.repo else {
            return Err("no factory: the workshop has no home row to trade a code".to_owned());
        };
        let adapter = port_site::entry::adapter(
            port_site::entry::SHIPPED_LIST,
            port_site::entry::SHIPPED_PIN,
            port_site::entry::SHIPPED_WORLD,
        )?;
        Ok(Box::new(self.sites.credentials_for(
            repo,
            &adapter,
            SIGN_IN_OPEN,
        )?))
    }

    fn home_row(&self) -> web::HomeRow {
        match &self.repo {
            None => web::HomeRow::None,
            Some(repo) if self.sites.takes_calls(repo) => web::HomeRow::Takes,
            Some(_) => web::HomeRow::Starting,
        }
    }
}

/// The reads, from `dir` as the settings' writes name them.
fn read_sign_in(dir: &Path) -> SignIn {
    SignIn {
        // Both spellings of the key file, the new one first: the owner's
        // hand renames these, and the read works either way.
        app_key: settings::app_secret_file(dir, settings::AppSecret::Key),
        client_id: settings::app_secret_file(dir, settings::AppSecret::ClientId),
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
    // The sign-in secrets under either spelling of their owner-held pairs:
    // the owner's hand renames them, and no file of either spelling belongs
    // beside the user. The secret of the pair is not among them:
    // the workshop asks none and holds none (I-P15b).
    let mut names: Vec<&'static str> = Vec::new();
    for secret in [settings::AppSecret::Key, settings::AppSecret::ClientId] {
        names.extend(secret.names());
    }
    let left: Vec<&'static str> = names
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
    let user = match workshop::user_named(name) {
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
/// The notices a start says for the flags that do nothing any more: one line
/// per flag the start named, in the settings crate's words.
fn gone_flag_notices(flags: &BTreeMap<&str, &str>) -> Vec<String> {
    settings::GONE
        .iter()
        .filter(|(kind, name)| *kind == "flag" && flags.contains_key(*name))
        .filter_map(|(kind, name)| settings::gone_notice(kind, name))
        .collect()
}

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
    use super::{
        END_LIMIT, ServedBy, USAGE, a_socket_ended, answer_people, answer_sockets, end_within,
        gone_flag_notices, people_of, people_s_listener, root_alone, serve_refusal, until_the_end,
    };
    use std::collections::BTreeMap;
    use std::time::{Duration, Instant};

    /// The end waits for work already begun: work that is done in time is
    /// waited for and nothing is said, and work that is not is left at the
    /// limit, and said.
    #[test]
    fn the_end_waits_for_begun_work_up_to_its_limit_and_says_what_it_left() {
        let ended = |works: Duration, limit| {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let (began, begun) = std::sync::mpsc::channel();
            let (done, was_done) = std::sync::mpsc::channel();
            rt.spawn_blocking(move || {
                began.send(()).unwrap();
                std::thread::sleep(works);
                let _ = done.send(());
            });
            begun.recv().unwrap();
            let from = Instant::now();
            let said = end_within(rt, limit);
            (said, was_done.try_recv().is_ok(), from.elapsed())
        };
        let (said, done, _) = ended(Duration::from_millis(200), Duration::from_secs(60));
        assert_eq!((said, done), (None, true));
        let (said, done, took) = ended(Duration::from_secs(20), Duration::from_secs(1));
        assert_eq!(
            said.as_deref(),
            Some("ended after 1 seconds with work unfinished, no pass on record among it")
        );
        assert!(!done && took < Duration::from_secs(15), "{took:?}");
    }

    /// systemd gives the program longer than it takes to end by itself: twice
    /// the grace of a pi, which all have at once, and then the limit.
    #[test]
    fn the_unit_gives_the_end_more_time_than_it_takes() {
        let unit = include_str!("../../../deploy/workshop/industry-workshop.service");
        let given: u64 = unit
            .lines()
            .find_map(|l| l.strip_prefix("TimeoutStopSec="))
            .expect("the unit names its time to stop")
            .parse()
            .unwrap();
        let takes = 2 * workshop_sessions::STOP_GRACE_SECONDS + END_LIMIT.as_secs();
        assert!(given > takes, "{given} s given, {takes} s taken");
    }

    /// The home row takes a sign-in while its host holds the console socket. A
    /// workshop with no factory has no home row.
    #[test]
    fn the_home_row_is_looked_at_where_its_host_stands() {
        use workshop::web::{CredentialOpener as _, HomeRow};

        let dir = testing::TestDir::new("main-home-row");
        let rows = dir.path().join("rows.json");
        let row = r#"{"id": "1234abcd", "place": "host", "repository": "acme/web"}"#;
        std::fs::write(&rows, format!(r#"{{"api": 1, "rows": [{row}]}}"#)).unwrap();
        let sites = port_site::sites::Sites::at(&rows, dir.path()).unwrap();
        let of = |repo: Option<&str>| super::HomeCredentials {
            sites: sites.clone(),
            repo: repo.map(str::to_owned),
        };
        let home = of(Some("acme/web"));
        assert_eq!(home.home_row(), HomeRow::Starting);
        let sockets = dir.path().join("1234abcd/sock");
        std::fs::create_dir_all(&sockets).unwrap();
        let host = std::os::unix::net::UnixListener::bind(sockets.join("console.sock")).unwrap();
        assert_eq!(home.home_row(), HomeRow::Takes);
        assert_eq!(of(None).home_row(), HomeRow::None);
        drop(host);
        assert_eq!(home.home_row(), HomeRow::Starting);
    }

    /// That there is no bridge is said where the port is served, and not where
    /// the workshop has the people's address.
    #[test]
    fn root_alone_is_said_only_with_the_port() {
        let none = Err("no [gateway]".to_owned());
        let said = root_alone(ServedBy::Program, &none).unwrap();
        assert!(said.ends_with("may ask on the annexes' port: no [gateway]"));
        assert_eq!(root_alone(ServedBy::Workshop, &none), None);
        let bridge = Ok([192, 0, 2, 1].into());
        assert_eq!(root_alone(ServedBy::Program, &bridge), None);
    }

    /// A socket that was handed over is answered, each as its own. The whole
    /// program cannot show it here: it serves two users a test is not.
    #[tokio::test]
    async fn a_handed_socket_is_served() {
        use interface_inside::{Call, Error, Inside, PersonHandle};
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let dir = testing::TestDir::new("main-program");
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = workshop::web::App::new(std::sync::Arc::new(store), notify, Vec::new());
        let bind = |name| std::os::unix::net::UnixListener::bind(dir.path().join(name)).unwrap();
        let uid = nix::unistd::getuid().as_raw();
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = port.local_addr().unwrap();
        let sockets = workshop::HandedSockets {
            program: Some(workshop::ProgramSocket {
                listener: bind("ui.sock"),
                uid,
            }),
            mills: ["mill.sock", "second.sock"]
                .map(|name| workshop::MillSocket {
                    name: name.to_owned(),
                    listener: bind(name),
                    uid,
                })
                .into(),
            annex: Some(workshop::AnnexSocket { listener: port }),
        };
        let mut answering = answer_sockets(&app, sockets, ([127, 0, 0, 1], 1).into(), None);
        // Who asks from here is no root, which the port says before it reads.
        let mut stream = tokio::net::TcpStream::connect(at).await.unwrap();
        let mut got = String::new();
        let limit = std::time::Duration::from_secs(10);
        let end = tokio::time::timeout(limit, stream.read_to_string(&mut got));
        end.await.expect("an answer").unwrap();
        assert!(got.starts_with("HTTP/1.1 403 "), "{got}");
        // No factory is here, which the queue's socket says in its own words.
        for (name, path, says) in [
            ("ui.sock", "/v1/known", "HTTP/1.1 200 "),
            ("mill.sock", "/v1/f/x/queue", "nothing here by that name"),
            ("second.sock", "/v1/f/x/queue", "nothing here by that name"),
        ] {
            let mut stream = tokio::net::UnixStream::connect(dir.path().join(name)).await;
            let stream = stream.as_mut().unwrap();
            let ask = format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
            stream.write_all(ask.as_bytes()).await.unwrap();
            let mut got = String::new();
            let limit = std::time::Duration::from_secs(10);
            let end = tokio::time::timeout(limit, stream.read_to_string(&mut got));
            end.await.expect("an answer").unwrap();
            assert!(got.contains(says), "{name}: {got}");
        }

        // A handle of the App's own people names its person.
        let inside = Inside::new(dir.path().join("ui.sock"));
        let (people, now) = (app.people(), workshop::Moment::now());
        let handle = people.open(a_person(now.wall + 3600), now).unwrap();
        let call = Call::none().person(PersonHandle::new(handle.expose()));
        inside.factories(&call).await.expect("an answer");
        people.end(handle.expose());
        let got = inside.factories(&call).await;
        assert!(matches!(got, Err(Error::SignedOut { .. })));
        assert!(answering.try_join_next().is_none(), "a socket ended");
    }

    /// The workshop runs on while its sockets are answered. When one is lost it
    /// stops its sessions and ends with 1, and a stop that systemd asks for ends
    /// it with 0 in the same order.
    #[tokio::test]
    async fn a_lost_socket_ends_the_workshop_with_1_after_its_sessions() {
        use std::process::ExitCode;
        use std::time::Duration;

        for (lost, told, code) in [
            (true, false, Some(ExitCode::FAILURE)),
            (false, true, Some(ExitCode::SUCCESS)),
            (false, false, None),
        ] {
            let mut answering = tokio::task::JoinSet::new();
            answering.spawn(async move {
                if !lost {
                    std::future::pending::<()>().await;
                }
                "the queue's socket is answered no more".to_owned()
            });
            let stop = async {
                if !told {
                    std::future::pending::<()>().await;
                }
                "SIGTERM"
            };
            let sessions_stopped = std::cell::Cell::new(false);
            let shut_down = async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                sessions_stopped.set(true);
            };
            let end = until_the_end(std::future::pending(), stop, &mut answering, shut_down);
            let limit = Duration::from_millis(if code.is_some() { 10_000 } else { 200 });
            let ended = tokio::time::timeout(limit, end).await;
            assert_eq!(ended.ok(), code, "lost {lost}, told {told}");
            assert_eq!(sessions_stopped.get(), code.is_some());
        }
    }

    /// A socket that cannot be answered is said, and which: a file stands in
    /// for one here. With none handed over nothing ends.
    #[tokio::test]
    async fn a_socket_that_is_answered_no_more_is_said() {
        let dir = testing::TestDir::new("main-socket-ends");
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = workshop::web::App::new(std::sync::Arc::new(store), notify, Vec::new());
        let file = || {
            let file = std::fs::File::create(dir.path().join("no-socket")).unwrap();
            std::os::fd::OwnedFd::from(file)
        };
        let at = ([127, 0, 0, 1], 1).into();
        let program = workshop::HandedSockets {
            program: Some(workshop::ProgramSocket {
                listener: file().into(),
                uid: 1,
            }),
            mills: Vec::new(),
            annex: None,
        };
        let mill = workshop::HandedSockets {
            program: None,
            mills: vec![workshop::MillSocket {
                name: workshop::mill_socket("acme-web"),
                listener: file().into(),
                uid: 1,
            }],
            annex: None,
        };
        let annex = workshop::HandedSockets {
            annex: Some(workshop::AnnexSocket {
                listener: file().into(),
            }),
            ..Default::default()
        };
        let limit = std::time::Duration::from_secs(10);
        for (sockets, says) in [
            (program, "the program's socket: "),
            (mill, "the queue's socket: "),
            (annex, "the annexes' port: "),
        ] {
            let mut answering = answer_sockets(&app, sockets, at, None);
            let why = tokio::time::timeout(limit, a_socket_ended(&mut answering)).await;
            let why = why.expect("it goes on with nobody answering");
            assert!(why.starts_with(says), "{why}");
        }

        let mut none = answer_sockets(&app, workshop::HandedSockets::default(), at, None);
        let limit = std::time::Duration::from_millis(200);
        let ended = tokio::time::timeout(limit, a_socket_ended(&mut none)).await;
        assert!(ended.is_err(), "{ended:?}");
    }

    /// Handed no socket the workshop has the people's address and answers
    /// there. Where the program has it the workshop leaves it alone, taken or
    /// not, and goes on running.
    #[tokio::test]
    async fn the_workshop_leaves_the_people_s_address_to_the_program() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

        let dir = testing::TestDir::new("main-address");
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = workshop::web::App::new(std::sync::Arc::new(store), notify, Vec::new());
        let any = ([127, 0, 0, 1], 0).into();

        let own = people_s_listener(ServedBy::Workshop, any).await.unwrap();
        let own = own.expect("a listener");
        let at = own.local_addr().unwrap();
        tokio::spawn(answer_people(std::sync::Arc::clone(&app), Some(own)));
        let mut stream = tokio::net::TcpStream::connect(at).await.unwrap();
        let ask = b"GET /health HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n";
        stream.write_all(ask).await.unwrap();
        let mut got = String::new();
        let limit = std::time::Duration::from_secs(10);
        let end = tokio::time::timeout(limit, stream.read_to_string(&mut got));
        end.await.expect("an answer").unwrap();
        assert!(got.starts_with("HTTP/1.1 "), "{got}");

        // The address is taken now. A workshop that is to have it says so,
        // and one with the program does not ask for it.
        assert!(people_s_listener(ServedBy::Workshop, at).await.is_err());
        let none = people_s_listener(ServedBy::Program, at).await.unwrap();
        assert!(none.is_none());
        let limit = std::time::Duration::from_millis(200);
        let ended = tokio::time::timeout(limit, answer_people(app, none)).await;
        assert!(ended.is_err(), "it ended with nobody to answer");
    }

    fn a_person(ends: i64) -> workshop_auth::Person {
        let (login, account) = ("person-1".to_owned(), "7".to_owned());
        workshop_auth::Person::signed_in(login, account, "made-up".to_owned(), ends)
    }

    /// The sites are lent the tokens of the App's own people, and what a
    /// sign-in past its time holds is freed within a minute.
    #[tokio::test(start_paused = true)]
    async fn the_app_s_people_are_lent_from_and_swept() {
        let dir = testing::TestDir::new("main-people");
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = workshop::web::App::new(std::sync::Arc::new(store), notify, Vec::new());
        let origin = "https://industry.example.org".to_owned();
        let auth = workshop_auth::Auth::new(workshop_auth::Sites { origin });
        let lender = people_of(&app, &std::sync::Arc::new(auth));

        let (people, now) = (app.people(), workshop::Moment::now());
        let lives = a_person(now.wall + 3600);
        let key = tehas_ports::PersonKey::new(lives.key().to_owned());
        people.open(lives, now).unwrap();
        assert!(lender.person(&key).is_some());

        // Signed in two hours ago, with a token that ended an hour ago.
        let before = workshop::Moment {
            wall: now.wall - 7200,
            ..now
        };
        people.open(a_person(now.wall - 3600), before).unwrap();
        assert_eq!(people.count(), 2);
        tokio::time::sleep(std::time::Duration::from_secs(61)).await;
        assert_eq!(people.count(), 1);
        assert!(lender.person(&key).is_some());
    }

    /// A start that names a flag that does nothing any more says so, one line
    /// for each such flag. A start that names neither says nothing.
    #[test]
    fn a_start_that_names_the_gone_flags_says_each_once() {
        let mut flags = BTreeMap::new();
        assert!(gone_flag_notices(&flags).is_empty(), "no flag, no line");
        flags.insert("--github-api", "https://api.github.com");
        assert_eq!(
            gone_flag_notices(&flags),
            ["flag `--github-api` does nothing any more, and may come out"]
        );
        flags.insert("--github-web", "https://github.com");
        assert_eq!(gone_flag_notices(&flags).len(), 2, "one line per flag");
    }

    /// The help a person reads names each secret by its new name alone, and
    /// says of the two flags that they do nothing, with no word beside that.
    #[test]
    fn the_help_names_the_new_key_and_gives_the_gone_flags_no_end() {
        for (old, _) in settings::APP_SECRET_PAIRS {
            assert!(!USAGE.contains(old), "the help names {old}");
        }
        let words = USAGE.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains("INDUSTRY_ADAPTER_APP_KEY (the app's key)"));
        let (before, rest) = words
            .split_once(" --github-api, --github-web ")
            .expect("the help names the two flags together");
        assert!(
            rest.starts_with(
                "each a URL. They do nothing any more, and may come out agent one agent session"
            ),
            "{rest}"
        );
        // Beside it the two stand in the first lines alone.
        assert_eq!(before.matches("--github-").count(), 2);
        assert!(!rest.contains("--github-"));
    }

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
