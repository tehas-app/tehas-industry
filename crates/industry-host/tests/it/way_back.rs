//! The way back from 2.3 to 2.2: 2.2 knows nothing of the workshop's sockets,
//! so 2.3's program has them out of the container before a program of 2.2 is in
//! place. Cut before any of its steps, it ends with a workshop that answers,
//! whoever finishes it. The host's files are real; the workshop is a model of
//! what the two releases' `workshop create` do.

use std::panic::{AssertUnwindSafe, catch_unwind};

use industry_host::upgrade::{run, unfinished};
use provision::layout::Layout;
use provision::{Fault, Op, Said, Times};

use crate::common::Host;
use crate::host_upgrade::{
    Release, Standing, containers, host, in_place, program_taken_down, programs_folder,
    release_package_bytes, signed, upgraded_by_2_1_3, with_an_unknown_table,
    with_workshop_settings, workshop, workshop_create_line,
};

const OLD: &str = "v2.2.3";
const NEW: &str = "v2.3.1";
/// Another release that has the sockets.
const OLD_2_3: &str = "v2.3.0";
/// The Interface's program, which 2.2 does not have.
const PROGRAM: &str = service_containers::workshop::PROGRAM;

/// The steps by what a run says of them.
const TAKES_OUT: &str = "take away what hands the people's address";
const TO_THE_DISK: &str = "write that to the container's disk";
const FIRST_PROGRAM: &str = "put v2.2.3's industry in place";
const CREATE: &str = "bring the workshop's container up to date";

fn releases() -> [Release; 3] {
    [
        Release::new(OLD, "v8.0.0", b"the first files", true),
        Release::new(OLD_2_3, "v8.1.0", b"the next files", true),
        Release::new(NEW, "v8.2.0", b"the last files", true),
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
        let knows = tag.starts_with("v2.3.");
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

/// A host on [`NEW`] whose workshop runs.
struct Way {
    _root: testing::TestDir,
    l: Layout,
    h: Host,
    releases: [Release; 3],
    shop: Shop,
    said: Vec<String>,
}

impl Way {
    fn new() -> Way {
        let (root, l, h) = host();
        let releases = releases();
        for r in &releases {
            let package = match r.tag {
                OLD => r.package_without(PROGRAM),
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
            said: Vec::new(),
        };
        upgraded_by_2_1_3(&way.standing(), &way.releases[2]);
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
        let words = "the workshop was stopped for the upgrade and did not report starting again";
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
        "install -m 0755 {}/industry-gateway",
        programs_folder(&way.l, OLD)
    );
    way.h.answer(&second, 1, "");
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
    // A check that fails has stopped no workshop, so none is brought up.
    way.check_fails();
    way.h.calls.borrow_mut().clear();
    way.upgrade(OLD_2_3, true, None).unwrap_err();
    assert!(!way.says(TAKES_OUT) && !way.says(CREATE), "{:#?}", way.said);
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
