//! `industry disk` against a fake runner (issue #449): what the guard asks the
//! host and each factory, what it prunes, what it freezes and thaws, and what
//! it leaves in its state directory for `industry status` and foreman to read.
//!
//! Every answer comes from a string, so nothing here touches a real disk, a
//! real Docker daemon or a real factory. The one file read is the fixture of
//! the probe's own shape.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use industry::backend::Output;
use industry::create::Runner;
use industry::disk::{self, Finding};
use industry::guard::{Cycle, Held, Reading};
use settings::Settings;

/// The host's `df` at 94% of 158G: above every line of the default settings.
const FULL: &str = "fs / 9300000000 169651208192 /";
/// The same host after the prune: 67%, under every line.
const QUIET: &str = "fs / 55984898703 169651208192 /";
/// The 2026-11-05 shape: `/` at 82% and Docker's root at 97% of the same 158G
/// pool, in the order the probe prints them. The first line is not the one that
/// matters: the guard acts on the fuller of the two and reports it by name.
const TWO_FILE_SYSTEMS: &str =
    "fs / 30537217474 169651208192 /\nfs docker-root 5033164800 169651208192 /var/lib/docker";

const T: i64 = 1_763_000_000;

/// The host probe, as the fake runner sees it: `bash -c <text>`, where the
/// text is the library's own [`disk::PROBE`]. A whole answer is keyed by the
/// start of the line it replies to, and the longest key that matches wins, so
/// the probe is named by the start of its own text. A key as short as `bash `
/// would answer the guard's reads of the factories too, and a test that asked
/// whether a factory was read would pass on a turn that never asked it.
/// The host probe as the fake runner sees it: the guard's own ask, taken from
/// the library, narrowed to the first line of the probe's text. Narrowing is
/// what keeps the fake honest: the guard asks the host a `bash -c` of the probe
/// and a factory a `bash -c` of its own, so a key as short as `bash ` would
/// answer both, and a test that asked whether a factory was read would pass on a
/// turn that never asked it.
fn host_probe() -> String {
    let ask = industry::disk::probe_ask();
    let line = industry::disk::probe_first_line();
    let end = ask
        .find(line)
        .expect("the ask carries the probe's own line");
    ask[..end + line.len()].to_owned()
}

/// A host that answers by the start of a command line and records every call.
#[derive(Default)]
struct Host {
    answers: RefCell<BTreeMap<String, (i32, String)>>,
    pub calls: RefCell<Vec<String>>,
}

impl Host {
    /// What `ask` and `run` give back for a command that starts with `starts`.
    ///
    /// Matched as a whole line on purpose: the guard asks the host its probe
    /// with `bash -c` and asks a factory's `tehas` through a `bash -c` too, so
    /// a prefix match would let the longer key answer both and leave a test
    /// asserting about a call the turn never made. `contains` is how the rest
    /// of the suite picks a reply, and here every answer is named by enough of
    /// its command to be the only one that matches.
    fn answer(&self, starts: &str, status: i32, stdout: &str) {
        self.answers
            .borrow_mut()
            .insert(starts.to_owned(), (status, stdout.to_owned()));
    }

    fn ran(&self, starts: &str) -> bool {
        self.calls.borrow().iter().any(|c| c.starts_with(starts))
    }

    fn lines(&self, starts: &str) -> Vec<String> {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.starts_with(starts))
            .cloned()
            .collect()
    }

    fn reply(&self, line: &str) -> Output {
        let answers = self.answers.borrow();
        let best = answers
            .iter()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            // The longest key that matches, so the probe can be named by its
            // own text and a shorter answer cannot be taken for it.
            .max_by_key(|(k, _)| k.len());
        match best {
            Some((_, (status, stdout))) => Output {
                status: Some(*status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: if *status == 0 {
                    String::new()
                } else {
                    "no".to_owned()
                },
            },
            None => Output {
                status: Some(0),
                stdout: Vec::new(),
                stderr: String::new(),
            },
        }
    }
}

impl Runner for Host {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        let out = self.reply(&line);
        self.calls.borrow_mut().push(line);
        Ok(out)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

/// The settings of two factories, both on the Incus backend as a host has.
fn settings() -> Settings {
    let factory = |name: &str| settings::Factory {
        name: name.to_owned(),
        dir: PathBuf::from(format!("factories/{name}")),
        tag: "v0.8.0".to_owned(),
        pool: "main".to_owned(),
        size: "small".to_owned(),
        priority: decision::Priority::Normal,
        machine: settings::FactoryMachine::default(),
        budget: settings::Budget::default(),
        tickets: None,
    };
    Settings {
        backend: settings::Backend::Incus {
            user: "tehas".to_owned(),
            image: settings::IMAGE_DEFAULT.to_owned(),
            source: settings::Source::Checkout {
                platform: "/srv/tehas".to_owned(),
            },
        },
        pools: BTreeMap::from([(
            "main".to_owned(),
            settings::Pool {
                ceiling: 4,
                max_wait: 86_400,
                budget: settings::Budget::default(),
            },
        )]),
        sizes: BTreeMap::new(),
        factories: BTreeMap::from([
            ("nessie".to_owned(), factory("nessie")),
            ("acme-web".to_owned(), factory("acme-web")),
        ]),
        gateway: None,
        millwright: None,
        foreman: None,
        notes: Vec::new(),
        concierge: None,
        mcp: None,
        archive: None,
        disk: settings::Disk::default(),
        developers: Default::default(),
    }
}

/// A host that is full, with nessie's cycle of issue 2 writing 34.7G.
fn full_host() -> Host {
    full_host_at(FULL)
}

/// The same, at a reading of the caller's choosing: the two file systems of
/// 2026-11-05 are a `full_host` whose probe printed a second line.
fn full_host_at(df: &str) -> Host {
    let h = Host::default();
    // The probe is asked as one `bash -c` of the library's own text and the
    // factories are asked through `incus`, so an answer given for one is never
    // taken for the other.
    h.answer(&host_probe(), 0, df);
    // The factory's own answer: two cycles running.
    h.answer(
        "incus exec nessie --cwd /home/tehas -- runuser -u tehas -- env HOME=/home/tehas tehas status --json",
        0,
        r#"{"api":1,"time":"2026-11-05T12:15:00Z","age":3,"stale":false,"state":"ok","reasons":[],"paused":{"local":false,"label":false},"limit":{"state":"ok","cycles":2,"plan":true,"until":"2026-11-05T12:16:30Z"},"running":[{"issue":2,"since":"2026-11-05T12:13:00Z"}]}"#,
    );
    h.answer(
        "incus exec acme-web --cwd /home/tehas -- runuser -u tehas -- env HOME=/home/tehas tehas status --json",
        0,
        r#"{"api":1,"time":"2026-11-05T12:15:00Z","age":3,"stale":false,"state":"ok","reasons":[],"paused":{"local":false,"label":false},"limit":{"state":"ok","cycles":2,"plan":true,"until":"2026-11-05T12:16:30Z"},"running":[]}"#,
    );
    h.answer(
        "incus exec nessie --user root -- nice -n 19 timeout 1500 docker ps",
        0,
        "pi-issue-2\t1GB (2GB)\n",
    );
    h.answer(
        "incus exec acme-web --user root -- nice -n 19 timeout 1500 docker ps",
        0,
        "",
    );
    h.answer(
        "incus exec nessie --user root -- nice -n 19 timeout 1500 docker stats",
        0,
        "pi-issue-2 34.7GiB / 62GiB\n",
    );
    h.answer(
        "incus exec acme-web --user root -- nice -n 19 timeout 1500 docker stats",
        0,
        "",
    );
    h.answer(
        "incus exec nessie --user root -- nice -n 19 timeout 1500 docker images",
        0,
        "sha256:old 2026-10-01T10:00:00Z\nsha256:mid 2026-10-20T10:00:00Z\nsha256:new 2026-11-01T10:00:00Z\n",
    );
    h.answer(
        "incus exec acme-web --user root -- nice -n 19 timeout 1500 docker images",
        0,
        "sha256:only 2026-11-01T10:00:00Z\n",
    );
    h
}

#[test]
fn the_probe_is_one_fixed_text_asked_of_the_host() {
    let h = Host::default();
    h.answer(&host_probe(), 0, QUIET);
    let s = settings();
    disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let calls = h.calls.borrow();
    let asked: Vec<&String> = calls
        .iter()
        .filter(|c| c.starts_with(&host_probe()))
        .collect();
    assert_eq!(asked.len(), 1, "{calls:?}");
    // `df` and `docker info` for the host's own numbers, and nothing else:
    // the guard reads, it does not clean, in this step.
    let text = &asked[0];
    for want in ["df -Pk", "docker info", "DockerRootDir"] {
        assert!(text.contains(want), "{want} not in the probe: {text}");
    }
    for never in ["docker builder", "docker image rm", "rm -rf"] {
        assert!(
            !text.contains(never),
            "the probe would change the host: {never}"
        );
    }
}

/// A disk with room in it: the guard asks the host, asks nothing of Docker,
/// changes nothing, and leaves no finding. A page that shows an outstanding
/// hold the guard has already lifted is worse than one that shows nothing.
#[test]
fn a_quiet_disk_changes_nothing_and_says_nothing() {
    // The factories are read whatever the disk says, so the guard knows what
    // grew when it next needs to; a machine it could not read is said, and
    // here both answer with nothing running.
    let h = full_host();
    h.answer(&host_probe(), 0, QUIET);
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert_eq!(turn.reading.as_ref().unwrap().percent(), 67);
    assert!(turn.plan.acts.is_empty(), "{:?}", turn.plan.acts);
    assert!(turn.plan.lines.is_empty(), "{:?}", turn.plan.lines);
    assert!(!h.ran("incus exec nessie --user root -- nice -n 19 timeout 1500 docker builder"));
    assert!(!h.ran("incus exec nessie --user root -- nice -n 19 timeout 1500 docker pause"));
    // A disk at 67% with nothing outstanding is quiet: no finding, so no
    // panel, and no hold a page could show after the guard lifted it.
    assert_eq!(Finding::after(&turn), None);
}

/// Above the prune line the guard prunes in every factory: the build cache,
/// every sandbox image but the two newest, and tehas is asked for the work
/// dirs of closed issues with the host's floor.
#[test]
fn above_the_prune_line_every_factory_is_pruned() {
    let h = full_host();
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    for factory in ["nessie", "acme-web"] {
        let root = format!("incus exec {factory} --user root -- nice -n 19 timeout 1500");
        assert!(
            h.ran(&format!("{root} docker builder prune -f")),
            "{factory}'s build cache is not pruned: {:?}",
            h.lines("incus exec")
        );
    }
    // Two kept per factory, so of nessie's three images only the oldest goes.
    let removed =
        h.lines("incus exec nessie --user root -- nice -n 19 timeout 1500 docker image rm");
    assert_eq!(
        removed,
        ["incus exec nessie --user root -- nice -n 19 timeout 1500 docker image rm sha256:old"],
        "{removed:?}"
    );
    // The floor of the settings travels to tehas, which is the one that knows
    // whose lock is held and what it may remove.
    let asked: Vec<String> = h.lines("incus exec nessie --cwd /home/tehas -- runuser -u tehas -- env HOME=/home/tehas nice -n 19 timeout 1500 tehas clean");
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains(&format!("--min-free-bytes {}", s.disk.min_free_bytes)),
        "the floor is not sent: {}",
        asked[0]
    );
    assert!(
        asked[0].contains("--closed-work"),
        "tehas is not asked: {}",
        asked[0]
    );
    assert!(
        turn.said
            .iter()
            .any(|l| l.starts_with("nessie: pruned") && l.contains("1 images removed, 2 kept")),
        "{:?}",
        turn.said
    );
}

/// The hold reaches `status.json`, and with it `industry status` and foreman,
/// in the guard's own words: one sentence in all three places, and the loop
/// turns it into a limit of 0.
#[test]
fn the_finding_says_what_the_guard_read_and_did() {
    let h = full_host();
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let finding = Finding::after(&turn).expect("a disk at 94% is a finding");
    assert_eq!(finding.host, "tehas-tehas");
    assert_eq!(finding.percent, 94);
    assert!(finding.holding, "the guard holds every factory at 0");
    assert_eq!(finding.at, T);
    let line = finding.line();
    assert!(line.contains("94%"), "{line}");
    assert!(line.contains("no factory starts a new cycle"), "{line}");
    assert!(line.contains(&finding.mount), "{line}");
    // The hold is one sentence, said once: the guard said it this turn and
    // will not say it again while it lasts.
    assert!(
        turn.plan
            .lines
            .iter()
            .any(|l| l.contains("above the hold line")),
        "{:?}",
        turn.plan.lines
    );
}

/// What grew most is frozen, and only that one. The freeze is `docker pause`,
/// never `docker stop`: a stopped cycle is an ended cycle, and AGENTS.md rule
/// 3 says nothing here ends one.
#[test]
fn the_cycle_that_grew_most_is_frozen_not_stopped() {
    let h = full_host();
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert!(
        h.ran("incus exec nessie --user root -- nice -n 19 timeout 1500 docker pause pi-issue-2"),
        "{:?}",
        h.calls.borrow()
    );
    for never in ["docker stop", "docker rm", "docker kill"] {
        assert!(
            !h.calls.borrow().iter().any(|c| c.contains(never)),
            "the guard would end a cycle: {never}"
        );
    }
    let finding = Finding::after(&turn).unwrap();
    assert_eq!(finding.paused.as_deref(), Some("nessie#2"));
    assert!(turn.next.paused.as_ref().unwrap().bytes > 30 * 1024 * 1024 * 1024);
}

/// The bytes come from the machine's own `docker stats`, which is the number
/// that says which cycle filled the disk. A daemon that will not answer gives
/// no numbers, so nothing can be shown to have grown and nothing is frozen.
#[test]
fn a_daemon_that_gives_no_numbers_freezes_nothing() {
    let h = full_host();
    h.answer(
        "incus exec nessie --user root -- nice -n 19 timeout 1500 docker stats",
        1,
        "",
    );
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert!(
        !h.ran("docker pause"),
        "a cycle was frozen on no evidence: {:?}",
        h.calls.borrow()
    );
    assert!(
        turn.plan.lines.iter().any(|l| l.contains("no cycle grew")),
        "{:?}",
        turn.plan.lines
    );
}

/// A container the guard cannot name is not frozen: pausing the wrong
/// container stops someone else's work, which is worse than leaving a full
/// disk for one more minute.
#[test]
fn a_container_that_names_no_issue_is_left_alone() {
    let h = full_host();
    h.answer(
        "incus exec nessie --user root -- nice -n 19 timeout 1500 docker ps",
        0,
        "sandbox-1234\t1GB (2GB)\n",
    );
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert!(!h.ran("docker pause"), "{:?}", h.calls.borrow());
    assert!(turn.cycles.is_empty(), "{:?}", turn.cycles);
}

/// The undo, on its own: the turn after the disk is back under the line thaws
/// what it froze and says the cycles are given back. A person is not asked.
#[test]
fn the_guard_thaws_what_it_froze_when_the_disk_frees_up() {
    let h = full_host();
    h.answer(&host_probe(), 0, QUIET);
    let froze = Held {
        at: Some(T),
        paused: Some(Cycle {
            factory: "nessie".to_owned(),
            issue: 2,
            container: "pi-issue-2".to_owned(),
            bytes: 34 * 1024 * 1024 * 1024,
        }),
        holding: true,
        cycles: Vec::new(),
        said: None,
    };
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &froze, T + 60).unwrap();
    assert!(
        h.ran("incus exec nessie --user root -- nice -n 19 timeout 1500 docker unpause pi-issue-2"),
        "{:?}",
        h.calls.borrow()
    );
    assert!(turn.next.paused.is_none());
    assert!(!turn.next.holding);
    assert!(
        turn.plan.lines.iter().any(|l| l.contains("given back")),
        "{:?}",
        turn.plan.lines
    );
    // The thaw is said once and then the guard is quiet: the finding it leaves
    // holds that one line, so a page reads what the guard did about to undo it
    // rather than nothing at all.
    let finding = Finding::after(&turn).expect("the thaw is worth one line");
    assert!(!finding.holding);
    assert!(finding.paused.is_none());
    // Both lines of the undo: that the hold is lifted, and that the cycle runs
    // again. A page reads them as what the guard just did.
    assert_eq!(finding.lines.len(), 2, "{:?}", finding.lines);
}

/// The host probe is the guard's one read of the host: where the daemon keeps
/// its root, and a size read of every file system it names. It is asked as one
/// fixed text with nothing interpolated into it, so nothing a factory wrote can
/// reach a shell.
#[test]
fn the_host_is_probed_once_and_the_probe_changes_nothing() {
    let h = Host::default();
    h.answer(&host_probe(), 0, QUIET);
    let s = settings();
    disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let asked = h.lines(&host_probe());
    assert_eq!(asked.len(), 1, "{:?}", h.calls.borrow());
    let text = &asked[0];
    for want in ["df -Pk", "docker info", "DockerRootDir"] {
        assert!(
            text.contains(want),
            "the probe does not read {want}: {text}"
        );
    }
    // The probe reads. Cleaning is the acts' work, and a probe that cleaned
    // would clean every minute whether the disk wanted it or not.
    for never in ["docker builder", "docker image rm", "rm -rf"] {
        assert!(
            !text.contains(never),
            "the probe would change the host: {never}"
        );
    }
}

/// Of the file systems the probe read, the guard acts on the fullest and says
/// which one it read: on 2026-11-05 `/` showed 82% while Docker's root on the
/// same pool was at 97%, and a guard that took the first line the probe printed
/// watched the wrong number while the disk that held every image, container and
/// the whole build cache filled.
#[test]
fn the_fullest_file_system_is_the_one_it_acts_on() {
    let h = Host::default();
    h.answer(&host_probe(), 0, TWO_FILE_SYSTEMS);
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let reading = turn.reading.as_ref().unwrap();
    assert_eq!(
        reading.mount, "/var/lib/docker",
        "the fuller line is the one"
    );
    assert_eq!(reading.percent(), 97);
    assert!(reading.free < 6 * 1024 * 1024 * 1024);
    // The page is told which file system it read, so an operator looking at the
    // host finds the one the guard was looking at.
    let finding = Finding::after(&turn).unwrap();
    assert_eq!(
        finding.mount, "/var/lib/docker",
        "the page names the full one"
    );
    assert_eq!(finding.percent, 97);
}

/// Fail closed: `df` gave nothing, so the guard does nothing it would have to
/// undo, and says so. A disk it cannot read is not an empty one.
#[test]
fn a_disk_that_cannot_be_read_stops_the_guard_from_acting() {
    let h = Host::default();
    h.answer(&host_probe(), 1, "");
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert_eq!(turn.reading, None);
    assert!(turn.plan.acts.is_empty(), "{:?}", turn.plan.acts);
    assert!(
        turn.plan
            .lines
            .iter()
            .any(|l| l.contains("could not be read")),
        "{:?}",
        turn.plan.lines
    );
    assert_eq!(
        Finding::after(&turn),
        None,
        "nothing was read, so nothing is reported"
    );
}

/// A factory that will not answer is one line inside the turn: its cycles are
/// unknown, and the other factory is still pruned and the disk still watched.
#[test]
fn one_machine_that_will_not_answer_does_not_stop_the_turn() {
    let h = full_host();
    h.answer(
        "incus exec acme-web --cwd /home/tehas -- runuser -u tehas -- env HOME=/home/tehas tehas status --json",
        1,
        "",
    );
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert!(
        turn.said
            .iter()
            .any(|l| l.starts_with("acme-web: no cycles")),
        "{:?}",
        turn.said
    );
    assert!(
        h.ran("incus exec nessie --user root -- nice -n 19 timeout 1500 docker builder prune -f"),
        "nessie was pruned all the same"
    );
    assert!(turn.cycles.iter().all(|c| c.factory == "nessie"));
}

/// What the guard did is kept between turns, so an episode that outlives one
/// process is one episode: the hold is said once, and a freeze the guard made
/// is the guard's to lift.
#[test]
fn what_the_guard_did_survives_the_minute() {
    let dir = dir();
    let held = Held {
        at: Some(T),
        paused: Some(Cycle {
            factory: "nessie".to_owned(),
            issue: 2,
            container: "pi-issue-2".to_owned(),
            bytes: 100,
        }),
        holding: true,
        cycles: Vec::new(),
        said: None,
    };
    disk::save_held(&dir, &held).unwrap();
    let back = disk::load_held(&dir).unwrap();
    assert_eq!(back, held);

    // A file that does not parse is refused, not replaced: it holds the pause
    // and the hold the guard owes an undo to.
    std::fs::write(dir.join(disk::HELD), "not json").unwrap();
    let err = disk::load_held(&dir).unwrap_err();
    assert!(err.contains("move it away"), "{err}");
}

/// The finding is written when there is something to say and removed when
/// there is not, so a page never shows a hold that has been lifted.
#[test]
fn the_finding_is_written_and_removed() {
    let dir = dir();
    let h = Host::default();
    h.answer(&host_probe(), 0, FULL);
    h.answer(
        "incus exec nessie --cwd /home/tehas -- runuser -u tehas -- env HOME=/home/tehas tehas status --json",
        0,
        r#"{"api":1,"time":"2026-11-05T12:15:00Z","age":3,"stale":false,"state":"ok","reasons":[],"paused":{"local":false,"label":false},"limit":{"state":"ok"},"running":[]}"#,
    );
    h.answer(
        "incus exec acme-web --cwd /home/tehas -- runuser -u tehas -- env HOME=/home/tehas tehas status --json",
        0,
        r#"{"api":1,"time":"2026-11-05T12:15:00Z","age":3,"stale":false,"state":"ok","reasons":[],"paused":{"local":false,"label":false},"limit":{"state":"ok"},"running":[]}"#,
    );
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let finding = Finding::after(&turn).unwrap();
    disk::save_finding(&dir, Some(&finding)).unwrap();
    assert_eq!(disk::load_finding(&dir).unwrap(), Some(finding.clone()));
    assert!(dir.join(disk::FINDING).is_file());

    // And away when the guard has nothing left to say.
    disk::save_finding(&dir, None).unwrap();
    assert_eq!(disk::load_finding(&dir).unwrap(), None);
    assert!(!dir.join(disk::FINDING).exists());
    // Removing a finding that was never there is not a failure.
    disk::save_finding(&dir, None).unwrap();
}

/// What `industry disk` leaves in its state directory and what `industry loop`
/// reads from it: one finding, and one sentence about the host, which is what
/// `industry status` shows and foreman draws. This is the whole seam between
/// the timer and the loop, and the two processes never speak otherwise.
#[test]
fn the_finding_is_the_one_file_between_the_guard_and_the_loop() {
    let d = dir();
    let h = full_host();
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let finding = Finding::after(&turn).expect("a full disk is a finding");

    // The guard's own turn: what it left is what it meant to leave.
    disk::save_finding(&d, Some(&finding)).unwrap();
    disk::save_held(&d, &turn.next).unwrap();
    assert_eq!(disk::load_finding(&d).unwrap(), Some(finding.clone()));
    assert_eq!(disk::load_held(&d).unwrap(), turn.next);
    // The file is small and named: a page reads it every 30 seconds, and an
    // operator who wants to know what the guard saw reads it by hand.
    let text = std::fs::read_to_string(d.join(disk::FINDING)).unwrap();
    assert!(text.contains("\"percent\": 94"), "{text}");
    assert!(
        text.len() < 4096,
        "the finding has grown: {} bytes",
        text.len()
    );

    // The next minute, under the line: the undo is said, then the finding goes,
    // so a page cannot show a hold the guard has already lifted.
    let h = full_host();
    h.answer(&host_probe(), 0, QUIET);
    let after = disk::turn(&h, &s, "tehas-tehas", &turn.next, T + 60).unwrap();
    let next = Finding::after(&after);
    disk::save_finding(&d, next.as_ref()).unwrap();
    disk::save_held(&d, &after.next).unwrap();
    assert_eq!(disk::load_finding(&d).unwrap(), next);
    assert_eq!(disk::load_held(&d).unwrap(), after.next);
    assert!(
        after.next.paused.is_none_or(|_| after
            .plan
            .acts
            .iter()
            .any(|a| matches!(a, industry::guard::Act::Resume { .. }))),
        "a freeze the guard made is the guard's to lift: {:?}",
        after.plan.acts
    );
}

/// A finding written by one turn and read by another is the same finding: the
/// types are the contract between the timer's process and the loop's, so a
/// field renamed on one side is caught here rather than on a page.
#[test]
fn a_finding_survives_the_file_it_is_written_to() {
    let finding = Finding {
        host: "tehas-tehas".to_owned(),
        mount: "/var/lib/docker".to_owned(),
        percent: 93,
        free: 1024,
        at: T,
        holding: true,
        paused: Some("nessie#2".to_owned()),
        lines: vec!["nessie: pi-issue-2 is paused, it grew the most".to_owned()],
    };
    let d = dir();
    disk::save_finding(&d, Some(&finding)).unwrap();
    let text = std::fs::read_to_string(d.join(disk::FINDING)).unwrap();
    for field in [
        "host", "mount", "percent", "free", "at", "holding", "paused", "lines",
    ] {
        assert!(
            text.contains(field),
            "{field} is not in the finding: {text}"
        );
    }
    assert_eq!(disk::load_finding(&d).unwrap(), Some(finding));
    // And a file that is not a finding is refused, not read as an empty one:
    // the page would then say the host was quiet on a guard that had said the
    // opposite.
    std::fs::write(d.join(disk::FINDING), "{").unwrap();
    assert!(disk::load_finding(&d).unwrap_err().contains(disk::FINDING));
}

/// A Docker size, as `docker stats` prints it: only the units Docker uses, and
/// nothing else reads as a size.
#[test]
fn a_docker_size_reads_in_bytes() {
    let cases = [
        ("34.7GiB", 34.7 * 1024f64.powi(3)),
        ("512MiB", 512.0 * 1024f64.powi(2)),
        ("1KiB", 1024.0),
        ("900B", 900.0),
    ];
    for (text, want) in cases {
        let got = industry::disk::bytes(text).unwrap_or_else(|| panic!("{text} is not read"));
        assert!((got as f64 - want).abs() < 1.0, "{text}: {got}");
    }
    for not in ["", "GiB", "abcGiB", "12", "-", "12GiB/s"] {
        assert_eq!(industry::disk::bytes(not), None, "{not} is not a size");
    }
}

/// The state directory of one guard: what the timer's `--state` names, and what
/// the loop's `--disk` names. The two are the same directory, and the one file
/// between them is the finding.
fn dir() -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-disk-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The guard's reading of a cycle: the factory's own issue, the machine's own
/// container, and the machine's own number for what it holds.
#[test]
fn a_cycle_is_named_by_its_factory_and_its_machine() {
    let h = full_host();
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert_eq!(
        turn.cycles,
        vec![Cycle {
            factory: "nessie".to_owned(),
            issue: 2,
            container: "pi-issue-2".to_owned(),
            bytes: (34.7 * 1024f64.powi(3)) as u64,
        }],
        "{:?}",
        turn.cycles
    );
}

/// The tehas verb that removes closed issues' work dirs is tehas's. A release
/// without it is said, not worked around by removing directories from here:
// industry never patches a factory's files (AGENTS.md rule 1).
#[test]
fn a_factory_whose_tehas_has_no_verb_is_said_not_worked_around() {
    let h = full_host();
    h.answer(
        "incus exec nessie --cwd /home/tehas -- runuser -u tehas -- env HOME=/home/tehas nice -n 19 timeout 1500 tehas clean",
        64,
        "",
    );
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert!(
        turn.said
            .iter()
            .any(|l| l.contains("work dirs: tehas refused the ask")
                && l.starts_with("nessie: pruned")),
        "{:?}",
        turn.said
    );
    // The prune of what the host can make again went ahead all the same.
    assert!(
        h.ran("incus exec nessie --user root -- nice -n 19 timeout 1500 docker builder prune -f")
    );
    // And nothing here reached into the factory's files.
    for c in h.calls.borrow().iter() {
        assert!(
            !c.contains("rm -rf"),
            "industry removed a factory's files: {c}"
        );
        assert!(
            !c.contains("file push"),
            "industry wrote into a factory: {c}"
        );
    }
}

/// The guard asks each factory as its own user, the way every other read of a
/// factory does: `incus exec` then `runuser -u`, never a shell of root's.
#[test]
fn a_factory_is_asked_as_its_own_user() {
    let h = full_host();
    let s = settings();
    disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let reads: Vec<String> = h.lines("incus exec nessie --cwd /home/tehas -- runuser");

    assert!(!reads.is_empty());
    for c in reads {
        assert!(c.contains("HOME=/home/tehas"), "{c}");
        assert!(
            !c.contains("bash -c"),
            "a shell was given the factory's read: {c}"
        );
    }
    // Docker, which the factory's user is not in, is asked as root of the
    // machine, bounded by timeout inside so a wedged daemon cannot hold the
    // timer.
    let root = h.lines("incus exec nessie --user root");
    assert!(!root.is_empty());
    assert!(root.iter().all(|c| c.contains("timeout 1500")), "{root:?}");
}

/// The Docker steps of the guard are pruned to what the host can make again:
/// the build cache, the images no container uses, nothing else. A `docker
/// system prune -a --volumes` would take what a person kept.
#[test]
fn the_guard_removes_only_what_the_host_can_make_again() {
    let h = full_host();
    let s = settings();
    disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    for c in h.calls.borrow().iter() {
        for never in [
            "--volumes",
            "system prune",
            "container prune",
            "docker volume",
        ] {
            assert!(
                !c.contains(never),
                "the guard would take what a person kept: {c}"
            );
        }
    }
}

/// The image rule that matters most on a 158G pool: an agent image is 11.5G
/// and a tag move leaves the old one, so only the current one and the one
/// before it are kept, oldest first by the time each was made.
#[test]
fn the_two_newest_images_are_the_ones_kept() {
    let h = full_host();
    let s = settings();
    disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let kept = ["sha256:mid", "sha256:new"];
    for c in h.lines("docker image rm") {
        for k in kept {
            assert!(
                !c.contains(k),
                "{k} is the current or the previous image: {c}"
            );
        }
    }
    // acme-web's one image is the current one, so nothing of its own goes.
    assert!(
        !h.ran("incus exec acme-web --user root -- nice -n 19 timeout 1500 docker image rm"),
        "{:?}",
        h.lines("incus exec acme-web")
    );
}

/// An image a running container uses cannot be removed, and Docker says so.
/// The refusal is said and the prune goes on: force would end the cycle.
#[test]
fn an_image_docker_will_not_take_is_said_and_the_prune_goes_on() {
    let h = full_host();
    h.answer(
        "incus exec nessie --user root -- nice -n 19 timeout 1500 docker image rm sha256:old",
        1,
        "",
    );
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert!(
        turn.said
            .iter()
            .any(|l| l.contains("nessie: pruned") && l.contains("image:")),
        "{:?}",
        turn.said
    );
    assert!(
        !h.calls
            .borrow()
            .iter()
            .any(|c| c.contains(" -f") && c.contains("image rm")),
        "the guard forced a removal: {:?}",
        h.calls.borrow()
    );
}

/// A step that outlives the runner's bound is the failure the guard was
/// written for: on 2026-11-05 the host was full, its daemon slow, and a
/// `docker builder prune -f` of 30G of cache was exactly the step that took
/// longer than a boot probe's 25 s. A runner that ends a question at the bound
/// it was handed sees this; one that ends every question at the same 25 s does
/// not, and the prune of the minute the disk needed room would be reported as
/// a failure with no room made.
#[test]
fn a_step_that_ignores_the_short_bound_is_allowed_the_guard_s_own_one() {
    /// A runner that ends a question at the bound it was given, as the real
    /// one does: asked at the boot probe's 25 s the prune gets no answer, and
    /// asked at the guard's own it does.
    struct Late;

    impl Runner for Late {
        fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
            // The guard asks nothing at the default bound; a runner that did
            // would be answering a boot probe, whose bound is 25 s.
            let _ = (program, args);
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "no answer in 25s".to_owned(),
            ))
        }

        fn ask_bound(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
            let line = format!("{program} {}", args.join(" "));
            // The host's own probe answers at 3 s, well inside any bound: a
            // turn that could not read the disk would do nothing at all.
            if line.contains("DockerRootDir") {
                return Ok(Output {
                    status: Some(0),
                    stdout: FULL.as_bytes().to_vec(),
                    stderr: String::new(),
                });
            }
            if bound > Duration::from_secs(25) {
                // The reads of the turn answer as the machine would, so the
                // turn reaches the prune and the prune is what the test is
                // about.
                let stdout = match () {
                    _ if line.contains("builder prune") => "Total: 28.4GB",
                    _ if line.contains("docker images") => "sha256:old 2026-10-01T10:00:00Z\n",
                    _ => "",
                };
                return Ok(Output {
                    status: Some(0),
                    stdout: stdout.as_bytes().to_vec(),
                    stderr: String::new(),
                });
            }
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{program}: no answer in {bound:?}"),
            ))
        }

        fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
            self.ask(program, args)
        }
    }

    let s = settings();
    let turn = disk::turn(&Late, &s, "tehas-tehas", &Held::default(), T).unwrap();
    assert!(
        turn.said
            .iter()
            .any(|l| l.starts_with("nessie: pruned") && l.contains("cache: Total: 28.4GB")),
        "the prune was not given the guard's bound: {:?}",
        turn.said
    );
}

/// A reading of a probe line the fixture holds is the guard's own reading of
/// the host of the incident: 158G at 67%, which is under every line.
#[test]
fn the_fixture_is_a_quiet_host() {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/disk-probe.txt"),
    )
    .unwrap();
    let h = Host::default();
    h.answer(&host_probe(), 0, text.trim_end());
    let s = settings();
    let turn = disk::turn(&h, &s, "tehas-tehas", &Held::default(), T).unwrap();
    let reading: &Reading = turn.reading.as_ref().unwrap();
    assert_eq!(reading.percent(), 67);
    assert!(turn.plan.acts.is_empty(), "{:?}", turn.plan.acts);
}
