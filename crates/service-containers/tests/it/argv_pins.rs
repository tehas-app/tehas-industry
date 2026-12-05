//! The full pins of each service container's steps: every step of the
//! wizard's and Obeya's `container_steps`, `steps` and `start_steps`, and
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
use service_containers::{obeya, wizard};

use crate::common::fake::told;

const IMAGE: &str = "images:ubuntu/24.04";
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
    static READY: std::sync::OnceLock<obeya::VipuneReady> = std::sync::OnceLock::new();
    let ready = READY.get_or_init(|| obeya::VipuneReady {
        bin: "/opt/obeya/vipune-0.20.3/bin".into(),
        model: "/opt/obeya/vipune-model".into(),
        record: "vipune 0.20.3\n".to_owned(),
    });
    obeya::ObeyaMachine {
        image: IMAGE,
        bin: Path::new("/opt/obeya/bin"),
        puts: puts(
            "/etc/tehas-obeya/secrets",
            "/etc/tehas-obeya/config.json",
            "/etc/tehas-obeya/key.env",
            "/etc/systemd/system/tehas-obeya.service",
        ),
        vipune: Some(obeya::Vipune {
            ready,
            pin: &obeya::VIPUNE_PIN,
            arch: "x86_64",
        }),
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
        r##"launch wizard images:ubuntu/24.04 cpus=1 memory=1024MiB isolated at 192.0.2.5 filtered apparmor "signal (send) peer=**,\nptrace (read) peer=**," Service
say make the container wizard
exec wizard: true [ask, within 25s]
say start it
start wizard
say wait for systemd
wait for wizard to boot [within 300s]
nic wizard
say give the container its own network device: already done
nic wizard
say isolate it from the factories: already done
nic wizard
say fix its address on the bridge: already done
say wait for the boot to end
exec wizard: timeout 180 sh -c until s="$(systemctl is-system-running 2>/dev/null)"; [ "$s" = running ] || [ "$s" = degraded ]; do sleep 1; done [stream, within 1800s, limit 1710s]
exec wizard: sh -c command -v git [ask, within 25s]
say refresh the package index
exec wizard: apt-get update -q [stream, within 1800s, limit 1710s]
exec wizard: sh -c command -v git [ask, within 25s]
say install git
exec wizard with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends git ca-certificates [stream, within 1800s, limit 1710s]
say leave no setuid file in the container
exec wizard: find / -xdev -type f -perm /6000 -exec chmod ug-s {} + [stream, within 1800s, limit 1710s]
exec wizard: id -u wizard [ask, within 25s]
say make the wizard's user
exec wizard: useradd --system --home-dir /var/lib/industry-wizard --no-create-home --shell /usr/sbin/nologin wizard [stream, within 1800s, limit 1710s]
exec wizard: test -d /var/lib/industry-wizard [ask, within 25s]
say make /var/lib/industry-wizard
exec wizard: install -d -m 0750 -o wizard -g wizard /var/lib/industry-wizard [stream, within 1800s, limit 1710s]
exec wizard: test -d /etc/industry-wizard [ask, within 25s]
say make /etc/industry-wizard
exec wizard: install -d -m 0750 -o root -g wizard /etc/industry-wizard [stream, within 1800s, limit 1710s]
exec wizard: test -d /etc/industry-wizard/secrets [ask, within 25s]
say make /etc/industry-wizard/secrets
exec wizard: install -d -m 0750 -o root -g wizard /etc/industry-wizard/secrets [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn the_wizard_files_and_program_are_put_by_these_steps() {
    pin(
        "wizard-files",
        &Pins::there(Service::Wizard, &wizard::steps(&wizard_machine()).unwrap()),
        r##"say forget what the last run applied
exec wizard: rm -f /var/lib/industry-wizard.applied [stream, within 1800s, limit 1710s]
say write /etc/industry-wizard/secrets/TOKEN
put wizard:/etc/industry-wizard/secrets/TOKEN root:wizard 0640 <<< "a-secret"
say write /etc/industry-wizard/config.json
put wizard:/etc/industry-wizard/config.json root:wizard 0644 <<< "{\"a\":1}"
say write /etc/industry-wizard/key.env
put wizard:/etc/industry-wizard/key.env root:wizard 0600 <<< "KEY=a-secret\n"
say push industry-wizard
install /opt/industry/wizard/industry-wizard/industry-wizard as wizard:/usr/local/bin/industry-wizard
say put industry-wizard in place
exec wizard: test -d /etc/systemd/system/industry-wizard.service.d [ask, within 25s]
say make /etc/systemd/system/industry-wizard.service.d
exec wizard: install -d -m 0755 -o root -g root /etc/systemd/system/industry-wizard.service.d [stream, within 1800s, limit 1710s]
say write /etc/systemd/system/industry-wizard.service
put wizard:/etc/systemd/system/industry-wizard.service root:root 0644 <<< "[Service]\n"
say systemd: read the unit
exec wizard: systemctl daemon-reload [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn the_wizard_is_started_by_these_steps() {
    pin(
        "wizard-start",
        &Pins::there(
            Service::Wizard,
            &wizard::start_steps(&wizard_machine(), address(), PORT).unwrap(),
        ),
        r##"say start the wizard at boot
exec wizard: systemctl enable industry-wizard.service [stream, within 1800s, limit 1710s]
say start the wizard with what was written
exec wizard: systemctl restart industry-wizard.service [stream, within 1800s, limit 1710s]
say see the wizard answer
host run: sh -c test "$(curl -q -sS --max-time 5 --retry 15 --retry-connrefused --retry-delay 2 -o /dev/null -w '%{http_code}' http://192.0.2.5:8137/)" != 000
say remove the secrets the settings dropped
exec wizard: find /etc/industry-wizard/secrets -mindepth 1 -maxdepth 1 ! -name TOKEN -delete [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn obeya_container_is_made_by_these_steps() {
    pin(
        "obeya-container",
        &Pins::of(&obeya::container_steps(IMAGE, address()).unwrap()),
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
exec obeya: sh -c test -s /etc/ssl/certs/ca-certificates.crt && dpkg-query -W libstdc++6 >/dev/null 2>&1 [ask, within 25s]
say refresh the package index
exec obeya: apt-get update -q [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -s /etc/ssl/certs/ca-certificates.crt && dpkg-query -W libstdc++6 >/dev/null 2>&1 [ask, within 25s]
say install the trusted roots and vipune's C++ runtime
exec obeya with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends ca-certificates libstdc++6 [stream, within 1800s, limit 1710s]
say leave no setuid file in the container
exec obeya: find / -xdev -type f -perm /6000 -exec chmod ug-s {} + [stream, within 1800s, limit 1710s]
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
        &Pins::there(Service::Obeya, &obeya::steps(&obeya_machine()).unwrap()),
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
say push vipune
install /opt/obeya/vipune-0.20.3/bin/vipune as obeya:/usr/local/bin/vipune
say put vipune in place
say check vipune 0.20.3 against the SHA-256 industry pins
exec obeya: sh -c printf '%s  %s\n' 12a342832eb920f430935e5025e75c131c44a4b5ad16fc58f732b4843b3451c8 /usr/local/bin/vipune | sha256sum --check --strict --quiet [stream, within 1800s, limit 1710s]
say make room for vipune's model
exec obeya: rm -rf /var/lib/tehas-obeya-vipune-models.new [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -d /var/lib/tehas-obeya/vipune-models && test ! -L /var/lib/tehas-obeya/vipune-models && test -z "$(find /var/lib/tehas-obeya/vipune-models \( ! -user root -o ! -group root -o -perm /022 -o ! \( -type f -o -type d \) \) -print -quit)" && cd /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet && test "$(cat /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a)" = 5c38ec7c405ec4b44b94cc5a9bb96e735b38267a [ask, within 25s]
say make the folders of vipune's model
exec obeya: install -d -m 0755 -o root -g root /var/lib/tehas-obeya-vipune-models.new /var/lib/tehas-obeya-vipune-models.new/hub /var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5 /var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/refs /var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/snapshots /var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a /var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/onnx [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -d /var/lib/tehas-obeya/vipune-models && test ! -L /var/lib/tehas-obeya/vipune-models && test -z "$(find /var/lib/tehas-obeya/vipune-models \( ! -user root -o ! -group root -o -perm /022 -o ! \( -type f -o -type d \) \) -print -quit)" && cd /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet && test "$(cat /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a)" = 5c38ec7c405ec4b44b94cc5a9bb96e735b38267a [ask, within 25s]
say push BAAI/bge-small-en-v1.5 onnx/model.onnx
push /opt/obeya/vipune-model/onnx/model.onnx obeya:/var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/onnx/model.onnx
exec obeya: sh -c test -d /var/lib/tehas-obeya/vipune-models && test ! -L /var/lib/tehas-obeya/vipune-models && test -z "$(find /var/lib/tehas-obeya/vipune-models \( ! -user root -o ! -group root -o -perm /022 -o ! \( -type f -o -type d \) \) -print -quit)" && cd /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet && test "$(cat /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a)" = 5c38ec7c405ec4b44b94cc5a9bb96e735b38267a [ask, within 25s]
say push BAAI/bge-small-en-v1.5 tokenizer.json
push /opt/obeya/vipune-model/tokenizer.json obeya:/var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a/tokenizer.json
exec obeya: sh -c test -d /var/lib/tehas-obeya/vipune-models && test ! -L /var/lib/tehas-obeya/vipune-models && test -z "$(find /var/lib/tehas-obeya/vipune-models \( ! -user root -o ! -group root -o -perm /022 -o ! \( -type f -o -type d \) \) -print -quit)" && cd /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet && test "$(cat /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a)" = 5c38ec7c405ec4b44b94cc5a9bb96e735b38267a [ask, within 25s]
say write /var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a
put obeya:/var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a root:root 0644 <<< "5c38ec7c405ec4b44b94cc5a9bb96e735b38267a"
exec obeya: sh -c test -d /var/lib/tehas-obeya/vipune-models && test ! -L /var/lib/tehas-obeya/vipune-models && test -z "$(find /var/lib/tehas-obeya/vipune-models \( ! -user root -o ! -group root -o -perm /022 -o ! \( -type f -o -type d \) \) -print -quit)" && cd /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet && test "$(cat /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a)" = 5c38ec7c405ec4b44b94cc5a9bb96e735b38267a [ask, within 25s]
say make vipune's model root's
exec obeya: chown -R --no-dereference root:root /var/lib/tehas-obeya-vipune-models.new [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -d /var/lib/tehas-obeya/vipune-models && test ! -L /var/lib/tehas-obeya/vipune-models && test -z "$(find /var/lib/tehas-obeya/vipune-models \( ! -user root -o ! -group root -o -perm /022 -o ! \( -type f -o -type d \) \) -print -quit)" && cd /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet && test "$(cat /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a)" = 5c38ec7c405ec4b44b94cc5a9bb96e735b38267a [ask, within 25s]
say make vipune's model read only
exec obeya: chmod -R u=rwX,go=rX /var/lib/tehas-obeya-vipune-models.new [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -d /var/lib/tehas-obeya/vipune-models && test ! -L /var/lib/tehas-obeya/vipune-models && test -z "$(find /var/lib/tehas-obeya/vipune-models \( ! -user root -o ! -group root -o -perm /022 -o ! \( -type f -o -type d \) \) -print -quit)" && cd /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet && test "$(cat /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a)" = 5c38ec7c405ec4b44b94cc5a9bb96e735b38267a [ask, within 25s]
say check BAAI/bge-small-en-v1.5 against the SHA-256 industry pins
exec obeya: sh -c cd /var/lib/tehas-obeya-vipune-models.new/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -d /var/lib/tehas-obeya/vipune-models && test ! -L /var/lib/tehas-obeya/vipune-models && test -z "$(find /var/lib/tehas-obeya/vipune-models \( ! -user root -o ! -group root -o -perm /022 -o ! \( -type f -o -type d \) \) -print -quit)" && cd /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/snapshots/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a && printf '%s  %s\n' 828e1496d7fabb79cfa4dcd84fa38625c0d3d21da474a00f08db0f559940cf35 onnx/model.onnx d241a60d5e8f04cc1b2b3e9ef7a4921b27bf526d9f6050ab90f9267a1f9e5c66 tokenizer.json | sha256sum --check --strict --quiet && test "$(cat /var/lib/tehas-obeya/vipune-models/hub/models--BAAI--bge-small-en-v1.5/refs/5c38ec7c405ec4b44b94cc5a9bb96e735b38267a)" = 5c38ec7c405ec4b44b94cc5a9bb96e735b38267a [ask, within 25s]
say put vipune's model in place
exec obeya: sh -c rm -rf /var/lib/tehas-obeya/vipune-models && mv -T /var/lib/tehas-obeya-vipune-models.new /var/lib/tehas-obeya/vipune-models [stream, within 1800s, limit 1710s]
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
            &obeya::start_steps(&obeya_machine(), address(), PORT).unwrap(),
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
        &with_workshop(|c| Pins::of(&workshop::container_steps(c).unwrap())),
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
exec workshop: id -u millwright [ask, within 25s]
say make the workshop's user
exec workshop: useradd --create-home --shell /bin/bash millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop [ask, within 25s]
say make /var/lib/industry-workshop
exec workshop: install -d -m 0750 -o millwright -g millwright /var/lib/industry-workshop [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/secrets [ask, within 25s]
say make /var/lib/industry-workshop/secrets
exec workshop: install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/secrets [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/gh [ask, within 25s]
say make /var/lib/industry-workshop/gh
exec workshop: install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/gh [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/pull-gh [ask, within 25s]
say make /var/lib/industry-workshop/pull-gh
exec workshop: install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/pull-gh [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/tmp [ask, within 25s]
say make /var/lib/industry-workshop/tmp
exec workshop: install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/tmp [stream, within 1800s, limit 1710s]
exec workshop: id -u workshop-relay [ask, within 25s]
say make the relay's user
exec workshop: useradd --system --user-group --no-create-home --shell /usr/sbin/nologin workshop-relay [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-relay [ask, within 25s]
say make /var/lib/industry-workshop-relay
exec workshop: install -d -m 0700 -o workshop-relay -g workshop-relay /var/lib/industry-workshop-relay [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.ssh [ask, within 25s]
say make /home/millwright/.ssh
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.ssh [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.config [ask, within 25s]
say make /home/millwright/.config
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.config [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.config/millwright [ask, within 25s]
say make /home/millwright/.config/millwright
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi [ask, within 25s]
say make /home/millwright/.pi
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.pi [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi/agent [ask, within 25s]
say make /home/millwright/.pi/agent
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.pi/agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi/agent/skills [ask, within 25s]
say make /home/millwright/.pi/agent/skills
exec workshop: install -d -m 0755 -o millwright -g millwright /home/millwright/.pi/agent/skills [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v git && command -v gh && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip && command -v tesseract [ask, within 25s]
say refresh the package index
exec workshop: apt-get update -q [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v git && command -v gh && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip && command -v tesseract [ask, within 25s]
say install the tools
exec workshop with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends git gh jq sqlite3 openssh-client ca-certificates curl xz-utils unzip tesseract-ocr [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(node --version)" = v26.13.1 [ask, within 25s]
say install node 26.13.1
exec workshop: sh -c curl -fsSL --proto =https -o /tmp/node.tar.xz https://nodejs.example/node-v1-linux-x64.tar.xz && echo 'aa11  /tmp/node.tar.xz' | sha256sum -c --quiet && tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner --anchored --no-wildcards --exclude=node-v1-linux-x64/CHANGELOG.md --exclude=node-v1-linux-x64/README.md --exclude=node-v1-linux-x64/LICENSE && rm -f /tmp/node.tar.xz && test "$(node --version)" = v26.13.1 [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(bun --version)" = 1.4.5 [ask, within 25s]
say install bun 1.4.5
exec workshop: sh -c curl -fsSL --proto =https -o /tmp/bun.zip https://bun.example/bun-linux-x64.zip && echo 'bb22  /tmp/bun.zip' | sha256sum -c --quiet && rm -rf /tmp/bun && unzip -q -j /tmp/bun.zip '*/bun' -d /tmp/bun && install -m 0755 /tmp/bun/bun /usr/local/bin/bun && rm -rf /tmp/bun /tmp/bun.zip && test "$(bun --version)" = 1.4.5 [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(pi --version)" = 1.5.2 [ask, within 25s]
say install pi 1.5.2
exec workshop: npm install -g --ignore-scripts @earendil-works/pi-coding-agent@1.5.2 [stream, within 1800s, limit 1710s]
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
exec workshop as millwright in /home/millwright/pi-rukas with HOME=/home/millwright with USER=millwright: sh -c ./install.sh && git rev-parse HEAD > /home/millwright/pi-rukas/.industry-installed [stream, within 1800s, limit 1710s]
exec workshop: test -s /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY [ask, within 25s]
say make the gate's key pair
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: ssh-keygen -q -t ed25519 -N  -C industry-workshop-gate -f /var/lib/industry-workshop/secrets/INDUSTRY_WORKSHOP_GATE_KEY [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn the_settings_are_cloned_by_these_steps() {
    pin(
        "workshop-clone",
        &with_workshop(|c| {
            Pins::there(
                Service::Workshop,
                &workshop::clone_steps(c, "a-token").unwrap(),
            )
        }),
        r##"say write /var/lib/industry-workshop/pull-gh/config.yml
put workshop:/var/lib/industry-workshop/pull-gh/config.yml millwright:millwright 0600 <<< "version: \"1\"\n"
say write /var/lib/industry-workshop/pull-gh/hosts.yml
put workshop:/var/lib/industry-workshop/pull-gh/hosts.yml millwright:millwright 0600 <<< "github.com:\n    oauth_token: a-token\n    git_protocol: https\n"
exec workshop: test -d /var/lib/industry-workshop/settings/.git [ask, within 25s]
say clone the settings
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright with GH_CONFIG_DIR=/var/lib/industry-workshop/pull-gh: git clone --quiet --config credential.helper=!gh auth git-credential --config remote.origin.pushurl=read-only https://github.com/example-org/industry-settings.git /var/lib/industry-workshop/settings [stream, within 1800s, limit 1710s]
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
                &workshop::workshop_steps(c, &found()).unwrap(),
            )
        }),
        r##"say the gate's sudoers rule, beside the one in use
host input: sh -c $PUT_SH put /etc/sudoers.d/.industry-gate.new root:root 0440 <<< "# Written by industry workshop create: the workshop's gate key logs in as\n# industry-gate, which may run the gate as industry and nothing else.\nDefaults:industry-gate env_keep = \"SSH_ORIGINAL_COMMAND\"\nindustry-gate ALL = (industry) NOPASSWD: /opt/industry/bin/industry millwright-gate\n"
say check the gate's sudoers rule
host run: visudo -cf /etc/sudoers.d/.industry-gate.new
say put the gate's sudoers rule in place
host run: mv -f /etc/sudoers.d/.industry-gate.new /etc/sudoers.d/industry-gate
host ask: test -d /home/industry-gate/.ssh
say make the gate user's .ssh
host run: install -d -m 0755 -o root -g root /home/industry-gate/.ssh
say let the gate's key run the gate, and nothing else
host input: sh -c $PUT_SH put /home/industry-gate/.ssh/authorized_keys root:root 0644 <<< "restrict,command=\"sudo -n -u industry /opt/industry/bin/industry millwright-gate\" ssh-ed25519 AAAAgate industry-workshop-gate\n"
say take the gate's key off the industry user
host run: sed -i -e / industry-workshop-gate[[:space:]]*$/d /home/industry/.ssh/authorized_keys
say write /var/lib/industry-workshop/secrets/A_TOKEN
put workshop:/var/lib/industry-workshop/secrets/A_TOKEN millwright:millwright 0600 <<< "a-secret\n"
say write /var/lib/industry-workshop-relay/gateway-key
put workshop:/var/lib/industry-workshop-relay/gateway-key workshop-relay:workshop-relay 0600 <<< "gw-secret\n"
say take the gateway key out of workshop's secrets
exec workshop: rm -f -- /var/lib/industry-workshop/secrets/INDUSTRY_GATEWAY_KEY_MILLWRIGHT [stream, within 1800s, limit 1710s]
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
say clear the skill old-skill of before
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/old-skill [stream, within 1800s, limit 1710s]
say clear the skill millwright
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright [stream, within 1800s, limit 1710s]
say push the skill millwright
push tree /opt/industry/skills/millwright workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright [stream, within 1800s, limit 1710s]
say clear the skill millwright-audit
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright-audit [stream, within 1800s, limit 1710s]
say push the skill millwright-audit
push tree /opt/industry/skills/millwright-audit workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright-audit to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-audit [stream, within 1800s, limit 1710s]
say clear the skill millwright-brainstorm
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright-brainstorm [stream, within 1800s, limit 1710s]
say push the skill millwright-brainstorm
push tree /opt/industry/skills/millwright-brainstorm workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright-brainstorm to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-brainstorm [stream, within 1800s, limit 1710s]
say clear the skill millwright-diagnose
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright-diagnose [stream, within 1800s, limit 1710s]
say push the skill millwright-diagnose
push tree /opt/industry/skills/millwright-diagnose workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright-diagnose to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-diagnose [stream, within 1800s, limit 1710s]
say clear the skill millwright-disk
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright-disk [stream, within 1800s, limit 1710s]
say push the skill millwright-disk
push tree /opt/industry/skills/millwright-disk workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright-disk to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-disk [stream, within 1800s, limit 1710s]
say clear the skill millwright-improve
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright-improve [stream, within 1800s, limit 1710s]
say push the skill millwright-improve
push tree /opt/industry/skills/millwright-improve workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright-improve to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-improve [stream, within 1800s, limit 1710s]
say clear the skill millwright-remanufacture
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright-remanufacture [stream, within 1800s, limit 1710s]
say push the skill millwright-remanufacture
push tree /opt/industry/skills/millwright-remanufacture workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright-remanufacture to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-remanufacture [stream, within 1800s, limit 1710s]
say clear the skill millwright-shape
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright-shape [stream, within 1800s, limit 1710s]
say push the skill millwright-shape
push tree /opt/industry/skills/millwright-shape workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright-shape to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-shape [stream, within 1800s, limit 1710s]
say clear the skill millwright-triage
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/millwright-triage [stream, within 1800s, limit 1710s]
say push the skill millwright-triage
push tree /opt/industry/skills/millwright-triage workshop:/home/millwright/.pi/agent/skills/
say give the skill millwright-triage to millwright
exec workshop: chown -R millwright:millwright /home/millwright/.pi/agent/skills/millwright-triage [stream, within 1800s, limit 1710s]
say clear the skill their-skill
exec workshop: rm -rf -- /home/millwright/.pi/agent/skills/their-skill [stream, within 1800s, limit 1710s]
say push the skill their-skill
push tree /opt/industry/skills/their-skill workshop:/home/millwright/.pi/agent/skills/
say keep the skill their-skill root's
exec workshop: chown -R root:root /home/millwright/.pi/agent/skills/their-skill [stream, within 1800s, limit 1710s]
say keep the skill their-skill read only
exec workshop: chmod -R a-w /home/millwright/.pi/agent/skills/their-skill [stream, within 1800s, limit 1710s]
say clear the skills commit
exec workshop: rm -f -- /home/millwright/.pi/agent/skills/COMMIT [stream, within 1800s, limit 1710s]
say clear the skills repositories
exec workshop: rm -f -- /home/millwright/.pi/agent/skills/REPOS [stream, within 1800s, limit 1710s]
say write /etc/systemd/system/industry-workshop.service
put workshop:/etc/systemd/system/industry-workshop.service root:root 0644 <<< "[Service]\n"
say systemd: read the units
exec workshop: systemctl daemon-reload [stream, within 1800s, limit 1710s]
say pull the settings every five minutes
exec workshop: systemctl enable --now industry-workshop-pull.timer [stream, within 1800s, limit 1710s]
say bring the settings clone up to date
exec workshop: sh -c systemctl start industry-workshop-pull.service || true [stream, within 1800s, limit 1710s]
say start the relay at boot
exec workshop: systemctl enable industry-workshop-relay.service [stream, within 1800s, limit 1710s]
say start the relay with what was written
exec workshop: systemctl restart industry-workshop-relay.service [stream, within 1800s, limit 1710s]
say start the workshop at boot
exec workshop: systemctl enable industry-workshop.service [stream, within 1800s, limit 1710s]
say start the workshop with what was written
exec workshop: systemctl restart industry-workshop.service [stream, within 1800s, limit 1710s]
say take away what 1.x's patrol left in the container
exec workshop: sh -c rm -rf -- /etc/sudoers.d/industry-patrol /etc/sudoers.d/.industry-patrol.new /usr/local/bin/industry-patrol /var/lib/industry-patrol /var/lib/industry-workshop/patrol-gh /var/lib/patrol-scan && if id -u patrol-scan >/dev/null 2>&1; then userdel patrol-scan; fi && if getent group patrol-scan >/dev/null; then groupdel patrol-scan; fi [stream, within 1800s, limit 1710s]
say write /var/lib/industry-workshop/applied
put workshop:/var/lib/industry-workshop/applied root:root 0600 <<< "d1\n"
"##,
    );
}

#[test]
fn the_wizard_container_made_by_hand_is_kept_by_these_steps() {
    let steps = wizard::container_steps(IMAGE, address()).unwrap();
    pin(
        "wizard-by-hand",
        &Pins::there(Service::Wizard, &steps),
        r##"launch wizard images:ubuntu/24.04 cpus=1 memory=1024MiB isolated at 192.0.2.5 filtered apparmor "signal (send) peer=**,\nptrace (read) peer=**," Service
say make the container wizard: already done
exec wizard: true [ask, within 25s]
say start it
start wizard
say wait for systemd
wait for wizard to boot [within 300s]
nic wizard
say give the container its own network device
set nic wizard isolated
nic wizard
say isolate it from the factories: already done
nic wizard
say fix its address on the bridge
set nic wizard isolated at 192.0.2.5 filtered
say wait for the boot to end
exec wizard: timeout 180 sh -c until s="$(systemctl is-system-running 2>/dev/null)"; [ "$s" = running ] || [ "$s" = degraded ]; do sleep 1; done [stream, within 1800s, limit 1710s]
exec wizard: sh -c command -v git [ask, within 25s]
say refresh the package index
exec wizard: apt-get update -q [stream, within 1800s, limit 1710s]
exec wizard: sh -c command -v git [ask, within 25s]
say install git
exec wizard with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends git ca-certificates [stream, within 1800s, limit 1710s]
say leave no setuid file in the container
exec wizard: find / -xdev -type f -perm /6000 -exec chmod ug-s {} + [stream, within 1800s, limit 1710s]
exec wizard: id -u wizard [ask, within 25s]
say make the wizard's user
exec wizard: useradd --system --home-dir /var/lib/industry-wizard --no-create-home --shell /usr/sbin/nologin wizard [stream, within 1800s, limit 1710s]
exec wizard: test -d /var/lib/industry-wizard [ask, within 25s]
say make /var/lib/industry-wizard
exec wizard: install -d -m 0750 -o wizard -g wizard /var/lib/industry-wizard [stream, within 1800s, limit 1710s]
exec wizard: test -d /etc/industry-wizard [ask, within 25s]
say make /etc/industry-wizard
exec wizard: install -d -m 0750 -o root -g wizard /etc/industry-wizard [stream, within 1800s, limit 1710s]
exec wizard: test -d /etc/industry-wizard/secrets [ask, within 25s]
say make /etc/industry-wizard/secrets
exec wizard: install -d -m 0750 -o root -g wizard /etc/industry-wizard/secrets [stream, within 1800s, limit 1710s]
"##,
    );
}

#[test]
fn obeya_container_made_by_hand_is_kept_by_these_steps() {
    let steps = obeya::container_steps(IMAGE, address()).unwrap();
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
exec obeya: sh -c test -s /etc/ssl/certs/ca-certificates.crt && dpkg-query -W libstdc++6 >/dev/null 2>&1 [ask, within 25s]
say refresh the package index
exec obeya: apt-get update -q [stream, within 1800s, limit 1710s]
exec obeya: sh -c test -s /etc/ssl/certs/ca-certificates.crt && dpkg-query -W libstdc++6 >/dev/null 2>&1 [ask, within 25s]
say install the trusted roots and vipune's C++ runtime
exec obeya with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends ca-certificates libstdc++6 [stream, within 1800s, limit 1710s]
say leave no setuid file in the container
exec obeya: find / -xdev -type f -perm /6000 -exec chmod ug-s {} + [stream, within 1800s, limit 1710s]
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
exec workshop: id -u millwright [ask, within 25s]
say make the workshop's user
exec workshop: useradd --create-home --shell /bin/bash millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop [ask, within 25s]
say make /var/lib/industry-workshop
exec workshop: install -d -m 0750 -o millwright -g millwright /var/lib/industry-workshop [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/secrets [ask, within 25s]
say make /var/lib/industry-workshop/secrets
exec workshop: install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/secrets [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/gh [ask, within 25s]
say make /var/lib/industry-workshop/gh
exec workshop: install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/gh [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/pull-gh [ask, within 25s]
say make /var/lib/industry-workshop/pull-gh
exec workshop: install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/pull-gh [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop/tmp [ask, within 25s]
say make /var/lib/industry-workshop/tmp
exec workshop: install -d -m 0700 -o millwright -g millwright /var/lib/industry-workshop/tmp [stream, within 1800s, limit 1710s]
exec workshop: id -u workshop-relay [ask, within 25s]
say make the relay's user
exec workshop: useradd --system --user-group --no-create-home --shell /usr/sbin/nologin workshop-relay [stream, within 1800s, limit 1710s]
exec workshop: test -d /var/lib/industry-workshop-relay [ask, within 25s]
say make /var/lib/industry-workshop-relay
exec workshop: install -d -m 0700 -o workshop-relay -g workshop-relay /var/lib/industry-workshop-relay [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.ssh [ask, within 25s]
say make /home/millwright/.ssh
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.ssh [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.config [ask, within 25s]
say make /home/millwright/.config
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.config [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.config/millwright [ask, within 25s]
say make /home/millwright/.config/millwright
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.config/millwright [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi [ask, within 25s]
say make /home/millwright/.pi
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.pi [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi/agent [ask, within 25s]
say make /home/millwright/.pi/agent
exec workshop: install -d -m 0700 -o millwright -g millwright /home/millwright/.pi/agent [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/.pi/agent/skills [ask, within 25s]
say make /home/millwright/.pi/agent/skills
exec workshop: install -d -m 0755 -o millwright -g millwright /home/millwright/.pi/agent/skills [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v git && command -v gh && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip && command -v tesseract [ask, within 25s]
say refresh the package index
exec workshop: apt-get update -q [stream, within 1800s, limit 1710s]
exec workshop: sh -c command -v git && command -v gh && command -v jq && command -v sqlite3 && command -v ssh && command -v curl && command -v xz && command -v unzip && command -v tesseract [ask, within 25s]
say install the tools
exec workshop with DEBIAN_FRONTEND=noninteractive: apt-get install -y -q --no-install-recommends git gh jq sqlite3 openssh-client ca-certificates curl xz-utils unzip tesseract-ocr [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(node --version)" = v26.13.1 [ask, within 25s]
say install node 26.13.1
exec workshop: sh -c curl -fsSL --proto =https -o /tmp/node.tar.xz https://nodejs.example/node-v1-linux-x64.tar.xz && echo 'aa11  /tmp/node.tar.xz' | sha256sum -c --quiet && tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner --anchored --no-wildcards --exclude=node-v1-linux-x64/CHANGELOG.md --exclude=node-v1-linux-x64/README.md --exclude=node-v1-linux-x64/LICENSE && rm -f /tmp/node.tar.xz && test "$(node --version)" = v26.13.1 [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(bun --version)" = 1.4.5 [ask, within 25s]
say install bun 1.4.5
exec workshop: sh -c curl -fsSL --proto =https -o /tmp/bun.zip https://bun.example/bun-linux-x64.zip && echo 'bb22  /tmp/bun.zip' | sha256sum -c --quiet && rm -rf /tmp/bun && unzip -q -j /tmp/bun.zip '*/bun' -d /tmp/bun && install -m 0755 /tmp/bun/bun /usr/local/bin/bun && rm -rf /tmp/bun /tmp/bun.zip && test "$(bun --version)" = 1.4.5 [stream, within 1800s, limit 1710s]
exec workshop: sh -c test "$(pi --version)" = 1.5.2 [ask, within 25s]
say install pi 1.5.2
exec workshop: npm install -g --ignore-scripts @earendil-works/pi-coding-agent@1.5.2 [stream, within 1800s, limit 1710s]
exec workshop: test -d /home/millwright/pi-rukas/.git [ask, within 25s]
say clone pi-rukas
exec workshop as millwright in /home/millwright with HOME=/home/millwright with USER=millwright: git clone --quiet https://github.com/trail-openers/pi-rukas.git /home/millwright/pi-rukas [stream, within 1800s, limit 1710s]
"##,
    );
}
