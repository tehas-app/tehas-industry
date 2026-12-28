//! `industry factory create --replace-app-key`: the host's key of the
//! adapter's app in the place of the factory's own, and the comparison of the
//! two. The scripts of the App key run for real, on a folder of the
//! test that holds the fake machine's files.

use super::*;
use provision::lifecycle::Stop;
use provision::{
    AppKeyBeside as Beside, CONFIG_PLAIN_SH, KEY_NAMED_SH, KEY_SUM_SH, KEYS_PLAIN_SH,
    TOKENS_GONE_SH, app_key_beside, app_key_read_at,
};
use std::io::{BufRead as _, Write as _};

/// The key a factory held before, made up: no key at all, and nothing reads it.
const BEFORE: &str = "the key of before\n";
const STATE: &str = "/home/tehas/tehas/state";
const KEPT: &str = "/home/tehas/.config/tehas/industry-kept";
const KEYS: [&str; 2] = ["github-app.pem", "adapter-app.pem"];
const AGAIN: &str = "sudo industry factory create acme-web --replace-app-key";

/// Whether `run` is a script of the App key.
pub(super) fn is_script(run: &Run) -> bool {
    let scripts = [
        CONFIG_PLAIN_SH,
        KEYS_PLAIN_SH,
        KEY_NAMED_SH,
        KEY_SUM_SH,
        TOKENS_GONE_SH,
    ];
    matches!(run.cmd.args(), [flag, script, ..] if flag == "-c" && scripts.contains(&script.as_str()))
}

/// `run`, a script of the App key, in a folder that holds `files` and what
/// `odd` puts there; what it took away or made is so in `files` after.
pub(super) fn really(odd: Option<fn(&Path)>, files: &mut Files, run: &Run, stdin: &[u8]) -> Ran {
    let root = testing::TestDir::new("app-key");
    let here = |p: &str| root.join(p.trim_start_matches('/'));
    for dir in [CONFIG, STATE] {
        std::fs::create_dir_all(here(dir)).unwrap();
    }
    let ours = |p: &str| p.starts_with(CONFIG) || p.starts_with(STATE);
    for (path, bytes) in files.iter().filter(|(p, _)| ours(p.as_str())) {
        let at = here(path.as_str());
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, bytes).unwrap();
    }
    if let Some(odd) = odd {
        odd(&here("/home/tehas"));
    }
    let home = here("/home/tehas").display().to_string();
    let args = run.cmd.args().iter().map(|a| match a.as_str() {
        // The wait for a lock.
        "60" => "1".to_owned(),
        a => a.replace("/home/tehas", &home),
    });
    let mut child = Command::new(run.cmd.program())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // One that ends before it reads closes the pipe.
    let _ = child.stdin.take().unwrap().write_all(stdin);
    let out = child.wait_with_output().unwrap();
    files.retain(|p, _| !ours(p.as_str()) || here(p.as_str()).symlink_metadata().is_ok());
    ran(
        out.status.code().unwrap_or(1),
        &out.stdout,
        &String::from_utf8_lossy(&out.stderr),
    )
}

/// A factory of `tag` on the key's path that holds [`BEFORE`] in each of
/// `keys`, with tokens made with it and the logins that people gave.
pub(super) fn holding(d: &Dirs, tag: &str, keys: &[&str]) -> (Fake, settings::Settings) {
    let (fake, s) = off_the_path_at(d, tag);
    for k in keys {
        fake.file(&format!("{CONFIG}/{k}"), BEFORE);
    }
    for folder in ["github", "github-cycle", "adapter-session", "git-push"] {
        for token in ["token", "token.expires", "token.app", "token.new"] {
            fake.file(&format!("{STATE}/{folder}/{token}"), "of before\n");
        }
        fake.file(&format!("{STATE}/{folder}/installation"), "acme 1\n");
        fake.file(&format!("{STATE}/{folder}/lock"), "");
    }
    fake.file(&format!("{STATE}/github/login"), "acme-industry[bot]\n");
    for login in ["github-logins/alice", "adapter-logins/bob"] {
        fake.file(&format!("{STATE}/{login}/token"), "a person's\n");
    }
    (fake, s)
}

fn api(tag: &str) -> String {
    serde_json::json!({"api": 1, "tehas": tag, "repo": "acme/web", "features": []}).to_string()
}

/// The factory's own answers: drained, and at `tag`.
pub(super) fn at_rest(tag: &str) -> Answers {
    Answers::drained(&[]).says("api --json", 0, &api(tag))
}

/// The whole command with the flag, each line it says given to `heard`.
pub(super) fn replace_with(
    fake: &Fake,
    factory: &Answers,
    d: &Dirs,
    s: &settings::Settings,
    heard: impl FnMut(&str),
) -> Result<(), Stop> {
    let target = provision::lifecycle::Create {
        repo: &d.repo,
        secrets: &d.secrets,
        name: "acme-web",
        industry_version: INDUSTRY_VERSION,
        replace_app_key: true,
    };
    let mut heard = heard;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(provision::lifecycle::create_factory(
            fake, factory, s, target, &mut heard,
        ))
}

/// [`replace_with`] of a factory at rest, and all that was said.
fn replace(fake: &Fake, d: &Dirs, s: &settings::Settings) -> (Result<(), Stop>, Vec<String>) {
    let mut said = Vec::new();
    let factory = at_rest(&s.factories["acme-web"].tag);
    let done = replace_with(fake, &factory, d, s, |l| said.push(l.to_owned()));
    (done, said)
}

fn why(done: Result<(), Stop>) -> String {
    match done.expect_err("the create stops") {
        Stop::Settings(e) | Stop::Usage(e) | Stop::Failed(e) => e,
    }
}

/// The key files the machine holds, by name.
fn keys_held(fake: &Fake) -> Vec<(String, String)> {
    let name = |p: &str| p.strip_prefix(&format!("{CONFIG}/")).unwrap().to_owned();
    let all = fake.files_under(CONFIG).into_iter();
    all.map(|(p, t)| (name(&p), t))
        .filter(|(p, _)| p.contains(".pem"))
        .collect()
}

/// The tokens on the machine that are not a person's.
fn tokens_held(fake: &Fake) -> Vec<String> {
    let files = fake.files_under(STATE).into_iter().map(|(p, _)| p);
    files
        .filter(|p| p.contains("/token") && !p.contains("-logins/"))
        .collect()
}

/// Whether anything of the machine was changed: a file put, a push, or a
/// command that does more than look.
fn changed(fake: &Fake) -> Vec<String> {
    let looks = |run: &Run| {
        let args = run.cmd.args();
        let line = command_line(run);
        let only = [
            "find ",
            "test ",
            "id ",
            "true",
            "readlink ",
            "cat ",
            "ls ",
            "getent ",
        ];
        only.iter().any(|p| line.starts_with(p))
            || line.starts_with("systemctl show ")
            || line.contains(provision::create::LEFT_SH)
            || (is_script(run) && (args[1] != TOKENS_GONE_SH || args[3] == "look"))
    };
    let calls = fake.port.calls().into_iter();
    calls
        .filter(|c| match c {
            Call::Exec(_, run, _) => !looks(run),
            c => !c.is_read(),
        })
        .map(|c| told(&c))
        .collect()
}

/// The key goes into each of the two files the factory has and into no other,
/// renamed into place; then each token made with the key before goes, and the
/// logins stay; then setup runs, never with its force. Nothing is left aside.
#[test]
fn the_new_key_goes_into_each_key_file_there_is_and_the_tokens_go() {
    for (tag, there) in [
        ("v2.1.0", &KEYS[..1]),
        ("v2.2.0", &KEYS[..]),
        ("v2.2.0", &KEYS[1..]),
        ("v2.3.0", &KEYS[..1]),
        ("v2.2.0", &[][..]),
    ] {
        let d = Dirs::new();
        let (fake, s) = holding(&d, tag, there);
        let (done, said) = replace(&fake, &d, &s);
        let context = format!("{tag}, {there:?}: {said:#?}");
        assert_eq!(done, Ok(()), "{context}");
        let mut want: Vec<_> = there
            .iter()
            .map(|n| ((*n).to_owned(), APP_KEY.to_owned()))
            .collect();
        want.sort();
        assert_eq!(keys_held(&fake), want, "{context}");
        assert_eq!(tokens_held(&fake), [""; 0], "{context}");
        let state = fake.files_under(STATE);
        for stays in [
            "github/login",
            "github/installation",
            "github-logins/alice/token",
        ] {
            assert!(
                state.iter().any(|(p, _)| p.ends_with(stays)),
                "{stays}: {context}"
            );
        }
        assert!(fake.paths().iter().all(|p| !p.contains("industry-kept")));
        let calls = fake.calls();
        let turn = |part: &str| call_at(&calls, part);
        let setup = turn(SETUP);
        let drop = turn(&format!("key drop 60 {STATE}"));
        assert!(!calls[setup].contains("--force"), "{}", calls[setup]);
        for n in there {
            let put = turn(&format!(
                "port put acme-web{CONFIG}/{n} as tehas:tehas mode 0600"
            ));
            assert!(turn(": cp -a --") < put && put < drop, "{context}");
        }
        assert!(drop < setup, "{context}");
        if there.len() == 2 {
            let put = |n: &str| turn(&format!("port put acme-web{CONFIG}/{n} "));
            assert!(put(KEYS[0]) < put(KEYS[1]), "the file read first goes last");
        }
        let last = "acme-web has this host's key of the adapter's app now, and the tokens made \
                    with the one before are dropped";
        assert!(said.iter().any(|l| l == last), "{context}");
    }
}

type Change = fn(&Dirs, &mut settings::Settings, &Fake);

/// Each reason not to begin, found before anything is changed, with its exit
/// and what a person does about it.
#[test]
fn each_refusal_comes_before_anything_is_changed() {
    let line = |d: &Dirs, line: &str| {
        let at = d.repo.join("factories/acme-web/instance.env");
        std::fs::write(at, format!("{ENV}{line}\n")).unwrap();
    };
    const FACTORY: fn(&str) -> Answers = at_rest;
    let person = r#"{"api":1,"state":"ok","cycles":0,"plan":true,"reason":"by ops"}"#;
    let cases: Vec<(&str, Change, Answers, u8, &str)> = vec![
        (
            "gateway",
            |d, s, _| d.client().give(s.factories.get_mut("acme-web").unwrap()),
            FACTORY("v2.2.0"),
            64,
            "it reaches the code host through the gateway and holds no key",
        ),
        (
            "checkout",
            |_, s, _| {
                let settings::Backend::Incus { source, .. } = &mut s.backend;
                *source = settings::Source::Checkout {
                    platform: "/srv/platform".to_owned(),
                };
            },
            FACTORY("v2.2.0"),
            64,
            "for a factory installed from a release",
        ),
        (
            "no machine",
            |_, _, f| {
                f.port.machine(&target(), Presence::Missing);
            },
            FACTORY("v2.2.0"),
            1,
            "it has no machine",
        ),
        (
            "stopped",
            |_, _, f| {
                f.port.machine(&target(), Presence::Stopped);
            },
            FACTORY("v2.2.0"),
            1,
            "sudo industry factory start acme-web",
        ),
        (
            "another release",
            |_, _, _| {},
            FACTORY("v2.2.0").says("api --json", 0, &api("v2.1.9")),
            1,
            "it runs v2.1.9, and its factory.toml names v2.2.0",
        ),
        (
            "no drain",
            |_, _, _| {},
            FACTORY("v2.2.0").says("limit --json", 0, r#"{"api":1,"state":"none"}"#),
            1,
            "Next: sudo industry factory drain acme-web",
        ),
        (
            "a person's limit",
            |_, _, _| {},
            FACTORY("v2.2.0").says("limit --json", 0, person),
            1,
            "by ops",
        ),
        (
            "a cycle",
            |_, _, _| {},
            FACTORY("v2.2.0").says(
                "drain --wait 5 --json",
                3,
                r#"{"api":1,"drained":false,"running":[7],"limit":{"state":"ok","cycles":0,"plan":false,"reason":"draining"}}"#,
            ),
            1,
            "cycles still run",
        ),
        (
            "kept files",
            |_, _, f| f.file(&format!("{KEPT}/env"), "of a run before\n"),
            FACTORY("v2.2.0"),
            1,
            "holds previous files that a create or an upgrade kept",
        ),
        (
            "a key file that the machine's settings name",
            |_, _, f| {
                let own = "TEHAS_REPO=acme/web\nexport TEHAS_ADAPTER_APP_KEY=/srv/key.pem\n";
                f.file(LIVE_ENV, own);
            },
            FACTORY("v2.2.0"),
            78,
            "the instance.env on its machine names a key file of the factory's own",
        ),
        (
            "machine settings that read in another file",
            |_, _, f| f.file(LIVE_ENV, "TEHAS_REPO=acme/web\n. /srv/more.env\n"),
            FACTORY("v2.2.0"),
            78,
            "names a key file of its own is not known",
        ),
        (
            "machine settings with a zero byte",
            |_, _, f| f.file(LIVE_ENV, "A=1\0\nTEHAS_ADAPTER_APP_KEY=/srv/key.pem\n"),
            FACTORY("v2.2.0"),
            78,
            "names a key file of its own is not known",
        ),
        (
            "a linked config folder",
            |_, _, f| {
                f.guest.lock().unwrap().odd = Some(|home| {
                    let at = home.join(".config/tehas");
                    std::fs::rename(&at, home.join("elsewhere")).unwrap();
                    std::os::unix::fs::symlink(home.join("elsewhere"), at).unwrap();
                });
            },
            FACTORY("v2.2.0"),
            1,
            "its ~/.config/tehas is a link, or no folder that its user owns",
        ),
        (
            "the client's kept files",
            |_, _, f| f.file("/etc/tehas/upstream-kept/tehas/client.pem", "of a run before\n"),
            FACTORY("v2.2.0"),
            1,
            "/etc/tehas/upstream-kept on acme-web holds previous files",
        ),
        (
            "a linked key",
            |_, _, f| {
                f.guest.lock().unwrap().odd = Some(|home| {
                    let at = home.join(".config/tehas/adapter-app.pem");
                    std::fs::remove_file(&at).unwrap();
                    std::os::unix::fs::symlink("/etc/hostname", at).unwrap();
                });
            },
            FACTORY("v2.2.0"),
            1,
            "is there and is no plain file",
        ),
        (
            "a linked token folder",
            |_, _, f| {
                f.guest.lock().unwrap().odd = Some(|home| {
                    let at = home.join("tehas/state/adapter-read");
                    std::os::unix::fs::symlink("/tmp", at).unwrap();
                });
            },
            FACTORY("v2.2.0"),
            1,
            "a token folder of ~/tehas/state is a link, no folder, or not one",
        ),
    ];
    for (case, change, factory, exit, says) in cases {
        let d = Dirs::new();
        let (fake, mut s) = holding(&d, "v2.2.0", &KEYS);
        change(&d, &mut s, &fake);
        let before = fake.files_under("/home/tehas");
        let e = replace_with(&fake, &factory, &d, &s, |_| {}).expect_err(case);
        let (code, e) = match e {
            Stop::Settings(e) => (78, e),
            Stop::Usage(e) => (64, e),
            Stop::Failed(e) => (1, e),
        };
        assert_eq!(code, exit, "{case}: {e}");
        assert!(
            e.contains(says) && e.contains("nothing was changed"),
            "{case}: {e}"
        );
        // The refusal is the flag's own, and not the one of a create that would
        // restart the user's manager, which not every create does.
        assert!(!e.contains("this create restarts"), "{case}: {e}");
        assert_eq!(changed(&fake), [""; 0], "{case}");
        assert_eq!(fake.files_under("/home/tehas"), before, "{case}");
        assert!(
            fake.own_app.asks.lock().unwrap().is_empty(),
            "{case}: asked first"
        );
    }
    // Settings of the host that may take the name from somewhere else.
    for text in [
        ". /srv/more.env",
        "  source ./more.env",
        "[ -r more.env ] && . more.env",
        "if true; then . more.env; fi",
        "A=1 . more.env",
        "A=1\0",
    ] {
        let d = Dirs::new();
        let (fake, s) = holding(&d, "v2.2.0", &KEYS);
        line(&d, text);
        let (done, _) = replace(&fake, &d, &s);
        let Err(Stop::Settings(e)) = done else {
            panic!("{text}: {done:?}");
        };
        assert!(
            e.contains("names a key file of its own is not known"),
            "{e}"
        );
        assert_eq!(changed(&fake), [""; 0], "{text}");
    }
    // A key file of the factory's own choice, however its line is written.
    for (text, name) in [
        (
            "TEHAS_ADAPTER_APP_KEY=/srv/key.pem",
            Some("TEHAS_ADAPTER_APP_KEY"),
        ),
        (
            "export TEHAS_GITHUB_APP_KEY=\"/srv/key.pem\"",
            Some("TEHAS_GITHUB_APP_KEY"),
        ),
        (
            "TEHAS_ADAPTER_APP_KEY=$HOME/key.pem",
            Some("TEHAS_ADAPTER_APP_KEY"),
        ),
        (
            "[ -d / ] && TEHAS_ADAPTER_APP_KEY=/srv/key.pem",
            Some("TEHAS_ADAPTER_APP_KEY"),
        ),
        ("# TEHAS_ADAPTER_APP_KEY=/srv/key.pem", None),
        ("# . /srv/more.env", None),
        ("TEHAS_GATE=\"docker build . -t it\"", None),
        (
            "TEHAS_ADAPTER_APP_KEY=/home/tehas/.config/tehas/adapter-app.pem",
            None,
        ),
    ] {
        let d = Dirs::new();
        let (fake, s) = holding(&d, "v2.2.0", &KEYS);
        line(&d, text);
        let (done, _) = replace(&fake, &d, &s);
        match (done, name) {
            (Err(Stop::Settings(e)), Some(name)) => {
                assert!(e.contains(&format!("{name} names a key file")), "{e}");
                assert!(e.ends_with("nothing was changed"), "{e}");
                assert_eq!(changed(&fake), [""; 0], "{text}");
            }
            (Ok(()), None) => {}
            (done, _) => panic!("{text}: {done:?}"),
        }
    }
}

/// The key is proven at the code host first, with the bytes that go in: a key
/// that gets no token changes nothing. One of an app of the factory's own is
/// first shown to be that app's, and the factory never gets industry's.
#[test]
fn a_key_that_is_not_proven_changes_nothing() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    *fake.own_app.says.lock().unwrap() = Err(Outcome::SignedOut);
    let before = fake.files_under("/home/tehas");
    let e = why(replace(&fake, &d, &s).0);
    assert!(
        e.contains("a token of the adapter's app for acme/web"),
        "{e}"
    );
    assert_eq!(changed(&fake), [""; 0]);
    assert_eq!(fake.files_under("/home/tehas"), before);

    let d = Dirs::new();
    let (fake, _) = holding(&d, "v2.0.0", &KEYS[..1]);
    let s = with_factory_app(&d, "v2.0.0", true);
    replace(&fake, &d, &s).0.unwrap();
    assert_eq!(
        keys_held(&fake),
        [(KEYS[0].to_owned(), OWN_APP_KEY.to_owned())]
    );
    let asks = fake.own_app.asks.lock().unwrap().clone();
    assert_eq!(
        asks, ["acme/web as the app 77"; 2],
        "whose it is, then a token"
    );
}

/// Secrets that are set while the command runs are of the next one: the key
/// that was proven goes in, and nothing of the other does.
#[test]
fn secrets_set_during_the_run_do_not_go_in() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    let mut set = false;
    replace_with(&fake, &at_rest("v2.2.0"), &d, &s, |l| {
        if l.starts_with("ask the code host for a token with the new key") {
            let own = format!("INDUSTRY_GITHUB_APP_KEY={}\n", b64(OWN_APP_KEY));
            d.layer("acme-web.env", &own);
            set = true;
        }
    })
    .unwrap();
    assert!(set);
    for (n, key) in keys_held(&fake) {
        assert_eq!(key, APP_KEY, "{n}");
    }
    let given = fake.pushed();
    assert!(given.values().all(|t| !t.contains(OWN_APP_KEY)));
}

/// What holds after a run that ended early, and what its last words say of it.
fn told_and_true(fake: &Fake, before: &[(String, String)], e: &str, context: &str) {
    let key = |k: &str| {
        fake.files_under(CONFIG)
            .iter()
            .any(|(p, t)| p.ends_with(k) && t == APP_KEY)
    };
    let next = e.rsplit_once(". Next: ").map(|(_, next)| next);
    if e.contains("the new key of the adapter's app is in place on acme-web and stays") {
        assert!(KEYS.iter().all(|k| key(k)), "{context}: {e}");
        assert_eq!(tokens_held(fake), [""; 0], "{context}: {e}");
        assert!(next.is_none_or(|n| !n.contains(AGAIN)), "{context}: {e}");
        return;
    }
    assert!(KEYS.iter().all(|k| !key(k)), "{context}: {e}");
    assert_eq!(fake.files_under(CONFIG), before, "{context}: {e}");
    if let Some(next) = next {
        assert!(next.contains(AGAIN), "{context}: {e}");
    }
    let put = fake
        .port
        .calls()
        .iter()
        .any(|c| matches!(c, Call::Put(_, to, _) if to.path.as_str().ends_with(KEYS[1])));
    if put {
        assert!(
            e.contains("the previous files are back in place"),
            "{context}: {e}"
        );
        assert!(
            e.contains("the tokens made since are dropped"),
            "{context}: {e}"
        );
        assert_eq!(tokens_held(fake), [""; 0], "{context}: {e}");
    }
}

/// Wherever a run is interrupted or a step fails, the key is the one before,
/// with every other file, or the new one, and the last words say which and
/// what comes next.
#[test]
fn an_end_at_any_step_leaves_one_key_and_says_which() {
    let d = Dirs::new();
    let (mut back, mut stays) = (0, 0);
    let mut look = |fake: &Fake, before: &[(String, String)], done, context: &str| {
        let Err(Stop::Failed(e)) = done else {
            assert_eq!(done, Ok(()), "{context}");
            return;
        };
        told_and_true(fake, before, &e, context);
        // The copies stay only where taking them away failed, which is told.
        let kept = fake.paths().iter().any(|p| p.contains("industry-kept"));
        let told = e.contains("copies of the previous ones may be left") && e.contains(KEPT);
        assert!(!kept || (told && e.contains("and stays")), "{context}: {e}");
        if e.contains("and stays") {
            stays += 1
        } else {
            back += 1
        }
    };
    for (ends, unheard) in [(true, false), (false, true)] {
        for at in 1.. {
            let (fake, s) = holding(&d, "v2.2.0", &KEYS);
            let before = fake.files_under(CONFIG);
            fake.guest.lock().unwrap().cut = Some((at, ends));
            fake.guest.lock().unwrap().unheard = unheard;
            let (done, _) = replace(&fake, &d, &s);
            if !fake.guest.lock().unwrap().interrupted {
                break;
            }
            let context = format!("cut at {at}, ended {ends}, unheard {unheard}: {done:?}");
            look(&fake, &before, done, &context);
        }
    }
    for op in [MachineOp::Exec, MachineOp::Put, MachineOp::Push] {
        for n in 0.. {
            let (fake, s) = holding(&d, "v2.2.0", &KEYS);
            let before = fake.files_under(CONFIG);
            let asked = |f: &Fake| f.port.calls().iter().filter(|c| c.op() == op).count();
            fake.port
                .fail(op, Times::Nth(n), provision::refuses(Refusal::Invalid));
            let (done, _) = replace(&fake, &d, &s);
            if asked(&fake) <= n {
                break;
            }
            let restored = |e: &str| e.contains("putting the previous files back failed");
            if matches!(&done, Err(Stop::Failed(e)) if restored(e)) {
                continue;
            }
            look(&fake, &before, done, &format!("{op:?} {n} fails"));
        }
    }
    assert!(back > 40 && stays > 10, "{back} back, {stays} stay");
}

/// The machine of `old` as the next command finds it.
fn after_a_kill(old: &Fake, d: &Dirs) -> (Fake, settings::Settings) {
    let (fake, s) = off_the_path_at(d, "v2.2.0");
    for (p, _) in fake.port.files(&target()) {
        fake.port.remove(&target(), &p).unwrap();
    }
    for (p, b) in old.port.files(&target()) {
        fake.port.file(&target(), &p, &b);
    }
    fake.guest.lock().unwrap().dirs = old.guest.lock().unwrap().dirs.clone();
    (fake, s)
}

/// A run that is killed between any two of its steps does nothing more. Each
/// key file is then the one before or the new one, whole; where the previous
/// files are still aside the next run stops at them and changes nothing, and
/// where they are not it goes through.
#[test]
fn a_kill_between_any_two_steps_leaves_a_whole_key_and_the_next_run_stops_at_the_copies() {
    let d = Dirs::new();
    let (whole, s) = holding(&d, "v2.2.0", &KEYS);
    replace(&whole, &d, &s).0.unwrap();
    let calls = whole.port.calls();
    let of = |op: MachineOp, upto: usize| calls[..upto].iter().filter(|c| c.op() == op).count();
    let (mut stopped, mut mixed) = (0, 0);
    for (at, call) in calls.iter().enumerate() {
        let (fake, s) = holding(&d, "v2.2.0", &KEYS);
        for op in [MachineOp::Exec, MachineOp::Put, MachineOp::Push] {
            fake.port
                .fail(op, Times::After(of(op, at)), provision::times_out(op));
        }
        fake.hangs.set(Some(of(MachineOp::Exec, at)));
        // Nothing is begun once the time after an interrupt is over.
        fake.gone.set(provision::AFTER_INTERRUPT);
        let (done, _) = replace_cut(&fake, &d, &s, at);
        let context = format!("killed before {}: {done:?}", told(call));
        let held = keys_held(&fake);
        let mut now: Vec<&str> = Vec::new();
        for (n, key) in &held {
            assert!([BEFORE, APP_KEY].contains(&key.as_str()), "{n}: {context}");
            if KEYS.contains(&n.as_str()) {
                now.push(key);
            }
        }
        assert_eq!(now.len(), 2, "a key file is gone: {context}");
        mixed += usize::from(now[0] != now[1]);
        let (next, s) = after_a_kill(&fake, &d);
        let copies = [KEPT, "/etc/tehas/upstream-kept"];
        let of_copies = |p: &String| copies.iter().any(|c| p.starts_with(c));
        let kept = next.paths().iter().any(of_copies);
        let before = next.files_under("/home/tehas");
        let laid = changed(&next).len();
        let (done, _) = replace(&next, &d, &s);
        if kept {
            stopped += 1;
            let e = why(done);
            assert!(
                copies.iter().any(|c| e.contains(c)) && e.contains("run the same command again"),
                "{e}"
            );
            assert_eq!(changed(&next)[laid..], [""; 0], "{context}");
            assert_eq!(next.files_under("/home/tehas"), before, "{context}");
            // A person takes them away and runs the same command again.
            for p in next.paths().iter().filter(|p| of_copies(p)) {
                next.guest.lock().unwrap().dirs.remove(p);
                let _ = next.port.remove(&target(), &GuestPath::new(p).unwrap());
            }
            assert_eq!(replace(&next, &d, &s).0, Ok(()), "{context}");
            assert!(
                keys_held(&next).iter().all(|(_, k)| k == APP_KEY),
                "{context}"
            );
            assert_eq!(tokens_held(&next), [""; 0], "{context}");
        } else {
            assert_eq!(done, Ok(()), "{context}");
            assert!(now[0] == now[1], "two keys and no copy: {context}");
            assert_eq!(tokens_held(&next), [""; 0], "{context}");
        }
    }
    assert!(
        stopped > 5 && mixed > 0,
        "{stopped} stopped, {mixed} between the files"
    );
}

/// [`replace`] of a machine that answers no more from the call `at` on, with
/// the interrupt there.
fn replace_cut(
    fake: &Fake,
    d: &Dirs,
    s: &settings::Settings,
    at: usize,
) -> (Result<(), Stop>, Vec<String>) {
    let mut said = Vec::new();
    let done = replace_with(fake, &at_rest("v2.2.0"), d, s, |l| {
        // The step that is said is the one that is about to be asked.
        if fake.port.calls().len() >= at {
            fake.guest.lock().unwrap().interrupted = true;
        }
        said.push(l.to_owned());
    });
    (done, said)
}

/// A second run that begins while the first is at work stops at the copies the
/// first one keeps, and changes nothing.
#[test]
fn a_second_run_stops_at_the_copies_of_the_first() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    let mut second = None;
    replace_with(&fake, &at_rest("v2.2.0"), &d, &s, |l| {
        if l == "drop the tokens made with the key before" {
            let before = changed(&fake).len();
            let beside = std::thread::scope(|t| {
                let files = fake.port.files(&target());
                let dirs = fake.guest.lock().unwrap().dirs.clone();
                let d = &d;
                t.spawn(move || {
                    let (other, s) = off_the_path_at(d, "v2.2.0");
                    for (p, b) in files {
                        other.port.file(&target(), &p, &b);
                    }
                    other.guest.lock().unwrap().dirs = dirs;
                    (replace(&other, d, &s).0, changed(&other))
                })
                .join()
                .unwrap()
            });
            assert_eq!(changed(&fake).len(), before);
            second = Some(beside);
        }
    })
    .unwrap();
    let (done, did) = second.expect("a second run");
    assert!(why(done).contains(KEPT));
    assert_eq!(did, [""; 0]);
}

/// Without the flag a key that is not the host's stops the create as before,
/// at setup, with every file back, and the words name the flag; a key that is
/// the host's, one that is not known and one that is not there do not.
#[test]
fn without_the_flag_another_key_stops_the_create_and_the_words_name_the_flag() {
    let refused = "nothing was changed; run again with --force to replace it";
    for (key, named) in [(Some(BEFORE), true), (Some(APP_KEY), false), (None, false)] {
        for tag in ["v2.1.0", "v2.2.0"] {
            let d = Dirs::new();
            let (fake, s) = off_the_path_at(&d, tag);
            if let Some(key) = key {
                fake.file(&format!("{CONFIG}/{}", KEYS[0]), key);
            }
            let before = fake.files_under(CONFIG);
            fake.exits(SETUP, 78, refused);
            let e = run_create(&fake, &d, &s).unwrap_err();
            assert_eq!(fake.files_under(CONFIG), before, "{e}");
            assert!(e.contains(refused), "{e}");
            assert_eq!(e.contains("--replace-app-key"), named, "{tag}: {e}");
            if named {
                let end = format!(
                    ". Next: {AGAIN}, with the factory drained (sudo industry factory drain acme-web)"
                );
                assert!(e.ends_with(&end), "{e}");
            }
        }
    }
}

/// A key that the machine changes between the look and the put, and a machine
/// that says it has this key already, change nothing: the key goes in, and the
/// tokens go.
#[test]
fn what_the_machine_says_of_its_key_leaves_no_step_out() {
    let sum = format!("sh -c {KEY_SUM_SH}");
    for answer in ["", "\u{1b}[2Jsame\n", "same\n", &"a".repeat(70_000)] {
        let d = Dirs::new();
        let (fake, s) = holding(&d, "v2.2.0", &KEYS);
        fake.answers_with(&sum, ran(0, answer.as_bytes(), "\u{1b}[31msame"));
        let (done, said) = replace(&fake, &d, &s);
        done.unwrap();
        let told = "whether the factory holds this key already is not known (the machine answered \
                    something else): it is put in place";
        assert!(said.iter().any(|l| l == told), "{said:#?}");
        assert!(keys_held(&fake).iter().all(|(_, k)| k == APP_KEY));
        assert_eq!(tokens_held(&fake), [""; 0]);
    }
    // It holds the key as it is asked, and another one after.
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &[]);
    for k in KEYS {
        fake.file(&format!("{CONFIG}/{k}"), APP_KEY);
    }
    let mut same = false;
    replace_with(&fake, &at_rest("v2.2.0"), &d, &s, |l| {
        if l.starts_with("the factory says it holds this key already") {
            same = true;
            for k in KEYS {
                fake.file(&format!("{CONFIG}/{k}"), BEFORE);
            }
        }
    })
    .unwrap();
    assert!(same);
    assert!(keys_held(&fake).iter().all(|(_, k)| k == APP_KEY));
    assert_eq!(tokens_held(&fake), [""; 0]);
}

fn asked_beside(fake: &Fake, release: &str) -> Beside {
    let pem = provision::Secret::new(APP_KEY);
    app_key_beside(fake, &machine(), USER_IDS, release, &pem)
}

/// The comparison is of the file that the release reads: 2.1 knows one name,
/// and 2.2 and later read the other first.
#[test]
fn the_key_is_compared_in_the_file_that_the_release_reads() {
    let [old, new] = KEYS;
    assert_eq!(app_key_read_at("v2.1.9"), [old]);
    assert_eq!(app_key_read_at("v2.2.0-alpha.9"), [old]);
    for release in ["v2.2.0-alpha.10", "v2.2.0", "v2.3.1"] {
        assert_eq!(app_key_read_at(release), [new, old], "{release}");
    }
    for (files, before, since) in [
        (&[][..], Beside::Missing, Beside::Missing),
        (&[(old, APP_KEY)][..], Beside::Same, Beside::Same),
        (&[(old, BEFORE)][..], Beside::Other, Beside::Other),
        (&[(new, APP_KEY)][..], Beside::Missing, Beside::Same),
        (
            &[(old, APP_KEY), (new, BEFORE)][..],
            Beside::Same,
            Beside::Other,
        ),
        (
            &[(old, BEFORE), (new, APP_KEY)][..],
            Beside::Other,
            Beside::Same,
        ),
    ] {
        let fake = Fake::default();
        for (n, key) in files {
            fake.file(&format!("{CONFIG}/{n}"), key);
        }
        assert_eq!(asked_beside(&fake, "v2.1.0"), before, "{files:?}");
        assert_eq!(asked_beside(&fake, "v2.2.0"), since, "{files:?}");
    }
}

/// A factory whose own settings name another key file reads that one: none of
/// industry's two is compared. A line that is a comment names none.
#[test]
fn a_factory_that_names_its_own_key_file_is_not_compared() {
    let own = Beside::NotKnown("its instance.env names a key file of its own");
    for (line, want) in [
        ("TEHAS_ADAPTER_APP_KEY=/srv/key.pem", own),
        ("  export TEHAS_GITHUB_APP_KEY='/srv/key.pem'", own),
        ("[ -d / ] && TEHAS_ADAPTER_APP_KEY=/srv/key.pem", own),
        ("  # TEHAS_ADAPTER_APP_KEY=/srv/key.pem", Beside::Same),
    ] {
        let fake = Fake::default();
        fake.file(&format!("{CONFIG}/{}", KEYS[1]), APP_KEY);
        fake.file(LIVE_ENV, &format!("TEHAS_REPO=acme/web\n{line}\n"));
        assert_eq!(asked_beside(&fake, "v2.2.0"), want, "{line}");
    }
}

/// The machine is given fresh bytes each time, on standard input, and a time
/// and programs of its own; no answer but a sum of them says anything, and none
/// is passed on.
#[test]
fn only_a_sum_of_the_fresh_bytes_and_the_key_says_which_it_is() {
    use Beside::{NotKnown, Other};
    let sum = format!("sh -c {KEY_SUM_SH}");
    let alone = common::sha256_hex(APP_KEY.as_bytes());
    let long = "a".repeat(1 << 20);
    let upper = "A".repeat(64);
    let two = format!("{0}\n{0}\n", "a".repeat(64));
    let other = NotKnown("the machine answered something else");
    let said = [
        (0, "", other),
        (0, "same", other),
        (0, "\u{1b}]0;same\u{7}", other),
        (0, upper.as_str(), other),
        (0, two.as_str(), other),
        (0, long.as_str(), other),
        // The sum of the key itself, as one that listened before would say it.
        (0, alone.as_str(), Other),
        (1, "", NotKnown("the machine could not tell")),
        (4, "", NotKnown("its key is no plain file")),
        (
            5,
            "",
            NotKnown("its key is not a file its user owns and can read"),
        ),
        (6, "", NotKnown("its key file is longer than a key")),
        (
            7,
            "",
            NotKnown("its instance.env names a key file of its own"),
        ),
        (1, "", NotKnown("the machine could not tell")),
        (3, "", Beside::Missing),
    ];
    for (code, answer, want) in said {
        let fake = Fake::default();
        fake.answers_with(&sum, ran(code, answer.as_bytes(), "\u{1b}[31msaid"));
        assert_eq!(asked_beside(&fake, "v2.2.0"), want, "{code} {:.80}", answer);
    }
    let slow = Fake::default();
    slow.guest.lock().unwrap().pace = Duration::from_secs(60);
    let late = NotKnown("the machine did not answer in time");
    assert_eq!(asked_beside(&slow, "v2.2.0"), late);
    let gone = Fake::default();
    gone.hang_after(0);
    let none = NotKnown("the machine gave no answer");
    assert_eq!(asked_beside(&gone, "v2.2.0"), none);

    let fake = Fake::default();
    fake.file(&format!("{CONFIG}/{}", KEYS[1]), APP_KEY);
    for _ in 0..2 {
        assert_eq!(asked_beside(&fake, "v2.2.0"), Beside::Same);
    }
    let given: Vec<_> = fake.guest.lock().unwrap().inputs.clone();
    assert_eq!(given.len(), 2);
    assert_eq!(given[0].1.len(), 64, "32 bytes in hex");
    assert_ne!(given[0].1, given[1].1, "fresh each time");
    let Some(Call::Exec(_, run, _)) = fake.port.calls().pop() else {
        panic!("no run");
    };
    assert!(
        run.guest_limit
            .is_some_and(|l| l <= Duration::from_secs(10))
    );
    let path = run.env.iter().find(|(n, _)| n.as_str() == "PATH");
    assert!(path.is_some_and(|(_, v)| !v.contains("/home/")), "{path:?}");
}

/// A machine's `~/.config/tehas` with `odd` at the key's place, and the scripts
/// that look at it: the exit of each, each within a few seconds.
fn looked(odd: impl Fn(&Path)) -> [Option<i32>; 2] {
    let root = testing::TestDir::new("odd-key");
    let at = root.join("adapter-app.pem");
    odd(&at);
    [KEYS_PLAIN_SH, KEY_SUM_SH].map(|script| {
        let out = Command::new("timeout")
            .args(["5", "sh", "-c", script, "key"])
            .args((script == KEY_SUM_SH).then_some("/nowhere/instance.env"))
            .arg(&at)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.stdout.is_empty(), "{out:?}");
        out.status.code()
    })
}

/// A key file that is a link, a folder, a pipe, an endless file, another
/// user's or too long is not opened: the scripts end at once and say which.
#[test]
fn an_odd_key_file_is_not_opened() {
    use std::os::unix::fs::symlink;
    let pipe = |at: &Path| assert!(Command::new("mkfifo").arg(at).status().unwrap().success());
    assert_eq!(
        looked(|at| symlink("/etc/hostname", at).unwrap()),
        [Some(4); 2]
    );
    assert_eq!(looked(|at| symlink("/dev/zero", at).unwrap()), [Some(4); 2]);
    assert_eq!(
        looked(|at| symlink("/nowhere/a-key", at).unwrap()),
        [Some(4); 2]
    );
    assert_eq!(looked(|at| std::fs::create_dir(at).unwrap()), [Some(4); 2]);
    assert_eq!(looked(pipe), [Some(4); 2]);
    let long = |at: &Path| std::fs::write(at, vec![b'a'; 65_537]).unwrap();
    assert_eq!(looked(long), [Some(6); 2]);
    // Root's file of a mode that says no: one that is there on each machine.
    let shadow = "/etc/shadow";
    for (script, file) in [
        (KEYS_PLAIN_SH, shadow),
        (KEY_SUM_SH, shadow),
        (KEYS_PLAIN_SH, "/etc/passwd"),
    ] {
        let out = Command::new("sh")
            .args(["-c", script, "key"])
            .args((script == KEY_SUM_SH).then_some("/nowhere/instance.env"))
            .arg(file)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(5), "{file}: {out:?}");
    }
}

/// The folder of a test with the token folder `github` in it, a token there,
/// and the script run on it: `act` is `look` or `drop`.
struct Folders(testing::TestDir);

impl Folders {
    fn new() -> Folders {
        let f = Folders(testing::TestDir::new("token-folders"));
        std::fs::create_dir(f.at("github")).unwrap();
        f.token("of before\n");
        f
    }

    fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    fn token(&self, text: &str) {
        std::fs::write(self.at("github/token"), text).unwrap();
    }

    fn run(&self, act: &str, wait: &str) -> Option<i32> {
        let out = Command::new("timeout")
            .args(["20", "sh", "-c", TOKENS_GONE_SH, "key", act, wait])
            .arg(self.0.join(""))
            .args(["github", "github-cycle"])
            .output()
            .unwrap();
        out.status.code()
    }
}

/// The tokens of a folder go under the lock of a mint there. One at work is
/// waited for and its token goes too; one that never ends is waited for no
/// longer than the time given, and its token stays, which is said.
#[test]
fn a_mint_at_work_is_waited_for_and_its_token_goes() {
    let f = Folders::new();
    assert_eq!(f.run("look", "1"), Some(0));
    assert!(f.at("github/token").exists(), "a look changes nothing");
    let mint = |then: &str| {
        let script = format!("exec 9>> lock; flock 9; echo held; {then}");
        let mut child = Command::new("bash")
            .args(["-c", &script])
            .current_dir(f.at("github"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        let out = child.stdout.take().unwrap();
        std::io::BufReader::new(out).read_line(&mut line).unwrap();
        assert_eq!(line, "held\n");
        child
    };
    let mut one = mint("sleep 1; echo made with the key before > token");
    assert_eq!(f.run("drop", "15"), Some(0));
    one.wait().unwrap();
    assert!(
        !f.at("github/token").exists(),
        "the token of a mint at work stays"
    );

    f.token("of before\n");
    let mut endless = mint("exec sleep 60");
    let began = Instant::now();
    assert_eq!(f.run("drop", "1"), Some(6));
    assert!(began.elapsed() < Duration::from_secs(15));
    endless.kill().unwrap();
    endless.wait().unwrap();
    assert!(f.at("github/token").exists());
    assert_eq!(f.run("drop", "1"), Some(0));
    assert_eq!(f.run("drop", "1"), Some(0), "twice is as once");
    assert!(!f.at("github/token").exists());
}

/// A token folder or its lock that is a link, a pipe or the like is not gone
/// into and not opened, by a look and by a drop.
#[test]
fn an_odd_token_folder_or_lock_is_not_opened() {
    use std::os::unix::fs::symlink;
    let pipe = |at: PathBuf| assert!(Command::new("mkfifo").arg(at).status().unwrap().success());
    type Odd<'a> = &'a dyn Fn(&Folders);
    let mode = |at: PathBuf, mode| {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let cases: [(Odd, i32); 10] = [
        // What is another user's to change, shown here by its mode.
        (&|f| mode(f.at("github"), 0o555), 4),
        (
            &|f| {
                std::fs::write(f.at("github/lock"), "").unwrap();
                mode(f.at("github/lock"), 0o444);
            },
            5,
        ),
        (
            &|f| symlink(f.at("github"), f.at("github-cycle")).unwrap(),
            4,
        ),
        (&|f| std::fs::write(f.at("github-cycle"), "").unwrap(), 4),
        (&|f| pipe(f.at("github-cycle")), 4),
        (&|f| symlink("/dev/zero", f.at("github/lock")).unwrap(), 5),
        (
            &|f| {
                std::fs::write(f.at("own"), "").unwrap();
                symlink(f.at("own"), f.at("github/lock")).unwrap();
            },
            5,
        ),
        (&|f| pipe(f.at("github/lock")), 5),
        (&|f| std::fs::create_dir(f.at("github/lock")).unwrap(), 5),
        (
            &|f| std::fs::create_dir(f.at("github/token.app")).unwrap(),
            8,
        ),
    ];
    for (n, (odd, code)) in cases.into_iter().enumerate() {
        for act in ["look", "drop"] {
            let f = Folders::new();
            odd(&f);
            let ended = f.run(act, "1");
            // So that the folder can be removed.
            mode(f.at("github"), 0o755);
            assert_eq!(ended, Some(code), "case {n}, {act}");
        }
    }
    // A token that is a link goes itself.
    let f = Folders::new();
    std::fs::write(f.at("own"), "stays\n").unwrap();
    symlink(f.at("own"), f.at("github/token.new")).unwrap();
    assert_eq!(f.run("drop", "1"), Some(0));
    assert!(f.at("own").exists() && f.at("github/token.new").symlink_metadata().is_err());
}

/// The runs that drop the tokens, in order.
fn drops(fake: &Fake) -> Vec<Run> {
    let run = |c| match c {
        Call::Exec(_, run, _) if run.cmd.args().get(3).is_some_and(|a| a == "drop") => Some(run),
        _ => None,
    };
    fake.port.calls().into_iter().filter_map(run).collect()
}

/// A lock in the factory that is never let go ends the run before setup: the
/// key before is back, and the words say what may still be used.
#[test]
fn a_lock_that_is_never_let_go_puts_the_key_before_back() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    let before = fake.files_under(CONFIG);
    fake.exits(&format!("sh -c {TOKENS_GONE_SH} key drop"), 6, "");
    let e = why(replace(&fake, &d, &s).0);
    assert_eq!(fake.files_under(CONFIG), before, "{e}");
    for says in [
        "drop the tokens made with the key before: exit 6; the lock of a token folder of \
         ~/tehas/state was held for a minute",
        "the previous files are back in place",
        "dropping the tokens made since failed",
        "the factory may use one of them until it ends, within the hour",
    ] {
        assert!(e.contains(says), "{says}: {e}");
    }
    assert!(e.ends_with(&format!(". Next: {AGAIN}")), "{e}");
    let drops: Vec<Run> = drops(&fake);
    assert_eq!(drops.len(), 2, "{drops:?}");
    for run in drops {
        let limit = run.guest_limit.expect("a limit in the machine");
        assert!(limit <= Duration::from_secs(5 * 60), "{limit:?}");
    }
    assert!(!fake.calls().iter().any(|c| c.contains(SETUP)), "setup ran");
}

/// Neither key, nor the sum of one, nor the fresh bytes stand in an argument, a
/// line that is said, an error or a file left behind, however the run ends.
#[test]
fn no_key_no_sum_and_no_fresh_bytes_stand_anywhere_else() {
    let lines = |pem: &str| -> Vec<String> {
        let body = pem.lines().filter(|l| !l.starts_with("-----"));
        body.map(str::to_owned).collect()
    };
    for ends in ["well", "at setup", "at the lock", "after setup"] {
        let d = Dirs::new();
        let (fake, s) = holding(&d, "v2.2.0", &[]);
        for k in KEYS {
            fake.file(&format!("{CONFIG}/{k}"), OWN_APP_KEY);
        }
        match ends {
            "at setup" => fake.exits(SETUP, 78, REFUSED),
            "at the lock" => fake.exits(&format!("sh -c {TOKENS_GONE_SH} key drop"), 6, ""),
            "after setup" => fake.exits(PENDING, 78, "no"),
            _ => {}
        }
        let (done, mut said) = replace(&fake, &d, &s);
        assert_eq!(done.is_ok(), ends == "well", "{ends}: {done:?}");
        said.extend(done.err().map(|e| why(Err(e))));
        said.extend(fake.calls());
        let inputs = fake.guest.lock().unwrap().inputs.clone();
        let fresh = inputs.iter().filter(|(l, _)| l.contains(KEY_SUM_SH));
        let fresh: Vec<String> = fresh
            .map(|(_, i)| String::from_utf8(i.clone()).unwrap())
            .collect();
        assert_eq!(fresh.len(), 1, "{ends}");
        let mut secrets = [lines(APP_KEY), lines(OWN_APP_KEY)].concat();
        for key in [APP_KEY, OWN_APP_KEY] {
            secrets.push(common::sha256_hex(key.as_bytes()));
            for f in &fresh {
                secrets.push(common::sha256_hex(format!("{f}{key}").as_bytes()));
            }
        }
        secrets.extend(fresh);
        let own = |p: &str| KEYS.iter().any(|k| p == format!("{CONFIG}/{k}"));
        let left = fake.files_under("/home/tehas").into_iter();
        let left = left.filter(|(p, _)| {
            // After a failure of the finish the copy for setup waits for the
            // next create, as it always did.
            !own(p) && !(ends == "after setup" && p.ends_with(".pem.setup"))
        });
        said.extend(left.map(|(p, t)| format!("{p}: {t}")));
        for secret in secrets {
            let at = said.iter().find(|l| l.contains(&secret));
            assert!(at.is_none(), "{ends}: a secret stands in a line or a file");
        }
    }
}

/// The last line of a create that gave a new key says that a program at work may
/// still use an old token, what gives a new MCP key to the chat, where the
/// factory is one of the chat's, and what ends the drain that it leaves.
#[test]
fn the_last_line_names_the_old_tokens_the_workshop_and_the_undrain() {
    let d = Dirs::new();
    let mut s = d.release();
    let done = "installed; install.sh --check passed";
    let undrain =
        "The factory is still drained: sudo industry factory undrain acme-web lets it go on";
    let old = "may use a token made with the key before until it ends, or for up to an hour";
    let workshop = "sudo industry workshop create";
    for chat in [false, true] {
        if chat {
            s.workshop = Some(chat_of(&["acme-web"]));
        }
        assert_eq!(provision::lifecycle::created(&s, "acme-web", false), done);
        let said = provision::lifecycle::created(&s, "acme-web", true);
        assert!(said.starts_with(done) && said.contains(old), "{said}");
        assert!(said.ends_with(undrain), "{said}");
        assert_eq!(said.contains(workshop), chat, "{said}");
    }
}

/// A new App key and a new MCP key of the host's secrets go in with one run.
#[test]
fn a_new_mcp_key_goes_in_with_the_same_run() {
    let d = Dirs::new();
    let (fake, mut s) = holding(&d, "v2.2.0", &KEYS);
    d.mcp_key(MCP_KEY);
    s.workshop = Some(chat_of(&["acme-web"]));
    replace(&fake, &d, &s).0.unwrap();
    assert!(keys_held(&fake).iter().all(|(_, k)| k == APP_KEY));
    let env = fake.pushed()[ENV_AT].clone();
    assert!(
        env.contains(&format!("TEHAS_MCP_KEYS={MCP_KEY}\n")),
        "{env}"
    );
}

/// A kill at each step of a putting back, the factory's settings among the kept
/// files alone for some of it: the factory then answers nothing but that it has
/// none. The next run names the kept files, changes nothing, and does not send
/// anyone to `tehas setup`.
#[test]
fn a_kill_in_the_putting_back_is_told_by_the_next_run() {
    let d = Dirs::new();
    let failing = || {
        let (fake, s) = holding(&d, "v2.2.0", &KEYS);
        fake.exits(SETUP, 78, "the site did not answer");
        (fake, s)
    };
    let (whole, s) = failing();
    why(replace(&whole, &d, &s).0);
    let calls = whole.port.calls();
    let from = calls.iter().position(|c| told(c).contains(SETUP)).unwrap();
    let of = |op: MachineOp, upto: usize| calls[..upto].iter().filter(|c| c.op() == op).count();
    let (mut named, mut away) = (0, 0);
    for (at, call) in calls.iter().enumerate().skip(from) {
        let (fake, s) = failing();
        for op in [MachineOp::Exec, MachineOp::Put, MachineOp::Push] {
            let gone = provision::times_out(op);
            fake.port.fail(op, Times::After(of(op, at)), gone);
        }
        fake.hangs.set(Some(of(MachineOp::Exec, at)));
        fake.gone.set(provision::AFTER_INTERRUPT);
        let (ended, _) = replace_cut(&fake, &d, &s, at);
        let context = format!("killed before {}: {ended:?}", told(call));
        let there = fake.files_under(CONFIG).iter().any(|(p, _)| p == LIVE_ENV);
        let kept = fake.paths().iter().any(|p| p.starts_with(KEPT));
        let (next, s) = after_a_kill(&fake, &d);
        let mut factory = at_rest("v2.2.0");
        if !there {
            away += 1;
            let none = Output {
                status: Some(78),
                stderr: "tehas: no instance.env in /home/tehas/.config/tehas/instance (run tehas \
                         setup, or copy instances/example and fill it in)"
                    .to_owned(),
                ..Output::default()
            };
            for ask in ["api --json", "status --json", "limit --json"] {
                let said = factory.said.get_mut().unwrap();
                said.insert(ask.to_owned(), none.clone());
            }
        }
        let laid = changed(&next).len();
        let done = replace_with(&next, &factory, &d, &s, |_| {});
        if kept {
            named += 1;
            let e = why(done);
            assert!(
                e.contains(KEPT) && !e.contains("run tehas setup"),
                "{context}: {e}"
            );
            assert_eq!(changed(&next)[laid..], [""; 0], "{context}");
        } else {
            assert!(there, "{context}: no settings and no copy");
        }
    }
    assert!(
        named > 2 && away > 0,
        "{named} named, {away} with none in place"
    );
}

/// A put of the second key file that is ended by its time leaves the new key
/// beside it, in a file whose name the real script chose. The whole putting
/// back takes that away too, and says rightly that the files are back.
#[test]
fn a_put_that_is_cut_leaves_no_part_of_the_new_key() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    let before = fake.files_under(CONFIG);
    let fault = provision::times_out(MachineOp::Put);
    fake.port.fail(MachineOp::Put, Times::Nth(3), fault);
    let mut parts = Vec::new();
    let done = replace_with(&fake, &at_rest("v2.2.0"), &d, &s, |l| {
        if l != "put the new key of the adapter's app in adapter-app.pem" {
            return;
        }
        // The real script, ended while its input has not: what is left is put on
        // the machine under the names it has.
        let root = testing::TestDir::new("cut-put");
        let mut put = Command::new("timeout")
            .args(["1", "sh", "-c", provision::PUT_AS_USER_SH, "put"])
            .arg(root.join(KEYS[1]))
            .args(["0600", &APP_KEY.len().to_string()])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = put.stdin.take().unwrap();
        input.write_all(APP_KEY.as_bytes()).unwrap();
        assert_eq!(put.wait().unwrap().code(), Some(124));
        for f in std::fs::read_dir(root.join("")).unwrap() {
            let f = f.unwrap();
            let name = f.file_name().into_string().unwrap();
            let text = std::fs::read_to_string(f.path()).unwrap();
            fake.file(&format!("{CONFIG}/{name}"), &text);
            parts.push((name, text));
        }
    });
    let e = why(done);
    assert_eq!(
        parts,
        [(".adapter-app.pem.new".to_owned(), APP_KEY.to_owned())]
    );
    assert!(e.contains("the previous files are back in place"), "{e}");
    assert_eq!(fake.files_under(CONFIG), before, "{e}");
}

/// A run that ended well leaves no copy of the key before, and takes nothing of
/// the kind before setup has ended. Copies that stay are said with their names,
/// and the key is replaced all the same.
#[test]
fn the_copies_of_the_key_before_go_once_setup_has_ended() {
    let gone = format!("sh -c {}", provision::create::KEYS_GONE_SH);
    for stay in [false, true] {
        let d = Dirs::new();
        let (fake, s) = holding(&d, "v2.2.0", &KEYS);
        for k in common::KEY_FILES {
            fake.file(&format!("{CONFIG}/{k}"), BEFORE);
        }
        if stay {
            fake.exits(&gone, 1, "it is a folder");
        }
        let (done, said) = replace(&fake, &d, &s);
        assert_eq!(done, Ok(()), "{said:#?}");
        let calls = fake.calls();
        let at = |part: &str| call_at(&calls, part);
        assert!(at(SETUP) < at(&gone) && at(&format!("rm -rf -- {KEPT}")) < at(&gone));
        assert!(
            at(&gone) < at("systemctl --user enable"),
            "first of the finish"
        );
        assert!(
            keys_held(&fake)
                .iter()
                .any(|(n, k)| n == KEYS[1] && k == APP_KEY)
        );
        let left = fake.files_under(CONFIG);
        assert_eq!(left.iter().any(|(_, t)| t == BEFORE), stay);
        let told = said
            .iter()
            .find(|l| l.contains("a copy of the key before may be left"));
        assert_eq!(told.is_some(), stay, "{said:#?}");
        for name in [
            CONFIG,
            ".tehas-key.*",
            "github-app.pem.new",
            ".adapter-app.pem.setup.new",
        ] {
            assert!(told.is_none_or(|l| l.contains(name)), "{name}: {told:?}");
        }
    }
}

/// The tokens made since go only once the key before is back: one that is made
/// between the two would be of the new key.
#[test]
fn the_tokens_made_since_go_after_the_key_before_is_back() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    fake.exits(SETUP, 78, REFUSED);
    why(replace(&fake, &d, &s).0);
    let calls = fake.calls();
    let last = |part: &str| calls.iter().rposition(|c| c.contains(part)).unwrap();
    let back = last(&format!("back {KEPT} {CONFIG}"));
    assert!(last(&format!("key drop 60 {STATE}")) > back, "{calls:#?}");
    assert_eq!(drops(&fake).len(), 2);
}

/// Where the files could not be put back, the command that comes after a person
/// has seen to them has the flag.
#[test]
fn a_putting_back_that_failed_names_the_command_with_the_flag() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    fake.exits(SETUP, 78, REFUSED);
    let back = format!("sh -c {} back {KEPT}", provision::create::MOVE_BACK_SH);
    fake.exits(&back, 1, "the disk is full");
    let e = why(replace(&fake, &d, &s).0);
    assert!(
        e.contains("putting the previous files back failed too"),
        "{e}"
    );
    assert!(
        e.ends_with(&format!("remove the place, and run {AGAIN}")),
        "{e}"
    );
}

/// A key file that holds nothing is no key that differs, and a key that ends in
/// another way is: the bytes are what is compared.
#[test]
fn an_empty_key_file_is_not_known_and_another_line_end_is_another_key() {
    for (text, want) in [
        ("", Beside::NotKnown("the machine read no key")),
        (APP_KEY.trim_end(), Beside::Other),
        (APP_KEY, Beside::Same),
    ] {
        let fake = Fake::default();
        fake.file(&format!("{CONFIG}/{}", KEYS[1]), text);
        assert_eq!(asked_beside(&fake, "v2.2.0"), want, "{} bytes", text.len());
    }
}

/// The tokens go out of every folder that a release of 2.1, 2.2 or 2.3 keeps
/// them in.
#[test]
fn every_token_folder_is_emptied() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    for folder in [
        "github",
        "github-cycle",
        "github-session",
        "github-access",
        "github-release",
        "adapter-cycle",
        "adapter-session",
        "adapter-lend",
        "adapter-access",
        "adapter-read",
        "adapter-release",
        "git-read",
        "git-push",
    ] {
        fake.file(&format!("{STATE}/{folder}/token"), "of before\n");
    }
    assert_eq!(replace(&fake, &d, &s).0, Ok(()));
    assert_eq!(tokens_held(&fake), [""; 0]);
}

/// A lock that becomes a pipe, a folder or a device between the look at it and
/// its opening is not waited for: the real script ends at once.
#[test]
fn a_lock_swapped_for_a_pipe_does_not_block_the_drop() {
    let opens = "( command exec";
    assert_eq!(TOKENS_GONE_SH.matches(opens).count(), 1);
    for swap in ["mkfifo", "mkdir", "ln -s /dev/zero"] {
        let script = format!("rm -f \"$d/lock\"; {swap} \"$d/lock\"; {opens}");
        let script = TOKENS_GONE_SH.replace(opens, &script);
        let f = Folders::new();
        let out = Command::new("timeout")
            .args(["10", "sh", "-c", &script, "key", "drop", "1"])
            .arg(f.at(""))
            .arg("github")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(5), "{swap}: {out:?}");
        assert!(f.at("github/token").exists());
    }
}

/// The release that the factory says it runs is one line of plain characters
/// where the refusal is made, before anything that shows it.
#[test]
fn the_release_a_factory_names_is_quoted_in_plain_characters() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    let tag = "v1\u{1b}[2J\u{202e}\u{2066}\u{2028}\nfake: installed";
    let factory = at_rest("v2.2.0").says("api --json", 0, &api(tag));
    let e = why(replace_with(&fake, &factory, &d, &s, |_| {}));
    let quoted = r#"it names is no tag: "v1\u{1b}[2J\u{202e}\u{2066}\u{2028}\nfake: installed""#;
    assert!(e.contains(quoted), "{e}");
    assert!(e.chars().all(|c| c == ' ' || c.is_ascii_graphic()), "{e:?}");
}
