//! init's preflight: what stops it before it changes the host, and what it
//! fixes.

use crate::common::{line, unless};
use std::net::Ipv4Addr;

use industry_host::preflight::{
    Facts, Fix, Net, Want, check, fix_steps, forward_unit, gather, parse_kernel, parse_nets,
    parse_systemd,
};
use provision::Call;

fn good() -> Facts {
    Facts {
        kernel: (6, 18),
        systemd: 257,
        cgroup2: true,
        apt: true,
        lxd: false,
        incus: Some((7, 7)),
        docker: false,
        ufw: false,
        firewalld: false,
        nets: vec![Net {
            name: "eth0".into(),
            addr: Ipv4Addr::new(198, 51, 100, 7),
            prefix: 24,
        }],
        project: Some("default".to_owned()),
    }
}

const BRIDGE: Option<(Ipv4Addr, u8)> = Some((Ipv4Addr::new(192, 0, 2, 1), 24));

#[test]
fn a_good_host_has_nothing_to_do() {
    let r = check(&good(), BRIDGE, None);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert!(r.fixes.is_empty());
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
}

/// With no setting, the client on `default` is the whole of the question,
/// and a host whose client is elsewhere is only warned of it: such a host
/// keeps working today, so the check must refuse nothing.
#[test]
fn the_default_project_says_nothing() {
    let f = Facts {
        project: Some("default".to_owned()),
        ..good()
    };
    assert!(check(&f, BRIDGE, None).warnings.is_empty());
    let f = Facts {
        project: None,
        ..good()
    };
    assert!(check(&f, BRIDGE, None).warnings.is_empty());
}

#[test]
fn a_foreign_project_is_warned_of_and_still_passes() {
    let f = Facts {
        project: Some("tehas-lab".to_owned()),
        ..good()
    };
    let r = check(&f, BRIDGE, None);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
    let w = &r.warnings[0];
    assert!(w.contains("tehas-lab"), "{w}");
    assert!(w.contains("with incus project switch default"), "{w}");
    assert!(
        !w.contains("until industry has a setting"),
        "the setting exists now: {w}"
    );
}

/// With `[backend] project`, the client on that project says nothing and a
/// client elsewhere is warned of the setting by its name: the port carries
/// the flag either way, so the warning stops nothing.
#[test]
fn the_settings_project_moves_the_warning() {
    let lab = Facts {
        project: Some("tehas-lab".to_owned()),
        ..good()
    };
    // The client on the settings' project: the question is answered, said
    // nothing of.
    let r = check(&lab, BRIDGE, Some(("tehas-lab", Want::Setting)));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    // The client on another: warned, and warned of the setting.
    let r = check(&lab, BRIDGE, Some(("default", Want::Setting)));
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
    let w = &r.warnings[0];
    assert!(
        w.contains("tehas-lab") && w.contains("[backend] project"),
        "{w}"
    );
    assert!(w.contains("with incus project switch default"), "{w}");
    // The setting names its own project: the client on `default` is the
    // stranger now, and the words say where to switch, and not "back":
    // the client never was there.
    let r = check(&good(), BRIDGE, Some(("tehas-lab", Want::Setting)));
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
    assert!(
        r.warnings[0].contains("switch to it with incus project switch tehas-lab"),
        "{}",
        r.warnings[0]
    );
    // A warning still stops nothing.
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(w.lines().count(), 1, "one line: {w}");
}

/// A run's `--project` names its own source: the words say the flag, not
/// the setting, so a person finds the value where it was given.
#[test]
fn a_flag_project_names_the_flag_not_the_setting() {
    let r = check(&good(), BRIDGE, Some(("tehas-lab", Want::Flag)));
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
    let w = &r.warnings[0];
    assert!(
        w.contains("(the run's --project)")
            && w.contains("switch to it with incus project switch tehas-lab"),
        "{w}"
    );
    assert!(
        !w.contains("[backend] project"),
        "a flag run does not blame the setting: {w}"
    );
    assert!(r.problems.is_empty(), "{:?}", r.problems);
}

/// Gather asks the machine port, not the command line: the fake answers with
/// its own word for the selected project and keeps the call.
#[test]
fn gather_reads_the_selected_project_from_the_port() {
    let h = crate::common::Host::default();
    h.port().with_project(Some("tehas-lab"));
    h.answer("uname -r", 0, "6.18.0-1-amd64\n");
    h.answer("systemctl --version", 0, "systemd 257 (257.9)\n");
    h.answer("test -e /sys/fs/cgroup/cgroup.controllers", 0, "yes\n");
    h.answer(
        "ip -j -4 addr",
        0,
        "[{\"ifname\":\"eth0\",\"addr_info\":[{\"local\":\"198.51.100.7\",\"prefixlen\":24}]}]",
    );
    h.answer("ip -j -4 route", 0, "[]");
    h.answer("sh -c snap list lxd", 1, "");
    let f = gather(&h).expect("a host that answers the preflight");
    assert_eq!(f.project.as_deref(), Some("tehas-lab"));
    assert!(
        h.port().calls().contains(&Call::Project),
        "the port was asked for the project"
    );
    let r = check(&f, BRIDGE, None);
    assert!(r.problems.is_empty(), "{:?}", r.problems);
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
}

#[test]
fn old_kernel_is_a_problem() {
    let f = Facts {
        kernel: (6, 8),
        ..good()
    };
    let r = check(&f, BRIDGE, None);
    assert!(
        r.problems.iter().any(|p| p.contains("6.12")),
        "{:?}",
        r.problems
    );
}

#[test]
fn old_systemd_and_cgroup_v1_are_problems() {
    let f = Facts {
        systemd: 254,
        cgroup2: false,
        ..good()
    };
    let r = check(&f, BRIDGE, None);
    assert_eq!(
        r.problems.len(),
        2,
        "every problem is listed: {:?}",
        r.problems
    );
}

#[test]
fn lxd_stops_with_the_reason() {
    let f = Facts {
        lxd: true,
        ..good()
    };
    let r = check(&f, BRIDGE, None);
    assert!(
        r.problems.iter().any(|p| p.contains("lxd-to-incus")),
        "{:?}",
        r.problems
    );
}

#[test]
fn old_incus_is_a_problem() {
    for (major, minor) in [(6, 0), (7, 6)] {
        let f = Facts {
            incus: Some((major, minor)),
            ..good()
        };
        assert_eq!(
            check(&f, BRIDGE, None).problems,
            [format!(
                "Incus is {major}.{minor}; industry needs 7.7 or newer"
            )]
        );
    }
}

#[test]
fn no_incus_on_apt_is_a_fix() {
    let f = Facts {
        incus: None,
        ..good()
    };
    let r = check(&f, BRIDGE, None);
    assert!(r.problems.is_empty());
    assert_eq!(r.fixes, [Fix::InstallIncus]);
}

#[test]
fn no_incus_without_apt_is_a_problem() {
    let f = Facts {
        incus: None,
        apt: false,
        ..good()
    };
    assert!(!check(&f, BRIDGE, None).problems.is_empty());
}

#[test]
fn bridge_clash_names_the_net() {
    let mut f = good();
    f.nets.push(Net {
        name: "wg0".into(),
        addr: Ipv4Addr::new(192, 0, 2, 0),
        prefix: 16,
    });
    let r = check(&f, BRIDGE, None);
    assert!(
        r.problems.iter().any(|p| p.contains("wg0")),
        "{:?}",
        r.problems
    );
}

#[test]
fn own_bridge_is_not_a_clash() {
    let mut f = good();
    f.nets.push(Net {
        name: "incusbr0".into(),
        addr: Ipv4Addr::new(192, 0, 2, 1),
        prefix: 24,
    });
    assert!(check(&f, BRIDGE, None).problems.is_empty());
}

#[test]
fn docker_ufw_and_firewalld_are_fixes() {
    let f = Facts {
        docker: true,
        ufw: true,
        firewalld: true,
        ..good()
    };
    assert_eq!(
        check(&f, BRIDGE, None).fixes,
        [Fix::DockerForward, Fix::Ufw, Fix::Firewalld]
    );
}

#[test]
fn docker_fix_never_restarts_docker() {
    for fix in [
        Fix::DockerForward,
        Fix::Ufw,
        Fix::Firewalld,
        Fix::InstallIncus,
    ] {
        for step in fix_steps(fix, "incusbr0") {
            let line = line(&step).args.join(" ");
            assert!(
                !(line.contains("restart") && line.contains("docker")),
                "{fix:?}: {line}"
            );
        }
    }
    let unit = forward_unit("incusbr0");
    assert!(unit.contains("After=docker.service"));
    assert!(unit.contains("-C DOCKER-USER -i incusbr0 -j ACCEPT"));
    assert!(unit.contains("-I DOCKER-USER -i incusbr0 -j ACCEPT"));
    assert!(unit.contains("RELATED,ESTABLISHED"));
}

#[test]
fn ufw_and_firewalld_rules_name_the_bridge() {
    let ufw: Vec<String> = fix_steps(Fix::Ufw, "incusbr0")
        .iter()
        .map(|s| format!("{} {}", line(s).program, line(s).args.join(" ")))
        .collect();
    assert_eq!(
        ufw,
        [
            "ufw allow in on incusbr0",
            "ufw route allow in on incusbr0",
            "ufw route allow out on incusbr0"
        ]
    );
    let fw: Vec<String> = fix_steps(Fix::Firewalld, "incusbr0")
        .iter()
        .map(|s| line(s).args.join(" "))
        .collect();
    assert_eq!(
        fw,
        [
            "--zone=trusted --change-interface=incusbr0 --permanent",
            "--reload"
        ]
    );
}

#[test]
fn docker_fix_is_skipped_when_enabled() {
    let s = &fix_steps(Fix::DockerForward, "incusbr0")[0];
    assert_eq!(
        unless(s),
        (
            "systemctl",
            "is-enabled --quiet industry-forward.service".to_owned()
        )
    );
}

#[test]
fn forward_rules_keep_factories_out_of_docker_bridges() {
    let unit = forward_unit("incusbr0");
    let at = |s: &str| unit.find(s).unwrap_or_else(|| panic!("no {s:?} in {unit}"));
    // Each line inserts at the top, so a later line ends up above.
    let accept = at("-I DOCKER-USER -i incusbr0 -j ACCEPT");
    assert!(at("-I DOCKER-USER -i incusbr0 -o docker0 -j RETURN") > accept);
    assert!(at("-I DOCKER-USER -i incusbr0 -o br-+ -j RETURN") > accept);
}

#[test]
fn versions_are_read_from_what_the_tools_print() {
    assert_eq!(parse_kernel("6.18.0-1-amd64"), Some((6, 18)));
    assert_eq!(parse_kernel("7.0.0-31-generic"), Some((7, 0)));
    assert_eq!(parse_systemd("systemd 257 (257.9-1)\n+PAM"), Some(257));
}

#[test]
fn nets_come_from_addresses_and_routes() {
    let addr = r#"[{"ifname":"lo","addr_info":[{"local":"127.0.0.1","prefixlen":8}]},
        {"ifname":"eth0","addr_info":[{"local":"198.51.100.7","prefixlen":24}]}]"#;
    let route = r#"[{"dst":"default","dev":"eth0"},{"dst":"203.0.113.0/24","dev":"wg0"},{"dst":"203.0.113.9","dev":"tun0"}]"#;
    let nets = parse_nets(addr, route).unwrap();
    let names: Vec<_> = nets.iter().map(|n| (n.name.as_str(), n.prefix)).collect();
    assert_eq!(names, [("lo", 8), ("eth0", 24), ("wg0", 24), ("tun0", 32)]);
}

#[test]
fn own_bridge_route_is_not_a_clash() {
    let mut f = good();
    f.nets.push(Net {
        name: "incusbr0".into(),
        addr: Ipv4Addr::new(192, 0, 2, 1),
        prefix: 24,
    });
    f.nets.push(Net {
        name: "incusbr0".into(),
        addr: Ipv4Addr::new(192, 0, 2, 0),
        prefix: 24,
    });
    assert!(
        check(&f, BRIDGE, None).problems.is_empty(),
        "{:?}",
        check(&f, BRIDGE, None).problems
    );
}
