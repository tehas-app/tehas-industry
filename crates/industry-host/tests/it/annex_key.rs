//! The key between the workshop and Obeya in industry's secrets: made anew
//! where it stands, on real files, and what `init` and `doctor` say of it.

use std::io::{self, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;

use industry_host::creds;
use provision::create::Runner;
use provision::layout::{Answers, Layout};
use provision::{FakeMachines, GuestPath, Output, Presence, Service, Target};
use settings::envfile::value_of;

use crate::common::Host;

const KEY: &str = "INDUSTRY_ANNEX_OBEYA_KEY";
const OLD: &str = "old-key-0123456789abcdef0123456789abcdef";
const OWN: &str = "own-key-0123456789abcdef0123456789abcdef";
const LAYERS: [&str; 2] = ["industry.env", "millwright.env"];

/// A host whose files are files. Its `systemd-creds` writes as systemd's does,
/// over a file with rights of its own, and the layer's name goes with the text.
/// One program may fail, from its `after`th call on.
#[derive(Default)]
struct Files {
    machines: FakeMachines,
    fails: Option<(&'static str, usize)>,
    lines: std::cell::RefCell<Vec<String>>,
}

impl Files {
    fn done(status: i32, stdout: Vec<u8>) -> io::Result<Output> {
        Ok(Output {
            status: Some(status),
            stdout,
            stderr: match status {
                0 => String::new(),
                _ => "No space left on device".to_owned(),
            },
            stderr_bytes: 0,
        })
    }

    fn is_to_fail(&self, line: &str) -> bool {
        let mut lines = self.lines.borrow_mut();
        lines.push(line.to_owned());
        self.fails.is_some_and(|(starts, after)| {
            line.starts_with(starts)
                && lines.iter().filter(|l| l.starts_with(starts)).count() > after
        })
    }
}

impl Runner for Files {
    fn machines(&self) -> impl provision::Machines + '_ {
        &self.machines
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.machines
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let fails = self.is_to_fail(&format!("{program} {}", args.join(" ")));
        match program {
            _ if fails => Files::done(1, Vec::new()),
            "systemd-creds" => {
                let at = args.iter().find(|a| a.starts_with('/')).unwrap();
                let layer = Path::new(at).file_name().unwrap().to_str().unwrap();
                let text = std::fs::read_to_string(at)?;
                let text = text.strip_prefix(&format!("{layer}:")).expect("its name");
                Files::done(0, text.as_bytes().to_vec())
            }
            "test" | "chown" | "chmod" | "sync" | "mv" | "rm" => {
                let out = Command::new(program).args(args).output()?;
                Files::done(out.status.code().unwrap(), out.stdout)
            }
            _ => panic!("nothing else is run: {program} {args:?}"),
        }
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let fails = self.is_to_fail(&format!("{program} {}", args.join(" ")));
        assert_eq!((program, args[0].as_str()), ("systemd-creds", "encrypt"));
        let layer = args[1].strip_prefix("--name=").unwrap();
        let mut file = std::fs::File::create(&args[3])?;
        file.set_permissions(std::fs::Permissions::from_mode(0o644))?;
        write!(file, "{layer}:")?;
        if fails {
            return Files::done(1, Vec::new());
        }
        file.write_all(stdin)?;
        Files::done(0, Vec::new())
    }
}

/// The two layers' texts, None for one that is not there.
fn host_with(texts: [Option<String>; 2]) -> (testing::TestDir, Layout) {
    let root = testing::TestDir::new("industry-annex-key");
    let l = Layout::under(&root);
    let answers = Answers {
        settings_url: "https://git.example.org/acme/settings".to_owned(),
        settings_dir: None,
        names: Some("example".to_owned()),
    };
    provision::layout::save(&l, &answers).unwrap();
    std::fs::create_dir_all(l.credstore()).unwrap();
    for (layer, text) in LAYERS.into_iter().zip(texts) {
        let Some(text) = text else { continue };
        let at = l.credstore().join(layer);
        std::fs::write(&at, format!("{layer}:{text}")).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    (root, l)
}

fn renew(r: &Files, l: &Layout) -> (Result<(), String>, Vec<String>) {
    let folder = Path::new("/run/credentials/of-the-unit");
    let mut said = Vec::new();
    let renews = creds::renews(r, l, folder, Some(folder)).unwrap();
    let done = renews.expect("it can write them")(KEY, &mut |l| said.push(l.to_owned()));
    (done, said)
}

/// Every file of the credstore, with its rights.
fn store(l: &Layout) -> Vec<(String, u32, String)> {
    let mut all: Vec<_> = std::fs::read_dir(l.credstore())
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let mode = e.metadata().unwrap().permissions().mode() & 0o7777;
            let name = e.file_name().into_string().unwrap();
            (name, mode, std::fs::read_to_string(e.path()).unwrap())
        })
        .collect();
    all.sort();
    all
}

fn shared(key: &str) -> String {
    format!("INDUSTRY_GITHUB_APP_KEY=app\n{key}INDUSTRY_MODEL_TOKEN_MAIN='a b'\n")
}

/// The three ways a host has the key: in the shared layer, in millwright's, and
/// in both, where millwright's counts. It is new wherever it stood, one key for
/// both, and in no other place; every other secret, and the rights of the file,
/// are as before, no copy is left of it, and no unit starts again.
#[test]
fn the_key_is_new_in_each_layer_that_has_it_and_nothing_else_is() {
    let line = |key: &str| format!("{KEY}={key}\n");
    for (ours, own) in [
        (Some(shared(&line(OLD))), None),
        (Some(shared(&line(OLD))), Some("MW_OTHER=1\n".to_owned())),
        (Some(shared("")), Some(format!("MW_OTHER=1\n{}", line(OWN)))),
        (
            Some(shared(&line(OLD))),
            Some(format!("{}MW_OTHER=1\n", line(OWN))),
        ),
        (None, Some(line(OWN))),
    ] {
        let (_root, l) = host_with([ours, own]);
        let before = store(&l);
        let r = Files::default();
        let (done, said) = renew(&r, &l);
        done.unwrap();
        let after = store(&l);
        let folder = Path::new("/run/credentials/of-the-unit");
        let now = creds::keys_now(&r, &l, Path::new("/"), folder, Some(folder)).unwrap();
        let key = value_of(&now, KEY).unwrap();
        assert!(key.len() >= settings::GATEWAY_KEY_MIN && key != OLD && key != OWN);
        let expected: Vec<_> = before
            .iter()
            .map(|(name, mode, text)| {
                (
                    name.clone(),
                    *mode,
                    text.replace(OLD, &key).replace(OWN, &key),
                )
            })
            .collect();
        assert!(after == expected, "another secret, file or right changed");
        let lines = r.lines.borrow();
        for line in said.iter().chain(lines.iter()) {
            let told = [OLD, OWN, &key].iter().any(|k| line.contains(k));
            assert!(!told, "a key is told: {line}");
        }
        assert!(said.iter().all(|l| l.contains(KEY)), "{said:?}");
    }
}

/// A disk that is full, or any step that fails: that layer is as it was and
/// nothing is left beside it, and as the one that counts comes last, so is the
/// key that counts.
#[test]
fn a_key_that_cannot_be_written_leaves_the_one_that_counts() {
    let text = |key: &str| Some(format!("A=1\n{KEY}={key}\n"));
    for starts in ["systemd-creds encrypt", "chown", "chmod", "sync", "mv"] {
        for after in [0, 1] {
            let (_root, l) = host_with([text(OLD), text(OWN)]);
            let before = store(&l);
            let r = Files {
                fails: Some((starts, after)),
                ..Files::default()
            };
            let what = format!("{starts}, after {after}");
            let (done, _) = renew(&r, &l);
            let why = done.expect_err(&what);
            let layer = LAYERS[after];
            assert!(why.contains(KEY) && why.contains(layer), "{what}: {why}");
            assert!(why.contains("No space left"), "{what}: {why}");
            assert!(!why.contains(OLD) && !why.contains(OWN), "{what}");
            let now = store(&l);
            assert_eq!(now.len(), 2, "{what}: a file is left");
            assert!(now[1] == before[1], "{what}: the one that counts");
            assert_eq!(now[0] == before[0], after == 0, "{what}");
        }
    }
}

/// A run that reads its secrets in another folder than its unit's cannot write
/// there what it reads, and neither can one on a host that no `init` set up.
#[test]
fn a_run_with_secrets_of_its_own_makes_no_key() {
    let (_root, l) = host_with([Some(shared("")), None]);
    let r = Files::default();
    let (unit, other) = (Path::new("/run/credentials/a"), Path::new("/home/a"));
    assert!(creds::renews(&r, &l, unit, Some(unit)).unwrap().is_some());
    assert!(creds::renews(&r, &l, other, Some(unit)).unwrap().is_none());
    assert!(creds::renews(&r, &l, other, None).unwrap().is_none());
    std::fs::remove_file(l.answers()).unwrap();
    assert!(creds::renews(&r, &l, unit, Some(unit)).unwrap().is_none());
}

/// The key is made anew in its turn: while another change of the secrets is at
/// work it waits, and past the minute it changes nothing. It takes away what a
/// killed write left beside the layer, and no file of a person's.
#[test]
fn the_key_waits_for_a_change_at_work_and_clears_what_a_killed_one_left() {
    let (_root, l) = host_with([Some(format!("{KEY}={OLD}\n")), None]);
    let person = l.credstore().join("industry.env.new");
    std::fs::write(&person, "a person's").unwrap();
    std::fs::write(l.credstore().join("industry.env.new-0123"), "left").unwrap();
    let at = l
        .names_lock()
        .with_file_name("industry-secrets-industry.env.lock");
    let lock = files::Lock::new();
    let held = lock.take_as(&at, "industry").unwrap();
    let before = store(&l);
    let ((done, said), _) = files::paused(|| renew(&Files::default(), &l));
    let why = done.expect_err("another change is at work");
    assert!(
        why.contains("waited 60 seconds") && why.contains(KEY),
        "{why}"
    );
    assert!(said.iter().any(|m| m.contains("waiting for")), "{said:?}");
    assert!(store(&l) == before);
    drop(held);
    renew(&Files::default(), &l).0.unwrap();
    let now: Vec<String> = store(&l).into_iter().map(|(n, _, _)| n).collect();
    assert_eq!(now, ["industry.env", "industry.env.new"]);
    assert_eq!(std::fs::read_to_string(person).unwrap(), "a person's");
}

const MARK: &str = "# Obeya's key: made anew by 2.3.\n";

/// Caddy's word file as the last write of it left it, put where it belongs: the
/// fake host writes no file.
fn written(h: &Host, l: &Layout) -> String {
    let caddy = l.root.join("etc/caddy");
    std::fs::create_dir_all(&caddy).unwrap();
    for (line, text) in h.inputs.borrow().iter() {
        for name in ["Caddyfile", "industry-workshop.word"] {
            let at = caddy.join(name);
            if line.split(' ').any(|w| Path::new(w) == at) {
                std::fs::write(at, text).unwrap();
            }
        }
    }
    std::fs::read_to_string(caddy.join("industry-workshop.word")).unwrap()
}

/// `init` on a host whose Caddy runs already with its files of now: a key that
/// it makes there is the first, so the mark comes with it. It does not where the key
/// was there before, where the workshop has a copy of one, or where no record
/// says what Caddy started with.
#[test]
fn a_first_key_beside_a_caddy_of_now_is_on_record_at_once() {
    for (what, marked) in [
        ("a new key", true),
        ("a key of before", false),
        ("a key in millwright's layer", false),
        ("a copy in the workshop", false),
        ("a workshop that does not say", false),
        ("a Caddy that is not on record", false),
    ] {
        let (_root, l) = crate::host_settings::host();
        crate::host_settings::obeya_in_2_1_names(&l);
        let mut a = crate::host_settings::answers();
        a.names = Some("tehas".to_owned());
        provision::layout::save(&l, &a).unwrap();
        // Caddy started with the names of now, before there was an Obeya.
        let first = Host::default();
        first.answer("test -x", 0, "");
        let bridge = (std::net::Ipv4Addr::new(192, 0, 2, 1), 24);
        let sites = settings::view::Sites {
            chat: Some(settings::view::WorkshopNames {
                port: 8490,
                factories: vec!["acme-web".into()],
                host_sites: false,
            }),
            ..Default::default()
        };
        let quiet = &mut |_: &str| {};
        service_containers::names::apply(&first, &l, "tehas", bridge, &sites, quiet).unwrap();
        assert!(!written(&first, &l).contains(MARK));

        let h = Host::default();
        let ours = "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_MODEL_TOKEN_MAIN=b\n";
        let key = format!("{KEY}={OLD}\n");
        let (mut shared, mut own) = (ours.to_owned(), String::new());
        let workshop = Target::Service(Service::Workshop);
        match what {
            "a key of before" => shared.push_str(&key),
            "a key in millwright's layer" => own = key,
            "a copy in the workshop" => {
                let at = format!("{}/{KEY}", service_containers::workshop::SECRETS);
                h.port().machine(&workshop, Presence::Running);
                h.port().file(
                    &workshop,
                    &GuestPath::new(&at).unwrap(),
                    format!("{OLD}\n").as_bytes(),
                );
            }
            "a workshop that does not say" => {
                h.port().machine(&workshop, Presence::Stopped);
            }
            "a Caddy that is not on record" => std::fs::remove_file(l.caddy_started()).unwrap(),
            _ => {}
        }
        h.answer("systemd-creds decrypt", 0, &shared);
        h.answer_containing("millwright.env -", 0, &own);
        let mut said = Vec::new();
        crate::host_settings::init(&h, &l, &a, &mut |m| said.push(m.to_owned()));
        assert_eq!(written(&h, &l).contains(MARK), marked, "{what}: {said:#?}");
        assert!(!h.calls.borrow().iter().any(|c| c.contains("restart caddy")));
        assert!(!said.iter().any(|m| m.contains(OLD)), "{what}");
    }
}
