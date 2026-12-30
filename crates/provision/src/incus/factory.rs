//! How industry reaches a factory: one factory API command, run as the
//! factory's user on its machine (spec, "Backends", `run`). The trait and
//! the handle over it are factory-api's ([`factory_api::factory`]); this is
//! the machine's side, Incus.

use std::io;
use std::process::Stdio;
use std::time::Duration;

use bounded::plain;
use factory_api::factory::REFRESH_TIMEOUT;
use factory_api::{PluginStand, RunningPlugin};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::Command;

use super::argv::{self, PROGRAM, RUNUSER};
use crate::create::{self, Machine, Runner};
use crate::machines::{
    ANSWER_MAX, Ended, GuestCommand, GuestPath, HISTORY_MAX, Invalid, Ran, Run, UserName, Who,
};
use crate::plugin_pack::heard;

pub use factory_api::factory::{Backend, Factory, Output};

/// The factory's disk by its own `tehas disk [--full] --json`, as the lines
/// of [`factory_api::disk`], or why it printed no reading: a command that
/// did not answer, failed, or printed what does not read. Asked only of a
/// factory whose `tehas api` names every feature industry needs,
/// [`factory_api::DISK`] among them; nothing else runs in the machine.
pub async fn read_disk<B: Backend + Sync>(
    backend: &B,
    factory: &str,
    full: bool,
) -> Result<Vec<String>, String> {
    let factory = Factory::new(backend, factory);
    let api = factory.api().await.map_err(|e| format!("tehas api: {e}"))?;
    if !api.ok() {
        return Err(format!("tehas api: {}", api.failure()));
    }
    let api = std::str::from_utf8(&api.stdout)
        .map_err(|_| "tehas api: its answer is not UTF-8".to_owned())
        .and_then(|t| factory_api::Api::parse(t.trim()).map_err(|e| format!("tehas api: {e}")))?;
    api.check_manageable()
        .map_err(|e| format!("tehas api: {e}"))?;
    let shown = format!("tehas {}", factory_api::disk::disk_args(full).join(" "));
    let out = factory
        .disk(full)
        .await
        .map_err(|e| format!("{shown}: {e}"))?;
    if !out.ok() {
        return Err(format!("{shown}: {}", out.failure()));
    }
    let text = std::str::from_utf8(&out.stdout)
        .map_err(|_| format!("{shown}: its answer is not UTF-8"))?;
    factory_api::disk::Disk::parse(text.trim())
        .map(|d| d.lines())
        .map_err(|e| format!("{shown}: {e}"))
}

/// The plugins the factory on `m` runs, by its own `tehas plugin --json`,
/// which answers by the settings it has. One that was never set up, or whose
/// release has no such command, runs none; any other that does not say is an
/// error, since a plugin that is taken for not running may lose its code.
pub(crate) fn read_running<R: Runner>(
    r: &R,
    m: &Machine<'_>,
    ids: create::Ids,
) -> Result<Vec<RunningPlugin>, String> {
    let out = ask_plugins(r, m, ids)?;
    match out.ended {
        // The exit for settings that are missing, and for ones that are broken.
        Ended::Exit(78) if !has_settings(r, m, ids)? => Ok(Vec::new()),
        Ended::Exit(78) => Err(format!(
            "{ASK_PLUGINS}: {}. Its settings on its machine, {}/instance.env or \
             ~/.config/tehas/env, do not load, so nobody can say. Put that file right there and \
             run the command again; with instance.env moved away the factory counts as one that \
             runs none",
            heard(&out.failure()),
            create::instance_on_machine(m.user)
        )),
        // The exit for a command it does not know.
        Ended::Exit(64) if !read_api(r, m, ids)?.has(LISTS_PLUGINS) => Ok(Vec::new()),
        _ => read(out, RunningPlugin::parse),
    }
}

/// The feature word of a release that has `tehas plugin`.
const LISTS_PLUGINS: &str = "plugins";

/// Whether the factory on `m` was ever given settings.
fn has_settings<R: Runner>(r: &R, m: &Machine<'_>, ids: create::Ids) -> Result<bool, String> {
    let file = format!("{}/instance.env", create::instance_on_machine(m.user));
    let cmd = ["test", "-e", &file, "-o", "-L", &file];
    let out = m
        .user_run(ids, &m.home(), &cmd)
        .and_then(|run| m.exec(r, &run))
        .map_err(|e| format!("{ASK_PLUGINS}: {}", heard(&e)))?;
    match out.ended {
        Ended::Exit(0) => Ok(true),
        Ended::Exit(1) => Ok(false),
        _ => Err(format!("{ASK_PLUGINS}: {file}: {}", heard(&out.failure()))),
    }
}

/// [`read_running`] for a push of the settings `s` to factory `f`. Where they
/// have no plugin on for it, there is none to lose, and one that does not say
/// is taken for one that runs none: a create puts it right as ever.
pub(crate) fn read_before_push<R: Runner>(
    r: &R,
    (s, f): (&settings::Settings, &settings::Factory),
    m: &Machine<'_>,
    ids: create::Ids,
) -> Result<Vec<RunningPlugin>, String> {
    let on = s.plugins.iter().any(|p| p.factories.contains(&f.name));
    read_running(r, m, ids).or_else(|e| if on { Err(e) } else { Ok(Vec::new()) })
}

/// How each plugin of the factory on `m` stands, by the same command.
pub(crate) fn read_stands<R: Runner>(
    r: &R,
    m: &Machine<'_>,
    ids: create::Ids,
) -> Result<Vec<PluginStand>, String> {
    read(ask_plugins(r, m, ids)?, PluginStand::parse)
}

const ASK_PLUGINS: &str = "ask the factory which plugins it runs";

fn ask_plugins<R: Runner>(r: &R, m: &Machine<'_>, ids: create::Ids) -> Result<Ran, String> {
    let args = factory_api::plugin_args().join(" ");
    let script = installed_tehas_script(&m.home(), &args);
    m.user_run(ids, &m.home(), &["bash", "-c", &script])
        .and_then(|run| m.exec(r, &run))
        .map_err(|e| format!("{ASK_PLUGINS}: {}", heard(&e)))
}

fn read<T>(out: Ran, parse: fn(&str) -> Result<T, factory_api::Error>) -> Result<T, String> {
    if !out.ended.ok() {
        return Err(format!("{ASK_PLUGINS}: {}", heard(&out.failure())));
    }
    let text = String::from_utf8(out.stdout).map_err(|_| format!("{ASK_PLUGINS}: not UTF-8"))?;
    parse(text.trim()).map_err(|e| format!("{ASK_PLUGINS}: {}", heard(&e.to_string())))
}

/// What the release the factory on `m` runs can do, by its `tehas api`.
pub(crate) fn read_api<R: Runner>(
    r: &R,
    m: &Machine<'_>,
    ids: create::Ids,
) -> Result<factory_api::Api, String> {
    let args = factory_api::factory::api_args().join(" ");
    let script = tehas_script(&m.home(), &args);
    let what = "ask the factory what it can do";
    let out = create::ask_as_user(r, m, ids, &m.home(), what, &["bash", "-c", &script])
        .map_err(|e| heard(&e))?;
    let text = String::from_utf8(out).map_err(|_| format!("{what}: not UTF-8"))?;
    factory_api::Api::parse(text.trim()).map_err(|e| heard(&format!("{what}: {e}")))
}

/// The tag of the release in use on the factory's machine, by the link to it
/// ([`Machine::current`]). None: no release is in use, or the link names none.
/// The factory's user can write the link, so nothing but a release's tag is
/// taken from it.
pub(crate) fn release_in_use<R: Runner>(r: &R, m: &Machine<'_>) -> Result<Option<String>, String> {
    let link = m.current();
    let what = format!("ask which release {link} is");
    let ran = m
        .ask_root(r, "readlink", &["--", &link])
        .map_err(|e| format!("{what}: {e}"))?;
    match ran.ended {
        Ended::Exit(0) => {}
        Ended::Exit(1) => return Ok(None),
        _ => return Err(format!("{what}: {}", heard(&ran.failure()))),
    }
    let to = String::from_utf8_lossy(&ran.stdout);
    let tag = to.trim_end().rsplit('/').next().unwrap_or_default();
    Ok(queue::milestone::Tag::parse(tag).map(|_| tag.to_owned()))
}

/// A shell line for a host step that runs `tehas <args>` as the factory's
/// user in `home`: its `env.sh` read first, since `runuser` is no login,
/// then the binary of the release in use, `~/tehas/current` (a link to
/// `versions/<tag>`). `args` is words with no shell meaning.
pub(crate) fn tehas_script(home: &str, args: &str) -> String {
    script_of(home, "tehas/current", args)
}

/// The installed command itself, in the factory user's `home`.
pub(crate) fn installed_tehas(home: &str) -> String {
    format!("{home}/tehas/bin/tehas")
}

/// [`tehas_script`] with the installed command, `~/tehas/bin/tehas`, which a
/// factory from a checkout has too: only a release has `~/tehas/current`.
pub(crate) fn installed_tehas_script(home: &str, args: &str) -> String {
    script_of(home, "tehas", args)
}

/// The shell line of both: `tree` is the folder in `home` with the command.
fn script_of(home: &str, tree: &str, args: &str) -> String {
    format!(". {home}/tehas/env.sh; exec {home}/{tree}/bin/tehas {args}")
}

/// The factory's user, when `reason`, the failure of a factory command run
/// through [`Incus`], is `runuser`'s own refusal of a program that is not in
/// that user's home: the backend runs `<home>/tehas/bin/tehas` through
/// `runuser`, which says it failed to execute that path, that no such file
/// is there, and exits 1. Any other exit or words, a program that is there
/// and fails among them, is not this shape.
pub(crate) fn no_program(reason: &str) -> Option<&str> {
    // Without the end of the quote where [`first_said`] took one of two lines.
    let reason = reason.strip_suffix('"').unwrap_or(reason);
    reason
        .strip_prefix("exit 1: it said \"runuser: failed to execute /home/")
        .and_then(|rest| rest.strip_suffix("/tehas/bin/tehas: No such file or directory"))
        .filter(|user| !user.is_empty() && !user.contains(['/', ' ']))
}

/// Whether `reason`, the failure of a factory command run through [`Incus`], is
/// `runuser`'s own word, at its exit 1, that the machine has no such user.
pub(crate) fn no_user(reason: &str) -> bool {
    reason
        .strip_prefix("exit 1: it said \"runuser: user ")
        .and_then(|rest| rest.split_once(" does not exist"))
        .is_some_and(|(user, _)| !user.is_empty() && !user.contains([' ', '"']))
}

/// The system part of the `PATH` a factory command run by industry gets,
/// after the factory's own `tehas/shim` and `tehas/bin`.
const FACTORY_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// A command that takes longer is taken as no answer. Reading makes no
/// network call and takes no lock, so this is generous.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(20);

/// How long `tehas read-key remove` may take. It is no read: it waits up to 10 s for
/// the lock of the factory's folder, and then brings a line of its log, the folder of
/// that, its new list and the folder of this to the disk, one after the other. On a
/// busy disk each can take seconds. One that is ended in between leaves a key that is
/// removed by the log and listed still. So it has the 20 s of a read for the way in and
/// the lock, and some 6 s for each of the four.
pub const REMOVE_TIMEOUT: Duration = Duration::from_secs(45);

/// The bound of `tehas <args>`.
fn bound_of(args: &[String]) -> Duration {
    match args {
        [key, remove, ..] if key == "read-key" && remove == "remove" => REMOVE_TIMEOUT,
        _ => RUN_TIMEOUT,
    }
}

/// How long `tehas start <issue>` may take. It reads the issue from GitHub
/// once and writes one row of the state store.
pub const START_TIMEOUT: Duration = Duration::from_secs(30);

/// `tehas disk --full` walks the factory's home, each outside call bounded
/// by the factory's `TEHAS_DISK_WAIT` and each walk by twice it, so this is
/// generous.
pub const DISK_TIMEOUT: Duration = Duration::from_secs(300);

/// The cleaner removes build output and prunes Docker, so it can run for a
/// while on a full host.
pub const CLEAN_TIMEOUT: Duration = Duration::from_secs(1800);

/// The most of standard error kept for the log.
const STDERR_MAX: usize = 200;

/// One Incus system container per factory, named after the project, with
/// the factory's user in `/home/<user>` (spec, "`incus`"). `project` is
/// `[backend] project`: when it names one, every `incus` command the
/// backend runs carries `--project=<name>`, as the machine port's lines do
/// (the argv is the adapter's: `--project` is written by this file and
/// `argv.rs` only); None leaves the client on its selected project.
#[derive(Clone)]
pub struct Incus {
    pub user: String,
    pub project: Option<String>,
}

impl Incus {
    /// The arguments after `incus`. No shell is involved: each argument
    /// reaches tehas as it is.
    pub fn args(&self, factory: &str, args: &[String]) -> Vec<String> {
        let home = self.home();
        let mut out = self.as_user(factory);
        // The factory user's own command; /usr/local/bin/tehas is only the
        // login wrapper for other accounts.
        out.push(format!("{home}/tehas/bin/tehas"));
        out.extend(args.iter().cloned());
        out
    }

    /// The arguments after `incus` for the read of the factory's disk,
    /// `tehas disk [--full] --json`: the factory's own command, never one
    /// of industry's in the machine.
    pub fn disk_args(&self, factory: &str, full: bool) -> Vec<String> {
        self.args(factory, &factory_api::disk::disk_args(full))
    }

    /// The arguments after `incus` for one run of the factory's cleaner.
    pub fn clean_args(&self, factory: &str, dry_run: bool) -> Vec<String> {
        let mut out = self.as_user(factory);
        out.extend(self.cleaner(dry_run));
        out
    }

    /// The factory's cleaner as the factory's user runs it, for a caller
    /// that wraps it in a step of its own: `env HOME=<home>
    /// <home>/tehas/bin/tehasbot clean [--dry-run]`. `runuser` keeps root's
    /// `HOME`, and the cleaner reads its settings from under the factory
    /// user's, so `HOME` is set.
    pub(crate) fn cleaner(&self, dry_run: bool) -> Vec<String> {
        let home = self.home();
        [
            "env".to_owned(),
            format!("HOME={home}"),
            format!("{home}/tehas/bin/tehasbot"),
        ]
        .into_iter()
        .chain(factory_api::factory::clean_args(dry_run))
        .collect()
    }

    /// The arguments after `incus` for `tehas refresh --pr <pr> --json`,
    /// with the factory user's `HOME` as for the cleaner. The ask reads the pull
    /// request with `gh`, which in a factory is the shim under `tehas/shim`
    /// that only a login shell puts on `PATH`, so the `PATH` is given too.
    /// None for a number `factory_api::refresh_pr_args` refuses.
    pub fn refresh_pr_args(&self, factory: &str, pr: u64) -> Option<Vec<String>> {
        let home = self.home();
        let mut out = self.as_user(factory);
        out.extend([
            "env".to_owned(),
            format!("HOME={home}"),
            format!("PATH={home}/tehas/shim:{home}/tehas/bin:{FACTORY_PATH}"),
            format!("{home}/tehas/bin/tehas"),
        ]);
        out.extend(factory_api::refresh_pr_args(pr)?);
        Some(out)
    }

    /// The arguments after `incus` for `tehas start <issue> --json`, with
    /// the factory user's `HOME` and `PATH` as for the refresh ask: the start
    /// reads the issue with `gh`, the shim a login shell puts on `PATH`.
    /// None for a number `factory_api::start_args` refuses.
    pub fn start_args(&self, factory: &str, issue: u64) -> Option<Vec<String>> {
        let home = self.home();
        let mut out = self.as_user(factory);
        out.extend([
            "env".to_owned(),
            format!("HOME={home}"),
            format!("PATH={home}/tehas/shim:{home}/tehas/bin:{FACTORY_PATH}"),
            format!("{home}/tehas/bin/tehas"),
        ]);
        out.extend(factory_api::start_args(issue)?);
        Some(out)
    }

    /// Run the factory's cleaner.
    pub async fn clean(&self, factory: &str, dry_run: bool) -> io::Result<Output> {
        incus(&self.clean_args(factory, dry_run), CLEAN_TIMEOUT).await
    }

    /// `cmd` as the factory's user in its home, kept as a question is, within
    /// `within`.
    pub fn run(&self, cmd: &[String], within: Duration) -> Result<Run, String> {
        let bad = |e: Invalid| e.to_string();
        let (program, args) = cmd.split_first().ok_or("an empty command")?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let who = Who::User {
            name: UserName::new(&self.user).map_err(bad)?,
            session: None,
        };
        Ok(Run {
            cwd: Some(GuestPath::new(&self.home()).map_err(bad)?),
            ..Run::new(who, GuestCommand::new(program, &args).map_err(bad)?, within)
        })
    }

    /// `tehas <args>` as the factory's user in its home, its own binary as
    /// [`Incus::args`] names it, within `within`.
    pub fn tehas_run(&self, args: &[String], within: Duration) -> Result<Run, String> {
        let cmd: Vec<String> = std::iter::once(format!("{}/tehas/bin/tehas", self.home()))
            .chain(args.iter().cloned())
            .collect();
        self.run(&cmd, within)
    }

    /// The factory user's home in its machine.
    pub fn home(&self) -> String {
        format!("/home/{}", self.user)
    }

    fn as_user(&self, factory: &str) -> Vec<String> {
        let home = self.home();
        let mut out = self.project_flag();
        out.extend(
            [
                "exec", factory, "--cwd", &home, "--", RUNUSER, "-u", &self.user, "--",
            ]
            .map(str::to_owned),
        );
        out
    }

    /// The words that name the run's project, when it names one: `incus`
    /// takes `--project` before `exec`, the one verb these lines run.
    fn project_flag(&self) -> Vec<String> {
        self.project
            .as_ref()
            .map(|p| vec![format!("--project={p}")])
            .unwrap_or_default()
    }
}

impl Backend for Incus {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        // A history grows with its factory, and has a size of its own.
        let most = match args.first() {
            Some(word) if word == "history" => HISTORY_MAX,
            _ => ANSWER_MAX,
        };
        incus_with(&self.args(factory, args), bound_of(args), None, most).await
    }

    async fn run_input(&self, factory: &str, args: &[String], input: &[u8]) -> io::Result<Output> {
        incus_with(
            &self.args(factory, args),
            RUN_TIMEOUT,
            Some(input),
            ANSWER_MAX,
        )
        .await
    }

    async fn refresh(&self, factory: &str, pr: u64) -> io::Result<Output> {
        let Some(args) = self.refresh_pr_args(factory, pr) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{pr} is not a pull request number"),
            ));
        };
        incus(&args, REFRESH_TIMEOUT).await
    }

    async fn start(&self, factory: &str, issue: u64) -> io::Result<Output> {
        let Some(args) = self.start_args(factory, issue) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{issue} is not an issue number"),
            ));
        };
        incus(&args, START_TIMEOUT).await
    }

    async fn disk(&self, factory: &str, full: bool) -> io::Result<Output> {
        incus(&self.disk_args(factory, full), DISK_TIMEOUT).await
    }
}

impl Incus {
    /// `args` run as root in the service container `container`, bounded as
    /// a factory's command is. The liveness check's probe of the workshop
    /// runs on it.
    pub async fn exec_in(&self, container: &str, args: &[String]) -> io::Result<Output> {
        let mut line = self.project_flag();
        line.extend(Incus::exec_in_args(container, args));
        incus(&line, RUN_TIMEOUT).await
    }

    /// `incus exec <container> -- <args>`.
    pub fn exec_in_args(container: &str, args: &[String]) -> Vec<String> {
        let mut out = vec!["exec".to_owned(), container.to_owned(), "--".to_owned()];
        out.extend(args.iter().cloned());
        out
    }
}

async fn incus(args: &[String], timeout: Duration) -> io::Result<Output> {
    incus_with(args, timeout, None, ANSWER_MAX).await
}

/// What `pipe` brings, when it is no longer than `cap` bytes.
async fn read_to(pipe: Option<impl AsyncRead + Unpin>, cap: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(pipe) = pipe {
        pipe.take(cap as u64 + 1).read_to_end(&mut bytes).await?;
    }
    if bytes.len() > cap {
        let why = bounded::too_long(PROGRAM, cap);
        return Err(io::Error::new(io::ErrorKind::FileTooLarge, why));
    }
    Ok(bytes)
}

/// [`incus`] with `input` on the command's standard input, which `incus
/// exec` passes on to the factory's user. With none it is null, as for
/// every command but an answer in words. The answer is read up to
/// `most` bytes; past it, as past `timeout`, the command is ended and
/// reaped and there is no answer.
async fn incus_with(
    args: &[String],
    timeout: Duration,
    input: Option<&[u8]>,
    most: usize,
) -> io::Result<Output> {
    let mut command = Command::new(PROGRAM);
    command.args(args);
    answered(command, timeout, input, most).await
}

async fn answered(
    mut command: Command,
    timeout: Duration,
    input: Option<&[u8]>,
    most: usize,
) -> io::Result<Output> {
    let of_tehas = runs_tehas(command.as_std());
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| io::Error::new(e.kind(), format!("{PROGRAM}: {e}")))?;
    let run = async {
        if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
            stdin.write_all(input).await?;
            // Closed, so the command reads to its end.
            drop(stdin);
        }
        let (out, err) = (child.stdout.take(), child.stderr.take());
        let (stdout, stderr) = tokio::try_join!(read_to(out, most), read_to(err, ANSWER_MAX))?;
        Ok(Output {
            status: child.wait().await?.code(),
            stdout,
            stderr: match of_tehas {
                true => refusal(&stderr),
                false => first_line(&stderr),
            },
            stderr_bytes: stderr.len(),
        })
    };
    let out = tokio::time::timeout(timeout, run)
        .await
        .unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, "no answer in time")));
    if out.is_err() {
        let _ = child.kill().await;
    }
    out
}

/// The first line of `bytes`, cut to `STDERR_MAX` characters, with a space
/// for each control character: what is quoted of a machine reaches a terminal.
pub fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    plain(line.trim()).chars().take(STDERR_MAX).collect()
}

/// What stands between the two lines of a [`refusal`].
const BETWEEN: &str = " / ";

/// Words of a tehas notice about a name it still reads. A line without them
/// may be a notice as well, or the reason itself: `is no longer read` is
/// said by both.
const NOTICE: [&str; 3] = ["is deprecated in", "is deprecated since", "notice until"];

/// What a tehas command said on standard error, as one line. tehas says its
/// notices first, one line each, and the reason it ends for after them, at
/// times with its usage behind that. So this is the first line that is no
/// known notice, and the last line where that is another one, each as
/// [`first_line`] cuts and cleans it. Of notices alone it is the last.
pub(crate) fn refusal(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let first = lines
        .clone()
        .find(|l| !NOTICE.iter().any(|words| l.contains(words)));
    let last = lines.next_back().unwrap_or("");
    let shown = |line: &str| first_line(line.as_bytes());
    match first {
        // The same line, not one that reads the same.
        Some(first) if !std::ptr::eq(first, last) => {
            format!("{}{BETWEEN}{}", shown(first), shown(last))
        }
        _ => shown(last),
    }
}

/// The first line of a [`refusal`] within `reason`, for a reader that decides
/// by its words: the words of two lines are never read as those of one.
pub(crate) fn first_said(reason: &str) -> &str {
    reason
        .split_once(BETWEEN)
        .map_or(reason, |(first, _)| first)
}

/// Whether `command` runs a factory's `tehas`: as the program its user runs,
/// by its path or by its name ([`argv::users_program`]), or in a shell line
/// that reads the factory's `env.sh` first, as [`script_of`] does.
pub(crate) fn runs_tehas(command: &std::process::Command) -> bool {
    let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy()).collect();
    argv::users_program(&args).is_some_and(|p| p == "tehas" || p.ends_with("/tehas/bin/tehas"))
        || args
            .iter()
            .any(|a| a.contains("/tehas/env.sh") && a.contains("/bin/tehas "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The removal of a key alone has the longer bound: a read that is silent holds up as
    /// little as before.
    #[test]
    fn a_removal_of_a_key_has_a_bound_of_its_own() {
        for (line, bound) in [
            ("read-key remove 0a0a0a0a --json", REMOVE_TIMEOUT),
            ("read-key list --json", RUN_TIMEOUT),
            ("read-key make --name remove", RUN_TIMEOUT),
            ("read-cert show --json", RUN_TIMEOUT),
            ("read-key", RUN_TIMEOUT),
        ] {
            let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
            assert_eq!(bound_of(&args), bound, "{line}");
        }
        // The lock is waited for up to 10 s before anything is written.
        assert!(REMOVE_TIMEOUT >= RUN_TIMEOUT + Duration::from_secs(20));
    }

    async fn said(script: &str, timeout: Duration) -> io::Result<Output> {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        answered(command, timeout, None, ANSWER_MAX).await
    }

    /// An answer that does not end is ended past what is read, on either
    /// end, with the command reaped and nothing of it given on.
    #[tokio::test]
    async fn an_answer_without_end_is_ended_and_not_used() {
        let dir = testing::TestDir::new("answer-without-end");
        let pid = dir.path().join("pid");
        for end in [1, 2] {
            let script = format!(
                "trap '' PIPE; echo $$ > {}; while :; do echo {:0999}; done >&{end}",
                pid.display(),
                0
            );
            let e = said(&script, Duration::from_secs(60)).await.unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::FileTooLarge, "{e}");
            assert_eq!(
                e.to_string(),
                "incus: its answer was longer than the 8388608 bytes that are read of it"
            );
            let pid = std::fs::read_to_string(&pid).unwrap();
            assert!(pid.trim().parse::<u32>().is_ok(), "{pid}");
            let left = std::path::Path::new("/proc").join(pid.trim());
            assert!(!left.exists(), "not reaped");
        }
    }

    /// The longest honest answer is read whole, and one that does not come
    /// is still ended in its time.
    #[tokio::test]
    async fn a_long_answer_is_read_whole_and_a_late_one_is_ended() {
        let script = format!("head -c {ANSWER_MAX} /dev/zero");
        let out = said(&script, Duration::from_secs(60)).await.unwrap();
        assert_eq!((out.status, out.stdout.len()), (Some(0), ANSWER_MAX));
        let e = said("exec sleep 60", Duration::from_millis(100)).await;
        assert_eq!(e.unwrap_err().to_string(), "no answer in time");
    }

    /// `text` on the standard error of a command that ends with 78, as each
    /// of the two ways to a factory keeps it: the loop's and that of a step.
    /// `path` is what the command's line names as its program.
    async fn kept(path: &str, text: &str) -> [Output; 2] {
        let dir = testing::TestDir::new("kept-of-an-error");
        let file = dir.path().join("said");
        std::fs::write(&file, text).unwrap();
        let script = format!("cat {} >&2; exit 78", file.display());
        let args = ["-c", &script, "sh", RUNUSER, "-u", "tehas", "--", path].map(str::to_owned);
        let mut command = Command::new("sh");
        command.args(&args);
        let of_loop = answered(command, Duration::from_secs(60), None, ANSWER_MAX);
        let of_step = create::System.ask("sh", &args);
        [of_loop.await.unwrap(), of_step.unwrap()]
    }

    const TEHAS: &str = "/home/tehas/tehas/bin/tehas";
    const PEM: &str = "tehas: github-app.pem is deprecated in tehas 2.2: renamed adapter-app.pem \
        (the key of the App, in the instance's secrets); it is read with this notice until tehas \
        2.3, so rename the line";
    const SH: &str = "tehas: lib/github-app.sh: 2.2 renamed it lib/adapter-app.sh, and the old \
        name is read with a notice until 2.3";
    /// The same notices as tehas says them from v2.3.0-beta.2 on, and the one
    /// of a word that nothing uses any more.
    const SINCE: &str = "tehas: setting `TEHAS_GITHUB_APP_ID` is deprecated since 2.2: use \
        `TEHAS_ADAPTER_APP_ID`. The old name is still read; a later release ends that and says so \
        one release ahead.";
    const UNUSED: &str = "tehas: setting `TEHAS_GITHUB_WRITES_LOG` is deprecated since 2.2 and \
        nothing uses it any more: take it out";
    const REASON: &str = "tehas: TEHAS_REPO: not owner/name";

    /// tehas says its notices first. What a person is shown is why the
    /// command ended, however many notices stand before it.
    #[tokio::test]
    async fn the_reason_a_tehas_command_ends_for_is_shown_behind_its_notices() {
        let unknown = "tehas: TEHAS_ENERGY is no longer read: it left core";
        let both = format!("exit 78: it said \"{unknown} / {REASON}\"");
        let alone = format!("exit 78: it said \"{REASON}\"");
        for (what, said, want) in [
            ("no notice", format!("{REASON}\n"), &alone),
            ("one notice", format!("{PEM}\n{REASON}\n"), &alone),
            ("two notices", format!("{PEM}\n{SH}\n\n{REASON}\n"), &alone),
            (
                "the notices of 2.3",
                format!("{SINCE}\n{UNUSED}\n{REASON}\n"),
                &alone,
            ),
            (
                "a line that may be one",
                format!("{PEM}\n{unknown}\n{REASON}\n"),
                &both,
            ),
            (
                "a usage behind it",
                format!("{PEM}\n{REASON}\nusage: tehas api\n       [--json]\n"),
                &format!("exit 78: it said \"{REASON} / [--json]\""),
            ),
        ] {
            for out in kept(TEHAS, &said).await {
                assert_eq!(&out.failure(), want, "{what}");
                assert_eq!(out.stderr_bytes, said.len(), "{what}");
            }
        }
    }

    /// Where a command that failed said notices alone, the last is shown.
    #[tokio::test]
    async fn notices_alone_are_not_kept_back() {
        for out in kept(TEHAS, &format!("{PEM}\n{SH}\n")).await {
            assert_eq!(out.failure(), format!("exit 78: it said \"{SH}\""));
        }
        for out in kept(TEHAS, "\n \n").await {
            assert_eq!(out.failure(), "exit 78");
        }
    }

    /// What a factory says is one clean line within a bound: it makes no line
    /// that could pass for one of industry's.
    #[tokio::test]
    async fn what_a_factory_says_is_one_clean_line_within_a_bound() {
        let long = "x".repeat(5000);
        let many = format!("{long}\n").repeat(500);
        for out in kept(TEHAS, &many).await {
            assert_eq!(out.stderr, format!("{0} / {0}", &long[..STDERR_MAX]));
        }
        let forged = "a\x1b[2J\rindustry: done\nb\x07\x1b[1Aindustry: done\r\n";
        for out in kept(TEHAS, forged).await {
            assert_eq!(out.stderr, "a [2J industry: done / b  [1Aindustry: done");
        }
    }

    /// Of every other command the first line alone is kept, as its readers
    /// expect: what a server wrote behind git's own line is not passed on.
    #[tokio::test]
    async fn of_a_command_that_is_not_tehas_the_first_line_is_kept() {
        for path in ["/usr/bin/git", "/usr/bin/tehas-other"] {
            for out in kept(path, &format!("{PEM}\nfatal: no\nrun this\n")).await {
                assert_eq!(out.stderr, first_line(PEM.as_bytes()), "{path}");
            }
        }
    }

    /// Each line that industry writes to run a factory's `tehas` is known
    /// for one, by the builders that write it.
    #[test]
    fn every_line_that_runs_tehas_is_known_for_one() {
        let i = Incus {
            user: "tehas".to_owned(),
            project: None,
        };
        let m = Machine {
            name: "a",
            user: "tehas",
            image: "",
            cpus: 1,
            memory_gib: 1,
        };
        let ids = create::Ids {
            uid: 1000,
            gid: 1000,
        };
        let home = m.home();
        let args = factory_api::factory::api_args();
        let line = args.join(" ");
        let written = |run: Run| {
            let line = argv::exec(&argv::Project::new(None), "a", &run).unwrap();
            line.args().to_vec()
        };
        let as_user = |cmd: &[&str]| m.user_run(ids, &home, cmd).unwrap();
        let bound = Duration::from_secs(90);
        let known = |args: &[String]| {
            let mut command = std::process::Command::new(PROGRAM);
            command.args(args);
            runs_tehas(&command)
        };
        let take = factory_api::plugin_take_args("notes", "c0ffee");
        let check = factory_api::store::store_check_args();
        let cycles = i.tehas_run(&factory_api::disk_cycles_args(), bound);
        let shell = tehas_script(&home, &line);
        let installed = installed_tehas_script(&home, &line);
        let unknown: Vec<&str> = [
            ("the loop's", i.args("a", &args)),
            ("refresh", i.refresh_pr_args("a", 7).unwrap()),
            ("start", i.start_args("a", 7).unwrap()),
            ("a shell line", written(as_user(&["bash", "-c", &shell]))),
            (
                "a shell line with a limit",
                written(create::ended_at(
                    as_user(&["bash", "-c", &installed]),
                    bound,
                )),
            ),
            ("plugin take", written(as_user(&create::tehas_cmd(&take)))),
            ("adopt's api", written(as_user(&create::tehas_cmd(&args)))),
            (
                "adopt's state check",
                create::as_user_line(&m, ids, &home, &create::tehas_cmd(&check), Some("p"))
                    .unwrap()
                    .args,
            ),
            ("disk --cycles", written(cycles.unwrap().limited(bound))),
        ]
        .into_iter()
        .filter(|(_, args)| !known(args))
        .map(|(what, _)| what)
        .collect();
        assert_eq!(unknown, Vec::<&str>::new(), "not known for tehas");

        assert!(!known(&written(as_user(&["test", "-e", TEHAS]))));
        assert!(!known(&written(as_user(&["rm", "--", TEHAS]))));
        assert!(!known(&i.clean_args("a", true)));
        let clean = i.run(&i.cleaner(false), bound).unwrap();
        assert!(!known(&written(clean.limited(bound))));
    }
}
