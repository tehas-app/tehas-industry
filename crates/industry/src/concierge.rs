//! `industry concierge create` and `status` (spec `2026-10-30-concierge.md`,
//! "The service" and "Settings"): the Incus system container `concierge` that
//! runs `industry-concierge`, for visitors nobody knows.
//!
//! Everything that can be refused is refused first, with nothing run: the
//! settings and secrets, a managed factory's tehas without the features this
//! needs, a repository a stranger cannot see. Then, as the steps of `chat
//! create` are:
//!
//! 1. [`container_steps`]: the container, one CPU and 512 MiB, port isolated,
//!    no nesting, its user and directories. No package goes in: the program
//!    is static and holds SQLite and its trusted roots itself.
//! 2. [`steps`], unless the container says it has applied exactly them (a
//!    digest): the secrets, the config, the program, the unit, a restart, and
//!    the service's own answer on its port.
//! 3. The label on each repository when `[concierge]` has an App.
//! 4. [`panel_steps`], on every run: setting a panel is safe to repeat, and a
//!    factory made again has lost it.
//!
//! The digest is removed first and written last of all, so a run that stopped
//! halfway does its work again, whatever the settings say by then. Every secret reaches the container on a command's standard
//! input, never on its command line (AGENTS.md rule 5). A factory is reached
//! only by `tehas` commands as its user (rule 1).

use std::path::Path;

use serde_json::json;
use settings::Settings;
use settings::envfile::value_of;
use sha2::{Digest, Sha256};

use crate::chat::{
    PUT_SH, Put, SHIPPED, Stop, asked, dir_in, exec_in, incus, isolated_steps, push_program,
    put_in, strings, unless, word,
};
use crate::create::{self, Ids, Machine, Runner, Step, as_user, run_steps};
use crate::host::layout::Layout;
use crate::host::units::concierge_units;

/// The container, and the user that runs the service in it.
pub const CONTAINER: &str = "concierge";
pub const USER: &str = "concierge";
/// The service's state: its store and `config.json`.
pub const STATE: &str = "/var/lib/industry-concierge";
/// The secrets, as files of mode 600 named by their variables.
pub const SECRETS: &str = "/var/lib/industry-concierge/secrets";
/// The digest of what the last run wrote, last of all. It is root's, so it
/// stays out of the state, which is the service's user's own.
const APPLIED: &str = "/var/lib/industry-concierge.applied";
/// The program pushed in from the host.
pub const PROGRAM: &str = "industry-concierge";
/// Seconds the service has to answer after a restart. It answers within one
/// when it is well, and systemd starts a refused one again only after
/// `RestartSec`, so this ends with no answer from it.
const ANSWER_WAIT: &str = "30";
/// What a managed factory's `tehas api --json` must list.
pub const FEATURES: [&str; 2] = ["panels", "mcp-dashboard-keys"];

const API: &str = "https://api.github.com";
const ACCEPT: &str = "Accept: application/vnd.github+json";
/// GitHub refuses a request with no `User-Agent`.
const USER_AGENT: &str = "User-Agent: industry-concierge";

/// What the container gets, all of it read and checked before the first
/// step. It holds the secrets, so it has no `Debug`.
pub struct ConciergeMachine<'a> {
    pub image: &'a str,
    /// The host's programs.
    pub bin: &'a Path,
    /// The files, in the order they are written.
    pub puts: Vec<Put>,
}

/// The container, its user and its directories. Its user has no shell: only
/// systemd and `status` start anything as it.
pub fn container_steps(image: &str) -> Vec<Step> {
    let mut steps = isolated_steps(CONTAINER, image, &["limits.cpu=1", "limits.memory=512MiB"]);
    steps.extend([
        unless(
            incus(
                "make the concierge's user",
                exec_in(
                    CONTAINER,
                    &[
                        "useradd",
                        "--system",
                        "--home-dir",
                        STATE,
                        "--no-create-home",
                        "--shell",
                        "/usr/sbin/nologin",
                        USER,
                    ],
                ),
            ),
            exec_in(CONTAINER, &["id", "-u", USER]),
        ),
        dir_in(CONTAINER, USER, STATE, "0750"),
        dir_in(CONTAINER, USER, SECRETS, "0700"),
    ]);
    steps
}

/// `incus exec` in the container as the service's user, in its own directory:
/// `incus exec` starts in root's home, which that user cannot read, and GNU
/// `find` then exits 1 after it has done its work.
fn as_service(args: &[&str]) -> Vec<String> {
    let mut out = strings(&["exec", CONTAINER, "--cwd", STATE, "--"]);
    out.extend(strings(&["runuser", "-u", USER, "--"]));
    out.extend(strings(args));
    out
}

/// `p`, in a directory of the service's user, written as that user. As root
/// it would open and chown a name in a directory a hole in the service can
/// write, and a link planted there would give that hole root's reach.
fn put_own(p: &Put) -> Step {
    let owner = format!("{USER}:{USER}");
    incus(
        &format!("write {}", p.path),
        as_service(&["sh", "-c", PUT_SH, "put", &p.path, &owner, p.mode]),
    )
    .input(p.text.clone())
}

/// `find` over the secrets, leaving those in `puts`: a key the settings
/// dropped must not stay where a hole in the service would find it.
fn drop_old_secrets(puts: &[Put]) -> Step {
    let mut cmd = vec!["find", SECRETS, "-mindepth", "1", "-maxdepth", "1"];
    for name in puts.iter().filter_map(|p| secret_name(&p.path)) {
        cmd.extend(["!", "-name", name]);
    }
    cmd.push("-delete");
    incus("remove the secrets the settings dropped", as_service(&cmd))
}

fn secret_name(path: &str) -> Option<&str> {
    path.strip_prefix(SECRETS)?.strip_prefix('/')
}

/// The secrets, the config, the program and the unit, a restart, and only
/// then the secrets that are no longer wanted: a run that fails on the way
/// leaves the service what it runs on. Each file is put by a rename, the
/// secrets before the config that names them, so a restart at any moment
/// finds a whole set.
pub fn steps(c: &ConciergeMachine<'_>) -> Vec<Step> {
    // A run stopped halfway must be done again, even if the settings then go
    // back to what the old digest says.
    let mut steps = vec![incus(
        "forget what the last run applied",
        exec_in(CONTAINER, &["rm", "-f", APPLIED]),
    )];
    let (units, files): (Vec<&Put>, Vec<&Put>) = c
        .puts
        .iter()
        .partition(|p| p.path.starts_with("/etc/systemd/"));
    steps.extend(files.into_iter().map(put_own));
    steps.extend(push_program(CONTAINER, c.bin, PROGRAM));
    steps.extend(units.into_iter().map(|p| put_in(CONTAINER, p)));
    steps.extend([
        incus(
            "systemd: read the unit",
            exec_in(CONTAINER, &["systemctl", "daemon-reload"]),
        ),
        incus(
            "start the concierge at boot",
            exec_in(
                CONTAINER,
                &["systemctl", "enable", "industry-concierge.service"],
            ),
        ),
        // Restarted, not only started: a new program, setting or secret is
        // read when serve starts.
        incus(
            "start the concierge with what was written",
            exec_in(
                CONTAINER,
                &["systemctl", "restart", "industry-concierge.service"],
            ),
        ),
        // The restart says 0 for a service that then refuses its settings.
        incus(
            "see the concierge answer",
            as_service(&[
                "/usr/local/bin/industry-concierge",
                "answers",
                "--config",
                &format!("{STATE}/config.json"),
                "--wait",
                ANSWER_WAIT,
            ]),
        ),
        drop_old_secrets(&c.puts),
    ]);
    steps
}

/// `tehas panel set` as each managed factory's user. Its failure quotes what
/// tehas refused.
pub fn panel_steps(c: &settings::Concierge, machines: &[(Machine<'_>, Ids)]) -> Vec<Step> {
    machines
        .iter()
        .map(|(m, ids)| {
            let url = format!("{}/f/{}", c.url, m.name);
            let cmd = [
                "tehas",
                "panel",
                "set",
                settings::CONCIERGE,
                "--label",
                &c.label,
                "--url",
                &url,
            ];
            let what = format!("the panel on {}", m.name);
            Step {
                last_error: true,
                ..as_user(m, *ids, &m.home(), &what, &cmd)
            }
        })
        .collect()
}

/// `config.json`: what `industry-concierge serve` reads. No secret is in it.
pub fn config_json(s: &Settings) -> Result<String, Stop> {
    let c = s
        .concierge
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [concierge]".to_owned()))?;
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [gateway]".to_owned()))?;
    let v = json!({"concierge": c, "gateway_url": g.url});
    let mut text =
        serde_json::to_string_pretty(&v).map_err(|e| Stop::Failed(format!("config.json: {e}")))?;
    text.push('\n');
    Ok(text)
}

/// The secrets the container gets, as (variable, file contents), checked.
/// Every problem names the variable, never its value.
fn service_secrets(tokens: &str, c: &settings::Concierge) -> Result<Vec<(String, String)>, Stop> {
    let mut problems = Vec::new();
    let mut out = Vec::new();
    let missing = |name: &str| format!("{name} is not in industry's secrets");
    let gateway = settings::gateway_key_env(settings::CONCIERGE);
    match value_of(tokens, &gateway) {
        None => problems.push(missing(&gateway)),
        Some(k) if k.len() < settings::GATEWAY_KEY_MIN || !word(&k) => problems.push(format!(
            "{gateway}: a gateway key is at least {} characters with no spaces",
            settings::GATEWAY_KEY_MIN
        )),
        Some(k) => out.push((gateway, k)),
    }
    for f in c.factories.keys() {
        let name = settings::concierge_mcp_key_env(f);
        match value_of(tokens, &name) {
            None => problems.push(missing(&name)),
            Some(k) if !settings::is_mcp_key(&k) => problems.push(format!(
                "{name}: an MCP key is at least 32 characters of A-Za-z0-9_-"
            )),
            Some(k) => out.push((name, k)),
        }
    }
    if let Some(app) = &c.app {
        let name = settings::CONCIERGE_APP_KEY;
        match value_of(tokens, name) {
            None => problems.push(missing(name)),
            Some(b64) => match github_app::pem_of_base64(&b64)
                .and_then(|pem| github_app::jwt(app.id, &pem, github_app::now()).map(|_| pem))
            {
                Ok(pem) => out.push((name.to_owned(), pem)),
                Err(_) => problems.push(format!(
                    "{name}: not the base64 of the App's .pem file (base64 -w0 key.pem)"
                )),
            },
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(Stop::Settings(problems.join("\n")))
    }
}

/// The files the container gets, in the order they are written: the secrets,
/// the config and the unit.
fn puts(config: String, secrets: Vec<(String, String)>) -> Vec<Put> {
    let mut out: Vec<Put> = secrets
        .into_iter()
        .map(|(name, value)| Put {
            path: format!("{SECRETS}/{name}"),
            owner: USER,
            mode: "0600",
            text: format!("{}\n", value.trim_end()),
        })
        .collect();
    out.push(Put {
        path: format!("{STATE}/config.json"),
        owner: USER,
        mode: "0600",
        text: config,
    });
    out.extend(concierge_units().into_iter().map(|(name, text)| Put {
        path: format!("/etc/systemd/system/{name}"),
        owner: "root",
        mode: "0644",
        text,
    }));
    out
}

/// The digest of everything [`steps`] writes: the files and the program.
pub fn digest(c: &ConciergeMachine<'_>) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut part = |name: &str, bytes: &[u8]| {
        h.update(name.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    for p in &c.puts {
        part(
            &format!("{} {} {}", p.path, p.owner, p.mode),
            p.text.as_bytes(),
        );
    }
    let path = c.bin.join(PROGRAM);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    part(PROGRAM, &bytes);
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Whether GitHub's answer to an anonymous `GET /repos/<repo>` says a
/// stranger can see it, as the service's gate reads it: anything less than
/// plain is a refusal (AGENTS rule 2). The error says why.
pub fn public(body: &[u8], status: u16) -> Result<(), String> {
    match status {
        200 => {}
        404 => return Err("GitHub shows a stranger no such repository".to_owned()),
        s => return Err(format!("GitHub answered {s}")),
    }
    let v: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| "GitHub's answer does not read".to_owned())?;
    match (v["private"].as_bool(), v.get("visibility")) {
        (Some(false), None) => Ok(()),
        (Some(false), Some(said)) if said == "public" => Ok(()),
        (Some(_), _) => Err("it is not public".to_owned()),
        (None, _) => Err("GitHub's answer does not say".to_owned()),
    }
}

/// Refused unless a stranger can see `repo`. Asked with no credential, on
/// purpose, and `-q` first so that no `.curlrc` can add one. The status comes
/// on a last line of its own, so a refusal is told from a network failure.
fn check_public<R: Runner>(r: &R, repo: &str) -> Result<(), Stop> {
    let url = format!("{API}/repos/{repo}");
    let args = strings(&[
        "-q",
        "-sS",
        "--max-time",
        "30",
        "-H",
        ACCEPT,
        "-H",
        USER_AGENT,
        "-w",
        "\n%{http_code}",
        &url,
    ]);
    let out = r
        .ask("curl", &args)
        .map_err(|e| Stop::Failed(format!("ask GitHub about {repo}: {e}")))?;
    if !out.ok() {
        return Err(Stop::Failed(format!(
            "ask GitHub about {repo}: {}",
            out.failure()
        )));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    let status = status.trim().parse().unwrap_or(0);
    public(body.as_bytes(), status).map_err(|why| {
        Stop::Settings(format!(
            "{repo}: {why}, and the concierge serves only a repository a stranger can see"
        ))
    })
}

/// Refused unless `m`'s tehas has [`FEATURES`]. Gives its user's ids, which
/// the panel's command needs.
fn check_factory<R: Runner>(r: &R, m: &Machine<'_>) -> Result<Ids, Stop> {
    let name = m.name;
    let ids = create::ids(r, m).map_err(|e| {
        Stop::Failed(format!(
            "{name}: no running machine (run industry factory create first): {e}"
        ))
    })?;
    let probe = as_user(m, ids, &m.home(), "", &["tehas", "api", "--json"]);
    let out = r
        .ask(probe.program, &probe.args)
        .map_err(|e| Stop::Failed(format!("{name}: tehas api: {e}")))?;
    if !out.ok() {
        return Err(Stop::Failed(format!(
            "{name}: tehas api: {}",
            out.failure()
        )));
    }
    let api = factory_api::Api::parse(&String::from_utf8_lossy(&out.stdout))
        .map_err(|e| Stop::Failed(format!("{name}: tehas api: {e}")))?;
    match FEATURES.into_iter().find(|f| !api.has(f)) {
        Some(missing) => Err(Stop::Settings(format!(
            "{name}: its tehas has no {missing}; move it to a release that has it first"
        ))),
        None => Ok(ids),
    }
}

/// The concierge's label on `repo`, with a token that goes to curl on its
/// standard input. A 422 is the label that is already there.
fn make_label<R: Runner>(r: &R, repo: &str, token: &str) -> Result<(), Stop> {
    let what = format!("the label on {repo}");
    let url = format!("{API}/repos/{repo}/labels");
    let label = json!({
        "name": settings::CONCIERGE,
        "description": "Filed by the concierge for an anonymous visitor",
        "color": "ededed",
    })
    .to_string();
    let args = strings(&[
        "-q",
        "-sS",
        "--max-time",
        "30",
        "-o",
        "/dev/null",
        "-w",
        "%{http_code}",
        "-X",
        "POST",
        "-H",
        "@-",
        "-H",
        ACCEPT,
        "-H",
        USER_AGENT,
        "-d",
        &label,
        &url,
    ]);
    let header = format!("Authorization: Bearer {token}\n");
    let out = r
        .input("curl", &args, header.as_bytes())
        .map_err(|e| Stop::Failed(format!("{what}: {e}")))?;
    if !out.ok() {
        return Err(Stop::Failed(format!("{what}: {}", out.failure())));
    }
    match String::from_utf8_lossy(&out.stdout).trim() {
        "201" | "422" => Ok(()),
        status => Err(Stop::Failed(format!("{what}: GitHub answered {status}"))),
    }
}

/// Make the concierge's container or bring it up to date. `repo` is the
/// settings directory, `secrets` industry's secrets.
pub fn create<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    repo: &Path,
    secrets: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let config = config_json(s)?;
    let c = s
        .concierge
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [concierge]".to_owned()))?;
    let settings::Backend::Incus { user, image, .. } = &s.backend;
    let tokens = create::tokens(secrets, repo, settings::CONCIERGE).map_err(Stop::Settings)?;
    let secret_files = service_secrets(&tokens, c)?;
    let bin = l.bin();
    if !bin.join(PROGRAM).is_file() {
        return Err(Stop::Failed(format!(
            "{}: missing; the concierge's container runs it. {SHIPPED}",
            bin.join(PROGRAM).display()
        )));
    }
    let pem = secret_files
        .iter()
        .find(|(n, _)| n == settings::CONCIERGE_APP_KEY)
        .map(|(_, v)| v.clone());

    let mut machines = Vec::new();
    for name in c
        .factories
        .iter()
        .filter(|(_, f)| f.managed)
        .map(|(n, _)| n)
    {
        let size = s
            .factories
            .get(name)
            .and_then(|f| s.sizes.get(&f.size))
            .ok_or_else(|| Stop::Settings(format!("{name}: no such factory or size")))?;
        let m = Machine {
            name,
            user,
            image,
            cpus: size.cpus,
            memory_gib: size.memory_gib,
        };
        let ids = check_factory(r, &m)?;
        machines.push((m, ids));
    }
    for f in c.factories.values() {
        check_public(r, &f.repo)?;
    }

    let machine = ConciergeMachine {
        image,
        bin: &bin,
        puts: puts(config, secret_files),
    };
    let digest = digest(&machine).map_err(Stop::Failed)?;
    run_steps(r, &container_steps(image), say).map_err(Stop::Failed)?;
    let applied = asked(r, "incus", &exec_in(CONTAINER, &["cat", APPLIED]));
    let changed = applied.as_deref() != Some(digest.as_str());
    if changed {
        run_steps(r, &steps(&machine), say).map_err(Stop::Failed)?;
        if let (Some(app), Some(pem)) = (&c.app, &pem) {
            let token =
                crate::github_app::mint(r, app.id, app.installation, pem, github_app::now())
                    .map_err(Stop::Failed)?;
            for f in c.factories.values() {
                make_label(r, &f.repo, &token)?;
            }
        }
    } else {
        say("the concierge's files and program: already applied");
    }
    run_steps(r, &panel_steps(c, &machines), say).map_err(Stop::Failed)?;
    if changed {
        let done = Put {
            path: APPLIED.to_owned(),
            owner: "root",
            mode: "0600",
            text: format!("{digest}\n"),
        };
        run_steps(r, &[put_in(CONTAINER, &done)], say).map_err(Stop::Failed)?;
    }
    Ok(())
}

/// Each factory's counts for today and yesterday and its gate, as the
/// service prints them. As its user: `stats` opens the store read and write,
/// and as root it could leave root's WAL files for a stopped service.
pub fn status<R: Runner>(r: &R) -> Result<String, Stop> {
    let args = as_service(&[
        "/usr/local/bin/industry-concierge",
        "stats",
        "--state",
        STATE,
    ]);
    let out = r
        .ask("incus", &args)
        .map_err(|e| Stop::Failed(format!("the concierge's counts: {e}")))?;
    if !out.ok() {
        return Err(Stop::Failed(format!(
            "the concierge's counts: {}",
            out.failure()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
