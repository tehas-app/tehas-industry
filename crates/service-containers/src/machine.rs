//! A service container's steps and questions on the machine port: runs as
//! root or as a user, each bounded ([`provision::bounds`]), the probes that
//! skip them, its files put from their bodies, its programs put in place
//! and its launch. A container is named by its [`Service`], and the port's
//! adapter writes every line.

use std::path::Path;
use std::time::Duration;

use provision::create::{ASK_BOUND, ISOLATED, MachineAct, Runner, Step, boot_step};
use provision::{
    APT_BOUND, EnvName, GuestCommand, GuestFile, GuestPath, HostPath, Keep, MachineSpec, Machines,
    Mode, Nic, Owner, ProgramName, PutFile, Run, STEP_BOUND, Secret, Service, Target, UserName,
    Who,
};

use crate::workshop::Put;

/// A step or a run, or why its words cannot be one: a NUL, a relative path.
pub(crate) type Built<T> = Result<T, String>;

fn bad(what: &str) -> impl Fn(provision::Invalid) -> String + '_ {
    move |e| format!("{what}: {e}")
}

fn command(cmd: &[&str]) -> Built<GuestCommand> {
    let (program, args) = cmd.split_first().ok_or("a command names a program")?;
    GuestCommand::new(program, args).map_err(|e| e.to_string())
}

/// `cmd` as root, asked as a question is: its output, within the bound on
/// a question.
pub(crate) fn root(cmd: &[&str]) -> Built<Run> {
    Ok(Run::new(Who::Root, command(cmd)?, ASK_BOUND))
}

/// `cmd` as `user` in `cwd`, asked as a question is. runuser is no login,
/// so `env` names the user's home and name.
pub(crate) fn as_user(user: &str, cwd: &str, env: &[(&str, &str)], cmd: &[&str]) -> Built<Run> {
    let what = cmd.first().copied().unwrap_or_default();
    let env = env
        .iter()
        .map(|(k, v)| Ok((EnvName::new(k).map_err(bad(what))?, (*v).to_owned())))
        .collect::<Built<Vec<_>>>()?;
    Ok(Run {
        who: Who::User {
            name: UserName::new(user).map_err(bad(what))?,
            session: None,
        },
        cwd: Some(GuestPath::new(cwd).map_err(bad(what))?),
        env,
        ..root(cmd)?
    })
}

/// `run` in `on` as a step, its output on the terminal, ended at `bound`
/// and in the machine a little before.
pub(crate) fn step(what: &str, on: Service, run: Run, bound: Duration) -> Built<Step> {
    Step::machine(
        what,
        on.name(),
        MachineAct::Exec(Run {
            keep: Keep::Stream,
            ..run
        }),
    )
    .within(bound)
}

/// `cmd` as root in `on`, a step of [`STEP_BOUND`].
pub(crate) fn in_root(what: &str, on: Service, cmd: &[&str]) -> Built<Step> {
    step(what, on, root(cmd)?, STEP_BOUND)
}

/// The package index of `on` refreshed, a step of [`APT_BOUND`].
pub(crate) fn apt_update(on: Service) -> Built<Step> {
    step(
        "refresh the package index",
        on,
        root(&["apt-get", "update", "-q"])?,
        APT_BOUND,
    )
}

/// `packages` installed in `on` with no question asked and nothing it
/// only recommends, a step of [`APT_BOUND`]. A file of the package's that a
/// person changed is kept, and another install under way is waited for.
pub(crate) fn apt_install(what: &str, on: Service, packages: &[&str]) -> Built<Step> {
    let mut cmd = vec!["apt-get", "install", "-y", "-q", "--no-install-recommends"];
    cmd.extend(["-o", "DPkg::Lock::Timeout=300"]);
    cmd.extend(["-o", "Dpkg::Options::=--force-confdef"]);
    cmd.extend(["-o", "Dpkg::Options::=--force-confold"]);
    cmd.extend_from_slice(packages);
    let quiet = EnvName::new("DEBIAN_FRONTEND").map_err(bad(what))?;
    let run = Run {
        env: vec![(quiet, "noninteractive".to_owned())],
        ..root(&cmd)?
    };
    step(what, on, run, APT_BOUND)
}

/// The host's directory at `from`, pushed into `to` in `on` as it is: a
/// folder of root's.
pub(crate) fn push(what: &str, on: Service, from: &Path, to: &str) -> Built<Step> {
    push_tree(what, on, from, to, None)
}

/// The host's file or directory at `from`, written into `to` in `on` by
/// `user`, whose folder it is.
pub(crate) fn push_as(what: &str, on: Service, user: &str, from: &Path, to: &str) -> Built<Step> {
    let owner = Owner::User(UserName::new(user).map_err(bad(what))?);
    push_tree(what, on, from, to, Some(owner))
}

fn push_tree(what: &str, on: Service, from: &Path, to: &str, owner: Option<Owner>) -> Built<Step> {
    Ok(Step::machine(
        what,
        on.name(),
        MachineAct::Push {
            from: HostPath::new(from).map_err(bad(what))?,
            to: GuestFile {
                path: GuestPath::new(to).map_err(bad(what))?,
                owner,
                mode: None,
                alone: false,
                after_setup: false,
            },
            tree: true,
        },
    ))
}

/// Skipped when `probe` exits 0 in `on`.
pub(crate) fn unless(s: Step, on: Service, probe: Run) -> Step {
    s.unless_in(on.name(), probe)
}

/// A directory of `owner`'s, its group's of the same name, in `on`, made by
/// root in a folder of root's.
pub(crate) fn dir_in(on: Service, owner: &str, path: &str, mode: &str) -> Built<Step> {
    dir_of(on, owner, owner, path, mode)
}

/// A directory of `owner` and `group` in `on`.
pub(crate) fn dir_of(on: Service, owner: &str, group: &str, path: &str, mode: &str) -> Built<Step> {
    Ok(unless(
        in_root(
            &format!("make {path}"),
            on,
            &["install", "-d", "-m", mode, "-o", owner, "-g", group, path],
        )?,
        on,
        root(&["test", "-d", path])?,
    ))
}

/// `p` written in `on`: root's by root, and a user's by that user.
pub(crate) fn put_in(on: Service, p: &Put) -> Built<Step> {
    let owner = if p.owner == "root" {
        Owner::Root
    } else {
        Owner::User(UserName::new(&p.owner).map_err(bad(&p.path))?)
    };
    put_as(on, p, owner)
}

/// `p`, root's and read through `group`, written in `on`.
pub(crate) fn put_read(on: Service, p: &Put, group: &str) -> Built<Step> {
    if p.owner != "root" {
        return Err(format!("{}: a file read through a group is root's", p.path));
    }
    put_as(
        on,
        p,
        Owner::Group(UserName::new(group).map_err(bad(&p.path))?),
    )
}

fn put_as(on: Service, p: &Put, owner: Owner) -> Built<Step> {
    let mode =
        u32::from_str_radix(p.mode, 8).map_err(|_| format!("{}: mode {}", p.path, p.mode))?;
    let to = PutFile {
        path: GuestPath::new(&p.path).map_err(bad(&p.path))?,
        owner,
        mode: Mode::new(mode).map_err(bad(&p.path))?,
        alone: false,
    };
    Ok(Step::machine(
        &format!("write {}", p.path),
        on.name(),
        MachineAct::Put {
            to,
            body: Secret::new(p.text.clone()),
        },
    ))
}

/// `program` from `bin` as `/usr/local/bin/<installed>` in `on`, put in place
/// by a rename: the service may be running it, and a rename leaves either
/// the old program or the new one.
pub(crate) fn install(on: Service, bin: &Path, program: &str, installed: &str) -> Built<Step> {
    let what = format!("push {program}");
    Ok(Step::machine(
        &what,
        on.name(),
        MachineAct::InstallProgram {
            from: HostPath::new(&bin.join(program)).map_err(bad(&what))?,
            name: ProgramName::new(installed).map_err(bad(&what))?,
        },
    ))
}

/// `on`, which is there, running and booted as [`boot_step`] tells it.
pub(crate) fn started_steps(on: Service, what: &str) -> Built<Vec<Step>> {
    let n = on.name();
    Ok(vec![
        unless(
            Step::machine(what, n, MachineAct::Start),
            on,
            root(&["true"])?,
        ),
        boot_step(n),
    ])
}

/// `on` launched as `spec`, running, booted as [`boot_step`] tells it, with
/// its own network device, port isolated.
pub(crate) fn isolated_steps(on: Service, spec: MachineSpec) -> Built<Vec<Step>> {
    let n = on.name();
    let mut steps = vec![Step::machine(
        &format!("make the container {n}"),
        n,
        MachineAct::Launch(spec),
    )];
    steps.extend(started_steps(on, "start it")?);
    steps.extend([
        // A container made by hand, or before isolation, gets it too.
        Step::machine(
            "give the container its own network device",
            n,
            MachineAct::SetNic(ISOLATED),
        )
        .unless_nic(n, None),
        Step::machine(
            "isolate it from the factories",
            n,
            MachineAct::SetNic(ISOLATED),
        )
        .unless_nic(n, Some(ISOLATED)),
    ]);
    Ok(steps)
}

/// The device `on` keeps: isolated, at `address` and filtered there.
pub(crate) fn pinned(address: std::net::Ipv4Addr) -> Nic {
    Nic {
        ipv4: Some(address),
        ipv4_filtered: true,
        ..ISOLATED
    }
}

/// What `run` printed in `on`, trimmed, when it exited 0.
pub(crate) fn asked<R: Runner>(r: &R, on: Service, run: &Run) -> Option<String> {
    r.machines()
        .exec(&Target::Service(on), run)
        .ok()
        .filter(|ran| ran.ended.ok())
        .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned())
}

/// Whether `run` exits 0 in `on`.
pub(crate) fn holds<R: Runner>(r: &R, on: Service, run: &Run) -> bool {
    r.machines()
        .exec(&Target::Service(on), run)
        .is_ok_and(|ran| ran.ended.ok())
}

/// The file at `path` in `on`, trimmed: None when it is not there, and why
/// not when it cannot be read.
pub(crate) fn read<R: Runner>(r: &R, on: Service, path: &str) -> Built<Option<String>> {
    let p = GuestPath::new(path).map_err(|e| e.to_string())?;
    r.machines()
        .read(&Target::Service(on), &p)
        .map(|got| got.map(|b| String::from_utf8_lossy(&b).trim().to_owned()))
        .map_err(|e| e.to_string())
}
