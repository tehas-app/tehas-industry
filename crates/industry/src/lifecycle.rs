//! `drain`, `undrain`, `upgrade`, `start`, `stop` and `destroy` on the
//! `incus` backend (spec, "Backends"). A drain is tehas's own, `tehas
//! drain`, and never stops a cycle (AGENTS.md rule 3). The machine is
//! upgraded, stopped or destroyed only once its factory is drained and no
//! cycle runs.

use std::path::Path;

use factory_api::{Api, Drain, LimitShow};

use crate::backend::{Backend, Output};
use crate::create::{self, Runner, as_user, ids, install, run_steps, staging};
use crate::edit::{self, FactoryChange};

/// How long one `tehas drain --wait` waits. The backend's `RUN_TIMEOUT` covers
/// the whole call, and while a cycle runs tehas waits all of this, so what is
/// left must cover `incus`, `runuser` and tehas's start. The drain loop asks
/// again until no cycle runs, so a shorter wait means more calls, not a
/// shorter drain.
pub const DRAIN_WAIT: u32 = 5;

/// The reason `tehas drain` gives its limit.
const DRAINING: &str = "draining";

/// The state of a factory's machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Machine {
    Missing,
    Running,
    Stopped,
}

/// Ask Incus for the state of `name`'s machine.
pub fn machine<R: Runner>(runner: &R, name: &str) -> Result<Machine, String> {
    let out = runner
        .ask(
            "incus",
            &["query".to_owned(), format!("/1.0/instances/{name}/state")],
        )
        .map_err(|e| e.to_string())?;
    if !out.ok() {
        // Any other failure is not taken to mean the machine is gone.
        if out.stderr.contains("not found") {
            return Ok(Machine::Missing);
        }
        return Err(format!("the machine's state: {}", out.failure()));
    }
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("the machine's state: {e}"))?;
    match v["status"].as_str() {
        Some("Running") => Ok(Machine::Running),
        Some("Stopped") => Ok(Machine::Stopped),
        other => Err(format!(
            "the machine's state: {other:?} is neither running nor stopped"
        )),
    }
}

async fn tehas<B: Backend>(backend: &B, name: &str, args: &[&str]) -> Result<Output, String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    backend
        .run(name, &args)
        .await
        .map_err(|e| format!("tehas {}: {e}", args[0]))
}

fn issues(running: &[u64]) -> String {
    running
        .iter()
        .map(|i| format!("#{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A limit the factory holds until it is cleared.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    No,
    Drain,
    /// A person's, with its reason.
    Person(String),
}

async fn held<B: Backend>(backend: &B, name: &str) -> Result<Held, String> {
    let out = tehas(backend, name, &["limit", "--json"]).await?;
    if !out.ok() {
        return Err(format!("tehas limit: {}", out.failure()));
    }
    let shown = LimitShow::parse(&String::from_utf8_lossy(&out.stdout))
        .map_err(|e| format!("tehas limit: {e}"))?;
    Ok(match shown.limit.reason {
        _ if !shown.limit.lasts() => Held::No,
        Some(r) if r == DRAINING => Held::Drain,
        r => Held::Person(r.unwrap_or_else(|| "no reason".to_owned())),
    })
}

fn person(reason: &str) -> String {
    format!(
        "it holds a limit a person set until cleared ({reason:?}); a drain would replace it, so clear it on the factory first"
    )
}

/// Drain the factory and wait until no cycle runs. The drain lasts until
/// `undrain`, so stopping this command leaves it in place.
pub async fn drain<B: Backend>(
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if let Held::Person(reason) = held(backend, name).await? {
        return Err(person(&reason));
    }
    let wait = DRAIN_WAIT.to_string();
    let mut last: Option<Vec<u64>> = None;
    loop {
        let out = tehas(backend, name, &["drain", "--wait", &wait, "--json"]).await?;
        // 1 is "cycles still run", with the same answer.
        if !matches!(out.status, Some(0 | 1)) {
            return Err(format!("tehas drain: {}", out.failure()));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let d = Drain::parse(&text).map_err(|e| format!("tehas drain: {e}"))?;
        if d.drained {
            say("drained: no cycle runs, and none starts until undrain");
            return Ok(());
        }
        if last.as_ref() != Some(&d.running) {
            say(&format!(
                "draining; waiting for {} to finish",
                issues(&d.running)
            ));
            last = Some(d.running);
        }
    }
}

/// Clear a drain, so the loop sets the factory's limits again. A limit
/// set until cleared for another reason is a person's, and is left alone.
pub async fn undrain<B: Backend>(
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    match held(backend, name).await? {
        Held::No => {
            say("not drained");
            Ok(())
        }
        Held::Person(reason) => Err(format!(
            "its limit lasts until cleared but is not a drain ({reason:?}); a person set it, so clear it on the factory"
        )),
        Held::Drain => {
            let out = tehas(backend, name, &["limit", "clear"]).await?;
            if !out.ok() {
                return Err(format!("tehas limit clear: {}", out.failure()));
            }
            say("undrained: the loop sets its limits again");
            Ok(())
        }
    }
}

/// The release tag the factory runs, from `tehas api --json`.
async fn installed_tag<B: Backend>(backend: &B, name: &str) -> Result<Option<String>, String> {
    let out = tehas(backend, name, &["api", "--json"]).await?;
    if !out.ok() {
        return Err(format!("tehas api: {}", out.failure()));
    }
    let api =
        Api::parse(&String::from_utf8_lossy(&out.stdout)).map_err(|e| format!("tehas api: {e}"))?;
    Ok(api.tehas)
}

/// What `upgrade` acts on.
#[derive(Clone, Copy)]
pub struct Upgrade<'a> {
    pub repo: &'a Path,
    pub secrets: &'a Path,
    pub name: &'a str,
    pub no_drain: bool,
    /// `--tag`: the tag to move to. It goes into the factory's
    /// `factory.toml` before anything touches the machine.
    pub tag: Option<&'a str>,
}

/// `factories/<name>/factory.toml`, as the settings checkout names it.
fn factory_file(name: &str) -> String {
    format!("factories/{name}/factory.toml")
}

/// Why `upgrade` stopped. A value industry cannot use is told apart from a
/// failure on the way, so the command exits 78 for them rather than 1: the
/// settings were not written and no machine was touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// `--tag` is not a release tag, or `factories/<name>/factory.toml`
    /// holds a change that is not committed. Exit 78, as for any setting
    /// industry cannot use. A `git status` that fails is not this: it comes
    /// back as `Stop::Failed`, exit 1. The check looks at that one file, and
    /// git reports a new `factories/<name>/factory.toml` that is not tracked
    /// yet as a change, so such a file trips the refusal too.
    Settings(String),
    /// The factory or its machine refused the move. Exit 1.
    Failed(String),
}

/// Refuse while `file` has a change that is not committed in the settings
/// checkout. Industry never commits, so it refuses instead: `industry-pull`
/// runs `git pull --ff-only`, and a checkout it cannot move is left as it
/// is, so a dirty file blocks every later settings pull.
fn checkout_is_clean<R: Runner>(runner: &R, repo: &Path, file: &str) -> Result<(), Stop> {
    let repo_text = repo.display().to_string();
    let out = runner
        .ask(
            "git",
            &[
                "-C".to_owned(),
                repo_text.clone(),
                "status".to_owned(),
                "--porcelain".to_owned(),
                "--".to_owned(),
                file.to_owned(),
            ],
        )
        .map_err(|e| Stop::Failed(e.to_string()))?;
    if !out.ok() {
        return Err(Stop::Failed(format!(
            "cannot check {file}: git status in {repo_text} failed: {}",
            out.failure()
        )));
    }
    if !out.stdout.is_empty() {
        return Err(Stop::Settings(format!(
            "{file} has changes that are not committed in {repo_text}; commit them or put them back first, as industry-pull leaves a checkout it cannot fast-forward as it is"
        )));
    }
    Ok(())
}

/// `--tag`: write the new tag into the factory's `factory.toml`. `edit::set`
/// loads the settings again, so a change that leaves them malformed is put
/// back and the machine is never touched for it.
fn bump_tag<R: Runner>(
    runner: &R,
    repo: &Path,
    name: &str,
    tag: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    if !settings::is_tag(tag) {
        return Err(Stop::Settings(format!(
            "--tag {tag:?} is not a release tag like v0.9.0"
        )));
    }
    let file = factory_file(name);
    checkout_is_clean(runner, repo, &file)?;
    edit::set(
        repo,
        name,
        &FactoryChange {
            tag: Some(tag.to_owned()),
            ..FactoryChange::default()
        },
    )
    .map_err(Stop::Settings)?;
    say(&format!("{file} now says {tag}"));
    Ok(())
}

/// Move the factory to the tag in its `factory.toml`: drain, move tehas to
/// that tag, run tehas's install again as `create` does, check the factory
/// reports the tag, then undrain. From a release the move is tehas's own
/// `tehas update --to`, run on the machine as the factory's user, which
/// downloads and checks the release itself; from a checkout, a checkout at
/// that tag is put in place of the one on the machine. A factory drained
/// before the upgrade stays drained. Any failure leaves it drained, and
/// says where it stopped.
///
/// With `tag` (`--tag`) the factory's `factory.toml` is bumped to it first,
/// and the machine then follows the file: factory.toml is the key. A
/// `factory.toml` with changes that are not committed is refused before
/// anything is written, and a bump is left for the owner to commit. Both
/// that refusal and a `--tag` that is not a release tag say so as
/// `Stop::Settings`, which the command exits 78 for.
///
/// With `no_drain` no drain, undrain or limit call is made and any limit is
/// left as it is. Only `tehas update --to` runs, then the tag check: tehas's
/// update does not stop a cycle, and the install would run `tehas setup`
/// under running cycles. Instance or token changes then need a `factory
/// create`, and a release that needs a drain must not use this flag. It
/// takes a release source only. A failure adds no drain.
pub async fn upgrade<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    target: Upgrade<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let Upgrade {
        repo, name, tag, ..
    } = target;
    settings.factories.get(name).ok_or_else(|| {
        Stop::Settings(format!("no factory {name} in {}/factories", repo.display()))
    })?;
    if let Some(tag) = tag {
        bump_tag(runner, repo, name, tag, say)?;
    }
    // The machine follows factory.toml, so the settings are read again after
    // a bump: `install` takes the tag from them too.
    let current = match tag {
        Some(_) => settings::load(repo)
            .map_err(|p| Stop::Settings(format!("the settings now say:\n{p}")))?,
        None => settings.clone(),
    };
    let to = match tag {
        Some(tag) => tag,
        None => current
            .factories
            .get(name)
            .ok_or_else(|| {
                Stop::Settings(format!("no factory {name} in {}/factories", repo.display()))
            })?
            .tag
            .as_str(),
    };
    let done = move_at(runner, backend, &current, target, to, say)
        .await
        .map_err(Stop::Failed);
    if let Some(tag) = tag {
        // Nothing here commits a settings change (AGENTS.md rule 6), and the
        // bump stands whatever the machine did next: the reminder is said on
        // the failure path too, so a person is not left to remember an
        // earlier line.
        say(&format!(
            "{} now says {tag} and is not committed: review it with git diff, commit it and open a pull request",
            factory_file(name)
        ));
    }
    done
}

/// The machine part of `upgrade`, to the tag `to`. Everything it fails on is
/// the factory or its machine refusing the move, never a setting industry
/// cannot read.
async fn move_at<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    target: Upgrade<'_>,
    to: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let Upgrade {
        repo,
        secrets,
        name,
        no_drain,
        ..
    } = target;
    let f = settings
        .factories
        .get(name)
        .ok_or_else(|| format!("no factory {name} in {}/factories", repo.display()))?;
    let settings::Backend::Incus {
        user,
        image,
        source,
    } = &settings.backend;
    let from = installed_tag(backend, name).await?;
    if from.as_deref() == Some(to) {
        say(&format!("already at {to}"));
        return Ok(());
    }
    if no_drain && !matches!(source, settings::Source::Release { .. }) {
        return Err("--no-drain needs a factory installed from a release".to_owned());
    }
    // Before the drain: the install at the end would refuse it anyway, with
    // the factory drained and moved. Without a drain there is no install.
    if !no_drain {
        create::pool_has_servers(settings, f)?;
    }
    let stays = if no_drain {
        ""
    } else {
        "; the factory stays drained"
    };
    let before = if no_drain {
        Held::No
    } else {
        held(backend, name).await?
    };
    if let Held::Person(reason) = &before {
        return Err(person(reason));
    }
    say(&format!(
        "upgrade from {} to {to}",
        from.as_deref().unwrap_or("an untagged checkout"),
    ));
    if !no_drain {
        drain(backend, name, say).await?;
    }
    if let settings::Source::Release { .. } = source {
        // The size is only for the Machine; nothing here changes it.
        let size = settings
            .sizes
            .get(&f.size)
            .ok_or_else(|| format!("{name}: no size {}", f.size))?;
        let m = create::Machine {
            name,
            user,
            image,
            cpus: size.cpus,
            memory_gib: size.memory_gib,
        };
        let ids = ids(runner, &m).map_err(|e| format!("{e}{stays}"))?;
        if !no_drain {
            // tehas builds the image on the instance files it has, and
            // `tehas update --to` is where the image is built, so the files
            // go in first: an `instance.env` change is in the image the
            // upgrade builds, not the one it left behind. The same list and
            // the same source files as the install, from one function. The
            // install pushes them again afterwards.
            //
            // The machine's own files are copied aside first, as the install
            // does before it pushes: tehas reads the instance on every
            // command, so when the update fails and the upgrade stops here,
            // the factory that stays drained still has what it ran on.
            let kept = create::previous(runner, &m, ids).map_err(|e| format!("{e}{stays}"))?;
            run_steps(runner, &create::keep_steps(&m, ids, &kept), say)
                .map_err(|e| format!("{e}{stays}"))?;
            let files = create::prepare_instance_files(settings, name)
                .map_err(|e| format!("{e}{stays}"))?;
            // The sources live in a directory of this run's own, removed when
            // `files` is dropped: the pushes read them, so the value lives to
            // the end of this block.
            let pushed = run_steps(
                runner,
                &create::instance_file_steps(&m, ids, &files.files),
                say,
            );
            pushed.map_err(|e| format!("{e}{stays}"))?;
        }
        // tehas update downloads the release with gh, signed in as the bot.
        // A login shell is signed in through tehas's env.sh: with the app's
        // token when the instance names an app, else with GH_TOKEN from
        // ~/.config/tehas/env. runuser is no login, so the step reads env.sh
        // first. Nothing secret is on the command line; the user and the tag
        // are checked names.
        let home = m.home();
        let script = format!(
            ". {home}/tehas/env.sh; exec {}/bin/tehas update --to {to}",
            m.current(),
        );
        let step = as_user(
            &m,
            ids,
            &home,
            &format!("tehas update --to {to}"),
            &["bash", "-c", &script],
        );
        run_steps(runner, &[step], say).map_err(|e| format!("{e}{stays}"))?;
    }
    if !no_drain {
        install(runner, settings, repo, secrets, name, true, say)
            .map_err(|e| format!("{e}{stays}"))?;
    }
    let now = installed_tag(backend, name).await?;
    if now.as_deref() != Some(to) {
        return Err(format!(
            "tehas reports {}, not {to}{stays}",
            now.as_deref().unwrap_or("no tag"),
        ));
    }
    if let settings::Source::Checkout { .. } = source {
        let staged = staging(user);
        let out = runner
            .ask(
                "incus",
                &["exec", name, "--", "rm", "-rf", "--", &staged].map(str::to_owned),
            )
            .map_err(|e| e.to_string())?;
        if !out.ok() {
            say(&format!(
                "the old checkout in {staged} was not removed: {}",
                out.failure()
            ));
        }
    }
    if no_drain {
        say(&format!("at {to}"));
        return Ok(());
    }
    if before == Held::Drain {
        say(&format!(
            "at {to}; it was drained before, so it stays drained"
        ));
        return Ok(());
    }
    say(&format!("at {to}"));
    undrain(backend, name, say).await
}

/// Fail unless the factory holds a drain and no cycle runs.
async fn drained<B: Backend>(backend: &B, name: &str) -> Result<(), String> {
    let not = || format!("not drained: run industry factory drain {name} first");
    let out = tehas(backend, name, &["status", "--json"]).await?;
    let s = out.status().map_err(|e| format!("tehas status: {e}"))?;
    if !s.limit.lasts() || s.limit.cycles != Some(0) {
        return Err(not());
    }
    // The status is the last poll's. tehas drain reads the cycles now, and
    // with the drain already held it changes nothing.
    let out = tehas(backend, name, &["drain", "--json"]).await?;
    if !matches!(out.status, Some(0 | 1)) {
        return Err(format!("tehas drain: {}", out.failure()));
    }
    let d = Drain::parse(&String::from_utf8_lossy(&out.stdout))
        .map_err(|e| format!("tehas drain: {e}"))?;
    if !d.drained {
        return Err(format!("cycles still run: {}", issues(&d.running)));
    }
    Ok(())
}

fn incus<R: Runner>(runner: &R, args: &[&str]) -> Result<(), String> {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let out = runner.ask("incus", &args).map_err(|e| e.to_string())?;
    if !out.ok() {
        return Err(format!("incus {}: {}", args[0], out.failure()));
    }
    Ok(())
}

/// Start the factory's machine. A drain held before it stopped still holds.
pub fn start<R: Runner>(runner: &R, name: &str, say: &mut impl FnMut(&str)) -> Result<(), String> {
    match machine(runner, name)? {
        Machine::Missing => Err(format!(
            "no machine: run industry factory create {name} first"
        )),
        Machine::Running => {
            say("already running");
            Ok(())
        }
        Machine::Stopped => {
            incus(runner, &["start", name])?;
            say("started; a drain it held still holds until undrain");
            Ok(())
        }
    }
}

/// Stop the factory's machine, once it is drained.
pub async fn stop<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    match machine(runner, name)? {
        Machine::Missing => Err("no machine".to_owned()),
        Machine::Stopped => {
            say("already stopped");
            Ok(())
        }
        Machine::Running => {
            drained(backend, name).await?;
            incus(runner, &["stop", name])?;
            say("stopped");
            Ok(())
        }
    }
}

/// Delete the factory's stopped machine. On Incus the disk is the
/// container's own, so it cannot be kept: `delete_disk` says the owner
/// asked for it to go too.
pub fn destroy<R: Runner>(
    runner: &R,
    name: &str,
    delete_disk: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if !delete_disk {
        return Err(
            "on incus the disk goes with the machine: say --delete-disk to destroy both".to_owned(),
        );
    }
    match machine(runner, name)? {
        Machine::Missing => {
            say("no machine; nothing to destroy");
            Ok(())
        }
        Machine::Running => Err(format!(
            "the machine runs: drain and stop it first (industry factory stop {name})"
        )),
        Machine::Stopped => {
            incus(runner, &["delete", name])?;
            say("destroyed, with its disk");
            Ok(())
        }
    }
}
