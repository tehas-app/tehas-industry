//! Which cycles run on a factory's machine, as the machine itself shows it, and
//! what a command that would end them makes of the answer (AGENTS.md rule 3).
//!
//! A cycle is the unit `tehas-cycle@<issue>.service` of a user's systemd
//! manager in every release from [`factory_api::LOWEST`] on, 2.4 too. systemd
//! keeps a folder of that name in the cgroup tree for as long as a process of
//! the unit is left. So root looks for the folders: that needs no user name, no
//! manager that answers and no tehas program, and a cycle of another user than
//! the settings name shows too. The tree is that of cgroup v2, which systemd
//! mounts by itself since Debian 11 and Ubuntu 21.10, and in a container too.
//!
//! A planning turn is a unit of another name, and `tehas drain` does not wait
//! for one (tehas's `host/docs/api.md`, "tehas drain"): nor is it looked for. A
//! cycle that a person typed in a shell has no unit, and shows to `tehas drain`
//! alone.

use std::time::Duration;

use crate::create::{Runner, exec_on, root_ask};
use crate::incus::argv::stop_by_hand;
use crate::machines::Ended;

/// The unit of a cycle, up to the number of its issue.
const UNIT: &str = "tehas-cycle@";

/// Where systemd shows its units' processes.
pub(crate) const TREE: &str = "/sys/fs/cgroup";

/// The folder of the machine's own first process, which each machine that has
/// booted has. A look that does not find it has not seen the tree.
pub(crate) const FIRST: &str = "/sys/fs/cgroup/init.scope";

/// How often a look that failed is made, in all, and the pause between two.
const LOOKS: u32 = 3;
const PAUSE: Duration = Duration::from_millis(200);

/// The units of the cycles that run now on the machine of the factory `name`,
/// whoever runs them. No answer is an error, and so is one that does not show
/// the tree: a cycle may run. Only a look that `find` itself ended with an error
/// is made again.
pub(crate) fn now<R: Runner>(runner: &R, name: &str) -> Result<Vec<String>, String> {
    let what = format!("look which cycles run on {name}");
    let units = format!("{UNIT}*.service");
    let args = [
        TREE,
        // Units come and go while it looks. This passes over most that go,
        // not one that goes just before `find` opens it: then it exits 1.
        "-ignore_readdir_race",
        "-type",
        "d",
        "(",
        "-path",
        FIRST,
        "-o",
        "-name",
        &units,
        ")",
    ];
    let ask = root_ask("find", &args)?;
    let mut looks = 1;
    let ran = loop {
        let ran = exec_on(runner, name, &ask).map_err(|e| format!("{what}: {e}"))?;
        if ran.ended != Ended::Exit(1) || looks == LOOKS || runner.interrupted() {
            break ran;
        }
        looks += 1;
        std::thread::sleep(PAUSE);
    };
    if !ran.ended.ok() {
        return Err(format!("{what}: {}", ran.failure()));
    }
    shown(&ran.stdout).map_err(|e| format!("{what}: {e}"))
}

/// The cycles' units among the folders that the look found.
fn shown(folders: &[u8]) -> Result<Vec<String>, String> {
    let folders = std::str::from_utf8(folders).map_err(|e| format!("it answered no text: {e}"))?;
    if !folders.lines().any(|at| at == FIRST) {
        return Err(format!("it did not find {FIRST}, which each machine has"));
    }
    let units = folders.lines().filter_map(|at| at.rsplit('/').next());
    let cycles = units.filter(|unit| unit.starts_with(UNIT));
    Ok(cycles.map(str::to_owned).collect())
}

/// The cycles of `units` as a line names them: the issue where the unit's
/// name gives one, and the unit.
pub(crate) fn named(units: &[String]) -> String {
    let one = |unit: &String| {
        let shown = bounded::word(unit);
        let issue = unit
            .strip_prefix(UNIT)
            .and_then(|rest| rest.strip_suffix(".service"))
            .and_then(|n| n.parse::<u64>().ok());
        match issue {
            Some(n) => format!("#{n} ({shown})"),
            None => shown,
        }
    };
    units.iter().map(one).collect::<Vec<_>>().join(", ")
}

/// Goes on only where no cycle runs on `name`'s machine. The error says why
/// not, and what to do.
pub(crate) fn none_run<R: Runner>(runner: &R, name: &str) -> Result<(), String> {
    decide(now(runner, name), &stop_by_hand(runner.project(), name))
}

/// Whether a command may end what runs on a machine, by what the machine
/// answered: only where it showed no cycle. `by_hand` ends them all the same.
/// No step here is a drain: one asked for by a person stays until their undrain.
fn decide(answer: Result<Vec<String>, String>, by_hand: &str) -> Result<(), String> {
    let by_hand = format!("To end every cycle all the same, stop the machine by hand ({by_hand})");
    match answer {
        Ok(units) if units.is_empty() => Ok(()),
        Ok(units) => Err(format!(
            "cycles still run on the machine: {}. Run this again once they have ended. {by_hand}",
            named(&units)
        )),
        Err(e) => Err(format!(
            "whether a cycle runs on the machine cannot be told: {e}. Run this again. {by_hand}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CYCLE: &str = "/sys/fs/cgroup/user.slice/user-1001.slice/user@1001.service/app.slice/\
                         app-tehas\\x2dcycle.slice/tehas-cycle@12.service";

    fn units(names: &[&str]) -> Vec<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    /// Only a machine that answers and shows none lets the command go on.
    #[test]
    fn a_command_goes_on_only_where_the_machine_shows_no_cycle() {
        let by_hand = "sudo incus --project=p stop a";
        assert_eq!(decide(Ok(Vec::new()), by_hand), Ok(()));
        let runs = decide(Ok(units(&["tehas-cycle@12.service"])), by_hand).unwrap_err();
        assert!(runs.contains("#12 (tehas-cycle@12.service)"), "{runs}");
        let silent = decide(Err("no answer".to_owned()), by_hand).unwrap_err();
        assert!(silent.contains("cannot be told: no answer"), "{silent}");
        for e in [runs, silent] {
            assert!(e.contains("(sudo incus --project=p stop a)"), "{e}");
            assert!(!e.contains("factory drain"), "{e}");
        }
    }

    /// An answer counts as none only where the look found the machine's own
    /// folder: an empty one, or a tree of another kind, is no answer.
    #[test]
    fn a_look_that_did_not_see_the_tree_says_nothing() {
        assert_eq!(shown(format!("{FIRST}\n").as_bytes()), Ok(Vec::new()));
        assert_eq!(
            shown(format!("{CYCLE}\n{FIRST}\n").as_bytes()),
            Ok(units(&["tehas-cycle@12.service"]))
        );
        for other in ["", "/sys/fs/cgroup/systemd/init.scope\n", CYCLE] {
            assert!(shown(other.as_bytes()).is_err(), "{other}");
        }
        assert!(shown(&[FIRST.as_bytes(), b"\n\xff\n"].concat()).is_err());
    }

    #[test]
    fn a_unit_with_no_number_is_named_by_itself() {
        let all = units(&["tehas-cycle@7.service", "tehas-cycle@x.service"]);
        assert_eq!(
            named(&all),
            "#7 (tehas-cycle@7.service), tehas-cycle@x.service"
        );
    }

    /// The pinned release names a cycle's unit as the look here does. One that
    /// renames it fails here, and not by a machine that shows no cycle.
    #[test]
    fn the_pinned_release_calls_a_cycles_unit_so() {
        let bootstrap = include_str!("../../../vendor/tehas/bootstrap.sh");
        assert!(bootstrap.contains(&format!(" {UNIT}.service ")));
    }
}
