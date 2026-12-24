//! The Interface's program in the workshop's container: not made by this
//! release, and what `workshop create` makes where it has the people's
//! address (tehas-app/tehas-interface#116).

use std::path::Path;

use service_containers::workshop::{
    self, FromHost, PROGRAM, PROGRAM_USER, SERVED_BY, ServedBy, Stop, USERS_APART_SH,
    program_down_sh, program_units,
};

use crate::common::Fake;
use crate::workshop::{
    World, applied_is, fake, fix_repo_answers, fresh, full_world, host_answers, made, position,
    run, written_on_the_host,
};

const APPLIED: &str = "/var/lib/industry-workshop.applied";
const RESTART: &str = "systemctl restart industry-workshop.service";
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
/// no user, file or socket of the program's, and its one line about it takes
/// away what may be there.
#[test]
fn this_release_makes_nothing_of_the_program() {
    assert_eq!(SERVED_BY, ServedBy::Workshop);
    // On a host that has the program too, as every host of its release does.
    let w = world_with_the_program();
    let f = first(&w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let of_it: Vec<&String> = ran
        .iter()
        .filter(|l| {
            [
                PROGRAM,
                "industry-workshop-ui",
                "industry-workshop-mill",
                "/run/industry/",
            ]
            .iter()
            .any(|w| l.contains(w))
                || l.contains(&format!("nologin {PROGRAM_USER}"))
        })
        .collect();
    assert_eq!(of_it.len(), 1, "{of_it:#?}");
    assert!(of_it[0].contains(TAKE_AWAY), "{of_it:#?}");
    assert!(position(&ran, TAKE_AWAY) < position(&ran, RESTART));
    for (name, text) in workshop::workshop_units("/s", "http://192.0.2.1:1", "https://o.example") {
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
    run(&off, &w).unwrap();
    let ran = off.ran();
    assert!(position(&ran, TAKE_AWAY) < position(&ran, "systemctl daemon-reload"));
    assert!(position(&ran, TAKE_AWAY) < position(&ran, RESTART));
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
    let take_away = || {
        let did = std::process::Command::new("/bin/sh")
            .args(["-c", &program_down_sh(), "take-down"])
            .arg("-units")
            .args([&program, &mark])
            .current_dir(dir.path())
            .env("PATH", &path)
            .status()
            .unwrap();
        assert!(did.success());
        std::fs::read_to_string(&log).unwrap_or_default()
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
