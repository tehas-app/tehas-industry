//! `annex apply obeya` that ends before it was done, on a host whose workshop
//! has a new key: wherever it ends, doctor is not silent while Obeya's process
//! has the earlier one, and the next `workshop create` gives it the new one.

use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

use super::*;
use crate::obeya::{ADDRESS, SANDBOXED, applies, pins_the_release};

const NOT_KNOWN: &str = "Whether Obeya has started with the key that the workshop has is not \
                         known. This starts it with that key: sudo industry annex apply obeya";
const FOR_NOBODY: &str = "Obeya is on for no factory and still runs, without the key that the \
                          workshop has. This turns it off: sudo industry annex apply obeya";
const GIVING: &str = "giving\n";
const ANEW: &str = "anew\n";

impl Annex {
    /// What an apply runs in it.
    pub(super) fn is_applied_to(&mut self, run: &Run, files: &mut Files) -> Ran {
        let args: Vec<&str> = run.cmd.args().iter().map(String::as_str).collect();
        let up = self.pid != 0;
        let (done, stdout) = match (run.cmd.program(), &args[..]) {
            ("hostname", _) => (true, ADDRESS),
            ("systemctl", ["is-enabled" | "is-active", ..]) => (up, ""),
            ("systemctl", ["restart", UNIT]) => {
                self.starts_again(files);
                (true, "")
            }
            ("systemctl", ["disable", ..]) => {
                (self.pid, self.key) = (0, None);
                (true, "")
            }
            ("sh", ["-c", ask]) if ask.starts_with("cat /proc/") => (up, SANDBOXED),
            ("rm", ["-f", path]) => {
                files.remove(&GuestPath::new(path).unwrap());
                (true, "")
            }
            _ => (true, ""),
        };
        Ran {
            ended: Ended::Exit(i32::from(!done)),
            stdout: stdout.as_bytes().to_vec(),
            said: String::new(),
        }
    }
}

fn record(w: &World) -> PathBuf {
    w.l.root.join("etc/industry/obeya-key")
}

fn sum(key: &str) -> String {
    format!("{:x}\n", sha2::Sha256::digest(format!("annex/{key}")))
}

/// One `annex apply obeya` on `state`.
fn apply(state: &mut State, w: &World, ends: &Ends) -> Did {
    let mut said = Vec::new();
    let mut lines = Vec::new();
    let cut = match ends {
        Ends::Fails(cut) => Some(cut),
        _ => None,
    };
    state.obeya.applies = true;
    let up = state.obeya.comes_up;
    let (done, cuts) = acts(state, w, cut, |f| {
        f.host_runs(move |line| (!up && line.contains(":8493/")).then_some(1));
        let went = catch_unwind(AssertUnwindSafe(|| {
            applies(f, &w.l, (&w.repo, &w.secrets), &mut |line| {
                said.push(line.to_owned());
                if matches!(ends, Ends::Killed(n) if said.len() == *n + 1) {
                    panic!("killed");
                }
            })
        }));
        lines = f.every_line();
        went.unwrap_or_else(|why| match why.downcast_ref::<&str>() {
            Some(&"killed") => Err(Stop::Failed("killed".to_owned())),
            _ => std::panic::resume_unwind(why),
        })
    });
    state.obeya.applies = false;
    let key = key_now(w);
    let words = said.iter().chain(&lines).chain(done.as_ref().err());
    let told: Vec<&String> = words.filter(|l| l.contains(&key)).collect();
    assert_eq!(told, [""; 0], "a key is told");
    Did {
        done,
        said,
        made: 0,
        cuts,
        lines,
    }
}

/// A host with names whose settings pin a release of Obeya, upgraded while
/// Obeya did not answer: it has the earlier key, and the workshop the new one.
fn upgraded() -> (World, State) {
    let w = obeya_world();
    let answers = provision::layout::Answers {
        names: Some("lan".to_owned()),
        ..provision::layout::load(&w.l).unwrap().unwrap()
    };
    provision::layout::save(&w.l, &answers).unwrap();
    pins_the_release(&w.l, &w.repo);
    let mut state = earlier(&w, true);
    state.obeya.answers = false;
    go(&mut state, &w, &Ends::No).done.unwrap_err();
    state.obeya.answers = true;
    assert!(has_mark(&w) && state.obeya.key.as_deref() == Some(OLD));
    assert_eq!(std::fs::read_to_string(record(&w)).unwrap(), ANEW);
    (w, state)
}

/// Every way in which a whole apply on `start` can end early.
fn all_ends(start: &State, w: &World) -> Vec<Ends> {
    let did = apply(&mut start.clone(), w, &Ends::No);
    let mut all: Vec<Ends> = did.cuts.into_iter().map(Ends::Fails).collect();
    assert!(all.len() > 20 && did.said.len() > 20, "{:#?}", did.said);
    all.extend((0..did.said.len()).map(Ends::Killed));
    all
}

/// Doctor is silent only where no process of Obeya has another key than the
/// workshop.
fn is_not_hidden(state: &State, w: &World, what: &str) {
    let apart = state.obeya.pid != 0 && state.obeya.key != state.shop_key;
    let says = doctor(state, w);
    assert!(!apart || says.is_some(), "{what}: apart, and unsaid");
}

/// The next `create` brings both to one key and nothing is left to say.
fn is_made_one(state: &mut State, w: &World, what: &str) {
    let did = goes(state, w, what);
    assert_eq!(did.made, 0, "{what}: another key");
    if state.obeya.pid != 0 {
        assert_eq!(state.obeya.key, state.shop_key, "{what}: two keys");
    }
    assert_eq!(doctor(state, w), None, "{what}");
}

#[test]
fn an_apply_that_ends_anywhere_leaves_no_earlier_key_unsaid() {
    ends_everywhere(None);
}

#[test]
fn an_apply_on_a_host_that_keeps_the_earlier_key_ends_anywhere_and_says_so() {
    ends_everywhere(Some(&sum(OLD)));
}

#[test]
fn an_apply_after_a_run_that_was_giving_the_key_ends_anywhere_and_says_so() {
    ends_everywhere(Some(GIVING));
}

#[test]
fn an_apply_after_a_run_that_made_the_key_ends_anywhere_and_says_so() {
    ends_everywhere(Some(ANEW));
}

/// `kept` as the record, none for None.
fn is_kept(w: &World, kept: Option<&str>) {
    match kept {
        Some(text) => std::fs::write(record(w), text).unwrap(),
        None => std::fs::remove_file(record(w)).unwrap(),
    }
}

fn ends_everywhere(kept: Option<&str>) {
    let (w, start) = upgraded();
    is_kept(&w, kept);
    let host = tree(&w.l.root);
    let mut unstarted = 0;
    for ends in all_ends(&start, &w) {
        put_back(&w.l.root, &host);
        let mut state = start.clone();
        let mut seen = None;
        // One such apply, and then two more on what it left.
        for time in 1..=3 {
            let what = format!("{kept:?}, {ends:?}, time {time}");
            let done = apply(&mut state, &w, &ends).done;
            is_not_hidden(&state, &w, &what);
            let file = &state.obeya.files[&GuestPath::new(FILE).unwrap()];
            let new = String::from_utf8_lossy(file).contains(&key_now(&w));
            if new && state.obeya.key.as_deref() == Some(OLD) {
                unstarted += 1;
                assert_eq!(doctor(&state, &w).as_deref(), Some(EARLIER), "{what}");
            }
            if done.is_ok() {
                assert_eq!(state.obeya.key, state.shop_key, "{what}");
                assert_eq!(doctor(&state, &w), None, "{what}");
            }
            let left = (state.clone(), tree(&w.l.root));
            if seen.as_ref() != Some(&left) {
                is_made_one(&mut state.clone(), &w, &what);
                put_back(&w.l.root, &left.1);
                seen = Some(left);
            }
        }
    }
    assert!(unstarted > 8, "{unstarted} between the file and the start");
}

/// Obeya's file has the workshop's key and no record says what its process
/// started with: doctor says so, and `create` starts it once.
#[test]
fn a_file_without_a_record_is_not_taken_for_a_start() {
    let (w, start) = upgraded();
    let path = |p: &str| GuestPath::new(p).unwrap();
    let text = format!("{KEY}={}\n", key_now(&w));
    for (kept, words) in [
        (None, NOT_KNOWN),
        (Some(sum(OLD)), EARLIER),
        (Some(GIVING.to_owned()), EARLIER),
        (Some(ANEW.to_owned()), EARLIER),
    ] {
        std::fs::write(record(&w), "").unwrap();
        is_kept(&w, kept.as_deref());
        let mut state = start.clone();
        state.obeya.files.insert(path(FILE), text.clone().into());
        state.obeya.files.remove(&path(APPLIED));
        assert_eq!(doctor(&state, &w).as_deref(), Some(words), "{kept:?}");
        state.obeya.answers = false;
        let why = go(&mut state, &w, &Ends::No).done.unwrap_err();
        assert!(why.contains(words) && state.obeya.starts == 0, "{why}");
        state.obeya.answers = true;
        is_made_one(&mut state, &w, &format!("{kept:?}"));
        assert_eq!(state.obeya.starts, 1, "{kept:?}");
        let at = std::fs::metadata(record(&w)).unwrap();
        assert_eq!(at.permissions().mode() & 0o7777, 0o600);
        // The owner of the test's folder stands in for root.
        assert_eq!(at.uid(), std::fs::metadata(&w.l.root).unwrap().uid());
    }
}

/// An apply that Obeya does not answer in time has started it with the new key:
/// that one is on record, and no later run starts it again.
#[test]
fn an_apply_with_a_slow_start_leaves_nothing_to_give() {
    for kept in [
        None,
        Some(sum(OLD)),
        Some(GIVING.to_owned()),
        Some(ANEW.to_owned()),
    ] {
        let (w, mut state) = upgraded();
        is_kept(&w, kept.as_deref());
        state.obeya.comes_up = false;
        let why = apply(&mut state, &w, &Ends::No).done.unwrap_err();
        assert!(why.contains("still starting"), "{why}");
        assert_eq!(state.obeya.starts, 1);
        let kept = std::fs::read_to_string(record(&w)).unwrap();
        assert_eq!(kept, sum(&key_now(&w)));
        assert_eq!(doctor(&state, &w), None);
        for answers in [false, true] {
            state.obeya.answers = answers;
            is_made_one(&mut state, &w, "after a slow start");
            assert_eq!(state.obeya.starts, 1, "started from the beginning");
        }
    }
}

/// Obeya's first apply, wherever it ends and also with a program that ends at
/// once: it had no key before, so nobody speaks of an earlier one.
#[test]
fn a_first_apply_that_ends_has_no_earlier_key() {
    let (w, mut start) = upgraded();
    start.obeya = Annex {
        there: true,
        pid: 0,
        answers: false,
        ..Annex::default()
    };
    let host = tree(&w.l.root);
    let mut all = all_ends(&start, &w);
    all.push(Ends::No);
    for (ends, comes_up) in all.iter().flat_map(|e| [(e, true), (e, false)]) {
        put_back(&w.l.root, &host);
        let what = format!("{ends:?}, comes up: {comes_up}");
        let mut state = start.clone();
        (state.obeya.comes_up, state.obeya.ends) = (comes_up, !comes_up);
        apply(&mut state, &w, ends);
        assert_ne!(doctor(&state, &w).as_deref(), Some(EARLIER), "{what}");
        is_made_one(&mut state, &w, &what);
    }
}

/// An apply that changes nothing of the key does not say that it does, wherever
/// it ends.
#[test]
fn an_apply_with_the_same_key_leaves_nothing_to_give() {
    let (w, mut start) = upgraded();
    goes(&mut start, &w, "it answers");
    for recorded in [true, false] {
        if !recorded {
            // As an apply of an earlier release leaves it.
            std::fs::remove_file(record(&w)).unwrap();
            let applied = GuestPath::new(APPLIED).unwrap();
            start.obeya.files.insert(applied, b"a digest\n".to_vec());
        }
        let host = tree(&w.l.root);
        for ends in all_ends(&start, &w) {
            put_back(&w.l.root, &host);
            let mut state = start.clone();
            apply(&mut state, &w, &ends);
            let what = format!("recorded: {recorded}, {ends:?}");
            assert_eq!(doctor(&state, &w), None, "{what}");
            let starts = state.obeya.starts;
            is_made_one(&mut state, &w, &what);
            assert_eq!(state.obeya.starts, starts, "{what}: started for nothing");
        }
        put_back(&w.l.root, &host);
    }
}

/// Obeya on for no factory that could not be given the key: the run goes
/// through, and says so while its process runs.
#[test]
fn an_obeya_of_no_factory_that_still_runs_is_told_of() {
    let w = obeya_world();
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, text.replace("annexes = [\"obeya\"]\n", "")).unwrap();
    let mut state = earlier(&w, true);
    state.obeya.answers = false;
    let did = goes(&mut state, &w, "for no factory");
    let told = |l: &&String| l.as_str() == FOR_NOBODY;
    assert_eq!(did.said.iter().filter(told).count(), 1, "{:#?}", did.said);
    assert_eq!(doctor(&state, &w).as_deref(), Some(FOR_NOBODY));
    (state.obeya.pid, state.obeya.key) = (0, None);
    let did = goes(&mut state, &w, "its process is gone");
    assert_eq!(did.said.iter().find(told), None);
    assert_eq!(doctor(&state, &w), None);
}

/// An apply on a workshop that is not handed its sockets, or that gets no answer
/// whether it is, ends in an error before it changes anything, and the workshop
/// runs on.
#[test]
fn an_apply_on_a_workshop_without_its_sockets_changes_nothing() {
    let not = "is not handed its sockets";
    let way = "first run sudo industry workshop create, then run this again";
    for (words, says) in [
        ("", [not, way]),
        ("Error: no answer", ["no answer", "does not say"]),
    ] {
        let (w, mut state) = upgraded();
        state.files.remove(&GuestPath::new(HANDS_OVER).unwrap());
        // All but the lock, which names the run that took it last.
        let host = || {
            let mut all = tree(&w.l.root);
            all.retain(|path, _| !path.ends_with("industry-workshop.lock"));
            all
        };
        let (was, shop) = (host(), state.shop);
        assert_ne!(shop, Shop::Down);
        let mut calls = Vec::new();
        let (done, _) = acts(&mut state, &w, None, |f| {
            if !words.is_empty() {
                f.port().guest(move |t, run, _, _| {
                    let ours = exec_text(t, run).ends_with(&format!("test -e {HANDS_OVER}"));
                    ours.then(|| Ran {
                        ended: Ended::Exit(1),
                        stdout: Vec::new(),
                        said: words.to_owned(),
                    })
                });
            }
            let done = applies(f, &w.l, (&w.repo, &w.secrets), &mut |_| ());
            calls = f.port().calls();
            done
        });
        let why = done.unwrap_err();
        for part in says {
            assert!(why.contains(part), "{part}: {why}");
        }
        assert!(why.contains("The workshop was not changed"), "{why}");
        let changed: Vec<_> = calls.iter().map(shown).filter(|c| !c.0).collect();
        assert!(changed.is_empty(), "{changed:#?}");
        assert_eq!(state.shop, shop);
        let now = host();
        let changed: Vec<_> = now
            .iter()
            .filter(|(at, text)| was.get(*at) != Some(text))
            .collect();
        assert!(changed.is_empty() && now.len() == was.len(), "{changed:?}");
    }
}
