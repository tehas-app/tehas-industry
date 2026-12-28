//! `--replace-app-key` against a factory whose user is hostile: what of it
//! reaches the terminal, as whom each step runs, and the real scripts with
//! what they look at swapped beside them.

use super::new_key::{at_rest, holding, replace_with};
use super::*;
use provision::lifecycle::Stop;
use provision::{KEY_NAMED_SH, KEY_SUM_SH, KEYS_PLAIN_SH, PUT_AS_USER_SH, TOKENS_GONE_SH};
use std::io::Write as _;
use std::os::unix::fs::{MetadataExt as _, symlink};
use std::sync::atomic::{AtomicBool, Ordering};

const KEYS: [&str; 2] = ["github-app.pem", "adapter-app.pem"];
const SIGNS: &str = "x\u{1b}[2J\u{202e}\u{2066}\u{2028}\nfake: installed\u{7}";

/// All that a run says, as the command shows it.
fn shown(fake: &Fake, factory: &Answers, d: &Dirs, s: &settings::Settings) -> (bool, Vec<String>) {
    let mut said = Vec::new();
    let done = replace_with(fake, factory, d, s, |l| said.push(l.to_owned()));
    let ok = done.is_ok();
    if let Err(Stop::Settings(e) | Stop::Usage(e) | Stop::Failed(e)) = done {
        said.push(format!("stopped: {e}"));
    }
    (ok, said.iter().map(|l| provision::entry(l)).collect())
}

/// No word of the factory brings a sign that a terminal acts on, turns around
/// or hides, nor more than a few lines of text.
#[test]
fn no_sign_of_the_factory_reaches_the_terminal() {
    let json = |v: serde_json::Value| v.to_string();
    let api =
        |tag: &str| json(serde_json::json!({"api":1,"tehas":tag,"repo":"acme/web","features":[]}));
    let limit = |state: &str, reason: &str| {
        json(serde_json::json!({"api":1,"state":state,"cycles":0,"plan":true,"reason":reason}))
    };
    let long = "v".repeat(1 << 20);
    let cases = [
        ("tag with signs", "api --json", 0, api(SIGNS)),
        ("tag of 1 MiB", "api --json", 0, api(&long)),
        (
            "api of another version",
            "api --json",
            0,
            r#"{"api":"x\u202e\u001b[2J"}"#.to_owned(),
        ),
        ("api no json", "api --json", 0, SIGNS.to_owned()),
        ("a person's reason", "limit --json", 0, limit("ok", SIGNS)),
        ("a state not known", "limit --json", 0, limit(SIGNS, "")),
        ("limit no json", "limit --json", 0, SIGNS.to_owned()),
        ("status no json", "status --json", 0, SIGNS.to_owned()),
        (
            "status another type",
            "status --json",
            0,
            format!("{{\"api\":1,\"{SIGNS}\":1}}"),
        ),
        (
            "drain no json",
            "drain --wait 5 --json",
            0,
            SIGNS.to_owned(),
        ),
    ];
    let mut bad = Vec::new();
    for (case, asked, code, answer) in cases {
        let d = Dirs::new();
        let (fake, s) = holding(&d, "v2.2.0", &KEYS);
        let factory = at_rest("v2.2.0").says(asked, code, &answer);
        let (_, said) = shown(&fake, &factory, &d, &s);
        judge(case, &said, &mut bad);
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The same of the words that a real port keeps of a step that failed: the
/// first line, each control character a space.
#[test]
fn no_sign_in_the_words_of_a_failed_step_reaches_the_terminal() {
    let mut bad = Vec::new();
    let kept = provision::plain(SIGNS);
    for (case, step) in [
        ("look at the keys", format!("sh -c {KEYS_PLAIN_SH}")),
        ("look at the settings", format!("sh -c {KEY_NAMED_SH}")),
        ("the sum", format!("sh -c {KEY_SUM_SH}")),
        (
            "look at the tokens",
            format!("sh -c {TOKENS_GONE_SH} key look"),
        ),
        (
            "drop the tokens",
            format!("sh -c {TOKENS_GONE_SH} key drop"),
        ),
        (
            "list the files",
            "find /home/tehas/.config/tehas".to_owned(),
        ),
    ] {
        let d = Dirs::new();
        let (fake, s) = holding(&d, "v2.2.0", &KEYS);
        fake.answers_with(&step, ran(1, SIGNS.as_bytes(), &kept));
        let (_, said) = shown(&fake, &at_rest("v2.2.0"), &d, &s);
        judge(case, &said, &mut bad);
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

fn judge(case: &str, said: &[String], bad: &mut Vec<String>) {
    for l in said {
        let signs: BTreeSet<char> = l
            .chars()
            .filter(|c| *c != '\n' && wire::view_list::hides_char(*c))
            .collect();
        if !signs.is_empty() || l.len() > 4096 {
            let start: String = l.escape_debug().to_string().chars().take(300).collect();
            bad.push(format!(
                "{case}: signs {signs:?}, {} bytes: {start}",
                l.len()
            ));
        }
    }
}

/// Whatever names a path that the factory's user can move runs as that user;
/// root only asks whether something is there.
#[test]
fn root_changes_nothing_in_the_home() {
    let d = Dirs::new();
    let (fake, s) = holding(&d, "v2.2.0", &KEYS);
    let (ok, said) = shown(&fake, &at_rest("v2.2.0"), &d, &s);
    assert!(ok, "{said:#?}");
    let (mut users, mut roots) = (0, Vec::new());
    for c in fake.port.calls() {
        match &c {
            Call::Exec(_, run, _) if command_line(run).contains("/home/tehas") => match &run.who {
                Who::User { .. } => users += 1,
                Who::Root => roots.push(command_line(run).chars().take(90).collect::<String>()),
            },
            _ => {}
        }
    }
    assert!(users > 10);
    let looks = |l: &String| {
        l.starts_with("test ")
            || l.starts_with("readlink ")
            || l.starts_with(&format!("sh -c {}", &provision::create::LEFT_SH[..40]))
    };
    assert!(roots.iter().all(looks), "{roots:#?}");
}

fn sh(limit: &str, script: &str, args: &[&str], stdin: &[u8]) -> (Option<i32>, Vec<u8>, String) {
    let mut c = Command::new("timeout")
        .args(["--kill-after=1s", limit, "sh", "-c", script, "key"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = c.stdin.take().unwrap().write_all(stdin);
    let out = c.wait_with_output().unwrap();
    (
        out.status.code(),
        out.stdout,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The key's place turns between a file, a pipe, links and a folder while the
/// scripts look: each ends within its limit, and says a sum or nothing.
#[test]
fn a_key_that_is_swapped_beside_the_look_ends_it_and_says_no_more_than_a_sum() {
    let root = testing::TestDir::new("swap-key");
    let at = root.join("adapter-app.pem");
    assert!(
        Command::new("mkfifo")
            .arg(root.join("pipe"))
            .status()
            .unwrap()
            .success()
    );
    let stop = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (at, root, stop) = (at.clone(), root.join(""), stop.clone());
        std::thread::spawn(move || {
            let new = root.join("new");
            let mut n = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(&new);
                match n % 5 {
                    0 | 3 => std::fs::write(&new, "a key").unwrap(),
                    1 => symlink("/dev/zero", &new).unwrap(),
                    2 => symlink("/etc/passwd", &new).unwrap(),
                    _ => std::fs::hard_link(root.join("pipe"), &new).unwrap(),
                }
                std::fs::rename(&new, &at).unwrap();
                n += 1;
            }
            n
        })
    };
    let mut seen: BTreeMap<String, u32> = BTreeMap::new();
    let path = at.to_str().unwrap();
    for _ in 0..40 {
        for (script, args) in [
            (KEYS_PLAIN_SH, vec![path]),
            (KEY_SUM_SH, vec!["/nowhere/env", path]),
        ] {
            let began = Instant::now();
            let (code, out, err) = sh("2", script, &args, b"fresh");
            assert!(began.elapsed() < Duration::from_secs(5));
            assert!(out.len() <= 65, "{out:?}");
            assert!(!err.contains("root:"), "{err}");
            *seen
                .entry(format!("{code:?} out {}", out.len()))
                .or_default() += 1;
        }
    }
    stop.store(true, Ordering::Relaxed);
    let swaps = swapper.join().unwrap();
    assert!(swaps > 100 && seen.len() > 1, "{swaps} swaps, {seen:?}");
}

/// The temporary name of the put, and the key's own name, planted as a link, a
/// hard link, a pipe or a folder: nothing outside is written, and no name but
/// the key's has the new key.
#[test]
fn a_planted_name_of_the_put_leads_nowhere() {
    let put = |dir: &Path, len: &str, body: &[u8]| {
        let at = dir.join("adapter-app.pem");
        sh(
            "3",
            PUT_AS_USER_SH,
            &[at.to_str().unwrap(), "0600", len],
            body,
        )
    };
    for name in [".adapter-app.pem.new", "adapter-app.pem"] {
        for kind in ["link", "hard link", "pipe", "folder"] {
            let root = testing::TestDir::new("put-planted");
            let (dir, own) = (root.join("tehas"), root.join("outside"));
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(&own, "outside\n").unwrap();
            let at = dir.join(name);
            match kind {
                "link" => symlink(&own, &at).unwrap(),
                "hard link" => std::fs::hard_link(&own, &at).unwrap(),
                "pipe" => assert!(Command::new("mkfifo").arg(&at).status().unwrap().success()),
                _ => std::fs::create_dir(&at).unwrap(),
            }
            let (code, _, err) = put(&dir, "8", b"new key\n");
            assert_eq!(code == Some(0), kind != "folder", "{name} {kind}: {err}");
            assert_eq!(std::fs::read(&own).unwrap(), b"outside\n");
            if code == Some(0) {
                let key = dir.join("adapter-app.pem");
                let m = key.symlink_metadata().unwrap();
                assert!(m.is_file() && m.mode() & 0o777 == 0o600 && m.nlink() == 1);
                assert_eq!(std::fs::read(key).unwrap(), b"new key\n");
            }
            assert!(kind == "folder" || !dir.join(".adapter-app.pem.new").exists());
        }
    }
    // Cut in the middle, and a disk that takes no byte.
    let root = testing::TestDir::new("put-cut");
    let key = root.join("adapter-app.pem");
    std::fs::write(&key, "before\n").unwrap();
    assert_eq!(put(&root.join(""), "9", b"new").0, Some(1));
    let full = format!("trap '' XFSZ; ulimit -f 0; {PUT_AS_USER_SH}");
    let (code, _, err) = sh(
        "3",
        &full,
        &[key.to_str().unwrap(), "0600", "8"],
        b"new key\n",
    );
    assert_eq!(code, Some(1), "{err}");
    assert_eq!(std::fs::read(&key).unwrap(), b"before\n");
    assert!(!root.join(".adapter-app.pem.new").exists());
}

/// The token folder's lock turns into a pipe or a link beside the drop: it ends
/// within its limit, and what a link leads to is not changed.
#[test]
fn a_lock_that_is_swapped_beside_the_drop_ends_within_the_limit() {
    let root = testing::TestDir::new("swap-lock");
    std::fs::create_dir(root.join("github")).unwrap();
    std::fs::write(root.join("own"), "outside\n").unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(root.join("pipe"))
            .status()
            .unwrap()
            .success()
    );
    let stop = Arc::new(AtomicBool::new(false));
    let swapper = {
        let (root, stop) = (root.join(""), stop.clone());
        std::thread::spawn(move || {
            let new = root.join("new");
            let mut n = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let _ = std::fs::remove_file(&new);
                match n % 3 {
                    0 => std::fs::write(&new, "").unwrap(),
                    1 => symlink(root.join("own"), &new).unwrap(),
                    _ => std::fs::hard_link(root.join("pipe"), &new).unwrap(),
                }
                std::fs::rename(&new, root.join("github/lock")).unwrap();
                n += 1;
            }
            n
        })
    };
    let mut seen: BTreeMap<Option<i32>, u32> = BTreeMap::new();
    let home = root.join("");
    for _ in 0..40 {
        std::fs::write(root.join("github/token"), "t").unwrap();
        let began = Instant::now();
        let (code, _, _) = sh(
            "2",
            TOKENS_GONE_SH,
            &["drop", "1", home.to_str().unwrap(), "github"],
            b"",
        );
        assert!(began.elapsed() < Duration::from_secs(5));
        assert!(code != Some(0) || !root.join("github/token").exists());
        *seen.entry(code).or_default() += 1;
    }
    stop.store(true, Ordering::Relaxed);
    let swaps = swapper.join().unwrap();
    assert!(swaps > 100 && seen.len() > 1, "{swaps} swaps, {seen:?}");
    assert_eq!(std::fs::read(root.join("own")).unwrap(), b"outside\n");
}

/// Odd settings files and odd names: the scripts and the listing end, and say
/// what they say of such a file.
#[test]
fn odd_settings_and_names_end_the_look() {
    let root = testing::TestDir::new("odd-env");
    let env = root.join("instance.env");
    let at = env.to_str().unwrap();
    symlink("/dev/zero", &env).unwrap();
    assert_eq!(sh("3", KEY_NAMED_SH, &[at], b"").0, Some(0));
    std::fs::remove_file(&env).unwrap();
    assert!(Command::new("mkfifo").arg(&env).status().unwrap().success());
    assert_eq!(sh("3", KEY_NAMED_SH, &[at], b"").0, Some(0));
    std::fs::remove_file(&env).unwrap();
    // The listing does not go into a linked folder, so a run finds no key there.
    let config = root.join("config");
    std::fs::create_dir(&config).unwrap();
    std::fs::write(config.join("adapter-app.pem"), "").unwrap();
    symlink(&config, root.join("linked")).unwrap();
    for (dir, lists) in [("config", "adapter-app.pem\n"), ("linked", "")] {
        let out = Command::new("find")
            .arg(root.join(dir))
            .args(["-mindepth", "1", "-maxdepth", "2", "-printf", "%P\n"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), lists, "{dir}");
    }
}
