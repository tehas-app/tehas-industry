//! A command whose work runs in a unit of systemd's: Ctrl-C, or SIGTERM to the
//! command, ends the unit too. A lost terminal ends only the command.

use industry_host::creds::{self, End};
use std::io;
use std::process::Command;
use std::time::Duration;
use tokio::signal::unix::{SignalKind, signal};

/// [`provision::END_FOR`] as systemd and a person read it.
pub fn end_for() -> String {
    format!("{}min", provision::END_FOR.as_secs() / 60)
}

/// How often the end is asked for: a unit that is not begun yet, or has just
/// ended by itself, cannot be stopped.
const TRIES: u32 = 5;

/// How it came out, with the code of the client that waited for the unit.
#[derive(Debug, PartialEq, Eq)]
pub enum Attended {
    /// It ended by itself.
    Ended(Option<i32>),
    /// It was interrupted, and its unit has ended.
    Cut(Option<i32>),
    /// It was interrupted twice: its unit is still ending.
    Ending,
    /// Its unit goes on: it could not be asked to end, or the terminal was
    /// lost with no interrupt before.
    GoesOn,
}

/// Run `client`, which waits for the unit, and on an interrupt run `stop`,
/// which ends the unit and returns once it has ended. Both are in a process
/// group of their own, where the terminal's signals do not reach them.
pub fn attend(
    client: Command,
    stop: &(dyn Fn() -> Command + Sync),
    say: &(dyn Fn(&str) + Sync),
) -> io::Result<Attended> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    // A thread of its own, which takes the runtime with it: the caller is on one
    // already, where no other can be run or dropped.
    std::thread::scope(|s| {
        let watch = s.spawn(move || runtime.block_on(watch(client, stop, say)));
        watch.join().unwrap_or(Ok(Attended::GoesOn))
    })
}

/// The exit code of the factory command `rest` whose work ran in `unit`, and
/// what is said of it.
pub fn told(how: io::Result<Attended>, unit: &str, rest: &[String]) -> (u8, Option<String>) {
    let cut = matches!(how, Ok(Attended::Cut(_)));
    let line = match how {
        Ok(Attended::Ending) => {
            // Its unit is gone from `status` once it has ended.
            format!(
                "its work is still ending in {unit}: what it says comes to this terminal, and sudo journalctl -u {unit} says whether it has ended, and how"
            )
        }
        // A client that a signal ended says nothing of the unit.
        Ok(Attended::GoesOn | Attended::Ended(None) | Attended::Cut(None)) => format!(
            "its work goes on in {unit}: sudo systemctl status {unit} shows it, and sudo systemctl stop {unit} ends it"
        ),
        Ok(Attended::Ended(code) | Attended::Cut(code)) => match creds::end(code) {
            // systemd counts a run that a signal stopped as a clean end, with
            // the machine not at its end (#2942).
            End::Stopped => creds::stopped_factory(rest),
            // So it is before the unit's shell has set its trap: a clean end
            // of work that was asked to end is no work done.
            End::Code(0) if cut => creds::stopped_factory(rest),
            End::Code(_) if cut => creds::killed_factory(rest),
            End::Code(c) => return (u8::try_from(c).unwrap_or(1), None),
        },
        Err(e) => format!("systemd-run: {e}"),
    };
    (1, Some(line))
}

/// Whether this process ends when its terminal is lost: not under `nohup`.
fn ends_with_its_terminal() -> bool {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let ignored = status.lines().find_map(|l| l.strip_prefix("SigIgn:"));
    let ignored = ignored.and_then(|m| u64::from_str_radix(m.trim(), 16).ok());
    ignored.is_none_or(|m| m & 1 == 0)
}

/// Runs `client` and, on an interrupt, `stop`. An interrupt goes before a
/// terminal lost with it, and from then on the loss ends nothing: the work is
/// asked to end, and its end waited for.
async fn watch(
    client: Command,
    stop: &(dyn Fn() -> Command + Sync),
    say: &(dyn Fn(&str) + Sync),
) -> io::Result<Attended> {
    let mut int = signal(SignalKind::interrupt())?;
    let mut term = signal(SignalKind::terminate())?;
    let mut lost = ends_with_its_terminal().then(|| signal(SignalKind::hangup()));
    let lost = async {
        match &mut lost {
            Some(Ok(lost)) => _ = lost.recv().await,
            _ => std::future::pending().await,
        }
    };
    let mut client = tokio::process::Command::from(client)
        .process_group(0)
        .spawn()?;
    tokio::select! {
        biased;
        ended = client.wait() => return Ok(Attended::Ended(ended?.code())),
        _ = int.recv() => {}
        _ = term.recv() => {}
        () = lost => return Ok(Attended::GoesOn),
    }
    say(&format!(
        "interrupted: its work is asked to end, which may take up to {}; Ctrl-C again ends only this wait",
        end_for()
    ));
    let end = async {
        for _ in 0..TRIES {
            let mut stop = tokio::process::Command::from(stop());
            let asked = stop.process_group(0).status().await;
            if asked.is_ok_and(|s| s.success()) {
                return Ok(Attended::Cut(client.wait().await?.code()));
            }
            let ended = tokio::time::timeout(Duration::from_secs(1), client.wait());
            if let Ok(ended) = ended.await {
                return Ok(Attended::Ended(ended?.code()));
            }
        }
        Ok(Attended::GoesOn)
    };
    tokio::select! {
        biased;
        done = end => done,
        _ = int.recv() => Ok(Attended::Ending),
        _ = term.recv() => Ok(Attended::Ending),
    }
}
