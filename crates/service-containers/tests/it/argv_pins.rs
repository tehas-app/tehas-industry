//! The full pins of each service container's steps: every step of the
//! wizard's and Obeya's `container_steps`, `steps` and `start_steps`, and
//! of the workshop's container, pi-rukas, clone and workshop steps, run
//! in order and compared whole, not by substring. Nothing else pins the
//! state modes, the useradd lines, the apparmor rule, the limits, the
//! probes or the directory modes.
//!
//! Each pin is what the steps asked of the host as they ran: the way each
//! line was run (asked, run, or given an input, and within what bound),
//! the line, what it was given on standard input, and what each step said.
//! A probe here never holds, so every step runs; a boot answers running.
//! So a move of a step onto the machine port (IND-G1 8a, 8b) shows here as
//! the line it sends, whatever the shape of the step that sends it.
//!
//! The wizard's and Obeya's pins were the `Debug` of their steps, diffed
//! byte for byte against the builders before the fold (234ab70a) and
//! rewritten for slice 5a's `Step`. At d97ae049 they were run as here, and
//! each line, its order, its input and its say were read against those
//! `Debug` pins and matched.

use std::cell::RefCell;
use std::io;
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::Duration;

use provision::backend::Output;
use provision::create::{Runner, Step, run_steps};
use service_containers::toolchain;
use service_containers::workshop::{self, Found, Put, WorkshopMachine};
use service_containers::{obeya, wizard};

const IMAGE: &str = "images:ubuntu/24.04";
const PORT: u16 = 8137;

fn address() -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, 5)
}

/// What the steps asked of the host, in order, and what they said; and
/// whether the container's device is its own yet.
#[derive(Default)]
struct Pins(RefCell<Vec<String>>, RefCell<bool>);

fn starts(args: &[String], words: &[&str]) -> bool {
    args.len() >= words.len() && args.iter().zip(words).all(|(a, w)| a == w)
}

impl Pins {
    fn log(&self, how: &str, program: &str, args: &[String], stdin: Option<&[u8]>) {
        let mut l = format!("{how}: {program} {}", args.join(" "));
        l = l.replace(provision::PUT_SH, "$PUT_SH");
        if let Some(s) = stdin {
            l.push_str(&format!(" <<< {:?}", String::from_utf8_lossy(s)));
        }
        self.0.borrow_mut().push(l);
    }

    fn answer(status: i32, stdout: &str, stderr: &str) -> io::Result<Output> {
        Ok(Output {
            status: Some(status),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.to_owned(),
        })
    }

    /// A question: a probe never holds, a boot is over and a start is
    /// made. The device is the profile's until it is overridden, then its
    /// own, isolated, with no address and no filter.
    fn asked(&self, program: &str, args: &[String]) -> io::Result<Output> {
        if starts(args, &["config", "device", "get"]) {
            if !*self.1.borrow() {
                let profile = "Error: Device from profile(s) cannot be retrieved for individual \
                               instance";
                return Pins::answer(1, "", profile);
            }
            let isolated = args.last().is_some_and(|k| k == "security.port_isolation");
            return Pins::answer(0, if isolated { "true\n" } else { "\n" }, "");
        }
        if program == "timeout" && args.iter().any(|a| a == "is-system-running") {
            return Pins::answer(0, "running\n", "");
        }
        Pins::answer(if starts(args, &["start"]) { 0 } else { 1 }, "", "")
    }

    fn ran(&self, args: &[String]) -> io::Result<Output> {
        if starts(args, &["config", "device", "override"]) {
            *self.1.borrow_mut() = true;
        }
        Pins::answer(0, "", "")
    }

    fn secs(d: Duration) -> String {
        format!("{}s", d.as_secs())
    }

    /// `steps` run in order, each line and each say.
    fn of(steps: &[Step]) -> String {
        let p = Pins::default();
        let done = run_steps(&p, steps, &mut |l: &str| {
            p.0.borrow_mut().push(format!("say {l}"));
        });
        assert_eq!(done, Ok(()));
        let mut out = p.0.into_inner().join("\n");
        out.push('\n');
        out
    }
}

impl Runner for Pins {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.log("ask", program, args, None);
        self.asked(program, args)
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        self.log(&format!("ask {}", Pins::secs(bound)), program, args, None);
        self.asked(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.log("run", program, args, None);
        self.ran(args)
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        assert!(env.is_empty(), "{program} {args:?}: {env:?}");
        self.log("run", program, args, None);
        self.ran(args)
    }

    fn run_env_within(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        assert!(env.is_empty(), "{program} {args:?}: {env:?}");
        self.log(&format!("run {}", Pins::secs(bound)), program, args, None);
        self.ran(args)
    }

    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        assert!(env.is_empty(), "{program} {args:?}: {env:?}");
        self.log("run, last line", program, args, None);
        self.ran(args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.log("input", program, args, Some(stdin));
        self.ran(args)
    }

    fn input_within(
        &self,
        program: &str,
        args: &[String],
        stdin: &[u8],
        bound: Duration,
    ) -> io::Result<Output> {
        self.log(
            &format!("input {}", Pins::secs(bound)),
            program,
            args,
            Some(stdin),
        );
        self.ran(args)
    }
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

fn tools() -> toolchain::Toolchain {
    toolchain::parse(toolchain::VENDORED).unwrap()
}

/// The workshop's container as `workshop create` reads it, with one skill
/// from another repository and one file of each owner.
fn with_workshop<T>(f: impl FnOnce(&WorkshopMachine<'_>) -> T) -> T {
    let t = tools();
    let c = WorkshopMachine {
        image: IMAGE,
        tools: &t,
        node: ("https://nodejs.example/node-v1-linux-x64.tar.xz", "aa11"),
        bun: ("https://bun.example/bun-linux-x64.zip", "bb22"),
        bin: Path::new("/opt/industry/bin"),
        skills: Path::new("/opt/industry/skills"),
        repo_skills: vec!["their-skill".to_owned()],
        settings_url: "https://github.com/example-org/industry-settings.git".to_owned(),
        gate_command: "/opt/industry/bin/industry millwright-gate".to_owned(),
        gate_keys: "/home/industry-gate/.ssh/authorized_keys".into(),
        industry_keys: "/home/industry/.ssh/authorized_keys".into(),
        sudoers: "/etc/sudoers.d/industry-gate".into(),
        puts: vec![
            Put {
                path: format!("{}/A_TOKEN", workshop::SECRETS),
                owner: workshop::USER,
                mode: "0600",
                text: "a-secret\n".to_owned(),
            },
            Put {
                path: workshop::RELAY_KEY.to_owned(),
                owner: workshop::RELAY_USER,
                mode: "0600",
                text: "gw-secret\n".to_owned(),
            },
            Put {
                path: "/etc/systemd/system/industry-workshop.service".to_owned(),
                owner: "root",
                mode: "0644",
                text: "[Service]\n".to_owned(),
            },
        ],
        url: Some("http://industry.lan"),
        start_settings: Vec::new(),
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

#[test]
fn the_wizard_container_is_made_by_these_steps() {
    pin(
        "wizard-container",
        &Pins::of(&wizard::container_steps(IMAGE, address()).unwrap()),
        r##"ask: incus info wizard
run: incus launch images:ubuntu/24.04 wizard -c limits.cpu=1 -c limits.memory=1GiB -c raw.apparmor=signal (send) peer=**,
ptrace (read) peer=**, --device eth0,security.port_isolation=true --device eth0,ipv4.address=192.0.2.5 --device eth0,security.ipv4_filtering=true
say make the container wizard
ask: incus exec wizard -- true
say start it
ask: incus start wizard
say wait for systemd
ask: timeout --kill-after=2s 20s incus exec wizard -- systemctl is-system-running
ask: incus config device get wizard eth0 security.port_isolation
say give the container its own network device
ask: incus config device get wizard eth0 security.port_isolation
run: incus config device override wizard eth0 security.port_isolation=true
run: incus config device set wizard eth0 security.port_isolation=true
ask: incus config device get wizard eth0 security.port_isolation
ask: incus config device get wizard eth0 ipv4.address
ask: incus config device get wizard eth0 security.ipv4_filtering
say isolate it from the factories: already done
ask: incus config device get wizard eth0 security.port_isolation
ask: incus config device get wizard eth0 ipv4.address
ask: incus config device get wizard eth0 security.ipv4_filtering
say fix its address on the bridge
ask: incus config device get wizard eth0 security.port_isolation
run: incus config device set wizard eth0 security.port_isolation=true ipv4.address=192.0.2.5 security.ipv4_filtering=true
say wait for the boot to end
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 timeout 180 sh -c until s="$(systemctl is-system-running 2>/dev/null)"; [ "$s" = running ] || [ "$s" = degraded ]; do sleep 1; done
ask: incus exec wizard -- sh -c command -v git
say refresh the package index
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 apt-get update -q
ask: incus exec wizard -- sh -c command -v git
say install git
run 1800s: incus exec wizard --env DEBIAN_FRONTEND=noninteractive -- timeout --kill-after=30s 1710 apt-get install -y -q --no-install-recommends git ca-certificates
say leave no setuid file in the container
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 find / -xdev -type f -perm /6000 -exec chmod ug-s {} +
ask: incus exec wizard -- id -u wizard
say make the wizard's user
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 useradd --system --home-dir /var/lib/industry-wizard --no-create-home --shell /usr/sbin/nologin wizard
ask: incus exec wizard -- test -d /var/lib/industry-wizard
say make /var/lib/industry-wizard
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 install -d -m 0750 -o wizard -g wizard /var/lib/industry-wizard
ask: incus exec wizard -- test -d /etc/industry-wizard
say make /etc/industry-wizard
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 install -d -m 0750 -o root -g wizard /etc/industry-wizard
ask: incus exec wizard -- test -d /etc/industry-wizard/secrets
say make /etc/industry-wizard/secrets
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 install -d -m 0750 -o root -g wizard /etc/industry-wizard/secrets
"##,
    );
}

#[test]
fn the_wizard_files_and_program_are_put_by_these_steps() {
    pin(
        "wizard-files",
        &Pins::of(&wizard::steps(&wizard_machine()).unwrap()),
        r##"say forget what the last run applied
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 rm -f /var/lib/industry-wizard.applied
say write /etc/industry-wizard/secrets/TOKEN
input: incus exec wizard -- sh -c $PUT_SH put /etc/industry-wizard/secrets/TOKEN root:wizard 0640 <<< "a-secret"
say write /etc/industry-wizard/config.json
input: incus exec wizard -- sh -c $PUT_SH put /etc/industry-wizard/config.json root:wizard 0644 <<< "{\"a\":1}"
say write /etc/industry-wizard/key.env
input: incus exec wizard -- sh -c $PUT_SH put /etc/industry-wizard/key.env root:wizard 0600 <<< "KEY=a-secret\n"
say push industry-wizard
run: incus file push /opt/industry/wizard/industry-wizard/industry-wizard wizard/usr/local/bin/.industry-wizard.new --uid 0 --gid 0 --mode 0755
run: incus exec wizard -- mv -f /usr/local/bin/.industry-wizard.new /usr/local/bin/industry-wizard
say put industry-wizard in place
ask: incus exec wizard -- test -d /etc/systemd/system/industry-wizard.service.d
say make /etc/systemd/system/industry-wizard.service.d
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 install -d -m 0755 -o root -g root /etc/systemd/system/industry-wizard.service.d
say write /etc/systemd/system/industry-wizard.service
input: incus exec wizard -- sh -c $PUT_SH put /etc/systemd/system/industry-wizard.service root:root 0644 <<< "[Service]\n"
say systemd: read the unit
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 systemctl daemon-reload
"##,
    );
}

#[test]
fn the_wizard_is_started_by_these_steps() {
    pin(
        "wizard-start",
        &Pins::of(&wizard::start_steps(&wizard_machine(), address(), PORT).unwrap()),
        r##"say start the wizard at boot
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 systemctl enable industry-wizard.service
say start the wizard with what was written
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 systemctl restart industry-wizard.service
say see the wizard answer
run: sh -c test "$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 -o /dev/null -w '%{http_code}' http://192.0.2.5:8137/)" != 000
say remove the secrets the settings dropped
run 1800s: incus exec wizard -- timeout --kill-after=30s 1710 find /etc/industry-wizard/secrets -mindepth 1 -maxdepth 1 ! -name TOKEN -delete
"##,
    );
}

#[test]
fn obeya_container_is_made_by_these_steps() {
    pin(
        "obeya-container",
        &Pins::of(&obeya::container_steps(IMAGE, address()).unwrap()),
        r##"ask: incus info obeya
run: incus launch images:ubuntu/24.04 obeya -c limits.cpu=1 -c limits.memory=1GiB -c raw.apparmor=signal (send) peer=**,
ptrace (read) peer=**, --device eth0,security.port_isolation=true --device eth0,ipv4.address=192.0.2.5 --device eth0,security.ipv4_filtering=true
say make the container obeya
ask: incus exec obeya -- true
say start it
ask: incus start obeya
say wait for systemd
ask: timeout --kill-after=2s 20s incus exec obeya -- systemctl is-system-running
ask: incus config device get obeya eth0 security.port_isolation
say give the container its own network device
ask: incus config device get obeya eth0 security.port_isolation
run: incus config device override obeya eth0 security.port_isolation=true
run: incus config device set obeya eth0 security.port_isolation=true
ask: incus config device get obeya eth0 security.port_isolation
ask: incus config device get obeya eth0 ipv4.address
ask: incus config device get obeya eth0 security.ipv4_filtering
say isolate it from the factories: already done
ask: incus config device get obeya eth0 security.port_isolation
ask: incus config device get obeya eth0 ipv4.address
ask: incus config device get obeya eth0 security.ipv4_filtering
say fix its address on the bridge
ask: incus config device get obeya eth0 security.port_isolation
run: incus config device set obeya eth0 security.port_isolation=true ipv4.address=192.0.2.5 security.ipv4_filtering=true
say wait for the boot to end
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 timeout 180 sh -c until s="$(systemctl is-system-running 2>/dev/null)"; [ "$s" = running ] || [ "$s" = degraded ]; do sleep 1; done
ask: incus exec obeya -- sh -c test -s /etc/ssl/certs/ca-certificates.crt
say refresh the package index
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 apt-get update -q
ask: incus exec obeya -- sh -c test -s /etc/ssl/certs/ca-certificates.crt
say install the trusted roots
run 1800s: incus exec obeya --env DEBIAN_FRONTEND=noninteractive -- timeout --kill-after=30s 1710 apt-get install -y -q --no-install-recommends ca-certificates
say leave no setuid file in the container
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 find / -xdev -type f -perm /6000 -exec chmod ug-s {} +
ask: incus exec obeya -- id -u obeya
say make Obeya's user
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 useradd --system --home-dir /var/lib/tehas-obeya --no-create-home --shell /usr/sbin/nologin obeya
ask: incus exec obeya -- test -d /var/lib/tehas-obeya
say make /var/lib/tehas-obeya
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 install -d -m 0700 -o obeya -g obeya /var/lib/tehas-obeya
ask: incus exec obeya -- test -d /etc/tehas-obeya
say make /etc/tehas-obeya
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 install -d -m 0750 -o root -g obeya /etc/tehas-obeya
ask: incus exec obeya -- test -d /etc/tehas-obeya/secrets
say make /etc/tehas-obeya/secrets
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 install -d -m 0750 -o root -g obeya /etc/tehas-obeya/secrets
"##,
    );
}

#[test]
fn obeya_files_and_program_are_put_by_these_steps() {
    pin(
        "obeya-files",
        &Pins::of(&obeya::steps(&obeya_machine()).unwrap()),
        r##"say forget what the last run applied
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 rm -f /var/lib/tehas-obeya.applied
say write /etc/tehas-obeya/secrets/TOKEN
input: incus exec obeya -- sh -c $PUT_SH put /etc/tehas-obeya/secrets/TOKEN root:obeya 0640 <<< "a-secret"
say write /etc/tehas-obeya/config.json
input: incus exec obeya -- sh -c $PUT_SH put /etc/tehas-obeya/config.json root:obeya 0644 <<< "{\"a\":1}"
say write /etc/tehas-obeya/key.env
input: incus exec obeya -- sh -c $PUT_SH put /etc/tehas-obeya/key.env root:obeya 0600 <<< "KEY=a-secret\n"
say push tehas-obeya
run: incus file push /opt/obeya/bin/tehas-obeya obeya/usr/local/bin/.tehas-obeya.new --uid 0 --gid 0 --mode 0755
run: incus exec obeya -- mv -f /usr/local/bin/.tehas-obeya.new /usr/local/bin/tehas-obeya
say put tehas-obeya in place
ask: incus exec obeya -- test -d /etc/systemd/system/tehas-obeya.service.d
say make /etc/systemd/system/tehas-obeya.service.d
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 install -d -m 0755 -o root -g root /etc/systemd/system/tehas-obeya.service.d
say write /etc/systemd/system/tehas-obeya.service
input: incus exec obeya -- sh -c $PUT_SH put /etc/systemd/system/tehas-obeya.service root:root 0644 <<< "[Service]\n"
say systemd: read the unit
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 systemctl daemon-reload
"##,
    );
}

#[test]
fn obeya_is_started_by_these_steps() {
    pin(
        "obeya-start",
        &Pins::of(&obeya::start_steps(&obeya_machine(), address(), PORT).unwrap()),
        r##"say start Obeya at boot
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 systemctl enable tehas-obeya.service
say start Obeya with what was written
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 systemctl restart tehas-obeya.service
say see Obeya answer
run: sh -c test "$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 -o /dev/null -w '%{http_code}' http://192.0.2.5:8137/)" != 000
say remove the secrets the settings dropped
run 1800s: incus exec obeya -- timeout --kill-after=30s 1710 find /etc/tehas-obeya/secrets -mindepth 1 -maxdepth 1 ! -name TOKEN -delete
"##,
    );
}

#[test]
fn the_workshop_container_is_made_by_these_steps() {
    pin(
        "workshop-container",
        &with_workshop(|c| Pins::of(&workshop::container_steps(c).unwrap())),
        r##"ask: incus info workshop
run: incus launch images:ubuntu/24.04 workshop -c limits.cpu=2 -c limits.memory=4GiB --device eth0,security.port_isolation=true
say make the container workshop
ask: incus exec workshop -- true
say start it
ask: incus start workshop
say wait for systemd
ask: timeout --kill-after=2s 20s incus exec workshop -- systemctl is-system-running
ask: incus config device get workshop eth0 security.port_isolation
say give the container its own network device
ask: incus config device get workshop eth0 security.port_isolation
run: incus config device override workshop eth0 security.port_isolation=true
run: incus config device set workshop eth0 security.port_isolation=true
ask: incus config device get workshop eth0 security.port_isolation
ask: incus config device get workshop eth0 ipv4.address
ask: incus config device get workshop eth0 security.ipv4_filtering
say isolate it from the factories: already done
ask: incus exec workshop -- id -u millwright
say make the workshop's user
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 useradd --create-home --shell /bin/bash millwright
ask: incus exec workshop -- test -d /var/lib/industry-workshop
say make /var/lib/industry-workshop
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0750 -o millwright -g millwright /var/lib/industry-workshop
ask: incus exec workshop -- test -d /var/lib/industry-workshop/secrets
say make /var/lib/industry-workshop/secrets
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/secrets
ask: incus exec workshop -- test -d /var/lib/industry-workshop/gh
say make /var/lib/industry-workshop/gh
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/gh
ask: incus exec workshop -- test -d /var/lib/industry-workshop/pull-gh
say make /var/lib/industry-workshop/pull-gh
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/pull-gh
ask: incus exec workshop -- test -d /var/lib/industry-workshop/tmp
say make /var/lib/industry-workshop/tmp
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/tmp
ask: incus exec workshop -- id -u workshop-relay
say make the relay's user
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 useradd --system --user-group --no-create-home --shell /usr/sbin/nologin workshop-relay
ask: incus exec workshop -- test -d /var/lib/industry-workshop-relay
say make /var/lib/industry-workshop-relay
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o workshop-relay -g workshop-relay /var/lib/industry-workshop-relay
ask: incus exec workshop -- test -d /home/millwright/.ssh
say make /home/millwright/.ssh
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /home/millwright/.ssh
ask: incus exec workshop -- test -d /home/millwright/.config
say make /home/millwright/.config
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /home/millwright/.config
ask: incus exec workshop -- test -d /home/millwright/.config/millwright
say make /home/millwright/.config/millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /home/millwright/.config/millwright
ask: incus exec workshop -- test -d /home/millwright/.pi
say make /home/millwright/.pi
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /home/millwright/.pi
ask: incus exec workshop -- test -d /home/millwright/.pi/agent
say make /home/millwright/.pi/agent
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0700 -o millwright -g millwright /home/millwright/.pi/agent
ask: incus exec workshop -- test -d /home/millwright/.pi/agent/skills
say make /home/millwright/.pi/agent/skills
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 install -d -m 0755 -o millwright -g millwright /home/millwright/.pi/agent/skills
ask: incus exec workshop -- sh -c command -v git && command -v gh && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip && command -v tesseract
say refresh the package index
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 apt-get update -q
ask: incus exec workshop -- sh -c command -v git && command -v gh && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip && command -v tesseract
say install the tools
run 1800s: incus exec workshop --env DEBIAN_FRONTEND=noninteractive -- timeout --kill-after=30s 1710 apt-get install -y -q --no-install-recommends git gh jq sqlite3 openssh-client ca-certificates curl xz-utils unzip tesseract-ocr
ask: incus exec workshop -- sh -c test "$(node --version)" = v26.13.1
say install node 26.13.1
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 sh -c curl -fsSL --proto =https -o /tmp/node.tar.xz https://nodejs.example/node-v1-linux-x64.tar.xz && echo 'aa11  /tmp/node.tar.xz' | sha256sum -c --quiet && tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner --anchored --no-wildcards --exclude=node-v1-linux-x64/CHANGELOG.md --exclude=node-v1-linux-x64/README.md --exclude=node-v1-linux-x64/LICENSE && rm -f /tmp/node.tar.xz && test "$(node --version)" = v26.13.1
ask: incus exec workshop -- sh -c test "$(bun --version)" = 1.4.5
say install bun 1.4.5
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 sh -c curl -fsSL --proto =https -o /tmp/bun.zip https://bun.example/bun-linux-x64.zip && echo 'bb22  /tmp/bun.zip' | sha256sum -c --quiet && rm -rf /tmp/bun && unzip -q -j /tmp/bun.zip '*/bun' -d /tmp/bun && install -m 0755 /tmp/bun/bun /usr/local/bin/bun && rm -rf /tmp/bun /tmp/bun.zip && test "$(bun --version)" = 1.4.5
ask: incus exec workshop -- sh -c test "$(pi --version)" = 1.5.2
say install pi 1.5.2
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 npm install -g --ignore-scripts @earendil-works/pi-coding-agent@1.5.2
ask: incus exec workshop -- test -d /home/millwright/pi-rukas/.git
say clone pi-rukas
run 1800s: incus exec workshop --cwd /home/millwright --env HOME=/home/millwright --env USER=millwright -- runuser -u millwright -- timeout --kill-after=30s 1710 git clone --quiet https://github.com/trail-openers/pi-rukas.git /home/millwright/pi-rukas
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
        &Pins::of(&steps),
        r##"ask: incus exec workshop --cwd /home/millwright --env HOME=/home/millwright --env USER=millwright -- runuser -u millwright -- sh -c test "$(git -C /home/millwright/pi-rukas rev-parse HEAD)" = 1111111111111111111111111111111111111111
say fetch pi-rukas
run 1800s: incus exec workshop --cwd /home/millwright --env HOME=/home/millwright --env USER=millwright -- runuser -u millwright -- timeout --kill-after=30s 1710 git -C /home/millwright/pi-rukas fetch --quiet --tags --force origin
ask: incus exec workshop --cwd /home/millwright --env HOME=/home/millwright --env USER=millwright -- runuser -u millwright -- sh -c test "$(git -C /home/millwright/pi-rukas rev-parse HEAD)" = 1111111111111111111111111111111111111111
say move pi-rukas to the commit the factory follows
run 1800s: incus exec workshop --cwd /home/millwright --env HOME=/home/millwright --env USER=millwright -- runuser -u millwright -- timeout --kill-after=30s 1710 git -C /home/millwright/pi-rukas checkout -q --detach 1111111111111111111111111111111111111111
ask: incus exec workshop --cwd /home/millwright --env HOME=/home/millwright --env USER=millwright -- runuser -u millwright -- sh -c test "$(cat /home/millwright/pi-rukas/.industry-installed)" = "$(git -C /home/millwright/pi-rukas rev-parse HEAD)"
say install pi-rukas
run 1800s: incus exec workshop --cwd /home/millwright/pi-rukas --env HOME=/home/millwright --env USER=millwright -- runuser -u millwright -- timeout --kill-after=30s 1710 sh -c ./install.sh && git rev-parse HEAD > /home/millwright/pi-rukas/.industry-installed
ask: incus exec workshop -- test -s /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY
say make the gate's key pair
run 1800s: incus exec workshop --cwd /home/millwright --env HOME=/home/millwright --env USER=millwright -- runuser -u millwright -- timeout --kill-after=30s 1710 ssh-keygen -q -t ed25519 -N  -C industry-workshop-gate -f /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY
"##,
    );
}

#[test]
fn the_settings_are_cloned_by_these_steps() {
    pin(
        "workshop-clone",
        &with_workshop(|c| Pins::of(&workshop::clone_steps(c, "a-token").unwrap())),
        r##"say write /var/lib/industry-workshop/pull-gh/config.yml
input: incus exec workshop -- sh -c $PUT_SH put /var/lib/industry-workshop/pull-gh/config.yml millwright:millwright 0600 <<< "version: \"1\"\n"
say write /var/lib/industry-workshop/pull-gh/hosts.yml
input: incus exec workshop -- sh -c $PUT_SH put /var/lib/industry-workshop/pull-gh/hosts.yml millwright:millwright 0600 <<< "github.com:\n    oauth_token: a-token\n    git_protocol: https\n"
ask: incus exec workshop -- test -d /var/lib/industry-workshop/settings/.git
say clone the settings
run 1800s: incus exec workshop --cwd /home/millwright --env HOME=/home/millwright --env USER=millwright --env GH_CONFIG_DIR=/var/lib/industry-workshop/pull-gh -- runuser -u millwright -- timeout --kill-after=30s 1710 git clone --quiet --config credential.helper=!gh auth git-credential --config remote.origin.pushurl=read-only https://github.com/example-org/industry-settings.git /var/lib/industry-workshop/settings
"##,
    );
}

#[test]
fn the_workshop_is_applied_by_these_steps() {
    pin(
        "workshop-apply",
        &with_workshop(|c| Pins::of(&workshop::workshop_steps(c, &found()).unwrap())),
        r##"say the gate's sudoers rule, beside the one in use
input: sh -c $PUT_SH put /etc/sudoers.d/.industry-gate.new root:root 0440 <<< "# Written by industry workshop create: the workshop's gate key logs in as\n# industry-gate, which may run the gate as industry and nothing else.\nDefaults:industry-gate env_keep = \"SSH_ORIGINAL_COMMAND\"\nindustry-gate ALL = (industry) NOPASSWD: /opt/industry/bin/industry millwright-gate\n"
say check the gate's sudoers rule
run: visudo -cf /etc/sudoers.d/.industry-gate.new
say put the gate's sudoers rule in place
run: mv -f /etc/sudoers.d/.industry-gate.new /etc/sudoers.d/industry-gate
ask: test -d /home/industry-gate/.ssh
say make the gate user's .ssh
run: install -d -m 0755 -o root -g root /home/industry-gate/.ssh
say let the gate's key run the gate, and nothing else
input: sh -c $PUT_SH put /home/industry-gate/.ssh/authorized_keys root:root 0644 <<< "restrict,command=\"sudo -n -u industry /opt/industry/bin/industry millwright-gate\" ssh-ed25519 AAAAgate industry-workshop-gate\n"
say take the gate's key off the industry user
run: sed -i -e / industry-workshop-gate[[:space:]]*$/d /home/industry/.ssh/authorized_keys
say write /var/lib/industry-workshop/secrets/A_TOKEN
input: incus exec workshop -- sh -c $PUT_SH put /var/lib/industry-workshop/secrets/A_TOKEN millwright:millwright 0600 <<< "a-secret\n"
say write /var/lib/industry-workshop-relay/gateway-key
input: incus exec workshop -- sh -c $PUT_SH put /var/lib/industry-workshop-relay/gateway-key workshop-relay:workshop-relay 0600 <<< "gw-secret\n"
say take the gateway key out of workshop's secrets
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GATEWAY_KEY_MILLWRIGHT
say take away 1.x's industry-patrol on the host
run: rm -f -- /opt/industry/bin/industry-patrol /opt/industry/bin/industry-patrol.prev
say push industry-workshop
run: incus file push /opt/industry/bin/industry-workshop workshop/usr/local/bin/.industry-workshop.new --uid 0 --gid 0 --mode 0755
run: incus exec workshop -- mv -f /usr/local/bin/.industry-workshop.new /usr/local/bin/industry-workshop
say put industry-workshop in place
say push industry-mcp
run: incus file push /opt/industry/bin/industry-mcp workshop/usr/local/bin/.industry-mcp.new --uid 0 --gid 0 --mode 0755
run: incus exec workshop -- mv -f /usr/local/bin/.industry-mcp.new /usr/local/bin/industry-mcp
say put industry-mcp in place
say push industry-millwright
run: incus file push /opt/industry/bin/industry-millwright workshop/usr/local/bin/.industry-millwright.new --uid 0 --gid 0 --mode 0755
run: incus exec workshop -- mv -f /usr/local/bin/.industry-millwright.new /usr/local/bin/industry-millwright
say put industry-millwright in place
say clear the skill old-skill of before
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/old-skill
say clear the skill millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright
say push the skill millwright
run: incus file push --recursive /opt/industry/skills/millwright workshop/home/millwright/.pi/agent/skills/
say give the skill millwright to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright
say clear the skill millwright-audit
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright-audit
say push the skill millwright-audit
run: incus file push --recursive /opt/industry/skills/millwright-audit workshop/home/millwright/.pi/agent/skills/
say give the skill millwright-audit to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-audit
say clear the skill millwright-brainstorm
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright-brainstorm
say push the skill millwright-brainstorm
run: incus file push --recursive /opt/industry/skills/millwright-brainstorm workshop/home/millwright/.pi/agent/skills/
say give the skill millwright-brainstorm to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-brainstorm
say clear the skill millwright-diagnose
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright-diagnose
say push the skill millwright-diagnose
run: incus file push --recursive /opt/industry/skills/millwright-diagnose workshop/home/millwright/.pi/agent/skills/
say give the skill millwright-diagnose to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-diagnose
say clear the skill millwright-disk
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright-disk
say push the skill millwright-disk
run: incus file push --recursive /opt/industry/skills/millwright-disk workshop/home/millwright/.pi/agent/skills/
say give the skill millwright-disk to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-disk
say clear the skill millwright-improve
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright-improve
say push the skill millwright-improve
run: incus file push --recursive /opt/industry/skills/millwright-improve workshop/home/millwright/.pi/agent/skills/
say give the skill millwright-improve to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-improve
say clear the skill millwright-remanufacture
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright-remanufacture
say push the skill millwright-remanufacture
run: incus file push --recursive /opt/industry/skills/millwright-remanufacture workshop/home/millwright/.pi/agent/skills/
say give the skill millwright-remanufacture to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-remanufacture
say clear the skill millwright-shape
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright-shape
say push the skill millwright-shape
run: incus file push --recursive /opt/industry/skills/millwright-shape workshop/home/millwright/.pi/agent/skills/
say give the skill millwright-shape to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-shape
say clear the skill millwright-triage
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/millwright-triage
say push the skill millwright-triage
run: incus file push --recursive /opt/industry/skills/millwright-triage workshop/home/millwright/.pi/agent/skills/
say give the skill millwright-triage to millwright
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-triage
say clear the skill their-skill
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -rf -- /home/millwright/.pi/agent/skills/their-skill
say push the skill their-skill
run: incus file push --recursive /opt/industry/skills/their-skill workshop/home/millwright/.pi/agent/skills/
say keep the skill their-skill root's
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chown -R root:root /home/millwright/.pi/agent/skills/their-skill
say keep the skill their-skill read only
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 chmod -R a-w /home/millwright/.pi/agent/skills/their-skill
say clear the skills commit
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -f -- /home/millwright/.pi/agent/skills/COMMIT
say clear the skills repositories
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 rm -f -- /home/millwright/.pi/agent/skills/REPOS
say write /etc/systemd/system/industry-workshop.service
input: incus exec workshop -- sh -c $PUT_SH put /etc/systemd/system/industry-workshop.service root:root 0644 <<< "[Service]\n"
say systemd: read the units
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 systemctl daemon-reload
say pull the settings every five minutes
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 systemctl enable --now industry-workshop-pull.timer
say bring the settings clone up to date
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 sh -c systemctl start industry-workshop-pull.service || true
say start the relay at boot
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 systemctl enable industry-workshop-relay.service
say start the relay with what was written
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 systemctl restart industry-workshop-relay.service
say start the workshop at boot
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 systemctl enable industry-workshop.service
say start the workshop with what was written
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 systemctl restart industry-workshop.service
say take away what 1.x's patrol left in the container
run 1800s: incus exec workshop -- timeout --kill-after=30s 1710 sh -c rm -rf -- /etc/sudoers.d/industry-patrol /etc/sudoers.d/.industry-patrol.new /usr/local/bin/industry-patrol /var/lib/industry-patrol /var/lib/industry-workshop/patrol-gh /var/lib/patrol-scan && if id -u patrol-scan >/dev/null 2>&1; then userdel patrol-scan; fi && if getent group patrol-scan >/dev/null; then groupdel patrol-scan; fi
say write /var/lib/industry-workshop/applied
input: incus exec workshop -- sh -c $PUT_SH put /var/lib/industry-workshop/applied root:root 0600 <<< "d1\n"
"##,
    );
}
