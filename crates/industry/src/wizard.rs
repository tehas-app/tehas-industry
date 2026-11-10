//! `industry wizard create` (spec `2026-11-06-ticket-wizard.md`, "Where it
//! lives" and "What it is built from"): the Incus system container `wizard`
//! that runs `industry-wizard`. "New ticket" in each factory's menu comes
//! from the host bridge, which the workshop answers for each factory it
//! serves the wizard for; the panel that held it before is cleared here.
//!
//! Everything that can be refused is refused first, with nothing run: the
//! settings and secrets, each factory's repository, the panel's URL. Then,
//! as `concierge create` does:
//!
//! 1. Each factory is asked what its tehas offers. One that is not running
//!    is named; one whose tehas has no `panels` has no panel to clear. The
//!    others go on.
//! 2. With the wizard on for any factory: [`container_steps`], the container
//!    at its fixed address on the bridge, which Caddy lets reach the workshop's
//!    `/wizard/*` and nothing else; then [`steps`] and [`start_steps`] unless
//!    the container says it has applied exactly them (a digest); Caddy's
//!    names, which hold the wizard's site and its door into the workshop.
//!    With the wizard on for no factory, a container that is there is
//!    turned off.
//! 3. [`panel_step`] for each factory, on every run: `tehas panel clear`,
//!    safe to repeat. The wizard's page of a factory the workshop does not
//!    serve yet is named, so the workshop is restarted.
//!
//! No `vipune` goes in, so the wizard's memory search is empty (the owner's
//! choice, 2026-11-07). Every secret reaches the container on a command's
//! standard input, never on its command line (AGENTS.md rule 5). A factory
//! is reached only by `tehas` commands as its user (rule 1).

use std::net::Ipv4Addr;
use std::path::Path;

use factory_api::{PanelSet, panel_clear};
use serde_json::json;
use settings::Settings;
use settings::envfile::value_of;
use sha2::{Digest, Sha256};

use crate::create::{self, Ids, Machine, Runner, Step, as_user, run_steps};
use crate::host::layout::Layout;
use crate::host::settings_phase::{self, wizard_address};
use crate::host::units::wizard_units;
use crate::workshop::{
    PUT_SH, Put, SHIPPED, Stop, asked, dir_in, exec_in, incus, isolated_steps, push_program,
    put_in, strings, unless, word,
};

/// The container, and the user that runs the service in it.
pub const CONTAINER: &str = settings::WIZARD_NAME;
pub const USER: &str = "wizard";
/// The service's state: its drafts and each factory's checkout.
pub const STATE: &str = "/var/lib/industry-wizard";
/// What the service reads and cannot write: root's, read through its group.
const SETTINGS: &str = "/etc/industry-wizard";
/// What `industry-wizard serve` reads.
pub const CONFIG: &str = "/etc/industry-wizard/config.json";
/// The secrets the service reads, as files of mode 640 named by their
/// variables.
pub const SECRETS: &str = "/etc/industry-wizard/secrets";
/// `INDUSTRY_WIZARD_KEY` for the unit's environment, which systemd reads as
/// root before the service starts. Only root reads the file.
pub const KEY_FILE: &str = "/etc/industry-wizard/key.env";
/// The digest of what the last run wrote, last of all.
const APPLIED: &str = "/var/lib/industry-wizard.applied";
/// The program pushed in from the host.
pub const PROGRAM: &str = "industry-wizard";
const UNIT: &str = "industry-wizard.service";
/// The filter that keeps the container at its address: Caddy trusts it.
const FILTERED: &str = "security.ipv4_filtering=true";
const DROP_INS: &str = "/etc/systemd/system/industry-wizard.service.d";
/// See `concierge::BOOTS`: the same container without nesting needs the same
/// two rules to boot.
const BOOTS: &str = "raw.apparmor=signal (send) peer=**,\nptrace (read) peer=**,";
const BOOTED_SH: &str = "until s=\"$(systemctl is-system-running 2>/dev/null)\"; \
    [ \"$s\" = running ] || [ \"$s\" = degraded ]; do sleep 1; done";
const BOOT_WAIT: &str = "180";
const STATUS_SH: &str =
    "cat /proc/$(systemctl show -p MainPID --value industry-wizard.service)/status";
/// The wizard's checkouts need git, and its trusted roots for the clone.
const PACKAGES: [&str; 2] = ["git", "ca-certificates"];
const HAS_GIT: &str = "command -v git";
/// What a factory's `tehas api --json` must list for its panel.
pub use factory_api::PANELS as FEATURE;
/// The panel's id, label and path (plan part 8). The id is not the
/// concierge's, and tehas keeps at most four.
pub const PANEL: &str = "ticket";
pub const LABEL: &str = "New ticket";

/// What the container gets, all of it read and checked before the first
/// step. It holds the secrets, so it has no `Debug`.
pub struct WizardMachine<'a> {
    pub image: &'a str,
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

/// The container, git, its user and its directories. As the concierge's: no
/// shell for its user, and no setuid file left once git is in.
pub fn container_steps(image: &str, address: Ipv4Addr) -> Vec<Step> {
    let pinned = format!("ipv4.address={address}");
    let mut steps = isolated_steps(
        CONTAINER,
        image,
        &["limits.cpu=1", "limits.memory=1GiB", BOOTS],
        &[pinned.clone(), FILTERED.to_owned()],
    );
    // Both, on every run: a filter turned off by hand would let the
    // container take another address, and Caddy trusts this one.
    let at_address = format!(
        "test \"$(incus config device get {CONTAINER} eth0 ipv4.address)\" = {address} && \
         test \"$(incus config device get {CONTAINER} eth0 security.ipv4_filtering)\" = true"
    );
    let mut install = strings(&[
        "exec",
        CONTAINER,
        "--env",
        "DEBIAN_FRONTEND=noninteractive",
        "--",
        "apt-get",
        "install",
        "-y",
        "-q",
        "--no-install-recommends",
    ]);
    install.extend(strings(&PACKAGES));
    let has_git = exec_in(CONTAINER, &["sh", "-c", HAS_GIT]);
    steps.extend([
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
        unless(
            incus(
                "refresh the package index",
                exec_in(CONTAINER, &["apt-get", "update", "-q"]),
            ),
            has_git.clone(),
        ),
        unless(incus("install git", install), has_git),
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
                "make the wizard's user",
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

/// `p`, root's, read through the service's group, or root's alone when its
/// mode says so.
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

fn secret_name(path: &str) -> Option<&str> {
    path.strip_prefix(SECRETS)?.strip_prefix('/')
}

/// `find` over the secrets, leaving those in `puts`.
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

/// The secrets, the key, the config, the program and the unit, up to
/// systemd reading it, each put by a rename.
pub fn steps(c: &WizardMachine<'_>) -> Vec<Step> {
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

/// The unit on, a restart, its answer on its port asked from the host, and
/// only then the secrets that are no longer wanted.
pub fn start_steps(c: &WizardMachine<'_>, address: Ipv4Addr, port: u16) -> Vec<Step> {
    let url = format!("http://{address}:{port}/");
    // Any status is an answer: the service is up and serving.
    let answers = format!(
        "test \"$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 \
         -o /dev/null -w '%{{http_code}}' {url})\" != 000"
    );
    vec![
        incus(
            "start the wizard at boot",
            exec_in(CONTAINER, &["systemctl", "enable", UNIT]),
        ),
        incus(
            "start the wizard with what was written",
            exec_in(CONTAINER, &["systemctl", "restart", UNIT]),
        ),
        Step::new("see the wizard answer", "sh", strings(&["-c", &answers])),
        drop_old_secrets(&c.puts),
    ]
}

/// The step that sets or clears factory `m`'s panel, as its user. `url` is
/// the wizard's page of that factory when the wizard is on for it.
pub fn panel_step(m: &Machine<'_>, ids: Ids, url: Option<&str>) -> Result<Step, Stop> {
    let args = match url {
        Some(url) => PanelSet {
            id: PANEL.to_owned(),
            label: LABEL.to_owned(),
            url: url.to_owned(),
        }
        .args(),
        None => panel_clear(PANEL),
    }
    .ok_or_else(|| Stop::Settings(format!("{}: tehas would refuse the panel", m.name)))?;
    let mut cmd = vec!["tehas"];
    cmd.extend(args.iter().map(String::as_str));
    let what = match url {
        Some(_) => format!("the ticket panel on {}", m.name),
        None => format!("no ticket panel on {}", m.name),
    };
    Ok(Step {
        last_error: true,
        ..as_user(m, ids, &m.home(), &what, &cmd)
    })
}

/// The wizard's page of `factory`, which its panel opens.
pub fn page(w: &settings::Wizard, factory: &str) -> String {
    format!("{}/f/{factory}", w.url)
}

/// The factories the wizard is on for.
pub fn on(s: &Settings) -> Vec<&str> {
    s.factories
        .keys()
        .map(String::as_str)
        .filter(|f| s.wizard(f))
        .collect()
}

/// `factory`'s `TEHAS_REPO`, from its `instance.env`.
fn repo_of(s: &Settings, factory: &str) -> Result<String, String> {
    let f = s
        .factories
        .get(factory)
        .ok_or_else(|| format!("{factory}: no such factory"))?;
    let path = f.dir.join("instance.env");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    value_of(&text, "TEHAS_REPO")
        .filter(|r| settings::is_repo(r))
        .ok_or_else(|| format!("{}: TEHAS_REPO is not owner/name", path.display()))
}

/// `config.json`: what `industry-wizard serve` reads, for the factories the
/// wizard is on for. No secret is in it. Each factory's dashboard is where
/// the workshop puts it ([`settings::dashboard_origin`]), the one origin that may
/// frame its page. The workshop is reached through Caddy on the bridge, as the
/// landing site, and mints the wizard's read tokens: the config names no App.
pub fn config_json(s: &Settings) -> Result<String, Stop> {
    let setting = |e: &str| Stop::Settings(e.to_owned());
    let w = s
        .wizard
        .as_ref()
        .ok_or_else(|| setting("industry.toml has no [wizard]"))?;
    let f = s
        .workshop
        .as_ref()
        .ok_or_else(|| setting("industry.toml: [wizard] needs a [workshop]"))?;
    let landing = f.url.as_deref().ok_or_else(|| {
        setting(
            "industry.toml: [workshop] url is needed for the wizard: it is the landing site \
             the wizard signs people in through",
        )
    })?;
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| setting("industry.toml has no [gateway]"))?;
    let (bridge, _) = settings_phase::bridge(s).map_err(Stop::Settings)?;
    let mut problems = Vec::new();
    let mut factories = serde_json::Map::new();
    for name in on(s) {
        let repo = repo_of(s, name).map_err(|e| problems.push(e)).ok();
        let dashboard = settings::dashboard_origin(landing, name);
        if dashboard.is_none() {
            problems.push(format!(
                "industry.toml: [workshop] url {landing:?} does not start with industry., so {name}'s dashboard cannot be told"
            ));
        }
        let panel = PanelSet {
            id: PANEL.to_owned(),
            label: LABEL.to_owned(),
            url: page(w, name),
        };
        if panel.args().is_none() {
            problems.push(format!(
                "industry.toml: wizard url {:?}: tehas would refuse {} as a panel's URL",
                w.url,
                page(w, name)
            ));
        }
        if let (Some(repo), Some(dashboard)) = (repo, dashboard) {
            factories.insert(
                name.to_owned(),
                json!({"repo": repo, "project": name, "dashboard": dashboard}),
            );
        }
    }
    if !problems.is_empty() {
        return Err(Stop::Settings(problems.join("\n")));
    }
    let v = json!({
        "wizard": w,
        "gateway_url": g.url,
        "workshop": {"url": format!("http://{bridge}"), "landing": landing},
        "factories": factories,
    });
    let mut text =
        serde_json::to_string_pretty(&v).map_err(|e| Stop::Failed(format!("config.json: {e}")))?;
    text.push('\n');
    Ok(text)
}

/// The host of an origin, without its scheme and port.
fn host_of(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, r)| r);
    rest.split(':').next().unwrap_or(rest)
}

/// What is wrong with the names, on a host whose Caddy serves `suffix`: the
/// wizard sends the workshop's site the landing site's host, so `[workshop] url`
/// must be `industry.<suffix>`, the name Caddy's door is written for, and
/// `[wizard] url` must be `wizard.<suffix>`, the name its site has.
pub fn names_problems(s: &Settings, suffix: &str) -> Vec<String> {
    let mut out = Vec::new();
    let want = format!("{}.{suffix}", settings::INDUSTRY_NAME);
    match s.workshop.as_ref().and_then(|f| f.url.as_deref()) {
        Some(url) if host_of(url) == want => {}
        Some(url) => out.push(format!(
            "industry.toml: [workshop] url {url:?} is not on {want}, the name Caddy gives \
             the workshop here: the wizard's calls would not reach it"
        )),
        None => out.push("industry.toml: [workshop] url is needed for the wizard".to_owned()),
    }
    let want = format!("{}.{suffix}", settings::WIZARD_NAME);
    if let Some(w) = &s.wizard
        && host_of(&w.url) != want
    {
        out.push(format!(
            "industry.toml: wizard url {:?} is not on {want}, the name Caddy gives the \
             wizard here",
            w.url
        ));
    }
    out
}

/// The shortest key the workshop takes from the wizard.
pub const KEY_MIN: usize = 32;

/// The secrets the service reads, and the key for its environment, checked.
/// Every problem names the variable, never its value. The App's key is not
/// one of them: the workshop mints the wizard's read tokens and keeps the key.
fn service_secrets(tokens: &str) -> Result<(Vec<(String, String)>, String), Stop> {
    let mut problems = Vec::new();
    let mut out = Vec::new();
    let missing = |name: &str| format!("{name} is not in industry's secrets");
    let gateway = settings::gateway_key_env(settings::MILLWRIGHT);
    match value_of(tokens, &gateway) {
        None => problems.push(missing(&gateway)),
        Some(k) if k.len() < settings::GATEWAY_KEY_MIN || !word(&k) => problems.push(format!(
            "{gateway}: a gateway key is at least {} characters with no spaces",
            settings::GATEWAY_KEY_MIN
        )),
        Some(k) => out.push((gateway, k)),
    }
    let key = match value_of(tokens, settings::WIZARD_KEY) {
        None => {
            problems.push(missing(settings::WIZARD_KEY));
            String::new()
        }
        Some(k) if k.len() < KEY_MIN || !word(&k) => {
            problems.push(format!(
                "{}: the wizard's key is at least {KEY_MIN} characters with no spaces",
                settings::WIZARD_KEY
            ));
            String::new()
        }
        Some(k) => k,
    };
    if problems.is_empty() {
        Ok((out, key))
    } else {
        Err(Stop::Settings(problems.join("\n")))
    }
}

/// The files the container gets, in the order they are written.
fn puts(config: String, secrets: Vec<(String, String)>, key: &str) -> Vec<Put> {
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
        path: KEY_FILE.to_owned(),
        owner: "root",
        mode: "0600",
        text: format!("{}={key}\n", settings::WIZARD_KEY),
    });
    out.push(Put {
        path: CONFIG.to_owned(),
        owner: "root",
        mode: "0640",
        text: config,
    });
    out.extend(wizard_units().into_iter().map(|(name, text)| Put {
        path: format!("/etc/systemd/system/{name}"),
        owner: "root",
        mode: "0644",
        text,
    }));
    out
}

/// The digest of everything [`steps`] writes: the files and the program.
pub fn digest(c: &WizardMachine<'_>) -> Result<String, String> {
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

/// Refused unless the container is at `address`, filtered there: Caddy lets
/// that one into the workshop's `/wizard/*`.
fn check_address<R: Runner>(r: &R, address: Ipv4Addr) -> Result<(), Stop> {
    let filtered = asked(
        r,
        "incus",
        &strings(&[
            "config",
            "device",
            "get",
            CONTAINER,
            "eth0",
            "security.ipv4_filtering",
        ]),
    );
    if filtered.as_deref() != Some("true") {
        return Err(Stop::Failed(format!(
            "the wizard's container has no address filter on its network device \
             (security.ipv4_filtering), so it could take another address than the \
             one Caddy lets into the workshop. Set it with incus config device set \
             {CONTAINER} eth0 {FILTERED} and run this again"
        )));
    }
    let has = asked(r, "incus", &exec_in(CONTAINER, &["hostname", "-I"]));
    let want = address.to_string();
    if has
        .as_deref()
        .is_some_and(|h| h.split_whitespace().any(|a| a == want))
    {
        return Ok(());
    }
    Err(Stop::Failed(format!(
        "the wizard's container is not at {want}, the address Caddy knows it by. \
         Nothing else on the bridge may hold it: then restart it with incus restart \
         {CONTAINER} and run this again"
    )))
}

fn turn_off() -> Step {
    incus(
        "turn the wizard off",
        exec_in(CONTAINER, &["systemctl", "disable", "--now", UNIT]),
    )
}

/// The wizard off for good: the unit off, and the digest gone with it, so the
/// run that turns the wizard on again applies and starts it whatever the
/// files say.
fn off_steps() -> [Step; 2] {
    [
        incus(
            "forget what the last run applied",
            exec_in(CONTAINER, &["rm", "-f", APPLIED]),
        ),
        turn_off(),
    ]
}

/// Whether the unit is on at boot and running now. A digest that matches is
/// not enough to skip the apply without both.
fn running<R: Runner>(r: &R) -> bool {
    ["is-enabled", "is-active"].iter().all(|q| {
        r.ask(
            "incus",
            &exec_in(CONTAINER, &["systemctl", q, "--quiet", UNIT]),
        )
        .is_ok_and(|o| o.ok())
    })
}

/// Refused unless the running service has the sandbox the unit asks for, as
/// the concierge's is. One that does not hold is stopped and kept off.
fn check_sandbox<R: Runner>(r: &R, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let status = asked(r, "incus", &exec_in(CONTAINER, &["sh", "-c", STATUS_SH]));
    if status
        .as_deref()
        .is_some_and(crate::concierge::sandbox_holds)
    {
        return Ok(());
    }
    run_steps(r, &[turn_off()], say)?;
    Err(
        "the wizard did not run under its sandbox (NoNewPrivs and no capabilities), \
         so it is stopped, will not start at boot, and nothing is recorded as applied"
            .to_owned(),
    )
}

/// The wizard's container up to date: its files, its program, its unit
/// started under its sandbox, and Caddy's names.
#[allow(clippy::too_many_arguments)]
fn bring_up<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    image: &str,
    w: &settings::Wizard,
    address: Ipv4Addr,
    files: Vec<Put>,
    bin: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let machine = WizardMachine {
        image,
        bin,
        puts: files,
    };
    let digest = digest(&machine).map_err(Stop::Failed)?;
    run_steps(r, &container_steps(image, address), say).map_err(Stop::Failed)?;
    check_address(r, address)?;
    let applied = asked(r, "incus", &exec_in(CONTAINER, &["cat", APPLIED]));
    if applied.as_deref() == Some(digest.as_str()) && running(r) {
        say("the wizard's files and program: already applied");
    } else {
        run_steps(r, &steps(&machine), say).map_err(Stop::Failed)?;
        let started = run_steps(r, &start_steps(&machine, address, w.listen.port()), say);
        let sandbox = check_sandbox(r, say);
        let failed: Vec<String> = [started, sandbox]
            .into_iter()
            .filter_map(Result::err)
            .collect();
        if !failed.is_empty() {
            return Err(Stop::Failed(failed.join("; ")));
        }
        let done = Put {
            path: APPLIED.to_owned(),
            owner: "root",
            mode: "0600",
            text: format!("{digest}\n"),
        };
        run_steps(r, &[put_in(CONTAINER, &done)], say).map_err(Stop::Failed)?;
    }
    crate::workshop::names_again(r, l, s, say)
}

/// The factories the running workshop serves the wizard for, asked in its
/// container on its own port as the landing site, with the wizard's key on
/// curl's standard input. The workshop reads them when it starts, so a
/// factory turned on since is not among them until it restarts.
fn ask_served<R: Runner>(
    r: &R,
    s: &Settings,
    key: &str,
) -> Result<std::collections::BTreeSet<String>, String> {
    let w = s.workshop.as_ref().ok_or("no [workshop]")?;
    let landing = w.url.as_deref().ok_or("no [workshop] url")?;
    let authority = landing.split_once("://").map_or(landing, |(_, a)| a);
    let url = format!("http://127.0.0.1:{}/wizard/serves", w.listen.port());
    let args = exec_in(
        crate::workshop::CONTAINER,
        &[
            "curl",
            "-q",
            "-sS",
            "--max-time",
            "30",
            "-H",
            "@-",
            "-w",
            "\n%{http_code}",
            &url,
        ],
    );
    let headers = format!("Host: {authority}\nx-industry-wizard: {key}\n");
    let out = r
        .input("incus", &args, headers.as_bytes())
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!(
            "curl in the workshop's container: {}",
            out.failure()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    if status.trim() != "200" {
        return Err(format!("the workshop answered {}", status.trim()));
    }
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|_| "the workshop's answer does not read")?;
    v["factories"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f.as_str().map(str::to_owned))
                .collect()
        })
        .ok_or_else(|| "the workshop's answer names no factories".to_owned())
}

/// What a factory is to the panel's step: its machine and user's ids, or why
/// it gets no panel this run.
enum Reach<'a> {
    Ready(Machine<'a>, Ids),
    /// Its tehas has no `panels`: named, and the run goes on.
    NoPanels,
    /// It could not be asked: named, and the run fails at its end.
    Unreached(String),
}

fn reach<'a, R: Runner>(r: &R, m: Machine<'a>) -> Reach<'a> {
    let ids = match create::ids(r, &m) {
        Ok(ids) => ids,
        Err(e) => return Reach::Unreached(format!("no running machine: {e}")),
    };
    let probe = as_user(&m, ids, &m.home(), "", &["tehas", "api", "--json"]);
    let out = match r.ask(probe.program, &probe.args) {
        Ok(o) if o.ok() => o,
        Ok(o) => return Reach::Unreached(format!("tehas api: {}", o.failure())),
        Err(e) => return Reach::Unreached(format!("tehas api: {e}")),
    };
    match factory_api::Api::parse(&String::from_utf8_lossy(&out.stdout)) {
        Ok(api) if api.has(FEATURE) => Reach::Ready(m, ids),
        Ok(_) => Reach::NoPanels,
        Err(e) => Reach::Unreached(format!("tehas api: {e}")),
    }
}

/// Make the wizard's container or bring it up to date, and set or clear each
/// factory's panel. `repo` is the settings directory, `secrets` industry's
/// secrets (the shared layer with millwright's over it).
pub fn create<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    repo: &Path,
    secrets: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let settings::Backend::Incus { user, image, .. } = &s.backend;
    let on = on(s);
    // Everything the settings and secrets can refuse, before any machine.
    let container = match (&s.wizard, on.is_empty()) {
        (Some(w), false) => {
            let config = config_json(s)?;
            let answers = crate::host::answers::load(l).map_err(Stop::Settings)?;
            if let Some(suffix) = answers.and_then(|a| a.names) {
                let problems = names_problems(s, &suffix);
                if !problems.is_empty() {
                    return Err(Stop::Settings(problems.join("\n")));
                }
            }
            let tokens =
                create::tokens(secrets, repo, settings::MILLWRIGHT).map_err(Stop::Settings)?;
            let (secret_files, key) = service_secrets(&tokens)?;
            let (bridge, _) = settings_phase::bridge(s).map_err(Stop::Settings)?;
            let bin = l.bin();
            if !bin.join(PROGRAM).is_file() {
                return Err(Stop::Failed(format!(
                    "{}: missing; the wizard's container runs it. {SHIPPED}",
                    bin.join(PROGRAM).display()
                )));
            }
            Some((
                w,
                wizard_address(bridge),
                puts(config, secret_files, &key),
                bin,
                key,
            ))
        }
        _ => None,
    };
    let mut machines = Vec::new();
    for (name, f) in &s.factories {
        let size = s
            .sizes
            .get(&f.size)
            .ok_or_else(|| Stop::Settings(format!("{name}: no such size {}", f.size)))?;
        let m = Machine {
            name,
            user,
            image,
            cpus: size.cpus,
            memory_gib: size.memory_gib,
        };
        machines.push(m);
    }
    let reached: Vec<(String, Reach<'_>)> = machines
        .into_iter()
        .map(|m| (m.name.to_owned(), reach(r, m)))
        .collect();

    let wizard_on = container.is_some();
    let mut served = Err(String::new());
    if let Some((w, address, files, bin, key)) = container {
        let up = bring_up(r, l, s, image, w, address, files, &bin, say);
        if let Err(e) = up {
            // No panel may point at a wizard that did not come up.
            for (_, reach) in &reached {
                if let Reach::Ready(m, ids) = reach {
                    let _ = run_steps(r, &[panel_step(m, *ids, None)?], say);
                }
            }
            return Err(e);
        }
        served = ask_served(r, s, &key);
    }

    let mut failed = Vec::new();
    let mut unserved = Vec::new();
    for (name, reach) in &reached {
        match reach {
            Reach::NoPanels => say(&format!(
                "{name}: its tehas has no {FEATURE}, so it has no ticket panel to clear"
            )),
            Reach::Unreached(why) => failed.push(format!("{name}: {why}")),
            Reach::Ready(m, ids) => {
                let wanted = on.contains(&name.as_str());
                // Only where the running workshop serves the wizard: its
                // calls for any other factory are refused.
                let ready = match &served {
                    Ok(set) => set.contains(name.as_str()),
                    Err(_) => false,
                };
                if wanted && !ready {
                    unserved.push(match &served {
                        Ok(_) => format!(
                            "the workshop does not serve the wizard for {name} yet: restart \
                             the workshop, then run this again"
                        ),
                        Err(e) => format!(
                            "{name}: the workshop could not be asked which factories it \
                             serves ({e}), so no ticket panel is set"
                        ),
                    });
                }
                // "New ticket" is in the dashboard's menu through the host
                // bridge now, answered by the workshop where it serves the
                // wizard; a panel left from before is cleared.
                let step = panel_step(m, *ids, None)?;
                if let Err(e) = run_steps(r, &[step], say) {
                    failed.push(format!("{name}: {e}"));
                }
            }
        }
    }
    let mut problems = unserved;
    if !failed.is_empty() {
        problems.push(format!(
            "the ticket panel was not set or cleared on: {}",
            failed.join("; ")
        ));
    }
    // After the panels, so none is left pointing at a wizard that is off. A
    // container that is not there, or not running, is off already: its unit
    // cannot run, and the next run that turns the wizard on starts it and
    // applies again, as the digest is then asked with the unit's state.
    if !wizard_on
        && r.ask("incus", &exec_in(CONTAINER, &["true"]))
            .is_ok_and(|o| o.ok())
    {
        say("the wizard is on for no factory");
        if let Err(e) = run_steps(r, &off_steps(), say) {
            problems.push(e);
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Stop::Failed(problems.join("; ")))
    }
}
