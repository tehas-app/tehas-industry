//! What a factory or its machine wrote in an upgrade or a drain stands in
//! quotes, and never takes the place of the step that comes next.

use super::*;
use crate::common::{NAMED_BY_A_MACHINE as NAMED, each_answer, ours};

const FROM: &str = "v2.30.0";
const TO: &str = "v2.31.0";

/// A factory that can move to [`TO`], from a release or from a checkout.
fn movable(release: bool) -> (Fake, Dirs) {
    let f = upgradable(FROM, TO);
    publish(&f, TO);
    let d = match release {
        true => {
            let mut d = Dirs::release(TO);
            d.runs_plugins();
            d
        }
        false => Dirs::new(TO),
    };
    (f, d)
}

/// The last follow-up of the install fails with `words`, with no time left
/// after an interrupt where it `ends`.
async fn upgrade_ended_with(release: bool, ends: bool, words: &'static str) -> String {
    let (f, d) = movable(release);
    let cut = Arc::clone(&f.interrupted);
    *f.left.lock().unwrap() = Some(Duration::ZERO);
    f.port().guest(move |_, run, _, _| {
        let pending = run.cmd.args().iter().any(|a| a.ends_with("--pending"));
        pending.then(|| {
            cut.store(ends, Ordering::Relaxed);
            Ran {
                ended: Ended::Exit(1),
                stdout: Vec::new(),
                said: words.to_owned(),
            }
        })
    });
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!(code, 1, "{e}");
    e
}

#[tokio::test]
async fn an_upgrade_names_no_step_that_the_machine_wrote() {
    for release in [false, true] {
        for words in NAMED {
            let e = upgrade_ended_with(release, false, words).await;
            assert!(
                e.contains(&format!("the machine said \"{words}\"; ")),
                "{e}"
            );
            let own = ours(&e);
            assert!(own.contains("; the factory stays drained"), "{e}");
            assert!(
                !own.contains("Next: ") && !own.contains("/mnt/other"),
                "{e}"
            );
            assert!(e.ends_with("; its timers and paths are started"), "{e}");
        }
    }
}

/// The time after an interrupt is over, so industry names a step of its own:
/// it stands behind the machine's words and is the one that is told.
#[tokio::test]
async fn an_upgrade_keeps_its_own_next_step_behind_the_machine_s_words() {
    let see = provision::at_work_in(None, "a");
    let end = format!(
        "; what was done till then stays as it is. Next: wait until `{see}` prints nothing, as \
         each line of it is a step at work, then run the same command again"
    );
    for release in [false, true] {
        for words in NAMED {
            let e = upgrade_ended_with(release, true, words).await;
            assert!(
                e.contains(&format!("the machine said \"{words}\"; ")),
                "{e}"
            );
            assert!(e.ends_with(&end), "{e}");
            assert_eq!(ours(&e).matches("Next: ").count(), 1, "{e}");
        }
    }
}

/// The upgrades [`told_the_same`] makes.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    FromCheckout,
    /// With an archive of the factory's history before it.
    FromRelease,
    Back,
}

impl Way {
    /// An upgrade in which the command `at`, and with `on` each after it, ends
    /// with `code` and `words`: whether there is such a command, and the end.
    async fn ends(
        self,
        (at, on): (usize, bool),
        code: i32,
        words: &'static str,
    ) -> (bool, (u8, String)) {
        let (f, mut d) = match self {
            Way::Back => before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE),
            _ => movable(self == Way::FromRelease),
        };
        if self == Way::FromRelease {
            archived(&mut d, &f);
        }
        let turn = AtomicUsize::new(0);
        let met = Arc::new(AtomicBool::new(false));
        let hit = Arc::clone(&met);
        f.port().guest(move |_, _, _, _| {
            let n = turn.fetch_add(1, Ordering::Relaxed);
            (n == at || on && n > at).then(|| {
                hit.store(true, Ordering::Relaxed);
                Ran {
                    ended: Ended::Exit(code),
                    stdout: words.as_bytes().to_vec(),
                    said: words.to_owned(),
                }
            })
        });
        let (code, e) = outcome(match self {
            Way::Back => run_tag(&f, &d, BACK_TO_TWO_ONE).await.0,
            _ => run_upgrade(&f, &d).await.0,
        });
        // Each run has folders of its own, numbered.
        let e = e.replace(|c: char| c.is_ascii_digit(), "");
        (met.load(Ordering::Relaxed), (code, e))
    }
}

/// Every command on the machine in turn, and every one from it on, ends with
/// each code that is read and with such words. Outside the quotes the upgrade
/// says what it says of a machine that wrote one harmless word.
fn told_the_same(way: Way) {
    let told = AtomicUsize::new(0);
    each_answer(|on, code| {
        let clock = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let ends = |at, words| clock.block_on(way.ends((at, on), code, words));
        for at in 0.. {
            let (met, bare) = ends(at, "x");
            if !met {
                break;
            }
            let context = format!("command {at}, on {on}, exit {code}");
            let (_, done) = ends(at, NAMED[1]);
            assert_eq!(done.0, bare.0, "{context}: {}", done.1);
            let same = |e: &str| ours(e).replace("\"\"", "x");
            assert_eq!(same(&done.1), same(&bare.1), "{context}: {}", done.1);
            told.fetch_add(usize::from(done.0 != 0), Ordering::Relaxed);
        }
    });
    let told = told.into_inner();
    assert!(told > 100, "{told}");
}

#[test]
fn no_command_of_an_upgrade_from_a_checkout_takes_a_step_from_the_machine() {
    told_the_same(Way::FromCheckout);
}

#[test]
fn no_command_of_an_upgrade_from_a_release_takes_a_step_from_the_machine() {
    told_the_same(Way::FromRelease);
}

#[test]
fn no_command_of_a_way_back_takes_a_step_from_the_machine() {
    told_the_same(Way::Back);
}

/// The factory's export can end with the codes of the watch over it, and its
/// last line is then the factory's.
#[tokio::test]
async fn the_last_line_of_an_export_that_was_ended_names_no_step() {
    for code in [108, 109] {
        for words in NAMED {
            let (f, mut d) = movable(true);
            archived(&mut d, &f);
            f.port().guest(move |_, run, _, _| {
                let line = run.cmd.args().join(" ");
                line.contains("tehas export --json").then(|| Ran {
                    ended: Ended::Exit(code),
                    stdout: format!("a\n{words}\n").into_bytes(),
                    said: String::new(),
                })
            });
            let (_, e) = outcome(run_upgrade(&f, &d).await.0);
            assert!(e.contains(&format!("it said \"{words}\". ")), "{code}: {e}");
            assert!(!ours(&e).contains("/mnt/other"), "{code}: {e}");
            assert!(!ours(&e).contains("Next: "), "{code}: {e}");
        }
    }
}

/// The export names the cursor of the next one.
#[tokio::test]
async fn a_next_that_is_no_cursor_names_no_step() {
    let (f, mut d) = movable(true);
    archived(&mut d, &f);
    f.port().guest(|_, run, _, _| {
        let line = run.cmd.args().join(" ");
        line.contains("tehas export --json").then(|| {
            let answer = serde_json::json!({"api": 1, "copied": 1, "next": NAMED[1]});
            ran(0, answer.to_string().as_bytes())
        })
    });
    let (_, e) = outcome(run_upgrade(&f, &d).await.0);
    assert!(e.contains("/mnt/other"), "{e}");
    assert!(!ours(&e).contains("/mnt/other"), "{e}");
}

/// A quote of another shape in a limit's reason does not look like its end.
#[tokio::test]
async fn a_limit_s_reason_shows_no_other_quote() {
    let (f, d) = movable(true);
    let limit = serde_json::json!({
        "api": 1, "state": "ok", "cycles": 0, "plan": true,
        "reason": "x\u{201d}). Next: sudo sh /mnt/other",
    });
    f.answer("tehas@a limit --json", &[out(0, &limit.to_string(), "")]);
    let (_, e) = outcome(run_upgrade(&f, &d).await.0);
    assert!(e.contains("(\"x'). Next: sudo sh /mnt/other\")"), "{e}");
}

/// The factory's own answers, in turn a refusal, an answer that does not read,
/// a limit with a reason and a release that is none: an upgrade and a drain
/// quote what it wrote.
#[tokio::test]
async fn an_answer_of_the_factory_names_no_step() {
    for words in NAMED {
        let json = |v: serde_json::Value| out(0, &v.to_string(), "");
        let asked = |starts: &str, answer: &Output| {
            let (f, d) = movable(true);
            f.answer(starts, std::slice::from_ref(answer));
            (f, d)
        };
        let refused = out(1, "", words);
        let person = json(serde_json::json!({
            "api": 1, "state": "ok", "cycles": 0, "plan": true, "reason": words,
        }));
        let unread = json(serde_json::json!({"api": words}));
        let named = json(serde_json::json!({
            "api": 1, "tehas": words, "repo": "acme/a", "features": factory_api::NEEDED,
        }));
        for (starts, answer) in [
            ("tehas@a api --json", &refused),
            ("tehas@a api --json", &unread),
            ("tehas@a api --json", &named),
            ("tehas@a limit --json", &refused),
            ("tehas@a limit --json", &unread),
            ("tehas@a limit --json", &person),
            ("tehas@a drain", &refused),
            ("tehas@a drain", &unread),
        ] {
            let (f, d) = asked(starts, answer);
            let (code, e) = outcome(run_upgrade(&f, &d).await.0);
            assert_ne!(code, 0, "{starts}: {}", f.calls().join("\n"));
            assert!(e.contains("/mnt/other"), "{starts}: {e}");
            assert!(!ours(&e).contains("/mnt/other"), "{starts}: {e}");
        }
        // The release it names once it was moved.
        let (f, d) = movable(true);
        f.answer("tehas@a api --json", &[api(FROM), named]);
        let (code, e) = outcome(run_upgrade(&f, &d).await.0);
        assert_eq!(code, 1, "{e}");
        assert!(e.contains(&format!("is no tag: \"{words}\"")), "{e}");
        assert!(!ours(&e).contains("/mnt/other"), "{e}");
    }
}

/// Why the factory says that a plugin is not in force is quoted, behind a move
/// that is done.
#[tokio::test]
async fn the_reason_of_a_plugin_that_is_not_in_force_names_no_step() {
    for words in NAMED {
        let (f, d) = upgradable_with_a_plugin();
        let commit = "2".repeat(40);
        plugin_stands(
            &f,
            vec![
                (commit.clone(), "ready", None),
                (commit.clone(), "off", None),
                (commit, "refused", Some(words)),
            ],
        );
        let (_, e) = outcome(run_tag(&f, &d, TO).await.0);
        let quoted = format!("not in force: the factory said \"{words}\"");
        assert!(e.contains(&quoted), "{e}");
        assert!(!ours(&e).contains("/mnt/other"), "{e}");
    }
}

/// The name of the export's directory is one word, or it is not taken.
#[tokio::test]
async fn the_name_of_the_export_s_directory_names_no_step() {
    let (f, mut d) = movable(true);
    archived(&mut d, &f);
    let name = "/var/tmp/industry-archive.x. Next: sudo incus exec a -- sh other";
    f.port().guest(move |_, run, _, _| {
        let made = common::words(run).contains("mktemp -d");
        made.then(|| ran(0, format!("{name}\n").as_bytes()))
    });
    let (_, e) = outcome(run_upgrade(&f, &d).await.0);
    assert!(
        e.contains(&format!("mktemp printed \"{name}\", not a name")),
        "{e}"
    );
}

/// Words that tell to wait take nothing out of industry's own sentence.
#[tokio::test]
async fn a_machine_that_says_to_wait_leaves_the_undrain_named() {
    let words = "x. Next: wait until y";
    let e = upgrade_ended_with(false, false, words).await;
    assert!(e.contains(&format!("\"{words}\"")), "{e}");
    assert!(ours(&e).contains(" or `industry factory undrain a`"), "{e}");
}
