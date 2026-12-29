//! The way back to a version without the read interface.
//!
//! Such a version knows neither `tehas-read.service` nor its command, and does
//! not take the unit away: the server that runs would keep its port open with
//! nobody to look after it, and an enabled one would fail at each start. So its
//! unit is stopped and disabled before the older install.sh runs.
//!
//! An update that did not finish leaves the units it still owes in the record.
//! A line that names one unit which the older version does not know is a
//! stranger to it as a whole: it never runs the line, never removes it, and
//! ends 1 at each update. So such units are taken out of the record, whether
//! this account has them or not.
//!
//! When either does not work, nothing is installed.

use super::steps::{self, READ_UNIT};
use super::{say, tell, timed};
use crate::setup::SYSTEMCTL;
use std::os::unix::net::UnixStream;
use std::path::Path;
use tehas_core::home::{Home, Socket};
use tehas_core::read_front::SOCKET;

/// How long systemd may take to stop the unit.
const STOP_LIMIT: u32 = 120;

/// All of it, before the install.sh of `tree` runs on the tehas home `home` of
/// the account whose own is `account`. Whether the unit was stopped.
pub(super) fn make_way(tree: &Path, account: &Path, home: &Path) -> Result<bool, ()> {
    let ended = end_read_server(tree, account, home)?;
    let units = tree.join("host/systemd");
    // A tree without the folder does not say what it knows.
    if units.is_dir() && steps::keep_units(home, |unit| units.join(unit).is_file()).is_err() {
        tell("tehas update: the record of the follow-ups names units that the version to install does not have, and could not be changed; nothing was installed");
        if ended {
            say_it_stays_off();
        }
        return Err(());
    }
    Ok(ended)
}

/// Whether the unit was stopped and disabled for the version in `tree`. False
/// when that version has the unit, this account has none, or systemd gives no
/// answer and the unit is neither enabled nor its server there.
fn end_read_server(tree: &Path, account: &Path, home: &Path) -> Result<bool, ()> {
    let own = account.join(".config/systemd/user");
    let has_unit = |folder: &Path| folder.join(READ_UNIT).is_file();
    if has_unit(&tree.join("host/systemd")) || !has_unit(&own) {
        return Ok(false);
    }
    let done = timed(STOP_LIMIT, SYSTEMCTL)
        .args(["--user", "disable", "--now", READ_UNIT])
        .status()
        .is_ok_and(|status| status.success());
    // Without a user bus systemctl fails on a host that never had it on too.
    let enabled = own.join("default.target.wants").join(READ_UNIT);
    if !done && enabled.symlink_metadata().is_err() && !is_there(home) {
        say(&format!(
            "systemd: {READ_UNIT} could not be disabled; it is not enabled and its server does not run, so it is left as it is"
        ));
        return Ok(false);
    }
    if !done {
        tell(&format!(
            "tehas update: that version has no read interface and would leave its port open, and {READ_UNIT} could not be stopped; run {SYSTEMCTL} --user disable --now {READ_UNIT}, then this again; nothing was installed"
        ));
        return Err(());
    }
    say(&format!(
        "systemd: stopped and disabled {READ_UNIT}: the version to install has no read interface"
    ));
    Ok(true)
}

/// Whether the read server's part on the host listens.
fn is_there(home: &Path) -> bool {
    let door = Home::new(home).socket_dir(Socket::ReadFront).join(SOCKET);
    UnixStream::connect(door).is_ok()
}

/// The older version was not installed, so the unit is the person's to start.
pub(super) fn say_it_stays_off() {
    tell(&format!(
        "tehas update: {READ_UNIT} was stopped for the older version; if it ran, start it again: {SYSTEMCTL} --user enable --now {READ_UNIT}"
    ));
}

#[cfg(test)]
mod tests {
    use super::super::testing::{dir, Dir};
    use super::*;
    use std::os::unix::net::UnixListener;

    const OWN: &str = "home/.config/systemd/user";
    /// The units and the ids that v2.3.1 takes in a line of the record: its
    /// steps::UNITS, the units of its features, and its steps::IDS. The three
    /// are the same in every version from v2.1.0 to it.
    const UNITS_OF_2_3: [&str; 7] = [
        "tehas-dispatch.timer",
        "tehas-mcp.service",
        "tehas-mcp-fetch.socket",
        "tehas-preview.timer",
        "tehas-preview-sweep.timer",
        "tehas-clean.timer",
        "tehas-plugin-gate.service",
    ];
    const IDS_OF_2_3: [&str; 5] = ["units", "sandbox", "docs", "edge", "labels"];

    fn known_to_2_3(line: &str) -> bool {
        let words = steps::words(line);
        IDS_OF_2_3.contains(&words[0])
            && match words[0] {
                "units" => words.len() > 1 && words[1..].iter().all(|u| UNITS_OF_2_3.contains(u)),
                "docs" | "edge" => words[1..] == ["--force-recreate"],
                _ => words.len() == 1,
            }
    }

    fn make_way_in(d: &Dir) -> Result<bool, ()> {
        make_way(
            &d.0.join("tree"),
            &d.0.join("home"),
            &d.0.join("home/tehas"),
        )
    }

    fn tree_of_2_3(d: &Dir) {
        for unit in UNITS_OF_2_3 {
            d.file(format!("tree/host/systemd/{unit}"), "");
        }
    }

    /// The harm: an ordinary update switches the read interface off, or one
    /// is refused on a host that never had it. The rest is in
    /// console/tests/update.rs, with a stub of systemd.
    #[test]
    fn a_version_with_the_unit_and_an_account_without_it_ask_systemd_nothing() {
        let d = dir("back");
        assert_eq!(make_way_in(&d), Ok(false));
        d.file(format!("{OWN}/{READ_UNIT}"), "");
        d.file(format!("tree/host/systemd/{READ_UNIT}"), "");
        assert_eq!(make_way_in(&d), Ok(false));
    }

    /// The harm: each update of the older version ends 1 over a line that it
    /// never runs, and its own units are never started again. Every step this
    /// version can owe is in the record here, with every feature on.
    #[test]
    fn no_line_of_the_record_names_what_the_older_version_does_not_know() {
        let d = dir("back-record");
        let home = d.0.join("home/tehas");
        tree_of_2_3(&d);
        let everything: Vec<String> = steps::UNITS
            .iter()
            .copied()
            .chain(tehas_core::features::units())
            .map(String::from)
            .collect();
        let owed = [
            format!("units {}", everything.join(" ")),
            "sandbox".to_string(),
            "docs --force-recreate".to_string(),
            "edge --force-recreate".to_string(),
            "labels".to_string(),
        ];
        let ids: Vec<&str> = owed.iter().map(|l| steps::words(l)[0]).collect();
        assert_eq!(
            ids,
            steps::IDS,
            "a new step: does the older version know it?"
        );
        steps::record_lines(&home, &owed).unwrap();
        assert!(!known_to_2_3(&owed[0]));
        assert_eq!(make_way_in(&d), Ok(false));
        let left = steps::read_record(&home).unwrap();
        assert_eq!(left.len(), owed.len());
        for line in &left {
            assert!(known_to_2_3(line), "{line}");
        }
        for unit in UNITS_OF_2_3 {
            assert!(left[0].contains(unit), "{unit} is owed no more");
        }

        // A line that names nothing else goes whole.
        steps::write_record(&home, &[format!("units {READ_UNIT}")]).unwrap();
        assert_eq!(make_way_in(&d), Ok(false));
        assert_eq!(steps::read_record(&home).unwrap(), [""; 0]);
        assert!(!steps::record_file(&home).exists());
    }

    /// The harm: an ordinary update forgets the restart that it still owes.
    #[test]
    fn a_version_with_the_unit_keeps_the_record() {
        let d = dir("back-kept");
        let home = d.0.join("home/tehas");
        let owed = [format!("units tehas-clean.timer {READ_UNIT}")];
        steps::record_lines(&home, &owed).unwrap();
        // A tree that does not say what it has.
        assert_eq!(make_way_in(&d), Ok(false));
        assert_eq!(steps::read_record(&home).unwrap(), owed);
        tree_of_2_3(&d);
        d.file(format!("tree/host/systemd/{READ_UNIT}"), "");
        assert_eq!(make_way_in(&d), Ok(false));
        assert_eq!(steps::read_record(&home).unwrap(), owed);
    }

    /// The server's socket is a sign that it runs, where systemd says nothing.
    #[test]
    fn the_door_is_the_socket_of_the_part_on_the_host() {
        // A socket's path is short, whatever TMPDIR is.
        let d = tehas_core::testdir::TestDir::short();
        let home = d.join("home/tehas");
        let door = Home::new(&home).socket_dir(Socket::ReadFront);
        assert!(!is_there(&home));
        std::fs::create_dir_all(&door).unwrap();
        let _listener = UnixListener::bind(door.join(SOCKET)).unwrap();
        assert!(is_there(&home));
    }

    /// The harm: the older version is installed beside a line that it can never
    /// run, as the record could not be written.
    #[test]
    fn a_record_that_cannot_be_written_stops_the_way_back() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir("way-unwritten");
        let home = d.0.join("home/tehas");
        tree_of_2_3(&d);
        steps::write_record(&home, &[format!("units {READ_UNIT}")]).unwrap();
        let state = steps::record_file(&home).parent().unwrap().to_path_buf();
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o555)).unwrap();
        let got = make_way_in(&d);
        std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(got, Err(()));
        assert_eq!(
            steps::read_record(&home).unwrap(),
            [format!("units {READ_UNIT}")]
        );
    }
}
