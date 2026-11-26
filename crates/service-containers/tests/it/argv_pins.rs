//! The full argv pins of the shared container recipe (IND-B65 fold 1):
//! every step of `container_steps`, `steps` and `start_steps`, for the
//! wizard and for Obeya, compared whole, not by substring. Nothing else
//! pins the state modes, the useradd line, the apparmor rule, the limits,
//! the probes or the directory modes, and a later move of these steps (the
//! machine port of IND-G1 8a/8b) has to keep them. The pins are what the
//! two files said apart before the fold: the text here was diffed against
//! the same builders at 234ab70a, before the fold, and matched byte for
//! byte.
//!
//! IND-G1 slice 5a reshaped `Step` (an `act`, and `unless` as a `Probe`).
//! The pins were rewritten for it, and every argv, its order, the say
//! lines, the modes, the env and the stdin were diffed against the
//! pins before it and matched. One step changed: "wait for systemd" is
//! now the machine port's `WaitBooted`, not a `timeout ... systemctl
//! is-system-running` line on the host.

use std::net::Ipv4Addr;
use std::path::Path;

use provision::create::Step;
use service_containers::workshop::Put;
use service_containers::{obeya, wizard};

const IMAGE: &str = "images:ubuntu/24.04";
/// The whole vector, step by step, field by field: any change to an argv,
/// a name, an env, a bound, a stdin or a probe shows here.
fn said(steps: &[Step]) -> String {
    format!("{steps:#?}")
}

const PORT: u16 = 8137;

fn address() -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, 5)
}

/// The put shapes both services use: a secret under its secrets directory
/// (written through standard input), a config, a key file, and a systemd
/// unit (the one put that goes in whole, so it is partitioned out).
fn puts(secrets: &str, config: &str, key_file: &str, unit: &str) -> Vec<Put> {
    vec![
        Put {
            path: format!("{secrets}/TOKEN"),
            owner: "root",
            mode: "0640",
            text: "a-secret".to_owned(),
        },
        Put {
            path: config.to_owned(),
            owner: "root",
            mode: "0644",
            text: "{\"a\":1}".to_owned(),
        },
        Put {
            path: key_file.to_owned(),
            owner: "root",
            mode: "0600",
            text: "KEY=a-secret\n".to_owned(),
        },
        Put {
            path: unit.to_owned(),
            owner: "root",
            mode: "0644",
            text: "[Service]\n".to_owned(),
        },
    ]
}

fn wizard_machine() -> wizard::WizardMachine<'static> {
    wizard::WizardMachine {
        image: IMAGE,
        bin: Path::new("/opt/industry/wizard/industry-wizard"),
        puts: puts(
            "/etc/industry-wizard/secrets",
            "/etc/industry-wizard/config.json",
            "/etc/industry-wizard/key.env",
            "/etc/systemd/system/industry-wizard.service",
        ),
    }
}

fn obeya_machine() -> obeya::ObeyaMachine<'static> {
    obeya::ObeyaMachine {
        image: IMAGE,
        bin: Path::new("/opt/obeya/bin"),
        puts: puts(
            "/etc/tehas-obeya/secrets",
            "/etc/tehas-obeya/config.json",
            "/etc/tehas-obeya/key.env",
            "/etc/systemd/system/tehas-obeya.service",
        ),
    }
}

#[test]
fn the_wizard_container_is_made_by_these_steps() {
    assert_eq!(
        said(&wizard::container_steps(IMAGE, address())),
        r##"[
    Step {
        what: "make the container wizard",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "launch",
                    "images:ubuntu/24.04",
                    "wizard",
                    "-c",
                    "limits.cpu=1",
                    "-c",
                    "limits.memory=1GiB",
                    "-c",
                    "raw.apparmor=signal (send) peer=**,\nptrace (read) peer=**,",
                    "--device",
                    "eth0,security.port_isolation=true",
                    "--device",
                    "eth0,ipv4.address=192.0.2.5",
                    "--device",
                    "eth0,security.ipv4_filtering=true",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "info",
                        "wizard",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "start it",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "start",
                    "wizard",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "wizard",
                        "--",
                        "true",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "wait for systemd",
        act: Machine {
            on: "wizard",
            act: WaitBooted,
        },
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "give the container its own network device",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "config",
                    "device",
                    "override",
                    "wizard",
                    "eth0",
                    "security.port_isolation=true",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "config",
                        "device",
                        "get",
                        "wizard",
                        "eth0",
                        "security.port_isolation",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "isolate it from the factories",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "config",
                    "device",
                    "set",
                    "wizard",
                    "eth0",
                    "security.port_isolation=true",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "sh",
                    args: [
                        "-c",
                        "test \"$(incus config device get wizard eth0 security.port_isolation)\" = true",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "fix its address on the bridge",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "config",
                    "device",
                    "set",
                    "wizard",
                    "eth0",
                    "ipv4.address=192.0.2.5",
                    "security.ipv4_filtering=true",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "sh",
                    args: [
                        "-c",
                        "test \"$(incus config device get wizard eth0 ipv4.address)\" = 192.0.2.5 && test \"$(incus config device get wizard eth0 security.ipv4_filtering)\" = true",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "wait for the boot to end",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "timeout",
                    "180",
                    "sh",
                    "-c",
                    "until s=\"$(systemctl is-system-running 2>/dev/null)\"; [ \"$s\" = running ] || [ \"$s\" = degraded ]; do sleep 1; done",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "refresh the package index",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "apt-get",
                    "update",
                    "-q",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "wizard",
                        "--",
                        "sh",
                        "-c",
                        "command -v git",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "install git",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--env",
                    "DEBIAN_FRONTEND=noninteractive",
                    "--",
                    "apt-get",
                    "install",
                    "-y",
                    "-q",
                    "--no-install-recommends",
                    "git",
                    "ca-certificates",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "wizard",
                        "--",
                        "sh",
                        "-c",
                        "command -v git",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "leave no setuid file in the container",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "find",
                    "/",
                    "-xdev",
                    "-type",
                    "f",
                    "-perm",
                    "/6000",
                    "-exec",
                    "chmod",
                    "ug-s",
                    "{}",
                    "+",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make the wizard's user",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "useradd",
                    "--system",
                    "--home-dir",
                    "/var/lib/industry-wizard",
                    "--no-create-home",
                    "--shell",
                    "/usr/sbin/nologin",
                    "wizard",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "wizard",
                        "--",
                        "id",
                        "-u",
                        "wizard",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make /var/lib/industry-wizard",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "install",
                    "-d",
                    "-m",
                    "0750",
                    "-o",
                    "wizard",
                    "-g",
                    "wizard",
                    "/var/lib/industry-wizard",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "wizard",
                        "--",
                        "test",
                        "-d",
                        "/var/lib/industry-wizard",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make /etc/industry-wizard",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "install",
                    "-d",
                    "-m",
                    "0750",
                    "-o",
                    "root",
                    "-g",
                    "wizard",
                    "/etc/industry-wizard",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "wizard",
                        "--",
                        "test",
                        "-d",
                        "/etc/industry-wizard",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make /etc/industry-wizard/secrets",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "install",
                    "-d",
                    "-m",
                    "0750",
                    "-o",
                    "root",
                    "-g",
                    "wizard",
                    "/etc/industry-wizard/secrets",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "wizard",
                        "--",
                        "test",
                        "-d",
                        "/etc/industry-wizard/secrets",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
]"##
    );
}

#[test]
fn the_wizard_files_and_program_are_put_by_these_steps() {
    assert_eq!(
        said(&wizard::steps(&wizard_machine())),
        r##"[
    Step {
        what: "forget what the last run applied",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "rm",
                    "-f",
                    "/var/lib/industry-wizard.applied",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "write /etc/industry-wizard/secrets/TOKEN",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "sh",
                    "-c",
                    "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"",
                    "put",
                    "/etc/industry-wizard/secrets/TOKEN",
                    "root:wizard",
                    "0640",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: Some(
            "a-secret",
        ),
        last_error: false,
        within: None,
    },
    Step {
        what: "write /etc/industry-wizard/config.json",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "sh",
                    "-c",
                    "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"",
                    "put",
                    "/etc/industry-wizard/config.json",
                    "root:wizard",
                    "0644",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: Some(
            "{\"a\":1}",
        ),
        last_error: false,
        within: None,
    },
    Step {
        what: "write /etc/industry-wizard/key.env",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "sh",
                    "-c",
                    "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"",
                    "put",
                    "/etc/industry-wizard/key.env",
                    "root:wizard",
                    "0600",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: Some(
            "KEY=a-secret\n",
        ),
        last_error: false,
        within: None,
    },
    Step {
        what: "push industry-wizard",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "file",
                    "push",
                    "/opt/industry/wizard/industry-wizard/industry-wizard",
                    "wizard/usr/local/bin/.industry-wizard.new",
                    "--uid",
                    "0",
                    "--gid",
                    "0",
                    "--mode",
                    "0755",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "put industry-wizard in place",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "mv",
                    "-f",
                    "/usr/local/bin/.industry-wizard.new",
                    "/usr/local/bin/industry-wizard",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make /etc/systemd/system/industry-wizard.service.d",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "install",
                    "-d",
                    "-m",
                    "0755",
                    "-o",
                    "root",
                    "-g",
                    "root",
                    "/etc/systemd/system/industry-wizard.service.d",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "wizard",
                        "--",
                        "test",
                        "-d",
                        "/etc/systemd/system/industry-wizard.service.d",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "write /etc/systemd/system/industry-wizard.service",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "sh",
                    "-c",
                    "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"",
                    "put",
                    "/etc/systemd/system/industry-wizard.service",
                    "root:root",
                    "0644",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: Some(
            "[Service]\n",
        ),
        last_error: false,
        within: None,
    },
    Step {
        what: "systemd: read the unit",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "systemctl",
                    "daemon-reload",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
]"##
    );
}

#[test]
fn the_wizard_is_started_by_these_steps() {
    assert_eq!(
        said(&wizard::start_steps(&wizard_machine(), address(), PORT)),
        r##"[
    Step {
        what: "start the wizard at boot",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "systemctl",
                    "enable",
                    "industry-wizard.service",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "start the wizard with what was written",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "systemctl",
                    "restart",
                    "industry-wizard.service",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "see the wizard answer",
        act: Host(
            HostLine {
                program: "sh",
                args: [
                    "-c",
                    "test \"$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 -o /dev/null -w '%{http_code}' http://192.0.2.5:8137/)\" != 000",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "remove the secrets the settings dropped",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "wizard",
                    "--",
                    "find",
                    "/etc/industry-wizard/secrets",
                    "-mindepth",
                    "1",
                    "-maxdepth",
                    "1",
                    "!",
                    "-name",
                    "TOKEN",
                    "-delete",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
]"##
    );
}

#[test]
fn obeya_container_is_made_by_these_steps() {
    assert_eq!(
        said(&obeya::container_steps(IMAGE, address())),
        r##"[
    Step {
        what: "make the container obeya",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "launch",
                    "images:ubuntu/24.04",
                    "obeya",
                    "-c",
                    "limits.cpu=1",
                    "-c",
                    "limits.memory=1GiB",
                    "-c",
                    "raw.apparmor=signal (send) peer=**,\nptrace (read) peer=**,",
                    "--device",
                    "eth0,security.port_isolation=true",
                    "--device",
                    "eth0,ipv4.address=192.0.2.5",
                    "--device",
                    "eth0,security.ipv4_filtering=true",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "info",
                        "obeya",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "start it",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "start",
                    "obeya",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "obeya",
                        "--",
                        "true",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "wait for systemd",
        act: Machine {
            on: "obeya",
            act: WaitBooted,
        },
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "give the container its own network device",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "config",
                    "device",
                    "override",
                    "obeya",
                    "eth0",
                    "security.port_isolation=true",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "config",
                        "device",
                        "get",
                        "obeya",
                        "eth0",
                        "security.port_isolation",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "isolate it from the factories",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "config",
                    "device",
                    "set",
                    "obeya",
                    "eth0",
                    "security.port_isolation=true",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "sh",
                    args: [
                        "-c",
                        "test \"$(incus config device get obeya eth0 security.port_isolation)\" = true",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "fix its address on the bridge",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "config",
                    "device",
                    "set",
                    "obeya",
                    "eth0",
                    "ipv4.address=192.0.2.5",
                    "security.ipv4_filtering=true",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "sh",
                    args: [
                        "-c",
                        "test \"$(incus config device get obeya eth0 ipv4.address)\" = 192.0.2.5 && test \"$(incus config device get obeya eth0 security.ipv4_filtering)\" = true",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "wait for the boot to end",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "timeout",
                    "180",
                    "sh",
                    "-c",
                    "until s=\"$(systemctl is-system-running 2>/dev/null)\"; [ \"$s\" = running ] || [ \"$s\" = degraded ]; do sleep 1; done",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "refresh the package index",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "apt-get",
                    "update",
                    "-q",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "obeya",
                        "--",
                        "sh",
                        "-c",
                        "test -s /etc/ssl/certs/ca-certificates.crt",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "install the trusted roots",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--env",
                    "DEBIAN_FRONTEND=noninteractive",
                    "--",
                    "apt-get",
                    "install",
                    "-y",
                    "-q",
                    "--no-install-recommends",
                    "ca-certificates",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "obeya",
                        "--",
                        "sh",
                        "-c",
                        "test -s /etc/ssl/certs/ca-certificates.crt",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "leave no setuid file in the container",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "find",
                    "/",
                    "-xdev",
                    "-type",
                    "f",
                    "-perm",
                    "/6000",
                    "-exec",
                    "chmod",
                    "ug-s",
                    "{}",
                    "+",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make Obeya's user",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "useradd",
                    "--system",
                    "--home-dir",
                    "/var/lib/tehas-obeya",
                    "--no-create-home",
                    "--shell",
                    "/usr/sbin/nologin",
                    "obeya",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "obeya",
                        "--",
                        "id",
                        "-u",
                        "obeya",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make /var/lib/tehas-obeya",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "install",
                    "-d",
                    "-m",
                    "0700",
                    "-o",
                    "obeya",
                    "-g",
                    "obeya",
                    "/var/lib/tehas-obeya",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "obeya",
                        "--",
                        "test",
                        "-d",
                        "/var/lib/tehas-obeya",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make /etc/tehas-obeya",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "install",
                    "-d",
                    "-m",
                    "0750",
                    "-o",
                    "root",
                    "-g",
                    "obeya",
                    "/etc/tehas-obeya",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "obeya",
                        "--",
                        "test",
                        "-d",
                        "/etc/tehas-obeya",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make /etc/tehas-obeya/secrets",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "install",
                    "-d",
                    "-m",
                    "0750",
                    "-o",
                    "root",
                    "-g",
                    "obeya",
                    "/etc/tehas-obeya/secrets",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "obeya",
                        "--",
                        "test",
                        "-d",
                        "/etc/tehas-obeya/secrets",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
]"##
    );
}

#[test]
fn obeya_files_and_program_are_put_by_these_steps() {
    assert_eq!(
        said(&obeya::steps(&obeya_machine())),
        r##"[
    Step {
        what: "forget what the last run applied",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "rm",
                    "-f",
                    "/var/lib/tehas-obeya.applied",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "write /etc/tehas-obeya/secrets/TOKEN",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "sh",
                    "-c",
                    "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"",
                    "put",
                    "/etc/tehas-obeya/secrets/TOKEN",
                    "root:obeya",
                    "0640",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: Some(
            "a-secret",
        ),
        last_error: false,
        within: None,
    },
    Step {
        what: "write /etc/tehas-obeya/config.json",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "sh",
                    "-c",
                    "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"",
                    "put",
                    "/etc/tehas-obeya/config.json",
                    "root:obeya",
                    "0644",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: Some(
            "{\"a\":1}",
        ),
        last_error: false,
        within: None,
    },
    Step {
        what: "write /etc/tehas-obeya/key.env",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "sh",
                    "-c",
                    "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"",
                    "put",
                    "/etc/tehas-obeya/key.env",
                    "root:obeya",
                    "0600",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: Some(
            "KEY=a-secret\n",
        ),
        last_error: false,
        within: None,
    },
    Step {
        what: "push tehas-obeya",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "file",
                    "push",
                    "/opt/obeya/bin/tehas-obeya",
                    "obeya/usr/local/bin/.tehas-obeya.new",
                    "--uid",
                    "0",
                    "--gid",
                    "0",
                    "--mode",
                    "0755",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "put tehas-obeya in place",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "mv",
                    "-f",
                    "/usr/local/bin/.tehas-obeya.new",
                    "/usr/local/bin/tehas-obeya",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "make /etc/systemd/system/tehas-obeya.service.d",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "install",
                    "-d",
                    "-m",
                    "0755",
                    "-o",
                    "root",
                    "-g",
                    "root",
                    "/etc/systemd/system/tehas-obeya.service.d",
                ],
            },
        ),
        env: [],
        unless: Some(
            Host(
                HostLine {
                    program: "incus",
                    args: [
                        "exec",
                        "obeya",
                        "--",
                        "test",
                        "-d",
                        "/etc/systemd/system/tehas-obeya.service.d",
                    ],
                },
            ),
        ),
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "write /etc/systemd/system/tehas-obeya.service",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "sh",
                    "-c",
                    "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"",
                    "put",
                    "/etc/systemd/system/tehas-obeya.service",
                    "root:root",
                    "0644",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: Some(
            "[Service]\n",
        ),
        last_error: false,
        within: None,
    },
    Step {
        what: "systemd: read the unit",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "systemctl",
                    "daemon-reload",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
]"##
    );
}

#[test]
fn obeya_is_started_by_these_steps() {
    assert_eq!(
        said(&obeya::start_steps(&obeya_machine(), address(), PORT)),
        r##"[
    Step {
        what: "start Obeya at boot",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "systemctl",
                    "enable",
                    "tehas-obeya.service",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "start Obeya with what was written",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "systemctl",
                    "restart",
                    "tehas-obeya.service",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "see Obeya answer",
        act: Host(
            HostLine {
                program: "sh",
                args: [
                    "-c",
                    "test \"$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 -o /dev/null -w '%{http_code}' http://192.0.2.5:8137/)\" != 000",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
    Step {
        what: "remove the secrets the settings dropped",
        act: Host(
            HostLine {
                program: "incus",
                args: [
                    "exec",
                    "obeya",
                    "--",
                    "find",
                    "/etc/tehas-obeya/secrets",
                    "-mindepth",
                    "1",
                    "-maxdepth",
                    "1",
                    "!",
                    "-name",
                    "TOKEN",
                    "-delete",
                ],
            },
        ),
        env: [],
        unless: None,
        stdin: None,
        last_error: false,
        within: None,
    },
]"##
    );
}
