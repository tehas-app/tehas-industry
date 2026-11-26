//! The recipe the wizard's and Obeya's containers share (IND-B65): one
//! service container at its fixed address on the bridge, its packages, user,
//! directories, files, program, unit and sandbox, applied under a digest,
//! with the workshop asked what it serves. The two services differ by their
//! names, their words and their ports: those are the [`Recipe`] the calls
//! take, so the steps, the argv and the messages have one owner here.
//! `wizard.rs` and `obeya.rs` keep their public items as thin calls over a
//! recipe of their own.

use std::net::Ipv4Addr;
use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::workshop::{
    PUT_SH, Put, Stop, asked, dir_in, exec_in, incus, isolated_steps, push_program, put_in,
    strings, unless, word,
};
use provision::create::{Runner, Step, run_steps};
use provision::layout::Layout;
use provision::systemd_argv;
use settings::Settings;

/// The shortest key the workshop takes from either service.
pub(crate) const KEY_MIN: usize = 32;

/// A host with `kernel.apparmor_restrict_unprivileged_userns` gives systemd's
/// helpers a stacked label, and the profile Incus writes for a container
/// without nesting denies its own processes signals and reads across it. The
/// boot then never ends: PID 1's helpers cannot be killed, and the image's
/// generator cannot read PID 1's environment. These two rules are all it
/// needs, and they reach no further than what the container's processes can
/// see. Nesting boots it too, but gives far more.
const BOOTS: &str = "raw.apparmor=signal (send) peer=**,\nptrace (read) peer=**,";
const BOOTED_SH: &str = "until s=\"$(systemctl is-system-running 2>/dev/null)\"; \
    [ \"$s\" = running ] || [ \"$s\" = degraded ]; do sleep 1; done";
const BOOT_WAIT: &str = "180";
/// The filter that keeps the container at its address: Caddy trusts it.
const FILTERED: &str = "security.ipv4_filtering=true";

/// What the two services differ on, passed whole: names, paths, words and
/// the units table. Every message the recipe completes says the words as
/// this service's own file gives them, so nothing here rewords a refusal.
pub(crate) struct Recipe<'a> {
    pub container: &'a str,
    pub user: &'a str,
    /// The service's state directory, and the mode it is made with: the
    /// wizard's is read through its group, and Obeya keeps its own 0700.
    pub state: &'a str,
    pub state_mode: &'a str,
    /// What the service reads and cannot write: root's, read through its
    /// group.
    pub settings_dir: &'a str,
    pub config: &'a str,
    pub secrets: &'a str,
    pub key_file: &'a str,
    /// The variable the unit's environment reads its key from.
    pub key_env: &'a str,
    /// How the service's key is named in a refusal, as its own file says it.
    pub key_words: &'a str,
    pub program: &'a str,
    pub unit: &'a str,
    pub drop_ins: &'a str,
    pub status_sh: &'a str,
    /// The packages the container gets, the probe that says they are there,
    /// and the step name that says what the install brings.
    pub packages: &'a [&'a str],
    pub has_packages: &'a str,
    pub install_words: &'a str,
    /// The useradd step name, and the enable, restart, answer and turn-off
    /// step names, whole.
    pub user_words: &'a str,
    pub enable_words: &'a str,
    pub restart_words: &'a str,
    pub answer_words: &'a str,
    pub turn_off_words: &'a str,
    /// What the container is called in the address refusals, as its own
    /// file says it: "the wizard's container", "Obeya's container".
    pub container_words: &'a str,
    /// The whole refusal of a service that did not run under its sandbox.
    pub no_sandbox_words: &'a str,
    /// What the service's files and program say when nothing changed.
    pub applied_words: &'a str,
    /// The workshop's served route and the header that carries the key.
    pub served_route: &'a str,
    pub header: &'a str,
    /// The workshop's half of the names check, in the service's own words.
    pub workshop_calls_words: &'a str,
    pub workshop_needed_words: &'a str,
}

/// A directory only root writes and the service's group reads.
fn root_dir(r: &Recipe, path: &str, group: &str, mode: &str) -> Step {
    unless(
        incus(
            &format!("make {path}"),
            exec_in(
                r.container,
                &["install", "-d", "-m", mode, "-o", "root", "-g", group, path],
            ),
        ),
        exec_in(r.container, &["test", "-d", path]),
    )
}

/// The container, its packages, its user and its directories: no shell for
/// its user, and no setuid file left.
pub(crate) fn container_steps(r: &Recipe, image: &str, address: Ipv4Addr) -> Vec<Step> {
    let pinned = format!("ipv4.address={address}");
    let mut steps = isolated_steps(
        r.container,
        image,
        &["limits.cpu=1", "limits.memory=1GiB", BOOTS],
        &[pinned.clone(), FILTERED.to_owned()],
    );
    // Both, on every run: a filter turned off by hand would let the
    // container take another address, and Caddy trusts this one.
    let at_address = format!(
        "test \"$(incus config device get {} eth0 ipv4.address)\" = {address} && \
         test \"$(incus config device get {} eth0 security.ipv4_filtering)\" = true",
        r.container, r.container
    );
    let mut install = strings(&[
        "exec",
        r.container,
        "--env",
        "DEBIAN_FRONTEND=noninteractive",
        "--",
        "apt-get",
        "install",
        "-y",
        "-q",
        "--no-install-recommends",
    ]);
    install.extend(strings(r.packages));
    let has = exec_in(r.container, &["sh", "-c", r.has_packages]);
    steps.extend([
        incus(
            "fix its address on the bridge",
            strings(&[
                "config",
                "device",
                "set",
                r.container,
                "eth0",
                &pinned,
                FILTERED,
            ]),
        )
        .unless_cmd("sh", &["-c", &at_address]),
        incus(
            "wait for the boot to end",
            exec_in(r.container, &["timeout", BOOT_WAIT, "sh", "-c", BOOTED_SH]),
        ),
        unless(
            incus(
                "refresh the package index",
                exec_in(r.container, &["apt-get", "update", "-q"]),
            ),
            has.clone(),
        ),
        unless(incus(r.install_words, install), has),
        incus(
            "leave no setuid file in the container",
            exec_in(
                r.container,
                &[
                    "find", "/", "-xdev", "-type", "f", "-perm", "/6000", "-exec", "chmod", "ug-s",
                    "{}", "+",
                ],
            ),
        ),
        unless(
            incus(
                r.user_words,
                exec_in(
                    r.container,
                    &[
                        "useradd",
                        "--system",
                        "--home-dir",
                        r.state,
                        "--no-create-home",
                        "--shell",
                        "/usr/sbin/nologin",
                        r.user,
                    ],
                ),
            ),
            exec_in(r.container, &["id", "-u", r.user]),
        ),
        dir_in(r.container, r.user, r.state, r.state_mode),
        root_dir(r, r.settings_dir, r.user, "0750"),
        root_dir(r, r.secrets, r.user, "0750"),
    ]);
    steps
}

/// `p`, root's, read through the service's group, or root's alone when its
/// mode says so.
fn put_read(r: &Recipe, p: &Put) -> Step {
    let owner = format!("{}:{}", p.owner, r.user);
    incus(
        &format!("write {}", p.path),
        exec_in(
            r.container,
            &["sh", "-c", PUT_SH, "put", &p.path, &owner, p.mode],
        ),
    )
    .input(p.text.clone())
}

fn secret_name<'a>(r: &Recipe, path: &'a str) -> Option<&'a str> {
    path.strip_prefix(r.secrets)?.strip_prefix('/')
}

/// `find` over the secrets, leaving those in `puts`.
fn drop_old_secrets(r: &Recipe, puts: &[Put]) -> Step {
    let mut cmd = vec!["find", r.secrets, "-mindepth", "1", "-maxdepth", "1"];
    for name in puts.iter().filter_map(|p| secret_name(r, &p.path)) {
        cmd.extend(["!", "-name", name]);
    }
    cmd.push("-delete");
    incus(
        "remove the secrets the settings dropped",
        exec_in(r.container, &cmd),
    )
}

/// The secrets, the key, the config, the program and the unit, up to
/// systemd reading it, each put by a rename.
pub(crate) fn steps(r: &Recipe, bin: &Path, puts: &[Put]) -> Vec<Step> {
    let ap = applied(r);
    let mut steps = vec![incus(
        "forget what the last run applied",
        exec_in(r.container, &["rm", "-f", &ap]),
    )];
    let (units, files): (Vec<&Put>, Vec<&Put>) = puts
        .iter()
        .partition(|p| p.path.starts_with("/etc/systemd/"));
    steps.extend(files.into_iter().map(|p| put_read(r, p)));
    steps.extend(push_program(r.container, bin, r.program));
    steps.push(root_dir(r, r.drop_ins, "root", "0755"));
    steps.extend(units.into_iter().map(|p| put_in(r.container, p)));
    steps.push(incus(
        "systemd: read the unit",
        exec_in(r.container, &["systemctl", "daemon-reload"]),
    ));
    steps
}

/// The unit on, a restart, its answer on its port asked from the host, and
/// only then the secrets that are no longer wanted.
pub(crate) fn start_steps(r: &Recipe, puts: &[Put], address: Ipv4Addr, port: u16) -> Vec<Step> {
    let url = format!("http://{address}:{port}/");
    // Any status is an answer: the service is up and serving.
    let answers = format!(
        "test \"$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 \
         -o /dev/null -w '%{{http_code}}' {url})\" != 000"
    );
    vec![
        incus(
            r.enable_words,
            exec_in(r.container, &systemd_argv("enable", &[], r.unit)),
        ),
        incus(
            r.restart_words,
            exec_in(r.container, &systemd_argv("restart", &[], r.unit)),
        ),
        Step::new(r.answer_words, "sh", strings(&["-c", &answers])),
        drop_old_secrets(r, puts),
    ]
}

/// The host of an origin, without its scheme and port.
pub(crate) fn host_of(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, r)| r);
    rest.split(':').next().unwrap_or(rest)
}

/// The workshop's half of the names check: Obeya and the wizard each send
/// the workshop's site the landing site's host, so `[workshop] url` must be
/// `industry.<suffix>`, the name Caddy's door is written for. The service's
/// own half of the check stays in its file: the settings differ too much to
/// share it.
pub(crate) fn workshop_names(r: &Recipe, out: &mut Vec<String>, url: Option<&str>, suffix: &str) {
    let want = format!("{}.{suffix}", settings::INDUSTRY_NAME);
    match url {
        Some(url) if host_of(url) == want => {}
        Some(url) => out.push(format!(
            "industry.toml: [workshop] url {url:?} is not on {want}, the name Caddy gives \
             the workshop here: {}",
            r.workshop_calls_words
        )),
        None => out.push(format!(
            "industry.toml: [workshop] url is needed for {}",
            r.workshop_needed_words
        )),
    }
}

/// The secrets the service reads, and the key for its environment, checked.
/// Every problem names the variable, never its value. The App's key is not
/// one of them: the workshop mints the wizard's read tokens, and Obeya acts
/// as each person, through it.
pub(crate) fn service_secrets(
    r: &Recipe,
    tokens: &str,
) -> Result<(Vec<(String, String)>, String), Stop> {
    let mut problems = Vec::new();
    let mut out = Vec::new();
    let missing = |name: &str| format!("{name} is not in industry's secrets");
    let gateway = settings::gateway_key_env(settings::MILLWRIGHT);
    match settings::envfile::value_of(tokens, &gateway) {
        None => problems.push(missing(&gateway)),
        Some(k) if k.len() < settings::GATEWAY_KEY_MIN || !word(&k) => problems.push(format!(
            "{gateway}: a gateway key is at least {} characters with no spaces",
            settings::GATEWAY_KEY_MIN
        )),
        Some(k) => out.push((gateway, k)),
    }
    let key = match settings::envfile::value_of(tokens, r.key_env) {
        None => {
            problems.push(missing(r.key_env));
            String::new()
        }
        Some(k) if k.len() < KEY_MIN || !word(&k) => {
            problems.push(format!(
                "{}: {} is at least {KEY_MIN} characters with no spaces",
                r.key_env, r.key_words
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

/// The files the container gets, in the order they are written. `units` are
/// the service's, as its own table fills them: (name under
/// `/etc/systemd/system`, contents).
pub(crate) fn puts(
    r: &Recipe,
    config: String,
    secrets: Vec<(String, String)>,
    key: &str,
    units: Vec<(String, String)>,
) -> Vec<Put> {
    let mut out: Vec<Put> = secrets
        .into_iter()
        .map(|(name, value)| Put {
            path: format!("{}/{name}", r.secrets),
            owner: "root",
            mode: "0640",
            text: format!("{}\n", value.trim_end()),
        })
        .collect();
    out.push(Put {
        path: r.key_file.to_owned(),
        owner: "root",
        mode: "0600",
        text: format!("{}={key}\n", r.key_env),
    });
    out.push(Put {
        path: r.config.to_owned(),
        owner: "root",
        mode: "0640",
        text: config,
    });
    out.extend(units.into_iter().map(|(name, text)| Put {
        path: format!("/etc/systemd/system/{name}"),
        owner: "root",
        mode: "0644",
        text,
    }));
    out
}

/// The digest of everything [`steps`] writes: the files and the program.
pub(crate) fn digest(r: &Recipe, puts: &[Put], bin: &Path) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut part = |name: &str, bytes: &[u8]| {
        h.update(name.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    for p in puts {
        part(
            &format!("{} {} {}", p.path, p.owner, p.mode),
            p.text.as_bytes(),
        );
    }
    let path = bin.join(r.program);
    let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    part(r.program, &bytes);
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The digest of what the last run wrote, last of all.
fn applied(r: &Recipe) -> String {
    format!("{}.applied", r.state)
}

/// Refused unless the container is at `address`, filtered there: Caddy lets
/// that one into the workshop, and nothing else.
fn check_address<R: Runner>(r: &Recipe, run: &R, address: Ipv4Addr) -> Result<(), Stop> {
    let filtered = asked(
        run,
        "incus",
        &strings(&[
            "config",
            "device",
            "get",
            r.container,
            "eth0",
            "security.ipv4_filtering",
        ]),
    );
    if filtered.as_deref() != Some("true") {
        return Err(Stop::Failed(format!(
            "{} has no address filter on its network device \
             (security.ipv4_filtering), so it could take another address than the \
             one Caddy lets into the workshop. Set it with incus config device set \
             {} eth0 {} and run this again",
            r.container_words, r.container, FILTERED
        )));
    }
    let has = asked(run, "incus", &exec_in(r.container, &["hostname", "-I"]));
    let want = address.to_string();
    if has
        .as_deref()
        .is_some_and(|h| h.split_whitespace().any(|a| a == want))
    {
        return Ok(());
    }
    Err(Stop::Failed(format!(
        "{} is not at {want}, the address Caddy knows it by. \
         Nothing else on the bridge may hold it: then restart it with incus restart \
         {} and run this again",
        r.container_words, r.container
    )))
}

fn turn_off(r: &Recipe) -> Step {
    incus(
        r.turn_off_words,
        exec_in(r.container, &systemd_argv("disable", &["--now"], r.unit)),
    )
}

/// The service off for good: the unit off, and the digest gone with it, so
/// the run that turns it on again applies and starts it whatever the files
/// say.
pub(crate) fn off_steps(r: &Recipe) -> [Step; 2] {
    let ap = applied(r);
    [
        incus(
            "forget what the last run applied",
            exec_in(r.container, &["rm", "-f", &ap]),
        ),
        turn_off(r),
    ]
}

/// Whether the unit is on at boot and running now. A digest that matches is
/// not enough to skip the apply without both.
fn running<R: Runner>(r: &Recipe, run: &R) -> bool {
    ["is-enabled", "is-active"].iter().all(|q| {
        run.ask(
            "incus",
            &exec_in(r.container, &systemd_argv(q, &["--quiet"], r.unit)),
        )
        .is_ok_and(|o| o.ok())
    })
}

/// Whether `/proc/<pid>/status` shows a process that can gain nothing:
/// `NoNewPrivs` set, and no capability held or to be had. A missing line is
/// a no.
pub(crate) fn sandbox_holds(status: &str) -> bool {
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

/// Refused unless the running service has the sandbox the unit asks for. One
/// that does not hold is stopped and kept off.
fn check_sandbox<R: Runner>(r: &Recipe, run: &R, say: &mut impl FnMut(&str)) -> Result<(), String> {
    let status = asked(
        run,
        "incus",
        &exec_in(r.container, &["sh", "-c", r.status_sh]),
    );
    if status.as_deref().is_some_and(sandbox_holds) {
        return Ok(());
    }
    run_steps(run, &[turn_off(r)], say)?;
    Err(r.no_sandbox_words.to_owned())
}

/// The service's container up to date: its files, its program, its unit
/// started under its sandbox, and Caddy's names.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bring_up<R: Runner>(
    r: &Recipe,
    run: &R,
    l: &Layout,
    s: &Settings,
    image: &str,
    address: Ipv4Addr,
    port: u16,
    files: Vec<Put>,
    bin: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let digest = digest(r, &files, bin).map_err(Stop::Failed)?;
    run_steps(run, &container_steps(r, image, address), say).map_err(Stop::Failed)?;
    check_address(r, run, address)?;
    let ap = applied(r);
    let was = asked(run, "incus", &exec_in(r.container, &["cat", &ap]));
    if was.as_deref() == Some(digest.as_str()) && running(r, run) {
        say(r.applied_words);
    } else {
        run_steps(run, &steps(r, bin, &files), say).map_err(Stop::Failed)?;
        let started = run_steps(run, &start_steps(r, &files, address, port), say);
        let sandbox = check_sandbox(r, run, say);
        let failed: Vec<String> = [started, sandbox]
            .into_iter()
            .filter_map(Result::err)
            .collect();
        if !failed.is_empty() {
            return Err(Stop::Failed(failed.join("; ")));
        }
        let done = Put {
            path: applied(r),
            owner: "root",
            mode: "0600",
            text: format!("{digest}\n"),
        };
        run_steps(run, &[put_in(r.container, &done)], say).map_err(Stop::Failed)?;
    }
    crate::workshop::names_again(run, l, s, say)
}

/// The factories the running workshop serves this service for, asked in its
/// container on its own port as the landing site, with the service's key on
/// curl's standard input. The workshop reads them when it starts, so a
/// factory turned on since is not among them until it restarts.
pub(crate) fn ask_served<R: Runner>(
    r: &Recipe,
    run: &R,
    landing: &str,
    port: u16,
    key: &str,
) -> Result<std::collections::BTreeSet<String>, String> {
    let authority = landing.split_once("://").map_or(landing, |(_, a)| a);
    let url = format!("http://127.0.0.1:{port}{}", r.served_route);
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
    let headers = format!("Host: {authority}\n{}: {key}\n", r.header);
    let out = run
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
    let v: Value = serde_json::from_str(body).map_err(|_| "the workshop's answer does not read")?;
    v["factories"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| f.as_str().map(str::to_owned))
                .collect()
        })
        .ok_or_else(|| "the workshop's answer names no factories".to_owned())
}

/// The unit files' fill, the same four placeholders in both services'
/// units: the paths are the recipe's.
pub(crate) fn fill(r: &Recipe, text: &str) -> String {
    text.replace("@STATE@", r.state)
        .replace("@CONFIG@", r.config)
        .replace("@SECRETS@", r.secrets)
        .replace("@KEY_FILE@", r.key_file)
}
