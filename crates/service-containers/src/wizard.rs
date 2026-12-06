//! `industry wizard create` (spec `2026-11-06-ticket-wizard.md`, "Where it
//! lives" and "What it is built from"): the Incus system container `wizard`
//! that runs `industry-wizard`. "New ticket" in each factory's menu comes
//! from the host bridge, which the workshop answers for each factory it
//! serves the wizard for, so no factory is touched here.
//!
//! The container recipe is the shared one ([`crate::service`]); this file
//! holds the wizard's words for it, its config, and what is the wizard's
//! alone: the program comes from industry's tarball, and the SHIPPED check
//! says so when it is not there; the wizard takes git with it, where Obeya
//! takes only its trusted roots.
//!
//! Everything that can be refused is refused first, with nothing run: the
//! settings and secrets, each factory's repository. Then:
//!
//! 1. With the wizard on for any factory: [`container_steps`], the container
//!    at its fixed address on the bridge, which Caddy lets reach the workshop's
//!    `/wizard/*` and nothing else; then [`steps`] and [`start_steps`] unless
//!    the container says it has applied exactly them (a digest); Caddy's
//!    names, which hold the wizard's site and its door into the workshop.
//!    With the wizard on for no factory, a container that is there is
//!    turned off.
//! 2. The workshop is asked which factories it serves the wizard for. One it
//!    does not serve yet is named, so the workshop is restarted.
//!
//! No `vipune` goes in, so the wizard's memory search is empty (the owner's
//! choice, 2026-11-07). Every secret reaches the container on a command's
//! standard input, never on its command line (AGENTS.md rule 5).

use std::net::Ipv4Addr;
use std::path::Path;

use serde_json::json;
use settings::Settings;
use settings::envfile::value_of;

use crate::machine;
use crate::service::{self, Recipe};
use crate::workshop::{Put, SHIPPED, Stop};
use provision::Service;
use provision::create::{self, Runner, Step};
use provision::layout::Layout;
use settings::bridge::wizard_address;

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
/// The program pushed in from the host.
pub const PROGRAM: &str = "industry-wizard";
const UNIT: &str = "industry-wizard.service";
const DROP_INS: &str = "/etc/systemd/system/industry-wizard.service.d";
const STATUS_SH: &str =
    "cat /proc/$(systemctl show -p MainPID --value industry-wizard.service)/status";
/// The wizard's checkouts need git, and its trusted roots for the clone.
const PACKAGES: [&str; 2] = ["git", "ca-certificates"];
const HAS_GIT: &str = "command -v git";

/// What the container gets, all of it read and checked before the first
/// step. It holds the secrets, so it has no `Debug`.
pub struct WizardMachine<'a> {
    pub image: &'a str,
    pub bin: &'a Path,
    /// The files, in the order they are written.
    pub puts: Vec<Put>,
}

/// The wizard's words for the shared recipe: its names, its paths, and the
/// step names and refusals it says about itself.
fn recipe() -> Recipe<'static> {
    Recipe {
        service: Service::Wizard,
        user: USER,
        state: STATE,
        state_mode: "0750",
        settings_dir: SETTINGS,
        config: CONFIG,
        secrets: SECRETS,
        key_file: KEY_FILE,
        key_env: settings::WIZARD_KEY,
        key_words: "the wizard's key",
        program: PROGRAM,
        unit: UNIT,
        drop_ins: DROP_INS,
        status_sh: STATUS_SH,
        packages: &PACKAGES,
        has_packages: HAS_GIT,
        install_words: "install git",
        user_words: "make the wizard's user",
        enable_words: "start the wizard at boot",
        restart_words: "start the wizard with what was written",
        answer_words: "see the wizard answer",
        turn_off_words: "turn the wizard off",
        container_words: "the wizard's container",
        no_sandbox_words: "the wizard did not run under its sandbox (NoNewPrivs and no capabilities), so it is stopped, will not start at boot, and nothing is recorded as applied",
        applied_words: "the wizard's files and program: already applied",
        served_route: "/wizard/serves",
        header: "x-industry-wizard",
        names_itself: None,
        workshop_calls_words: "the wizard's calls would not reach it",
        workshop_needed_words: "the wizard",
    }
}

/// The container, git, its user and its directories: no shell for its user,
/// and no setuid file left once git is in.
pub fn container_steps(image: &str, address: Ipv4Addr) -> Result<Vec<Step>, String> {
    service::container_steps(&recipe(), image, address)
}

/// The secrets, the key, the config, the program and the unit, up to
/// systemd reading it, each put by a rename.
pub fn steps(c: &WizardMachine<'_>) -> Result<Vec<Step>, String> {
    service::steps(&recipe(), c.bin, &c.puts, &[])
}

/// The unit on, a restart, its answer on its port asked from the host, and
/// only then the secrets that are no longer wanted.
pub fn start_steps(
    c: &WizardMachine<'_>,
    address: Ipv4Addr,
    port: u16,
) -> Result<Vec<Step>, String> {
    service::start_steps(&recipe(), &c.puts, address, port)
}

/// The wizard's page of `factory`, which its menu item opens.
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
        .filter(|r| queue::login::is_repo(r))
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
    let (bridge, _) = settings::bridge::bridge(s).map_err(Stop::Settings)?;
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

/// What is wrong with the names, on a host whose Caddy serves `suffix`: the
/// wizard sends the workshop's site the landing site's host, so `[workshop]
/// url` must be `industry.<suffix>`, the name Caddy's door is written for,
/// and `[wizard] url` must be `wizard.<suffix>`, the name its site has.
pub fn names_problems(s: &Settings, suffix: &str) -> Vec<String> {
    let mut out = Vec::new();
    service::workshop_names(
        &recipe(),
        &mut out,
        s.workshop.as_ref().and_then(|f| f.url.as_deref()),
        suffix,
    );
    let want = format!("{}.{suffix}", settings::WIZARD_NAME);
    if let Some(w) = &s.wizard
        && service::host_of(&w.url) != want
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
pub const KEY_MIN: usize = service::KEY_MIN;

/// The secrets the service reads, and the key for its environment, checked.
/// Every problem names the variable, never its value. The App's key is not
/// one of them: the workshop mints the wizard's read tokens and keeps the key.
fn service_secrets(tokens: &str) -> Result<(Vec<(String, String)>, String), Stop> {
    service::service_secrets(&recipe(), tokens)
}

/// The files the container gets, in the order they are written.
fn puts(config: String, secrets: Vec<(String, String)>, key: &str) -> Vec<Put> {
    service::puts(&recipe(), config, secrets, key, wizard_units())
}

/// The digest of everything [`steps`] writes: the files and the program.
pub fn digest(c: &WizardMachine<'_>) -> Result<String, String> {
    service::digest(&recipe(), &c.puts, c.bin, "")
}

/// Whether `/proc/<pid>/status` shows a process that can gain nothing:
/// `NoNewPrivs` set, and no capability held or to be had. A missing line is
/// a no.
pub fn sandbox_holds(status: &str) -> bool {
    service::sandbox_holds(status)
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
    service::bring_up(
        &recipe(),
        r,
        l,
        s,
        image,
        address,
        w.listen.port(),
        files,
        bin,
        (&[], ""),
        say,
    )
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
    service::ask_served(&recipe(), r, landing, w.listen.port(), key)
}

/// Make the wizard's container or bring it up to date. `repo` is the settings
/// directory, `secrets` industry's secrets (the shared layer with millwright's
/// over it). No factory is touched: "New ticket" reaches each dashboard
/// through the host bridge, which the workshop answers.
pub fn create<R: Runner>(
    r: &R,
    l: &Layout,
    s: &Settings,
    repo: &Path,
    secrets: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let settings::Backend::Incus { image, .. } = &s.backend;
    let on = on(s);
    // Everything the settings and secrets can refuse, before any machine.
    let container = match (&s.wizard, on.is_empty()) {
        (Some(w), false) => {
            let config = config_json(s)?;
            let answers = provision::layout::load(l).map_err(Stop::Settings)?;
            if let Some(suffix) = answers.and_then(|a| a.names) {
                let problems = names_problems(s, &suffix);
                if !problems.is_empty() {
                    return Err(Stop::Settings(problems.join("\n")));
                }
            }
            let tokens =
                create::tokens(secrets, repo, settings::MILLWRIGHT).map_err(Stop::Settings)?;
            let (secret_files, key) = service_secrets(&tokens)?;
            let (bridge, _) = settings::bridge::bridge(s).map_err(Stop::Settings)?;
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

    let mut problems = Vec::new();
    match container {
        Some((w, address, files, bin, key)) => {
            bring_up(r, l, s, image, w, address, files, &bin, say)?;
            // The workshop puts "New ticket" in the menu only of a factory it
            // serves the wizard for, which it reads when it starts.
            match ask_served(r, s, &key) {
                Ok(served) => problems.extend(
                    on.iter()
                        .filter(|name| !served.contains(**name))
                        .map(|name| {
                            format!(
                                "the workshop does not serve the wizard for {name} yet: restart \
                                 the workshop, then run this again"
                            )
                        }),
                ),
                Err(e) => problems.push(format!(
                    "the workshop could not be asked which factories it serves the wizard \
                     for ({e}), so whether New ticket is in their menus is not known"
                )),
            }
        }
        // A container that is not there, or not running, is off already: its
        // unit cannot run, and the next run that turns the wizard on starts it
        // and applies again, as the digest is then asked with the unit's state.
        None => {
            let runs = machine::root(&["true"]).map_err(Stop::Failed)?;
            if machine::holds(r, Service::Wizard, &runs) {
                say("the wizard is on for no factory");
                let off = service::off_steps(&recipe()).map_err(Stop::Failed)?;
                if let Err(e) = create::run_steps(r, &off, say) {
                    problems.push(e);
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(Stop::Failed(problems.join("; ")))
    }
}

const WIZARD: [(&str, &str); 2] = [
    (
        "industry-wizard.service",
        include_str!("../../../deploy/wizard/industry-wizard.service"),
    ),
    (
        "industry-wizard.service.d/zzzz-sandbox.conf",
        include_str!("../../../deploy/wizard/zzzz-sandbox.conf"),
    ),
];

/// The units inside the wizard's container, from `deploy/wizard/`, as
/// (file name under `/etc/systemd/system`, contents).
pub fn wizard_units() -> Vec<(String, String)> {
    let r = recipe();
    WIZARD
        .iter()
        .map(|(name, text)| ((*name).to_owned(), service::fill(&r, text)))
        .collect()
}
