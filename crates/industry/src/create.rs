//! `create` on the `incus` backend (spec, "Backends"): a system container
//! for one factory, with its instance directory and tokens, then tehas's own
//! two commands, `bootstrap.sh` and `install.sh` (tehas `host/docs/host.md`,
//! "Installing a factory").
//!
//! The steps are worked out first, then run in order, and the first that
//! fails stops the rest. Running it again is safe: the container, the user
//! and the platform checkout are made only when missing, and the instance
//! directory, the tokens and tehas's two commands are applied each time, as
//! tehas runs them.

use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::backend::{Output, first_line};

/// One command, with what it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub what: String,
    pub program: &'static str,
    pub args: Vec<String>,
    /// Skip the step when this incus command exits 0: what it makes is
    /// there already.
    pub unless: Option<Vec<String>>,
    /// Its exit status does not count: it only waits.
    pub wait_only: bool,
}

impl Step {
    fn incus(what: &str, args: &[&str]) -> Step {
        Step {
            what: what.to_owned(),
            program: "incus",
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            unless: None,
            wait_only: false,
        }
    }

    fn unless(mut self, args: &[&str]) -> Step {
        self.unless = Some(args.iter().map(|a| (*a).to_owned()).collect());
        self
    }
}

/// Runs a program. Real, or a fake in the tests.
pub trait Runner {
    /// Run quietly and return what it printed.
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output>;
    /// Run with its output on the terminal, for the long steps.
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output>;
}

pub struct System;

impl Runner for System {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let out = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: first_line(&out.stderr),
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let status = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
        Ok(Output {
            status: status.code(),
            ..Output::default()
        })
    }
}

/// What a factory's machine is made from.
pub struct Machine<'a> {
    pub name: &'a str,
    pub user: &'a str,
    pub image: &'a str,
    pub cpus: u32,
    pub memory_gib: u32,
}

impl Machine<'_> {
    fn home(&self) -> String {
        format!("/home/{}", self.user)
    }

    fn platform(&self) -> String {
        format!("{}/tehas/platform", self.home())
    }

    /// `incus exec` as root.
    fn root(&self, args: &[&str]) -> Vec<String> {
        let mut out = vec!["exec", self.name, "--"];
        out.extend_from_slice(args);
        out.into_iter().map(str::to_owned).collect()
    }
}

/// Make the container and the user, and wait for systemd. Each only when
/// missing.
/// Machines on one bridge reach each other directly, past the host's
/// firewall. With port isolation a factory's machine reaches only the host
/// and the outside: a cycle in one factory cannot read another's dashboard,
/// previews or Protolab, which listen without a login on the machine's
/// address for the front proxy on the host.
const ISOLATION: &str = "security.port_isolation=true";
const ISOLATED: &str = "eth0,security.port_isolation=true";

pub fn machine_steps(m: &Machine<'_>) -> Vec<Step> {
    let cpus = m.cpus.to_string();
    let memory = format!("limits.memory={}GiB", m.memory_gib);
    let cpu = format!("limits.cpu={cpus}");
    let id = m.root(&["id", "-u", m.user]);
    let id: Vec<&str> = id.iter().map(String::as_str).collect();
    vec![
        // Nesting, and the two system calls Docker in a container needs
        // answered by the host, give the factory its own Docker daemon.
        Step::incus(
            "make the container",
            &[
                "launch",
                m.image,
                m.name,
                "-c",
                "security.nesting=true",
                "-c",
                "security.syscalls.intercept.mknod=true",
                "-c",
                "security.syscalls.intercept.setxattr=true",
                "-c",
                &cpu,
                "-c",
                &memory,
                "--device",
                ISOLATED,
            ],
        )
        .unless(&["info", m.name]),
        Step::incus("start it", &["start", m.name]).unless(&["exec", m.name, "--", "true"]),
        Step {
            wait_only: true,
            ..Step::incus(
                "wait for systemd",
                &m.root(&["systemctl", "is-system-running", "--wait"])
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>(),
            )
        },
        Step::incus(
            "make the factory user",
            &m.root(&["useradd", "--create-home", "--shell", "/bin/bash", m.user])
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        )
        .unless(&id),
        // A machine made before isolation, or by hand, gets it too. Its
        // network device comes from the profile until it is overridden,
        // and only its own device can be read.
        Step::incus(
            "give the machine its own network device",
            &["config", "device", "override", m.name, "eth0", ISOLATION],
        )
        .unless(&[
            "config",
            "device",
            "get",
            m.name,
            "eth0",
            "security.port_isolation",
        ]),
        Step::incus(
            "isolate it from the other machines",
            &["config", "device", "set", m.name, "eth0", ISOLATION],
        ),
    ]
}

/// The user's numeric ids on the machine, for the files pushed to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    pub uid: u32,
    pub gid: u32,
}

/// Where the factory's files come from on this machine.
pub struct Sources<'a> {
    /// A checkout of the platform at the factory's tag.
    pub platform: &'a Path,
    /// `factories/<project>/`.
    pub instance: &'a Path,
    /// The files of it tehas reads: all but `factory.toml`.
    pub instance_files: &'a [String],
    /// `instance.env` as pushed, with the size's concurrency.
    pub instance_env: &'a Path,
    /// `models.json` as pushed when industry writes it, pointed at the
    /// gateway; none when the factory has its own.
    pub models: Option<&'a Path>,
    /// A one-line file naming the instance directory on the machine.
    pub instance_dir: &'a Path,
    /// The factory's tokens: its `~/.config/tehas/env`.
    pub env: &'a Path,
    /// Put this checkout in place of the one on the machine, for an
    /// upgrade. Otherwise one there already is kept.
    pub replace_platform: bool,
}

/// Where an upgrade stages the new checkout and keeps the old one: beside
/// `~/tehas`, not in it, as `install.sh` owns what is in it.
pub fn staging(user: &str) -> String {
    format!("/home/{user}/tehas-upgrade")
}

/// The directory the instance goes to on the machine.
pub fn instance_on_machine(user: &str) -> String {
    format!("/home/{user}/.config/tehas/instance")
}

/// Put the platform, the instance and the tokens in place, then run tehas's
/// own install, as root and then as the factory's user.
pub fn install_steps(m: &Machine<'_>, ids: Ids, src: &Sources<'_>) -> Vec<Step> {
    let home = m.home();
    let platform = m.platform();
    let config = format!("{home}/.config/tehas");
    let instance = instance_on_machine(m.user);
    let owner = format!("{}:{}", m.user, m.user);
    let uid = ids.uid.to_string();
    let gid = ids.gid.to_string();
    let root = |args: &[&str]| m.root(args);
    let push = |from: &Path, to: &str, mode: &str| {
        vec![
            "file".into(),
            "push".into(),
            from.display().to_string(),
            format!("{}{to}", m.name),
            "--uid".into(),
            uid.clone(),
            "--gid".into(),
            gid.clone(),
            "--mode".into(),
            mode.into(),
        ]
    };
    let incus = |what: &str, args: Vec<String>| Step {
        what: what.to_owned(),
        program: "incus",
        args,
        unless: None,
        wait_only: false,
    };
    // As the factory's user, with its systemd user manager reachable: the
    // install enables the dispatcher's timer. runuser is no login, so the
    // cargo that bootstrap.sh put in the user's home is named on PATH: the
    // install builds tehas's programs with it.
    let runtime = format!("/run/user/{}", ids.uid);
    let path = format!(
        "PATH={}/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        m.home()
    );
    let as_user = |what: &str, cmd: &[&str]| {
        let mut args: Vec<String> = [
            "exec",
            m.name,
            "--cwd",
            &platform,
            "--env",
            &format!("XDG_RUNTIME_DIR={runtime}"),
            "--env",
            &format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus"),
            "--env",
            &path,
            "--",
            "runuser",
            "-u",
            m.user,
            "--",
        ]
        .map(str::to_owned)
        .to_vec();
        args.extend(cmd.iter().map(|a| (*a).to_owned()));
        incus(what, args)
    };

    let push_checkout = |what: &str, to: &str| {
        incus(
            what,
            vec![
                "file".into(),
                "push".into(),
                "--recursive".into(),
                src.platform.display().to_string(),
                format!("{}{to}/", m.name),
            ],
        )
    };
    let staging = staging(m.user);
    let platform_steps = if src.replace_platform {
        vec![
            incus(
                "clear the staging directory",
                root(&["rm", "-rf", "--", &staging]),
            ),
            incus(
                "make the staging directory",
                root(&["install", "-d", "-o", m.user, "-g", m.user, &staging]),
            ),
            push_checkout("push the new platform checkout", &staging),
            incus(
                "set the old checkout aside",
                root(&["mv", "-T", &platform, &format!("{staging}/old")]),
            ),
            incus(
                "put the new checkout in place",
                root(&["mv", "-T", &format!("{staging}/platform"), &platform]),
            ),
        ]
    } else {
        vec![Step {
            unless: Some(root(&["test", "-d", &format!("{platform}/.git")])),
            ..push_checkout("push the platform checkout", &format!("{home}/tehas"))
        }]
    };

    let mut steps = vec![incus(
        "make ~/tehas",
        root(&[
            "install",
            "-d",
            "-o",
            m.user,
            "-g",
            m.user,
            &format!("{home}/tehas"),
        ]),
    )];
    steps.extend(platform_steps);
    steps.extend([
        incus(
            "give the checkout to the factory user",
            root(&["chown", "-R", &owner, &platform]),
        ),
        incus(
            "make ~/.config/tehas",
            root(&[
                "install",
                "-d",
                "-m",
                "700",
                "-o",
                m.user,
                "-g",
                m.user,
                &format!("{home}/.config"),
                &config,
                &instance,
            ]),
        ),
    ]);
    for f in src.instance_files {
        let from = match (f.as_str(), src.models) {
            ("instance.env", _) => src.instance_env.to_path_buf(),
            (settings::MODELS, Some(models)) => models.to_path_buf(),
            _ => src.instance.join(f),
        };
        steps.push(incus(
            &format!("push {f}"),
            push(&from, &format!("{instance}/{f}"), "0600"),
        ));
    }
    steps.extend([
        incus(
            "point tehas at the instance",
            push(src.instance_dir, &format!("{config}/instance-dir"), "0600"),
        ),
        incus(
            "push the tokens",
            push(src.env, &format!("{config}/env"), "0600"),
        ),
        Step {
            args: [
                "exec",
                m.name,
                "--cwd",
                &platform,
                "--",
                "./bootstrap.sh",
                "root",
                m.user,
            ]
            .map(str::to_owned)
            .to_vec(),
            ..incus("bootstrap.sh root", Vec::new())
        },
        as_user("bootstrap.sh user", &["./bootstrap.sh", "user"]),
        as_user("bootstrap.sh check", &["./bootstrap.sh", "check"]),
        as_user("install.sh", &["./install.sh"]),
        as_user("install.sh --check", &["./install.sh", "--check"]),
    ]);
    steps
}

/// The factory's `instance.env` with its size's concurrency. tehas sources
/// the file as shell, so the last line wins; settings refuse the variable in
/// the repository's copy, so there is no other to win over.
pub fn instance_env(text: &str, concurrency: u32) -> String {
    let mut out = text.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!(
        "# Set by industry from the factory's size.\nTEHAS_TICKET_CONCURRENCY={concurrency}\n"
    ));
    out
}

/// Run `steps` in order. Stops at the first that fails and says which.
pub fn run_steps<R: Runner>(
    runner: &R,
    steps: &[Step],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    for step in steps {
        if let Some(check) = &step.unless {
            let there = runner.ask("incus", check).is_ok_and(|o| o.ok());
            if there {
                say(&format!("{}: already done", step.what));
                continue;
            }
        }
        say(&step.what);
        let out = runner
            .run(step.program, &step.args)
            .map_err(|e| format!("{}: {e}", step.what))?;
        if !out.ok() && !step.wait_only {
            return Err(format!("{}: {}", step.what, out.failure()));
        }
    }
    Ok(())
}

/// The user's ids on the machine.
pub fn ids<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<Ids, String> {
    let read = |flag: &str| -> Result<u32, String> {
        let out = runner
            .ask("incus", &m.root(&["id", flag, m.user]))
            .map_err(|e| e.to_string())?;
        if !out.ok() {
            return Err(format!("id {flag} {}: {}", m.user, out.failure()));
        }
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .map_err(|_| format!("id {flag} {}: not a number", m.user))
    };
    Ok(Ids {
        uid: read("-u")?,
        gid: read("-g")?,
    })
}

/// The tokens every factory gets, in industry's secrets.
pub const SHARED: &str = "industry.env";

/// A tokens file in `secrets`, or none when there is none. One that is
/// there must be a file only its owner can read, outside this repository
/// (rule 5).
fn tokens_file(secrets: &Path, repo: &Path, file: &str) -> Result<Option<PathBuf>, String> {
    let path = secrets.join(file);
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !meta.is_file() {
        return Err(format!("{}: not a file", path.display()));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{}: readable by others; chmod 600 it",
            path.display()
        ));
    }
    let (Ok(at), Ok(repo)) = (path.canonicalize(), repo.canonicalize()) else {
        return Err(format!("{}: cannot resolve the path", path.display()));
    };
    if at.starts_with(&repo) {
        return Err(format!(
            "{}: inside the repository; tokens are kept outside it",
            path.display()
        ));
    }
    Ok(Some(at))
}

/// The name a `KEY=value` line sets, with or without `export`.
fn sets(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line);
    let (name, _) = line.split_once('=')?;
    let name = name.trim();
    (!name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .then_some(name)
}

/// The shared tokens with the factory's own over them: a line of `shared`
/// that sets a name `own` sets too is left out.
pub fn merge_tokens(shared: &str, own: &str) -> String {
    let overridden: Vec<&str> = own.lines().filter_map(sets).collect();
    let mut out: String = shared
        .lines()
        .filter(|l| sets(l).is_none_or(|n| !overridden.contains(&n)))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str(own);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// What of the tokens reaches factory `name`. Nothing named `INDUSTRY_*`:
/// those are industry's own, the real model tokens and every factory's
/// gateway key among them. A factory that goes through the gateway gets
/// its own key as `TEHAS_MODEL_KEY_GATEWAY` and no other model token.
pub fn factory_tokens(tokens: &str, name: &str, via_gateway: bool) -> Result<String, String> {
    let key_env = settings::gateway_key_env(name);
    let key = tokens
        .lines()
        .filter(|l| sets(l) == Some(key_env.as_str()))
        .filter_map(|l| l.split_once('='))
        .map(|(_, v)| v.trim().trim_matches(['"', '\'']).to_owned())
        .next_back();
    let mut out: String = tokens
        .lines()
        .filter(|l| match sets(l) {
            Some(n) if settings::is_industry_env(n) => false,
            Some(n) if via_gateway && n.starts_with("TEHAS_MODEL_KEY_") => false,
            _ => true,
        })
        .map(|l| format!("{l}\n"))
        .collect();
    if via_gateway {
        let key =
            key.ok_or_else(|| format!("no gateway key: set {key_env} in industry's secrets"))?;
        if key.len() < settings::GATEWAY_KEY_MIN || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!(
                "{key_env}: a gateway key is at least {} characters with no spaces",
                settings::GATEWAY_KEY_MIN
            ));
        }
        out.push_str(&format!("{}={key}\n", settings::GATEWAY_KEY));
    }
    Ok(out)
}

/// Industry's `models.json` for a factory in `pool`: every provider at the
/// gateway's endpoint for the pool, with the factory's gateway key. No
/// backup endpoint: failover between a pool's servers is the gateway's.
pub fn gateway_models(models: &str, url: &str, pool: &str) -> Result<String, String> {
    let mut v: serde_json::Value =
        serde_json::from_str(models).map_err(|e| format!("{}: {e}", settings::MODELS))?;
    let providers = v
        .get_mut("providers")
        .and_then(|p| p.as_object_mut())
        .ok_or_else(|| format!("{}: no providers", settings::MODELS))?;
    for p in providers.values_mut() {
        let p = p
            .as_object_mut()
            .ok_or_else(|| format!("{}: a provider is not an object", settings::MODELS))?;
        p.insert("baseUrl".into(), format!("{url}/{pool}/v1").into());
        p.insert(
            "apiKey".into(),
            format!("${}", settings::GATEWAY_KEY).into(),
        );
        p.remove("backupBaseUrl");
        p.remove("backupApiKey");
    }
    let mut text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// The factory's tokens: `<secrets>/industry.env`, which every factory
/// gets, with `<secrets>/<project>.env` over it. At least one must be there.
pub fn tokens(secrets: &Path, repo: &Path, name: &str) -> Result<String, String> {
    let shared = tokens_file(secrets, repo, SHARED)?;
    let own = tokens_file(secrets, repo, &format!("{name}.env"))?;
    if shared.is_none() && own.is_none() {
        return Err(format!(
            "no tokens: put them in {}/{SHARED}, or {}/{name}.env for this factory alone",
            secrets.display(),
            secrets.display()
        ));
    }
    let read = |p: Option<PathBuf>| match p {
        Some(p) => std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display())),
        None => Ok(String::new()),
    };
    Ok(merge_tokens(&read(shared)?, &read(own)?))
}

/// Make or bring up to date the machine of factory `name`.
pub fn create<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    install(runner, settings, repo, secrets, name, false, say)
}

/// `create`, and with `replace_platform` the checkout at the factory's tag
/// put in place of the one on the machine.
pub fn install<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
    replace_platform: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let f = settings
        .factories
        .get(name)
        .ok_or_else(|| format!("no factory {name} in {}/factories", repo.display()))?;
    let size = settings
        .sizes
        .get(&f.size)
        .ok_or_else(|| format!("{name}: no size {}", f.size))?;
    let settings::Backend::Incus {
        user,
        platform,
        image,
    } = &settings.backend;
    let via_gateway = !f.has_own_models();
    let models = match (&settings.gateway, via_gateway) {
        (_, false) => None,
        (Some(g), true) => Some(gateway_models(&g.models, &g.url, &f.pool)?),
        (None, true) => {
            return Err(format!(
                "{name} has no models.json and industry.toml has no [gateway]"
            ));
        }
    };
    let tokens = factory_tokens(&tokens(secrets, repo, name)?, name, via_gateway)?;
    let mut instance_files: Vec<String> = settings::FACTORY_FILES
        .into_iter()
        .filter(|file| *file != "factory.toml" && f.dir.join(file).is_file())
        .map(str::to_owned)
        .collect();
    if via_gateway {
        instance_files.push(settings::MODELS.to_owned());
    }
    let m = Machine {
        name,
        user,
        image,
        cpus: size.cpus,
        memory_gib: size.memory_gib,
    };

    let work = Scratch::new(name).map_err(|e| format!("a scratch directory: {e}"))?;
    let checkout = work.0.join("platform");
    let instance_dir = work.0.join("instance-dir");
    std::fs::write(&instance_dir, format!("{}\n", instance_on_machine(user)))
        .map_err(|e| format!("{}: {e}", instance_dir.display()))?;
    // Only the owner can read the merged tokens, in a directory only the
    // owner can enter, removed when the run ends.
    let env = work.0.join("env");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&env)
        .and_then(|mut file| file.write_all(tokens.as_bytes()))
        .map_err(|e| format!("{}: {e}", env.display()))?;
    let models_file = match &models {
        Some(text) => {
            let path = work.0.join(settings::MODELS);
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            Some(path)
        }
        None => None,
    };
    let repo_env = f.dir.join("instance.env");
    let env_text =
        std::fs::read_to_string(&repo_env).map_err(|e| format!("{}: {e}", repo_env.display()))?;
    let instance_env_file = work.0.join("instance.env");
    std::fs::write(
        &instance_env_file,
        instance_env(&env_text, size.concurrency),
    )
    .map_err(|e| format!("{}: {e}", instance_env_file.display()))?;
    say(&format!("clone the platform at {}", f.tag));
    let clone: Vec<String> = [
        "clone",
        "--quiet",
        "--branch",
        &f.tag,
        "--",
        platform,
        &checkout.display().to_string(),
    ]
    .map(str::to_owned)
    .to_vec();
    let out = runner
        .run("git", &clone)
        .map_err(|e| format!("clone the platform: {e}"))?;
    if !out.ok() {
        return Err(format!("clone the platform: {}", out.failure()));
    }

    run_steps(runner, &machine_steps(&m), say)?;
    let ids = ids(runner, &m)?;
    let src = Sources {
        platform: &checkout,
        instance: &f.dir,
        instance_files: &instance_files,
        instance_env: &instance_env_file,
        models: models_file.as_deref(),
        instance_dir: &instance_dir,
        env: &env,
        replace_platform,
    };
    run_steps(runner, &install_steps(&m, ids, &src), say)
}

/// A directory of this run's own, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> io::Result<Scratch> {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "industry-create-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        // Made new, never one found there: it gets the tokens' neighbours.
        std::fs::create_dir(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
