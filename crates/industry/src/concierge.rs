//! `industry concierge create` and `status` (spec `2026-10-30-concierge.md`,
//! "The service" and "Settings"): the Incus system container `concierge` that
//! runs `industry-concierge`, for visitors nobody knows.
//!
//! Everything that can be refused is refused first, with nothing run: the
//! settings and secrets, a managed factory's tehas without the features this
//! needs, a repository a stranger cannot see. Then, as the steps of `workshop
//! create` are:
//!
//! 1. [`container_steps`]: the container, one CPU and 512 MiB, port isolated,
//!    no nesting, at its fixed address on the bridge, which Caddy shuts
//!    the workshop and the dashboards to, no setuid file left in it, its user and
//!    directories. No
//!    package goes in: the program is static and holds SQLite and its trusted
//!    roots itself.
//! 2. [`steps`], unless the container says it has applied exactly them (a
//!    digest): the secrets, the config, the program, the unit, a restart, and
//!    the service's own answer on its port, and a look at the sandbox it runs
//!    under.
//! 3. The label on each repository when `[concierge]` has an App.
//! 4. [`panel_steps`], on every run: setting a panel is safe to repeat, and a
//!    factory made again has lost it.
//!
//! The digest is removed first and written last of all, so a run that stopped
//! halfway does its work again, whatever the settings say by then. Every secret reaches the container on a command's standard
//! input, never on its command line (AGENTS.md rule 5). A factory is reached
//! only by `tehas` commands as its user (rule 1).

use std::net::Ipv4Addr;
use std::path::Path;

use serde_json::json;
use settings::Settings;
use settings::envfile::value_of;
use sha2::{Digest, Sha256};

use crate::create::{self, Ids, Machine, Runner, Step, as_user, run_steps};
use crate::host::layout::Layout;
use crate::host::settings_phase::{self, concierge_address};
use crate::host::units::concierge_units;
use crate::workshop::{
    PUT_SH, Put, SHIPPED, Stop, asked, dir_in, exec_in, incus, isolated_steps, push_program,
    put_in, strings, unless, word,
};

/// The container, and the user that runs the service in it.
pub const CONTAINER: &str = "concierge";
pub const USER: &str = "concierge";
/// The service's state: its store, the one thing it writes.
pub const STATE: &str = "/var/lib/industry-concierge";
/// What the service reads and cannot write: root's, read through its group.
const SETTINGS: &str = "/etc/industry-concierge";
/// What `industry-concierge serve` reads.
pub const CONFIG: &str = "/etc/industry-concierge/config.json";
/// The secrets, as files of mode 640 named by their variables.
pub const SECRETS: &str = "/etc/industry-concierge/secrets";
/// The digest of what the last run wrote, last of all. It is root's, so it
/// stays out of the state, which is the service's user's own.
const APPLIED: &str = "/var/lib/industry-concierge.applied";
/// The program pushed in from the host.
pub const PROGRAM: &str = "industry-concierge";
/// The filter that keeps the container at its address: Caddy trusts it.
const FILTERED: &str = "security.ipv4_filtering=true";
/// The unit's drop-in directory, under `/etc/systemd/system`.
const DROP_INS: &str = "/etc/systemd/system/industry-concierge.service.d";
/// A host with `kernel.apparmor_restrict_unprivileged_userns` gives systemd's
/// helpers a stacked label, and the profile Incus writes for a container
/// without nesting denies its own processes signals and reads across it. The
/// boot then never ends: PID 1's helpers cannot be killed, and the image's
/// generator cannot read PID 1's environment. These two rules are all it
/// needs, and they reach no further than what the container's processes can
/// see. Nesting boots it too, but gives far more.
const BOOTS: &str = "raw.apparmor=signal (send) peer=**,\nptrace (read) peer=**,";
/// `systemctl is-system-running --wait` can end at once, before the bus is up,
/// and at the end of a boot that fails: this asks until it knows.
const BOOTED_SH: &str = "until s=\"$(systemctl is-system-running 2>/dev/null)\"; \
    [ \"$s\" = running ] || [ \"$s\" = degraded ]; do sleep 1; done";
const BOOT_WAIT: &str = "180";
/// `/proc/<pid>/status` of the running service.
const STATUS_SH: &str =
    "cat /proc/$(systemctl show -p MainPID --value industry-concierge.service)/status";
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

/// A directory only root writes and the service's group reads.
fn root_dir(path: &str, group: &str, mode: &str) -> Step {
    unless(
        incus(
            &format!("make {path}"),
            exec_in(
                CONTAINER,
                &["install", "-d", "-m", mode, "-o", "root", "-g", group, path],
            ),
        ),
        exec_in(CONTAINER, &["test", "-d", path]),
    )
}

/// The container, its user and its directories. Its user has no shell: only
/// systemd, `status` and the look at its answer start anything as it. No file
/// stays setuid: the unit's `NoNewPrivileges` is what holds, and this leaves
/// nothing to win if a change in the image ever undoes it.
pub fn container_steps(image: &str, address: Ipv4Addr) -> Vec<Step> {
    let pinned = format!("ipv4.address={address}");
    let mut steps = isolated_steps(
        CONTAINER,
        image,
        &["limits.cpu=1", "limits.memory=512MiB", BOOTS],
        &[pinned.clone(), FILTERED.to_owned()],
    );
    let at_address =
        format!("test \"$(incus config device get {CONTAINER} eth0 ipv4.address)\" = {address}");
    steps.extend([
        // A container made by hand gets them too, and takes them at a restart.
        incus(
            "fix its address on the bridge",
            strings(&[
                "config", "device", "set", CONTAINER, "eth0", &pinned, FILTERED,
            ]),
        )
        .unless_cmd("sh", &["-c", &at_address]),
        incus(
            "wait for the boot to end",
            exec_in(CONTAINER, &["timeout", BOOT_WAIT, "sh", "-c", BOOTED_SH]),
        ),
        incus(
            "leave no setuid file in the container",
            exec_in(
                CONTAINER,
                &[
                    "find", "/", "-xdev", "-type", "f", "-perm", "/6000", "-exec", "chmod", "ug-s",
                    "{}", "+",
                ],
            ),
        ),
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
        root_dir(SETTINGS, USER, "0750"),
        root_dir(SECRETS, USER, "0750"),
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

/// `p`, root's, read through the service's group: the service cannot change
/// what it runs on, and a directory it cannot write holds no link it planted.
fn put_read(p: &Put) -> Step {
    let owner = format!("{}:{USER}", p.owner);
    incus(
        &format!("write {}", p.path),
        exec_in(
            CONTAINER,
            &["sh", "-c", PUT_SH, "put", &p.path, &owner, p.mode],
        ),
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
    incus(
        "remove the secrets the settings dropped",
        exec_in(CONTAINER, &cmd),
    )
}

fn secret_name(path: &str) -> Option<&str> {
    path.strip_prefix(SECRETS)?.strip_prefix('/')
}

/// The secrets, the config, the program and the unit, up to systemd reading
/// it. Each file is put by a rename, the secrets before the config that names
/// them, so a restart at any moment finds a whole set.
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
    steps.extend(files.into_iter().map(put_read));
    steps.extend(push_program(CONTAINER, c.bin, PROGRAM));
    steps.push(root_dir(DROP_INS, "root", "0755"));
    steps.extend(units.into_iter().map(|p| put_in(CONTAINER, p)));
    steps.push(incus(
        "systemd: read the unit",
        exec_in(CONTAINER, &["systemctl", "daemon-reload"]),
    ));
    steps
}

/// The unit on, a restart, and only then the secrets that are no longer
/// wanted: a run that fails on the way leaves the service what it runs on.
/// From the first of these the unit starts itself, so `create` asks after the
/// sandbox whether or not they succeed.
pub fn start_steps(c: &ConciergeMachine<'_>) -> Vec<Step> {
    vec![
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
                CONFIG,
                "--wait",
                ANSWER_WAIT,
            ]),
        ),
        drop_old_secrets(&c.puts),
    ]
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
    // The wizard's page of each factory it is on for, which the concierge's
    // card links to (spec `2026-11-06-ticket-wizard.md`, "The concierge").
    let wizard: serde_json::Map<String, serde_json::Value> = s
        .wizard
        .as_ref()
        .map(|w| {
            c.factories
                .keys()
                .filter(|f| s.factories.contains_key(*f) && s.wizard(f))
                .map(|f| (f.clone(), json!(crate::wizard::page(w, f))))
                .collect()
        })
        .unwrap_or_default();
    let mut v = json!({"concierge": c, "gateway_url": g.url});
    if !wizard.is_empty() {
        v["wizard"] = json!(wizard);
    }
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
            owner: "root",
            mode: "0640",
            text: format!("{}\n", value.trim_end()),
        })
        .collect();
    out.push(Put {
        path: CONFIG.to_owned(),
        owner: "root",
        mode: "0640",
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

/// Whether `/proc/<pid>/status` shows a process that can gain nothing:
/// `NoNewPrivs` set, and no capability held or to be had. A missing line is a
/// no.
pub fn sandbox_holds(status: &str) -> bool {
    let field = |name: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
            .map(str::trim)
    };
    let none =
        |name: &str| field(name).is_some_and(|v| v.bytes().all(|b| b == b'0') && !v.is_empty());
    field("NoNewPrivs") == Some("1") && none("CapEff") && none("CapBnd")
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

/// Refused unless the container is at `address`: Caddy shuts the workshop and the
/// dashboards to that one, so anywhere else they would be open to it.
fn check_address<R: Runner>(r: &R, address: Ipv4Addr) -> Result<(), Stop> {
    let has = asked(r, "incus", &exec_in(CONTAINER, &["hostname", "-I"]));
    let want = address.to_string();
    if has
        .as_deref()
        .is_some_and(|h| h.split_whitespace().any(|a| a == want))
    {
        return Ok(());
    }
    Err(Stop::Failed(format!(
        "the concierge's container is not at {want}, the address Caddy knows it by. \
         Nothing else on the bridge may hold it: then restart it with incus restart \
         {CONTAINER} and run this again"
    )))
}

/// Refused unless the running service has the sandbox the unit asks for. The
/// image can undo a line of the unit with no word to anyone, so the process is
/// asked. One that does not hold, or that has no process left to ask, is
/// stopped and taken off the boot, or the next boot would start it with no
/// create to ask: rule 2, it is left off.
fn check_sandbox<R: Runner>(r: &R, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let status = asked(r, "incus", &exec_in(CONTAINER, &["sh", "-c", STATUS_SH]));
    if status.as_deref().is_some_and(sandbox_holds) {
        return Ok(());
    }
    let off = incus(
        "turn the concierge off",
        exec_in(
            CONTAINER,
            &[
                "systemctl",
                "disable",
                "--now",
                "industry-concierge.service",
            ],
        ),
    );
    run_steps(r, &[off], say)?;
    Err(
        "the concierge did not run under its sandbox (NoNewPrivs and no capabilities), \
         so it is stopped, will not start at boot, and nothing is recorded as applied"
            .to_owned(),
    )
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
    let (bridge, _) = settings_phase::bridge(s).map_err(Stop::Settings)?;
    let address = concierge_address(bridge);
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
    run_steps(r, &container_steps(image, address), say).map_err(Stop::Failed)?;
    check_address(r, address)?;
    let applied = asked(r, "incus", &exec_in(CONTAINER, &["cat", APPLIED]));
    let changed = applied.as_deref() != Some(digest.as_str());
    if changed {
        run_steps(r, &steps(&machine), say).map_err(Stop::Failed)?;
        // A unit that did not answer is one `Restart=always` keeps starting,
        // so its sandbox is asked after all the same.
        let started = run_steps(r, &start_steps(&machine), say);
        let sandbox = check_sandbox(r, say);
        let failed: Vec<String> = [started, sandbox]
            .into_iter()
            .filter_map(Result::err)
            .collect();
        if !failed.is_empty() {
            return Err(Stop::Failed(failed.join("; ")));
        }
        if let (Some(app), Some(pem)) = (&c.app, &pem) {
            let token = crate::github_app::mint_installation(
                r,
                app.id,
                app.installation,
                pem,
                github_app::now(),
            )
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
