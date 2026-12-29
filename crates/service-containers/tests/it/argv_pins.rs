//! The full pins of each service container's steps: every step of
//! Obeya's `container_steps`, `steps` and `start_steps`, and
//! of the workshop's container, pi-rukas, clone and workshop steps, run
//! in order on the machine port's fake world and compared whole, not by
//! substring. Nothing else pins the state modes, the useradd lines, the
//! apparmor rule, the limits, the probes or the directory modes.
//!
//! Each pin is what the steps asked of the port and the host as they ran:
//! each call, whole, with who a run is as, where and with what, how long
//! it may take on the host and in the container, whether it keeps its
//! output; each body put and each host command's input; and what each step
//! said. A probe here never holds, so every step runs. A container made
//! by hand has its profile's device, which its steps make its own.
//!
//! Until IND-G1 slice 9 these pins were the lines the steps sent through
//! the adapter (8a and 8b showed each change of line there), and before
//! that the `Debug` of the steps. Moved onto the fake, each pinned step
//! kept its act, its order, its input, its modes and its bounds; the lines
//! the adapter writes for them are its own tests'.

use std::cell::RefCell;
use std::io;
use std::net::Ipv4Addr;
use std::path::Path;

use provision::Output;
use provision::create::{Runner, Step, run_steps};
use provision::{
    Bound, Call, Ended, FakeMachines, Keep, Machines, Presence, Ran, Run, Service, Target,
};
use service_containers::toolchain;
use service_containers::workshop::{self, Found, Put, WorkshopMachine};
use service_containers::{AnnexMachine, annex_container_steps, annex_start_steps, annex_steps};

use crate::common::fake::told;

const IMAGE: &str = "images:ubuntu/24.04";
/// Obeya's entry of the annex registry: the names, paths and words the
/// recipe builds its steps from (#2527 A2).
const SPEC: &settings::view::annex::Spec = &settings::view::annex::OBEYA;
const PORT: u16 = 8137;

fn address() -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, 5)
}

/// The steps' world: the port's fake, whose runs exit 0 and whose
/// questions 1, and a host that answers 0. Each say and host line keeps
/// how many port calls came before it.
struct Pins {
    port: FakeMachines,
    log: RefCell<Vec<(usize, String)>>,
}

impl Pins {
    fn new() -> Pins {
        let port = FakeMachines::new();
        port.guest(|_, run, _, _| {
            Some(Ran {
                ended: Ended::Exit(if run.keep == Keep::FirstLine { 1 } else { 0 }),
                stdout: Vec::new(),
                said: String::new(),
            })
        });
        Pins {
            port,
            log: RefCell::default(),
        }
    }

    fn note(&self, line: String) {
        let seen = self.port.calls().len();
        self.log.borrow_mut().push((seen, line));
    }

    fn host(&self, how: &str, program: &str, args: &[String], stdin: Option<&[u8]>) {
        let mut l = format!("host {how}: {program} {}", args.join(" "));
        l = l.replace(provision::PUT_SH, "$PUT_SH");
        if let Some(s) = stdin {
            l.push_str(&format!(" <<< {:?}", String::from_utf8_lossy(s)));
        }
        self.note(l);
    }

    /// `steps` run in order, each call, line and say.
    fn of(steps: &[Step]) -> String {
        Pins::in_world(Pins::new(), steps)
    }

    /// [`Pins::of`] with `s`'s container there and running, as one made
    /// by hand is: its device its profile's.
    fn there(s: Service, steps: &[Step]) -> String {
        let p = Pins::new();
        p.port.machine(&Target::Service(s), Presence::Running);
        Pins::in_world(p, steps)
    }

    fn in_world(p: Pins, steps: &[Step]) -> String {
        let done = run_steps(&p, steps, &mut |l: &str| p.note(format!("say {l}")));
        assert_eq!(done, Ok(()));
        let calls = p.port.calls();
        let bodies = p.port.bodies();
        let mut out = Vec::new();
        let mut at = 0;
        let log = p.log.borrow().clone();
        for (seen, line) in log {
            out.extend(calls[at..seen].iter().map(|c| shown(c, &bodies)));
            at = seen;
            out.push(line);
        }
        out.extend(calls[at..].iter().map(|c| shown(c, &bodies)));
        let mut text = out.join("\n").replace(provision::PUT_SH, "$PUT_SH");
        text.push('\n');
        text
    }
}

fn secs(b: Bound) -> String {
    let Bound::Within(d) = b;
    format!("within {}s", d.as_secs())
}

/// How a run is carried: whether it keeps its output, its bound on the
/// host and its limit in the container.
fn how(run: &Run) -> String {
    let keep = match run.keep {
        Keep::FirstLine => "ask",
        Keep::UpTo(_) => "ask to a bound",
        Keep::LastLine => "last line",
        Keep::Stream => "stream",
    };
    let mut out = format!("{keep}, {}", secs(run.within));
    if let Some(l) = run.guest_limit {
        out.push_str(&format!(", limit {}s", l.as_secs()));
    }
    out
}

/// A call whole: the tests' words for it, how a run is carried, the
/// body a put took, the limit of a boot.
fn shown(c: &Call, bodies: &[(Target, provision::GuestPath, Vec<u8>)]) -> String {
    let words = told(c);
    match c {
        Call::Exec(_, run, input) => {
            let given = input.map(|n| format!(", {n} bytes in")).unwrap_or_default();
            format!("{words} [{}{given}]", how(run))
        }
        Call::Put(t, to, _) => {
            let body = bodies
                .iter()
                .find(|(at, p, _)| at == t && *p == to.path)
                .map(|(_, _, b)| String::from_utf8_lossy(b).into_owned())
                .unwrap_or_default();
            format!("{words} <<< {body:?}")
        }
        Call::WaitBooted(_, limit) => format!("{words} [within {}s]", limit.as_secs()),
        Call::Launch(_, spec) => format!("{words} {:?}", spec.kind),
        _ => words,
    }
}

impl Runner for Pins {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.port
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.host("ask", program, args, None);
        Ok(Output {
            status: Some(1),
            ..Output::default()
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.host("run", program, args, None);
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.host("input", program, args, Some(stdin));
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }
}

/// The put shapes both services use: a secret under its secrets directory
/// (written through standard input), a config, a key file, and a systemd
/// unit (the one put that goes in whole, so it is partitioned out).
fn puts(secrets: &str, config: &str, key_file: &str, unit: &str) -> Vec<Put> {
    vec![
        Put {
            path: format!("{secrets}/TOKEN"),
            owner: "root".to_owned(),
            mode: "0640",
            text: "a-secret".to_owned(),
        },
        Put {
            path: config.to_owned(),
            owner: "root".to_owned(),
            mode: "0644",
            text: "{\"a\":1}".to_owned(),
        },
        Put {
            path: key_file.to_owned(),
            owner: "root".to_owned(),
            mode: "0600",
            text: "KEY=a-secret\n".to_owned(),
        },
        Put {
            path: unit.to_owned(),
            owner: "root".to_owned(),
            mode: "0644",
            text: "[Service]\n".to_owned(),
        },
    ]
}

fn obeya_machine() -> AnnexMachine<'static> {
    AnnexMachine {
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

fn tools() -> toolchain::Toolchain {
    toolchain::parse(toolchain::VENDORED).unwrap()
}

/// The workshop's container as `workshop create` reads it, with one skill
/// from another repository and one file of each owner.
fn with_workshop<T>(f: impl FnOnce(&WorkshopMachine<'_>) -> T) -> T {
    let t = tools();
    let mills = [workshop::Mill::of("acme-web")];
    let c = WorkshopMachine {
        image: IMAGE,
        tools: &t,
        node: ("https://nodejs.example/node-v1-linux-x64.tar.xz", "aa11"),
        bun: ("https://bun.example/bun-linux-x64.zip", "bb22"),
        bin: Path::new("/opt/industry/bin"),
        adapters: "/opt/industry/adapter".into(),
        skills: Path::new("/opt/industry/skills"),
        repo_skills: vec!["their-skill".to_owned()],
        gate_command: "/opt/industry/bin/industry millwright-gate".to_owned(),
        gate_keys: "/home/industry-gate/.ssh/authorized_keys".into(),
        industry_keys: "/home/industry/.ssh/authorized_keys".into(),
        sudoers: "/etc/sudoers.d/industry-gate".into(),
        puts: vec![
            Put {
                path: format!("{}/A_TOKEN", workshop::SECRETS),
                owner: workshop::USER.to_owned(),
                mode: "0600",
                text: "a-secret\n".to_owned(),
            },
            Put {
                path: workshop::RELAY_KEY.to_owned(),
                owner: workshop::RELAY_USER.to_owned(),
                mode: "0600",
                text: "gw-secret\n".to_owned(),
            },
            Put {
                path: "/etc/systemd/system/industry-workshop.service".to_owned(),
                owner: "root".to_owned(),
                mode: "0644",
                text: "[Service]\n".to_owned(),
            },
            Put {
                path: "/etc/systemd/system/industry-interface.socket".to_owned(),
                owner: "root".to_owned(),
                mode: "0644",
                text: "[Socket]\n".to_owned(),
            },
            Put {
                path: "/etc/systemd/system/industry-workshop.service.d/interface.conf".to_owned(),
                owner: "root".to_owned(),
                mode: "0644",
                text: "[Service]\nSockets=\n".to_owned(),
            },
        ],
        listen: "0.0.0.0:8490".parse().unwrap(),
        url: Some("http://industry.lan"),
        start_settings: Vec::new(),
        mills: &mills,
        shut: Vec::new(),
        gone: Vec::new(),
        behind: vec![workshop::AGENT_USER.to_owned()],
        bridge: "192.0.2.1".parse().unwrap(),
    };
    f(&c)
}

fn found() -> Found {
    Found {
        gate_public: "ssh-ed25519 AAAAgate".to_owned(),
        gate_keys: String::new(),
        industry_keys: "ssh-ed25519 AAAAold industry-workshop-gate\n".to_owned(),
        sudoers: String::new(),
        applied: None,
        digest: "d1".to_owned(),
        repo_skills: vec!["old-skill".to_owned()],
        at_hosts: true,
    }
}

/// `actual` is `expected`, or with `PINS_OUT` set, written there to read.
fn pin(name: &str, actual: &str, expected: &str) {
    if let Ok(dir) = std::env::var("PINS_OUT") {
        std::fs::write(Path::new(&dir).join(name), actual).unwrap();
        return;
    }
    assert_eq!(actual, expected, "{name}");
}

/// The settings checkout of a container with none, and of one that has it.
#[test]
fn the_settings_checkout_is_made_and_brought_forward_by_these_steps() {
    let steps = |stands| {
        let origin = "https://code.example";
        workshop::settings_steps(origin, "acme/settings", "a-token", stands).unwrap()
    };
    let pinned = |stands| {
        let text = Pins::there(Service::Workshop, &steps(stands));
        text.replace(
            &format!(
                "{:?}",
                include_str!("../../../../vendor/tehas/host/sandbox/tehas-git-credential")
            ),
            "$HELPER",
        )
    };
    let files = r##"say write /usr/local/bin/tehas-git-credential
put workshop:/usr/local/bin/tehas-git-credential root:root 0755 <<< $HELPER
say write /var/lib/industry-workshop/pull-adapter/user
put workshop:/var/lib/industry-workshop/pull-adapter/user millwright:millwright 0600 <<< "x-access-token\n"
say write /var/lib/industry-workshop/pull-adapter/token
put workshop:/var/lib/industry-workshop/pull-adapter/token millwright:millwright 0600 <<< "a-token\n"
"##;
    let user = "exec workshop as millwright in /home/millwright with HOME=/home/millwright \
                with USER=millwright";
    let git = "exec workshop as millwright in /home/millwright with HOME=/home/millwright \
               with USER=millwright with TEHAS_CREDENTIAL_DIR=/var/lib/industry-workshop/pull-adapter \
               with GIT_TERMINAL_PROMPT=0: git -c credential.helper= \
               -c credential.helper=!/usr/local/bin/tehas-git-credential https://code.example";
    let bounds = "[stream, within 1800s, limit 1710s]";
    pin(
        "workshop-settings-clone",
        &pinned(false),
        &format!(
            "{files}say clear /var/lib/industry-workshop/settings.new, where a clone that was cut \
             is left\n{user}: rm -rf -- /var/lib/industry-workshop/settings.new {bounds}\n\
             say clone the settings\n{git} clone --quiet --config \
             remote.origin.pushurl=read-only https://code.example/acme/settings.git \
             /var/lib/industry-workshop/settings.new {bounds}\n\
             say put the clone of the settings in its place\n{user}: mv -T -- \
             /var/lib/industry-workshop/settings.new /var/lib/industry-workshop/settings {bounds}\n"
        ),
    );
    pin(
        "workshop-settings-pull",
        &pinned(true),
        &format!(
            "{files}say bring the settings checkout forward\n{git} -C \
             /var/lib/industry-workshop/settings pull --ff-only --quiet {bounds}\n"
        ),
    );
}

#[test]
fn obeya_container_is_made_by_these_steps() {
    pin(
        "obeya-container",
        &Pins::of(&annex_container_steps(SPEC, IMAGE, address()).unwrap()),
        r##"launch obeya images:ubuntu/24.04 cpus=1 memory=1024MiB isolated at 192.0.2.5 filtered apparmor "signal (send) peer=**,\nptrace (read) peer=**," Service
say make the container obeya
exec obeya: true [ask, within 25s]
say start it
start obeya
say wait for systemd
wait for obeya to boot [within 300s]
nic obeya
say give the container its own network device: already done
nic obeya
say isolate it from the factories: already done
nic obeya
say fix its address on the bridge: already done
say wait for the boot to end
exec obeya: timeout 180 sh -c until s="$(systemctl is-system-running 2>/dev/null)"; [ "$s" = running ] || [ "$s" = degraded ]; do sleep 1; done [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -s /etc/ssl/certs/ca-certificates.crt [ask, within 25s]
say refresh the package index
exec obeya: apt-get update -q [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -s /etc/ssl/certs/ca-certificates.crt [ask, within 25s]
say install the trusted roots
exec obeya with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends -o DPkg::Lock::Timeout=300 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold ca-certificates [stream, within 1800s, limit 1710s]
say leave no setuid file in the container
exec obeya: find / -xdev -path /var/lib/tehas-obeya -prune -o -type f -perm /6000 -exec chmod ug-s {} + [stream, within 1800s, limit 1710s]
exec obeya: id -u obeya [ask, within 25s]
say make Obeya's user
exec obeya: useradd --system --home-dir /var/lib/tehas-obeya --no-create-home --shell /usr/sbin/nologin obeya [stream, within 1800s, limit 1710s]
exec obeya: test -d /var/lib/tehas-obeya [ask, within 25s]
say make /var/lib/tehas-obeya
exec obeya: install -d -m 0700 -o obeya -g obeya /var/lib/tehas-obeya [stream, within 1800s, limit 1710s]
exec obeya: test -d /etc/tehas-obeya [ask, within 25s]
say make /etc/tehas-obeya
exec obeya: install -d -m 0750 -o root -g obeya /etc/tehas-obeya [stream, within 1800s, limit 1710s]
exec obeya: test -d /etc/tehas-obeya/secrets [ask, within 25s]
say make /etc/tehas-obeya/secrets
exec obeya: install -d -m 0750 -o root -g obeya /etc/tehas-obeya/secrets [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn obeya_files_and_program_are_put_by_these_steps() {
    pin(
        "obeya-files",
        &Pins::there(
            Service::Obeya,
            &annex_steps(SPEC, &obeya_machine()).unwrap(),
        ),
        r##"say forget what the last run applied
exec obeya: rm -f /var/lib/tehas-obeya.applied [stream, within 1800s, limit 1710s]
say write /etc/tehas-obeya/secrets/TOKEN
put obeya:/etc/tehas-obeya/secrets/TOKEN root:obeya 0640 <<< "a-secret"
say write /etc/tehas-obeya/config.json
put obeya:/etc/tehas-obeya/config.json root:obeya 0644 <<< "{\"a\":1}"
say write /etc/tehas-obeya/key.env
put obeya:/etc/tehas-obeya/key.env root:obeya 0600 <<< "KEY=a-secret\n"
say push tehas-obeya
install /opt/obeya/bin/tehas-obeya as obeya:/usr/local/bin/tehas-obeya
say put tehas-obeya in place
exec obeya: test -d /etc/systemd/system/tehas-obeya.service.d [ask, within 25s]
say make /etc/systemd/system/tehas-obeya.service.d
exec obeya: install -d -m 0755 -o root -g root /etc/systemd/system/tehas-obeya.service.d [stream, within 1800s, limit 1710s]
say write /etc/systemd/system/tehas-obeya.service
put obeya:/etc/systemd/system/tehas-obeya.service root:root 0644 <<< "[Service]\n"
say systemd: read the unit
exec obeya: systemctl daemon-reload [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn obeya_is_started_by_these_steps() {
    pin(
        "obeya-start",
        &Pins::there(
            Service::Obeya,
            &annex_start_steps(SPEC, &obeya_machine(), address(), PORT).unwrap(),
        ),
        r##"say start Obeya at boot
exec obeya: systemctl enable tehas-obeya.service [stream, within 1800s, limit 1710s]
say start Obeya with what was written
exec obeya: systemctl restart tehas-obeya.service [stream, within 1800s, limit 1710s]
say see Obeya answer
host run: sh -c test "$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 -o /dev/null -w '%{http_code}' http://192.0.2.5:8137/)" != 000
say remove the secrets the settings dropped
exec obeya: find /etc/tehas-obeya/secrets -mindepth 1 -maxdepth 1 ! -name TOKEN -delete [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn the_workshop_container_is_made_by_these_steps() {
    pin(
        "workshop-container",
        &with_workshop(|c| {
            let steps = workshop::container_steps(c).unwrap();
            Pins::of(&steps.into_iter().flatten().collect::<Vec<_>>())
        }),
        r##"launch workshop images:ubuntu/24.04 cpus=2 memory=4096MiB isolated Service
say make the container workshop
exec workshop: true [ask, within 25s]
say start it
start workshop
say wait for systemd
wait for workshop to boot [within 300s]
nic workshop
say give the container its own network device: already done
nic workshop
say isolate it from the factories: already done
exec workshop: sh -c command -v git && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip [ask, within 25s]
say refresh the package index
exec workshop: apt-get update -q [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v git && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip [ask, within 25s]
say install the tools
exec workshop with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends -o DPkg::Lock::Timeout=300 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold git jq sqlite3 openssh-client ca-certificates curl xz-utils unzip [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v nft [ask, within 25s]
say refresh the package index
exec workshop: apt-get update -q [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v nft [ask, within 25s]
say install nftables
exec workshop with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends -o DPkg::Lock::Timeout=300 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold nftables [stream, within 1800s, limit 1710s]
exec workshop: sh -c printf %s "$1" | nft -c -f - sh # Written by industry workshop create: an edit here is lost.
table inet industry_fence {
}
delete table inet industry_fence
table inet industry_fence {
  # any
  chain uid-1 {
    ip daddr 127.0.0.1 tcp dport 80 accept
    counter reject
  }
  chain out {
    type filter hook output priority 0; policy accept;
    meta skuid 1 jump uid-1
    meta skuid 0-4294967295 accept
    tcp flags & (fin|syn|rst|ack) == syn counter reject
  }
}
 [ask, within 25s]
say check that nftables takes the rules of the network fence
exec workshop: sh -c printf %s "$1" | nft -c -f - sh # Written by industry workshop create: an edit here is lost.
table inet industry_fence {
}
delete table inet industry_fence
table inet industry_fence {
  # any
  chain uid-1 {
    ip daddr 127.0.0.1 tcp dport 80 accept
    counter reject
  }
  chain out {
    type filter hook output priority 0; policy accept;
    meta skuid 1 jump uid-1
    meta skuid 0-4294967295 accept
    tcp flags & (fin|syn|rst|ack) == syn counter reject
  }
}
 [stream, within 1800s, limit 1710s]
exec workshop: id -u millwright [ask, within 25s]
say make the workshop's user
exec workshop: useradd --create-home --shell /bin/bash millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop [ask, within 25s]
say make /var/lib/industry-workshop
exec workshop: install -d -m 0750 -o millwright -g millwright /var/lib/industry-workshop [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/secrets [ask, within 25s]
say make /var/lib/industry-workshop/secrets
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /var/lib/industry-workshop/secrets [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/read-keys [ask, within 25s]
say make /var/lib/industry-workshop/read-keys
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /var/lib/industry-workshop/read-keys [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/pull-adapter [ask, within 25s]
say make /var/lib/industry-workshop/pull-adapter
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /var/lib/industry-workshop/pull-adapter [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/tmp [ask, within 25s]
say make /var/lib/industry-workshop/tmp
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /var/lib/industry-workshop/tmp [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-keys [ask, within 25s]
say make /var/lib/industry-workshop-keys
exec workshop: install -d -m 0700 -o root -g root /var/lib/industry-workshop-keys [stream, within 1800s, limit 1710s]
exec workshop: id -u workshop-relay [ask, within 25s]
say make the relay's user
exec workshop: useradd --system --user-group --no-create-home --shell /usr/sbin/nologin workshop-relay [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-relay [ask, within 25s]
say make /var/lib/industry-workshop-relay
exec workshop: install -d -m 0700 -o workshop-relay -g workshop-relay /var/lib/industry-workshop-relay [stream, within 1800s, limit 1710s]
exec workshop: id -u workshop-agent [ask, within 25s]
say make the user of a factory's sessions
exec workshop: useradd --system --user-group --no-create-home --home-dir /var/lib/industry-workshop-agent/home --shell /usr/sbin/nologin workshop-agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent [ask, within 25s]
say make /var/lib/industry-workshop-agent
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-workshop-agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home [ask, within 25s]
say make /var/lib/industry-workshop-agent/home
exec workshop: install -d -m 0700 -o workshop-agent -g workshop-agent /var/lib/industry-workshop-agent/home [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/tmp [ask, within 25s]
say make /var/lib/industry-workshop-agent/tmp
exec workshop: install -d -m 0700 -o workshop-agent -g workshop-agent /var/lib/industry-workshop-agent/tmp [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.pi [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.pi
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.pi [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.pi/agent [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.pi/agent
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.pi/agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.config [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.config
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.config [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.config/millwright [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.config/millwright
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.local [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.local
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.local [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.local/share [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.local/share
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.local/share [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.local/share/millwright [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.local/share/millwright
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.local/share/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/settings [ask, within 25s]
say make /var/lib/industry-workshop-agent/settings
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-workshop-agent/settings [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/memory [ask, within 25s]
say make /var/lib/industry-workshop-agent/memory
exec workshop: install -d -m 2750 -o workshop-agent -g millwright /var/lib/industry-workshop-agent/memory [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/carry [ask, within 25s]
say make /var/lib/industry-workshop-agent/carry
exec workshop: install -d -m 2750 -o millwright -g workshop-agent /var/lib/industry-workshop-agent/carry [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills [ask, within 25s]
say make /var/lib/industry-mills
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-mills [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/industry-mills [ask, within 25s]
say make /etc/industry-mills
exec workshop: install -d -m 0700 -o root -g root /etc/industry-mills [stream, within 1800s, limit 1710s]
exec workshop: id -u mill-96de3724 [ask, within 25s]
say make the user of a factory's sessions
exec workshop: useradd --system --user-group --no-create-home --home-dir /var/lib/industry-mills/96de3724/home --shell /usr/sbin/nologin mill-96de3724 [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724 [ask, within 25s]
say make /var/lib/industry-mills/96de3724
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-mills/96de3724 [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home
exec workshop: install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/home [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/tmp [ask, within 25s]
say make /var/lib/industry-mills/96de3724/tmp
exec workshop: install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/tmp [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.pi [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.pi
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.pi [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.pi/agent [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.pi/agent
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.pi/agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.config [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.config
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.config [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.config/millwright [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.config/millwright
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.local [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.local
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.local [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.local/share [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.local/share
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.local/share [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.local/share/millwright [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.local/share/millwright
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.local/share/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/settings [ask, within 25s]
say make /var/lib/industry-mills/96de3724/settings
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-mills/96de3724/settings [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/memory [ask, within 25s]
say make /var/lib/industry-mills/96de3724/memory
exec workshop: install -d -m 2750 -o mill-96de3724 -g millwright /var/lib/industry-mills/96de3724/memory [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/keys [ask, within 25s]
say make /var/lib/industry-mills/96de3724/keys
exec workshop: install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/keys [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/read-keys [ask, within 25s]
say make /var/lib/industry-mills/96de3724/read-keys
exec workshop: install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/read-keys [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/systemd/system/industry-agent-96de3724@.service.d [ask, within 25s]
say make /etc/systemd/system/industry-agent-96de3724@.service.d
exec workshop: install -d -m 0755 -o root -g root /etc/systemd/system/industry-agent-96de3724@.service.d [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/industry-mills/96de3724 [ask, within 25s]
say make /etc/industry-mills/96de3724
exec workshop: install -d -m 0700 -o root -g root /etc/industry-mills/96de3724 [stream, within 1800s, limit 1710s]
exec workshop: id -u interface [ask, within 25s]
say make the user of the Interface's program
exec workshop: useradd --system --user-group --no-create-home --shell /usr/sbin/nologin interface [stream, within 1800s, limit 1710s]
say check that the program's user is nobody else's
exec workshop: sh -c set -eu; no() { echo "$*" >&2; exit 1; }; u=$(id -u "$1"); a=$(id -u "$2"); w=$(id -u "$3"); [ "$u" != 0 ] || no "the user $1 is root"; [ "$u" != "$a" ] || no "the users $1 and $2 have one uid"; [ "$u" != "$w" ] || no "the users $1 and $3 have one uid"; [ "$a" != "$w" ] || no "the users $2 and $3 have one uid"; same=$(getent passwd | awk -F: -v id="$u" -v u="$1" '$3 == id && $1 != u { print $1 }'); [ -z "$same" ] || no "the uid of the user $1 is also the uid of $same"; shell=$(getent passwd "$1" | cut -d: -f7); case "$shell" in */nologin|*/false) ;; *) no "the user $1 has a shell: $shell";; esac; groups=$(id -Gn "$1"); [ "$groups" = "$1" ] || no "the user $1 is in the groups $groups, not in its own alone"; others=$(getent group "$1" | cut -d: -f4); [ -z "$others" ] || no "the group $1 has other members: $others"; g=$(id -g "$1"); also=$(getent passwd | awk -F: -v g="$g" -v u="$1" '$4 == g && $1 != u { print $1 }'); [ -z "$also" ] || no "the group $1 is also the group of $also" apart interface workshop-agent millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/systemd/system/industry-interface.service.d [ask, within 25s]
say make /etc/systemd/system/industry-interface.service.d
exec workshop: install -d -m 0755 -o root -g root /etc/systemd/system/industry-interface.service.d [stream, within 1800s, limit 1710s]
exec workshop: sh -c [ "$(cat -- "$1")" = "$3" ] && [ "$(cat -- "$2")" = 1024 ] limit-stands /etc/sysctl.d/zz-industry-annex.conf /proc/sys/net/ipv4/ip_unprivileged_port_start net.ipv4.ip_unprivileged_port_start = 1024 [ask, within 25s]
say keep the ports below 1024 root's
exec workshop: sh -c set -eu; umask 022; mkdir -p -- "$(dirname -- "$1")"; printf '%s\n' "$3" >"$1.new"; mv -fT -- "$1.new" "$1"; "$4" "$1" || :; is=$(cat -- "$2") || is=; if [ "$is" = 1024 ]; then exit 0; fi; echo "$2 is ${is:-not there}, not 1024: the port of the annexes and the senders does not open. Another file of /etc/sysctl.d may set it" >&2; exit 1 set-limit /etc/sysctl.d/zz-industry-annex.conf /proc/sys/net/ipv4/ip_unprivileged_port_start net.ipv4.ip_unprivileged_port_start = 1024 /usr/lib/systemd/systemd-sysctl [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/systemd/system/industry-workshop.service.d [ask, within 25s]
say make /etc/systemd/system/industry-workshop.service.d
exec workshop: install -d -m 0755 -o root -g root /etc/systemd/system/industry-workshop.service.d [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/systemd/system/industry-workshop-relay.service.d [ask, within 25s]
say make /etc/systemd/system/industry-workshop-relay.service.d
exec workshop: install -d -m 0755 -o root -g root /etc/systemd/system/industry-workshop-relay.service.d [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.ssh [ask, within 25s]
say make /home/millwright/.ssh
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.ssh [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.config [ask, within 25s]
say make /home/millwright/.config
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.config [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.config/millwright [ask, within 25s]
say make /home/millwright/.config/millwright
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi [ask, within 25s]
say make /home/millwright/.pi
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.pi [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi/agent [ask, within 25s]
say make /home/millwright/.pi/agent
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.pi/agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi/agent/skills [ask, within 25s]
say make /home/millwright/.pi/agent/skills
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0755 -- /home/millwright/.pi/agent/skills [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(node --version)" = v26.15.0 [ask, within 25s]
say install node 26.15.0
exec workshop: sh -c d="$(mktemp -d)" && curl -fsSL --proto =https -o "$d/node.tar.xz" https://nodejs.example/node-v1-linux-x64.tar.xz && echo "aa11  $d/node.tar.xz" | sha256sum -c --quiet && tar -xJf "$d/node.tar.xz" -C /usr/local --strip-components=1 --no-same-owner --anchored --no-wildcards --exclude=node-v1-linux-x64/CHANGELOG.md --exclude=node-v1-linux-x64/README.md --exclude=node-v1-linux-x64/LICENSE && rm -rf "$d" && test "$(node --version)" = v26.15.0 [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(bun --version)" = 1.4.5 [ask, within 25s]
say install bun 1.4.5
exec workshop: sh -c d="$(mktemp -d)" && curl -fsSL --proto =https -o "$d/bun.zip" https://bun.example/bun-linux-x64.zip && echo "bb22  $d/bun.zip" | sha256sum -c --quiet && unzip -q -j "$d/bun.zip" '*/bun' -d "$d" && install -m 0755 "$d/bun" /usr/local/bin/bun && rm -rf "$d" && test "$(bun --version)" = 1.4.5 [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(pi --version)" = 1.10.0 [ask, within 25s]
say install pi 1.10.0
exec workshop: npm install -g --ignore-scripts @earendil-works/pi-coding-agent@1.10.0 [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/pi-rukas/.git [ask, within 25s]
say clone pi-rukas
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: git clone --quiet https://github.com/trail-openers/pi-rukas.git /home/millwright/pi-rukas [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn pi_rukas_is_moved_and_installed_by_these_steps() {
    let mut steps =
        workshop::rukas_release_steps("1111111111111111111111111111111111111111").unwrap();
    steps.extend(workshop::rukas_steps().unwrap());
    pin(
        "workshop-rukas",
        &Pins::there(Service::Workshop, &steps),
        r##"exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: sh -c test "$(git -C /home/millwright/pi-rukas rev-parse HEAD)" = 1111111111111111111111111111111111111111 [ask, within 25s]
say fetch pi-rukas
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: git -C /home/millwright/pi-rukas fetch --quiet --tags --force origin [stream, within 1800s, limit 1710s]
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: sh -c test "$(git -C /home/millwright/pi-rukas rev-parse HEAD)" = 1111111111111111111111111111111111111111 [ask, within 25s]
say move pi-rukas to the commit the factory follows
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: git -C /home/millwright/pi-rukas checkout -q --detach 1111111111111111111111111111111111111111 [stream, within 1800s, limit 1710s]
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: sh -c test "$(cat /home/millwright/pi-rukas/.industry-installed)" = "$(git -C /home/millwright/pi-rukas rev-parse HEAD)" [ask, within 25s]
say install pi-rukas
exec workshop as millwright in /home/millwright/pi-rukas with HOME=/home/millwright with USER=millwright: bash -c # shellcheck shell=bash
# Builds pi-rukas in its clone, the folder this runs in, and links it into the user's
# Pi. pi-rukas has no installer of its own from 3.0 on. These are the steps of
# install_rukas in the vendored bootstrap.sh, which a factory's host takes; no sandbox
# image, since no Docker runs in the workshop's container.
set -euo pipefail
dir=$PWD agent=$HOME/.pi/agent
loads=$agent/extensions/pi-rukas
if [ -e "$loads" ] && [ ! -L "$loads" ]; then
  echo "$loads is no link, and Pi has to load pi-rukas from there: move it away, then run sudo industry workshop create again" >&2
  exit 1
fi
# From here to the last line Pi finds no pi-rukas, so it never loads a half of one.
rm -f -- "$loads" .industry-installed
rm -rf -- dist/prompts
PI_ENSEMBLE_BASE=$dir PROMPTS_DIR=$dir/dist/prompts bash build.sh standard
for role in developer explore code-review-specialist; do
  [ -s "dist/prompts/standard/$role.md" ] || { echo "build.sh did not write dist/prompts/standard/$role.md" >&2; exit 1; }
done
(cd extension && bun install --frozen-lockfile && bun run build:aot)
[ -f extension/aot/.built ] || { echo "pi-rukas's extension was not built" >&2; exit 1; }
mkdir -p "$agent/extensions" "$agent/skills"
# A link for each skill of this commit, and none to a skill it no longer has. A folder
# that is no link is industry's own skill or a person's, and stays.
find "$agent/skills" -maxdepth 1 -xtype l -lname "$dir/skill/*" -delete
for skill in "$dir"/skill/*/; do
  skill=${skill%/}
  link=$agent/skills/${skill##*/}
  if [ -d "$link" ] && [ ! -L "$link" ]; then
    echo "$link is a folder, so pi-rukas's skill of that name is not linked"
    continue
  fi
  ln -sfnT -- "$skill" "$link"
done
ln -sfnT -- "$dir/extension/aot" "$loads"
git rev-parse HEAD > .industry-installed
 [stream, within 1800s, limit 1710s]
exec workshop: test -s /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY [ask, within 25s]
say make the gate's key pair
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: ssh-keygen -q -t ed25519 -N  -C industry-workshop-gate -f /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn the_workshop_is_applied_by_these_steps() {
    pin(
        "workshop-apply",
        &with_workshop(|c| {
            Pins::there(
                Service::Workshop,
                &workshop::workshop_steps(c, &found(), Vec::new()).unwrap(),
            )
        }),
        r##"say the gate's sudoers rule, beside the one in use
host input: sh -c $PUT_SH put /etc/sudoers.d/.industry-gate.new root:root 0440 285 <<< "# Written by industry workshop create: the workshop's gate key logs in as\n# industry-gate, which may run the gate as industry and nothing else.\nDefaults:industry-gate env_keep = \"SSH_ORIGINAL_COMMAND\"\nindustry-gate ALL = (industry) NOPASSWD: /opt/industry/bin/industry millwright-gate\n"
say check the gate's sudoers rule
host run: visudo -cf /etc/sudoers.d/.industry-gate.new
say put the gate's sudoers rule in place
host run: mv -f /etc/sudoers.d/.industry-gate.new /etc/sudoers.d/industry-gate
host ask: test -d /home/industry-gate/.ssh
say make the gate user's .ssh
host run: install -d -m 0755 -o root -g root /home/industry-gate/.ssh
say let the gate's key run the gate, and nothing else
host input: sh -c $PUT_SH put /home/industry-gate/.ssh/authorized_keys root:root 0644 126 <<< "restrict,command=\"sudo -n -u industry /opt/industry/bin/industry millwright-gate\" ssh-ed25519 AAAAgate industry-workshop-gate\n"
say take the gate's key off the industry user
host run: sed -i -e / industry-workshop-gate[[:space:]]*$/d /home/industry/.ssh/authorized_keys
say forget what was applied before
exec workshop: rm -f -- /var/lib/industry-workshop.applied [stream, within 1800s, limit 1710s]
say forget what an earlier release applied
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -f -- /var/lib/industry-workshop/applied [stream, within 1800s, limit 1710s]
say write /var/lib/industry-workshop/secrets/A_TOKEN
put workshop:/var/lib/industry-workshop/secrets/A_TOKEN millwright:millwright 0600 <<< "a-secret\n"
say write /var/lib/industry-workshop-relay/gateway-key
put workshop:/var/lib/industry-workshop-relay/gateway-key workshop-relay:workshop-relay 0600 <<< "gw-secret\n"
say take the gateway key out of workshop's secrets
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GATEWAY_KEY_MILLWRIGHT [stream, within 1800s, limit 1710s]
say take the key of the adapter's app out of workshop's secrets
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_ADAPTER_APP_KEY /var/lib/industry-workshop/secrets/.INDUSTRY_ADAPTER_APP_KEY.new [stream, within 1800s, limit 1710s]
say take the key of the adapter's app out of workshop's secrets
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_APP_KEY /var/lib/industry-workshop/secrets/.INDUSTRY_GITHUB_APP_KEY.new [stream, within 1800s, limit 1710s]
say take the client id of the adapter's app out of workshop's secrets
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_ADAPTER_CLIENT_ID /var/lib/industry-workshop/secrets/.INDUSTRY_ADAPTER_CLIENT_ID.new [stream, within 1800s, limit 1710s]
say take the client id of the adapter's app out of workshop's secrets
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GITHUB_CLIENT_ID /var/lib/industry-workshop/secrets/.INDUSTRY_GITHUB_CLIENT_ID.new [stream, within 1800s, limit 1710s]
say take away 1.x's industry-patrol on the host
host run: rm -f -- /opt/industry/bin/industry-patrol /opt/industry/bin/industry-patrol.prev
say push industry-workshop
install /opt/industry/bin/industry-workshop as workshop:/usr/local/bin/industry-workshop
say put industry-workshop in place
say push industry-mcp
install /opt/industry/bin/industry-mcp as workshop:/usr/local/bin/industry-mcp
say put industry-mcp in place
say push industry-millwright
install /opt/industry/bin/industry-millwright as workshop:/usr/local/bin/industry-millwright
say put industry-millwright in place
say push industry-interface
install /opt/industry/bin/industry-interface as workshop:/usr/local/bin/industry-interface
say put industry-interface in place
say clear the skill old-skill of before
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills old-skill [stream, within 1800s, limit 1710s]
say clear the skill millwright-remanufacture of an earlier release
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright-remanufacture [stream, within 1800s, limit 1710s]
say clear the other repositories' skills
exec workshop: rm -rf -- /var/lib/industry-workshop-skills [stream, within 1800s, limit 1710s]
say make the folder of the other repositories' skills, root's
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-workshop-skills [stream, within 1800s, limit 1710s]
say clear the skill millwright
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright [stream, within 1800s, limit 1710s]
say push the skill millwright
push tree as millwright /opt/industry/skills/millwright workshop:/home/millwright/.pi/agent/skills/
say clear the skill millwright-audit
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright-audit [stream, within 1800s, limit 1710s]
say push the skill millwright-audit
push tree as millwright /opt/industry/skills/millwright-audit workshop:/home/millwright/.pi/agent/skills/
say clear the skill millwright-brainstorm
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright-brainstorm [stream, within 1800s, limit 1710s]
say push the skill millwright-brainstorm
push tree as millwright /opt/industry/skills/millwright-brainstorm workshop:/home/millwright/.pi/agent/skills/
say clear the skill millwright-diagnose
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright-diagnose [stream, within 1800s, limit 1710s]
say push the skill millwright-diagnose
push tree as millwright /opt/industry/skills/millwright-diagnose workshop:/home/millwright/.pi/agent/skills/
say clear the skill millwright-disk
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright-disk [stream, within 1800s, limit 1710s]
say push the skill millwright-disk
push tree as millwright /opt/industry/skills/millwright-disk workshop:/home/millwright/.pi/agent/skills/
say clear the skill millwright-improve
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright-improve [stream, within 1800s, limit 1710s]
say push the skill millwright-improve
push tree as millwright /opt/industry/skills/millwright-improve workshop:/home/millwright/.pi/agent/skills/
say clear the skill millwright-shape
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright-shape [stream, within 1800s, limit 1710s]
say push the skill millwright-shape
push tree as millwright /opt/industry/skills/millwright-shape workshop:/home/millwright/.pi/agent/skills/
say clear the skill millwright-triage
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills millwright-triage [stream, within 1800s, limit 1710s]
say push the skill millwright-triage
push tree as millwright /opt/industry/skills/millwright-triage workshop:/home/millwright/.pi/agent/skills/
say clear the skill their-skill
exec workshop: sh -c case "$2" in ""|.|..|*/*) echo "$2 is no name in $1" >&2; exit 1;; esac; cd -- "$1" && [ "$(pwd -P)" = "$1" ] && exec rm -rf -- "./$2"; echo "$1 is not that folder itself, so $2 stays" >&2; exit 1 clear /home/millwright/.pi/agent/skills their-skill [stream, within 1800s, limit 1710s]
say push the skill their-skill
push tree /opt/industry/skills/their-skill workshop:/var/lib/industry-workshop-skills/
say keep the skill their-skill root's
exec workshop: chown -R root:root /var/lib/industry-workshop-skills/their-skill [stream, within 1800s, limit 1710s]
say keep the skill their-skill read only
exec workshop: chmod -R a-w /var/lib/industry-workshop-skills/their-skill [stream, within 1800s, limit 1710s]
say name the skill their-skill among millwright's
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: ln -s -T -- /var/lib/industry-workshop-skills/their-skill /home/millwright/.pi/agent/skills/their-skill [stream, within 1800s, limit 1710s]
say clear the skills commit
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -f -- /home/millwright/.pi/agent/skills/COMMIT [stream, within 1800s, limit 1710s]
say clear the skills repositories
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -f -- /home/millwright/.pi/agent/skills/REPOS [stream, within 1800s, limit 1710s]
say write /etc/systemd/system/industry-workshop.service
put workshop:/etc/systemd/system/industry-workshop.service root:root 0644 <<< "[Service]\n"
say systemd: read the units
exec workshop: systemctl daemon-reload [stream, within 1800s, limit 1710s]
say load the network fence at boot
exec workshop: systemctl enable industry-fence.service [stream, within 1800s, limit 1710s]
say load the network fence
exec workshop: systemctl restart industry-fence.service [stream, within 1800s, limit 1710s]
say see the network fence hold for workshop-agent
exec workshop as workshop-agent in /: /usr/local/bin/industry-workshop fence --refused 192.0.2.1 [stream, within 1800s, limit 1710s]
say pull the settings every five minutes
exec workshop: systemctl enable --now industry-workshop-pull.timer [stream, within 1800s, limit 1710s]
say bring the settings clone up to date
exec workshop: sh -c systemctl start industry-workshop-pull.service || true [stream, within 1800s, limit 1710s]
say start the relay at boot
exec workshop: systemctl enable industry-workshop-relay.service [stream, within 1800s, limit 1710s]
say start the relay with what was written
exec workshop: systemctl restart industry-workshop-relay.service [stream, within 1800s, limit 1710s]
exec workshop: sh -c test -e "$1" && exit 0; shift; for p; do if test -e "$p" || test -L "$p"; then exit 1; fi; done carried /var/lib/industry-workshop-agent/carried /home/millwright/.local/share/millwright/memory.db /home/millwright/.local/share/millwright/approvals /home/millwright/.local/share/millwright/pseudonyms.tsv /home/millwright/.config/millwright/pseudonym.salt [ask, within 25s]
say stop the workshop to carry its sessions' records
exec workshop: systemctl stop industry-workshop.service [stream, within 1800s, limit 1710s]
exec workshop: sh -c test -e "$1" && exit 0; shift; for p; do if test -e "$p" || test -L "$p"; then exit 1; fi; done carried /var/lib/industry-workshop-agent/carried /home/millwright/.local/share/millwright/memory.db /home/millwright/.local/share/millwright/approvals /home/millwright/.local/share/millwright/pseudonyms.tsv /home/millwright/.config/millwright/pseudonym.salt [ask, within 25s]
say hand the sessions' records of 2.1 to the agent's user
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: sh -c set -e; umask 027; cd -- "$1"; rm -rf -- memory.db memory.db-journal pseudonyms.tsv pseudonym.salt approvals; skip() { echo "not carried: $1: $2" >&2; }; one() { test -e "$1" || test -L "$1" || return 0; if test -L "$1" || test ! -f "$1"; then skip "$1" "a link or no plain file"; return 0; fi; if test "$(stat -c %h -- "$1")" != 1; then skip "$1" "a file with another name"; return 0; fi; cp -- "$1" "$2"; chmod 0640 -- "$2"; }; one "$2/memory.db-journal" memory.db-journal; one "$2/memory.db" memory.db; one "$2/pseudonyms.tsv" pseudonyms.tsv; one "$3/pseudonym.salt" pseudonym.salt; if test -L "$2/approvals"; then skip "$2/approvals" "a link"; exit 0; fi; test -d "$2/approvals" || exit 0; for d in "$2"/approvals/*; do if test -L "$d"; then skip "$d" "a link"; continue; fi; test -d "$d" || continue; i=${d##*/}; for f in "$d"/*; do mkdir -p -- "approvals/$i"; one "$f" "approvals/$i/${f##*/}"; done; done hand /var/lib/industry-workshop-agent/carry /home/millwright/.local/share/millwright /home/millwright/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: sh -c test -e "$1" && exit 0; shift; for p; do if test -e "$p" || test -L "$p"; then exit 1; fi; done carried /var/lib/industry-workshop-agent/carried /home/millwright/.local/share/millwright/memory.db /home/millwright/.local/share/millwright/approvals /home/millwright/.local/share/millwright/pseudonyms.tsv /home/millwright/.config/millwright/pseudonym.salt [ask, within 25s]
say take the sessions' records of 2.1 as the agent's
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: sh -c set -e; umask 027; one() { test ! -e "$2" && test ! -L "$2" || return 0; test -f "$1" && test ! -L "$1" || return 0; cp -- "$1" "$2.carry"; chmod "$3" -- "$2.carry"; mv -f -- "$2.carry" "$2"; }; if test ! -e "$2/memory.db"; then one "$1/memory.db-journal" "$2/memory.db-journal" 0640; one "$1/memory.db" "$2/memory.db" 0640; fi; one "$1/pseudonyms.tsv" "$3/pseudonyms.tsv" 0600; one "$1/pseudonym.salt" "$4/pseudonym.salt" 0600; for d in "$1"/approvals/*; do test -d "$d" && test ! -L "$d" || continue; i=${d##*/}; for f in "$d"/*; do test -f "$f" && test ! -L "$f" || continue; mkdir -p -- "$2/approvals/$i"; one "$f" "$2/approvals/$i/${f##*/}" 0640; done; done take /var/lib/industry-workshop-agent/carry /var/lib/industry-workshop-agent/memory /var/lib/industry-workshop-agent/home/.local/share/millwright /var/lib/industry-workshop-agent/home/.config/millwright [stream, within 1800s, limit 1710s]
say take away the records handed over
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -rf -- /var/lib/industry-workshop-agent/carry/memory.db /var/lib/industry-workshop-agent/carry/memory.db-journal /var/lib/industry-workshop-agent/carry/pseudonyms.tsv /var/lib/industry-workshop-agent/carry/pseudonym.salt /var/lib/industry-workshop-agent/carry/approvals [stream, within 1800s, limit 1710s]
exec workshop: sh -c test -e "$1" && exit 0; shift; for p; do if test -e "$p" || test -L "$p"; then exit 1; fi; done carried /var/lib/industry-workshop-agent/carried /home/millwright/.local/share/millwright/memory.db /home/millwright/.local/share/millwright/approvals /home/millwright/.local/share/millwright/pseudonyms.tsv /home/millwright/.config/millwright/pseudonym.salt [ask, within 25s]
say write /var/lib/industry-workshop-agent/carried
put workshop:/var/lib/industry-workshop-agent/carried root:root 0644 <<< "carried\n"
say acme-web: take its part of the memory of before
exec workshop: bash -c set -eu; set -o pipefail; umask 027; cd /; m=/usr/local/bin/industry-millwright; runuser -u workshop-agent -- "$m" memory-part give "$1" "$2" "$3" | runuser -u "$4" -- "$m" memory-part take "$1" "$5" part acme-web /var/lib/industry-workshop-agent/memory /var/lib/industry-workshop-agent/tmp mill-96de3724 /var/lib/industry-mills/96de3724/memory [stream, within 1800s, limit 1710s]
say acme-web: listen for its sessions at boot
exec workshop: systemctl enable industry-agent-96de3724.socket [stream, within 1800s, limit 1710s]
say acme-web: listen for its sessions with what was written
exec workshop: systemctl restart industry-agent-96de3724.socket [stream, within 1800s, limit 1710s]
say start the workshop at boot
exec workshop: systemctl enable industry-workshop.service [stream, within 1800s, limit 1710s]
say stop the workshop to hand it its sockets
exec workshop: systemctl stop industry-workshop.service [stream, within 1800s, limit 1710s]
say let go of an address people are no longer answered at
exec workshop: sh -c set -eu; cd -- "$1"; s=industry-interface.socket; if [ ! -e "$s" ] || grep -qxF -- "ListenStream=$2" "$s"; then exit 0; fi; systemctl stop "$s"; systemctl stop industry-interface.service let-go /etc/systemd/system 0.0.0.0:8490 [stream, within 1800s, limit 1710s]
say write /etc/systemd/system/industry-interface.socket
put workshop:/etc/systemd/system/industry-interface.socket root:root 0644 <<< "[Socket]\n"
say write /etc/systemd/system/industry-workshop.service.d/interface.conf
put workshop:/etc/systemd/system/industry-workshop.service.d/interface.conf root:root 0644 <<< "[Service]\nSockets=\n"
say systemd: read who has the people's address
exec workshop: systemctl daemon-reload [stream, within 1800s, limit 1710s]
say hold the people's address
exec workshop: systemctl start industry-interface.socket [stream, within 1800s, limit 1710s]
say have a unit that runs already run this release's program
exec workshop: systemctl try-restart industry-interface.service [stream, within 1800s, limit 1710s]
say start the workshop with what was written
exec workshop: systemctl restart industry-workshop.service [stream, within 1800s, limit 1710s]
say take away what 1.x's patrol left in the container
exec workshop: sh -c rm -rf -- /etc/sudoers.d/industry-patrol /etc/sudoers.d/.industry-patrol.new /usr/local/bin/industry-patrol /var/lib/industry-patrol /var/lib/patrol-scan && if id -u patrol-scan >/dev/null 2>&1; then userdel patrol-scan; fi && if getent group patrol-scan >/dev/null; then groupdel patrol-scan; fi [stream, within 1800s, limit 1710s]
say take away the token of 1.x's patrol
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -rf -- /var/lib/industry-workshop/patrol-gh [stream, within 1800s, limit 1710s]
say take away the gh logins of 2.1's agent and of its settings pull
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: rm -rf -- /var/lib/industry-workshop/gh /var/lib/industry-workshop/pull-gh [stream, within 1800s, limit 1710s]
say wait for the Interface's program to answer (its log: journalctl -u industry-interface, in the container)
exec workshop: sh -c if curl -q -s -f -o /dev/null --max-time 5 --retry 45 --retry-delay 2 --retry-max-time 90 --retry-all-errors "$1" 2>/dev/null; then exit 0; fi; is=$(systemctl show -p ActiveState -p SubState -p ExecMainStatus industry-interface.service | paste -sd' ' -); echo "the Interface's program does not answer. systemd: $is" >&2; exit 1 answers http://127.0.0.1:8490/health [stream, within 1800s, limit 1710s]
say write /var/lib/industry-workshop.applied
put workshop:/var/lib/industry-workshop.applied root:root 0600 <<< "d1\n"
say write /var/lib/industry-workshop/applied
put workshop:/var/lib/industry-workshop/applied millwright:millwright 0600 <<< "moved\n"
"##,
    );
}

#[test]
fn obeya_container_made_by_hand_is_kept_by_these_steps() {
    let steps = annex_container_steps(SPEC, IMAGE, address()).unwrap();
    pin(
        "obeya-by-hand",
        &Pins::there(Service::Obeya, &steps),
        r##"launch obeya images:ubuntu/24.04 cpus=1 memory=1024MiB isolated at 192.0.2.5 filtered apparmor "signal (send) peer=**,\nptrace (read) peer=**," Service
say make the container obeya: already done
exec obeya: true [ask, within 25s]
say start it
start obeya
say wait for systemd
wait for obeya to boot [within 300s]
nic obeya
say give the container its own network device
set nic obeya isolated
nic obeya
say isolate it from the factories: already done
nic obeya
say fix its address on the bridge
set nic obeya isolated at 192.0.2.5 filtered
say wait for the boot to end
exec obeya: timeout 180 sh -c until s="$(systemctl is-system-running 2>/dev/null)"; [ "$s" = running ] || [ "$s" = degraded ]; do sleep 1; done [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -s /etc/ssl/certs/ca-certificates.crt [ask, within 25s]
say refresh the package index
exec obeya: apt-get update -q [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -s /etc/ssl/certs/ca-certificates.crt [ask, within 25s]
say install the trusted roots
exec obeya with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends -o DPkg::Lock::Timeout=300 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold ca-certificates [stream, within 1800s, limit 1710s]
say leave no setuid file in the container
exec obeya: find / -xdev -path /var/lib/tehas-obeya -prune -o -type f -perm /6000 -exec chmod ug-s {} + [stream, within 1800s, limit 1710s]
exec obeya: id -u obeya [ask, within 25s]
say make Obeya's user
exec obeya: useradd --system --home-dir /var/lib/tehas-obeya --no-create-home --shell /usr/sbin/nologin obeya [stream, within 1800s, limit 1710s]
exec obeya: test -d /var/lib/tehas-obeya [ask, within 25s]
say make /var/lib/tehas-obeya
exec obeya: install -d -m 0700 -o obeya -g obeya /var/lib/tehas-obeya [stream, within 1800s, limit 1710s]
exec obeya: test -d /etc/tehas-obeya [ask, within 25s]
say make /etc/tehas-obeya
exec obeya: install -d -m 0750 -o root -g obeya /etc/tehas-obeya [stream, within 1800s, limit 1710s]
exec obeya: test -d /etc/tehas-obeya/secrets [ask, within 25s]
say make /etc/tehas-obeya/secrets
exec obeya: install -d -m 0750 -o root -g obeya /etc/tehas-obeya/secrets [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn the_workshop_container_made_by_hand_is_kept_by_these_steps() {
    let steps = with_workshop(|c| workshop::container_steps(c).unwrap());
    let steps: Vec<_> = steps.into_iter().flatten().collect();
    pin(
        "workshop-by-hand",
        &Pins::there(Service::Workshop, &steps),
        r##"launch workshop images:ubuntu/24.04 cpus=2 memory=4096MiB isolated Service
say make the container workshop: already done
exec workshop: true [ask, within 25s]
say start it
start workshop
say wait for systemd
wait for workshop to boot [within 300s]
nic workshop
say give the container its own network device
set nic workshop isolated
nic workshop
say isolate it from the factories: already done
exec workshop: sh -c command -v git && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip [ask, within 25s]
say refresh the package index
exec workshop: apt-get update -q [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v git && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip [ask, within 25s]
say install the tools
exec workshop with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends -o DPkg::Lock::Timeout=300 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold git jq sqlite3 openssh-client ca-certificates curl xz-utils unzip [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v nft [ask, within 25s]
say refresh the package index
exec workshop: apt-get update -q [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v nft [ask, within 25s]
say install nftables
exec workshop with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends -o DPkg::Lock::Timeout=300 -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold nftables [stream, within 1800s, limit 1710s]
exec workshop: sh -c printf %s "$1" | nft -c -f - sh # Written by industry workshop create: an edit here is lost.
table inet industry_fence {
}
delete table inet industry_fence
table inet industry_fence {
  # any
  chain uid-1 {
    ip daddr 127.0.0.1 tcp dport 80 accept
    counter reject
  }
  chain out {
    type filter hook output priority 0; policy accept;
    meta skuid 1 jump uid-1
    meta skuid 0-4294967295 accept
    tcp flags & (fin|syn|rst|ack) == syn counter reject
  }
}
 [ask, within 25s]
say check that nftables takes the rules of the network fence
exec workshop: sh -c printf %s "$1" | nft -c -f - sh # Written by industry workshop create: an edit here is lost.
table inet industry_fence {
}
delete table inet industry_fence
table inet industry_fence {
  # any
  chain uid-1 {
    ip daddr 127.0.0.1 tcp dport 80 accept
    counter reject
  }
  chain out {
    type filter hook output priority 0; policy accept;
    meta skuid 1 jump uid-1
    meta skuid 0-4294967295 accept
    tcp flags & (fin|syn|rst|ack) == syn counter reject
  }
}
 [stream, within 1800s, limit 1710s]
exec workshop: id -u millwright [ask, within 25s]
say make the workshop's user
exec workshop: useradd --create-home --shell /bin/bash millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop [ask, within 25s]
say make /var/lib/industry-workshop
exec workshop: install -d -m 0750 -o millwright -g millwright /var/lib/industry-workshop [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/secrets [ask, within 25s]
say make /var/lib/industry-workshop/secrets
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /var/lib/industry-workshop/secrets [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/read-keys [ask, within 25s]
say make /var/lib/industry-workshop/read-keys
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /var/lib/industry-workshop/read-keys [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/pull-adapter [ask, within 25s]
say make /var/lib/industry-workshop/pull-adapter
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /var/lib/industry-workshop/pull-adapter [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/tmp [ask, within 25s]
say make /var/lib/industry-workshop/tmp
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /var/lib/industry-workshop/tmp [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-keys [ask, within 25s]
say make /var/lib/industry-workshop-keys
exec workshop: install -d -m 0700 -o root -g root /var/lib/industry-workshop-keys [stream, within 1800s, limit 1710s]
exec workshop: id -u workshop-relay [ask, within 25s]
say make the relay's user
exec workshop: useradd --system --user-group --no-create-home --shell /usr/sbin/nologin workshop-relay [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-relay [ask, within 25s]
say make /var/lib/industry-workshop-relay
exec workshop: install -d -m 0700 -o workshop-relay -g workshop-relay /var/lib/industry-workshop-relay [stream, within 1800s, limit 1710s]
exec workshop: id -u workshop-agent [ask, within 25s]
say make the user of a factory's sessions
exec workshop: useradd --system --user-group --no-create-home --home-dir /var/lib/industry-workshop-agent/home --shell /usr/sbin/nologin workshop-agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent [ask, within 25s]
say make /var/lib/industry-workshop-agent
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-workshop-agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home [ask, within 25s]
say make /var/lib/industry-workshop-agent/home
exec workshop: install -d -m 0700 -o workshop-agent -g workshop-agent /var/lib/industry-workshop-agent/home [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/tmp [ask, within 25s]
say make /var/lib/industry-workshop-agent/tmp
exec workshop: install -d -m 0700 -o workshop-agent -g workshop-agent /var/lib/industry-workshop-agent/tmp [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.pi [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.pi
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.pi [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.pi/agent [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.pi/agent
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.pi/agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.config [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.config
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.config [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.config/millwright [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.config/millwright
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.local [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.local
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.local [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.local/share [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.local/share
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.local/share [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/home/.local/share/millwright [ask, within 25s]
say make /var/lib/industry-workshop-agent/home/.local/share/millwright
exec workshop as workshop-agent in /var/lib/industry-workshop-agent/home with HOME=/var/lib/industry-workshop-agent/home with USER=workshop-agent: install -d -m 0700 -- /var/lib/industry-workshop-agent/home/.local/share/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/settings [ask, within 25s]
say make /var/lib/industry-workshop-agent/settings
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-workshop-agent/settings [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/memory [ask, within 25s]
say make /var/lib/industry-workshop-agent/memory
exec workshop: install -d -m 2750 -o workshop-agent -g millwright /var/lib/industry-workshop-agent/memory [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-agent/carry [ask, within 25s]
say make /var/lib/industry-workshop-agent/carry
exec workshop: install -d -m 2750 -o millwright -g workshop-agent /var/lib/industry-workshop-agent/carry [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills [ask, within 25s]
say make /var/lib/industry-mills
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-mills [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/industry-mills [ask, within 25s]
say make /etc/industry-mills
exec workshop: install -d -m 0700 -o root -g root /etc/industry-mills [stream, within 1800s, limit 1710s]
exec workshop: id -u mill-96de3724 [ask, within 25s]
say make the user of a factory's sessions
exec workshop: useradd --system --user-group --no-create-home --home-dir /var/lib/industry-mills/96de3724/home --shell /usr/sbin/nologin mill-96de3724 [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724 [ask, within 25s]
say make /var/lib/industry-mills/96de3724
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-mills/96de3724 [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home
exec workshop: install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/home [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/tmp [ask, within 25s]
say make /var/lib/industry-mills/96de3724/tmp
exec workshop: install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/tmp [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.pi [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.pi
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.pi [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.pi/agent [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.pi/agent
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.pi/agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.config [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.config
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.config [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.config/millwright [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.config/millwright
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.local [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.local
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.local [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.local/share [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.local/share
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.local/share [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/home/.local/share/millwright [ask, within 25s]
say make /var/lib/industry-mills/96de3724/home/.local/share/millwright
exec workshop as mill-96de3724 in /var/lib/industry-mills/96de3724/home with HOME=/var/lib/industry-mills/96de3724/home with USER=mill-96de3724: install -d -m 0700 -- /var/lib/industry-mills/96de3724/home/.local/share/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/settings [ask, within 25s]
say make /var/lib/industry-mills/96de3724/settings
exec workshop: install -d -m 0755 -o root -g root /var/lib/industry-mills/96de3724/settings [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/memory [ask, within 25s]
say make /var/lib/industry-mills/96de3724/memory
exec workshop: install -d -m 2750 -o mill-96de3724 -g millwright /var/lib/industry-mills/96de3724/memory [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/keys [ask, within 25s]
say make /var/lib/industry-mills/96de3724/keys
exec workshop: install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/keys [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-mills/96de3724/read-keys [ask, within 25s]
say make /var/lib/industry-mills/96de3724/read-keys
exec workshop: install -d -m 0700 -o mill-96de3724 -g mill-96de3724 /var/lib/industry-mills/96de3724/read-keys [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/systemd/system/industry-agent-96de3724@.service.d [ask, within 25s]
say make /etc/systemd/system/industry-agent-96de3724@.service.d
exec workshop: install -d -m 0755 -o root -g root /etc/systemd/system/industry-agent-96de3724@.service.d [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/industry-mills/96de3724 [ask, within 25s]
say make /etc/industry-mills/96de3724
exec workshop: install -d -m 0700 -o root -g root /etc/industry-mills/96de3724 [stream, within 1800s, limit 1710s]
exec workshop: id -u interface [ask, within 25s]
say make the user of the Interface's program
exec workshop: useradd --system --user-group --no-create-home --shell /usr/sbin/nologin interface [stream, within 1800s, limit 1710s]
say check that the program's user is nobody else's
exec workshop: sh -c set -eu; no() { echo "$*" >&2; exit 1; }; u=$(id -u "$1"); a=$(id -u "$2"); w=$(id -u "$3"); [ "$u" != 0 ] || no "the user $1 is root"; [ "$u" != "$a" ] || no "the users $1 and $2 have one uid"; [ "$u" != "$w" ] || no "the users $1 and $3 have one uid"; [ "$a" != "$w" ] || no "the users $2 and $3 have one uid"; same=$(getent passwd | awk -F: -v id="$u" -v u="$1" '$3 == id && $1 != u { print $1 }'); [ -z "$same" ] || no "the uid of the user $1 is also the uid of $same"; shell=$(getent passwd "$1" | cut -d: -f7); case "$shell" in */nologin|*/false) ;; *) no "the user $1 has a shell: $shell";; esac; groups=$(id -Gn "$1"); [ "$groups" = "$1" ] || no "the user $1 is in the groups $groups, not in its own alone"; others=$(getent group "$1" | cut -d: -f4); [ -z "$others" ] || no "the group $1 has other members: $others"; g=$(id -g "$1"); also=$(getent passwd | awk -F: -v g="$g" -v u="$1" '$4 == g && $1 != u { print $1 }'); [ -z "$also" ] || no "the group $1 is also the group of $also" apart interface workshop-agent millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/systemd/system/industry-interface.service.d [ask, within 25s]
say make /etc/systemd/system/industry-interface.service.d
exec workshop: install -d -m 0755 -o root -g root /etc/systemd/system/industry-interface.service.d [stream, within 1800s, limit 1710s]
exec workshop: sh -c [ "$(cat -- "$1")" = "$3" ] && [ "$(cat -- "$2")" = 1024 ] limit-stands /etc/sysctl.d/zz-industry-annex.conf /proc/sys/net/ipv4/ip_unprivileged_port_start net.ipv4.ip_unprivileged_port_start = 1024 [ask, within 25s]
say keep the ports below 1024 root's
exec workshop: sh -c set -eu; umask 022; mkdir -p -- "$(dirname -- "$1")"; printf '%s\n' "$3" >"$1.new"; mv -fT -- "$1.new" "$1"; "$4" "$1" || :; is=$(cat -- "$2") || is=; if [ "$is" = 1024 ]; then exit 0; fi; echo "$2 is ${is:-not there}, not 1024: the port of the annexes and the senders does not open. Another file of /etc/sysctl.d may set it" >&2; exit 1 set-limit /etc/sysctl.d/zz-industry-annex.conf /proc/sys/net/ipv4/ip_unprivileged_port_start net.ipv4.ip_unprivileged_port_start = 1024 /usr/lib/systemd/systemd-sysctl [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/systemd/system/industry-workshop.service.d [ask, within 25s]
say make /etc/systemd/system/industry-workshop.service.d
exec workshop: install -d -m 0755 -o root -g root /etc/systemd/system/industry-workshop.service.d [stream, within 1800s, limit 1710s]
exec workshop: test -d /etc/systemd/system/industry-workshop-relay.service.d [ask, within 25s]
say make /etc/systemd/system/industry-workshop-relay.service.d
exec workshop: install -d -m 0755 -o root -g root /etc/systemd/system/industry-workshop-relay.service.d [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.ssh [ask, within 25s]
say make /home/millwright/.ssh
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.ssh [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.config [ask, within 25s]
say make /home/millwright/.config
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.config [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.config/millwright [ask, within 25s]
say make /home/millwright/.config/millwright
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi [ask, within 25s]
say make /home/millwright/.pi
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.pi [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi/agent [ask, within 25s]
say make /home/millwright/.pi/agent
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0700 -- /home/millwright/.pi/agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi/agent/skills [ask, within 25s]
say make /home/millwright/.pi/agent/skills
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: install -d -m 0755 -- /home/millwright/.pi/agent/skills [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(node --version)" = v26.15.0 [ask, within 25s]
say install node 26.15.0
exec workshop: sh -c d="$(mktemp -d)" && curl -fsSL --proto =https -o "$d/node.tar.xz" https://nodejs.example/node-v1-linux-x64.tar.xz && echo "aa11  $d/node.tar.xz" | sha256sum -c --quiet && tar -xJf "$d/node.tar.xz" -C /usr/local --strip-components=1 --no-same-owner --anchored --no-wildcards --exclude=node-v1-linux-x64/CHANGELOG.md --exclude=node-v1-linux-x64/README.md --exclude=node-v1-linux-x64/LICENSE && rm -rf "$d" && test "$(node --version)" = v26.15.0 [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(bun --version)" = 1.4.5 [ask, within 25s]
say install bun 1.4.5
exec workshop: sh -c d="$(mktemp -d)" && curl -fsSL --proto =https -o "$d/bun.zip" https://bun.example/bun-linux-x64.zip && echo "bb22  $d/bun.zip" | sha256sum -c --quiet && unzip -q -j "$d/bun.zip" '*/bun' -d "$d" && install -m 0755 "$d/bun" /usr/local/bin/bun && rm -rf "$d" && test "$(bun --version)" = 1.4.5 [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(pi --version)" = 1.10.0 [ask, within 25s]
say install pi 1.10.0
exec workshop: npm install -g --ignore-scripts @earendil-works/pi-coding-agent@1.10.0 [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/pi-rukas/.git [ask, within 25s]
say clone pi-rukas
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: git clone --quiet https://github.com/trail-openers/pi-rukas.git /home/millwright/pi-rukas [stream, within 1800s, limit 1710s]
"##,
    );
}
