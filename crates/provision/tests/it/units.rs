//! The system units `init` writes: who they run as, what they read, and
//! where.

use std::path::Path;

use provision::layout::Layout;
use provision::layout::{
    ADAPTER_TEMPLATE, ENABLE, INSTANCE_ONLY, READ_PASS, read_forward_unit, units,
};

fn all(millwright: bool) -> Vec<(String, String)> {
    let l = Layout::system();
    units(&l, &l.settings(), millwright.then_some(&[]))
}

/// All but the pass over the factories' reads, whose records are root's.
#[test]
fn every_service_runs_as_industry_with_incus_admin() {
    for (name, text) in all(true) {
        if name.ends_with(".service") && name != READ_PASS[1] {
            assert!(text.contains("\nUser=industry\n"), "{name}");
            assert!(
                text.contains("\nSupplementaryGroups=incus-admin\n"),
                "{name}"
            );
            assert!(!text.contains("EnvironmentFile"), "{name}");
        }
    }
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
    // Enough for the model listener's own most, whatever the host gives.
    assert!(g.contains("\nLimitNOFILE=8192\n"));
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

/// A pull that is killed soon after each start does not start for ever, and the
/// timer's next start finds the limit's time over.
#[test]
fn a_settings_pull_that_is_killed_each_time_waits_for_its_timer() {
    let l = Layout::system();
    let units = units(&l, &l.settings(), None);
    let number = |name: &str, key: &str, end: &str| -> u64 {
        let text = &units.iter().find(|(n, _)| n == name).unwrap().1;
        let line = text.lines().find_map(|l| l.strip_prefix(key)).unwrap();
        line.strip_suffix(end).unwrap().parse().unwrap()
    };
    let service = "industry-pull.service";
    let within = number(service, "StartLimitIntervalSec=", "");
    let most = number(service, "StartLimitBurst=", "");
    let every = 60 * number("industry-pull.timer", "OnUnitActiveSec=", "min");
    assert!(within < every && most < every / 20, "{most} in {within} s");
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
fn millwright_keeps_each_factory_layer_line_the_previous_check_wants() {
    // The release before this one checks the unit for these lines after it
    // swaps in this one's units. Dropped in the next release.
    let l = Layout::system();
    let fs = ["acme-web".to_owned(), "acme-api".to_owned()];
    let units = units(&l, &l.settings(), Some(&fs));
    let (_, m) = units
        .iter()
        .find(|(n, _)| n == "industry-millwright.service")
        .unwrap();
    assert!(
        m.contains(
            "\nLoadCredentialEncrypted=millwright.env\nLoadCredentialEncrypted=acme-web.env\n\
             LoadCredentialEncrypted=acme-api.env\nStateDirectory="
        ),
        "{m}"
    );
    assert!(!m.contains('@'), "a placeholder is left: {m}");
}

#[test]
fn a_pull_rewrites_the_units_as_root() {
    let l = Layout::under(Path::new("/tmp/x"));
    let units = units(&l, &l.settings(), None);
    let (_, pull) = units
        .iter()
        .find(|(n, _)| n == "industry-pull.service")
        .unwrap();
    assert!(
        pull.contains("\nExecStartPost=+/tmp/x/usr/local/bin/industry init --units-only\n"),
        "{pull}"
    );
}

/// The disk guard's unit is one turn, started by its timer every minute, and
/// asks for nothing but a read: no secret, its own state directory.
#[test]
fn the_disk_guard_is_a_oneshot_turn_on_a_timer() {
    let l = Layout::under(Path::new("/tmp/x"));
    let units = units(&l, &l.settings(), None);
    let find = |name: &str| {
        units
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| panic!("{name} is not written"))
    };
    let service = find("industry-disk.service");
    assert!(service.contains("\nType=oneshot\n"), "{service}");
    assert!(
        service.contains(
            "\nExecStart=/tmp/x/usr/local/bin/industry disk guard --once --repo /tmp/x/var/lib/industry/settings --state /tmp/x/var/lib/industry/state/disk\n"
        ),
        "{service}"
    );
    assert!(service.contains("\nStateDirectory=industry/state/disk\n"));
    assert!(!service.contains("LoadCredential"), "{service}");
    let timer = find("industry-disk.timer");
    assert!(timer.contains("\nOnUnitActiveSec=1min\n"), "{timer}");
    assert!(ENABLE.contains(&"industry-disk.timer"));
}

/// The pass over the factories' reads: a turn of root's, whose records it writes, every
/// hour by a timer that no host starts by itself. It ends a hang of its own, long after
/// what each factory is given.
#[test]
fn the_pass_over_the_reads_is_a_oneshot_of_roots_on_an_hourly_timer() {
    let l = Layout::under(Path::new("/tmp/x"));
    let units = units(&l, &l.settings(), None);
    let find = |name: &str| {
        let unit = units.iter().find(|(n, _)| n == name);
        unit.unwrap_or_else(|| panic!("{name} is not written"))
            .1
            .clone()
    };
    let service = find(READ_PASS[1]);
    for line in [
        "Type=oneshot",
        "User=root",
        "ExecStart=/tmp/x/usr/local/bin/industry read pass",
        "TimeoutStartSec=3h",
    ] {
        assert!(
            service.contains(&format!("\n{line}\n")),
            "{line}: {service}"
        );
    }
    assert!(!service.contains("LoadCredential"), "{service}");
    assert!(find(READ_PASS[0]).contains("\nOnUnitActiveSec=1h\n"));
    assert!(READ_PASS.iter().all(|unit| !ENABLE.contains(unit)));
}

/// The archive job's units are templates, one instance per project: every
/// host has them, `init` enables none, and the service runs the command
/// that exists, as the other units run theirs, with the project as its
/// instance name.
#[test]
fn the_archive_job_is_a_template_per_project_on_a_daily_timer() {
    let l = Layout::under(Path::new("/tmp/x"));
    let units = units(&l, &l.settings(), None);
    let find = |name: &str| {
        units
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t.clone())
            .unwrap_or_else(|| panic!("{name} is not written"))
    };
    let service = find("industry-archive@.service");
    assert!(service.contains("\nType=oneshot\n"), "{service}");
    assert!(
        service.contains(
            "\nExecStart=/tmp/x/usr/local/bin/industry factory archive %i --repo /tmp/x/var/lib/industry/settings\n"
        ),
        "{service}"
    );
    // %I would unescape a project's dashes into slashes.
    assert!(
        !service
            .lines()
            .any(|l| !l.starts_with('#') && l.contains("%I")),
        "{service}"
    );
    assert!(!service.contains("LoadCredential"), "{service}");
    assert!(service.contains("\nSuccessExitStatus=75\n"), "{service}");
    // 78 is a missing [archive]: that stays a failed run.
    assert!(
        !service
            .lines()
            .any(|l| l.starts_with("SuccessExitStatus=") && l.contains("78")),
        "{service}"
    );
    let timer = find("industry-archive@.timer");
    assert!(timer.contains("\nOnCalendar=daily\n"), "{timer}");
    assert!(timer.contains("\nRandomizedDelaySec="), "{timer}");
    assert!(timer.contains("\nPersistent=true\n"), "{timer}");
    assert!(timer.contains("\nWantedBy=timers.target\n"), "{timer}");
    assert!(!ENABLE.iter().any(|u| u.starts_with("industry-archive")));
}

/// A file in `deploy/system/` reaches a host only through `units`, or, for
/// the names of `INSTANCE_ONLY`, through the instances `init` renders from
/// them: one left out of both lists would sit in the repository and never
/// be installed.
#[test]
fn every_file_of_deploy_system_is_written() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/system");
    let mut written: Vec<String> = all(true).into_iter().map(|(n, _)| n).collect();
    // These are rendered from more than the layout and written on their own.
    // Their files still have to ship, so their names stand beside the
    // written ones.
    written.extend(INSTANCE_ONLY.iter().map(|n| (*n).to_owned()));
    let mut seen = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(
            written.contains(&name),
            "{name} is in deploy/system but not written"
        );
        seen += 1;
    }
    assert_eq!(seen, written.len(), "{written:?}");
}

/// An annex the settings register keeps its releases in a folder no other
/// part of industry has, whatever its name: one named `gate` or `upgrade`
/// has neither the gate user's home nor root's upgrade folder (#3223).
/// Obeya's folder is where it was.
#[test]
fn an_annexs_releases_are_in_a_folder_of_its_own() {
    let l = provision::layout::Layout::under(std::path::Path::new("/r"));
    for name in ["gate", "upgrade", "sample"] {
        let at = l.annex_releases(name);
        assert_eq!(
            at,
            std::path::Path::new("/r/var/lib").join(format!("industry-annex-{name}"))
        );
        assert!(at != l.gate_home() && at != l.upgrade(), "{name}");
    }
    assert_eq!(
        l.annex_releases(settings::view::annex::NAME),
        std::path::Path::new("/r/var/lib/industry-obeya")
    );
}

/// The adapter host may give each connection 64 MiB of wasm memory, and
/// from tehas v2.2.1 it serves 16 at once: 1 GiB for them, and as much
/// again for the host's own work beside them, as the factory's own unit
/// says (tehas-app/tehas-factory#5719). The container's unit is held to
/// the same lines by the law in service-containers.
#[test]
fn the_adapter_hosts_memory_holds_sixteen_connections() {
    let max: Vec<&str> = ADAPTER_TEMPLATE
        .lines()
        .filter_map(|l| l.strip_prefix("MemoryMax="))
        .collect();
    assert_eq!(max, ["2G"], "{ADAPTER_TEMPLATE}");
}

/// Every line of the service that is the way to the factories' read interface.
/// It has a user of its own with no right and no secret, reaches the bridge
/// alone and listens at one port: a line that goes or comes is meant.
const READ_FORWARD_SERVICE: [&str; 41] = [
    "DynamicUser=yes",
    "ExecStart=/tmp/x/usr/local/bin/industry-gateway read-forward --listen 192.0.2.1:8483 --workshop 192.0.2.9 --factories /tmp/x/var/lib/industry-read/factories",
    "Restart=always",
    "RestartSec=10",
    "RestartPreventExitStatus=64",
    "UMask=0077",
    "LimitNOFILE=1024",
    "Environment=TOKIO_WORKER_THREADS=2",
    "TasksMax=16",
    "MemoryMax=384M",
    "MemorySwapMax=0",
    "CPUQuota=100%",
    "LimitCORE=0",
    "ProtectHome=yes",
    "ProtectSystem=strict",
    "InaccessiblePaths=-/etc/industry -/etc/credstore -/etc/credstore.encrypted -/var/lib/industry -/var/lib/industry-workshop -/var/lib/tehas -/var/lib/incus -/run/dbus",
    "PrivateTmp=yes",
    "PrivateDevices=yes",
    "NoNewPrivileges=yes",
    "CapabilityBoundingSet=",
    "AmbientCapabilities=",
    "ProtectKernelTunables=yes",
    "ProtectKernelModules=yes",
    "ProtectKernelLogs=yes",
    "ProtectControlGroups=yes",
    "ProtectClock=yes",
    "ProtectHostname=yes",
    "ProtectProc=invisible",
    "RestrictNamespaces=yes",
    "RestrictRealtime=yes",
    "RestrictSUIDSGID=yes",
    "LockPersonality=yes",
    "MemoryDenyWriteExecute=yes",
    "SystemCallArchitectures=native",
    "SystemCallFilter=@system-service",
    "SystemCallErrorNumber=EPERM",
    "RestrictAddressFamilies=AF_INET",
    "IPAddressDeny=any",
    "IPAddressAllow=192.0.2.1/24",
    "SocketBindDeny=any",
    "SocketBindAllow=ipv4:tcp:8483",
];

#[test]
fn the_way_to_the_read_interface_has_no_rights_and_the_bridge_alone() {
    let l = Layout::under(Path::new("/tmp/x"));
    let at = |text: &str| text.parse().unwrap();
    let unit = read_forward_unit(&l, at("192.0.2.1"), at("192.0.2.9"));
    let (_, service) = unit.split_once("[Service]\n").unwrap();
    let (service, _) = service.split_once("[Install]\n").unwrap();
    let lines = service.lines();
    let lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
    assert_eq!(lines.collect::<Vec<_>>(), READ_FORWARD_SERVICE);
    let marks = unit.replace("@system-service", "");
    assert!(!marks.contains('@'), "a placeholder is left: {unit}");
}
