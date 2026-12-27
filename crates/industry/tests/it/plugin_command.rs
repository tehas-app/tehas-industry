//! `industry plugin list` and `industry plugin disable`, on a clone of the
//! settings repository (#3232).

use std::process::{Command, Output};

use testing::TestDir;

/// A clone of the example's settings with `notes`, on for `acme-web`, and
/// `memo`, held by its commit alone and on for none. The factory is at a
/// release that runs plugins.
fn clone() -> TestDir {
    clone_at("v2.2.1")
}

/// [`clone`] with the factory at the release `tag`.
fn clone_at(tag: &str) -> TestDir {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = TestDir::new("industry-plugin-command");
    testing::copy_example(&example, &dir, settings::adapter_cert_set);
    let toml = dir.join("industry.toml");
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let text = std::fs::read_to_string(&toml).unwrap()
        + &format!(
            r#"
[[plugin]]
name = "notes"
repo = "https://example.org/notes"
version = "1.2.0"
commit = "{commit}"
ceiling = "view"
grants = "view"
factories = ["acme-web"]

[[plugin]]
name = "memo"
repo = "https://example.org/memo"
commit = "{commit}"
ceiling = "view"
"#
        );
    std::fs::write(&toml, text).unwrap();
    let change = settings::FactoryChange {
        tag: Some(tag.to_owned()),
        ..Default::default()
    };
    settings::set(&dir, "acme-web", &change).unwrap();
    dir
}

fn plugin(repo: &TestDir, words: &[&str]) -> (Option<i32>, String, String) {
    let Output {
        status,
        stdout,
        stderr,
    } = Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("plugin")
        .args(words)
        .arg("--repo")
        .arg(repo.path())
        .output()
        .unwrap();
    (
        status.code(),
        String::from_utf8(stdout).unwrap(),
        String::from_utf8(stderr).unwrap(),
    )
}

#[test]
fn the_list_says_each_version_and_where_it_is_on() {
    let (code, out, err) = plugin(&clone(), &["list"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        out,
        "NAME   VERSION  COMMIT        ON FOR\n\
         notes  1.2.0    0123456789ab  acme-web\n\
         memo   -        0123456789ab  -\n"
    );
    assert_eq!(
        err,
        "industry: this release of industry gives no factory a plugin yet\n"
    );
}

#[test]
fn a_disable_says_what_it_changed_and_what_comes_next() {
    let repo = clone();
    let (code, _, err) = plugin(&repo, &["disable", "notes", "--factory", "acme-web"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(err.contains("plugin notes: off for acme-web"), "{err}");
    assert!(err.contains("open a pull request"), "{err}");
    // The kit has no word for plugins yet, so no step is named: a drain and
    // a create of the factory would change nothing.
    assert!(err.contains("gives no factory a plugin yet"), "{err}");
    assert!(!err.contains("sudo"), "{err}");
    let (_, out, _) = plugin(&repo, &["list"]);
    assert!(out.contains("notes  1.2.0    0123456789ab  -\n"), "{out}");
    // Again, there is nothing to do and nothing to review.
    let (code, _, err) = plugin(&repo, &["disable", "notes", "--all"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        err,
        "industry: plugin notes: off already; nothing changed\n"
    );
}

/// Where it goes off is said, never guessed: a disable names its factories
/// or says all.
#[test]
fn a_disable_that_does_not_say_where_is_a_usage() {
    let repo = clone();
    let was = std::fs::read(repo.join("industry.toml")).unwrap();
    for words in [
        &["disable", "notes"][..],
        &["disable", "--all"],
        &["disable", "notes", "memo", "--all"],
        &["remove", "notes", "--all"],
        &["disable", "notes", "--all", "--factory", "acme-web"],
        &["list", "notes"],
        &["list", "--all"],
        &["list", "--factory", "acme-web"],
    ] {
        assert_eq!(plugin(&repo, words).0, Some(64), "{words:?}");
    }
    assert_eq!(std::fs::read(repo.join("industry.toml")).unwrap(), was);
}

#[test]
fn a_disable_of_a_name_the_settings_do_not_have_changes_nothing() {
    let repo = clone();
    let (code, _, err) = plugin(&repo, &["disable", "nots", "--all"]);
    assert_eq!(code, Some(78), "{err}");
    assert!(err.contains("it lists notes, memo"), "{err}");
}

/// `enable` and `update` say where and what, and take a full commit alone for
/// a yes. `update` turns nothing on.
#[test]
fn an_enable_or_update_that_does_not_say_what_is_a_usage() {
    let repo = clone();
    let commit = "0123456789abcdef0123456789abcdef01234567";
    for words in [
        &["enable", "notes"][..],
        &["enable", "--all"],
        &["enable", "notes", "--all", "--factory", "acme-web"],
        &["enable", "notes", "--all", "--yes", "0123456789ab"],
        &["enable", "notes", "--all", "--yes"],
        &[
            "enable",
            "notes",
            "--all",
            "--version",
            "1.2.0",
            "--version",
            "1.3.0",
        ],
        &["enable", "notes", "--all", "--clone"],
        &["enable", "notes", "--all", "--clone", "a", "--clone", "b"],
        &["update", "notes"],
        &["update", "--version", "1.3.0"],
        &["update", "notes", "--version", "1.3.0", "--all"],
        &[
            "update",
            "notes",
            "--version",
            "1.3.0",
            "--factory",
            "acme-web",
        ],
        &[
            "update",
            "notes",
            "--version",
            "1.3.0",
            "--from",
            "https://example.org/a",
        ],
        &[
            "update",
            "notes",
            "--version",
            "1.3.0",
            "--yes",
            commit,
            "--yes",
            commit,
        ],
    ] {
        assert_eq!(plugin(&repo, words).0, Some(64), "{words:?}");
    }
}

/// What the settings answer needs no repository: on already is a good end,
/// and a refusal ends 1 with nothing written.
#[test]
fn an_enable_the_settings_answer_asks_nobody() {
    let repo = clone();
    let was = std::fs::read(repo.join("industry.toml")).unwrap();
    let (code, _, err) = plugin(&repo, &["enable", "notes", "--all"]);
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        err,
        "industry: plugin notes: on already for acme-web\nindustry: nothing changed\n"
    );
    for (words, why) in [
        (
            &["enable", "memo", "--all"][..],
            "`industry plugin update` gives it one",
        ),
        (&["enable", "clock", "--all"], "a new one needs --from"),
        (
            &["enable", "notes", "--factory", "nowhere"],
            "no factory \"nowhere\" in the settings",
        ),
        (
            &["update", "clock", "--version", "1.0.0"],
            "has no [[plugin]] \"clock\"",
        ),
    ] {
        let (code, _, err) = plugin(&repo, words);
        assert_eq!(code, Some(1), "{err}");
        assert!(err.contains(why), "{err}");
    }
    assert_eq!(std::fs::read(repo.join("industry.toml")).unwrap(), was);
    std::fs::write(repo.join("industry.toml"), "[[plugin]]\n").unwrap();
    assert_eq!(plugin(&repo, &["enable", "notes", "--all"]).0, Some(78));
}

/// A folder with a `git` that finds `https://example.org/clock` in a
/// repository there, with v0.1.0 of a plugin that asks for `product`.
fn clock() -> TestDir {
    let dir = TestDir::new("industry-plugin-clock");
    let repo = dir.join("repo");
    std::fs::create_dir(&repo).unwrap();
    let manifest = r#"{"plugin": 2, "spec": "2.0.0-r8", "name": "clock", "label": "Clock", "asks": ["product"]}"#;
    std::fs::write(repo.join("tehas-plugin.json"), manifest).unwrap();
    for args in [
        &["init", "--quiet"][..],
        &["add", "--all"],
        &["commit", "--quiet", "--no-gpg-sign", "-m", "x"],
        &["tag", "v0.1.0"],
    ] {
        let ok = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(args)
            .current_dir(&repo)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .unwrap();
        assert!(ok.success(), "{args:?}");
    }
    std::fs::create_dir(dir.join("bin")).unwrap();
    testing::write_exe(
        &dir.join("bin/git"),
        &format!(
            "#!/bin/sh\nPATH=${{PATH#*:}}\nexec git -c protocol.file.allow=always -c 'url.file://{}.insteadOf=https://example.org/clock' \"$@\"\n",
            repo.display()
        ),
    );
    dir
}

/// `--clone` reaches both commands: the clone is read, with no answer from
/// the network, and the yes is still a person's.
#[test]
fn a_clone_is_read_by_enable_and_update() {
    let (repo, clock) = (clone(), clock());
    let was = std::fs::read(repo.join("industry.toml")).unwrap();
    let at = clock.join("repo");
    let at = at.to_str().unwrap();
    let new = ["--version", "0.1.0", "--from", "https://example.org/clock"];
    let enable = [&["enable", "clock", "--all", "--clone", at], &new[..]].concat();
    let (code, _, err) = plugin(&repo, &enable);
    assert_eq!(code, Some(1), "{err}");
    assert!(
        err.contains("that v0.1.0 is this commit is the clone's own word"),
        "{err}"
    );
    assert!(err.contains("nobody can answer here"), "{err}");
    let update = ["update", "notes", "--version", "9.9.9", "--clone", at];
    let (code, _, err) = plugin(&repo, &update);
    assert_eq!(code, Some(1), "{err}");
    assert!(err.contains("has no tag v9.9.9"), "{err}");
    assert_eq!(std::fs::read(repo.join("industry.toml")).unwrap(), was);
}

/// What `enable clock` comes to in `repo`, with a terminal for its standard
/// input, its standard error or both: `early` is typed before it starts and
/// `answer` once it has asked. Returns the exit status and what it wrote on
/// standard error.
fn on_a_terminal(
    repo: &TestDir,
    (input, error): (bool, bool),
    early: &str,
    answer: &str,
) -> (Option<i32>, String) {
    use std::io::{Read as _, Write as _};
    use std::process::Stdio;
    let clock = clock();
    let path = std::env::var("PATH").unwrap();
    let pty = nix::pty::openpty(None, None).unwrap();
    let mut typed = std::fs::File::from(pty.master);
    let end = || Stdio::from(pty.slave.try_clone().unwrap());
    typed.write_all(early.as_bytes()).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["plugin", "enable", "clock", "--all", "--version", "0.1.0"])
        .args(["--from", "https://example.org/clock", "--repo"])
        .arg(repo.path())
        .env("PATH", format!("{}:{path}", clock.join("bin").display()))
        .stdin(if input { end() } else { Stdio::piped() })
        .stderr(if error { end() } else { Stdio::piped() })
        .spawn()
        .unwrap();
    drop(pty.slave);
    if let Some(mut pipe) = child.stdin.take() {
        // It may have ended before it is written to.
        let _ = pipe.write_all(answer.as_bytes());
    }
    let mut said = Vec::new();
    if let Some(mut pipe) = child.stderr.take() {
        pipe.read_to_end(&mut said).unwrap();
    } else {
        // A terminal that nobody holds any more ends in an error.
        let mut part = [0; 1024];
        while let Ok(n @ 1..) = typed.read(&mut part) {
            said.extend(&part[..n]);
            if input && said.ends_with(b"Type yes: ") {
                typed.write_all(answer.as_bytes()).unwrap();
            }
        }
    }
    let code = child.wait().unwrap().code();
    (code, String::from_utf8(said).unwrap())
}

/// A factory at a release before plugins is given none, whatever is answered,
/// and is named with its release and the ways out (#3382).
#[test]
fn a_factory_before_plugins_is_given_none() {
    let repo = clone_at("v2.0.0-rc.1");
    let was = std::fs::read(repo.join("industry.toml")).unwrap();
    let (code, err) = on_a_terminal(&repo, (true, true), "", "yes\n");
    assert_eq!(code, Some(1), "{err}");
    let why = "industry: nothing is written, as this cannot be given:\n\
         industry: factory acme-web is at tehas v2.0.0-rc.1, which runs no plugins; tehas 2.1 and later do\n\
         industry: upgrade each factory named here first, or leave those out: --factory names the others";
    assert!(err.replace('\r', "").contains(why), "{err}");
    assert!(!err.contains("changed in industry.toml"), "{err}");
    assert_eq!(std::fs::read(repo.join("industry.toml")).unwrap(), was);
}

/// Where nobody can see what is shown, or nobody types, a `yes` is nobody's:
/// what is shown is shown, and nothing is written.
#[test]
fn a_yes_with_half_a_terminal_is_none() {
    let repo = clone();
    let was = std::fs::read(repo.join("industry.toml")).unwrap();
    for ends in [(true, false), (false, true), (false, false)] {
        let (code, err) = on_a_terminal(&repo, ends, "", "yes\n");
        assert_eq!(code, Some(1), "{ends:?}: {err}");
        assert!(err.contains("it asks for product: "), "{ends:?}: {err}");
        assert!(err.contains("nobody can answer here"), "{ends:?}: {err}");
    }
    assert_eq!(std::fs::read(repo.join("industry.toml")).unwrap(), was);
}

/// Only `yes`, typed after the question, is a yes.
#[test]
fn only_a_yes_after_the_question_is_one() {
    let repo = clone();
    let was = std::fs::read(repo.join("industry.toml")).unwrap();
    for (early, answer) in [
        ("", "y\n"),
        ("", "YES\n"),
        ("", " yes\n"),
        ("", "\n"),
        ("yes\n", "\n"),
    ] {
        let (code, err) = on_a_terminal(&repo, (true, true), early, answer);
        assert_eq!(code, Some(1), "{early:?} {answer:?}: {err}");
        assert!(err.contains("the answer was not yes"), "{answer:?}: {err}");
    }
    assert_eq!(std::fs::read(repo.join("industry.toml")).unwrap(), was);
    let (code, err) = on_a_terminal(&repo, (true, true), "", "yes\n");
    assert_eq!(code, Some(0), "{err}");
    assert!(
        err.contains("plugin clock: changed in industry.toml"),
        "{err}"
    );
    let now = std::fs::read_to_string(repo.join("industry.toml")).unwrap();
    assert!(now.contains("name = \"clock\""), "{now}");
}

/// What a factory still needs is said by the words of the kit that industry
/// carries: from the pull that brings the fleet word on, and not before.
#[test]
fn what_a_factory_needs_is_said_once_plugins_reach_one() {
    let (code, _, err) = plugin(&clone(), &["enable", "notes", "--factory", "acme-web"]);
    assert_eq!(code, Some(0), "{err}");
    assert!(err.contains("nothing changed"), "{err}");
    let fleet = factory_api::kit_words().contains(&factory_api::PLUGIN_FLEET);
    let line = "factories/acme-web/instance.env has the line TEHAS_PLUGIN=on";
    assert_eq!(err.contains(line), fleet, "{err}");
}
