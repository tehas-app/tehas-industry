//! The key between the workshop and Obeya made anew by `workshop create`: once
//! on a host that has no mark of it, wherever a run ends, and with both
//! of them on one key at the end or somebody told what is to be done.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};

use provision::{Presence, Run};
use service_containers::annex_key_off;
use service_containers::workshop::Renew;
use settings::envfile::value_of;

use super::*;
use crate::common::fake::exec_text;
use crate::program::run_renewing;
use crate::workshop::with_obeya;

mod apply;

const KEY: &str = "INDUSTRY_ANNEX_OBEYA_KEY";
const OLD: &str = "old-key-0123456789abcdef0123456789abcdef";
const MARK: &str = "# Obeya's key: made anew by 2.3.\n";
const FILE: &str = "/etc/tehas-obeya/key.env";
const APPLIED: &str = "/var/lib/tehas-obeya.applied";
const UNIT: &str = "tehas-obeya.service";
const EARLIER: &str = "Obeya still goes by its earlier key, so it and the workshop refuse each \
                       other. This gives it the new one: sudo industry annex apply obeya";
const TO_BE_MADE: &str =
    "Obeya's key is to be made new. This does it: sudo industry workshop create";

/// Obeya's container.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Annex {
    there: bool,
    runs: bool,
    /// Its process, 0 for none, and how often it was started.
    pid: u32,
    starts: u32,
    /// Whether that process answers, and whether one started from here on does.
    answers: bool,
    comes_up: bool,
    /// The process ends as soon as it is started.
    ends: bool,
    /// The key its process started with.
    key: Option<String>,
    /// An `annex apply` is at work in it.
    applies: bool,
    pub(super) files: Files,
}

impl Default for Annex {
    fn default() -> Annex {
        Annex {
            there: false,
            runs: true,
            pid: 7,
            starts: 0,
            answers: true,
            comes_up: true,
            ends: false,
            key: None,
            applies: false,
            files: Files::new(),
        }
    }
}

impl Annex {
    /// Obeya as an apply left it, with `key`.
    fn with(key: &str) -> Annex {
        let path = |p: &str| GuestPath::new(p).unwrap();
        Annex {
            there: true,
            key: Some(key.to_owned()),
            files: Files::from([
                (path(FILE), format!("{KEY}={key}\n").into()),
                (path(APPLIED), b"a digest\n".to_vec()),
            ]),
            ..Annex::default()
        }
    }

    pub(super) fn stands(&self, f: &Fake) {
        if !self.there {
            return;
        }
        let presence = match self.runs {
            true => Presence::Running,
            false => Presence::Stopped,
        };
        f.there(Service::Obeya, presence);
        load(f.port(), &Target::Service(Service::Obeya), &self.files);
        let asks = |retries: &str, up: bool| {
            f.answer(&["curl", retries, ":8493/"], i32::from(!up), "");
        };
        asks("--retry 0 ", self.answers);
        asks("--retry ", self.comes_up);
    }

    fn starts_again(&mut self, files: &Files) {
        self.starts += 1;
        self.answers = self.comes_up;
        self.pid = if self.ends { 0 } else { self.pid + 1 };
        self.key = files
            .get(&GuestPath::new(FILE).unwrap())
            .and_then(|b| value_of(&String::from_utf8_lossy(b), KEY));
    }

    pub(super) fn does(&mut self, run: &Run, files: &mut Files) -> Option<Ran> {
        let args: Vec<&str> = run.cmd.args().iter().map(String::as_str).collect();
        let mut stdout = String::new();
        match (run.cmd.program(), &args[..]) {
            ("systemctl", ["show", ..]) => stdout = format!("MainPID={}\nNRestarts=0\n", self.pid),
            ("systemctl", ["try-restart", UNIT]) => {
                if self.pid != 0 {
                    self.starts_again(files);
                }
            }
            ("rm", ["-f", "--", path]) => {
                files.remove(&GuestPath::new(path).unwrap());
            }
            ("true", _) => {}
            _ if self.applies => return Some(self.is_applied_to(run, files)),
            _ => panic!(
                "nothing else is asked of Obeya: {}",
                exec_text(&Target::Service(Service::Obeya), run)
            ),
        }
        Some(Ran {
            ended: Ended::Exit(0),
            stdout: stdout.into_bytes(),
            said: String::new(),
        })
    }
}

pub(super) fn in_the_workshop(files: &Files) -> Option<String> {
    let text = files.get(&GuestPath::new(&format!("{SECRETS}/{KEY}")).unwrap())?;
    Some(String::from_utf8_lossy(text).trim_end().to_owned())
}

/// The host of these laws, its secrets with [`OLD`] in the shared layer.
fn obeya_world() -> World {
    let w = named_world();
    with_obeya(&w);
    let at = w.secrets.join("industry.env");
    let text = std::fs::read_to_string(&at).unwrap();
    std::fs::write(at, format!("{text}{KEY}={OLD}\n")).unwrap();
    w
}

/// How a run ends early.
#[derive(Clone, Debug)]
enum Ends {
    No,
    /// One step fails.
    Fails(Cut),
    /// Its process is gone at so many lines.
    Killed(usize),
    /// Its process is gone while it writes the secrets: before or after.
    KilledInTheSecrets(bool),
    /// The secrets' disk is full.
    SecretsFull,
}

struct Did {
    done: Result<(), String>,
    said: Vec<String>,
    /// How many keys it made.
    made: usize,
    cuts: Vec<Cut>,
    lines: Vec<String>,
}

fn key_now(w: &World) -> String {
    let text = std::fs::read_to_string(w.secrets.join("industry.env")).unwrap();
    value_of(&text, KEY).unwrap_or_else(|| "no key of Obeya's".to_owned())
}

/// The next key: told apart by its number, whichever run made it.
fn next_key(w: &World) -> String {
    let had = key_now(w);
    let n: u32 = had
        .strip_prefix("new-key-")
        .map_or(0, |n| n[..4].parse().unwrap());
    format!("new-key-{:04}-abcdef0123456789abcdef", n + 1)
}

/// One run of `create` on `state`, which installs Caddy or finds it there.
fn run_once(state: &mut State, w: &World, ends: &Ends, installs_caddy: bool) -> Did {
    let ran_anew = state.caddy.as_deref().is_some_and(has_all_of_now);
    let mut said = Vec::new();
    let made = Cell::new(0);
    let mut lines = Vec::new();
    let cut = match ends {
        Ends::Fails(cut) => Some(cut),
        _ => None,
    };
    let (done, cuts) = acts(state, w, cut, |f| {
        if installs_caddy {
            f.answer(&["sh -c command -v caddy"], 1, "");
        }
        let renew = |name: &str, _: &mut dyn FnMut(&str)| {
            assert_eq!(name, KEY);
            let names = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
            let started = f.ran().iter().any(|l| l == "systemctl restart caddy");
            assert!(
                has_all_of_now(&names),
                "the new key before the names of now"
            );
            assert!(
                started || ran_anew,
                "the new key before Caddy has started anew"
            );
            if matches!(ends, Ends::KilledInTheSecrets(false)) {
                panic!("killed");
            }
            if matches!(ends, Ends::SecretsFull) {
                return Err("No space left on device".to_owned());
            }
            let at = w.secrets.join("industry.env");
            let text = std::fs::read_to_string(&at).unwrap();
            std::fs::write(at, text.replace(&key_now(w), &next_key(w))).unwrap();
            made.set(made.get() + 1);
            if matches!(ends, Ends::KilledInTheSecrets(true)) {
                panic!("killed");
            }
            Ok(())
        };
        let renew: &Renew<'_> = &renew;
        let went = catch_unwind(AssertUnwindSafe(|| {
            run_renewing(f, w, Some(renew), &mut |line| {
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
    let keys = [OLD.to_owned(), key_now(w)];
    let words = said.iter().chain(&lines).chain(done.as_ref().err());
    for line in words {
        let told = keys.iter().any(|k| line.contains(k.as_str()));
        assert!(!told, "a key is told: {line}");
    }
    let apart = ["industry-gateway", "industry-loop"];
    let others = |l: &&String| l.contains("systemctl") && apart.iter().any(|u| l.contains(u));
    assert_eq!(lines.iter().find(others), None, "started for nothing");
    Did {
        done,
        said,
        made: made.get(),
        cuts,
        lines,
    }
}

fn go(state: &mut State, w: &World, ends: &Ends) -> Did {
    run_once(state, w, ends, false)
}

fn go_with(state: &mut State, w: &World, installs_caddy: bool) -> Did {
    run_once(state, w, &Ends::No, installs_caddy)
}

fn goes(state: &mut State, w: &World, what: &str) -> Did {
    let did = go(state, w, &Ends::No);
    if let Err(e) = &did.done {
        panic!("{what}: {e}");
    }
    did
}

fn word_file(w: &World) -> String {
    std::fs::read_to_string(w.l.root.join(CADDYS)).unwrap_or_default()
}

fn has_mark(w: &World) -> bool {
    let text = word_file(w);
    let at = text.find(MARK);
    assert!(at.is_none_or(|at| at == NEVER_LOGGED.len()), "{text}");
    assert!(at.is_none() || text.starts_with(NEVER_LOGGED), "{text}");
    at.is_some()
}

fn doctor(state: &State, w: &World) -> Option<String> {
    let shared = Arc::new(Mutex::new(state.clone()));
    let f = host(&shared, w, None);
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
    annex_key_off(&f, &w.l, &s.settings, Ok(Some(key_now(w))))
}

fn words_of_caddys_start(state: &State, w: &World) -> Option<String> {
    let shared = Arc::new(Mutex::new(state.clone()));
    let f = host(&shared, w, None);
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
    names::word_off(&f, &w.l, &s.settings)
}

/// How much of now Caddy's file has before the run.
#[derive(Clone, Copy, Debug, PartialEq)]
enum OfNow {
    Nothing,
    TheWord,
    All,
}

/// A host with [`OLD`] on both sides and no record of it, whose Caddy has the
/// names of now already, or not.
fn earlier(w: &World, names_of_now: bool) -> State {
    earlier_with(
        w,
        if names_of_now {
            OfNow::All
        } else {
            OfNow::Nothing
        },
    )
}

fn earlier_with(w: &World, out: OfNow) -> State {
    let mut state = match out {
        OfNow::Nothing => with_a_logged_word(w),
        OfNow::TheWord | OfNow::All => after(w, Whole),
    };
    if out == OfNow::TheWord {
        let at = w.l.root.join("etc/caddy/Caddyfile");
        let names = the_word_alone(&std::fs::read_to_string(&at).unwrap());
        std::fs::write(&at, &names).unwrap();
        std::fs::write(w.l.caddy_started(), "of that file\n").unwrap();
        state.caddy = Some(names);
    }
    let at = w.l.root.join(CADDYS);
    std::fs::write(&at, word_file(w).replace(MARK, "")).unwrap();
    let _ = std::fs::remove_file(w.l.root.join("etc/industry/obeya-key"));
    state.obeya = Annex::with(OLD);
    assert_eq!(state.shop_key.as_deref(), Some(OLD));
    state
}

/// Both sides go by the key that the secrets have, which is a new one, and
/// nothing is left to do.
fn is_done(state: &State, w: &World, what: &str) {
    is_whole(state, what);
    let key = key_now(w);
    assert_ne!(key, OLD, "{what}: the key of before");
    let shop = state.shop_key.as_deref();
    assert_eq!(shop, Some(&*key), "{what}: the workshop");
    let obeya = state.obeya.key.as_deref();
    assert_eq!(obeya, Some(&*key), "{what}: Obeya");
    assert!(has_mark(w), "{what}: no mark");
    assert_eq!(doctor(state, w), None, "{what}");
    assert_eq!(words_of_caddys_start(state, w), None, "{what}");
}

/// What holds wherever a run ends: the next one makes a key, or the workshop
/// goes by the one that is to stay; and where the two are apart doctor says so.
fn holds_for_the_key(state: &State, w: &World, what: &str) {
    if key_now(w) != OLD {
        let names = std::fs::read_to_string(w.l.root.join("etc/caddy/Caddyfile")).unwrap();
        let runs = state.caddy.as_deref().is_some_and(has_all_of_now);
        assert!(
            runs && has_all_of_now(&names),
            "{what}: the new key before Caddy has started anew"
        );
    }
    if has_mark(w) {
        let shop = &state.shop_key;
        assert!(
            shop.is_none() || *shop == Some(key_now(w)),
            "{what}: the mark before the workshop has started"
        );
        assert_ne!(key_now(w), OLD, "{what}: the mark before the new key");
    }
    if state.shop != Shop::Down && state.obeya.key != state.shop_key {
        assert!(doctor(state, w).is_some(), "{what}: apart, and unsaid");
    }
}

#[test]
fn an_upgrade_makes_the_key_anew_once_and_gives_it_to_both() {
    for out in [OfNow::Nothing, OfNow::TheWord, OfNow::All] {
        let w = obeya_world();
        let mut state = earlier_with(&w, out);
        assert_eq!(doctor(&state, &w).as_deref(), Some(TO_BE_MADE));
        let word = state.word();
        let did = goes(&mut state, &w, "the upgrade");
        is_done(&state, &w, "the upgrade");
        assert_eq!(did.made, 1);
        assert_eq!(state.obeya.starts, 1);
        // The word stays where its file says so, and so do the sign-ins.
        assert_eq!(state.word() == word, out != OfNow::Nothing, "{out:?}");
        let by_name = format!("{KEY} is made anew");
        assert!(
            did.said.iter().any(|l| l.contains(&by_name)),
            "{:#?}",
            did.said
        );
        let at = |part: &str| {
            let at = did.lines.iter().rposition(|l| l.contains(part));
            at.unwrap_or_else(|| panic!("no {part} in {:#?}", did.lines))
        };
        let shop = at("systemctl restart industry-workshop.service");
        assert!(shop < at(CADDYS) && at(CADDYS) < at(&format!("put obeya:{FILE}")));

        for run in 2..4 {
            let before = state.clone();
            let did = goes(&mut state, &w, "again");
            assert_eq!(did.made, 0, "run {run} makes another");
            assert_eq!(state, before, "run {run} changes something");
        }
    }
}

#[test]
fn an_upgrade_that_ends_anywhere_is_made_whole_by_the_next() {
    ends_everywhere(OfNow::Nothing);
}

#[test]
fn an_upgrade_that_keeps_the_word_and_ends_anywhere_is_made_whole_by_the_next() {
    ends_everywhere(OfNow::TheWord);
}

#[test]
fn a_run_that_makes_the_key_alone_and_ends_anywhere_is_made_whole_by_the_next() {
    ends_everywhere(OfNow::All);
}

fn ends_everywhere(out: OfNow) {
    let w = obeya_world();
    let start = earlier_with(&w, out);
    let host = tree(&w.l.root);
    let secrets = tree(&w.secrets);
    let mut whole = start.clone();
    let did = goes(&mut whole, &w, "whole");
    assert!(did.cuts.len() > 30 && did.said.len() > 30);
    let mut all: Vec<Ends> = did.cuts.into_iter().map(Ends::Fails).collect();
    all.extend((0..did.said.len()).map(Ends::Killed));
    all.extend([false, true].map(Ends::KilledInTheSecrets));
    all.push(Ends::SecretsFull);
    let mut seen = None;
    for ends in &all {
        put_back(&w.l.root, &host);
        put_back(&w.secrets, &secrets);
        let what = format!("{out:?}, {ends:?}");
        let mut at = start.clone();
        let did = go(&mut at, &w, ends);
        holds_for_the_key(&at, &w, &what);
        if did.done.is_ok() {
            is_done(&at, &w, &what);
        }
        let left = (at.clone(), tree(&w.l.root), tree(&w.secrets));
        if seen.as_ref() == Some(&left) {
            continue;
        }
        let marked = has_mark(&w);
        let did = goes(&mut at, &w, &what);
        assert_eq!(did.made, usize::from(!marked), "{what}: keys made after it");
        is_done(&at, &w, &what);
        let before = at.clone();
        assert_eq!(goes(&mut at, &w, &what).made, 0, "{what}: a third");
        assert_eq!(at, before, "{what}: a third");
        seen = Some(left);
    }
}

/// Obeya's container is stopped: the workshop has its new key and the mark is
/// there, so no later run makes another or starts the workshop again, and each
/// says what is left to do until it is done.
#[test]
fn a_stopped_obeya_is_told_of_until_it_has_the_key() {
    let w = obeya_world();
    let mut state = earlier(&w, true);
    state.obeya.runs = false;
    let mut last = None;
    for run in 1..4 {
        let word = state.word();
        let did = go(&mut state, &w, &Ends::No);
        let why = did.done.expect_err("Obeya has the key of before");
        assert!(why.contains(EARLIER), "{why}");
        assert_eq!(did.made, usize::from(run == 1), "run {run}");
        assert_eq!(state.word(), word, "run {run}: everybody signs in again");
        assert!(has_mark(&w), "run {run}");
        let restarts = |l: &String| l.ends_with("systemctl restart industry-workshop.service");
        assert_eq!(did.lines.iter().any(restarts), run == 1, "run {run}");
        assert!(doctor(&state, &w).is_some(), "run {run}");
        let key = key_now(&w);
        assert!(last.replace(key.clone()).is_none_or(|had| had == key));
        assert_eq!(state.shop_key, last);
    }
    // Started by hand it comes up with the key of before.
    state.obeya.runs = true;
    assert_eq!(doctor(&state, &w).as_deref(), Some(EARLIER));
    let did = goes(&mut state, &w, "it runs again");
    assert_eq!(did.made, 0);
    is_done(&state, &w, "it runs again");
    // Stopped with the key on record: nothing is left to say.
    state.obeya.runs = false;
    goes(&mut state, &w, "stopped with the key");
    assert_eq!(doctor(&state, &w), None);
}

/// Obeya in a first start that takes long is not started from the beginning.
#[test]
fn an_obeya_that_does_not_answer_yet_is_left_to_its_start() {
    let w = obeya_world();
    let mut state = earlier(&w, true);
    state.obeya.answers = false;
    for run in 1..4 {
        let did = go(&mut state, &w, &Ends::No);
        let why = did.done.expect_err("it has the key of before");
        assert!(
            why.contains(EARLIER) && why.contains("Once it answers"),
            "{why}"
        );
        assert_eq!(did.made, usize::from(run == 1), "run {run}");
        assert_eq!(state.obeya.starts, 0, "run {run}: started in its middle");
        assert_eq!(doctor(&state, &w).as_deref(), Some(EARLIER));
    }
    state.obeya.answers = true;
    goes(&mut state, &w, "it answers");
    is_done(&state, &w, "it answers");
    assert_eq!(state.obeya.starts, 1);
    // And with the key of now it is left alone, answering or not.
    state.obeya.answers = false;
    goes(&mut state, &w, "slow with the key");
    assert_eq!(state.obeya.starts, 1);
}

/// It has the key and is slow to come up, or ends at once.
#[test]
fn an_obeya_that_does_not_come_up_with_the_key_is_told_of() {
    let w = obeya_world();
    let mut state = earlier(&w, true);
    state.obeya.comes_up = false;
    let did = goes(&mut state, &w, "slow");
    let still = "Obeya has its new key and is still starting";
    assert!(
        did.said.iter().any(|l| l.contains(still)),
        "{:#?}",
        did.said
    );
    is_done(&state, &w, "slow");
    goes(&mut state, &w, "slow, again");
    assert_eq!(state.obeya.starts, 1);

    let w = obeya_world();
    let mut state = earlier(&w, true);
    (state.obeya.comes_up, state.obeya.ends) = (false, true);
    let why = go(&mut state, &w, &Ends::No).done.unwrap_err();
    assert!(why.contains("journalctl -u tehas-obeya.service"), "{why}");
    assert!(has_mark(&w));
}

/// Obeya runs and giving it the key fails: the mark is written all the same,
/// the run fails and says so, and so do the next one and doctor until it is done.
#[test]
fn a_key_that_obeya_cannot_be_given_is_told_of_until_it_is() {
    for part in [
        format!("put obeya:{FILE}"),
        format!("exec obeya: rm -f -- {APPLIED}"),
        format!("exec obeya: systemctl try-restart {UNIT}"),
    ] {
        let w = obeya_world();
        let start = earlier(&w, true);
        let (host, secrets) = (tree(&w.l.root), tree(&w.secrets));
        let whole = goes(&mut start.clone(), &w, "whole");
        put_back(&w.l.root, &host);
        put_back(&w.secrets, &secrets);
        let named = |c: &&Cut| match c {
            Cut::Command(_, line) | Cut::Call(_, _, line) => line.starts_with(&part),
            Cut::Host(_) => false,
        };
        let cut = whole.cuts.iter().find(named);
        let cut = cut.unwrap_or_else(|| panic!("no {part}: {:#?}", whole.cuts));
        let mut state = start;
        let did = go(&mut state, &w, &Ends::Fails(cut.clone()));
        let why = did.done.expect_err("Obeya has the key of before");
        assert!(why.contains(EARLIER), "{part}: {why}");
        assert!(has_mark(&w), "{part}: no mark");
        assert_eq!(state.obeya.key.as_deref(), Some(OLD), "{part}");
        assert_eq!(doctor(&state, &w).as_deref(), Some(EARLIER), "{part}");
        let did = goes(&mut state, &w, &part);
        assert_eq!(did.made, 0, "{part}");
        is_done(&state, &w, &part);
    }
}

/// Without Obeya in the settings, or without its container, nothing is made,
/// nothing is said and nothing starts.
#[test]
fn a_host_without_obeya_is_left_as_it_is() {
    let w = named_world();
    let mut state = with_a_logged_word(&w);
    // Its container is left from before.
    state.obeya = Annex::with(OLD);
    let did = goes(&mut state, &w, "no Obeya in the settings");
    assert_eq!((did.made, state.obeya.starts), (0, 0));
    assert_eq!(doctor(&state, &w), None);
    assert!(!has_mark(&w));
    let of_it = |l: &&String| l.to_lowercase().contains("obeya");
    assert_eq!(did.said.iter().find(of_it), None);

    let w = obeya_world();
    let mut state = earlier(&w, true);
    state.obeya.there = false;
    let did = goes(&mut state, &w, "no container of Obeya");
    assert_eq!((did.made, has_mark(&w)), (0, false));
    assert_eq!(state.shop_key.as_deref(), Some(OLD));
    assert_eq!(doctor(&state, &w), None);
    let acted = |l: &&String| l.contains("obeya:");
    assert_eq!(did.lines.iter().find(acted), None);
}

/// The settings and the secrets of [`obeya_world`], on a host without `names`.
fn world_without_names() -> World {
    let w = full_world();
    with_obeya(&w);
    let at = w.secrets.join("industry.env");
    let text = std::fs::read_to_string(&at).unwrap();
    std::fs::write(at, format!("{text}{KEY}={OLD}\n")).unwrap();
    w
}

/// Without `names` no key is made anew. So a run goes through and changes
/// nothing of Obeya, stopped or running, with an apply on record in its
/// container or none, and neither it nor doctor has a word of a key.
#[test]
fn a_host_without_names_is_left_as_it_is() {
    for (runs, applied) in [(false, true), (true, false)] {
        let what = format!("runs: {runs}, applied: {applied}");
        let w = world_without_names();
        let mut state = State::new();
        goes(&mut state, &w, "the workshop alone");
        state.obeya = Annex::with(OLD);
        state.obeya.runs = runs;
        if !applied {
            let at = GuestPath::new(APPLIED).unwrap();
            state.obeya.files.remove(&at);
        }
        let before = state.obeya.clone();
        assert_eq!(doctor(&state, &w), None, "{what}");
        for _ in 0..2 {
            let did = goes(&mut state, &w, &what);
            assert_eq!((did.made, key_now(&w).as_str()), (0, OLD), "{what}");
            assert!(state.obeya == before, "{what}: Obeya changed");
            let of_it = |l: &&String| l.contains("Obeya") || l.contains(KEY);
            assert_eq!(did.said.iter().find(of_it), None, "{what}");
            assert_eq!(doctor(&state, &w), None, "{what}");
        }
        assert!(!w.l.root.join("etc/industry/obeya-key").exists(), "{what}");
    }
}

/// A key was made anew and Obeya does not have it yet, as it is stopped or as
/// the run ended right after the secrets had it, and then the `names` are taken
/// out: each run and doctor say what is left to do until Obeya has the key.
#[test]
fn a_key_made_anew_is_given_also_once_the_names_are_taken_out() {
    for ends in [Ends::No, Ends::KilledInTheSecrets(true)] {
        let what = format!("{ends:?}");
        let w = obeya_world();
        let mut state = earlier(&w, true);
        state.obeya.runs = false;
        let did = go(&mut state, &w, &ends);
        did.done.expect_err("Obeya has the key of before");
        assert_eq!(did.made, 1, "{what}");
        let key = key_now(&w);
        let answers = provision::layout::Answers {
            names: None,
            ..provision::layout::load(&w.l).unwrap().unwrap()
        };
        provision::layout::save(&w.l, &answers).unwrap();
        for _ in 0..2 {
            assert!(doctor(&state, &w).is_some(), "{what}: unsaid");
            let did = go(&mut state, &w, &Ends::No);
            let why = did.done.expect_err("Obeya has the key of before");
            assert!(why.contains(EARLIER), "{what}: {why}");
            assert_eq!(did.made, 0, "{what}");
        }
        state.obeya.runs = true;
        assert_eq!(doctor(&state, &w).as_deref(), Some(EARLIER), "{what}");
        let did = goes(&mut state, &w, "it runs again");
        assert_eq!((did.made, state.obeya.starts), (0, 1), "{what}");
        assert_eq!(state.obeya.key.as_ref(), Some(&key), "{what}: Obeya");
        assert_eq!(state.shop_key.as_ref(), Some(&key), "{what}: the workshop");
        assert_eq!(doctor(&state, &w), None, "{what}");
        // It has the key, so nobody looks at it from here on.
        state.obeya.runs = false;
        goes(&mut state, &w, "stopped with the key");
        assert_eq!(doctor(&state, &w), None, "{what}");
    }
}

/// Without a workshop in the settings a run, an `init` that makes a first key and
/// doctor leave the key, the word's file and Obeya as they are, and say nothing
/// of them.
#[test]
fn a_host_without_a_workshop_is_left_as_it_is() {
    let w = obeya_world();
    let mut state = earlier(&w, true);
    // Both containers are left from before, and a key and a Caddy of now.
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
    let mut without = s.settings.clone();
    without.workshop = None;
    let shared = Arc::new(Mutex::new(state.clone()));
    let f = host(&shared, &w, None);
    assert_eq!(
        annex_key_off(&f, &w.l, &without, Ok(Some(key_now(&w)))),
        None
    );
    let shared = Arc::new(Mutex::new(State::new()));
    let f = host(&shared, &w, None);
    f.port().machine(
        &Target::Service(Service::Workshop),
        provision::Presence::Missing,
    );
    let word = word_file(&w);
    service_containers::first_annex_key(&f, &w.l, &without, &mut |l| panic!("{l}"));
    assert_eq!(word_file(&w), word);
    service_containers::first_annex_key(&f, &w.l, &s.settings, &mut |_| {});
    assert!(
        has_mark(&w),
        "with a workshop in the settings it is written"
    );
    std::fs::write(w.l.root.join(CADDYS), word).unwrap();

    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let from = text.find("\n[workshop").unwrap();
    // The settings take no Obeya without a workshop.
    std::fs::write(&toml, &text[..from]).unwrap();
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap();
    assert!(s.settings.workshop.is_none() && !s.settings.obeya_on());
    let (word, before) = (word_file(&w), state.obeya.clone());
    let did = go(&mut state, &w, &Ends::No);
    did.done.expect_err("there is no workshop to make");
    let shared = Arc::new(Mutex::new(state.clone()));
    let f = host(&shared, &w, None);
    let mut said = did.said;
    service_containers::first_annex_key(&f, &w.l, &s.settings, &mut |l| said.push(l.to_owned()));
    assert_eq!((did.made, key_now(&w).as_str()), (0, OLD));
    assert_eq!(word_file(&w), word);
    assert!(state.obeya == before && f.ran().is_empty());
    assert_eq!(said, [""; 0]);
    assert_eq!(doctor(&state, &w), None);
}

/// A run that writes the word's file again keeps the mark in it, and a release
/// that knows no such mark takes it away, so the next upgrade makes a new key.
#[test]
fn the_mark_stays_with_a_word_that_is_written_again_and_goes_with_an_older_release() {
    let w = obeya_world();
    let mut state = earlier(&w, true);
    goes(&mut state, &w, "the upgrade");
    // Caddy's file with another end, as after an edit: it is written again.
    let text = word_file(&w);
    std::fs::write(w.l.root.join(CADDYS), format!("{text}\n")).unwrap();
    let did = goes(&mut state, &w, "written again");
    assert_eq!(did.made, 0);
    assert_eq!(word_file(&w), text);
    is_done(&state, &w, "written again");

    let key = key_now(&w);
    let earlier = word_file(&w).replace(NEVER_LOGGED, "").replace(MARK, "");
    std::fs::write(w.l.root.join(CADDYS), earlier).unwrap();
    let did = goes(&mut state, &w, "after an older release");
    assert_eq!(did.made, 1);
    assert_ne!(key_now(&w), key);
    is_done(&state, &w, "after an older release");
}

/// A run that reads its secrets where it cannot write them makes no key, says
/// so, and writes no mark.
#[test]
fn a_run_that_cannot_write_its_secrets_says_who_can() {
    let w = obeya_world();
    let mut state = earlier(&w, true);
    let mut said = Vec::new();
    let (done, _) = acts(&mut state, &w, None, |f| {
        run_renewing(f, &w, None, &mut |l| said.push(l.to_owned()))
    });
    done.unwrap();
    assert!(!has_mark(&w));
    assert_eq!(key_now(&w), OLD);
    let told = |l: &String| l.contains(KEY) && l.contains("sudo industry workshop create");
    assert!(said.iter().any(told), "{said:#?}");
}

/// Obeya on for no factory: nobody asks it, and an apply takes it down. The run
/// does not fail for it.
#[test]
fn an_obeya_of_no_factory_fails_no_run() {
    let w = obeya_world();
    let mut state = earlier(&w, true);
    state.obeya.runs = false;
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, text.replace("annexes = [\"obeya\"]\n", "")).unwrap();
    goes(&mut state, &w, "for no factory");
    assert_eq!(doctor(&state, &w), None);
}

/// A host whose Caddy industry installs in this run, with Obeya in the settings,
/// has the mark from the start: its first key is the only one, also once an
/// apply has made Obeya's container.
#[test]
fn a_host_that_begins_with_obeya_keeps_its_first_key() {
    let w = obeya_world();
    let mut state = State::new();
    let did = go_with(&mut state, &w, true);
    did.done.unwrap();
    assert_eq!((did.made, has_mark(&w)), (0, true));
    state.obeya = Annex::with(OLD);
    assert_eq!(goes(&mut state, &w, "after the apply").made, 0);
    assert_eq!(key_now(&w), OLD);
    assert_eq!(state.shop_key, state.obeya.key);
    assert_eq!(state.obeya.starts, 0);

    // On one whose Caddy was there before, the mark waits for the new key.
    let w = obeya_world();
    let mut state = State::new();
    go_with(&mut state, &w, false).done.unwrap();
    assert!(!has_mark(&w));
}

/// Where the host cannot keep that the key is being made anew, the run ends
/// before it is, with nothing changed, and says why; the next run with room
/// makes it.
#[test]
fn a_host_that_cannot_keep_that_the_key_is_made_anew_changes_nothing() {
    let w = obeya_world();
    let mut state = earlier_with(&w, OfNow::Nothing);
    let key = key_now(&w);
    let record = w.l.root.join("etc/industry/obeya-key");
    std::fs::create_dir_all(record.join("full")).unwrap();
    let did = go(&mut state, &w, &Ends::No);
    let why = did.done.unwrap_err();
    assert!(why.contains("cannot keep that it is"), "{why}");
    assert_eq!((did.made, key_now(&w), has_mark(&w)), (0, key, false));
    assert_eq!(
        (state.obeya.starts, state.obeya.key.as_deref()),
        (0, Some(OLD))
    );
    holds_for_the_key(&state, &w, "no room");
    std::fs::remove_dir_all(&record).unwrap();
    goes(&mut state, &w, "with room again");
    is_done(&state, &w, "with room again");
}

/// Where the host cannot keep that Obeya is being given its key, Obeya is left
/// as it is and the run says so.
#[test]
fn a_host_that_cannot_keep_which_key_obeya_has_leaves_it_alone() {
    let w = obeya_world();
    let mut state = earlier(&w, true);
    // The key is made anew while Obeya is stopped; then it runs, and the
    // record has no room.
    state.obeya.runs = false;
    assert_eq!(go(&mut state, &w, &Ends::No).made, 1);
    state.obeya.runs = true;
    let starts = state.obeya.starts;
    let record = w.l.root.join("etc/industry/obeya-key");
    std::fs::remove_file(&record).unwrap();
    std::fs::create_dir_all(record.join("full")).unwrap();
    let did = go(&mut state, &w, &Ends::No);
    let why = did.done.unwrap_err();
    assert!(why.contains(EARLIER), "{why}");
    assert_eq!(
        (did.made, state.obeya.starts, has_mark(&w)),
        (0, starts, true)
    );
    std::fs::remove_dir_all(&record).unwrap();
    goes(&mut state, &w, "with room again");
    is_done(&state, &w, "with room again");
}
