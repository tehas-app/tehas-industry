//! What `init` checks before it changes the host (spec, "init", step 1): a
//! problem stops it with every problem listed, a fix is a change it makes.

use std::net::Ipv4Addr;

use super::HostRunner;
use provision::MachineHost;
use provision::create::{Runner, Step};

/// A network the host already has: an address on an interface, or a route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Net {
    pub name: String,
    pub addr: Ipv4Addr,
    pub prefix: u8,
}

/// What the host is, as the tools say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    pub kernel: (u32, u32),
    pub systemd: u32,
    pub cgroup2: bool,
    /// Debian or Ubuntu, where init can install Incus.
    pub apt: bool,
    pub lxd: bool,
    pub incus: Option<(u32, u32)>,
    pub docker: bool,
    pub ufw: bool,
    pub firewalld: bool,
    pub nets: Vec<Net>,
    /// The project the host's incus client has selected, None when the host
    /// cannot show it.
    pub project: Option<String>,
}

/// A change init makes so the host can run factories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    InstallIncus,
    /// Docker's FORWARD policy drops the factories' traffic.
    DockerForward,
    Ufw,
    Firewalld,
}

/// What the host is said to do with, not asked about: each line is a
/// warning for the person, and stops nothing.
#[derive(Debug, Default)]
pub struct Report {
    pub problems: Vec<String>,
    pub fixes: Vec<Fix>,
    pub warnings: Vec<String>,
}

/// The bridge init gives the factories. Its address is `[gateway] listen`.
pub const BRIDGE: &str = provision::BRIDGE;

const KERNEL: (u32, u32) = (6, 12);
const SYSTEMD: u32 = 255;
/// The lowest Incus the host may run. Not named `INCUS`, which the
/// incus-argv check reads as a command line written outside the adapter.
const LOWEST_INCUS: (u32, u32) = (7, 2);

/// The project industry's machines live in when the settings name none:
/// this word alone. A client on another is only a warning: such a host
/// keeps working today, and with the setting the flag on every line
/// reaches the machines anyway, so nothing here may refuse it.
const CLIENT_PROJECT: &str = "default";

fn overlaps(a: (Ipv4Addr, u8), b: (Ipv4Addr, u8)) -> bool {
    let p = a.1.min(b.1);
    let mask = if p == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(p))
    };
    u32::from(a.0) & mask == u32::from(b.0) & mask
}

/// Where the project a run wants came from, so the warning can name its
/// own source and not borrow the settings' name for a flag's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// `[backend] project` in the settings.
    Setting,
    /// a `--project` of the run.
    Flag,
}

/// The problems and fixes of a host, for a bridge at `bridge` when the
/// settings are known. `want` is the project the run names and where it
/// came from (`[backend] project` or `--project`): the warning says so
/// when the client has selected another. None leaves the question at
/// `default`.
pub fn check(f: &Facts, bridge: Option<(Ipv4Addr, u8)>, want: Option<(&str, Want)>) -> Report {
    let mut r = Report::default();
    if f.kernel < KERNEL {
        r.problems.push(format!(
            "the kernel is {}.{}; Incus {}.{} needs {}.{} or newer",
            f.kernel.0, f.kernel.1, LOWEST_INCUS.0, LOWEST_INCUS.1, KERNEL.0, KERNEL.1
        ));
    }
    if f.systemd < SYSTEMD {
        r.problems.push(format!(
            "systemd is {}; init needs {SYSTEMD} or newer",
            f.systemd
        ));
    }
    if !f.cgroup2 {
        r.problems.push("the host has no cgroup v2".to_owned());
    }
    if f.lxd {
        r.problems.push(
            "LXD is installed; Incus and LXD cannot share a host. Move its instances with \
             lxd-to-incus and remove LXD, or use another host"
                .to_owned(),
        );
    }
    match f.incus {
        Some(v) if v < LOWEST_INCUS => r.problems.push(format!(
            "Incus is {}.{}; industry needs {}.{} or newer",
            v.0, v.1, LOWEST_INCUS.0, LOWEST_INCUS.1
        )),
        Some(_) => {}
        None if f.apt => r.fixes.push(Fix::InstallIncus),
        None => r.problems.push(format!(
            "Incus is not installed and init installs it only on Debian or Ubuntu; \
             install Incus {}.{} or newer, then run init again",
            LOWEST_INCUS.0, LOWEST_INCUS.1
        )),
    }
    if let Some(b) = bridge {
        r.problems.extend(clashes(f, b));
    }
    if f.docker {
        r.fixes.push(Fix::DockerForward);
    }
    if f.ufw {
        r.fixes.push(Fix::Ufw);
    }
    if f.firewalld {
        r.fixes.push(Fix::Firewalld);
    }
    if let Some(p) = &f.project {
        let wanted = want.map(|(w, _)| w).unwrap_or(CLIENT_PROJECT);
        if p != wanted {
            // A named want may live ahead of the client, not behind it:
            // "back" fits the default the client wandered off, and "to it"
            // fits the project industry asks the client to move to.
            let (not, source, move_to) = match want {
                Some((_, Want::Setting)) => (
                    format!("industry's {wanted:?}"),
                    " ([backend] project)",
                    "switch to it",
                ),
                Some((_, Want::Flag)) => (
                    format!("industry's {wanted:?}"),
                    " (the run's --project)",
                    "switch to it",
                ),
                None => (format!("{CLIENT_PROJECT:?}"), "", "switch it back"),
            };
            r.warnings.push(format!(
                "the incus client's selected project is {p:?}, not {not}{source}: \
                 {move_to} with incus project switch {wanted}"
            ));
        }
    }
    r
}

/// The host's networks a bridge at `b` would overlap, as problems. The
/// bridge itself, already made, is not one.
pub fn clashes(f: &Facts, b: (Ipv4Addr, u8)) -> Vec<String> {
    f.nets
        .iter()
        // The bridge itself, its address and its route, once made: the
        // settings phase checks it is at the address the settings want.
        .filter(|n| n.name != BRIDGE)
        .filter(|n| overlaps(b, (n.addr, n.prefix)))
        .map(|n| {
            format!(
                "the bridge's {}/{} overlaps {} ({}/{}); change [gateway] listen",
                b.0, b.1, n.name, n.addr, n.prefix
            )
        })
        .collect()
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

const ZABBLY_SOURCES: &str = "printf '%s\\n' 'Enabled: yes' 'Types: deb' \
'URIs: https://pkgs.zabbly.com/incus/stable' \
\"Suites: $(. /etc/os-release && echo \"$VERSION_CODENAME\")\" 'Components: main' \
\"Architectures: $(dpkg --print-architecture)\" 'Signed-By: /etc/apt/keyrings/zabbly.asc' \
> /etc/apt/sources.list.d/zabbly-incus-stable.sources";

/// The commands of a fix. `DockerForward` also needs `forward_unit`
/// written first; the machine phase does that.
pub fn fix_steps(fix: Fix, bridge_if: &str) -> Vec<Step> {
    match fix {
        Fix::InstallIncus => vec![
            Step::new(
                "the Zabbly key",
                "sh",
                args(&[
                    "-c",
                    "install -d -m 0755 /etc/apt/keyrings && curl -fsSL https://pkgs.zabbly.com/key.asc -o /etc/apt/keyrings/zabbly.asc",
                ]),
            ),
            Step::new(
                "the Zabbly Incus repository",
                "sh",
                args(&["-c", ZABBLY_SOURCES]),
            ),
            Step::new("apt-get update", "apt-get", args(&["update", "-q"])),
            Step::new(
                "install Incus",
                "apt-get",
                args(&["install", "-y", "-q", "incus"]),
            ),
        ],
        Fix::DockerForward => {
            let on = argv_owners::systemd_argv("enable", &["--now"], "industry-forward.service");
            let probe =
                argv_owners::systemd_argv("is-enabled", &["--quiet"], "industry-forward.service");
            vec![
                Step::new("the bridge's DOCKER-USER rules", on[0], args(&on[1..]))
                    .unless_cmd(probe[0], &probe[1..]),
            ]
        }
        Fix::Ufw => ["allow in on", "route allow in on", "route allow out on"]
            .iter()
            .map(|rule| {
                let mut a: Vec<String> = rule.split(' ').map(str::to_owned).collect();
                a.push(bridge_if.to_owned());
                let there = format!("ufw show added | grep -qx 'ufw {}'", a.join(" "));
                Step::new("ufw: the bridge", "ufw", a).unless_cmd("sh", &["-c", &there])
            })
            .collect(),
        Fix::Firewalld => vec![
            Step::new(
                "firewalld: the bridge in the trusted zone",
                "firewall-cmd",
                vec![
                    "--zone=trusted".to_owned(),
                    format!("--change-interface={bridge_if}"),
                    "--permanent".to_owned(),
                ],
            )
            .unless_cmd(
                "firewall-cmd",
                &[
                    "--zone=trusted",
                    &format!("--query-interface={bridge_if}"),
                    "--permanent",
                ],
            ),
            Step::new("firewalld: reload", "firewall-cmd", args(&["--reload"])).unless_cmd(
                "firewall-cmd",
                &["--zone=trusted", &format!("--query-interface={bridge_if}")],
            ),
        ],
    }
}

/// A unit that lets the bridge's traffic through Docker's FORWARD chain now
/// and after every boot, without restarting Docker and without touching
/// its `daemon.json`, whose keys differ between versions. Traffic from the
/// bridge into Docker's own bridges is returned to Docker's rules, so a
/// factory cannot reach the host's containers' unpublished ports. Each line
/// inserts at the top, so the last line is the first rule.
pub fn forward_unit(bridge_if: &str) -> String {
    let rule = |r: &str| {
        format!("ExecStart=/bin/sh -c 'iptables -C {r} 2>/dev/null || iptables -I {r}'\n")
    };
    let rules: String = [
        format!("DOCKER-USER -o {bridge_if} -m conntrack --ctstate RELATED,ESTABLISHED -j ACCEPT"),
        format!("DOCKER-USER -i {bridge_if} -j ACCEPT"),
        format!("DOCKER-USER -i {bridge_if} -o br-+ -j RETURN"),
        format!("DOCKER-USER -i {bridge_if} -o docker0 -j RETURN"),
    ]
    .iter()
    .map(|r| rule(r))
    .collect();
    format!(
        "# Docker's FORWARD policy drops what it does not know. These rules let the\n\
         # factories' bridge through, without restarting Docker.\n\
         [Unit]\nDescription=industry: the bridge through Docker's FORWARD chain\n\
         After=docker.service\nPartOf=docker.service\n\n\
         [Service]\nType=oneshot\nRemainAfterExit=yes\n{rules}\n\
         [Install]\nWantedBy=docker.service\n"
    )
}

/// `6.18.0-1-amd64` as (6, 18).
pub fn parse_kernel(release: &str) -> Option<(u32, u32)> {
    let mut it = release.split(['.', '-']);
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

/// `systemd 257 (257.9-1)` as 257.
pub fn parse_systemd(version: &str) -> Option<u32> {
    version.split_whitespace().nth(1)?.parse().ok()
}

/// The host's networks from `ip -j -4 addr` and `ip -j -4 route`.
pub fn parse_nets(addr: &str, route: &str) -> Result<Vec<Net>, String> {
    let read = |t: &str| serde_json::from_str::<serde_json::Value>(t).map_err(|e| e.to_string());
    let mut nets = Vec::new();
    for link in read(addr)?.as_array().into_iter().flatten() {
        let name = link["ifname"].as_str().unwrap_or("?");
        for a in link["addr_info"].as_array().into_iter().flatten() {
            if let (Some(ip), Some(p)) = (a["local"].as_str(), a["prefixlen"].as_u64())
                && let (Ok(addr), Ok(prefix)) = (ip.parse(), u8::try_from(p))
            {
                nets.push(Net {
                    name: name.to_owned(),
                    addr,
                    prefix,
                });
            }
        }
    }
    for r in read(route)?.as_array().into_iter().flatten() {
        let Some(dst) = r["dst"].as_str().filter(|d| *d != "default") else {
            continue;
        };
        let (ip, prefix) = dst.split_once('/').unwrap_or((dst, "32"));
        if let (Ok(addr), Ok(prefix)) = (ip.parse(), prefix.parse()) {
            nets.push(Net {
                name: r["dev"].as_str().unwrap_or("a route").to_owned(),
                addr,
                prefix,
            });
        }
    }
    Ok(nets)
}

fn text<R: Runner>(r: &R, program: &str, a: &[&str]) -> Option<String> {
    let out = r.ask(program, &args(a)).ok()?;
    out.ok()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn yes<R: Runner>(r: &R, program: &str, a: &[&str]) -> bool {
    r.ask(program, &args(a)).is_ok_and(|o| o.ok())
}

/// Ask the host what it is.
pub fn gather<R: HostRunner>(r: &R) -> Result<Facts, String> {
    let kernel = text(r, "uname", &["-r"])
        .and_then(|t| parse_kernel(t.trim()))
        .ok_or("cannot read the kernel version (uname -r)")?;
    let ver = argv_owners::systemd_argv_no_unit("--version", &[]);
    let systemd = text(r, ver[0], &ver[1..])
        .and_then(|t| parse_systemd(&t))
        .ok_or("cannot read the systemd version (systemctl --version)")?;
    let nets = parse_nets(
        &text(r, "ip", &["-j", "-4", "addr"]).ok_or("ip -j -4 addr failed")?,
        &text(r, "ip", &["-j", "-4", "route"]).ok_or("ip -j -4 route failed")?,
    )?;
    Ok(Facts {
        kernel,
        systemd,
        cgroup2: yes(r, "test", &["-e", "/sys/fs/cgroup/cgroup.controllers"]),
        apt: yes(r, "test", &["-e", "/etc/debian_version"]),
        // The packages, not the path: Ubuntu's lxd-installer puts a wrapper
        // at /usr/sbin/lxd with no LXD behind it.
        lxd: yes(
            r,
            "sh",
            &[
                "-c",
                "snap list lxd >/dev/null 2>&1 || dpkg-query -W -f='${Status}' lxd 2>/dev/null | grep -q 'ok installed'",
            ],
        ),
        incus: r
            .host()
            .version()
            .ok()
            .flatten()
            .map(|v| (v.major, v.minor)),
        docker: {
            let active = argv_owners::systemd_argv("is-active", &["--quiet"], "docker");
            yes(r, active[0], &active[1..])
        },
        ufw: text(r, "ufw", &["status"]).is_some_and(|t| t.contains("Status: active")),
        firewalld: yes(r, "firewall-cmd", &["--state"]),
        nets,
        // A question the preflight may not fail on: a host that cannot show
        // its selected project is taken to be on no foreign one.
        project: r.host().project().ok().flatten(),
    })
}
