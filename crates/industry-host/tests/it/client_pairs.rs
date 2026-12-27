//! `/etc/industry/upstream/<factory>/` is the operator's: the guide has
//! them keep a factory's client certificate and key there. These laws run
//! the pull's own steps with openssl at work and throwaway keys made here,
//! and hold every byte of that folder (tehas-app/tehas-industry#3271).

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use provision::Output;
use provision::create::Runner;
use provision::layout::Layout;
use settings::Settings;

use crate::common;

/// The host with a shell that works: `sh` runs, for openssl, and every
/// other program is the fake's to answer.
struct Shell(common::Host);

impl Runner for Shell {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        self.0.machine_host()
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        self.0.machines()
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        if program != "sh" {
            return self.0.ask(program, args);
        }
        // No group of industry's is on a host that runs the laws.
        let args = args.iter().map(|a| a.replace("chgrp industry", "test -f"));
        let ran = Command::new("sh").args(args).output()?;
        Ok(Output {
            status: ran.status.code(),
            stderr: String::from_utf8_lossy(&ran.stderr).into_owned(),
            stdout: ran.stdout,
            stderr_bytes: 0,
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.0.run(program, args)
    }
}

/// A host whose settings have the factories acme-web and acme-api, both at
/// a tag of 2.2, and nothing of industry's made yet.
struct World {
    _d: testing::TestDir,
    l: Layout,
    s: Settings,
    h: Shell,
}

impl World {
    fn new(what: &str) -> World {
        let d = testing::TestDir::new(what);
        let l = Layout::under(&d);
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        let mut s = settings::load(&example).unwrap_or_else(|e| panic!("the example: {e}"));
        let web = s.factories.get_mut("acme-web").unwrap();
        web.tag = "v2.2.0".to_owned();
        let mut api = web.clone();
        api.name = "acme-api".to_owned();
        api.repo = "acme/api".to_owned();
        s.factories.insert("acme-api".to_owned(), api);
        let h = Shell(common::Host::default());
        h.0.answer("id tehas-ad-", 1, "");
        World { _d: d, l, s, h }
    }

    fn web(&mut self) -> &mut settings::Factory {
        self.s.factories.get_mut("acme-web").unwrap()
    }

    /// The operator's folder of acme-web, as the guide has it.
    fn folder(&self) -> PathBuf {
        self.l.root.join("etc/industry/upstream/acme-web")
    }

    /// What the pull does with the settings as they are now, and what it
    /// said.
    fn pull(&self) -> Result<Vec<String>, String> {
        let mut said = Vec::new();
        let named = settings::view::Named {
            settings: "acme/settings",
            backlog: None,
            code_host: Some("https://github.com/"),
            components: &[],
        };
        let mut hosts = industry_host::adapter::sync(
            &self.h,
            &self.l,
            &self.s,
            &named,
            &common::carried_pin(),
            None,
            &mut |e| said.push(e.to_owned()),
        )?;
        industry_host::adapter::sync_start(&self.h, &mut hosts, &mut |e| said.push(e.to_owned()));
        // As the pull does once the hosts are told.
        let _ = std::fs::remove_file(industry_host::adapter::hosts_stale(&self.l));
        assert_eq!(hosts.failures, Vec::<String>::new());
        Ok(said)
    }

    /// The operator puts a pair of their own in the folder, its
    /// certificate good for `days`. The key's pin.
    fn operator_puts_a_pair(&self, days: u32) -> [u8; 32] {
        let at = self.folder();
        std::fs::create_dir_all(&at).unwrap();
        let made = Command::new("openssl")
            .current_dir(&at)
            .args(["req", "-x509", "-newkey", "ec", "-nodes"])
            .args(["-pkeyopt", "ec_paramgen_curve:P-256"])
            .args(["-days", &days.to_string(), "-subj", "/CN=the operator's"])
            .args(["-keyout", "client.key", "-out", "client.pem"])
            .output()
            .unwrap();
        assert!(made.status.success(), "openssl made no pair");
        let line = provision::cert_pin(&at.join("client.pem").display().to_string());
        let said = Command::new("sh").args(["-c", &line]).output().unwrap();
        let hex = provision::pin_of(&String::from_utf8(said.stdout).unwrap()).unwrap();
        std::array::from_fn(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap())
    }

    /// The rows file as a release that made acme-web a pair left it.
    fn an_older_release_pinned_web(&self) {
        let mut doc = industry_host::adapter::read_rows(&self.l).unwrap().unwrap();
        doc.factories = vec![provision::FactoryPin {
            factory: "acme-web".to_owned(),
            spki: vec!["c".repeat(64)],
        }];
        std::fs::write(
            provision::rows_file(&self.l),
            industry_host::adapter::render_rows(&doc),
        )
        .unwrap();
    }

    /// Each file of the folder with a hash of its bytes, so a red law
    /// prints no key.
    fn files(&self) -> BTreeMap<String, u64> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let Ok(folder) = std::fs::read_dir(self.folder()) else {
            return BTreeMap::new();
        };
        folder
            .map(|e| {
                let e = e.unwrap();
                let mut h = DefaultHasher::new();
                std::fs::read(e.path()).unwrap().hash(&mut h);
                (e.file_name().into_string().unwrap(), h.finish())
            })
            .collect()
    }
}

type Leave = fn(&mut World);

/// How a factory stops being one that industry pins of itself.
const LEAVES: [(&str, Leave); 3] = [
    ("goes below 2.2", |w| w.web().tag = "v2.1.7".to_owned()),
    ("leaves the settings", |w| {
        w.s.factories.remove("acme-web");
    }),
    ("has an app of its own", |w| {
        w.web().app = Some(settings::FactoryAdapter {
            app_id: 7,
            slug: "acme".to_owned(),
        });
    }),
];

/// The settings no longer name the operator's pair, and the pull after it
/// finds the pair where the guide has it. Whatever the factory does next,
/// every file of the folder stays as the operator left it.
#[test]
fn an_operators_files_outlive_every_way_a_factory_leaves() {
    let mut lost = Vec::new();
    for (how, leave) in LEAVES {
        let mut w = World::new("pair-leaves");
        w.operator_puts_a_pair(3650);
        std::fs::write(w.folder().join("client-next.key"), "the next key").unwrap();
        let before = w.files();
        w.pull().unwrap();
        // An older release had the pair for its own.
        w.an_older_release_pinned_web();
        leave(&mut w);
        w.pull().unwrap();
        if w.files() != before {
            lost.push((how, w.files().into_keys().collect::<Vec<_>>()));
        }
    }
    assert_eq!(lost, [], "what is left of the three files");
}

/// A certificate of the operator's with less than four hundred days left
/// is still theirs: no pull makes another in its place.
#[test]
fn an_operators_certificate_is_not_made_again() {
    let w = World::new("pair-short");
    w.operator_puts_a_pair(90);
    let before = w.files();
    w.pull().unwrap();
    assert_eq!(w.files(), before);
}

/// A key alone in the folder is nobody's to finish.
#[test]
fn a_key_that_stands_alone_gets_no_certificate() {
    let w = World::new("pair-key-alone");
    w.operator_puts_a_pair(3650);
    std::fs::remove_file(w.folder().join("client.pem")).unwrap();
    let before = w.files();
    w.pull().unwrap();
    assert_eq!(w.files(), before);
}

/// `adapter_spki` may stay when the pair's two settings go: the pull ends
/// well, and the other factories' rows are written.
#[test]
fn a_pin_left_in_the_settings_holds_no_pull_up() {
    let mut w = World::new("pair-pin-left");
    let pin = w.operator_puts_a_pair(3650);
    w.web().adapter_spki = vec![pin];
    w.pull().unwrap();
    let rows = industry_host::adapter::read_rows(&w.l).unwrap().unwrap();
    assert!(rows.rows.iter().any(|r| r.repository == "acme/api"));
}

/// Industry makes no pair for a factory that names none.
#[test]
fn no_pair_is_made_for_a_factory_that_names_none() {
    let w = World::new("pair-none");
    w.pull().unwrap();
    assert_eq!(w.files(), BTreeMap::new());
    assert!(!w.folder().exists());
    let rows = industry_host::adapter::read_rows(&w.l).unwrap().unwrap();
    assert_eq!(rows.factories, []);
}

/// The rows file names no pair of a factory, also where files stand in the
/// folder.
#[test]
fn the_rows_file_names_no_pair_of_a_factory() {
    let w = World::new("pair-not-in-rows");
    w.operator_puts_a_pair(3650);
    w.pull().unwrap();
    let rows = industry_host::adapter::read_rows(&w.l).unwrap().unwrap();
    assert_eq!(rows.factories, []);
}

/// What a release before this one wrote of a pair leaves the rows file with
/// the first pull, which says so once; the files stay.
#[test]
fn a_pair_an_older_release_pinned_loses_its_pin_and_keeps_its_files() {
    let mut w = World::new("pair-older");
    // On a real host the folder went at a pull with such a tag.
    w.web().tag = "v2.1.7".to_owned();
    w.operator_puts_a_pair(3650);
    let before = w.files();
    w.pull().unwrap();
    w.an_older_release_pinned_web();
    let at = w.folder().display().to_string();
    let about = |said: Vec<String>| said.iter().filter(|e| e.contains(&at)).cloned().collect();
    let said: Vec<String> = about(w.pull().unwrap());
    assert!(
        matches!(&said[..], [e] if e.starts_with("acme-web: ")
            && e.contains("industry does not use the files in")
            && e.contains("leaves them as they are")),
        "{said:?}"
    );
    let doc = industry_host::adapter::read_rows(&w.l).unwrap().unwrap();
    assert_eq!(doc.factories, []);
    assert_eq!(w.files(), before);
    let said: Vec<String> = about(w.pull().unwrap());
    assert_eq!(said, Vec::<String>::new(), "said once");
}

/// What the pull that drops an older release's pin says to do where the
/// factory still uses the gateway: the way onto the app's key, also where
/// the settings name another key. A factory whose pin the settings still
/// name goes on, and one that left the settings has no way to name.
#[test]
fn the_pull_that_drops_a_pin_says_what_a_factory_behind_the_gateway_needs() {
    let said_of = |change: fn(&mut World)| {
        let mut w = World::new("pair-dropped");
        w.pull().unwrap();
        w.an_older_release_pinned_web();
        change(&mut w);
        let at = w.folder().display().to_string();
        let mut said = w.pull().unwrap();
        said.retain(|e| e.contains(&at));
        assert_eq!(said.len(), 1, "{said:?}");
        said.remove(0)
    };
    for change in [(|_| {}) as Leave, |w| {
        w.web().adapter_spki = vec![[7; 32]];
    }] {
        let said = said_of(change);
        for part in [
            "If acme-web still goes through the gateway",
            "the gateway refuses it from now on",
            "sudo industry factory upgrade acme-web",
            "drain it, wait until no cycle runs, run sudo industry factory create acme-web, and undrain it",
        ] {
            assert!(said.contains(part), "no {part:?} in {said}");
        }
    }
    for change in [
        (|w| w.web().adapter_spki = vec![[0xcc; 32]]) as Leave,
        |w| {
            w.s.factories.remove("acme-web");
        },
    ] {
        let said = said_of(change);
        assert!(said.ends_with("leaves them as they are"), "{said}");
    }
}

/// Every pull leaves another rows file, also where nothing changed: the
/// gateway reads the settings' pins again by that.
#[test]
fn every_pull_leaves_another_rows_file() {
    use std::os::unix::fs::MetadataExt;
    let w = World::new("pair-rows-anew");
    let stamp = || {
        let m = std::fs::metadata(provision::rows_file(&w.l)).unwrap();
        (m.mtime(), m.mtime_nsec(), m.ino())
    };
    let text = || std::fs::read_to_string(provision::rows_file(&w.l)).unwrap();
    w.pull().unwrap();
    w.pull().unwrap();
    let (first, said) = (stamp(), text());
    w.pull().unwrap();
    assert_eq!(text(), said);
    assert_ne!(stamp(), first);
}

/// The doctor names the folder of files that no setting names, and says
/// nothing of a pair the settings name or of an empty folder.
#[test]
fn the_doctor_names_the_files_that_no_setting_names() {
    let mut w = World::new("pair-doctor");
    let about = |w: &World| -> Vec<String> {
        let mut said = Vec::new();
        let _ = industry_host::doctor(&w.h.0, &w.l, &w.s, &mut |e| said.push(e.to_owned()));
        said.retain(|e| e.contains("never removes them"));
        said
    };
    std::fs::create_dir_all(w.folder()).unwrap();
    assert_eq!(about(&w), Vec::<String>::new(), "an empty folder");
    w.operator_puts_a_pair(3650);
    let said = about(&w);
    let at = w.folder().display().to_string();
    assert!(
        matches!(&said[..], [e] if e.starts_with("acme-web: ") && e.contains(&at)),
        "{said:?}"
    );
    let cert = w.folder().join("client.pem");
    w.web().adapter_client_cert = Some(cert);
    assert_eq!(about(&w), Vec::<String>::new(), "a pair the settings name");
}

/// A pull gives the folder of the rows file the mode that init makes it
/// with, whichever way it came to have another, and says so once. No file in
/// it is touched.
#[test]
fn a_pull_sets_the_rows_folder_back_and_no_file_in_it() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new("pair-rows-folder");
    let folder = w.l.root.join("etc/industry/adapter");
    let mode = |at: &Path| std::fs::metadata(at).unwrap().permissions().mode() & 0o7777;
    let set = |at: &Path, to: u32| {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(to)).unwrap();
    };
    w.pull().unwrap();
    assert_eq!(mode(&folder), provision::ROWS_FOLDER.1);
    let key = folder.join("operators.key");
    std::fs::write(&key, "no key").unwrap();
    set(&key, 0o600);
    for other in [0o700, 0o777, 0o1755] {
        set(&folder, other);
        let said = w.pull().unwrap();
        let of_it = |e: &&String| e.contains("owner and mode set back");
        assert_eq!(said.iter().filter(of_it).count(), 1, "{said:?}");
        assert_eq!(mode(&folder), 0o755, "from {other:o}");
        assert_eq!(mode(&key), 0o600);
        assert!(!w.pull().unwrap().iter().any(|e| of_it(&e)), "once");
    }
}

/// Where the folder is a link, what it names keeps its mode, the pull goes
/// on and says that the folder is a link.
#[test]
fn a_pull_changes_no_mode_through_a_link() {
    use std::os::unix::fs::PermissionsExt;
    let w = World::new("pair-rows-link");
    let elsewhere = w.l.root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let mode = || std::fs::metadata(&elsewhere).unwrap().permissions().mode() & 0o7777;
    std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir_all(w.l.root.join("etc/industry")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, w.l.root.join("etc/industry/adapter")).unwrap();
    let said = w.pull().unwrap();
    assert_eq!(mode(), 0o700);
    assert!(said.iter().any(|e| e.contains("is a link")), "{said:?}");
    assert!(elsewhere.join("rows.json").exists());
}

/// After an upgrade that was cut, the new `industry` runs the pull and its
/// pinned adapter program is not here yet: each host stays on the program it
/// runs. Once the program is here the unit names it and the host restarts. A
/// unit whose own program is gone names the pinned one at once.
#[test]
fn a_pull_leaves_an_adapter_host_on_its_program_until_the_pinned_one_is_here() {
    for old_stands in [true, false] {
        let w = World::new("pair-adapter-program");
        w.pull().unwrap();
        let pin = common::carried_pin().tag;
        let program =
            |tag: &str| industry_host::adapter::program_dir(&w.l, tag).join("tehas-adapter");
        let stand = |tag: &str| {
            std::fs::create_dir_all(program(tag).parent().unwrap()).unwrap();
            std::fs::write(program(tag), "a program").unwrap();
        };
        let units = industry_host::adapter::host_units(&w.l);
        assert!(!units.is_empty());
        let names = |tag: &str| {
            let line = format!("ExecStart={}\n", program(tag).display());
            units.iter().all(|u| {
                let text = std::fs::read_to_string(w.l.units().join(u)).unwrap();
                text.contains(&line)
            })
        };
        for u in &units {
            let at = w.l.units().join(u);
            let text = std::fs::read_to_string(&at).unwrap();
            let (new, old) = (program(&pin), program("v2.0.9"));
            let text = text.replace(&new.display().to_string(), &old.display().to_string());
            std::fs::write(&at, text).unwrap();
        }
        assert!(names("v2.0.9"));
        if old_stands {
            stand("v2.0.9");
        }
        let restarts = || w.h.0.count("systemctl try-restart industry-adapter@");
        let before = restarts();
        let said = w.pull().unwrap();
        assert_eq!(names("v2.0.9"), old_stands);
        assert_eq!(restarts() == before, old_stands, "{said:?}");
        let of_it = |e: &String| e.contains("stays on the program it runs");
        assert_eq!(said.iter().any(of_it), old_stands, "{said:?}");
        stand(&pin);
        w.pull().unwrap();
        assert!(names(&pin));
        assert_eq!(restarts(), before + units.len());
    }
}
