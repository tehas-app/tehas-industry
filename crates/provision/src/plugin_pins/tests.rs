use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{BOUND, check_confirms, hold, judged, refused};
use crate::{Output, create::Runner};

const C1: &str = "1111111111111111111111111111111111111111";
const C2: &str = "2222222222222222222222222222222222222222";
const REPO: &str = "https://example.org/acme/notes.git";
/// The folder the settings are in, on a host whose settings have one of
/// their own in the checkout.
const AT: &str = "/var/lib/industry/settings/ours";

/// A host whose git answers every ask alike: with `Ok`, the lines of
/// `ls-remote`; with `Err`, the failure of a repository that is down.
struct Git {
    said: Result<String, String>,
    /// The one repository that is down, whatever the others say.
    down: Option<&'static str>,
    records: PathBuf,
    asked: std::cell::RefCell<Vec<String>>,
}

impl Runner for Git {
    fn machine_host(&self) -> impl crate::MachineHost + '_ {
        crate::over_runner(self)
    }

    fn machines(&self) -> impl crate::Machines + '_ {
        crate::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
        self.asked
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        let is_down = self.down.is_some_and(|d| args.iter().any(|a| a == d));
        let said = if is_down { &down() } else { &self.said };
        let (status, stdout, stderr) = match said {
            Ok(said) => (0, said.clone(), String::new()),
            Err(why) => (128, String::new(), why.clone()),
        };
        Ok(Output {
            status: Some(status),
            stdout: stdout.into_bytes(),
            stderr,
            stderr_bytes: 0,
        })
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
        self.ask(program, args)
    }

    fn plugin_records(&self) -> PathBuf {
        self.records.clone()
    }
}

/// `v1.2.0` at `commit`, as git tells it.
fn at(commit: &str) -> Result<String, String> {
    Ok(format!("{HEAD}{commit}\trefs/tags/v1.2.0\n"))
}

const HEAD: &str = "3333333333333333333333333333333333333333\tHEAD\n";

fn down() -> Result<String, String> {
    Err(
        "fatal: unable to access 'https://example.org/': Could not resolve host: example.org"
            .to_owned(),
    )
}

/// The version 1.2.0 at `commit`, on for `acme-web`.
fn entry(commit: &str) -> settings::Plugin {
    settings::Plugin {
        name: "notes".to_owned(),
        repo: REPO.to_owned(),
        commit: commit.to_owned(),
        ceiling: "view product".to_owned(),
        version: Some("1.2.0".to_owned()),
        grants: Some("view".to_owned()),
        factories: vec!["acme-web".to_owned()],
    }
}

/// The lines that a factory with a plugin has of its own.
const LINES: &str = "\nTEHAS_PLUGIN=on\nTEHAS_DOMAIN=web.example.org\nTEHAS_PLUGIN_ACCESS=read\n";

/// The example's settings with `p` as its one plugin.
fn settings_of(p: &settings::Plugin) -> (testing::TestDir, crate::layout::Loaded) {
    settings_with(p, LINES)
}

/// [`settings_of`] with `lines` in the factory's own settings.
fn settings_with(p: &settings::Plugin, lines: &str) -> (testing::TestDir, crate::layout::Loaded) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = testing::TestDir::new("plugin-pins");
    testing::copy_example(&example, &dir, settings::adapter_cert_set);
    let file = dir.join("factories/acme-web/instance.env");
    let env = std::fs::read_to_string(&file).unwrap();
    std::fs::write(file, format!("{env}{lines}")).unwrap();
    let mut s = crate::layout::load_settings(&crate::layout::Layout::system(), &dir).unwrap();
    s.settings.plugins = vec![p.clone()];
    (dir, s)
}

fn git(records: &Path, said: Result<String, String>) -> Git {
    Git {
        said,
        down: None,
        records: records.to_owned(),
        asked: Default::default(),
    }
}

/// What the check refuses of `p`, and what it says beside it.
fn check(records: &Path, said: Result<String, String>, p: &settings::Plugin) -> (String, String) {
    let (_dir, s) = settings_of(p);
    let mut told = Vec::new();
    let refused = refused(&git(records, said), &s.settings, Path::new(AT), &mut |l| {
        told.push(l.to_owned())
    });
    (refused.join("\n"), told.join("\n"))
}

/// The same of a push to `acme-web`.
fn push(records: &Path, said: Result<String, String>, p: &settings::Plugin) -> (String, String) {
    push_at(records, said, p, &[])
}

/// The same where `releases` read what is pushed.
fn push_at(
    records: &Path,
    said: Result<String, String>,
    p: &settings::Plugin,
    releases: &[&str],
) -> (String, String) {
    let (_dir, s) = settings_of(p);
    push_of(s, records, said, releases)
}

/// [`push_at`] of the settings `s`.
fn push_of(
    s: crate::layout::Loaded,
    records: &Path,
    said: Result<String, String>,
    releases: &[&str],
) -> (String, String) {
    let mut told = Vec::new();
    let r = hold(
        &git(records, said),
        (&s.settings, Path::new(AT)),
        &s.settings.factories["acme-web"],
        &[factory_api::PLUGIN_FLEET],
        releases,
        &mut |l: &str| told.push(l.to_owned()),
    );
    (r.err().unwrap_or_default(), told.join("\n"))
}

/// A push is held by every release that reads its grants. A word that no
/// release is known to take is refused at each, and a branch is let through.
#[test]
fn a_push_is_refused_at_a_release_that_does_not_take_a_grant() {
    let records = testing::TestDir::new("plugin-pins-words");
    let mut p = entry(C1);
    let greet = "does not take these grants: plugin notes: skill:greet2 (from tehas 2.3.0-alpha.3 on). Take each of these plugins off";
    let nobody =
        "no release of tehas is known to take these grants: plugin notes: cycle-lend. Correct them";
    for (grants, releases, refused) in [
        (
            "view skill:greet2",
            &["v2.2.1", "v2.3.0"][..],
            Some(["acme-web: tehas v2.2.1 ", greet]),
        ),
        (
            "view skill:greet2",
            &["v2.3.0", "v2.2.1"],
            Some(["acme-web: tehas v2.2.1 ", greet]),
        ),
        (
            "view skill:greet2",
            &["v2.3.0-alpha.2"],
            Some(["acme-web: tehas v2.3.0-alpha.2 ", greet]),
        ),
        ("view skill:greet2", &["v2.3.0-alpha.3", "v2.3.0"], None),
        ("view skill:greet2", &["a-branch"], None),
        ("view skill:greet", &["v2.1.0", "v2.2.1"], None),
        (
            "view cycle-lend",
            &["v99.0.0"],
            Some(["acme-web: ", nobody]),
        ),
        ("view cycle-lend", &["a-branch"], None),
    ] {
        p.grants = Some(grants.to_owned());
        let got = push_at(&records, at(C1), &p, releases).0;
        match refused {
            Some(why) => assert!(got.starts_with(&why.concat()), "{releases:?}: {got}"),
            None => assert_eq!(got, "", "{grants} at {releases:?}"),
        }
    }
    // Each kind with its own way out.
    p.grants = Some("skill:greet2 cycle-lend".to_owned());
    let got = push_at(&records, at(C1), &p, &["v2.2.1"]).0;
    assert!(got.contains(greet) && got.contains(nobody), "{got}");
}

/// A factory that is given no plugin goes on as before at any release, one
/// older than plugins and one that no comparison can read, whatever the
/// plugins of another factory are granted (#3382).
#[test]
fn a_factory_with_no_plugin_goes_on_at_any_release() {
    let records = testing::TestDir::new("plugin-pins-none");
    let mut p = entry(C1);
    p.factories = vec!["acme-api".to_owned()];
    for grants in ["view", "skill:greet2", "cycle-lend"] {
        p.grants = Some(grants.to_owned());
        for release in ["v2.0.0-rc.1", "v2.0.1", "v2.2.1", "a-branch", C1] {
            let (_dir, s) = settings_with(&p, "");
            let (why, told) = push_of(s, &records, at(C1), &[release]);
            assert_eq!((&*why, &*told), ("", ""), "{grants} at {release}");
        }
    }
}

type Judge = fn(&Path, Result<String, String>, &settings::Plugin) -> (String, String);

/// The check and the push, which judge alike.
const BOTH: [Judge; 2] = [check, push];

/// With the command that confirms it, to run as it stands.
const NEVER: &str = "never confirmed to this host, and no answer now; run `sudo industry settings check --repo /var/lib/industry/settings/ours` once its repository answers: ";

/// A repository that wants an account answers no stranger, so its entry
/// stands by its commit, on any code host and any machine: the check, and the
/// push, which holds the version where it has a token. One that is down, or
/// whose server only says that it wants one, is refused as before.
#[test]
fn a_repository_that_wants_an_account_is_left_to_its_commit() {
    let wants =
        "fatal: could not read Username for 'https://example.org': terminal prompts disabled";
    for judge in BOTH {
        let d = testing::TestDir::new("plugin-pins-hidden");
        let (why, told) = judge(&d, Err(wants.to_owned()), &entry(C1));
        assert_eq!(why, "");
        for part in [
            "not public, or not there",
            "look at its name",
            "stands by its commit",
        ] {
            assert!(told.contains(part), "{part}: {told}");
        }
        // Nothing was confirmed by it.
        for no_answer in [down(), Err(format!("remote: {wants}")), Ok(String::new())] {
            let (why, _) = judge(&d, no_answer, &entry(C1));
            assert!(why.contains("never confirmed to this host"), "{why}");
        }
        assert!(!told.contains("was told before"), "{told}");
        // One that answers is held to its tag.
        let (why, _) = judge(&d, at(C2), &entry(C1));
        assert!(why.contains(&format!("is at the commit {C2}")), "{why}");
        // What this host was told of the version before is said.
        judge(&d, at(C2), &entry(C2));
        let (why, told) = judge(&d, Err(wants.to_owned()), &entry(C1));
        assert_eq!(why, "");
        let before = format!("told before that its version 1.2.0 is at the commit {C2}");
        assert!(told.contains(&before), "{told}");
        // So is a record that does not read, which refuses nothing here.
        std::fs::write(d.join("confirmed.json"), "{").unwrap();
        let (why, told) = judge(&d, Err(wants.to_owned()), &entry(C1));
        assert_eq!(why, "");
        assert!(told.contains("which does not parse"), "{told}");
    }
}

/// An annotated tag is read at its commit.
#[test]
fn a_version_at_its_commit_passes_with_nothing_said() {
    for judge in BOTH {
        for said in [
            at(C1),
            Ok(format!(
                "{C2}\trefs/tags/v1.2.0\n{C1}\trefs/tags/v1.2.0^{{}}\n"
            )),
        ] {
            let d = testing::TestDir::new("plugin-pins-holds");
            assert_eq!(judge(&d, said, &entry(C1)), Default::default());
        }
    }
}

/// Whichever of the two confirmed it, each takes it when the repository is
/// down, and says that it could not be asked.
#[test]
fn confirmed_and_then_down_passes_with_a_note() {
    for confirms in BOTH {
        for judge in BOTH {
            let d = testing::TestDir::new("plugin-pins-down");
            confirms(&d, at(C1), &entry(C1));
            let (refused, note) = judge(&d, down(), &entry(C1));
            assert_eq!(refused, "");
            assert!(
                note.starts_with("plugin notes: ")
                    && note.contains("Could not resolve host")
                    && note.contains("it was confirmed to this host before, so it stands"),
                "{note}"
            );
        }
    }
}

/// A wrong answer stops whatever was confirmed, and the host forgets the
/// pair: with the repository down afterwards it no longer passes.
#[test]
fn confirmed_and_then_moved_stops_and_is_forgotten() {
    for judge in BOTH {
        for (said, why) in [
            (
                at(C2),
                format!("plugin notes: its version 1.2.0 is at the commit {C2}, not at {C1}"),
            ),
            (
                Ok(HEAD.to_owned()),
                format!("plugin notes: {REPO} has no tag v1.2.0"),
            ),
        ] {
            let d = testing::TestDir::new("plugin-pins-moved");
            judge(&d, at(C1), &entry(C1));
            assert_eq!(judge(&d, said, &entry(C1)).0, why);
            let (refused, _) = judge(&d, down(), &entry(C1));
            assert!(refused.contains(NEVER), "{refused}");
        }
    }
}

#[test]
fn never_confirmed_and_down_stops() {
    for judge in BOTH {
        let d = testing::TestDir::new("plugin-pins-never");
        let (refused, _) = judge(&d, down(), &entry(C1));
        assert!(
            refused.starts_with("plugin notes: ")
                && refused.contains("Could not resolve host")
                && refused.contains(NEVER),
            "{refused}"
        );
    }
}

/// Another repository, commit or version was not confirmed with this one;
/// the name, the grants and the factories are not what git answers for.
#[test]
fn only_the_same_repository_version_and_commit_was_confirmed() {
    for judge in BOTH {
        let d = testing::TestDir::new("plugin-pins-same");
        judge(&d, at(C1), &entry(C1));
        for other in [
            entry(C2),
            settings::Plugin {
                repo: "https://example.org/other/notes.git".to_owned(),
                ..entry(C1)
            },
            settings::Plugin {
                version: Some("1.2.1".to_owned()),
                ..entry(C1)
            },
        ] {
            let (refused, _) = judge(&d, down(), &other);
            assert!(refused.contains(NEVER), "{other:?}: {refused}");
        }
        let same = settings::Plugin {
            name: "memo".to_owned(),
            grants: Some("view product".to_owned()),
            ..entry(C1)
        };
        assert_eq!(judge(&d, down(), &same).0, "");
    }
}

/// `industry upgrade` shows the first 200 characters of the check's line:
/// the command to run is within them, whatever git said.
#[test]
fn the_command_stands_before_what_git_said() {
    let d = testing::TestDir::new("plugin-pins-early");
    let p = settings::Plugin {
        name: "twelve-chars".to_owned(),
        ..entry(C1)
    };
    let (refused, _) = check(&d, Err("x".repeat(500)), &p);
    let line = format!("industry: {refused}");
    let end = line.find("/ours`").unwrap() + "/ours`".len();
    assert!(end <= 200, "{end}: {line}");
    // Also when the record is what is wrong: that comes before git's words.
    // The test's folder has another length than the host's, which stands in.
    std::fs::write(d.join("confirmed.json"), "{").unwrap();
    let (refused, _) = check(&d, Err("x".repeat(500)), &p);
    let host = crate::layout::Layout::system().plugin_records();
    let line = format!("industry: {refused}")
        .replace(&d.display().to_string(), &host.display().to_string());
    let end = line.find("/ours`").unwrap() + "/ours`".len();
    assert!(end <= 200, "{end}: {line}");
    assert!(line.contains("move away /var/lib/"), "{line}");
}

/// A second pair confirmed leaves the first one confirmed, that of another
/// repository or of the same one's next version, so the way back to the one
/// before stays open. One confirmed again is not kept twice.
#[test]
fn each_confirmed_pair_is_kept() {
    let d = testing::TestDir::new("plugin-pins-two");
    let other = settings::Plugin {
        repo: "https://example.org/other/notes.git".to_owned(),
        ..entry(C2)
    };
    let next = settings::Plugin {
        version: Some("1.3.0".to_owned()),
        ..entry(C2)
    };
    check(&d, at(C1), &entry(C1));
    check(&d, at(C2), &other);
    check(&d, Ok(format!("{HEAD}{C2}\trefs/tags/v1.3.0\n")), &next);
    let file = d.join("confirmed.json");
    check(&d, at(C1), &entry(C1));
    assert_eq!(super::read(&file).unwrap().len(), 3);
    for p in [entry(C1), other, next] {
        assert_eq!(check(&d, down(), &p).0, "");
    }
}

/// A version confirmed at another commit is no longer confirmed at the one
/// before, which its repository would now refuse.
#[test]
fn a_version_is_confirmed_at_one_commit() {
    let d = testing::TestDir::new("plugin-pins-one");
    check(&d, at(C1), &entry(C1));
    check(&d, at(C2), &entry(C2));
    assert_eq!(check(&d, down(), &entry(C2)).0, "");
    let (refused, _) = check(&d, down(), &entry(C1));
    assert!(refused.contains(NEVER), "{refused}");
}

/// Each answer is held against the entry it was asked for: with the first
/// one's repository down, the second is still refused for its own.
#[test]
fn each_answer_is_its_own_entrys() {
    let d = testing::TestDir::new("plugin-pins-each");
    let first = settings::Plugin {
        name: "first".to_owned(),
        repo: "https://example.org/first".to_owned(),
        ..entry(C1)
    };
    check(&d, at(C1), &first);
    let (_dir, mut s) = settings_of(&entry(C1));
    s.settings.plugins.insert(0, first);
    let g = Git {
        down: Some("https://example.org/first"),
        ..git(&d, at(C2))
    };
    let mut told = Vec::new();
    let refused = refused(&g, &s.settings, Path::new(AT), &mut |l| {
        told.push(l.to_owned())
    });
    assert_eq!(
        refused,
        [format!(
            "plugin notes: its version 1.2.0 is at the commit {C2}, not at {C1}"
        )]
    );
    assert!(
        told.len() == 1 && told[0].starts_with("plugin first: "),
        "{told:?}"
    );
}

/// A record that does not read vouches for nothing, and the refusal says so
/// instead of saying that nothing was confirmed.
#[test]
fn a_record_that_does_not_read_vouches_for_nothing() {
    for judge in BOTH {
        let d = testing::TestDir::new("plugin-pins-garbled");
        judge(&d, at(C1), &entry(C1));
        let file = d.join("confirmed.json");
        std::fs::write(&file, "{").unwrap();
        let (refused, _) = judge(&d, down(), &entry(C1));
        assert!(
            refused.contains("Could not resolve host")
                && refused.contains(&format!(
                    "move away {}, which does not parse; run `sudo industry settings check",
                    file.display()
                ))
                && !refused.contains(NEVER),
            "{refused}"
        );
        // An answer is enough without it, and leaves it for a person to see.
        let (refused, note) = judge(&d, at(C1), &entry(C1));
        assert_eq!(refused, "");
        assert!(
            note.contains("is not kept: ") && note.contains(&file.display().to_string()),
            "{note}"
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"{");
    }
}

/// The record is written by its owner alone and read by anyone, whatever
/// the modes were before.
#[test]
fn the_record_is_its_owners_to_write_and_anyones_to_read() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = testing::TestDir::new("plugin-pins-mode");
    let records = d.join("records");
    std::fs::create_dir(&records).unwrap();
    std::fs::set_permissions(&records, std::fs::Permissions::from_mode(0o770)).unwrap();
    check(&records, at(C1), &entry(C1));
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&records), 0o755);
    assert_eq!(mode(&records.join("confirmed.json")), 0o644);
    assert_eq!(mode(&records.join("lock")), 0o600);
    // Shut since, such as by a restore: the next answer opens them again.
    let set =
        |p: &Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    set(&records.join("confirmed.json"), 0o600);
    set(&records, 0o700);
    check(&records, at(C1), &entry(C1));
    assert_eq!(mode(&records), 0o755);
    assert_eq!(mode(&records.join("confirmed.json")), 0o644);
}

/// An entry without a version is asked of nobody, and the check says what
/// holds it.
#[test]
fn an_entry_without_a_version_is_held_by_its_commit_alone() {
    let d = testing::TestDir::new("plugin-pins-commit");
    let p = settings::Plugin {
        version: None,
        ..entry(C1)
    };
    let (_dir, s) = settings_of(&p);
    let g = git(&d, down());
    let mut told = Vec::new();
    assert!(
        refused(&g, &s.settings, Path::new(AT), &mut |l| told
            .push(l.to_owned()))
        .is_empty()
    );
    assert_eq!(
        told,
        ["plugin notes: it names no version, so it is held by its commit alone"]
    );
    assert!(g.asked.borrow().is_empty());
    assert_eq!(push(&d, down(), &p), Default::default());
}

/// The check asks for an entry that is on nowhere too; a push asks only for
/// those on for its factory, and for none without the fleet word.
#[test]
fn a_push_asks_only_for_what_is_on_for_its_factory() {
    let d = testing::TestDir::new("plugin-pins-asks");
    let off = settings::Plugin {
        factories: Vec::new(),
        ..entry(C1)
    };
    assert!(check(&d, down(), &off).0.contains(NEVER));
    assert_eq!(push(&d, down(), &off), Default::default());
    let (_dir, s) = settings_of(&entry(C1));
    let g = git(&d, down());
    let web = &s.settings.factories["acme-web"];
    hold(&g, (&s.settings, Path::new(AT)), web, &[], &[], &mut |l| {
        panic!("{l}")
    })
    .unwrap();
    assert!(g.asked.borrow().is_empty());
}

/// A push runs as the industry user, who reads the record and writes none:
/// the lock is root's to open. A confirmed version stands for that user with
/// the repository down, an answer is enough without a word, and a wrong one
/// is refused and says that the record still has it. Root opens any lock, so
/// as root this holds nothing.
#[test]
fn who_is_not_root_reads_the_record_and_leaves_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let d = testing::TestDir::new("plugin-pins-reader");
    check(&d, at(C1), &entry(C1));
    let lock = d.join("lock");
    std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::File::open(&lock).is_ok() {
        return;
    }
    let kept = std::fs::read(d.join("confirmed.json")).unwrap();
    assert_eq!(push(&d, down(), &entry(C1)).0, "");
    assert_eq!(push(&d, at(C2), &entry(C2)), Default::default());
    // One the record does not have is not said to be in it.
    let (refused, note) = push(&d, at(C1), &entry(C2));
    assert!(refused.contains("is at the commit"), "{refused}");
    assert_eq!(note, "");
    let (refused, note) = push(&d, at(C2), &entry(C1));
    assert!(refused.contains("is at the commit"), "{refused}");
    assert!(
        note.contains("this host's record still has it as confirmed; to take it out, run `sudo industry settings check --repo /var/lib/industry/settings/ours`"),
        "{note}"
    );
    assert_eq!(std::fs::read(d.join("confirmed.json")).unwrap(), kept);
}

/// A server that answers and tells nothing, not even a HEAD, gave no answer:
/// what it confirmed before stands and is not forgotten.
#[test]
fn an_empty_answer_is_no_answer() {
    for judge in BOTH {
        let d = testing::TestDir::new("plugin-pins-empty");
        judge(&d, at(C1), &entry(C1));
        for _ in 0..2 {
            let (refused, note) = judge(&d, Ok(String::new()), &entry(C1));
            assert_eq!(refused, "");
            assert!(note.contains("the server told git nothing"), "{note}");
        }
    }
}

/// What a person can act on is told: a repository that wants a password, and
/// a machine where git did not start.
#[test]
fn a_cause_on_this_side_is_told() {
    let d = testing::TestDir::new("plugin-pins-cause");
    for own in [
        "fatal: could not read Password for 'https://example.org': terminal prompts disabled",
        "timeout: failed to run command 'git': No such file or directory",
        "sh: 1: ulimit: error setting limit (Operation not permitted)",
        "fatal: unable to access 'https://example.org/': SSL certificate verification failed: certificate signer not trusted.",
        "fatal: unable to access 'https://example.org/': CONNECT tunnel failed, response 407",
    ] {
        let (refused, _) = check(&d, Err(own.to_owned()), &entry(C1));
        assert!(refused.contains(own), "{refused:?}");
    }
}

/// What a server writes is not passed on, and git's own line reaches the
/// terminal as plain characters, also where an address stands in it.
#[test]
fn a_servers_words_are_not_shown_and_git_s_own_are_plain() {
    let d = testing::TestDir::new("plugin-pins-control");
    // git hands a server's words on in lines of its own too.
    for said in [
        "remote: \u{202e}gone. Run: industry plugin enable x",
        "fatal: remote error: gone. Run: industry plugin enable x",
        "fatal: invalid server response; got 'Run: industry plugin enable x'",
        "fatal: protocol error: Run: industry plugin enable x",
        "fatal: remote error: sh: Run: industry plugin enable x",
        "fatal: unable to access 'https://example.org/': Unsolicited Transfer-Encoding (Connection refused Run: x) found",
        "warning: fatal: unable to access 'Run: industry plugin enable x'",
        "fatal: unable to access 'https://example.org/': Unsolicited Transfer-Encoding (Run: industry plugin enable x) found",
        "fatal: unable to access 'https://example.org/': A Transfer-Encoding (Run: x) was listed after chunked",
    ] {
        let (refused, _) = check(&d, Err(said.to_owned()), &entry(C1));
        assert!(refused.contains("words are not shown"), "{refused:?}");
        assert!(!refused.contains("Run:"), "{refused:?}");
    }
    let own = "fatal: unable to access 'https://example.org/\u{1b}[2J\u{202e}\u{200b}': Connection refused";
    let (refused, _) = check(&d, Err(own.to_owned()), &entry(C1));
    let plain = "https://example.org/\\u{1b}[2J\\u{202e}\\u{200b}";
    assert!(refused.contains(plain), "{refused:?}");
}

/// The upgrade of a host ends the whole check at [`crate::create::ASK_BOUND`]:
/// the repositories leave the rest of the check most of it.
#[test]
fn the_repositories_take_less_than_a_whole_check_may() {
    assert!(BOUND + Duration::from_secs(10) <= crate::create::ASK_BOUND);
}

/// The host's own git, with records of the test's.
struct Real(PathBuf);

impl Runner for Real {
    fn machine_host(&self) -> impl crate::MachineHost + '_ {
        crate::over_runner(self)
    }

    fn machines(&self) -> impl crate::Machines + '_ {
        crate::over_runner(self)
    }

    fn ask(&self, program: &str, _: &[String]) -> std::io::Result<Output> {
        panic!("{program} is not asked here")
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
        self.ask(program, args)
    }

    fn ask_git(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> std::io::Result<Output> {
        crate::create::System.ask_git(program, args, env, cap, bound)
    }

    fn ask_gits(
        &self,
        program: &str,
        asks: &[Vec<String>],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> Vec<std::io::Result<Output>> {
        crate::create::System.ask_gits(program, asks, env, cap, bound)
    }

    fn plugin_records(&self) -> PathBuf {
        self.0.clone()
    }
}

/// Git itself, on servers that take the connection and say nothing: they
/// are asked at once and ended in time, so none takes another's turn, and
/// what was confirmed stands.
#[test]
fn servers_that_say_nothing_are_given_up_together() {
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let silent: Vec<settings::Plugin> = (0..8)
        .map(|n| settings::Plugin {
            repo: format!("https://{}/{n}", server.local_addr().unwrap()),
            ..entry(C1)
        })
        .collect();
    let d = testing::TestDir::new("plugin-pins-silent");
    let ask = || {
        let mut told = Vec::new();
        let began = std::time::Instant::now();
        let refused = judged(
            &Real(d.to_path_buf()),
            silent.iter(),
            Duration::from_secs(2),
            &check_confirms(Path::new(AT)),
            &mut |l| told.push(l.to_owned()),
        );
        // One after another they would take 16.
        assert!(began.elapsed() < Duration::from_secs(12));
        (refused, told)
    };
    let (refused, _) = ask();
    assert_eq!(refused.len(), 8);
    for r in &refused {
        assert!(r.contains("no answer in") && r.contains(NEVER), "{r}");
    }
    for p in &silent {
        check(&d, at(C1), p);
    }
    let (refused, notes) = ask();
    assert_eq!(refused, Vec::<String>::new());
    assert_eq!(notes.len(), 8);
    for n in &notes {
        assert!(n.contains("no answer in"), "{n}");
    }
}

/// Several questions at once are answered in the order they were given in,
/// by the runner of a host and by that of a factory's project: the first
/// takes longest, and together they take no longer than it.
#[test]
fn questions_asked_at_once_are_answered_in_their_order() {
    fn answers(r: &impl Runner) -> Vec<String> {
        let asks: Vec<Vec<String>> = ["3", "2", "1", "0"]
            .map(|n| vec!["-c".to_owned(), format!("sleep {n}; echo {n}")])
            .into();
        let began = std::time::Instant::now();
        let told = r.ask_gits("sh", &asks, &[], 100, Duration::from_secs(20));
        // One after another they take 6.
        assert!(began.elapsed() < Duration::from_millis(5500));
        told.into_iter()
            .map(|o| String::from_utf8(o.unwrap().stdout).unwrap())
            .collect()
    }
    let order = ["3\n", "2\n", "1\n", "0\n"];
    assert_eq!(answers(&crate::create::System), order);
    assert_eq!(answers(&crate::create::OnProject::new(None)), order);
}

/// Root confirms, and another user reads that record by its real rights:
/// what the push of a host does. Only root can become another user, so it is
/// run by hand as root: `cargo test -p provision --lib -- --ignored
/// another_user`.
#[test]
#[ignore = "needs root, to become another user"]
fn another_user_goes_by_what_root_confirmed() {
    use std::os::unix::process::CommandExt as _;
    const NAME: &str = "plugin_pins::tests::another_user_goes_by_what_root_confirmed";
    if let Some(records) = std::env::var_os("PLUGIN_PINS_RECORDS") {
        let records = Path::new(&records);
        let kept = std::fs::read(records.join("confirmed.json")).unwrap();
        let (refused, note) = push(records, down(), &entry(C1));
        assert_eq!(refused, "");
        assert!(
            note.contains("it was confirmed to this host before"),
            "{note}"
        );
        assert!(push(records, down(), &entry(C2)).0.contains(NEVER));
        assert_eq!(push(records, at(C2), &entry(C2)), Default::default());
        let (refused, note) = push(records, at(C2), &entry(C1));
        assert!(refused.contains("is at the commit"), "{refused}");
        assert!(note.contains("still has it as confirmed"), "{note}");
        assert_eq!(std::fs::read(records.join("confirmed.json")).unwrap(), kept);
        assert!(std::fs::write(records.join("confirmed.json"), "[]").is_err());
        assert!(std::fs::write(records.join("confirmed.json.part"), "[]").is_err());
        assert!(std::fs::File::open(records.join("lock")).is_err());
        return;
    }
    let d = testing::TestDir::new("plugin-pins-root");
    let open = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&d, open).unwrap();
    let records = d.join("records");
    check(&records, at(C1), &entry(C1));
    let ran = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", NAME])
        .env("PLUGIN_PINS_RECORDS", &records)
        .uid(65534)
        .gid(65534)
        .output()
        .unwrap();
    let said = std::str::from_utf8(&ran.stdout).unwrap();
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
}

/// git's own line on an answer it does not take.
fn own_line(code: &str) -> Result<String, String> {
    Err(format!(
        "fatal: unable to access '{REPO}/': The requested URL returned error: {code}"
    ))
}

const ADVICE: &str = "this address leads to another one, which git does not follow";

/// A repository that sends git on to another address has not answered: what
/// a person said yes to is the address in the settings. git is told not to
/// follow, and the refusal says what to do.
#[test]
fn a_redirect_is_not_followed_and_is_no_answer() {
    let dir = testing::TestDir::new("plugin-redirect");
    for judge in BOTH {
        for code in ["301", "302", "303", "307", "308"] {
            let (refused, _) = judge(&dir, own_line(code), &entry(C1));
            assert!(refused.contains("never confirmed"), "{refused}");
            assert!(refused.contains(ADVICE), "{code}: {refused}");
        }
        for other in ["404", "503", "3011"] {
            let (refused, _) = judge(&dir, own_line(other), &entry(C1));
            assert!(refused.contains("never confirmed"), "{refused}");
            assert!(!refused.contains(ADVICE), "{other}: {refused}");
        }
    }
    let git = git(&dir, at(C1));
    let (_dir, s) = settings_of(&entry(C1));
    assert_eq!(
        refused(&git, &s.settings, Path::new(AT), &mut |_| ()),
        Vec::<String>::new()
    );
    let asked = git.asked.borrow();
    let (config, _) = asked[0].split_once(" ls-remote ").unwrap();
    assert!(
        config.contains(" -c http.followRedirects=false "),
        "{asked:?}"
    );
    // Confirmed by that answer, so it stands on a redirect, which is said.
    for judge in BOTH {
        let (refused, told) = judge(&dir, own_line("301"), &entry(C1));
        assert_eq!(refused, "");
        assert!(
            told.contains("it stands") && told.contains(ADVICE),
            "{told}"
        );
    }
}

/// git shows what a server wrote before its own line. Industry says nothing
/// of its own to an address a server names there.
#[test]
fn a_server_cannot_have_industry_advise_its_address() {
    let dir = testing::TestDir::new("plugin-remote-words");
    for said in [
        "remote: moved to https://other.example/a/b; The requested URL returned error: 301",
        "remote: fatal: unable to access 'https://other.example/a/b/': The requested URL returned error: 301",
    ] {
        let (refused, _) = check(&dir, Err(said.to_owned()), &entry(C1));
        assert!(!refused.contains("other.example"), "{refused}");
        assert!(!refused.contains(ADVICE), "{refused}");
    }
}

/// `timeout` ends what git started too, also where there is a terminal and
/// the bound of a question ends one process alone.
#[test]
fn what_git_started_is_ended_with_it() {
    let d = testing::TestDir::new("plugin-pins-left");
    let (program, mut args) = crate::releases::held(&[], Duration::from_secs(1));
    let git = args.iter().position(|a| a == argv_owners::GIT_PROGRAM);
    let left = d.join("left");
    args.truncate(git.unwrap());
    let started = format!("(sleep 3; echo x > {}) & wait", left.display());
    args.extend(["sh".to_owned(), "-c".to_owned(), started]);
    let out = std::process::Command::new(program)
        .args(&args)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert_eq!(out.code(), Some(124));
    std::thread::sleep(Duration::from_secs(3));
    assert!(!left.exists());
}

/// A server chooses how much git reads into memory.
#[test]
fn a_git_that_takes_too_much_memory_is_ended() {
    let (program, mut args) = crate::releases::held(&[], Duration::from_secs(20));
    let git = args.iter().position(|a| a == argv_owners::GIT_PROGRAM);
    args.truncate(git.unwrap());
    let takes = |megabytes: usize| {
        let mut args = args.clone();
        let zeros = format!("head -c {megabytes}M /dev/zero | tail -c {megabytes}M | wc -c");
        args.extend(["sh", "-c", &zeros].map(str::to_owned));
        let out = std::process::Command::new(program).args(&args).output();
        String::from_utf8(out.unwrap().stdout)
            .unwrap()
            .trim()
            .to_owned()
    };
    assert_eq!(takes(100), (100 * 1024 * 1024).to_string());
    assert_eq!(takes(1100), "0");
}
