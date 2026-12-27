//! `industry init` makes a new MCP key for a factory of the chat that has a
//! machine: the install is marked, what hands the key over is said, and the
//! next upgrade to the tag it runs installs.

use std::sync::Mutex;

use industry_host::settings_phase_run as init;
use industry_host::{HostRunner, Never, creds};
use provision::create::{Runner as _, System};
use provision::layout::Layout;
use provision::{
    Fault, Install, MachineName, Op, Output, Presence, Said, Target, Times, install_read,
    install_write,
};

use crate::common::Host;
use crate::host_settings::{answers, facts, host, with_workshop};

const NAME: &str = "INDUSTRY_MCP_KEY_ACME_WEB";
const OLD: &str = "mcpkey-acme-web-of-before-0123456789";
const HANDS: &str =
    "sudo industry factory upgrade acme-web, and after it sudo industry workshop create";

/// A host whose settings give the chat to acme-web, and the tag of those.
fn chat() -> (testing::TestDir, Layout, Host, String) {
    let (root, l) = host();
    with_workshop(&l);
    let h = Host::default();
    h.answer("systemd-creds decrypt", 0, &format!("{NAME}={OLD}\n"));
    for layer in ["acme-web.env", "millwright.env"] {
        let at = l.credstore().join(layer);
        h.answer(&format!("test -e {}", at.display()), 1, "");
    }
    let s = settings::load(&l.settings()).unwrap();
    let tag = s.factories["acme-web"].tag.clone();
    (root, l, h, tag)
}

/// Its machine, with the install of `tag` on record as done.
fn machine(h: &Host, tag: &str) {
    let acme = Target::Factory(MachineName::new("acme-web").unwrap());
    h.port().machine(&acme, Presence::Running);
    install_write(h, "acme-web", &Install::Done(tag.to_owned())).unwrap();
}

/// The layer as it was last stored, which is what is read from then on.
fn stored(h: &Host) -> String {
    let inputs = h.inputs.borrow();
    let of = |(line, _): &&(String, Vec<u8>)| line.contains("encrypt --name=industry.env");
    let last = inputs.iter().rfind(of).expect("the layer is stored");
    let text = String::from_utf8(last.1.clone()).unwrap();
    h.answer("systemd-creds decrypt", 0, &text);
    text
}

fn key(text: &str) -> Option<String> {
    settings::envfile::value_of(text, NAME)
}

/// `industry secrets unset` of the key.
fn unset(h: &Host, l: &Layout) {
    creds::unset(h, l, None, None, &[NAME], &mut |_: &str| {}).unwrap();
    assert_eq!(key(&stored(h)), None);
}

/// The lines `init` says of a factory that does not have its new key.
fn run_init(h: &Host, l: &Layout) -> Vec<String> {
    let mut said = Vec::new();
    init(h, l, &answers(), &facts(), &mut Never, &mut |m: &str| {
        said.push(m.to_owned())
    })
    .unwrap();
    said.retain(|m| m.contains("its new MCP key"));
    said
}

/// The key is stored only once the install is marked: a store that fails
/// leaves the mark, and a mark that stands does no harm.
#[test]
fn a_new_key_of_a_factory_with_a_machine_marks_its_install() {
    let (_root, l, h, tag) = chat();
    machine(&h, &tag);
    unset(&h, &l);
    h.answer("systemd-creds encrypt", 1, "");
    init(&h, &l, &answers(), &facts(), &mut Never, &mut |_| {}).unwrap_err();
    let begun = Some(Install::Begun(tag.clone()));
    assert_eq!(
        install_read(&h, "acme-web").unwrap(),
        begun,
        "marked before the key is stored"
    );

    machine(&h, &tag);
    h.answer("systemd-creds encrypt", 0, "");
    let said = run_init(&h, &l);
    let new = key(&stored(&h)).expect("init makes the key");
    assert_ne!(new, OLD);
    assert_eq!(
        install_read(&h, "acme-web").unwrap(),
        begun,
        "the install is not marked"
    );
    assert_eq!(
        said,
        [format!(
            "acme-web does not have its new MCP key yet: {HANDS}"
        )]
    );

    // Another key is made here, so the layer is stored again.
    let other = "INDUSTRY_GATEWAY_KEY_ACME_WEB=";
    let mut without = stored(&h);
    let at = without.find(other).expect("init makes the gateway key too");
    let end = at + without[at..].find('\n').unwrap() + 1;
    without.replace_range(at..end, "");
    h.answer("systemd-creds decrypt", 0, &without);
    machine(&h, &tag);
    assert_eq!(run_init(&h, &l), Vec::<String>::new(), "the key was there");
    let text = stored(&h);
    assert!(text.contains(other), "the layer was not stored again");
    assert_eq!(key(&text), Some(new));
    assert_eq!(
        install_read(&h, "acme-web").unwrap(),
        Some(Install::Done(tag)),
        "marked for a key that is not new"
    );
}

/// A layer over industry's own that sets the key is the one in use: another
/// key in industry's own changes nothing of the factory's.
#[test]
fn a_key_that_another_layer_sets_is_not_a_new_one() {
    for layer in ["acme-web.env", "millwright.env"] {
        let (_root, l, h, tag) = chat();
        machine(&h, &tag);
        unset(&h, &l);
        let at = l.credstore().join(layer);
        h.answer(&format!("test -e {}", at.display()), 0, "");
        let own = format!("{NAME}={OLD}\n");
        h.answer(&format!("systemd-creds decrypt {}", at.display()), 0, &own);
        assert_eq!(run_init(&h, &l), Vec::<String>::new(), "{layer}");
        assert!(key(&stored(&h)).is_some(), "the shared layer is stored");
        let install = install_read(&h, "acme-web").unwrap();
        assert_eq!(install, Some(Install::Done(tag)), "{layer}");
    }
}

/// What tells whether the key is in use does not read: `init` goes on, and
/// says that it does not know.
#[test]
fn a_layer_that_does_not_read_is_said() {
    let (_root, l, h, tag) = chat();
    machine(&h, &tag);
    unset(&h, &l);
    let at = l.credstore().join("acme-web.env");
    h.answer(&format!("test -e {}", at.display()), 0, "");
    h.answer(&format!("systemd-creds decrypt {}", at.display()), 1, "");
    let said = run_init(&h, &l);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("cannot decrypt acme-web.env"), "{said:?}");
    assert!(said[0].contains("may not have its new MCP key"), "{said:?}");
}

/// The factory's creates and upgrades are kept off until the key is stored:
/// one that began before would read the old key and record its install as done.
#[test]
fn the_factory_is_locked_while_the_key_is_stored() {
    let (_root, l, h, tag) = chat();
    machine(&h, &tag);
    unset(&h, &l);
    let seen = std::rc::Rc::new(std::cell::Cell::new(None));
    let (at, to) = (Layout::under(&l.root), seen.clone());
    h.does("encrypt --name=industry.env", move || {
        let taken = provision::lifecycle::change_lock(&at, "acme-web");
        to.set(Some(matches!(taken, Err(settings::Locked::Held(_)))));
    });
    run_init(&h, &l);
    assert_eq!(seen.get(), Some(true), "the lock is held at the store");
    let after = provision::lifecycle::change_lock(&l, "acme-web");
    assert!(after.unwrap().is_some(), "and free after it");
}

/// The machine is there in the project of the settings alone: it is found, and
/// marked, there.
#[test]
fn the_install_is_marked_in_the_project_of_the_settings() {
    let (_root, l, h, tag) = chat();
    let acme = Target::Factory(MachineName::new("acme-web").unwrap());
    h.elsewhere().machine(&acme, Presence::Running);
    unset(&h, &l);
    let said = run_init(&h, &l);
    let of_acme = MachineName::new("acme-web").unwrap();
    let marks = h.elsewhere().calls();
    assert!(
        marks.contains(&provision::Call::SetNote(
            of_acme,
            provision::Note::Install,
            format!("begun {tag}")
        )),
        "{marks:#?}"
    );
    let line = format!("acme-web does not have its new MCP key yet: {HANDS}");
    assert_eq!(said, [line]);
}

#[test]
fn a_new_key_of_a_factory_without_a_machine_marks_and_says_nothing() {
    let (_root, l, h, _) = chat();
    unset(&h, &l);
    assert_eq!(run_init(&h, &l), Vec::<String>::new());
    assert!(key(&stored(&h)).is_some());
    let calls = h.port().calls();
    assert!(
        !calls
            .iter()
            .any(|c| matches!(c, provision::Call::SetNote(..))),
        "{calls:#?}"
    );
}

/// `init` goes on where the install cannot be marked, and says so with the
/// way that makes a key and the mark together.
#[test]
fn a_new_key_without_a_mark_is_said() {
    for running in [true, false] {
        let (_root, l, h, tag) = chat();
        machine(&h, &tag);
        unset(&h, &l);
        let held = running
            .then(|| provision::lifecycle::change_lock(&l, "acme-web").unwrap())
            .flatten();
        assert_eq!(held.is_some(), running);
        if !running {
            let lost = Fault::Unreachable(Said::new("permission denied"));
            h.port().fail(Op::SetNote, Times::Always, lost);
        }
        let said = run_init(&h, &l);
        assert!(
            key(&stored(&h)).is_some(),
            "init makes the key all the same"
        );
        let [line] = &said[..] else {
            panic!("the key is stored without a mark and without a word: {said:?}")
        };
        let why = if running {
            "a create or upgrade of it runs"
        } else {
            "permission denied"
        };
        for part in [
            why,
            "not marked",
            "sudo industry secrets renew acme-web, then",
            HANDS,
        ] {
            assert!(line.contains(part), "{part}: {line}");
        }
    }
}

/// `init` runs before it knows the settings, and its own runner names no Incus
/// project: the machine is looked for in the one the settings name.
#[test]
fn the_machine_is_looked_for_in_the_project_of_the_settings() {
    let (_root, l, _, _) = chat();
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = text.replacen("user = \"tehas\"", "user = \"tehas\"\nproject = \"lab\"", 1);
    std::fs::write(&toml, text).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    let runner = System.on_project_of(&s).expect("init's own names none");
    assert_eq!(runner.project(), Some("lab"));
}

/// The factory's own program: it runs the tag `0`, and what it is asked is kept.
struct Runs(String, Mutex<Vec<String>>);

impl provision::Backend for Runs {
    async fn run(&self, _: &str, args: &[String]) -> std::io::Result<Output> {
        let line = args.join(" ");
        self.1.lock().unwrap().push(line.clone());
        let answer = match line.split(' ').next() {
            Some("api") => format!(
                r#"{{"api":1,"tehas":"{}","repo":"acme/web","features":["status","limit","drain"]}}"#,
                self.0
            ),
            Some("limit") => r#"{"api":1,"state":"none"}"#.to_owned(),
            Some("drain") => r#"{"api":1,"drained":true,"running":[],"limit":{"state":"ok",
                "cycles":0,"plan":false,"reason":"draining"}}"#
                .to_owned(),
            _ => String::new(),
        };
        Ok(Output {
            status: Some(i32::from(answer.is_empty())),
            stdout: answer.into_bytes(),
            stderr: String::new(),
            stderr_bytes: 0,
        })
    }
}

/// An upgrade to the tag the factory runs has nothing to do, and after the key
/// was unset and `init` made another it drains the factory for the install.
#[tokio::test]
async fn the_upgrade_after_unset_and_init_installs() {
    let (_root, l, h, tag) = chat();
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = text.replacen(
        "user = \"tehas\"",
        "user = \"tehas\"\nplatform = \"/srv/tehas\"",
        1,
    );
    std::fs::write(&toml, text).unwrap();
    machine(&h, &tag);
    let s = settings::load(&l.settings()).unwrap();
    let secrets = l.root.join("secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    for new in [false, true] {
        if new {
            unset(&h, &l);
            run_init(&h, &l);
        }
        let file = secrets.join("industry.env");
        let _ = std::fs::remove_file(&file);
        files::write_atomic(&file, stored_or(&h, new).as_bytes(), 0o600).unwrap();
        let runs = Runs(tag.clone(), Mutex::default());
        let mut said = Vec::new();
        let done = provision::lifecycle::upgrade(
            &h,
            &runs,
            &s,
            provision::lifecycle::Upgrade {
                host: &l,
                repo: &l.settings(),
                secrets: &secrets,
                name: "acme-web",
                no_drain: false,
                tag: None,
                industry_version: "9.8.7",
                me: Some(0),
            },
            || 0,
            &mut |m: &str| said.push(m.to_owned()),
        )
        .await;
        let drains = runs
            .1
            .lock()
            .unwrap()
            .iter()
            .any(|a| a.starts_with("drain"));
        let already = said.contains(&format!("already at {tag}"));
        assert_eq!(
            (already, drains),
            (!new, new),
            "new key {new}: {done:?} {said:#?}"
        );
    }
}

fn stored_or(h: &Host, new: bool) -> String {
    if new {
        stored(h)
    } else {
        format!("{NAME}={OLD}\n")
    }
}
