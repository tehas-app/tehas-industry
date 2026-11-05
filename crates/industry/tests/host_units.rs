//! The system units `init` writes: who they run as, what they read, and
//! where.

use std::path::Path;

use industry::host::layout::Layout;
use industry::host::units::{ENABLE, units};

fn all(millwright: bool) -> Vec<(String, String)> {
    let l = Layout::system();
    units(&l, &l.settings(), millwright.then_some(&[]))
}

#[test]
fn every_service_runs_as_industry_with_incus_admin() {
    for (name, text) in all(true) {
        if name.ends_with(".service") {
            assert!(text.contains("\nUser=industry\n"), "{name}");
            assert!(
                text.contains("\nSupplementaryGroups=incus-admin\n"),
                "{name}"
            );
            assert!(!text.contains("EnvironmentFile"), "{name}");
        }
    }
}

/// The guard's two units: the timer that starts it every minute and the
/// service that is one turn. The guard reaches Docker and a factory's
/// containers through Incus, so it needs the same group the loop has, and it
/// leaves its finding in its own state directory, which is the one the loop is
/// told to read: the file between them is named in both units.
#[test]
fn the_disk_guard_is_a_timer_and_a_oneshot_turn() {
    let units = all(false);
    let (_, service) = units
        .iter()
        .find(|(n, _)| n == "industry-disk.service")
        .unwrap();
    assert!(service.contains("Type=oneshot"), "{service}");
    assert!(
        service.contains("\nUser=industry\n"),
        "the guard is not industry: {service}"
    );
    assert!(
        service.contains("\nSupplementaryGroups=incus-admin\n"),
        "the guard cannot reach Incus: {service}"
    );
    let l = Layout::under(Path::new("/tmp/x"));
    let made = industry::host::units::units(&l, &l.settings().join("industry"), None);
    let (_, service) = made
        .iter()
        .find(|(n, _)| n == "industry-disk.service")
        .unwrap();
    assert!(
        service.contains(
            "ExecStart=/tmp/x/usr/local/bin/industry disk --repo /tmp/x/var/lib/industry/settings/industry --state /tmp/x/var/lib/industry/state/disk"
        ),
        "{service}"
    );
    let (_, timer) = made
        .iter()
        .find(|(n, _)| n == "industry-disk.timer")
        .unwrap();
    // Every minute: the guard's lines are one minute apart, and a disk that
    // fills in one goes from under the line to full inside a minute.
    assert!(timer.contains("OnUnitActiveSec=1min\n"), "{timer}");
    assert!(timer.contains("OnBootSec=1min\n"), "{timer}");
    assert!(timer.contains("WantedBy=timers.target\n"), "{timer}");
    assert!(ENABLE.contains(&"industry-disk.timer"), "{ENABLE:?}");

    // And the loop is told where to find the finding, in the same directory the
    // guard was given: the two processes never speak otherwise.
    let (_, loop_unit) = made
        .iter()
        .find(|(n, _)| n == "industry-loop.service")
        .unwrap();
    assert!(
        loop_unit.contains(
            "--state /tmp/x/var/lib/industry/state/loop --disk /tmp/x/var/lib/industry/state/disk"
        ),
        "{loop_unit}"
    );
}

#[test]
fn gateway_reads_credentials_not_env_files() {
    let units = all(false);
    let (_, g) = units
        .iter()
        .find(|(n, _)| n == "industry-gateway.service")
        .unwrap();
    assert!(g.contains("\nLoadCredentialEncrypted=industry.env\n"));
    assert!(g.contains("--secrets ${CREDENTIALS_DIRECTORY}"));
    assert!(g.contains("--records /var/lib/industry/state/gateway/records.jsonl"));
}

#[test]
fn paths_follow_the_layout() {
    let l = Layout::under(Path::new("/tmp/x"));
    let units = units(&l, &l.settings().join("industry"), None);
    let (_, lp) = units
        .iter()
        .find(|(n, _)| n == "industry-loop.service")
        .unwrap();
    assert!(
        lp.contains("ExecStart=/tmp/x/usr/local/bin/industry loop --repo /tmp/x/var/lib/industry/settings/industry --state /tmp/x/var/lib/industry/state/loop"),
        "{lp}"
    );
    for (_, text) in &units {
        assert!(!text.contains('@'), "a placeholder is left: {text}");
    }
    let (_, pull) = units
        .iter()
        .find(|(n, _)| n == "industry-pull.service")
        .unwrap();
    assert!(
        pull.contains("git -C /tmp/x/var/lib/industry/settings pull"),
        "the pull is of the checkout, not the settings directory in it: {pull}"
    );
}

#[test]
fn millwright_units_only_when_asked() {
    let names = |m: bool| all(m).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert!(!names(false).iter().any(|n| n.contains("millwright")));
    assert!(names(true).contains(&"industry-millwright.timer".to_owned()));
    for u in ENABLE {
        assert!(names(false).contains(&u.to_owned()), "{u}");
    }
}

#[test]
fn millwright_loads_its_factories_layers() {
    let l = Layout::system();
    let fs = ["acme-web".to_owned()];
    let units = units(&l, &l.settings(), Some(&fs));
    let (_, m) = units
        .iter()
        .find(|(n, _)| n == "industry-millwright.service")
        .unwrap();
    assert!(m.contains("\nLoadCredentialEncrypted=millwright.env\n"));
    assert!(
        m.contains("\nLoadCredentialEncrypted=acme-web.env\nStateDirectory="),
        "{m}"
    );
}
