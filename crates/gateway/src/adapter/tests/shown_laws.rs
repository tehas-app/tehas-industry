//! When the gateway reads the settings again for the projects of the
//! workshop's rows and for the repositories whose files the host reads, and
//! when it keeps what it read. What a row is served by that answer is a law
//! of `rows_laws`.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::super::holder::Holder;
use super::super::mint::{Minter, RowScope};
use super::super::shown::Shown;
use super::super::tls::Bound;
use super::mint_laws::{
    add_factory, code_host_root, have_read, industry_toml, shipped_settings, show,
};

const WEB: &str = "acme/web";
const BETA: &str = "beta/web";

/// The settings of the laws in a checkout, with the factories acme-web and
/// beta-web, of which the workshop shows `shown`.
fn checkout(shown: &[&str]) -> (testing::TestDir, PathBuf, Shown) {
    let dir = testing::TestDir::new("gateway-shown");
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    let root = dir.path().join("settings");
    shipped_settings(&root);
    add_factory(&root, "beta-web", BETA);
    show(&root, shown);
    let shown = Shown::of(Some(root.clone()));
    (dir, root, shown)
}

/// The settings are read once, whatever number of requests ask, until a
/// file of them changes; each change of the answer is said once.
#[test]
fn the_settings_are_read_when_a_file_of_them_moved() {
    let (_dir, root, shown) = checkout(&["acme-web"]);
    assert!(shown.has(WEB) && shown.has("Acme/Web") && !shown.has(BETA));
    shown.wait();
    assert!(shown.has(WEB));
    assert_eq!(shown.reads(), 1, "read though no file moved");
    // A change that names the same projects is read, and not said.
    std::fs::write(root.join("factories/acme-web/millwright.md"), "a line\n").unwrap();
    assert!(shown.has(WEB) && shown.has(WEB));
    assert_eq!(shown.reads(), 2, "a new file is one change");
    show(&root, &["beta-web"]);
    assert!(!shown.has(WEB) && shown.has(BETA) && shown.has(BETA));
    let lines = shown.said();
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert!(lines[0].starts_with("the workshop is served acme/web, "));
    assert!(lines[1].starts_with("the workshop is served beta/web, "));
}

/// A pull that is not over gives no mixed picture: while git holds the
/// checkout the last reading stands, whatever the files say. A lock left
/// behind is no pull under way: nothing is served past it.
#[test]
fn a_checkout_that_git_holds_is_not_read() {
    let (dir, root, shown) = checkout(&["acme-web"]);
    assert!(shown.has(WEB));
    let lock = dir.path().join(".git/index.lock");
    let held = std::fs::File::create(&lock).unwrap();
    show(&root, &["beta-web"]);
    assert!(shown.has(WEB) && !shown.has(BETA), "half a pull was read");
    let old = std::time::SystemTime::now() - Duration::from_secs(120);
    held.set_modified(old).unwrap();
    assert!(!shown.has(WEB) && !shown.has(BETA) && !shown.has(WEB));
    let lines = shown.said();
    assert_eq!(lines.len(), 2, "{lines:#?}");
    assert!(lines[1].contains("index.lock"), "{lines:#?}");
    std::fs::remove_file(&lock).unwrap();
    shown.wait();
    assert!(!shown.has(WEB) && shown.has(BETA));
}

/// What the host reads comes of the same reading: a pull that is not over
/// neither adds to it nor takes from it, and a lock left behind leaves
/// nothing of it. The log says each list when it is asked for, so one with no
/// workshop hears nothing of the workshop.
#[test]
fn what_the_host_reads_stands_while_git_holds_the_checkout() {
    let (dir, root, shown) = checkout(&["acme-web"]);
    have_read(&root, &["acme/skills"]);
    assert!(shown.on_host("Acme/Skills") && !shown.on_host(WEB));
    assert!(shown.has(WEB) && !shown.has("acme/skills"));
    assert_eq!(shown.reads(), 1, "one reading gives both");
    let lock = dir.path().join(".git/index.lock");
    let held = std::fs::File::create(&lock).unwrap();
    have_read(&root, &["acme/other"]);
    assert!(shown.on_host("acme/skills") && !shown.on_host("acme/other"));
    held.set_modified(std::time::UNIX_EPOCH).unwrap();
    assert!(!shown.on_host("acme/skills") && !shown.on_host("acme/other"));
    std::fs::remove_file(&lock).unwrap();
    shown.wait();
    assert!(!shown.on_host("acme/skills") && shown.on_host("acme/other"));
    let toml = industry_toml(&root);
    let text = std::fs::read_to_string(&toml).unwrap();
    let (no_workshop, _) = text.split_once("\n[workshop]\n").unwrap();
    std::fs::write(&toml, no_workshop).unwrap();
    assert!(!shown.on_host("acme/other"));
    let reads = shown.reads();
    shown.wait();
    assert!(!shown.on_host("acme/other"));
    assert_eq!(shown.reads(), reads, "read though no file moved");
    let lines = shown.said();
    assert_eq!(lines.len(), 5, "{lines:#?}");
    let files = "the host is given the files of the settings repository";
    assert_eq!(lines[0], format!("{files} and of acme/skills"));
    assert!(lines[1].starts_with("the workshop is served acme/web, "));
    assert!(lines[2].starts_with(&format!("{files} alone, until ")));
    assert!(lines[2].contains("index.lock"), "{lines:#?}");
    assert_eq!(lines[3], format!("{files} and of acme/other"));
    assert_eq!(lines[4], format!("{files} alone"));
}

/// An annex is read on the host while the settings hold its entry, and so is
/// the repository the settings take tehas's releases from.
#[test]
fn an_annex_and_a_release_repository_are_read_while_they_are_named() {
    let (_dir, root, shown) = checkout(&["acme-web"]);
    let annex = settings::view::annex::spec(settings::view::annex::NAME).expect("the annex");
    let toml = industry_toml(&root);
    let without = std::fs::read_to_string(&toml).unwrap();
    assert!(!shown.on_host(annex.repo) && !shown.on_host("acme/tehas"));
    let named = without.replace(
        "\nkind = \"incus\"\n",
        "\nkind = \"incus\"\nrelease_repo = \"acme/tehas\"\n",
    );
    assert_ne!(named, without, "the example's backend");
    let entry = "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
                 \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    std::fs::write(&toml, named + entry).unwrap();
    settings::load(&root).expect("settings with an annex and a release repository");
    assert!(shown.on_host(annex.repo) && shown.on_host("acme/tehas"));
    assert!(shown.host_works(annex.repo) && shown.host_works("acme/tehas"));
    std::fs::write(&toml, &without).unwrap();
    assert!(!shown.on_host(annex.repo) && !shown.on_host("acme/tehas"));
}

/// The repository of a plugin is read on the host while its entry has the
/// plugin on for a factory, and no longer: the next question after the change
/// is refused. No factory is shown it, not the one the plugin is on for.
#[test]
fn a_plugins_repository_is_read_while_the_plugin_is_on() {
    let (_dir, root, shown) = checkout(&["acme-web"]);
    let toml = industry_toml(&root);
    let without = std::fs::read_to_string(&toml).unwrap();
    let entry = |on: &str| {
        format!(
            "{without}\n[[plugin]]\nname = \"notes\"\nrepo = \"{}acme/notes\"\ncommit = \"{}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [{on}]\n",
            code_host_root(),
            "1".repeat(40)
        )
    };
    assert!(!shown.on_host("acme/notes"));
    for (text, read) in [
        (entry("\"acme-web\""), true),
        (entry(""), false),
        (entry("\"acme-web\", \"beta-web\""), true),
        (without.clone(), false),
    ] {
        std::fs::write(&toml, &text).unwrap();
        settings::load(&root).unwrap_or_else(|e| panic!("{e}\n{text}"));
        assert_eq!(shown.on_host("acme/notes"), read, "{text}");
        assert!(!shown.has("acme/notes"), "the workshop is shown it");
        // On or off, the host works there no more than for the code.
        assert!(!shown.host_works("acme/notes") && shown.host_works(WEB));
    }
    // Settings that do not load make no row wider.
    std::fs::write(&toml, "[").unwrap();
    assert!(!shown.on_host("acme/notes"));
    assert!(!shown.host_works("acme/notes") && shown.host_works(WEB));
}

/// Files that change while they are read give no mixed picture either. The
/// models of these settings stand in a pipe, so the reading waits on them
/// with industry's file read, and in that time acme-web goes out of the
/// workshop and gets another repository: what was read of two states is not
/// served, and the next request has the second.
#[test]
fn settings_that_change_while_they_are_read_are_not_taken() {
    let (_dir, root, shown) = checkout(&["acme-web"]);
    let models = root.join(settings::MODELS);
    let text = std::fs::read(&models).unwrap();
    std::fs::remove_file(&models).unwrap();
    let made = std::process::Command::new("mkfifo").arg(&models).status();
    assert!(made.unwrap().success());
    let at = root.clone();
    let change = std::thread::spawn(move || {
        // Open once the reading has come to the models.
        let mut pipe = std::fs::OpenOptions::new()
            .write(true)
            .open(&models)
            .unwrap();
        show(&at, &["beta-web"]);
        let env = at.join("factories/acme-web/instance.env");
        let said = std::fs::read_to_string(&env).unwrap();
        std::fs::write(&env, said.replace(WEB, "acme/other")).unwrap();
        let beside = at.join("beside");
        std::fs::write(&beside, &text).unwrap();
        std::fs::rename(&beside, &models).unwrap();
        pipe.write_all(&text).unwrap();
    });
    assert!(!shown.has("acme/other"), "the old list with the new name");
    change.join().unwrap();
    assert_eq!(shown.said(), Vec::<String>::new());
    assert!(shown.has(BETA) && !shown.has("acme/other") && !shown.has(WEB));
}

/// A git run that begins and ends with no settings file changed leaves
/// the projects as they are, and so does a lock left behind then.
#[test]
fn a_lock_without_a_change_takes_nothing() {
    let (dir, _root, shown) = checkout(&["acme-web"]);
    assert!(shown.has(WEB));
    let held = std::fs::File::create(dir.path().join(".git/index.lock")).unwrap();
    assert!(shown.has(WEB));
    held.set_modified(std::time::UNIX_EPOCH).unwrap();
    assert!(shown.has(WEB));
}

/// What stops a reading can stand outside the settings files: settings
/// that did not read are read again after a while, with no file moved.
#[test]
fn settings_that_did_not_read_are_read_again() {
    let (_dir, root, shown) = checkout(&["acme-web"]);
    let cert = root.join("adapter-cert.pem");
    let text = std::fs::read(&cert).unwrap();
    std::fs::write(&cert, "no certificate").unwrap();
    assert!(!shown.has(WEB));
    std::fs::write(&cert, text).unwrap();
    assert!(!shown.has(WEB), "read again at once");
    shown.wait();
    assert!(shown.has(WEB));
}

/// A factory that came into the settings after the gateway's start is served
/// at the next request, with no wait. Where an old lock keeps the settings
/// from being read it is refused, and the log says why, once.
#[test]
fn a_new_factorys_repository_is_served_as_soon_as_the_settings_can_be_read() {
    let (dir, root, _) = checkout(&["acme-web"]);
    let shown = Shown::begun(&root, &settings::load(&root).unwrap());
    assert!(shown.host_works(WEB) && !shown.host_works("acme/new"));
    add_factory(&root, "acme-new", "acme/new");
    settings::load(&root).expect("settings with one factory more");
    assert!(shown.host_works("acme/new"), "at once");

    let lock = dir.path().join(".git/index.lock");
    let held = std::fs::File::create(&lock).unwrap();
    held.set_modified(std::time::SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    add_factory(&root, "acme-next", "acme/next");
    let before = shown.said().len();
    assert!(!shown.host_works("acme/next") && !shown.host_works("acme/next"));
    let said = shown.said();
    assert_eq!(said.len(), before + 1, "{said:#?}");
    assert!(said[before].contains("index.lock"), "{said:#?}");
    std::fs::remove_file(&lock).unwrap();
    shown.wait();
    assert!(shown.host_works("acme/next"));
}

/// What each kind of row of the host is given in each state of the settings.
/// Only a row that the settings give work is open, and no state opens a
/// plugin's.
#[test]
fn each_row_of_the_host_in_each_state_of_the_settings() {
    const SETTINGS: &str = "acme/settings";
    let (dir, root, _) = checkout(&["acme-web"]);
    let toml = industry_toml(&root);
    let good = std::fs::read_to_string(&toml).unwrap()
        + &format!(
            "\n[[plugin]]\nname = \"notes\"\nrepo = \"{}acme/notes\"\ncommit = \"{}\"\nceiling = \"view\"\ngrants = \"view\"\nfactories = [\"acme-web\"]\n",
            code_host_root(),
            "1".repeat(40)
        );
    std::fs::write(&toml, &good).unwrap();
    let loaded = settings::load(&root).expect("settings with a plugin");
    // Whether a row is open, and whether it may ask its repository's files.
    let given = |shown: Shown, name: Option<&str>| {
        let minter = Minter::new(Arc::new(Holder::new(None, None)), "api.test")
            .with_settings(name.map(str::to_owned), shown);
        [SETTINGS, WEB, "acme/notes", "acme/gone"].map(|repo| {
            let bound = Bound {
                factory: "law".to_owned(),
                repo: repo.to_owned(),
                origins: None,
                own_app: false,
                row: true,
                workshop: false,
            };
            let open = minter.held(&bound) == RowScope::Open;
            (open, minter.may_raw(&bound, "files"))
        })
    };
    let (all, open, files, app) = ((true, true), (true, false), (false, true), (false, false));
    let named = Some(SETTINGS);
    let begun = || Shown::begun(&root, &loaded);

    assert_eq!(given(begun(), named), [all, open, files, app], "loaded");
    let unnamed = given(begun(), None);
    assert_eq!(unnamed, [app, open, files, app], "no repository named");

    // A lock that a crash left, which stands before the first reading.
    let lock = dir.path().join(".git/index.lock");
    let held = std::fs::File::create(&lock).unwrap();
    held.set_modified(std::time::SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    assert_eq!(given(begun(), named), [all, open, app, app], "an old lock");
    std::fs::remove_file(&lock).unwrap();

    // Read once more, then broken; and broken before the first reading.
    let read = begun();
    assert!(read.on_host("acme/notes"));
    std::fs::write(&toml, "[").unwrap();
    assert_eq!(given(read, named), [all, open, app, app], "broken later");
    assert_eq!(given(begun(), named), [all, open, app, app], "broken");
    let never = given(Shown::of(Some(root.clone())), named);
    assert_eq!(never, [all, app, app, app], "none ever loaded");
}
