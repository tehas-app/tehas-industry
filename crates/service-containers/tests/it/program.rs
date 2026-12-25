//! The Interface's program in the workshop's container: not made by this
//! release, and what `workshop create` makes where it has the people's
//! address (tehas-app/tehas-interface#116).

use std::path::Path;

use provision::{Ended, Fault, GuestPath, Presence, Ran, Said, Service, Target};
use service_containers::workshop::{
    self, FromHost, PROGRAM, PROGRAM_USER, SERVED_BY, ServedBy, Stop, USERS_APART_SH,
    program_down_sh, program_is_out_sh, program_units,
};

use crate::common::Fake;
use crate::common::fake::APPLIED_BEFORE;
use crate::workshop::{
    CADDYS, WORKSHOPS, World, applied_is, fake, fix_repo_answers, fresh, full_world, host_answers,
    made, position, run, written_on_the_host,
};

const APPLIED: &str = "/var/lib/industry-workshop.applied";
const RESTART: &str = "systemctl restart industry-workshop.service";
const CADDY: &str = "systemctl restart caddy";
const TAKE_AWAY: &str = "take-down /etc/systemd/system /usr/local/bin/industry-interface \
                         /var/lib/industry-workshop.applied";

/// A run of `create` where the program has the people's address.
fn run_on(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap_or_else(|p| panic!("{p}"));
    let installed = w.installed.borrow();
    let skills = workshop::Skills {
        dir: &w.skills,
        installed: &installed,
    };
    let mut said = Vec::new();
    let host = FromHost {
        l: &w.l,
        loaded: &s,
        repo: &w.repo,
        secrets: &w.secrets,
        skills,
    };
    let say = &mut |l: &str| said.push(l.to_owned());
    workshop::create_served_by(ServedBy::Program, f, &host, say).map(|()| said)
}

fn world_with_the_program() -> World {
    let w = full_world();
    std::fs::write(w.l.bin().join(PROGRAM), "the program").unwrap();
    w
}

fn first(w: &World) -> Fake {
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, w);
    f
}

/// The host and the container after a run that left the digest `applied`.
fn after(w: &World, applied: &str) -> Fake {
    let f = fake();
    host_answers(&f);
    fix_repo_answers(&f, w);
    made(&f);
    applied_is(&f, applied);
    f
}

/// This release leaves the people's address with the workshop: a run makes
/// no user, file or socket of the program's, and one that makes the container
/// has nothing to take away either.
#[test]
fn this_release_makes_nothing_of_the_program() {
    assert_eq!(SERVED_BY, ServedBy::Workshop);
    // On a host that has the program too, as every host of its release does.
    let w = world_with_the_program();
    let f = first(&w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    assert!(
        !ran.iter().any(|l| {
            [
                PROGRAM,
                "industry-workshop-ui",
                "industry-workshop-mill",
                "/run/industry/",
            ]
            .iter()
            .any(|w| l.contains(w))
                || l.contains(&format!("nologin {PROGRAM_USER}"))
        }),
        "{ran:#?}"
    );
    for (name, text) in workshop::workshop_units(
        "/s",
        "http://192.0.2.1:1",
        "https://o.example",
        "192.0.2.1".parse().unwrap(),
    ) {
        assert!(!text.contains("Sockets="), "{name}");
        assert!(!text.contains(PROGRAM), "{name}");
    }
}

/// Where the program has the address: the user and its check first, then the
/// program, the units, the stop that lets the sockets start, the restart, and
/// the mark only once the program answered.
#[test]
fn where_it_is_on_everything_is_made_in_order() {
    let w = world_with_the_program();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let ran = f.ran();
    let program = format!("as workshop:/usr/local/bin/{PROGRAM}");
    let order = [
        "useradd --system --user-group --no-create-home --shell /usr/sbin/nologin interface",
        "apart interface workshop-agent millwright",
        "install -d -m 0755 -o root -g root /etc/systemd/system/industry-interface.service.d",
        "rm -f -- /var/lib/industry-workshop.applied",
        program.as_str(),
        "put workshop:/etc/systemd/system/industry-workshop-ui.socket root:root 0644",
        "put workshop:/etc/systemd/system/industry-workshop-mill.socket root:root 0644",
        "put workshop:/etc/systemd/system/industry-interface.service root:root 0644",
        "put workshop:/etc/systemd/system/industry-workshop.service.d/interface.conf",
        "systemctl daemon-reload",
        "systemctl enable industry-workshop.service",
        "systemctl stop industry-workshop.service",
        RESTART,
        "http://127.0.0.1:8490/health",
        "put workshop:/var/lib/industry-workshop.applied",
    ];
    // The stop to carry 2.1's records comes earlier: the last one counts.
    let at: Vec<usize> = order
        .iter()
        .map(|o| {
            ran.iter()
                .rposition(|l| l.contains(o))
                .unwrap_or_else(|| panic!("no {o:?} in {ran:#?}"))
        })
        .collect();
    assert!(at.is_sorted(), "{at:?} {ran:#?}");
    assert!(!ran.iter().any(|l| l.contains(TAKE_AWAY)), "{ran:#?}");
    // Nothing of it starts by itself: the workshop's drop-in brings it.
    for unit in [PROGRAM, "industry-workshop-ui", "industry-workshop-mill"] {
        assert!(
            !ran.iter()
                .any(|l| l.contains("systemctl") && l.contains(unit)),
            "{unit}: {ran:#?}"
        );
    }
}

/// A second run writes nothing, and one after a user was made again starts
/// the workshop again, since the uid it knows is of before.
#[test]
fn a_second_run_writes_nothing_until_a_user_is_made_again() {
    let w = world_with_the_program();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);

    let again = after(&w, &applied);
    // What is there is this run's own, so nobody asks for it.
    again.answer(&["is-out"], 1, "");
    let said = run_on(&again, &w).unwrap();
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    let ran = again.ran();
    assert_eq!(ran.len(), 1, "more than the check of the users: {ran:#?}");
    assert!(ran[0].contains("apart interface"), "{ran:#?}");

    for user in [PROGRAM_USER, workshop::AGENT_USER] {
        let gone = after(&w, &applied);
        gone.answer(&[&format!("id -u {user}")], 1, "");
        run_on(&gone, &w).unwrap();
        position(&gone.ran(), RESTART);
    }
}

/// Turned off again, the run takes it away and starts the workshop.
#[test]
fn a_run_with_it_off_takes_away_what_one_with_it_on_made() {
    let w = world_with_the_program();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);
    let off = after(&w, &applied);
    off.answer(&["is-out"], 1, "");
    run(&off, &w).unwrap();
    let ran = off.ran();
    assert!(position(&ran, TAKE_AWAY) < position(&ran, "systemctl daemon-reload"));
    assert!(position(&ran, TAKE_AWAY) < position(&ran, RESTART));
}

/// The inside of the workshop's container as far as the program goes: systemd's
/// folder, the program and the applied mark are real files, kept from run to
/// run, and the script that takes the program away runs on them.
struct Inside {
    dir: testing::TestDir,
    caddyfile: std::path::PathBuf,
}

impl Inside {
    /// The world's host has names. The container has applied this release's
    /// files, and `there` is what it has of the program.
    fn new(w: &World, there: &[&str]) -> Inside {
        let answers = provision::layout::Answers {
            settings_url: "https://git.example.org/acme/settings".to_owned(),
            settings_dir: None,
            names: Some("example".to_owned()),
        };
        provision::layout::save(&w.l, &answers).unwrap();
        let f = first(w);
        run(&f, w).unwrap();
        written_on_the_host(&f, w);
        std::fs::write(w.l.root.join(CADDYS), f.input_of(CADDYS).unwrap()).unwrap();
        let inside = Inside {
            dir: testing::TestDir::new("program-inside"),
            caddyfile: w.l.root.join("etc/caddy/Caddyfile"),
        };
        std::fs::remove_file(&inside.caddyfile).unwrap();
        std::fs::write(inside.mark(), f.input_of(APPLIED).expect("the mark")).unwrap();
        std::fs::create_dir_all(inside.units()).unwrap();
        std::fs::write(inside.at("industry-workshop.service"), "").unwrap();
        for name in there {
            let at = inside.at(name);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, "").unwrap();
        }
        inside
    }

    fn units(&self) -> std::path::PathBuf {
        self.dir.path().join("units")
    }

    fn mark(&self) -> std::path::PathBuf {
        self.dir.path().join("applied")
    }

    fn at(&self, name: &str) -> std::path::PathBuf {
        if name == PROGRAM {
            self.dir.path().join(PROGRAM)
        } else {
            self.units().join(name)
        }
    }

    /// The container for one more run. `systemctl` stands for systemd's in the
    /// script. The script fails where the names are written already.
    fn host(&self, w: &World, systemctl: &str) -> Fake {
        let f = fake();
        host_answers(&f);
        fix_repo_answers(&f, w);
        made(&f);
        let on = Target::Service(Service::Workshop);
        // The word that both have since the first run.
        let word = std::fs::read_to_string(w.l.root.join(CADDYS)).unwrap();
        let theirs = GuestPath::new(WORKSHOPS).unwrap();
        let word = word.rsplit(' ').next().unwrap();
        f.port().file(&on, &theirs, word.as_bytes());
        let applied = GuestPath::new(APPLIED).unwrap();
        if let Ok(text) = std::fs::read(self.mark()) {
            f.port().file(&on, &applied, &text);
            let before = GuestPath::new(APPLIED_BEFORE).unwrap();
            f.port().file(&on, &before, b"moved\n");
        }
        let path = stand_ins(
            &self.dir.path().join("bin"),
            &[("systemctl", systemctl.to_owned())],
        );
        let (units, program, mark) = (self.units(), self.at(PROGRAM), self.mark());
        let caddyfile = self.caddyfile.clone();
        f.port().guest(move |_, run, _, files| {
            let word = |w: &str| run.cmd.args().iter().any(|a| a == w);
            let script = match (word("is-out"), word("take-down")) {
                (true, _) => program_is_out_sh(),
                (_, true) if !caddyfile.exists() => program_down_sh(),
                (_, true) => "exit 1".to_owned(),
                _ => return None,
            };
            let did = std::process::Command::new("/bin/sh")
                .args(["-c", &script, "script"])
                .args([&units, &program, &mark])
                .env("PATH", &path)
                .status()
                .unwrap()
                .success();
            if !mark.exists() {
                files.remove(&applied);
            }
            Some(Ran {
                ended: Ended::Exit(i32::from(!did)),
                stdout: Vec::new(),
                said: String::new(),
            })
        });
        f
    }

    /// Nothing of the program is left, and the names are written.
    fn is_whole(&self, what: &str) {
        for (name, _) in program_units() {
            assert!(!self.at(&name).exists(), "{what}: {name}");
        }
        assert!(!self.at(PROGRAM).exists(), "{what}");
        assert!(self.caddyfile.exists(), "{what}: no names");
    }
}

/// What a container may have of the program: all, or a part.
fn all_and_parts() -> Vec<Vec<String>> {
    let mut all: Vec<String> = program_units().into_iter().map(|(name, _)| name).collect();
    all.push(PROGRAM.to_owned());
    let mut cases = vec![all.clone(), all[..2].to_vec(), all[2..].to_vec()];
    cases.extend(all.into_iter().map(|one| vec![one]));
    cases
}

/// A whole run takes the program away first, then writes the proxy's names,
/// then starts the workshop. Where nothing of the program is there, the workshop
/// is not started again.
#[test]
fn the_program_goes_before_the_names_are_written() {
    for there in all_and_parts() {
        let w = world_with_the_program();
        let there: Vec<&str> = there.iter().map(String::as_str).collect();
        let inside = Inside::new(&w, &there);
        let f = inside.host(&w, "exit 0");
        run(&f, &w).unwrap_or_else(|e| panic!("{there:?}: {e:?}"));
        inside.is_whole(&format!("{there:?}"));
        let ran = f.ran();
        let order = [
            TAKE_AWAY,
            CADDY,
            "rm -f -- /var/lib/industry-workshop.applied",
            RESTART,
            "put workshop:/var/lib/industry-workshop.applied",
        ]
        .map(|o| position(&ran, o));
        assert!(order.is_sorted(), "{there:?}: {order:?} {ran:#?}");
        assert_eq!(ran.iter().filter(|l| l.contains(TAKE_AWAY)).count(), 1);
    }
    let w = world_with_the_program();
    let inside = Inside::new(&w, &[]);
    let f = inside.host(&w, "exit 0");
    let said = run(&f, &w).unwrap();
    inside.is_whole("nothing there");
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    let ran = f.ran();
    for line in [RESTART, TAKE_AWAY] {
        assert!(!ran.iter().any(|l| l.contains(line)), "{ran:#?}");
    }
}

/// A stopped container is started and waited for before the program is taken
/// out of it, which is before the names too.
#[test]
fn a_stopped_container_starts_before_the_names_are_written() {
    let w = world_with_the_program();
    let inside = Inside::new(&w, &[PROGRAM]);
    let f = inside.host(&w, "exit 0");
    let on = Target::Service(Service::Workshop);
    f.there(Service::Workshop, Presence::Stopped)
        .with_nic(&on, Some(provision::create::ISOLATED));
    run(&f, &w).unwrap();
    inside.is_whole("stopped");
    let ran = f.ran();
    let order = ["start workshop", TAKE_AWAY, CADDY].map(|o| position(&ran, o));
    assert!(order.is_sorted(), "{order:?} {ran:#?}");
    // What the question is about, by the paths of the container.
    let asked = f.asked();
    let about = "is-out /etc/systemd/system /usr/local/bin/industry-interface";
    assert!(asked.iter().any(|l| l.contains(about)), "{asked:#?}");
}

/// A stopped container that does not start ends the run before the names.
#[test]
fn a_container_that_does_not_start_stops_the_run_before_the_names() {
    let w = world_with_the_program();
    let inside = Inside::new(&w, &[PROGRAM]);
    let f = inside.host(&w, "exit 0");
    let on = Target::Service(Service::Workshop);
    f.there(Service::Workshop, Presence::Stopped)
        .with_nic(&on, Some(provision::create::ISOLATED));
    f.port().fail(
        provision::Op::Start,
        provision::Times::Always,
        provision::times_out(provision::Op::Start),
    );
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("it went on")
    };
    assert!(!e.contains("the workshop is stopped"), "{e}");
    assert!(!inside.caddyfile.exists());
    assert!(inside.at(PROGRAM).exists());
}

/// Caddy's own files, cut off between them and Caddy's start: at the second
/// file, and at systemd's reading of it. The next run reads and restarts.
#[test]
fn caddy_reads_what_a_run_wrote_that_ended_before_its_start() {
    let w = world_with_the_program();
    let inside = Inside::new(&w, &[]);
    let dropin = w.l.units().join("caddy.service.d/industry.conf");
    let folder = dropin.parent().unwrap().to_owned();
    let text = std::fs::read(&dropin).unwrap();
    let next_reads_and_restarts = |what: &str| {
        let f = inside.host(&w, "exit 0");
        run(&f, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let ran = f.ran();
        let read = ran.iter().position(|l| l == "systemctl daemon-reload");
        let read = read.unwrap_or_else(|| panic!("{what}: not read: {ran:#?}"));
        assert!(read < position(&ran, CADDY), "{what}: {ran:#?}");
        // Once: the run after it has nothing left to do.
        let f = inside.host(&w, "exit 0");
        run(&f, &w).unwrap();
        assert!(!f.ran().iter().any(|l| l.contains(CADDY)), "{what}");
    };

    // A file in the folder's place: the names are written, the drop-in is not.
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "").unwrap();
    assert!(run(&inside.host(&w, "exit 0"), &w).is_err());
    assert!(inside.caddyfile.exists());
    std::fs::remove_file(&folder).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&dropin, &text).unwrap();
    next_reads_and_restarts("the drop-in not written");

    std::fs::remove_file(&dropin).unwrap();
    let cut = inside.host(&w, "exit 0");
    cut.fail("systemctl daemon-reload");
    assert!(run(&cut, &w).is_err());
    assert!(dropin.exists());
    next_reads_and_restarts("the drop-in not read");
}

/// Without systemd's folder nobody can say that the program is out: the run
/// ends before the names.
#[test]
fn a_container_without_systemd_s_folder_is_not_taken_as_cleared() {
    let w = world_with_the_program();
    let inside = Inside::new(&w, &[]);
    std::fs::remove_dir_all(inside.units()).unwrap();
    assert!(run(&inside.host(&w, "exit 0"), &w).is_err());
    assert!(!inside.caddyfile.exists());
}

/// A run that took nothing away stopped nothing, and says nothing of it.
#[test]
fn a_run_that_took_nothing_away_does_not_say_the_workshop_is_stopped() {
    let w = world_with_the_program();
    let inside = Inside::new(&w, &[]);
    std::fs::remove_file(inside.mark()).unwrap();
    let f = inside.host(&w, "exit 0");
    f.fail(RESTART);
    f.answer(
        &["systemctl is-active --quiet industry-workshop.service"],
        3,
        "",
    );
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("it went on")
    };
    assert!(!e.contains("the workshop is stopped"), "{e}");
}

/// Wherever a run ends early, from the taking away to the workshop's start, no
/// name is written while the program is there, and the next run does the rest.
#[test]
fn a_run_that_ended_early_is_made_whole_by_the_next() {
    let all = all_and_parts().remove(0);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let stop_fails = "case \"$*\" in \"stop industry-workshop.service\") exit 1;; esac";
    let reload_fails = "case \"$*\" in *daemon-reload) exit 1;; esac";
    // What fails: in the script, or a line of the run; whether names are written.
    let cases = [
        (stop_fails, "", false),
        (reload_fails, "", false),
        ("exit 0", CADDY, true),
        ("exit 0", "exec workshop: systemctl daemon-reload", true),
        ("exit 0", RESTART, true),
    ];
    for (systemctl, line, names) in cases {
        let what = format!("{systemctl:?} {line:?}");
        let w = world_with_the_program();
        let inside = Inside::new(&w, &all);
        let cut = inside.host(&w, systemctl);
        if !line.is_empty() {
            cut.fail(line);
        }
        let active = "systemctl is-active --quiet industry-workshop.service";
        for (code, says) in [(3, true), (0, false)] {
            if code == 0 {
                // The same end once more, with the workshop running.
                for name in &all {
                    std::fs::create_dir_all(inside.at(name).parent().unwrap()).unwrap();
                    std::fs::write(inside.at(name), "").unwrap();
                }
                let _ = std::fs::remove_file(&inside.caddyfile);
            }
            cut.answer(&[active], code, "");
            let Err(Stop::Failed(e)) = run(&cut, &w) else {
                panic!("{what}: it went on")
            };
            let stopped = "\nthe workshop is stopped until a run of industry workshop create \
                           goes through";
            assert_eq!(e.ends_with(stopped), says, "{what}: {e}");
        }
        assert_eq!(inside.caddyfile.exists(), names, "{what}");
        assert!(!inside.mark().exists(), "{what}: marked as applied");
        let again = inside.host(&w, "exit 0");
        run(&again, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        inside.is_whole(&what);
        let ran = again.ran();
        position(&ran, RESTART);
        let caddy = ran.iter().any(|l| l.contains(CADDY));
        assert_eq!(caddy, !names || line == CADDY, "{what}: {ran:#?}");
    }
}

/// A host that cannot tell whether the container is there writes no names.
#[test]
fn a_container_that_cannot_be_told_stops_the_run_before_the_names() {
    let w = world_with_the_program();
    let inside = Inside::new(&w, &[PROGRAM]);
    let f = inside.host(&w, "exit 0");
    let lost = Fault::Unreachable(Said::new("no answer"));
    f.port()
        .exists_as(&Target::Service(Service::Workshop), Err(lost));
    let Err(Stop::Failed(e)) = run(&f, &w) else {
        panic!("it went on")
    };
    assert!(e.contains("cannot tell whether"), "{e}");
    assert!(!inside.caddyfile.exists());
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
}

/// Users that are not apart stop the run before the program or a unit is
/// written, and a program that does not answer leaves no mark.
#[test]
fn a_check_that_fails_stops_the_run_where_it_stands() {
    let w = world_with_the_program();
    let f = first(&w);
    f.fail("apart interface");
    assert!(matches!(run_on(&f, &w), Err(Stop::Failed(_))));
    let ran = f.ran();
    assert!(
        !ran.iter()
            .any(|l| l.contains("/etc/systemd/system/industry-workshop")),
        "{ran:#?}"
    );

    let f = first(&w);
    f.fail("/health");
    let Err(Stop::Failed(e)) = run_on(&f, &w) else {
        panic!("it went on")
    };
    assert!(e.contains("journalctl -u industry-interface"), "{e}");
    assert_eq!(f.input_of(APPLIED), None);
}

/// A host without the program is told so before the first step.
#[test]
fn a_missing_program_stops_before_any_step() {
    let w = full_world();
    let f = first(&w);
    let Err(Stop::Failed(e)) = run_on(&f, &w) else {
        panic!("it went on")
    };
    assert!(e.contains(PROGRAM), "{e}");
    assert!(f.ran().is_empty());
}

/// One line of a unit file, whole.
fn has(units: &[(String, String)], name: &str, line: &str) {
    let (_, text) = units.iter().find(|(n, _)| n == name).expect(name);
    assert!(
        text.lines().any(|l| l == line),
        "{name}: no {line:?} in {text}"
    );
}

/// What the workshop and systemd go by in the units.
#[test]
fn the_units_hand_each_socket_to_its_one_user() {
    let units = program_units();
    for (name, socket, group) in [
        ("industry-workshop-ui.socket", "ui", PROGRAM_USER),
        (
            "industry-workshop-mill.socket",
            "mill",
            workshop::AGENT_USER,
        ),
    ] {
        for line in [
            format!("ListenStream=/run/industry/{socket}.sock"),
            format!("FileDescriptorName={socket}"),
            format!("SocketGroup={group}"),
        ] {
            has(&units, name, &line);
        }
        for line in [
            "PartOf=industry-workshop.service",
            "Service=industry-workshop.service",
            "SocketUser=root",
            "SocketMode=0660",
            "DirectoryMode=0755",
            "Accept=no",
            "RemoveOnStop=yes",
        ] {
            has(&units, name, line);
        }
    }
    let hands_over = "industry-workshop.service.d/interface.conf";
    has(&units, hands_over, "Wants=industry-interface.service");
    has(
        &units,
        hands_over,
        "Sockets=industry-workshop-ui.socket industry-workshop-mill.socket",
    );
    let service = "industry-interface.service";
    // The image's generator undoes these, so the drop-in says them again.
    let again = "industry-interface.service.d/zzzz-interface.conf";
    let (_, again) = units.iter().find(|(n, _)| n == again).unwrap();
    for line in again
        .lines()
        .filter(|l| l.contains('=') && !l.starts_with('#'))
    {
        has(&units, service, line);
    }
    for (name, text) in &units {
        let lines = || text.lines().filter(|l| !l.starts_with('#'));
        assert!(!lines().any(|l| l.contains('@')), "{name}: a placeholder");
        assert!(
            !lines().any(|l| l == "[Install]"),
            "{name} starts by itself"
        );
        assert!(
            name == hands_over || !lines().any(|l| l.starts_with("Sockets=")),
            "{name}"
        );
    }
}

/// The lines of a unit file that systemd goes by, in their order. Plain text
/// alone: systemd ends a line at a carriage return too, and `lines` does not.
fn unit_lines(text: &str) -> Vec<&str> {
    let plain = |c: char| c == '\n' || (' '..='~').contains(&c);
    assert!(text.chars().all(plain), "not plain text: {text:?}");
    let lines = text.lines().map(str::trim);
    lines
        .filter(|l| !l.is_empty() && !l.starts_with(['#', ';']))
        .collect()
}

/// The program's unit and its drop-in, whole: a line more could hand it a file
/// of secrets, a group or a folder that the workshop keeps from it, and a
/// line that stands twice could undo the first. Each change is made here too.
#[test]
fn the_programs_unit_has_these_lines_and_no_other() {
    let units = program_units();
    let names: Vec<&str> = units.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "industry-workshop-ui.socket",
            "industry-workshop-mill.socket",
            "industry-interface.service",
            "industry-interface.service.d/zzzz-interface.conf",
            "industry-workshop.service.d/interface.conf",
        ]
    );
    assert_eq!(
        unit_lines(&units[2].1),
        [
            "[Unit]",
            "Description=industry-interface: the pages people meet",
            "PartOf=industry-workshop.service",
            "After=industry-workshop.service",
            "[Service]",
            "User=interface",
            "Group=interface",
            "ExecStart=/usr/local/bin/industry-interface",
            "Restart=always",
            "RestartSec=30",
            "RestartPreventExitStatus=78",
            "UMask=0077",
            "LimitCORE=0",
            "ProtectSystem=strict",
            "ProtectHome=yes",
            "InaccessiblePaths=-/etc/industry -/var/lib/industry -/var/lib/industry-workshop \
             -/var/lib/industry-workshop-keys -/var/lib/industry-workshop-agent \
             -/var/lib/industry-workshop-relay",
            "PrivateTmp=yes",
            "PrivateDevices=yes",
            "NoNewPrivileges=yes",
            "CapabilityBoundingSet=",
            "AmbientCapabilities=",
            "ProtectKernelTunables=yes",
            "ProtectKernelModules=yes",
            "ProtectKernelLogs=yes",
            "ProtectControlGroups=yes",
            "ProtectClock=yes",
            "ProtectHostname=yes",
            "ProtectProc=invisible",
            "RestrictNamespaces=yes",
            "RestrictRealtime=yes",
            "RestrictSUIDSGID=yes",
            "LockPersonality=yes",
            "SystemCallArchitectures=native",
            "RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6",
        ]
    );
    assert_eq!(
        unit_lines(&units[3].1),
        [
            "[Service]",
            "NoNewPrivileges=yes",
            "ProtectProc=invisible",
            "ProtectKernelTunables=yes",
            "ProtectControlGroups=yes",
        ]
    );
}

/// A folder of stand-ins for commands, each a shell script, and the PATH
/// that finds them first.
fn stand_ins(dir: &Path, scripts: &[(&str, String)]) -> String {
    std::fs::create_dir_all(dir).unwrap();
    for (name, text) in scripts {
        testing::write_exe(&dir.join(name), &format!("#!/bin/sh\n{text}\n"));
    }
    format!("{}:/usr/bin:/bin", dir.display())
}

/// What `id` and `getent` answer about the program's user.
#[derive(Clone, Copy)]
struct Users {
    program: u32,
    agent: u32,
    own: u32,
    shell: &'static str,
    groups: &'static str,
    members: &'static str,
    also: &'static str,
}

/// The users' check, run on made-up answers of `id` and `getent`.
#[test]
fn the_users_are_checked_one_by_one() {
    let ok = Users {
        program: 901,
        agent: 902,
        own: 1000,
        shell: "/usr/sbin/nologin",
        groups: "interface",
        members: "",
        also: "",
    };
    let cases = [
        (ok, ""),
        (Users { program: 0, ..ok }, "interface is root"),
        (Users { program: 902, ..ok }, "interface and agent have one"),
        (
            Users {
                program: 1000,
                ..ok
            },
            "interface and own have one",
        ),
        (Users { agent: 1000, ..ok }, "agent and own have one"),
        (
            Users {
                shell: "/bin/bash",
                ..ok
            },
            "has a shell",
        ),
        (
            Users {
                groups: "interface sudo",
                ..ok
            },
            "not in its own alone",
        ),
        (
            Users {
                members: "someone",
                ..ok
            },
            "other members: someone",
        ),
        (
            Users {
                also: "other:x:950:77::/:/bin/sh",
                ..ok
            },
            "also the group of other",
        ),
        (
            Users {
                also: "twin:x:901:99::/:/bin/sh",
                ..ok
            },
            "also the uid of twin",
        ),
    ];
    let dir = testing::TestDir::new("program-users");
    for (i, (u, says)) in cases.into_iter().enumerate() {
        let line = format!("interface:x:{}:77::/:{}", u.program, u.shell);
        let id = format!(
            "case \"$*\" in '-u interface') echo {};; '-u agent') echo {};; '-u own') echo {};; \
             '-Gn interface') echo '{}';; '-g interface') echo 77;; *) exit 9;; esac",
            u.program, u.agent, u.own, u.groups
        );
        let getent = format!(
            "case \"$*\" in 'passwd interface') echo '{line}';; passwd) echo '{line}'; echo '{}';; \
             'group interface') echo 'interface:x:77:{}';; *) exit 9;; esac",
            u.also, u.members
        );
        let path = stand_ins(
            &dir.path().join(i.to_string()),
            &[("id", id), ("getent", getent)],
        );
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", USERS_APART_SH, "apart", "interface", "agent", "own"])
            .env("PATH", path)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), says.is_empty(), "{i}: {said}");
        assert!(said.contains(says), "{i}: {said}");
    }
}

/// Taking it away, run on real files: every file goes, what is not ours
/// stays, all is stopped before a file goes, and where nothing is there no
/// command is asked, so the workshop runs on.
#[test]
fn taking_it_away_leaves_nothing_and_stops_nothing_where_nothing_is() {
    let dir = testing::TestDir::new("program-down");
    // A name that a command would read as an option, were it not told.
    let (units, program) = (dir.path().join("-units"), dir.path().join(PROGRAM));
    let mark = dir.path().join("applied");
    std::fs::create_dir_all(&units).unwrap();
    let log = dir.path().join("calls");
    let path = stand_ins(
        &dir.path().join("bin"),
        &[(
            "systemctl",
            // The words, how many files are there, and the mark if it is.
            format!(
                "echo \"$* $(find . -type f | wc -l)$(ls '{}' 2>/dev/null)\" >>'{}'",
                mark.display(),
                log.display()
            ),
        )],
    );
    let calls = || std::fs::read_to_string(&log).unwrap_or_default();
    let take_away = || {
        let before = calls();
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", &program_is_out_sh(), "is-out", "-units"])
            .arg(&program)
            .current_dir(dir.path())
            .status()
            .unwrap();
        let did = std::process::Command::new("/bin/sh")
            .args(["-c", &program_down_sh(), "take-down"])
            .arg("-units")
            .args([&program, &mark])
            .current_dir(dir.path())
            .env("PATH", &path)
            .status()
            .unwrap();
        assert!(did.success());
        let after = calls();
        // The question says beforehand whether there is anything to do.
        assert_eq!(out.success(), before == after, "{after}");
        after
    };
    let write = |name: &str, text: &str| {
        let at = units.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    write("industry-workshop.service", "");
    std::fs::write(&mark, "digest").unwrap();
    assert_eq!(take_away(), "");
    assert!(mark.exists(), "forgotten though nothing was taken away");

    for (name, text) in program_units() {
        write(&name, &text);
    }
    std::fs::write(&program, "").unwrap();
    assert_eq!(
        take_away(),
        "stop industry-interface.service 6\nstop industry-workshop.service 6\n\
         stop industry-workshop-ui.socket 6\nstop industry-workshop-mill.socket 6\n\
         --quiet daemon-reload 1\n"
    );
    assert!(!mark.exists());
    let left: Vec<_> = std::fs::read_dir(&units)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["industry-workshop.service"]);
    assert!(!program.exists());

    // Each file alone is enough to have it taken away.
    for (name, text) in program_units() {
        std::fs::remove_file(&log).unwrap();
        write(&name, &text);
        assert!(
            take_away().contains("stop industry-workshop.service 2\n"),
            "{name}"
        );
        assert!(!units.join(&name).exists(), "{name}");
    }
    // So is the program, and so is a unit that is a link to nothing.
    std::fs::remove_file(&log).unwrap();
    std::fs::write(&program, "").unwrap();
    assert!(take_away().contains("stop industry-workshop.service 1\n"));
    assert!(!program.exists());
    std::fs::remove_file(&log).unwrap();
    let dead = units.join("industry-workshop-ui.socket");
    std::os::unix::fs::symlink(dir.path().join("nothing"), &dead).unwrap();
    assert!(take_away().contains("stop industry-workshop.service 1\n"));
    assert!(dead.symlink_metadata().is_err());
}

/// A folder of drop-ins that is a link goes, and what it leads to stays; so
/// does what a unit's link names, also where nothing is there any more.
#[test]
fn taking_it_away_goes_through_no_link() {
    let dir = testing::TestDir::new("program-down-links");
    let (units, other) = (dir.path().join("units"), dir.path().join("elsewhere"));
    std::fs::create_dir_all(&units).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let path = stand_ins(&dir.path().join("bin"), &[("systemctl", "exit 0".into())]);
    let link = |to: &Path, name: &str| std::os::unix::fs::symlink(to, units.join(name)).unwrap();
    let kept = ["interface.conf", "a-unit", "somebody-s.conf"];
    for name in kept {
        std::fs::write(other.join(name), "kept").unwrap();
    }
    link(&other, "industry-workshop.service.d");
    // This one leads to nothing of ours, so it is not ours to take away.
    let theirs = dir.path().join("theirs");
    std::fs::create_dir_all(&theirs).unwrap();
    link(&theirs, "industry-interface.service.d");
    link(&other.join("a-unit"), "industry-interface.service");
    link(&other.join("nothing"), "industry-workshop-ui.socket");
    let did = std::process::Command::new("/bin/sh")
        .args(["-c", &program_down_sh(), "take-down"])
        .args([&units, &dir.path().join(PROGRAM), &dir.path().join("mark")])
        .env("PATH", &path)
        .status()
        .unwrap();
    assert!(did.success());
    for name in kept {
        assert_eq!(std::fs::read_to_string(other.join(name)).unwrap(), "kept");
    }
    let left: Vec<_> = std::fs::read_dir(&units)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["industry-interface.service.d"]);
}

/// On, then a way back took it out and stopped half way, then forward again
/// to the same release: the mark went with the program, so all is applied.
#[test]
fn a_run_forward_again_after_a_way_back_that_stopped_half_way() {
    let w = world_with_the_program();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);
    let command = workshop::program_down_command();
    let mark_goes =
        command.ends_with(&format!(" {APPLIED}")) && command.contains("rm -f -- \"$3\"");
    let again = after(&w, if mark_goes { "" } else { &applied });
    let said = run_on(&again, &w).unwrap();
    assert!(again.ran().iter().any(|l| l.contains(RESTART)), "{said:#?}");
}

/// A run that is cut right after it made a user again has forgotten the mark
/// by then, so the next one starts the workshop, which knows the old uid.
#[test]
fn a_run_cut_after_a_user_was_made_again_leaves_no_mark() {
    let w = world_with_the_program();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);
    for user in [PROGRAM_USER, workshop::AGENT_USER] {
        let cut = after(&w, &applied);
        cut.answer(&[&format!("id -u {user}")], 1, "");
        cut.fail("apart interface");
        assert!(run_on(&cut, &w).is_err());
        let ran = cut.ran();
        let forgotten = position(&ran, &format!("rm -f -- {APPLIED}"));
        assert!(forgotten < position(&ran, "useradd"), "{user}: {ran:#?}");
    }
}

/// Another build of the program is put in place, and the workshop started.
#[test]
fn a_changed_program_is_applied() {
    let w = world_with_the_program();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);
    std::fs::write(w.l.bin().join(PROGRAM), "another build").unwrap();
    let again = after(&w, &applied);
    run_on(&again, &w).unwrap();
    position(&again.ran(), RESTART);
}
