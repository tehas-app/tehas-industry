//! What a factory or its machine wrote in an upgrade or a drain stands in
//! quotes, and never takes the place of the step that comes next.

use super::*;
use crate::common::{NAMED_BY_A_MACHINE as NAMED, ours};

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
    FromRelease,
    Back,
}

/// Every command on the machine in turn, and every one from it on, fails with
/// such words, and each answers with them. Outside the quotes the upgrade says
/// what it says of a machine that wrote one harmless word.
async fn told_the_same(way: Way) {
    let ends = async |at: usize, on: bool, code: i32, words: &'static str| {
        let (f, d) = match way {
            Way::Back => before_the_way_back(&upstream_block(), BACK_TO_TWO_ONE),
            _ => movable(way == Way::FromRelease),
        };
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
        let (code, e) = outcome(match way {
            Way::Back => run_tag(&f, &d, BACK_TO_TWO_ONE).await.0,
            _ => run_upgrade(&f, &d).await.0,
        });
        // Each run has folders of its own, numbered.
        let e = e.replace(|c: char| c.is_ascii_digit(), "");
        (met.load(Ordering::Relaxed), (code, e))
    };
    let mut told = 0;
    for (on, code) in [(false, 1), (true, 1), (false, 0)] {
        for at in 0.. {
            let (met, bare) = ends(at, on, code, "x").await;
            if !met {
                break;
            }
            let context = format!("command {at}, on {on}, exit {code}");
            let (_, done) = ends(at, on, code, NAMED[1]).await;
            assert_eq!(done.0, bare.0, "{context}: {}", done.1);
            let same = |e: &str| ours(e).replace("\"\"", "x");
            assert_eq!(same(&done.1), same(&bare.1), "{context}: {}", done.1);
            told += usize::from(done.0 != 0);
        }
    }
    assert!(told > 20, "{told}");
}

#[tokio::test]
async fn no_command_of_an_upgrade_from_a_checkout_takes_a_step_from_the_machine() {
    told_the_same(Way::FromCheckout).await;
}

#[tokio::test]
async fn no_command_of_an_upgrade_from_a_release_takes_a_step_from_the_machine() {
    told_the_same(Way::FromRelease).await;
}

#[tokio::test]
async fn no_command_of_a_way_back_takes_a_step_from_the_machine() {
    told_the_same(Way::Back).await;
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
