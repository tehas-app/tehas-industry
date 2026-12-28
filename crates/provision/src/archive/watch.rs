//! The watch over an export in the machine: nothing tells beforehand how much
//! an export will write, so its free room is looked at while it runs, and the
//! export is ended before it fills the disk the factory's cycles write to. A
//! room that cannot be measured ends it too, and so does the death of the watch.
//! A watch that is only stopped does not: the export then has its bound alone.
//!
//! The looking is `watch.sh`, which the machine's bash runs around the export,
//! within the export's own bound there. The floor is [`ROOM_LEFT`], or half of
//! what was free at the start where that was less than twice as much.

use crate::machines::{Ended, Ran};

/// What stays free beside an export: tehas starts no cycle with less
/// (`TEHAS_CYCLE_MIN_FREE`, as it comes).
pub const ROOM_LEFT: u64 = 10 << 30;

/// The script, whose arguments are the export's directory and the export.
pub(super) const WATCH: &str = include_str!("watch.sh");

/// The exit code of an export that was ended for room. No command of tehas's
/// has it.
const ROOM_GONE: i32 = 108;

/// The exit code of an export that was ended because its room could not be
/// measured, ten looks in a row.
const ROOM_UNREAD: i32 = 109;

/// The watch's line on an export that did well while df did not.
const UNREAD: &str = "the free room was not read each time while the export ran";

/// The least that is to stay free on a disk with `free` bytes left.
fn floor(free: u64) -> u64 {
    ROOM_LEFT.min(free / 2)
}

/// Why `bytes` more do not go on the disk with `free` bytes left, None where
/// they do: the rule of the watch, for the copy that comes after it.
pub(super) fn no_room_for(bytes: u64, free: u64) -> Option<String> {
    let fits = free
        .checked_sub(bytes)
        .is_some_and(|left| left >= floor(free));
    (!fits).then(|| {
        format!(
            "it takes {} MiB, and {} MiB are free there. {}",
            bytes.div_ceil(1 << 20),
            free >> 20,
            rule()
        )
    })
}

fn rule() -> String {
    format!(
        "Of the free room, {} GiB are to stay, or half where there was less than {} GiB",
        ROOM_LEFT >> 30,
        ROOM_LEFT >> 29
    )
}

/// The watch's own line, the last of what a watched export printed, and what
/// stands before it.
fn last_line(stdout: &[u8]) -> (&[u8], String) {
    let text = stdout.strip_suffix(b"\n").unwrap_or(stdout);
    let at = text.iter().rposition(|b| *b == b'\n');
    let (before, line) = at.map_or((&[][..], text), |at| (&text[..at], &text[at + 1..]));
    (before, String::from_utf8_lossy(line).into_owned())
}

/// The last line of an export that was ended, as its own words: the factory's
/// program can end with the codes of the watch too.
fn said(stdout: &[u8]) -> String {
    bounded::quoted(&crate::incus::factory::first_line(
        last_line(stdout).1.as_bytes(),
    ))
}

/// The answer of a watched export, or why there is none. What the watch could
/// not see is said, and is no failure.
pub(super) fn answer(ran: Ran, say: &mut impl FnMut(&str)) -> Result<Vec<u8>, String> {
    match ran.ended {
        Ended::Exit(0) => match last_line(&ran.stdout) {
            (answer, line) if line == UNREAD => {
                say(UNREAD);
                Ok(answer.to_vec())
            }
            _ => Ok(ran.stdout),
        },
        Ended::Exit(ROOM_GONE) => Err(format!(
            "ended before it filled the machine's disk: it said {}. {}. Make room on that disk or give it \
             a larger one, then run this again",
            said(&ran.stdout),
            rule()
        )),
        Ended::Exit(ROOM_UNREAD) => Err(format!(
            "ended, since nothing would have kept it from filling the machine's disk: it said {}. See \
             what df -Pk /var/tmp says on the machine, then run this again",
            said(&ran.stdout)
        )),
        // timeout's own code when it had to kill and that of a shell that was
        // killed are one: the export is gone in both.
        Ended::GuestLimit => Err(format!(
            "{}, or killed on the machine, as for want of memory",
            ran.failure()
        )),
        _ => Err(ran.failure()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};
    use std::time::{Duration, Instant};

    /// A folder whose `bin/df` gives the free KiB that the file `free` holds,
    /// or prints that file as it is where it is no number.
    fn machine(free: &str) -> testing::TestDir {
        let d = testing::TestDir::new("industry-watch");
        std::fs::create_dir_all(d.path().join("bin")).unwrap();
        std::fs::create_dir(d.path().join("it's $(a) dir")).unwrap();
        std::fs::write(d.path().join("free"), free).unwrap();
        let df = format!(
            "#!/bin/bash\nread -r a < {0}/free\n[ \"$a\" = fail ] && exit 1\n\
             printf 'F B U A C M\\n/dev/x 9 1 %s 1%% /\\n' \"$a\"\n",
            d.path().display()
        );
        let at = d.path().join("bin/df");
        std::fs::write(&at, df).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        d
    }

    /// The watch over `export`, in which `$D` is the folder of `d`.
    fn watch(d: &Path, export: &str) -> Command {
        let path = format!("{}/bin:{}", d.display(), std::env::var("PATH").unwrap());
        let mut c = Command::new("timeout");
        c.args(["--kill-after=15", "20", "bash", "-c", WATCH, "watch"])
            .arg(d.join("it's $(a) dir"))
            .arg(export)
            .env("PATH", path)
            .env("D", d)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }

    fn told(o: &Output) -> (Option<i32>, String, String) {
        let text = |b: &[u8]| std::str::from_utf8(b).unwrap().to_owned();
        (o.status.code(), text(&o.stdout), text(&o.stderr))
    }

    const GIB_IN_KIB: u64 = 1 << 20;

    /// Whether the process whose id the export wrote to `name` still runs.
    fn runs(d: &Path, name: &str) -> bool {
        let pid = std::fs::read_to_string(d.join(name)).unwrap();
        // One that ended and waits for its parent runs no more: a Z after the
        // name, which stands in brackets.
        std::fs::read_to_string(format!("/proc/{}/stat", pid.trim()))
            .is_ok_and(|s| !s.contains(") Z "))
    }

    /// Waits until the export or a stub has written `name`.
    fn written(d: &Path, name: &str) {
        let end = Instant::now() + Duration::from_secs(15);
        while !d.join(name).exists() {
            assert!(Instant::now() < end, "{name} is not written");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A program of `d`'s own by the name of one of the machine's.
    fn stub(d: &Path, name: &str, script: &str) {
        let at = d.join("bin").join(name);
        std::fs::write(&at, format!("#!/bin/bash\n{script}\n")).unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn gone_soon(d: &Path, name: &str) -> bool {
        let end = Instant::now() + Duration::from_secs(15);
        while runs(d, name) {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        true
    }

    /// An export that ends by itself keeps its code, its answer and its words,
    /// however little was free at the start, and once it has ended there is no
    /// further look and no further pause. The first pause lasts here until the
    /// export has ended, and one export in two ends only once that pause has
    /// begun: what the watch did is compared, not how long it took.
    #[test]
    fn an_export_that_ends_by_itself_is_left_as_it_is() {
        for free in ["0", "1", "4096", "99999999999"] {
            for code in [0, 1, 9, 64, 78, 143] {
                for in_the_pause in [false, true] {
                    let d = machine(free);
                    let look = format!(
                        "echo look >> $D/did; echo 'F B U A C M'; echo '/dev/x 9 1 {free} 1% /'"
                    );
                    stub(d.path(), "df", &look);
                    // The watch has taken the export's end in once its id is gone.
                    stub(
                        d.path(),
                        "sleep",
                        "echo \"pause $*\" >> $D/did; PATH=${PATH#*:}\n\
                         for _ in {1..900}; do\n\
                         [ -e $D/export ] && [ ! -e \"/proc/$(<$D/export)\" ] && exit; sleep 0.02\n\
                         done; echo 'the export runs on' >> $D/did",
                    );
                    let until = match in_the_pause {
                        true => "until grep -qs pause $D/did; do PATH=${PATH#*:} sleep 0.02; done;",
                        false => "",
                    };
                    let line = format!(
                        "echo $$ > $D/export; {until} echo answer; echo why >&2; exit {code}"
                    );
                    let o = watch(d.path(), &line).output().unwrap();
                    let want = (Some(code), "answer\n".to_owned(), "why\n".to_owned());
                    assert_eq!(told(&o), want, "{free}");
                    let did = std::fs::read_to_string(d.path().join("did")).unwrap_or_default();
                    let ended_first = !in_the_pause && did.is_empty();
                    assert!(
                        ended_first || did == "look\npause 1\n",
                        "{free} {code}: the watch did not stop with the export: {did:?}"
                    );
                }
            }
        }
    }

    /// The export writes until the room is under the floor, and goes with the
    /// child it started, also with one that will not hear of it.
    #[test]
    fn an_export_that_takes_the_room_is_ended_with_its_children() {
        for (start, under) in [
            (100 * GIB_IN_KIB, 10 * GIB_IN_KIB - 1),
            (20 * GIB_IN_KIB, 10 * GIB_IN_KIB - 1),
            (6 * GIB_IN_KIB, 3 * GIB_IN_KIB - 1),
        ] {
            let d = machine(&start.to_string());
            let line = format!(
                "(trap '' TERM; echo $BASHPID > $D/child; for _ in {{1..60}}; do sleep 1; done) >/dev/null 2>&1 & \
                 echo $$ > $D/export; head -c 3145728 /dev/zero > \"$D/it's \\$(a) dir/f\"; \
                 sleep 1; echo {under} > $D/new; mv $D/new $D/free; wait"
            );
            let o = watch(d.path(), &line).output().unwrap();
            let (code, out, said) = told(&o);
            assert_eq!(code, Some(ROOM_GONE), "{said}");
            let mib = under / 1024;
            let said_too = format!("directory held 3 MiB, and {mib} MiB were free\n");
            let said = out;
            assert!(said.ends_with(&said_too), "{said}");
            assert!(gone_soon(d.path(), "export") && gone_soon(d.path(), "child"));
        }
    }

    /// On the floor is not under it.
    #[test]
    fn an_export_that_leaves_the_floor_is_not_ended() {
        for (start, left) in [(100, 10), (20, 10), (6, 3)] {
            let d = machine(&(start * GIB_IN_KIB).to_string());
            let left = left * GIB_IN_KIB;
            let line = format!("sleep 1; echo {left} > $D/new; mv $D/new $D/free; sleep 3; exit 5");
            let o = watch(d.path(), &line).output().unwrap();
            assert_eq!(told(&o).0, Some(5));
        }
    }

    /// Looks that fail or are odd are passed over while one in ten in a row
    /// does well, and are said once after an export that did well; one that
    /// failed keeps its own last word.
    #[test]
    fn looks_that_fail_now_and_then_end_nothing_and_are_said_once() {
        let good = "sleep 2; echo 9999999 > $D/new; mv $D/new $D/free; sleep 2";
        let twice = format!("sleep 6; {good}; echo fail > $D/free; sleep 6; echo answer");
        let once = "sleep 1; echo answer";
        for (odd, line) in [
            ("fail", twice.as_str()),
            ("", once),
            ("-8", once),
            ("many", once),
            ("1G", once),
        ] {
            let d = machine(odd);
            let o = watch(d.path(), line).output().unwrap();
            let want = (Some(0), format!("answer\n\n{UNREAD}\n"), String::new());
            assert_eq!(told(&o), want, "{odd}");
        }
        let d = machine("fail");
        let o = watch(d.path(), "echo why >&2; exit 1").output().unwrap();
        assert_eq!(told(&o), (Some(1), String::new(), "why\n".to_owned()));
    }

    /// A room that cannot be measured ends the export, as a full disk does.
    #[test]
    fn an_export_whose_room_cannot_be_measured_is_ended() {
        let d = machine("99999999999");
        let line = "echo $$ > $D/export; sleep 2; echo fail > $D/free; sleep 60";
        let o = watch(d.path(), line).output().unwrap();
        let (code, said, _) = told(&o);
        assert_eq!(code, Some(ROOM_UNREAD), "{said}");
        let place = d.path().join("it's $(a) dir");
        let want = format!(
            "the free room of {} could not be measured;",
            place.display()
        );
        assert!(said.contains(&want), "{said}");
        assert!(gone_soon(d.path(), "export"));
    }

    /// The watch killed, as for want of memory, takes the export with it at
    /// once: the kernel does it, not the bound.
    #[test]
    fn the_export_ends_with_a_watch_that_is_killed() {
        let d = machine("99999999999");
        let line = "echo $PPID > $D/watch; echo $$ > $D/new; mv $D/new $D/export; exec sleep 60";
        let mut bound = watch(d.path(), line).spawn().unwrap();
        written(d.path(), "export");
        assert!(runs(d.path(), "export"));
        let pid = std::fs::read_to_string(d.path().join("watch")).unwrap();
        let killed = Command::new("kill").args(["-KILL", pid.trim()]).status();
        assert!(killed.unwrap().success());
        let gone = gone_soon(d.path(), "export");
        assert!(gone && !bound.wait().unwrap().success());
    }

    /// A killed watch leaves its `sleep` behind, which holds neither stream: who
    /// reads the answer has its end at once and not with that `sleep`. Here that
    /// one lasts 30 seconds where the watch asks for one.
    #[test]
    fn a_killed_watch_leaves_nothing_that_holds_the_answer() {
        let d = machine("99999999999");
        stub(
            d.path(),
            "sleep",
            "touch $D/sleeps; PATH=${PATH#*:}; exec sleep 30",
        );
        let line = "echo $PPID > $D/watch; echo $$ > $D/new; mv $D/new $D/export; \
                    PATH=${PATH#*:}; exec sleep 60";
        let bound = watch(d.path(), line).spawn().unwrap();
        for name in ["export", "sleeps"] {
            written(d.path(), name);
        }
        let pid = std::fs::read_to_string(d.path().join("watch")).unwrap();
        let from = Instant::now();
        let killed = Command::new("kill").args(["-KILL", pid.trim()]).status();
        assert!(killed.unwrap().success());
        assert!(!bound.wait_with_output().unwrap().status.success());
        assert!(
            from.elapsed() < Duration::from_secs(10),
            "{:?}",
            from.elapsed()
        );
    }

    /// A watch that dies before the kernel was asked to end the export with it
    /// leaves no export: it does not begin.
    #[test]
    fn no_export_begins_after_its_watch_has_died() {
        for dies in [false, true] {
            let d = machine("99999999999");
            stub(
                d.path(),
                "setpriv",
                "echo $$ > $D/starts; echo $PPID > $D/new; mv $D/new $D/watch\n\
                 for _ in {1..100}; do [ -e $D/go ] && break; sleep 0.1; done\n\
                 PATH=${PATH#*:}; exec setpriv \"$@\"",
            );
            let mut bound = watch(d.path(), "echo $$ > $D/export").spawn().unwrap();
            written(d.path(), "watch");
            if dies {
                let pid = std::fs::read_to_string(d.path().join("watch")).unwrap();
                let killed = Command::new("kill").args(["-KILL", pid.trim()]).status();
                assert!(killed.unwrap().success());
                assert!(!bound.wait().unwrap().success());
            }
            std::fs::write(d.path().join("go"), "").unwrap();
            assert!(gone_soon(d.path(), "starts"));
            assert_eq!(d.path().join("export").exists(), !dies);
            let _ = bound.wait().unwrap();
        }
    }

    /// An export that ends well while it is being ended for room is whole, and
    /// is no failure.
    #[test]
    fn an_export_that_is_whole_when_the_room_goes_is_no_failure() {
        let d = machine("99999999999");
        let line = "trap 'echo answer; exit 0' TERM; sleep 1; echo 1 > $D/new; mv $D/new $D/free; \
                    for _ in {1..150}; do sleep 0.1; done; exit 7";
        let o = watch(d.path(), line).output().unwrap();
        assert_eq!(told(&o).0, Some(0));
        assert_eq!(told(&o).1, "answer\n");
    }

    /// A df that hangs is a look that failed, not one that is waited for.
    #[test]
    fn a_df_that_hangs_is_given_up() {
        let d = machine("99999999999");
        stub(d.path(), "df", "exec sleep 300 >/dev/null");
        let o = watch(d.path(), "sleep 1; echo answer").output().unwrap();
        let want = (Some(0), format!("answer\n\n{UNREAD}\n"), String::new());
        assert_eq!(told(&o), want);
    }

    /// The watch's word is the last line of what was printed, whatever tehas
    /// wrote before it, on either stream.
    #[test]
    fn the_word_of_the_watch_comes_through() {
        let of = |code, stdout: &str| {
            let ran = Ran {
                ended: Ended::Exit(code),
                stdout: stdout.as_bytes().to_vec(),
                said: "tehas export: the site cannot be reached".to_owned(),
            };
            let mut said = Vec::new();
            let got = answer(ran, &mut |t: &str| said.push(t.to_owned()));
            (got.map(|b| String::from_utf8(b).unwrap()), said)
        };
        for (code, word) in [(ROOM_GONE, "it held 7 MiB"), (ROOM_UNREAD, "not measured")] {
            for before in ["", "\n", "{\"half\":\n", "{\"api\":1}\n\n"] {
                let e = of(code, &format!("{before}{word}\n")).0.unwrap_err();
                assert!(e.contains(&format!(": it said \"{word}\". ")), "{e}");
                assert!(!e.contains("site") && !e.contains("half\""), "{e}");
            }
        }
        let whole = "{\"api\":1}\n";
        let noted = of(0, &format!("{whole}\n{UNREAD}\n"));
        assert_eq!(noted, (Ok(whole.to_owned()), vec![UNREAD.to_owned()]));
        assert_eq!(of(0, whole), (Ok(whole.to_owned()), Vec::new()));
    }

    #[test]
    fn an_export_that_was_killed_is_told_from_one_that_failed() {
        let of = |ended| {
            let ran = Ran {
                ended,
                stdout: b"half".to_vec(),
                said: String::new(),
            };
            answer(ran, &mut |_: &str| ()).unwrap_err()
        };
        assert!(of(Ended::GuestLimit).contains("or killed on the machine"));
        assert_eq!(of(Ended::Exit(1)), "exit 1");
    }

    /// The bound's TERM ends the export and the watch while the parent still
    /// runs, and a parent that is killed does too, though it tells nothing.
    #[test]
    fn the_export_ends_with_the_bound_and_with_a_parent_that_is_killed() {
        let line = "echo $PPID > $D/watch; sleep 60 & echo $! > $D/child; echo $$ > $D/new; \
                    mv $D/new $D/export; wait";
        for signal in ["-TERM", "-KILL"] {
            let d = machine("99999999999");
            let bounded = watch(d.path(), line);
            let bare = bounded.get_args().skip_while(|a| *a != "bash");
            let mut parent = Command::new("bash")
                .args(["-c", "\"$@\" & wait; sleep 60", "parent"])
                .args(bare)
                .envs(bounded.get_envs().filter_map(|(k, v)| Some((k, v?))))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap();
            written(d.path(), "export");
            assert!(runs(d.path(), "export") && runs(d.path(), "watch"));
            let pid = match signal {
                "-TERM" => std::fs::read_to_string(d.path().join("watch")).unwrap(),
                _ => parent.id().to_string(),
            };
            let killed = Command::new("kill").args([signal, pid.trim()]).status();
            assert!(killed.unwrap().success());
            if signal == "-KILL" {
                // Reaped, as a machine's killed one is.
                parent.wait().unwrap();
            }
            let gone = ["export", "child", "watch"].map(|name| gone_soon(d.path(), name));
            let _ = parent.kill();
            parent.wait().unwrap();
            assert_eq!(gone, [true; 3], "{signal}");
        }
    }
}
