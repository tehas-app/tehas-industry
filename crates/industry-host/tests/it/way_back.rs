//! The way back from 2.3 to 2.2: 2.2 knows nothing of the workshop's sockets,
//! so 2.3's program has them out of the container before a program of 2.2 is in
//! place. Cut before any of its steps, it ends with a workshop that answers,
//! whoever finishes it. The host's files are real; the workshop is a model of
//! what the two releases' `workshop create` do.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use industry_host::upgrade::{run, unfinished};
use provision::layout::Layout;
use provision::{Call, Fault, Op, Presence, Ran, Said, Times};

use crate::common::Host;
use crate::host_upgrade::{
    Release, Standing, containers, host, in_place, program_taken_down, release_package_bytes,
    signed, upgraded_by_2_1_3, with_an_unknown_table, with_workshop_settings, workshop,
    workshop_create_line,
};

const OLD: &str = "v2.2.3";
const NEW: &str = "v2.3.1";
/// Another release that has the sockets.
const OLD_2_3: &str = "v2.3.0";
/// A release that knows no record of a cut upgrade.
const NO_RECORD: &str = "v2.2.2";
/// A candidate of the first release that has the sockets.
const CANDIDATE: &str = "v2.3.0-rc.1";
/// The first release that reads its factories over HTTPS.
const READS: &str = "v2.4.0";
/// The Interface's program, which 2.2 does not have.
const PROGRAM: &str = service_containers::workshop::PROGRAM;

/// The steps by what a run says of them.
const TAKES_OUT: &str = "take away what hands the people's address";
const TO_THE_DISK: &str = "write that to the container's disk";
const FIRST_PROGRAM: &str = "put v2.2.3's industry in place";
const CREATE: &str = "bring the workshop's container up to date";

fn releases() -> [Release; 6] {
    [
        Release::new(OLD, "v8.0.0", b"the first files", true),
        Release::new(OLD_2_3, "v8.1.0", b"the next files", true),
        Release::new(NEW, "v8.2.0", b"the last files", true),
        Release::new(NO_RECORD, "v7.9.0", b"the files before", true),
        Release::new(CANDIDATE, "v8.0.1", b"the files between", true),
        Release::new(READS, "v8.3.0", b"the files of now", true),
    ]
}

/// The workshop's container, between two steps.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shop {
    /// What 2.3 made for the sockets is there.
    sockets: bool,
    answers: bool,
}

const OF_2_3: Shop = Shop {
    sockets: true,
    answers: true,
};
const OF_2_2: Shop = Shop {
    sockets: false,
    answers: true,
};

impl Shop {
    /// `industry workshop create` of the release `tag`: 2.3's makes its sockets,
    /// and 2.2's leaves those that it finds, on which its workshop never starts.
    fn create(&mut self, tag: &str) {
        let knows = tag.starts_with("v2.3.") || tag == READS;
        self.answers = knows || !self.sockets;
        self.sockets |= knows;
    }

    /// The step `what`, which has ended, by the program of `tag`.
    fn after(&mut self, what: &str, tag: &str) {
        if what.starts_with(TAKES_OUT) {
            *self = Shop {
                sockets: false,
                answers: false,
            };
        } else if what == CREATE {
            self.create(tag);
        }
    }
}

/// What the workshop's container answers of its unit and its files, by whether
/// the workshop was taken `down` and not brought up since.
fn answers_as_it_is(h: &Host, down: &Arc<AtomicBool>) {
    let down = Arc::clone(down);
    h.port().guest(move |_, run, _, _| {
        let args = run.cmd.args();
        let has = |word: &str| args.iter().any(|a| a.contains(word));
        if has("take-down") {
            down.store(true, Ordering::Relaxed);
            return None;
        }
        let is_down = i32::from(down.load(Ordering::Relaxed));
        let code = match run.cmd.program() {
            "systemctl" if has("is-active") && has("industry-workshop.service") => 3 * is_down,
            "test" if has("zzzz-waits.conf") => 1,
            "test" if has("industry-workshop.applied") || has("interface.conf") => is_down,
            _ => return None,
        };
        Some(Ran {
            ended: provision::Ended::Exit(code),
            stdout: Vec::new(),
            said: String::new(),
        })
    });
}

/// A host on [`NEW`] whose workshop runs.
struct Way {
    _root: testing::TestDir,
    l: Layout,
    h: Host,
    releases: [Release; 6],
    shop: Shop,
    down: Arc<AtomicBool>,
    said: Vec<String>,
}

impl Way {
    fn new() -> Way {
        Way::on(NEW)
    }

    /// The same on the release `tag`.
    fn on(tag: &str) -> Way {
        let (root, l, h) = host();
        let releases = releases();
        for r in &releases {
            let package = match r.tag {
                OLD | NO_RECORD => r.package_without(PROGRAM),
                _ => r.package(),
            };
            release_package_bytes(&h, r.tag, &package);
        }
        let way = Way {
            _root: root,
            l,
            h,
            releases,
            shop: OF_2_3,
            down: Arc::default(),
            said: Vec::new(),
        };
        let of_tag = way.releases.iter().find(|r| r.tag == tag);
        upgraded_by_2_1_3(&way.standing(), of_tag.unwrap());
        answers_as_it_is(&way.h, &way.down);
        with_workshop_settings(&way.l);
        containers(&way.h, &["workshop"]);
        way.h.calls.borrow_mut().clear();
        way
    }

    fn standing(&self) -> Standing<'_> {
        Standing {
            h: &self.h,
            l: &self.l,
            releases: &self.releases,
        }
    }

    /// The upgrade to `tag` by the program in place, ended before its step
    /// `cut`. It says what it said.
    fn upgrade(&mut self, tag: &str, force: bool, cut: Option<usize>) -> Result<(), String> {
        let from = in_place(&self.l);
        if from == OLD {
            // This program stands in for 2.2's, which has no list with the
            // Interface's program: it finds it in the release.
            release_package_bytes(&self.h, OLD, &self.releases[0].package());
        }
        let (mut shop, mut said) = (self.shop, Vec::<String>::new());
        let standing = self.standing();
        // Quiet: a cut is no failure of the test.
        let done = catch_unwind(AssertUnwindSafe(|| {
            let current = from.trim_start_matches('v');
            run(
                &standing,
                &self.l,
                current,
                Some(tag),
                force,
                signed,
                &mut |s| {
                    if let Some(last) = said.last() {
                        shop.after(last, &in_place(&self.l));
                        self.down.store(!shop.answers, Ordering::Relaxed);
                    }
                    said.push(s.to_owned());
                    if cut == Some(said.len() - 1) {
                        std::panic::resume_unwind(Box::new("cut"));
                    }
                },
            )
        }));
        if done.is_ok() {
            shop.after(said.last().unwrap(), &in_place(&self.l));
            self.down.store(!shop.answers, Ordering::Relaxed);
        }
        (self.shop, self.said) = (shop, said);
        done.unwrap_or(Err("cut".to_owned()))
    }

    fn at(&self, what: &str) -> usize {
        let at = self.said.iter().position(|s| s.starts_with(what));
        at.unwrap_or_else(|| panic!("no {what:?} in {:#?}", self.said))
    }

    fn says(&self, what: &str) -> bool {
        self.said.iter().any(|s| s.contains(what))
    }

    /// The host's check fails until 2.3's programs are back.
    fn check_fails(&self) {
        let loops = "systemctl is-active --quiet industry-loop.service";
        let back = format!("install -m 0755 {}/industry.prev", self.l.bin().display());
        self.h.until(&back, loops, 3, "");
    }

    fn check_passes(&self) {
        // This answer goes before the one of [`Way::check_fails`].
        let loops = "is-active --quiet industry-loop.service";
        self.h.answer_containing(loops, 0, "");
    }

    /// Every program of the host is `tag`'s.
    fn all_are(&self, tag: &str) {
        for p in industry_host::host_programs().unwrap() {
            let text = std::fs::read_to_string(self.l.bin().join(p)).ok();
            let has = tag != OLD || p != PROGRAM;
            assert_eq!(text.as_deref(), has.then_some(tag), "{p}");
        }
    }
}

/// The sockets are out of the container, and that is on its disk, before the
/// first program of 2.2 is in place. The workshop is brought up once, at the
/// end, and until then the doctor of 2.2 has the upgrade's record.
#[test]
fn the_sockets_are_out_before_the_first_program_of_2_2() {
    let mut way = Way::new();
    way.upgrade(OLD, true, None).unwrap();
    let first = way.at(FIRST_PROGRAM);
    assert!(way.at(TAKES_OUT) < way.at(TO_THE_DISK));
    assert!(way.at(TO_THE_DISK) < first, "{:#?}", way.said);
    assert!(way.at("the workshop is stopped until the end of this upgrade") < first);
    assert!(first < way.at(CREATE));
    assert_eq!(program_taken_down(&way.h), 1);
    assert_eq!(way.shop, OF_2_2);
    way.all_are(OLD);
    assert_eq!(unfinished(&way.l, OLD), None);
}

/// The read interface is out before the first program of a release that does not
/// know it, by the command of the program in place. Where that fails nothing is
/// replaced. A host that never had it is not asked for it.
#[test]
fn the_read_interface_is_out_before_the_first_program_without_it() {
    const OUT: &str = "lead the factories' reads back to MCP";
    const FIRST: &str = "put v2.3.1's industry in place";
    let ran = |way: &Way| {
        let calls = way.h.calls.borrow();
        let leaves = calls.iter().filter(|c| c.contains("industry read leave"));
        leaves.count()
    };
    let with_it = || {
        let way = Way::on(READS);
        std::fs::create_dir_all(way.l.units()).unwrap();
        let unit = way.l.units().join(provision::layout::READ_FORWARD);
        std::fs::write(unit, "[Unit]\n").unwrap();
        way
    };
    let mut way = with_it();
    way.h.answer_containing("industry read leave", 0, "");
    way.upgrade(NEW, true, None).unwrap();
    assert!(way.at(OUT) < way.at(FIRST), "{:#?}", way.said);
    assert_eq!(ran(&way), 1);
    way.all_are(NEW);

    let mut way = with_it();
    way.h.answer_containing("industry read leave", 1, "");
    let why = way.upgrade(NEW, true, None).unwrap_err();
    assert!(why.contains("the way out of HTTPS"), "{why}");
    assert!(why.contains("v2.4.0 is back in place"), "{why}");
    assert!(!way.says(FIRST), "{:#?}", way.said);
    way.all_are(READS);
    assert_eq!(unfinished(&way.l, READS), None);

    let mut way = Way::on(READS);
    way.upgrade(NEW, true, None).unwrap();
    assert_eq!((ran(&way), way.says(OUT)), (0, false));
}

/// It is told who is read by MCP now, as the records say once it failed: nobody
/// where it failed before the first of them, and those of an earlier run too.
#[test]
fn a_way_out_that_failed_names_those_it_led_back() {
    let mut way = Way::on(READS);
    let records = way.l.read_records();
    // One that a group may write is no record, whatever the umask here.
    let write = |at: &std::path::Path, text: &str| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(at, text).unwrap();
        std::fs::set_permissions(at, PermissionsExt::from_mode(0o644)).unwrap();
    };
    let of = |name: &str, n: &str| {
        let folder = records.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        let key = |reader: &str, id: u8| format!(r#""{reader}":"{name}.{reader}.{n}00000{id}""#);
        let keys = [key("watch", 1), key("console", 2), key("session", 3)].join(",");
        // A certificate that has ended is still that of a sound record.
        let ended = "2026-12-28T00:00:00Z";
        let text = format!(
            r#"{{"record":1,"factory":"{name}","road":"https","https":{{"at":"192.0.2.1:8483",
            "name":"{name}.incus","pin":{{"pin":"{}","ends":"{ended}"}},"keys":{{{keys}}},
            "compared":"{ended}"}}}}"#,
            n.repeat(32)
        );
        write(&folder.join("record.json"), &text);
    };
    of("acme", "0a");
    of("beta", "0b");
    assert_eq!(service_containers::over_https(&way.l), ["acme", "beta"]);
    way.h.answer_containing("industry read leave", 1, "");
    let why = way.upgrade(NEW, true, None).unwrap_err();
    assert!(!why.contains("read by MCP now"), "{why}");
    // acme was led back by a run that was cut off, before this one began.
    let mcp = r#"{"record":1,"factory":"acme","road":"mcp"}"#;
    write(&records.join("acme/record.json"), mcp);
    std::fs::write(records.join("acme/led-back"), "").unwrap();
    let why = way.upgrade(NEW, true, None).unwrap_err();
    assert!(why.contains("read by MCP now"), "{why}");
    assert!(
        why.contains("workshop create: acme") && !why.contains("beta"),
        "{why}"
    );
}

/// The disk is told of it once it is out: the folder systemd reads.
#[test]
fn what_was_taken_out_is_written_to_the_containers_disk() {
    let mut way = Way::new();
    way.upgrade(OLD, true, None).unwrap();
    let calls = way.h.port().calls();
    let at = |is: &dyn Fn(&str, &[String]) -> bool| {
        calls.iter().position(|c| {
            matches!(c, Call::Exec(t, run, _) if *t == workshop()
                && is(run.cmd.program(), run.cmd.args()))
        })
    };
    let out = at(&|_, args| args.iter().any(|a| a == "take-down")).unwrap();
    let synced = at(&|program, args| program == "sync" && args == ["-f", "/etc/systemd/system"]);
    assert!(out < synced.expect("no sync"), "{calls:#?}");
}

/// The run stopped the workshop and starts it itself, so its own check names no
/// command for that, neither of the release in place nor of the one put back.
#[test]
fn the_check_of_a_way_back_does_not_ask_for_the_workshop_it_stopped() {
    for fails in [false, true] {
        let mut way = Way::new();
        if fails {
            way.check_fails();
        }
        assert_eq!(way.upgrade(OLD, true, None).is_err(), fails);
        let stopped = way.at("the workshop is stopped until the end of this upgrade");
        let between = &way.said[stopped + 1..way.at(CREATE)];
        assert!(
            between.iter().any(|s| s == "the check passed"),
            "{between:#?}"
        );
        for words in ["nobody answers people", "requests wait", "but for"] {
            let said = between.iter().any(|s| s.contains(words));
            assert!(!said, "fails {fails}, {words}: {between:#?}");
        }
    }
    // A run that did not stop it says it.
    let mut way = Way::new();
    way.shop.answers = false;
    way.down.store(true, Ordering::Relaxed);
    way.upgrade(OLD_2_3, true, None).unwrap();
    assert!(way.says("nobody answers people"), "{:#?}", way.said);
}

/// While the workshop is stopped, the last words of it say what starts it after
/// a cut. The doctor of a release before 2.2.3 names no cut upgrade, so they
/// say that too, and `workshop create` alone leads to one that answers.
#[test]
fn the_words_say_what_starts_the_workshop_after_a_cut() {
    for (tag, silent) in [(OLD, false), (NO_RECORD, true)] {
        let mut whole = Way::new();
        whole.upgrade(tag, true, None).unwrap();
        let second = whole.at(&format!("put {tag}'s industry-gateway in place"));
        let mut way = Way::new();
        way.upgrade(tag, true, Some(second)).unwrap_err();
        assert_eq!(in_place(&way.l), tag);
        assert!(!way.shop.answers);
        let line = &way.said[way.at("the workshop is stopped")];
        let (_, cut) = line.split_once("If the upgrade is cut: ").expect(line);
        assert!(cut.contains("sudo industry workshop create"), "{line}");
        let no_word = format!("the doctor of {tag} says nothing of either");
        assert_eq!(cut.contains(&no_word), silent, "{line}");
        let again = format!("sudo industry upgrade --version {tag} --force");
        assert_eq!(cut.contains(&again), silent, "{line}");
        assert_eq!(
            cut.contains("sudo industry doctor names"),
            !silent,
            "{line}"
        );
        way.shop.create(tag);
        assert!(way.shop.answers);
    }
}

/// The container cannot be told when the upgrade comes to start the workshop
/// that it stopped: it fails, and its last line names the command.
#[test]
fn a_way_back_that_cannot_start_the_workshop_at_its_end_fails() {
    let asks = |way: &Way| {
        let calls = way.h.port().calls();
        calls.iter().filter(|c| c.op() == Op::State).count()
    };
    let mut whole = Way::new();
    let before = asks(&whole);
    whole.upgrade(OLD, true, None).unwrap();
    let last = asks(&whole) - before - 1;
    let mut way = Way::new();
    let gone = Fault::Unreachable(Said::new("cannot reach the machine host"));
    way.h.port().fail(Op::State, Times::After(last), gone);
    let e = way.upgrade(OLD, true, None).unwrap_err();
    assert!(e.starts_with("upgraded to v2.2.3, but"), "{e}");
    assert!(e.contains("cannot reach the machine host"), "{e}");
    let last = e.lines().last().unwrap();
    assert!(last.contains("sudo industry workshop create"), "{e}");
    assert!(last.ends_with("the workshop is stopped until then"), "{e}");
    way.all_are(OLD);
}

/// A container that does not start had no workshop to stop: where 2.3's create
/// does not go through either, the words do not say that this run stopped one.
#[test]
fn a_container_that_does_not_start_stops_the_way_back() {
    let mut way = Way::new();
    way.h.port().machine(&workshop(), Presence::Stopped);
    let gone = Fault::Unreachable(Said::new("it does not start"));
    way.h.port().fail(Op::Start, Times::Always, gone);
    way.h.answer("systemd-run", 5, "");
    let e = way.upgrade(OLD, true, None).unwrap_err();
    assert!(e.contains("it does not start"), "{e}");
    assert!(e.contains("did not report starting again"), "{e}");
    assert_eq!(program_taken_down(&way.h), 0);
    assert!(!e.contains("was stopped"), "{e}");
    way.all_are(NEW);
}

/// Who finishes a way back that was cut.
#[derive(Clone, Copy, Debug)]
enum Then {
    /// The command that the way back was begun with.
    Same,
    /// The command that the doctor names, or the same where it names none.
    Doctors,
    /// `industry workshop create` alone.
    Create,
    /// An upgrade to 2.3 again.
    Forward,
}

/// The way back cut before its step `cut`, with a check that fails where
/// `fails`, and finished by `then`. Whether the cut left the workshop stopped
/// beside a program of 2.2.
fn cut_and_finished(fails: bool, cut: usize, then: Then) -> bool {
    let mut way = Way::new();
    if fails {
        way.check_fails();
    }
    assert_eq!(way.upgrade(OLD, true, Some(cut)), Err("cut".to_owned()));
    way.check_passes();
    let case = format!("fails {fails}, cut before {:?}, {then:?}", way.said.last());
    let by = in_place(&way.l);
    assert!(by != OLD || !way.shop.sockets, "{case}");
    let named = unfinished(&way.l, &by);
    // The doctor of 2.2 says nothing of a workshop that does not run: the
    // record has it name the upgrade.
    let stopped = by == OLD && !way.shop.answers;
    assert!(!stopped || named.is_some(), "{case}");
    // A check of 2.2's that fails puts 2.3 back, which needs it.
    assert!(!stopped || way.l.bin().join(PROGRAM).is_file(), "{case}");
    match then {
        Then::Same => way.upgrade(OLD, true, None).unwrap(),
        Then::Doctors => {
            let command = format!("sudo industry upgrade --version {OLD} finishes it");
            if let Some(line) = &named {
                assert!(line.contains(&command), "{case}: {line}");
            }
            way.upgrade(OLD, named.is_none(), None).unwrap();
        }
        Then::Create => way.shop.create(&by),
        Then::Forward => way.upgrade(NEW, true, None).unwrap(),
    }
    match then {
        Then::Create => assert!(way.shop.answers, "{case}"),
        Then::Forward => {
            assert_eq!(way.shop, OF_2_3, "{case}");
            way.all_are(NEW);
        }
        Then::Same | Then::Doctors => {
            assert_eq!(way.shop, OF_2_2, "{case}: {:#?}", way.said);
            assert_eq!(in_place(&way.l), OLD, "{case}");
            assert_eq!(unfinished(&way.l, OLD), None, "{case}");
        }
    }
    stopped
}

/// How a way back ended while 2.2's `workshop create` ran, and what came next.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ended {
    ByAnError,
    Killed,
    /// Then the command that the doctor names.
    KilledAndFinished,
    /// Then `industry workshop create` alone.
    KilledAndCreated,
}

/// The upgrade forward after a way back that ended in its last step. A create
/// that ends with an error leaves no record, and neither does a killed one that
/// the doctor's command has finished: the 2.2 in place is kept, and comes back
/// where the check fails. While the record of a kill stands, `workshop create`
/// alone does not end it: the upgrade writes over no copy of the release before
/// the cut, and that one comes back. A good end takes the record away, and the
/// workshop answers.
#[test]
fn an_upgrade_after_a_way_back_that_ended_in_its_create() {
    let mut whole = Way::new();
    whole.upgrade(OLD, true, None).unwrap();
    let create = whole.at(CREATE);
    for (ended, kept) in [
        (Ended::ByAnError, OLD),
        (Ended::KilledAndFinished, OLD),
        (Ended::Killed, NEW),
        (Ended::KilledAndCreated, NEW),
    ] {
        for fails in [true, false] {
            let case = format!("{ended:?}, fails {fails}");
            let mut way = Way::new();
            let cut = (ended != Ended::ByAnError).then_some(create);
            if cut.is_none() {
                way.h.answer("systemd-run", 5, "");
            }
            way.upgrade(OLD, true, cut).unwrap_err();
            way.h.answer("systemd-run", 0, "");
            assert_eq!(unfinished(&way.l, OLD).is_some(), cut.is_some(), "{case}");
            match ended {
                Ended::KilledAndFinished => way.upgrade(OLD, false, None).unwrap(),
                Ended::KilledAndCreated => way.shop.create(OLD),
                Ended::ByAnError | Ended::Killed => {}
            }
            let recorded = unfinished(&way.l, OLD).is_some();
            assert_eq!(recorded, kept == NEW, "{case}");
            way.h.calls.borrow_mut().clear();
            if fails {
                way.check_fails();
            }
            let done = way.upgrade(OLD_2_3, false, None);
            assert_eq!(done.is_err(), fails, "{case}: {done:?}");
            let copy = std::fs::read_to_string(way.l.bin().join("industry.prev"));
            assert_eq!(copy.unwrap(), kept, "{case}");
            let writes = way.says("keep industry as industry.prev");
            assert_eq!(writes, !recorded, "{case}: {:#?}", way.said);
            let now = if fails { kept } else { OLD_2_3 };
            assert_eq!(in_place(&way.l), now, "{case}");
            assert_eq!(unfinished(&way.l, now), None, "{case}");
            if !fails {
                assert_eq!(way.shop, OF_2_3, "{case}");
            }
        }
    }
}

/// Cut before each of its steps from `first` on, the way back leaves no program of 2.2 beside
/// the sockets of 2.3, and whatever a person runs next, the workshop answers.
fn cut_everywhere(fails: bool, first: &str) {
    let mut whole = Way::new();
    if fails {
        whole.check_fails();
    }
    assert_eq!(whole.upgrade(OLD, true, None).is_err(), fails);
    let steps = whole.at(first)..whole.said.len();
    std::thread::scope(|all| {
        for then in [Then::Same, Then::Doctors, Then::Create, Then::Forward] {
            let steps = steps.clone();
            all.spawn(move || {
                let stopped = steps.filter(|cut| cut_and_finished(fails, *cut, then));
                assert!(stopped.count() > 0, "no cut left the workshop stopped");
            });
        }
    });
}

#[test]
fn a_way_back_that_is_cut_leads_to_a_workshop_that_answers() {
    cut_everywhere(false, "keep ");
}

/// The same where 2.2 fails its check, cut while 2.3 and its workshop are put
/// back.
#[test]
fn a_way_back_that_is_cut_while_it_is_put_back_leads_to_one_too() {
    cut_everywhere(true, "v2.2.3 failed its check");
}

/// A way back whose check fails puts 2.3's programs back and then has 2.3's own
/// `workshop create` start the workshop again. Where that fails, the words say
/// so and name the command.
#[test]
fn a_way_back_that_fails_its_check_starts_the_workshop_again() {
    for create in [0, 5] {
        let mut way = Way::new();
        way.check_fails();
        way.h.answer("systemd-run", create, "");
        let e = way.upgrade(OLD, true, None).unwrap_err();
        assert!(e.contains("industry-loop.service is not running"), "{e}");
        way.all_are(NEW);
        assert!(way.at("put the skills back") < way.at(CREATE));
        assert!(workshop_create_line(&way.h).is_some());
        assert_eq!(unfinished(&way.l, NEW), None);
        let words = "may have stopped the workshop, which did not report starting again";
        let command = "then sudo industry workshop create brings it up to date again";
        assert_eq!(e.contains(words) && e.contains(command), create != 0, "{e}");
        assert_eq!(e.contains(words), create != 0, "{e}");
        match create {
            0 => assert_eq!(way.shop, OF_2_3),
            _ => assert!(e.lines().last().unwrap().contains(command), "{e}"),
        }
    }
}

/// A program of 2.2 that does not go in place puts 2.3 back the same way.
#[test]
fn a_swap_that_fails_on_the_way_back_starts_the_workshop_again() {
    let mut way = Way::new();
    let second = format!(
        "mv -f {0}/industry-gateway.new {0}/industry-gateway",
        way.l.bin().display()
    );
    // Up to the way back alone: there the old programs take their places by the same words.
    let back = format!("install -m 0755 {}/industry.prev", way.l.bin().display());
    way.h.until(&back, &second, 1, "");
    let e = way.upgrade(OLD, true, None).unwrap_err();
    assert!(e.ends_with("v2.3.1 is back in place"), "{e}");
    assert!(way.at(FIRST_PROGRAM) < way.at(CREATE), "{:#?}", way.said);
    way.all_are(NEW);
    assert_eq!(way.shop, OF_2_3);
    assert_eq!(unfinished(&way.l, NEW), None);
}

/// What cannot be taken out of the container stops the way back while every
/// program is 2.3's still, and the workshop is asked to start again.
#[test]
fn sockets_that_stay_in_the_container_stop_the_way_back_before_the_swap() {
    let mut way = Way::new();
    let gone = Fault::Unreachable(Said::new("cannot reach the machine host"));
    way.h.port().fail(Op::Exec, Times::Always, gone);
    let e = way.upgrade(OLD, true, None).unwrap_err();
    assert!(e.contains("cannot reach the machine host"), "{e}");
    assert!(e.contains("v2.3.1 is back in place"), "{e}");
    assert!(!way.says(FIRST_PROGRAM), "{:#?}", way.said);
    assert!(way.at(TAKES_OUT) < way.at(CREATE));
    way.all_are(NEW);
    assert_eq!(unfinished(&way.l, NEW), None);
}

/// Nobody can tell whether the container is there: nothing is changed.
#[test]
fn a_container_that_cannot_be_told_stops_the_way_back() {
    let mut way = Way::new();
    let gone = Fault::Unreachable(Said::new("cannot reach the machine host"));
    way.h.port().exists_as(&workshop(), Err(gone));
    let e = way.upgrade(OLD, true, None).unwrap_err();
    assert!(
        e.contains("whether the workshop's container is here"),
        "{e}"
    );
    assert!(e.contains("changed nothing on the host"), "{e}");
    way.all_are(NEW);
    assert_eq!(unfinished(&way.l, NEW), None);
}

/// Where there is no workshop, by the settings or on the host, the way back
/// asks nothing of a container and brings none up.
#[test]
fn a_way_back_without_a_workshop_takes_nothing_out() {
    for in_the_settings in [false, true] {
        let mut way = Way::new();
        if in_the_settings {
            way.h.port().exists_as(&workshop(), Ok(false));
        } else {
            let toml = way.l.settings().join("industry.toml");
            let text = std::fs::read_to_string(&toml).unwrap();
            let (before, _) = text.split_once("\n[workshop]\n").unwrap();
            std::fs::write(&toml, before).unwrap();
        }
        way.upgrade(OLD, true, None).unwrap();
        way.all_are(OLD);
        assert_eq!(program_taken_down(&way.h), 0);
        assert!(!way.says(TAKES_OUT) && !way.says("the workshop is stopped"));
        assert_eq!(workshop_create_line(&way.h), None);
    }
}

/// To a release that has the sockets, back or forward, nothing is taken out
/// before the swap. On the way back it goes after the check, as that release's
/// own create begins; forward nothing goes.
#[test]
fn a_move_within_2_3_takes_nothing_out_before_the_swap() {
    let mut way = Way::new();
    way.upgrade(OLD_2_3, true, None).unwrap();
    assert!(way.at("upgraded to v2.3.0") < way.at(TAKES_OUT));
    assert!(way.at(TAKES_OUT) < way.at(CREATE));
    assert!(!way.says(TO_THE_DISK) && !way.says("the workshop is stopped"));
    assert_eq!((way.shop, program_taken_down(&way.h)), (OF_2_3, 1));
    way.upgrade(NEW, false, None).unwrap();
    assert!(!way.says(TAKES_OUT), "{:#?}", way.said);
    assert_eq!((way.shop, program_taken_down(&way.h)), (OF_2_3, 1));
    way.all_are(NEW);
    // A candidate of 2.3.0 has them too, on either side.
    let mut to = Way::new();
    to.upgrade(CANDIDATE, true, None).unwrap();
    assert!(to.at("upgraded to v2.3.0-rc.1") < to.at(TAKES_OUT));
    let mut from = Way::on(CANDIDATE);
    from.upgrade(OLD, true, None).unwrap();
    assert!(from.at(TAKES_OUT) < from.at(FIRST_PROGRAM));
    // A check that fails has stopped no workshop, so none is brought up.
    way.check_fails();
    way.h.calls.borrow_mut().clear();
    way.upgrade(OLD_2_3, true, None).unwrap_err();
    assert!(!way.says(TAKES_OUT) && !way.says(CREATE), "{:#?}", way.said);
}

/// Such settings that name an Incus project of their own: the container is
/// asked for there too, as 2.2's program goes by that project. A name that is
/// no text tells nothing.
#[test]
fn a_container_in_the_project_of_the_settings_refuses_the_hand_over() {
    let chat = "\nproject = \"chat\"";
    for (line, run_on, there, refused) in [
        (chat, None, true, true),
        (chat, None, false, false),
        (chat, Some("chat"), true, false),
        ("\nproject = 7", None, false, true),
    ] {
        let case = format!("{line:?}, run on {run_on:?}, there {there}");
        let mut way = Way::new();
        let toml = way.l.settings().join("industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap();
        let with = text.replacen("\n[backend]", &format!("\n[backend]{line}"), 1);
        assert_ne!(with, text);
        std::fs::write(&toml, with).unwrap();
        with_an_unknown_table(&way.l);
        // Not in the run's own project.
        way.h.port().exists_as(&workshop(), Ok(false));
        if there {
            way.h.elsewhere().machine(&workshop(), Presence::Running);
        }
        if let Some(name) = run_on {
            way.h.on_project(name);
        }
        way.h.answer_containing("settings check", 0, "");
        let done = way.upgrade(OLD, true, None);
        let calls = way.h.calls.borrow();
        let handed = calls.iter().any(|c| c.contains(" upgrade --continue "));
        assert_eq!(handed, !refused, "{case}: {done:?}");
        assert_eq!(done.is_err(), refused, "{case}: {done:?}");
    }
}

/// Settings that the program in place cannot read: a release without the read
/// interface would finish the way back and leave it. It is refused with nothing
/// changed, and handed over where there is nothing of it.
#[test]
fn a_way_back_that_would_be_handed_over_is_refused_beside_the_reads() {
    for (is_here, tag, refused) in [(true, NEW, true), (false, NEW, false)] {
        let mut way = Way::on(READS);
        with_an_unknown_table(&way.l);
        if is_here {
            std::fs::create_dir_all(way.l.read_records()).unwrap();
        }
        way.h.answer_containing("settings check", 0, "");
        let done = way.upgrade(tag, true, None);
        let calls = way.h.calls.borrow().clone();
        let handed = calls.iter().any(|c| c.contains(" upgrade --continue "));
        assert_eq!(handed, !refused, "{is_here}: {done:?}");
        assert_eq!(done.is_err(), refused, "{is_here}: {done:?}");
        if let Err(e) = done {
            assert!(e.starts_with("v2.4.0 cannot read the settings"), "{e}");
            assert!(e.contains("nothing was changed"), "{e}");
        }
        way.all_are(READS);
    }
}

/// Settings that 2.3 cannot read: 2.2's program would finish the way back and
/// leave the sockets, so it is refused before anything is fetched, with what is
/// wrong in them. Where there is no container it is handed over, and so is any
/// other move.
#[test]
fn a_way_back_that_would_be_handed_over_is_refused_beside_the_sockets() {
    for (tag, there, refused) in [
        (OLD, Ok(true), true),
        (OLD, Err(Fault::Unreachable(Said::new("no answer"))), true),
        (OLD, Ok(false), false),
        (OLD_2_3, Ok(true), false),
    ] {
        let case = format!("{tag} {there:?}");
        let mut way = Way::new();
        with_an_unknown_table(&way.l);
        way.h.port().exists_as(&workshop(), there);
        way.h.answer_containing("settings check", 0, "");
        let asked = way.h.2.asked().len();
        let done = way.upgrade(tag, true, None);
        let handed = way
            .h
            .calls
            .borrow()
            .iter()
            .any(|c| c.contains(" upgrade --continue "));
        assert_eq!(handed, !refused, "{case}: {done:?}");
        way.all_are(NEW);
        assert_eq!(program_taken_down(&way.h), 0, "{case}");
        if refused {
            let e = done.unwrap_err();
            let (words, why) = e.split_once('\n').unwrap();
            assert!(words.starts_with("v2.3.1 cannot read the settings"), "{e}");
            assert!(words.ends_with("nothing was changed"), "{e}");
            assert!(why.contains("industry.toml"), "{e}");
            assert_eq!(way.h.2.asked().len(), asked, "{case}: it was fetched");
        }
    }
}
