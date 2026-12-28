//! The Interface's program in the workshop's container: not made by this
//! release, and what `workshop create` makes where it has the people's
//! address (tehas-app/tehas-interface#116).

use std::path::Path;

use provision::{Ended, Fault, GuestPath, Presence, Ran, Said, Service, Target};
use service_containers::workshop::{
    self, AILS_SH, ANSWERS_SH, FromHost, LAST_ENTRY_SH, LET_GO_SH, LIMIT_STANDS_SH, Mill,
    NobodyAnswers, PROGRAM, PROGRAM_USER, SERVED_BY, SET_LIMIT_SH, ServedBy, Stop, USERS_APART_SH,
    nobody_answers, people_wait, program_down_sh, program_is_out_sh, program_units,
    program_waits_sh, quoted, switch_down_sh,
};

use crate::common::Fake;
use crate::common::fake::APPLIED_BEFORE;
use crate::workshop::{
    CADDYS, KEPT, LEFT_OUT, NEVER_LOGGED, OTHER, WORKSHOPS, World, applied_is, apply, fake,
    fix_repo_answers, fresh, full_world, host_answers, line_of, made, older_names, position, run,
    the_word_alone, with_words, written_on_the_host,
};

const APPLIED: &str = "/var/lib/industry-workshop.applied";
const RESTART: &str = "systemctl restart industry-workshop.service";
const CADDY: &str = "systemctl restart caddy";
/// The step after which people's requests wait and the program does not run.
const WAIT: &str = "wait /etc/systemd/system /usr/local/bin/industry-interface \
                    /var/lib/industry-workshop.applied /run/systemd/system";
/// The drop-in that hands the workshop the queue's sockets.
const MILLS: &str = "industry-workshop.service.d/mills.conf";
/// The unit of the socket for the queue of the world's one factory.
const QUEUE: &str = "industry-workshop-mill-96de3724.socket";
const WAITS_FILE: &str = "industry-interface.service.d/zzzz-waits.conf";
const TAKE_AWAY: &str = "take-down /etc/systemd/system /usr/local/bin/industry-interface \
                         /var/lib/industry-workshop.applied";

/// A run of `create` where the program has the people's address.
fn run_on(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    run_served_by(ServedBy::Program, f, w)
}

/// A run of `create` where the workshop has it.
fn run_off(f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    run_served_by(ServedBy::Workshop, f, w)
}

pub(crate) fn run_served_by(by: ServedBy, f: &Fake, w: &World) -> Result<Vec<String>, Stop> {
    let mut said = Vec::new();
    run_saying(by, f, w, &mut |l| said.push(l.to_owned())).map(|()| said)
}

/// [`run_served_by`], each of its lines given to `say` as it is said.
pub(crate) fn run_saying(
    by: ServedBy,
    f: &Fake,
    w: &World,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    run_renewing(by, f, w, None, say)
}

/// [`run_saying`], on a host whose secrets the run can write by `renew`.
pub(crate) fn run_renewing(
    by: ServedBy,
    f: &Fake,
    w: &World,
    renew: Option<&workshop::Renew<'_>>,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let s = provision::layout::load_settings(&w.l, &w.repo).unwrap_or_else(|p| panic!("{p}"));
    let installed = w.installed.borrow();
    let skills = workshop::Skills {
        dir: &w.skills,
        installed: &installed,
    };
    let alone = workshop::alone(&w.l, "workshop create")?;
    let read = || provision::create::tokens(&w.secrets, &w.repo, settings::MILLWRIGHT);
    let keys = workshop::Keys::under(&alone, &read);
    let host = FromHost {
        l: &w.l,
        loaded: &s,
        repo: &w.repo,
        keys: match renew {
            Some(renew) => keys.renewed_by(renew),
            None => keys,
        },
        skills,
        new_gate_key: false,
    };
    crate::workshop::as_it_was_left(f, w);
    workshop::create_served_by(by, f, &host, say)
}

/// The units for the address of the world's settings.
fn units_here() -> Vec<(String, String)> {
    program_units("0.0.0.0:8490".parse().unwrap(), &[Mill::of("acme-web")])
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

/// Walks a run's steps where the program has the people's address. The program
/// learns the word of the workshop when it starts, and starts and stops with it.
/// `sends` is the word Caddy sends before the run, `in_file` the one its file
/// has, `asks` the one the workshop
/// goes by if it runs, `kept` the one in its file, and `program` whether the
/// program answers people, or none where the container has no program yet:
/// then only the run itself can start it, once its units are written. Whenever
/// it answers, Caddy sends a word, and the program goes by that one or by none.
/// At the end it goes by it.
fn no_word_is_early(
    f: &Fake,
    [mut sends, mut in_file]: [Option<String>; 2],
    mut asks: Option<String>,
    mut kept: Option<String>,
    program: Option<bool>,
) {
    let mut answers = program == Some(true);
    let last = |text: String| text.split_whitespace().last().map(str::to_owned);
    for line in f.ran() {
        if line.contains(CADDYS) {
            in_file = f.input_of(CADDYS).and_then(last);
        }
        if line.contains(&format!("rm -f -- {WORKSHOPS}")) {
            kept = None;
        }
        if line.contains(&format!("put workshop:{WORKSHOPS}")) {
            kept = f
                .input_of(&format!("put workshop:{WORKSHOPS}"))
                .and_then(last);
        }
        if line.contains(CADDY) {
            sends.clone_from(&in_file);
        }
        if line.contains("systemctl stop industry-workshop.service") {
            answers = false;
        }
        if line.contains(RESTART)
            || (line == "start workshop" && program == Some(false) && !answers)
        {
            asks.clone_from(&kept);
            answers = true;
        }
        if answers {
            assert!(
                sends.is_some(),
                "people are answered before {CADDY}: {line}"
            );
            assert!(asks.is_none() || asks == sends, "after {line}");
        }
    }
    assert!(answers && asks.is_some() && asks == sends, "at the end");
}

/// There is no step of a run at which the program answers and Caddy does not
/// send the word yet: not when the program gets the address of an older
/// release's workshop, not when a file is lost, and not with a new word.
#[test]
fn the_program_never_answers_before_caddy_sends_the_word() {
    // The first run of this release: the workshop of before answers people until
    // it is stopped, which no program does.
    let (w, f) = older_names();
    f.made(Service::Workshop, provision::create::ISOLATED);
    run_on(&f, &w).unwrap_or_else(|e| panic!("{e:?}"));
    let ran = f.ran();
    // It is stopped before that too, while its agent's files are carried over.
    let stops = |line: &String| line.contains("systemctl stop industry-workshop.service");
    let stop = ran.iter().rposition(stops).unwrap();
    assert!(position(&ran, CADDY) < stop, "{ran:#?}");
    assert!(position(&ran, CADDY) < position(&ran, "start industry-interface.socket"));
    no_word_is_early(&f, [None, None], None, None, None);

    let word = |w: Option<&str>| w.map(str::to_owned);
    for (caddys, runs, theirs) in [
        (Some(KEPT), true, Some(KEPT)),
        (None, true, Some(KEPT)),
        (Some(OTHER), true, Some(KEPT)),
        (Some(KEPT), true, None),
        (None, true, None),
        (None, false, Some(KEPT)),
        (Some(OTHER), false, Some(KEPT)),
        (Some(KEPT), false, None),
        (None, false, None),
    ] {
        let (w, f) = with_words(caddys, theirs);
        if runs {
            f.made(Service::Workshop, provision::create::ISOLATED);
        } else {
            f.there(Service::Workshop, Presence::Stopped);
        }
        // It is there before the run asks for it.
        if let Some(theirs) = theirs {
            f.seed(Service::Workshop, WORKSHOPS, &format!("{theirs}\n"));
        }
        run_on(&f, &w).unwrap_or_else(|e| panic!("{caddys:?} {runs} {theirs:?}: {e:?}"));
        let asks = word(runs.then_some(KEPT));
        no_word_is_early(
            &f,
            [Some(KEPT), caddys].map(word),
            asks,
            word(theirs),
            Some(runs),
        );
    }
}

/// The program's lines of requests past the proxy, as the pinned Interface has
/// them.
const UNPROVEN: &str = "a request came from the address of the people's proxy and not with its \
     word: all that come so count as one visitor. sudo industry doctor says whether the proxy is \
     as it should be";
const PAST: &str = "a request came past industry's proxy, from another address than the proxy's: \
     all that come from there count as one visitor";
const MISNAMED: &str = "a request came past industry's proxy, from this machine itself, but with \
     the header for the proxy's word: if it was the proxy, it does not connect from the address \
     that hello names, and all that come so count as one visitor. sudo industry doctor says \
     whether the proxy is as it should be";
const STRANGE: &str = "a request asked for {name}, which is not {own}, and did not come through a \
     proxy this program knows: its pages are answered 404";
const MORE: &str = " ({held} more in the last minute)";

/// The program's code that this build pins, with each text on one line.
fn pinned_program() -> String {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = std::process::Command::new(cargo)
        .args(["metadata", "--locked", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "cargo metadata: {said}");
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let packages = doc["packages"].as_array().unwrap();
    let program = packages
        .iter()
        .find(|p| p["name"] == "tehas-interface-program")
        .expect("the program is of this build");
    let manifest = std::path::Path::new(program["manifest_path"].as_str().unwrap());
    let src = manifest.with_file_name("src");
    let mut code = String::new();
    for file in ["visitor.rs", "serve.rs", "log.rs"] {
        code.push_str(&std::fs::read_to_string(src.join(file)).unwrap());
    }
    let mut pieces = code.split("\\\n");
    let first = pieces.next().unwrap().to_owned();
    pieces.fold(first, |all, next| all + next.trim_start())
}

/// `doctor` finds the program's lines by their words, so a change of them in
/// the Interface shows here once its tag is pinned.
#[test]
fn the_program_s_lines_are_those_of_the_pinned_interface() {
    let code = pinned_program();
    for line in [UNPROVEN, PAST, MISNAMED, STRANGE, MORE] {
        assert!(code.contains(line), "{line}");
    }
}

/// What the script says of `log`, with whether it ended well, and what it asked
/// the journal, which ends as `ends` says.
fn past_the_proxy(log: &str, ends: &str) -> (String, bool, String) {
    let dir = testing::TestDir::new("past-proxy");
    let at = |name: &str| dir.path().join(name).display().to_string();
    std::fs::write(at("log"), log).unwrap();
    let says = format!("echo \"$*\" > {}; cat {}; {ends}", at("asked"), at("log"));
    let path = stand_ins(&dir.path().join("bin"), &[("journalctl", says)]);
    let out = std::process::Command::new("sh")
        .args(["-c", workshop::PAST_PROXY_SH])
        .env("PATH", &path)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
    let asked = std::fs::read_to_string(at("asked")).unwrap();
    let said = String::from_utf8(out.stdout).unwrap();
    (said, out.status.success(), asked)
}

/// What the program wrote of requests past the proxy in the last day: each kind
/// of line that tells how visitors count, whatever names were asked for and
/// however many, and a few of those names. Neither what it wrote of anything
/// else nor a line that only counts.
#[test]
fn what_came_past_the_proxy_is_read_from_the_log() {
    let of = |line: &str| format!("industry-interface: {line}\n");
    let strange = |n: usize| {
        let line = STRANGE.replace("{name}", &format!("\"chat.x{n}\""));
        of(&line.replace("{own}", "chat.tehas"))
    };
    let more = MORE.replace("{held}", "7");
    let mut log = of("started");
    log.extend((1..=6).map(strange));
    log.push_str(&strange(1));
    for line in [UNPROVEN, PAST, MISNAMED] {
        log.push_str(&of(line));
        log.push_str(&of(&format!("{line}{more}")));
        log.push_str(&of(line));
    }
    let want =
        [of(UNPROVEN), of(PAST), of(MISNAMED)].concat() + &(1..=3).map(strange).collect::<String>();
    let (said, well, asked) = past_the_proxy(&log, "exit 0");
    assert_eq!(said, want);
    assert!(well);
    assert_eq!(
        asked,
        "-q --no-pager -o cat --since=-1day _SYSTEMD_UNIT=industry-interface.service\n"
    );
    assert_eq!(
        past_the_proxy(&of("started"), "exit 0").0,
        "",
        "nothing of the kind"
    );
    let (said, well, _) = past_the_proxy(&log, "exit 1");
    assert_eq!((said, well), (want.clone(), false), "read in part");

    let f = fake();
    made(&f);
    f.made(Service::Workshop, provision::create::ISOLATED);
    f.answer(&["past-proxy"], 0, &want);
    let came = workshop::came_past_the_proxy(&f, ServedBy::Program);
    assert!(!came.unread);
    assert_eq!(came.lines.len(), 6, "{came:?}");
    for (line, whole) in came.lines.iter().zip([UNPROVEN, PAST, MISNAMED]) {
        assert_eq!(*line, format!("\"industry-interface: {whole}\""));
    }
    assert!(came.lines[3].contains("'chat.x1'"), "{came:?}");
}

/// A log that cannot be read is no word that nobody came. A container that does
/// not run is not asked, and neither is one whose workshop answers people.
#[test]
fn a_program_s_log_that_does_not_read_is_said() {
    let f = fake();
    f.made(Service::Workshop, provision::create::ISOLATED);
    f.answer(&["past-proxy"], 1, "");
    let came = |f: &Fake, by| workshop::came_past_the_proxy(f, by);
    let unread = came(&f, ServedBy::Program);
    assert!(unread.unread && unread.lines.is_empty(), "{unread:?}");
    assert_eq!(came(&f, ServedBy::Workshop), workshop::PastProxy::default());
    f.there(Service::Workshop, Presence::Stopped);
    assert_eq!(came(&f, ServedBy::Program), workshop::PastProxy::default());
}

/// `doctor` says where Caddy and the workshop do not go by one word, as far as
/// their files and the records of their starts tell, with what comes of it, and
/// shows no word.
#[test]
fn doctor_says_where_the_word_is_off() {
    const ALL_AND_THE_WORD: &str = "does not leave out the headers of requests and answers and \
        the address behind the host, and with them the word";
    let as_one = "count as one and share one part";
    let cases: [(&str, &[&str]); 16] = [
        ("all is well", &[]),
        (
            "no import",
            &["does not have Caddy send the workshop's word", as_one],
        ),
        (
            "no word file",
            &[
                "is not there",
                "goes on with the word it has",
                "nobody gets an answer",
            ],
        ),
        ("a word file by hand", &["is not as industry wrote it"]),
        ("two words", &["have two words", as_one]),
        (
            "no word there",
            &["the workshop has no word", "nobody has a part"],
        ),
        (
            "a short word there",
            &["is not one as industry makes them", as_one],
        ),
        ("an older word", &["is to be made new"]),
        ("a second log", &[ALL_AND_THE_WORD, "sudo rm "]),
        ("no log", &[ALL_AND_THE_WORD, "sudo rm "]),
        (
            "a second log below one in comments",
            &[ALL_AND_THE_WORD, "sudo rm "],
        ),
        (
            "a log without the word alone",
            &["does not leave out all of the headers of requests and answers and the address"],
        ),
        (
            "a log with the address",
            &["does not leave out all of the headers of requests and answers and the address"],
        ),
        (
            "a second log that leaves all out",
            &["no record that Caddy started"],
        ),
        (
            "Caddy not started",
            &["no record that Caddy started", "may send another"],
        ),
        (
            "a run cut short",
            &["no record of a whole run", "may ask for another"],
        ),
    ];
    for (case, words) in cases {
        let (w, f) = with_words(Some(KEPT), None);
        f.made(Service::Workshop, provision::create::ISOLATED);
        apply(&f, &w).unwrap();
        let theirs = match case {
            "no word there" => None,
            "two words" => Some(OTHER),
            "a short word there" => Some("ab"),
            _ => Some(KEPT),
        };
        if let Some(theirs) = theirs {
            f.seed(Service::Workshop, WORKSHOPS, &format!("{theirs}\n"));
        }
        if case != "a run cut short" {
            f.seed(Service::Workshop, APPLIED, "a digest\n");
        }
        let caddyfile = w.l.root.join("etc/caddy/Caddyfile");
        let word = w.l.root.join(CADDYS);
        let edit = |from: &str, to: &str| {
            let text = std::fs::read_to_string(&caddyfile).unwrap();
            assert!(text.contains(from), "{case}: {text}");
            std::fs::write(&caddyfile, text.replacen(from, to, 1)).unwrap();
        };
        match case {
            "all is well" | "two words" | "no word there" | "a short word there"
            | "a run cut short" => (),
            "no import" => {
                let text = std::fs::read_to_string(&caddyfile).unwrap();
                let text = text.replace("import industry-workshop.word", "");
                std::fs::write(&caddyfile, text).unwrap();
            }
            "no word file" => std::fs::remove_file(&word).unwrap(),
            "a word file by hand" => std::fs::write(&word, line_of("abab")).unwrap(),
            "an older word" => {
                let older = line_of(KEPT).replacen(NEVER_LOGGED, "", 1);
                std::fs::write(&word, older).unwrap();
            }
            "a second log" => edit("{\n", "{\n    log mine {\n        output stderr\n    }\n"),
            "a second log below one in comments" => edit(
                "\n    }\n}\n",
                "\n    }\n    # log old {\n    # }\n    log mine {\n        output stderr\n    }\n}\n",
            ),
            "no log" => {
                let text = std::fs::read_to_string(&caddyfile).unwrap();
                let from = text.find("    log {\n").unwrap();
                let to = from + text[from..].find("\n    }\n").unwrap() + "\n    }\n".len();
                let text = format!("{}{}", &text[..from], &text[to..]);
                std::fs::write(&caddyfile, text).unwrap();
            }
            "a log without the word alone" => {
                let text = std::fs::read_to_string(&caddyfile).unwrap();
                std::fs::write(&caddyfile, the_word_alone(&text)).unwrap();
            }
            "a log with the address" => edit("request>uri delete", ""),
            "a second log that leaves all out" => edit(
                "{\n",
                &format!(
                    "{{\n    log mine {{\n        format filter {{\n            {}\n        }}\n    }}\n",
                    LEFT_OUT.join("\n            ")
                ),
            ),
            "Caddy not started" => std::fs::remove_file(w.l.caddy_started()).unwrap(),
            other => panic!("{other}"),
        }
        let s = provision::layout::load_settings(&w.l, &w.repo).unwrap_or_else(|p| panic!("{p}"));
        let said = service_containers::names::word_off(&f, &w.l, &s.settings);
        assert_eq!(said.is_none(), words.is_empty(), "{case}: {said:?}");
        let said = said.unwrap_or_default();
        for words in words {
            assert!(said.contains(words), "{case}: {said}");
        }
        assert!(
            words.is_empty() || said.contains("sudo industry workshop create"),
            "{said}"
        );
        assert!(!said.contains(KEPT) && !said.contains(OTHER), "{said}");
        // Whose word no log had, keeps it.
        let keeps = ["a log without the word alone", "a log with the address"];
        assert!(
            !keeps.contains(&case) || !said.contains("sudo rm"),
            "{said}"
        );
        if case == "a run cut short" {
            let at_work = workshop::alone(&w.l, "workshop create").unwrap();
            let said = service_containers::names::word_off(&f, &w.l, &s.settings);
            assert_eq!(said, None, "a run is at work");
            drop(at_work);
            // A run leaves no record while the checkouts are apart.
            f.answer(&["git -C", "rev-parse HEAD"], 0, "0123\n");
            f.answer(
                &["runuser -u industry -- git -C", "rev-parse HEAD"],
                0,
                "ab\n",
            );
            let said = service_containers::names::word_off(&f, &w.l, &s.settings).unwrap();
            let pull = "sudo systemctl start industry-pull && sudo industry workshop create";
            assert!(said.ends_with(pull), "{said}");
        }
        f.there(Service::Workshop, Presence::Stopped);
        assert!(!workshop::create_did_not_end(&f, &w.l), "{case}");
        let stopped = service_containers::names::word_off(&f, &w.l, &s.settings);
        // Then the log alone is looked at.
        let of_a_log = words.iter().any(|words| words.contains("leave out"));
        assert_eq!(stopped.is_some(), of_a_log, "{case}: {stopped:?}");
        let stopped = stopped.unwrap_or_default();
        assert!(
            !of_a_log || stopped.contains("does not leave out all of the headers"),
            "{case}: {stopped}"
        );
    }
}

/// A host on which something happens at each question to a machine.
struct Meanwhile<'a, F: Fn()>(&'a Fake, F);

impl<F: Fn()> provision::create::Runner for Meanwhile<'_, F> {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        self.0.machine_host()
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        (self.1)();
        self.0.machines()
    }

    fn ask(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        self.0.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        self.0.run(program, args)
    }
}

/// A run that ends while the record is asked for, and one that begins then, is
/// no run that was cut off.
#[test]
fn a_run_that_ends_or_begins_at_the_question_did_not_fail_to_end() {
    let w = full_world();
    let f = fake();
    f.made(Service::Workshop, provision::create::ISOLATED);
    assert!(workshop::create_did_not_end(&f, &w.l), "none is at work");
    let take = || Some(workshop::alone(&w.l, "workshop create").unwrap());
    let run = std::cell::RefCell::new(take());
    let ends = Meanwhile(&f, || drop(run.take()));
    assert!(!workshop::create_did_not_end(&ends, &w.l), "one ends");
    run.take();
    let begins = Meanwhile(&f, || drop(run.replace(take())));
    assert!(!workshop::create_did_not_end(&begins, &w.l), "one begins");
}

/// Where the lock's file cannot be asked about, no run is said to be cut off.
#[test]
fn where_it_is_not_known_whether_a_run_is_at_work_none_is_said_to_be_cut_off() {
    let w = full_world();
    let f = fake();
    f.made(Service::Workshop, provision::create::ISOLATED);
    assert!(workshop::create_did_not_end(&f, &w.l), "none is at work");
    // The lock's folder is a file: the answer is not "not there", for root too.
    let lock = workshop::lock_file(&w.l);
    let folder = lock.parent().unwrap();
    std::fs::write(folder, "").unwrap();
    assert!(!workshop::create_did_not_end(&f, &w.l), "not known");
}

/// This release gives the program the people's address.
#[test]
fn this_release_gives_the_address_to_the_program() {
    assert_eq!(SERVED_BY, ServedBy::Program);
}

/// `create` makes the program's part exactly where this release gives it the
/// address.
#[test]
fn a_run_goes_by_what_this_release_says() {
    let w = full_world();
    let f = first(&w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let made = ran.iter().any(|l| l.contains("industry-interface.socket"));
    assert_eq!(made, SERVED_BY == ServedBy::Program, "{ran:#?}");
}

/// Where the workshop has the people's address a run makes no user, file or
/// socket of the program's, and one that makes the container has nothing to
/// take away either.
#[test]
fn where_it_is_off_nothing_of_the_program_is_made() {
    // On a host that has the program too, as every host of its release does.
    let w = full_world();
    let f = first(&w);
    run_off(&f, &w).unwrap();
    let ran = f.ran();
    assert!(
        !ran.iter().any(|l| {
            [
                PROGRAM,
                "industry-workshop-ui",
                "/run/industry/ui",
                "let-go",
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
        &[],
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
    let w = full_world();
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
        "put workshop:/etc/systemd/system/industry-workshop-mill-96de3724.socket root:root 0644",
        "put workshop:/etc/systemd/system/industry-workshop.service.d/mills.conf root:root 0644",
        "put workshop:/etc/systemd/system/industry-interface.service root:root 0644",
        "put workshop:/etc/systemd/system/industry-workshop-ui.socket root:root 0644",
        "systemctl enable industry-workshop.service",
        "rm -f -- /run/systemd/system/industry-interface.service.d/zzzz-waits.conf",
        "systemctl stop industry-workshop.service",
        "let-go /etc/systemd/system 0.0.0.0:8490",
        "put workshop:/etc/systemd/system/industry-interface.socket root:root 0644",
        "put workshop:/etc/systemd/system/industry-workshop.service.d/interface.conf",
        "systemctl daemon-reload",
        "systemctl start industry-interface.socket",
        "systemctl try-restart industry-interface.service",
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
    // From the letting go of an address of before to the new one's holding,
    // and to the workshop's start, nothing else is done.
    let from = ran.iter().position(|l| l.contains("let-go /etc")).unwrap();
    let to = ran.iter().rposition(|l| l.contains(RESTART)).unwrap();
    assert_eq!(to - from, 6, "{ran:#?}");
    let reads = ran.iter().filter(|l| l.contains("systemctl daemon-reload"));
    assert_eq!(reads.count(), 2, "the other units are read before");
    assert!(!ran.iter().any(|l| l.contains(TAKE_AWAY)), "{ran:#?}");
    // The people's address is held; the workshop's drop-in brings the rest.
    for unit in [
        "systemctl start industry-interface.service",
        "industry-workshop-ui",
        "industry-workshop-mill",
    ] {
        assert!(
            !ran.iter()
                .any(|l| l.contains("systemctl") && !l.contains("sh -c") && l.contains(unit)),
            "{unit}: {ran:#?}"
        );
    }
}

/// A second run writes nothing, and one after a user was made again starts
/// the workshop again, since the uid it knows is of before.
#[test]
fn a_second_run_writes_nothing_until_a_user_is_made_again() {
    let w = full_world();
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

/// A stopped container answers for no user. It is started first, so a run that
/// finds all applied says of no user that it is missing, and applies nothing
/// again. A user that is missing in it is found, and the mark goes before it is
/// made.
#[test]
fn the_users_of_a_stopped_container_are_asked_once_it_runs() {
    use provision::Machines as _;
    let w = full_world();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);
    let stopped = || {
        let f = after(&w, &applied);
        f.answer(&["is-out"], 1, "");
        f.port().stop(&Target::Service(Service::Workshop)).unwrap();
        f
    };
    let missing = |l: &String| l.contains("a user the workshop's sockets go by was not there");

    let there = stopped();
    let said = run_on(&there, &w).unwrap();
    assert!(!said.iter().any(missing), "{said:#?}");
    assert!(
        said.iter().any(|l| l.contains("already applied")),
        "{said:#?}"
    );
    let ran = there.ran();
    assert!(!ran.iter().any(|l| l.contains(RESTART)), "{ran:#?}");

    for user in [PROGRAM_USER, workshop::AGENT_USER] {
        let gone = stopped();
        gone.answer(&[&format!("id -u {user}")], 1, "");
        let said = run_on(&gone, &w).unwrap();
        assert!(said.iter().any(missing), "{user}: {said:#?}");
        let ran = gone.ran();
        let forgotten = position(&ran, &format!("rm -f -- {APPLIED}"));
        assert!(forgotten < position(&ran, "useradd"), "{user}: {ran:#?}");
        assert!(forgotten < position(&ran, RESTART), "{user}: {ran:#?}");
    }
}

/// Turned off again, the run takes it away and starts the workshop.
#[test]
fn a_run_with_it_off_takes_away_what_one_with_it_on_made() {
    let w = full_world();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);
    let off = after(&w, &applied);
    off.answer(&["is-out"], 1, "");
    off.answer(&["is-active --quiet industry-interface.socket"], 3, "");
    run_off(&off, &w).unwrap();
    let ran = off.ran();
    assert!(position(&ran, TAKE_AWAY) < position(&ran, "systemctl daemon-reload"));
    assert!(position(&ran, TAKE_AWAY) < position(&ran, RESTART));
}

/// The inside of the workshop's container as far as the program goes: systemd's
/// folder, the program and the applied mark are real files, kept from run to
/// run, and the script that takes the program away runs on them.
struct Inside {
    dir: testing::TestDir,
    /// Whether systemd holds the people's address.
    held: std::cell::Cell<bool>,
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
        run_off(&f, w).unwrap();
        written_on_the_host(&f, w);
        std::fs::write(w.l.root.join(CADDYS), f.input_of(CADDYS).unwrap()).unwrap();
        let inside = Inside {
            dir: testing::TestDir::new("program-inside"),
            held: std::cell::Cell::new(false),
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

    /// systemd's folder under /run.
    fn run_units(&self) -> std::path::PathBuf {
        self.dir.path().join("run")
    }

    fn at(&self, name: &str) -> std::path::PathBuf {
        if name == PROGRAM {
            self.dir.path().join(PROGRAM)
        } else {
            self.units().join(name)
        }
    }

    /// The container for one more run. `systemctl` stands for systemd's in the
    /// script. A script that finds the names written while the program can run
    /// fails.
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
        let held = self.held.get();
        f.answer(
            &["systemctl is-active --quiet industry-interface.socket"],
            if held { 0 } else { 3 },
            "",
        );
        let run_units = self.run_units();
        f.port().guest(move |_, run, _, files| {
            let word = |w: &str| run.cmd.args().iter().any(|a| a == w);
            let waits = run_units.join(WAITS_FILE).exists();
            let script = match () {
                () if word("is-out") => program_is_out_sh(),
                () if word("wait") && !caddyfile.exists() => program_waits_sh(),
                () if word("take-down") && (!caddyfile.exists() || waits) => switch_down_sh(),
                () if word("wait") || word("take-down") => "exit 1".to_owned(),
                () => return None,
            };
            let did = std::process::Command::new("/bin/sh")
                .args(["-c", &script, "script"])
                .args([&units, &program, &mark, &run_units])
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
        for name in switch_files() {
            assert!(!self.at(&name).exists(), "{what}: {name}");
        }
        assert!(!self.at(PROGRAM).exists(), "{what}");
        let waits = self.run_units().join(WAITS_FILE);
        assert!(!waits.exists(), "{what}: requests wait");
        assert!(self.caddyfile.exists(), "{what}: no names");
    }
}

/// The files by which the program has the people's address: all but those of the
/// queue's socket.
fn switch_files() -> Vec<String> {
    let names = units_here().into_iter().map(|(name, _)| name);
    names.filter(|name| !name.contains("mill")).collect()
}

/// What a container may have of the program: all, or a part.
fn all_and_parts() -> Vec<Vec<String>> {
    let mut all = switch_files();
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
        let w = full_world();
        let there: Vec<&str> = there.iter().map(String::as_str).collect();
        let inside = Inside::new(&w, &there);
        let f = inside.host(&w, "exit 0");
        run_off(&f, &w).unwrap_or_else(|e| panic!("{there:?}: {e:?}"));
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
    let w = full_world();
    let inside = Inside::new(&w, &[]);
    let f = inside.host(&w, "exit 0");
    let said = run_off(&f, &w).unwrap();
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

/// A run with it off takes only what hands the address over. The queue's socket
/// stays, another of its kind too, and with these alone there is nothing to do.
#[test]
fn a_run_with_it_off_leaves_the_queue_s_sockets() {
    let mills = [MILLS, QUEUE, "industry-workshop-mill-e3ac557f.socket"];
    let switch = all_and_parts().remove(0);
    for held in [true, false] {
        for there in [&switch[..], &[]] {
            let w = full_world();
            let all: Vec<&str> = there.iter().map(String::as_str).chain(mills).collect();
            let inside = Inside::new(&w, &all);
            inside.held.set(held);
            let f = inside.host(&w, "echo \"$*\" >>calls");
            run_off(&f, &w).unwrap_or_else(|e| panic!("{all:?}: {e:?}"));
            inside.is_whole(&format!("{all:?}"));
            for name in mills {
                assert!(inside.at(name).exists(), "{name} went: {all:?}");
            }
            let ran = f.ran();
            let again = ran.iter().any(|l| l.contains(RESTART));
            assert_eq!(again, !there.is_empty(), "{ran:#?}");
            let calls = std::fs::read_to_string(inside.at("calls")).unwrap_or_default();
            assert_eq!(calls.is_empty(), there.is_empty(), "{calls}");
            assert!(!calls.contains("mill"), "{calls}");
        }
    }
}

/// A stopped container is started and waited for before the program is taken
/// out of it, which is before the names too.
#[test]
fn a_stopped_container_starts_before_the_names_are_written() {
    let w = full_world();
    let inside = Inside::new(&w, &[PROGRAM]);
    let f = inside.host(&w, "exit 0");
    let on = Target::Service(Service::Workshop);
    f.there(Service::Workshop, Presence::Stopped)
        .with_nic(&on, Some(provision::create::ISOLATED));
    run_off(&f, &w).unwrap();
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
    let w = full_world();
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
    let Err(Stop::Failed(e)) = run_off(&f, &w) else {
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
    let w = full_world();
    let inside = Inside::new(&w, &[]);
    let dropin = w.l.units().join("caddy.service.d/industry.conf");
    let folder = dropin.parent().unwrap().to_owned();
    let text = std::fs::read(&dropin).unwrap();
    let next_reads_and_restarts = |what: &str| {
        let f = inside.host(&w, "exit 0");
        run_off(&f, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        let ran = f.ran();
        let read = ran.iter().position(|l| l == "systemctl daemon-reload");
        let read = read.unwrap_or_else(|| panic!("{what}: not read: {ran:#?}"));
        assert!(read < position(&ran, CADDY), "{what}: {ran:#?}");
        // Once: the run after it has nothing left to do.
        let f = inside.host(&w, "exit 0");
        run_off(&f, &w).unwrap();
        assert!(!f.ran().iter().any(|l| l.contains(CADDY)), "{what}");
    };

    // A file in the folder's place: the names are written, the drop-in is not.
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "").unwrap();
    assert!(run_off(&inside.host(&w, "exit 0"), &w).is_err());
    assert!(inside.caddyfile.exists());
    std::fs::remove_file(&folder).unwrap();
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&dropin, &text).unwrap();
    next_reads_and_restarts("the drop-in not written");

    std::fs::remove_file(&dropin).unwrap();
    let cut = inside.host(&w, "exit 0");
    cut.fail("systemctl daemon-reload");
    assert!(run_off(&cut, &w).is_err());
    assert!(dropin.exists());
    next_reads_and_restarts("the drop-in not read");
}

/// Without systemd's folder nobody can say that the program is out: the run
/// ends before the names.
#[test]
fn a_container_without_systemd_s_folder_is_not_taken_as_cleared() {
    let w = full_world();
    let inside = Inside::new(&w, &[]);
    std::fs::remove_dir_all(inside.units()).unwrap();
    assert!(run_off(&inside.host(&w, "exit 0"), &w).is_err());
    assert!(!inside.caddyfile.exists());
}

/// A run that took nothing of the program away stops the workshop for its
/// sockets all the same: where it ends with the workshop stopped it says so,
/// and where the workshop runs it does not.
#[test]
fn a_run_that_took_nothing_away_says_whether_the_workshop_is_stopped() {
    for (code, says) in [(3, true), (0, false)] {
        took_nothing_away(code, says);
    }
}

fn took_nothing_away(code: i32, says: bool) {
    let w = full_world();
    let inside = Inside::new(&w, &[]);
    std::fs::remove_file(inside.mark()).unwrap();
    let f = inside.host(&w, "exit 0");
    f.fail(RESTART);
    f.answer(
        &["systemctl is-active --quiet industry-workshop.service"],
        code,
        "",
    );
    let Err(Stop::Failed(e)) = run_off(&f, &w) else {
        panic!("it went on")
    };
    assert_eq!(e.contains("the workshop is stopped"), says, "{e}");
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
        let w = full_world();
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
            let Err(Stop::Failed(e)) = run_off(&cut, &w) else {
                panic!("{what}: it went on")
            };
            let stopped = "\nthe workshop is stopped until a run of industry workshop create \
                           goes through";
            assert_eq!(e.ends_with(stopped), says, "{what}: {e}");
        }
        assert_eq!(inside.caddyfile.exists(), names, "{what}");
        assert!(!inside.mark().exists(), "{what}: marked as applied");
        let again = inside.host(&w, "exit 0");
        run_off(&again, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        inside.is_whole(&what);
        let ran = again.ran();
        position(&ran, RESTART);
        let caddy = ran.iter().any(|l| l.contains(CADDY));
        assert_eq!(caddy, !names || line == CADDY, "{what}: {ran:#?}");
    }
}

/// Where systemd holds the people's address, it is held until right before the
/// workshop starts: the program is stopped before the names are written, its
/// unit runs `sleep` in its place, and the socket goes first at the end.
#[test]
fn people_wait_until_right_before_the_workshop_starts() {
    let all = all_and_parts().remove(0);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let w = full_world();
    let inside = Inside::new(&w, &all);
    inside.held.set(true);
    let log = inside.dir.path().join("calls");
    let waits = inside.run_units().join(WAITS_FILE);
    // Each call with whether the unit is told to sleep, and whether the names
    // are written.
    let systemctl = format!(
        "w=; [ ! -e '{}' ] || w=' sleeps'; n=; [ ! -e '{}' ] || n=' named'; \
         echo \"$*$w$n\" >>'{}'",
        waits.display(),
        inside.caddyfile.display(),
        log.display()
    );
    let f = inside.host(&w, &systemctl);
    run_off(&f, &w).unwrap();
    inside.is_whole("held");
    let did = std::fs::read_to_string(&log).unwrap();
    let did: Vec<&str> = did.lines().collect();
    assert_eq!(
        did,
        [
            "--quiet daemon-reload sleeps",
            "restart industry-interface.service sleeps",
            "stop industry-workshop.service sleeps",
            "stop industry-workshop-ui.socket sleeps",
            "stop industry-workshop-annex.socket sleeps",
            "--quiet daemon-reload sleeps",
            "stop industry-interface.socket sleeps named",
            "stop industry-interface.service sleeps named",
            "stop industry-workshop.service sleeps named",
            "--quiet daemon-reload named",
        ]
    );
    let ran = f.ran();
    let order = [WAIT, CADDY, TAKE_AWAY, RESTART].map(|o| position(&ran, o));
    assert!(order.is_sorted(), "{order:?} {ran:#?}");
    assert_eq!(order[3], order[2] + 1, "something in between: {ran:#?}");
    // The next run finds nothing, and lets go of nothing.
    inside.held.set(false);
    std::fs::write(inside.mark(), f.input_of(APPLIED).expect("the mark")).unwrap();
    let again = inside.host(&w, "exit 0");
    run_off(&again, &w).unwrap();
    let ran = again.ran();
    assert!(!ran.iter().any(|l| l.contains(TAKE_AWAY)), "{ran:#?}");
}

/// The unit runs `sleep` and nothing else, in a drop-in that comes last.
#[test]
fn the_unit_that_waits_runs_sleep_alone() {
    let w = full_world();
    let inside = Inside::new(&w, &["industry-interface.socket"]);
    inside.held.set(true);
    let f = inside.host(&w, "exit 0");
    f.fail(CADDY);
    assert!(run_off(&f, &w).is_err());
    let text = std::fs::read_to_string(inside.run_units().join(WAITS_FILE)).unwrap();
    assert_eq!(
        unit_lines(&text),
        [
            "[Service]",
            "ExecStart=",
            "ExecStart=/usr/bin/sleep infinity"
        ]
    );
    for (name, _) in units_here() {
        let Some((folder, file)) = name.split_once('/') else {
            continue;
        };
        if WAITS_FILE.starts_with(folder) {
            assert!(WAITS_FILE.ends_with(".conf") && file < "zzzz-waits.conf");
        }
    }
}

/// Wherever a run ends while people wait, it says so or is known for it: the
/// next one, back or forward, has the unit no longer sleep.
#[test]
fn a_run_that_ended_while_people_wait_is_made_whole_back_and_forward() {
    let all = all_and_parts().remove(0);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let fails = |call: &str| format!("case \"$*\" in \"{call}\") exit 1;; esac");
    let cases = [
        (fails("restart industry-interface.service"), ""),
        (fails("stop industry-workshop.service"), ""),
        ("exit 0".to_owned(), CADDY),
        (
            "exit 0".to_owned(),
            "exec workshop: systemctl daemon-reload",
        ),
        (fails("stop industry-interface.socket"), ""),
        (fails("stop industry-interface.service"), ""),
    ];
    for forward in [false, true] {
        for (systemctl, line) in &cases {
            let what = format!("{systemctl:?} {line:?} {forward}");
            let w = full_world();
            let inside = Inside::new(&w, &all);
            inside.held.set(true);
            let cut = inside.host(&w, systemctl);
            if !line.is_empty() {
                cut.fail(line);
            }
            cut.answer(&["is-active --quiet industry-workshop.service"], 3, "");
            let Err(Stop::Failed(e)) = run_off(&cut, &w) else {
                panic!("{what}: it went on")
            };
            assert!(
                e.contains("the workshop is stopped until a run"),
                "{what}: {e}"
            );
            assert!(inside.run_units().join(WAITS_FILE).exists(), "{what}");
            // The question that the next run goes by still finds something.
            assert!(inside.at("industry-interface.socket").exists(), "{what}");
            // The names of the cut run would have the next fail in the script.
            let _ = std::fs::remove_file(&inside.caddyfile);
            let again = inside.host(&w, "exit 0");
            if forward {
                run_on(&again, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
                let ran = again.ran();
                let wakes = position(&ran, "rm -f -- /run/systemd/system/industry-interface");
                let at = |l: &str| ran.iter().rposition(|r| r.contains(l)).unwrap();
                let read = at("exec workshop: systemctl daemon-reload");
                let runs = at("try-restart industry-interface.service");
                let order = [wakes, read, runs, at(RESTART)];
                assert!(order.is_sorted(), "{what}: {order:?} {ran:#?}");
            } else {
                run_off(&again, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
                inside.is_whole(&what);
                position(&again.ran(), RESTART);
            }
        }
    }
}

/// `industry doctor` asks for the file by which people wait.
#[test]
fn whether_people_wait_is_known_by_the_drop_in() {
    for (code, waits) in [(0, true), (1, false)] {
        let f = fake();
        f.running(Service::Workshop);
        f.answer(&["test -e"], code, "");
        assert_eq!(people_wait(&f), waits);
        let about = format!("test -e /run/systemd/system/{WAITS_FILE}");
        let asked = f.asked();
        assert!(asked[0].contains(&about), "{asked:#?}");
    }
    // No container, nobody waits.
    assert!(!people_wait(&fake()));
}

/// What a run that ended while people wait leaves for a boot, which forgets
/// `/run`: nothing asks for the people's socket, and the workshop is handed
/// none, so it answers people itself.
#[test]
fn a_boot_while_people_wait_leaves_the_workshop_no_socket() {
    let all = all_and_parts().remove(0);
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let w = full_world();
    let inside = Inside::new(&w, &all);
    inside.held.set(true);
    let f = inside.host(&w, "exit 0");
    f.fail(CADDY);
    assert!(run_off(&f, &w).is_err());
    assert!(inside.at("industry-interface.socket").exists());
    for gone in [
        "industry-workshop.service.d/interface.conf",
        "industry-workshop-ui.socket",
        QUEUE,
        "industry-workshop-annex.socket",
    ] {
        assert!(!inside.at(gone).exists(), "{gone}");
    }
    let unit = |name: &str| units_here().into_iter().find(|(n, _)| n == name).unwrap().1;
    for name in ["industry-interface.socket", "industry-interface.service"] {
        assert!(!unit(name).contains("[Install]"), "{name}");
    }
}

/// A question whether anything of the program is there that nobody answers
/// writes no names.
#[test]
fn a_question_without_an_answer_writes_no_names() {
    let w = full_world();
    let inside = Inside::new(&w, &[PROGRAM]);
    let f = inside.host(&w, "exit 0");
    f.port().fail(
        provision::Op::Exec,
        provision::Times::Always,
        Fault::Unreachable(Said::new("no answer")),
    );
    assert!(run_off(&f, &w).is_err());
    assert!(!inside.caddyfile.exists());
}

/// A host that cannot tell whether the container is there writes no names.
#[test]
fn a_container_that_cannot_be_told_stops_the_run_before_the_names() {
    let w = full_world();
    let inside = Inside::new(&w, &[PROGRAM]);
    let f = inside.host(&w, "exit 0");
    let lost = Fault::Unreachable(Said::new("no answer"));
    f.port()
        .exists_as(&Target::Service(Service::Workshop), Err(lost));
    let Err(Stop::Failed(e)) = run_off(&f, &w) else {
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
    let w = full_world();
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

/// The settings of `w` with a sender, and the gateway at `listen`.
pub(crate) fn with_a_sender(w: &World, listen: Option<&str>) {
    let toml = w.repo.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[workshop.senders.work-session]\nfactories = [\"acme-web\"]\n");
    if let Some(listen) = listen {
        // The gateway's own listener and its adapter's.
        text = text.replace("listen = \"192.0.2.1:", &format!("listen = \"{listen}:"));
    }
    std::fs::write(&toml, text).unwrap();
    let secrets = w.secrets.join("industry.env");
    let text = std::fs::read_to_string(&secrets).unwrap()
        + "INDUSTRY_WORKSHOP_SENDER_WORK_SESSION=sender-key-0123456789abcdef\n";
    std::fs::write(&secrets, text).unwrap();
}

/// Settings by which nobody would reach a sender stop the run before its first
/// step, as `industry settings check` refuses them, where the program has the
/// people's address and only there.
#[test]
fn a_sender_that_nobody_would_reach_stops_before_any_step() {
    let w = full_world();
    with_a_sender(&w, Some("0.0.0.0"));
    let f = first(&w);
    let Err(Stop::Settings(e)) = run_on(&f, &w) else {
        panic!("it went on")
    };
    assert!(
        e.contains("nobody would reach workshop sender \"work-session\""),
        "{e}"
    );
    assert!(f.ran().is_empty(), "{:#?}", f.ran());
    run_off(&first(&w), &w).expect("the workshop answers them at the people's address");
}

/// On a host whose proxy is not industry's, the run says what that proxy has
/// to send where; with industry's names, or with nobody to come, it does not.
#[test]
fn a_proxy_of_somebody_s_own_is_told_the_port() {
    let told = |said: &[String]| said.iter().any(|l| l.contains("Have your own proxy send"));
    let w = full_world();
    assert!(!told(&run_on(&first(&w), &w).unwrap()));
    let w = full_world();
    with_a_sender(&w, None);
    let said = run_on(&first(&w), &w).unwrap();
    assert!(told(&said), "{said:#?}");
    assert!(said.iter().any(|l| l.contains("port 811 ")), "{said:#?}");
    let under = "messages and what is under it";
    assert!(said.iter().any(|l| l.contains(under)), "{said:#?}");
    let inside = Inside::new(&w, &[]);
    let said = run_on(&inside.host(&w, "exit 0"), &w).unwrap();
    assert!(!told(&said), "{said:#?}");
}

/// A host without the program is told so before the first step.
#[test]
fn a_missing_program_stops_before_any_step() {
    let w = full_world();
    std::fs::remove_file(w.l.bin().join(PROGRAM)).unwrap();
    let f = first(&w);
    let Err(Stop::Failed(e)) = run_on(&f, &w) else {
        panic!("it went on")
    };
    assert!(e.contains(PROGRAM), "{e}");
    assert!(f.ran().is_empty());
}

/// Where the workshop has the people's address, a run goes to its end on a host
/// without the program.
#[test]
fn where_it_is_off_the_host_needs_no_program() {
    let w = full_world();
    std::fs::remove_file(w.l.bin().join(PROGRAM)).unwrap();
    let f = first(&w);
    run_off(&f, &w).expect("it asked for the program");
    let ran = f.ran();
    assert!(ran.iter().any(|l| l.contains(RESTART)), "{ran:#?}");
    assert!(!w.l.bin().join(PROGRAM).exists());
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
    let units = units_here();
    for (name, socket, group) in [
        ("industry-workshop-ui.socket", "ui", PROGRAM_USER),
        (QUEUE, "mill-96de3724", "mill-96de3724"),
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
            "Backlog=4096",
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
        "Sockets=industry-workshop-ui.socket industry-workshop-annex.socket",
    );
    has(&units, MILLS, &format!("Sockets={QUEUE}"));
    let factories = "Environment=\"INDUSTRY_WORKSHOP_MILLS=acme-web\"";
    has(&units, MILLS, factories);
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
            name == hands_over || name == MILLS || !lines().any(|l| l.starts_with("Sockets=")),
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
    let units = units_here();
    let names: Vec<&str> = units.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "industry-workshop.service.d/interface.conf",
            "industry-interface.socket",
            "industry-workshop-ui.socket",
            "industry-workshop-annex.socket",
            "industry-interface.service",
            "industry-interface.service.d/zzzz-interface.conf",
            MILLS,
            QUEUE,
        ]
    );
    assert_eq!(
        unit_lines(&units[1].1),
        [
            "[Unit]",
            "Description=industry-interface: the people's address",
            "[Socket]",
            "ListenStream=0.0.0.0:8490",
            "FileDescriptorName=people",
            "Service=industry-interface.service",
            "FreeBind=yes",
            "Accept=no",
            "Backlog=4096",
        ]
    );
    assert_eq!(
        unit_lines(&units[3].1),
        [
            "[Unit]",
            "Description=industry-workshop: the port of the annexes and the senders",
            "PartOf=industry-workshop.service",
            "[Socket]",
            "ExecStartPre=/usr/bin/grep -qx 1024 /proc/sys/net/ipv4/ip_unprivileged_port_start",
            "ListenStream=0.0.0.0:811",
            "FileDescriptorName=annex",
            "Service=industry-workshop.service",
            "Accept=no",
            "Backlog=4096",
        ]
    );
    assert_eq!(
        unit_lines(&units[0].1),
        [
            "[Unit]",
            "Wants=industry-interface.service",
            "Requires=industry-interface.socket",
            "After=industry-interface.socket",
            "[Service]",
            "Sockets=industry-workshop-ui.socket industry-workshop-annex.socket",
            "LimitNOFILE=4096",
        ]
    );
    assert_eq!(
        unit_lines(&units[4].1),
        [
            "[Unit]",
            "Description=industry-interface: the pages people meet",
            "PartOf=industry-workshop.service",
            "After=industry-workshop.service",
            "StartLimitIntervalSec=0",
            "[Service]",
            "User=interface",
            "Group=interface",
            "ExecStart=/usr/local/bin/industry-interface",
            "Restart=always",
            "RestartSec=5",
            "UMask=0077",
            "LimitCORE=0",
            "LimitNOFILE=4096",
            "ProtectSystem=strict",
            "ProtectHome=yes",
            "InaccessiblePaths=-/etc/industry -/var/lib/industry -/var/lib/industry-read \
             -/var/lib/industry-workshop -/var/lib/industry-workshop-keys -/var/lib/industry-workshop-agent \
             -/var/lib/industry-mills -/var/lib/industry-workshop-relay",
            "InaccessiblePaths=-/run/systemd/resolve -/run/dbus",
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
            "PrivateNetwork=yes",
            "RestrictAddressFamilies=AF_UNIX",
        ]
    );
    assert_eq!(
        unit_lines(&units[6].1),
        [
            "[Service]",
            &format!("Sockets={QUEUE}"),
            "Environment=\"INDUSTRY_WORKSHOP_MILLS=acme-web\"",
        ]
    );
    assert_eq!(
        unit_lines(&units[5].1),
        [
            "[Service]",
            "NoNewPrivileges=yes",
            "ProtectProc=invisible",
            "ProtectKernelTunables=yes",
            "ProtectControlGroups=yes",
            "PrivateNetwork=yes",
            "RestrictAddressFamilies=AF_UNIX",
        ]
    );
}

/// A folder of stand-ins for commands, each a shell script, and the PATH
/// that finds them first.
pub(crate) fn stand_ins(dir: &Path, scripts: &[(&str, String)]) -> String {
    std::fs::create_dir_all(dir).unwrap();
    for (name, text) in scripts {
        testing::write_exe(&dir.join(name), &format!("#!/bin/sh\n{text}\n"));
    }
    format!("{}:/usr/bin:/bin", dir.display())
}

/// A stand-in for `runuser`: it runs what stands behind the first `--`.
pub(crate) const RUNS_THE_REST: &str = "while [ \"$1\" != -- ]; do shift; done; shift; exec \"$@\"";

/// `line` run as a person pastes it into a shell, with the stand-ins of `path`.
pub(crate) fn pasted(line: &str, path: &str) -> std::process::Output {
    std::process::Command::new("/bin/sh")
        .args(["-c", line])
        .env("PATH", path)
        .output()
        .unwrap()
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
/// command is asked, so the workshop runs on. A `create` that leaves the address
/// with the workshop takes the switch's files alone, and the way back to an
/// earlier release the queue's as well.
#[test]
fn taking_it_away_leaves_nothing_and_stops_nothing_where_nothing_is() {
    takes_away(&switch_down_sh(), &switch_files(), "");
    let all: Vec<String> = units_here().into_iter().map(|(name, _)| name).collect();
    let mill = format!("stop {QUEUE} 9\n");
    takes_away(&program_down_sh(), &all, &mill);
}

/// The script `down` takes the files `goes` away, and stops the queue's socket
/// with the words `mill`.
fn takes_away(down: &str, goes: &[String], mill: &str) {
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
            .args(["-c", down, "take-down"])
            .arg("-units")
            .args([
                &program,
                &mark,
                &dir.path().join("run"),
                &dir.path().join("homes"),
            ])
            .current_dir(dir.path())
            .env("PATH", &path)
            .status()
            .unwrap();
        assert!(did.success());
        let after = calls();
        // The question of `create` says beforehand whether there is anything
        // for it to do. The way back asks nothing.
        if mill.is_empty() {
            assert_eq!(out.success(), before == after, "{after}");
        }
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

    for name in goes {
        write(name, "");
    }
    std::fs::write(&program, "").unwrap();
    // The way back ends the factories' sessions too, once no socket starts one.
    let sessions = match mill.is_empty() {
        true => "",
        false => "stop industry-agent-*@*.service 9\n",
    };
    assert_eq!(
        take_away(),
        format!(
            "stop industry-interface.socket 9\nstop industry-interface.service 9\n\
             stop industry-workshop.service 9\nstop industry-workshop-ui.socket 9\n{mill}\
             stop industry-workshop-annex.socket 9\n{sessions}--quiet daemon-reload 1\n"
        )
        .replace(" 9\n", &format!(" {}\n", goes.len() + 1))
    );
    assert!(!mark.exists());
    let left: Vec<_> = std::fs::read_dir(&units)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["industry-workshop.service"]);
    assert!(!program.exists());

    // Each file alone is enough to have it taken away.
    for name in goes {
        std::fs::remove_file(&log).unwrap();
        write(name, "");
        assert!(
            take_away().contains("stop industry-workshop.service 2\n"),
            "{name}"
        );
        assert!(!units.join(name).exists(), "{name}");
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

/// The limit of the ports that are root's: written, set and read back, and
/// refused where the kernel says anything else.
#[test]
fn a_limit_that_is_not_1024_is_set_or_refused() {
    const LINE: &str = "net.ipv4.ip_unprivileged_port_start = 1024";
    let dir = testing::TestDir::new("program-limit");
    for (i, (kernel, file, sets, stands, ends)) in [
        (Some("1024"), Some(LINE), true, true, true),
        (Some("1024"), None, true, false, true),
        (
            Some("1024"),
            Some("net.ipv4.ip_unprivileged_port_start = 0"),
            true,
            false,
            true,
        ),
        (Some("0"), Some(LINE), true, false, true),
        (Some("0"), Some(LINE), false, false, false),
        (Some("80"), None, false, false, false),
        (Some("10240"), Some(LINE), false, false, false),
        (None, Some(LINE), false, false, false),
    ]
    .into_iter()
    .enumerate()
    {
        let at = dir.path().join(i.to_string());
        std::fs::create_dir_all(&at).unwrap();
        let (conf, says, tool) = (
            at.join("sysctl.d/x.conf"),
            at.join("kernel"),
            at.join("tool"),
        );
        if let Some(kernel) = kernel {
            std::fs::write(&says, format!("{kernel}\n")).unwrap();
        }
        if let Some(file) = file {
            std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
            std::fs::write(&conf, format!("{file}\n")).unwrap();
        }
        // systemd's tool: it has the kernel take what the file says, or not.
        let set = format!("cut -d' ' -f3 \"$1\" >'{}'", says.display());
        let does = if sets { set.as_str() } else { "exit 1" };
        testing::write_exe(&tool, &format!("#!/bin/sh\n{does}\n"));
        let sh = |script: &str, name: &str| {
            std::process::Command::new("/bin/sh")
                .args(["-c", script, name])
                .args([&conf, &says])
                .arg(LINE)
                .arg(&tool)
                .output()
                .unwrap()
        };
        assert_eq!(
            sh(LIMIT_STANDS_SH, "stands").status.success(),
            stands,
            "{i}"
        );
        let out = sh(SET_LIMIT_SH, "set");
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), ends, "{i}: {said}");
        assert_eq!(said.contains("does not open"), !ends, "{i}: {said}");
        assert_eq!(std::fs::read_to_string(&conf).unwrap(), format!("{LINE}\n"));
        assert_eq!(sh(LIMIT_STANDS_SH, "stands").status.success(), ends, "{i}");
    }
}

/// In a container that is there the limit is seen to before the names lead to
/// the port, and a run that cannot hold it writes no names and no socket. A
/// container that this run makes gets it before any socket.
#[test]
fn the_limit_comes_before_the_names_and_before_the_sockets() {
    const LIMIT: &str = "set-limit /etc/sysctl.d/zz-industry-annex.conf \
                         /proc/sys/net/ipv4/ip_unprivileged_port_start";
    let w = full_world();
    let inside = Inside::new(&w, &[]);
    let f = inside.host(&w, "exit 0");
    f.answer(&["limit-stands"], 1, "");
    run_on(&f, &w).unwrap();
    let ran = f.ran();
    assert!(position(&ran, LIMIT) < position(&ran, CADDY), "{ran:#?}");

    let w = full_world();
    let inside = Inside::new(&w, &[]);
    let f = inside.host(&w, "exit 0");
    f.answer(&["limit-stands"], 1, "");
    f.fail("set-limit");
    assert!(matches!(run_on(&f, &w), Err(Stop::Failed(_))));
    assert!(!inside.caddyfile.exists());
    let ran = f.ran();
    assert!(!ran.iter().any(|l| l.contains(".socket")), "{ran:#?}");

    let w = full_world();
    let f = first(&w);
    f.answer(&["limit-stands"], 1, "");
    run_on(&f, &w).unwrap();
    let ran = f.ran();
    let socket = "put workshop:/etc/systemd/system/industry-workshop-annex.socket";
    assert!(position(&ran, LIMIT) < position(&ran, socket), "{ran:#?}");
}

/// The people's address, run on real files: held where the units keep it, and
/// let go where they give another, the socket before the program.
#[test]
fn an_address_of_before_is_let_go_and_one_that_stays_is_not() {
    let dir = testing::TestDir::new("program-let-go");
    let log = dir.path().join("calls");
    let path = stand_ins(
        &dir.path().join("bin"),
        &[("systemctl", format!("echo \"$*\" >>'{}'", log.display()))],
    );
    let stops = "stop industry-interface.socket\nstop industry-interface.service\n";
    for (before, now, calls) in [
        (None, "0.0.0.0:8490", ""),
        (Some("0.0.0.0:8490"), "0.0.0.0:8490", ""),
        (Some("0.0.0.0:8490"), "0.0.0.0:849", stops),
        (Some("0.0.0.0:8490"), "0.0.0.0:18490", stops),
        (Some("0.0.0.0:8490"), "[::]:8490", stops),
    ] {
        let units = dir.path().join("units");
        let _ = std::fs::remove_dir_all(&units);
        let _ = std::fs::remove_file(&log);
        std::fs::create_dir_all(&units).unwrap();
        if let Some(before) = before {
            let (name, text) = &program_units(before.parse().unwrap(), &[])[1];
            std::fs::write(units.join(name), text).unwrap();
        }
        let did = std::process::Command::new("/bin/sh")
            .args(["-c", LET_GO_SH, "let-go"])
            .arg(&units)
            .arg(now)
            .env("PATH", &path)
            .status()
            .unwrap();
        assert!(did.success(), "{before:?} {now}");
        let did = std::fs::read_to_string(&log).unwrap_or_default();
        assert_eq!(did, calls, "{before:?} {now}");
    }
}

/// A program that does not answer: the script says what systemd has of it, in
/// one line and first, since a host keeps the first line alone. Neither curl's
/// words nor the program's are in it. Between two starts it is not taken for well.
#[test]
fn a_program_that_does_not_answer_is_said_with_its_reason() {
    let dir = testing::TestDir::new("program-answers");
    let systemctl = "[ \"$*\" = 'show -p ActiveState -p SubState -p ExecMainStatus \
                     industry-interface.service' ] || exit 9; \
                     printf 'ActiveState=activating\\nSubState=auto-restart\\nExecMainStatus=78\\n'";
    for (i, (curl, says)) in [
        ("exit 0", ""),
        (
            "echo 'curl: (28) no time' >&2; exit 28",
            "the Interface's program does not answer. systemd: ActiveState=activating \
             SubState=auto-restart ExecMainStatus=78\n",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let path = stand_ins(
            &dir.path().join(i.to_string()),
            &[
                ("curl", curl.to_owned()),
                ("systemctl", systemctl.to_owned()),
                (
                    "journalctl",
                    "echo 'a word of its own' | tee /dev/stderr".to_owned(),
                ),
            ],
        );
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", ANSWERS_SH, "answers", "http://127.0.0.1:8490/health"])
            .env("PATH", path)
            .output()
            .unwrap();
        assert_eq!(out.status.success(), says.is_empty(), "{i}");
        assert_eq!(String::from_utf8_lossy(&out.stderr), says, "{i}");
    }
}

/// What a program wrote stands on root's terminal as one line in quotes, with
/// nothing that steers the terminal, hides or turns the text round, and cut.
#[test]
fn a_program_s_words_are_shown_as_one_plain_line() {
    let long = "x".repeat(500);
    let cut = format!("\"{}\u{2026}\"", "x".repeat(200));
    let just = "\u{e9}".repeat(200);
    let whole = format!("\"{just}\"");
    for (entry, shown) in [
        (
            "no socket called people\n",
            Some("\"no socket called people\""),
        ),
        ("one\nthe check passed\n", Some("\"one\"")),
        ("\n \nsecond", Some("\"second\"")),
        ("one\rthe check passed", Some("\"onethe check passed\"")),
        (
            "a \u{1b}[31mred\u{1b}[0m word",
            Some("\"a [31mred[0m word\""),
        ),
        ("a \u{9b}31mred", Some("\"a 31mred\"")),
        ("a\u{202e}b\u{2028}c\u{200b}d\u{7f}\0", Some("\"abcd\"")),
        ("a\" (all is well) \"", Some("\"a' (all is well) '\"")),
        (long.as_str(), Some(cut.as_str())),
        (just.as_str(), Some(whole.as_str())),
        ("", None),
        ("\n", None),
        ("\u{1b}\u{9b}\n \u{200b}", None),
    ] {
        assert_eq!(quoted(entry.as_bytes()).as_deref(), shown, "{entry:?}");
    }
    // Bytes that are no text do not reach the terminal as they are.
    assert_eq!(quoted(b"a\x9b31mb").as_deref(), Some("\"a\u{fffd}31mb\""));
}

/// An entry is read as far as it is shown, and no further, however long.
#[test]
fn the_last_entry_is_read_in_bounds() {
    let dir = testing::TestDir::new("last-entry");
    let journal = "[ \"$*\" = '-q --no-pager -o cat -n 1 \
                   _SYSTEMD_UNIT=industry-interface.service' ] || exit 9; \
                   head -c 100000 /dev/zero | tr '\\0' x";
    let path = stand_ins(dir.path(), &[("journalctl", journal.to_owned())]);
    let out = std::process::Command::new("/bin/sh")
        .args(["-c", LAST_ENTRY_SH, "last-entry"])
        .env("PATH", path)
        .output()
        .unwrap();
    assert_eq!(out.stdout, "x".repeat(4096).as_bytes());
}

/// `create` ends with the program's last line, cleaned, where the program did
/// not answer, and with none of it where something else failed.
#[test]
fn create_quotes_the_program_that_does_not_answer() {
    let why = "the Interface's program does not answer. systemd: ActiveState=activating";
    for (what, said, quotes) in [
        ("answers http://127.0.0.1:8490/health", why, true),
        (
            "restart industry-workshop.service",
            "it does not start",
            false,
        ),
    ] {
        let w = full_world();
        let f = first(&w);
        f.port().guest({
            let what = what.to_owned();
            move |_, run, _, _| {
                let line = run.cmd.args().join(" ");
                if line.starts_with("list-units")
                    && line.ends_with(" industry-workshop-annex.socket")
                {
                    return Some(Ran {
                        ended: Ended::Exit(0),
                        stdout: b"industry-workshop-annex.socket loaded failed failed x\n".to_vec(),
                        said: String::new(),
                    });
                }
                if line.ends_with("last-entry") {
                    return Some(Ran {
                        ended: Ended::Exit(0),
                        stdout: b"bad \x1b[2Jpair\nthe check passed\n".to_vec(),
                        said: String::new(),
                    });
                }
                line.ends_with(&what).then(|| Ran {
                    ended: Ended::Exit(1),
                    stdout: Vec::new(),
                    said: said.to_owned(),
                })
            }
        });
        let Err(Stop::Failed(e)) = run_on(&f, &w) else {
            panic!("{what}: it went on")
        };
        assert!(e.contains(said), "{e}");
        assert_eq!(
            e.contains("; its last line: \"bad [2Jpair\""),
            quotes,
            "{e}"
        );
        let socket = "; systemd could not open industry-workshop-annex.socket (its log: \
                      journalctl -u industry-workshop-annex.socket)";
        assert_eq!(e.contains(socket), quotes, "{e}");
        assert_eq!(e.matches("could not open").count(), usize::from(quotes));
        assert!(
            !e.contains('\u{1b}') && !e.contains("the check passed"),
            "{e:?}"
        );
    }
}

/// `industry doctor` is told who does not answer people: the workshop that does
/// not run, whoever has the address and whatever files are there, with what
/// starts it, or the program, asked only where the workshop is handed sockets.
#[test]
fn who_does_not_answer_people_is_named_for_doctor() {
    use NobodyAnswers::{CreateStarts, SystemdStarts};
    use ServedBy::{Program, Workshop};
    let words = "the Interface's program does not answer. systemd: ActiveState=activating";
    let named = || {
        let last = "its last line: \"[1mno socket\" (its log: journalctl -u industry-interface, \
                    in the workshop's container)";
        Some(NobodyAnswers::Program(format!("{words}; {last}")))
    };
    // Who has the address; exit codes: the workshop runs, its applied mark,
    // the drop-in that hands it its sockets, the program answers. Last,
    // how many questions: where none says it, one more whether the container is down.
    for (by, runs, applied, handed, answers, says, asked) in [
        (Program, 0, 0, 0, 0, None, 4),
        (Program, 0, 0, 0, 1, named(), 4),
        (Program, 0, 0, 1, 1, None, 3),
        (Program, 3, 0, 0, 1, Some(CreateStarts), 2),
        (Program, 3, 1, 1, 1, Some(CreateStarts), 2),
        (Workshop, 0, 0, 1, 1, None, 3),
        (Workshop, 3, 0, 1, 1, Some(SystemdStarts), 2),
        (Workshop, 3, 1, 1, 1, Some(CreateStarts), 2),
    ] {
        let f = fake();
        f.running(Service::Workshop);
        let handed_over = "test -e /etc/systemd/system/industry-workshop.service.d/interface.conf";
        f.answer(&[handed_over], handed, "");
        f.answer(&["test -e /var/lib/industry-workshop.applied"], applied, "");
        f.answer(&["is-active --quiet industry-workshop.service"], runs, "");
        let asks = ["-c", AILS_SH, "ails", "http://127.0.0.1:8490/health"];
        f.port().answer(
            &Target::Service(Service::Workshop),
            &provision::Who::Root,
            &provision::GuestCommand::new("sh", &asks).unwrap(),
            &[Ran {
                ended: Ended::Exit(answers),
                stdout: Vec::new(),
                said: format!("{words}\n"),
            }],
        );
        f.answer(&["last-entry"], 0, "\u{1b}[1mno socket\nthe check passed\n");
        let what = format!("{by:?} {runs} {applied} {handed} {answers}");
        assert_eq!(nobody_answers(&f, by, 8490), says, "{what}");
        assert_eq!(f.asked().len(), asked, "{what}: {:#?}", f.asked());
    }
    // No container: `create` makes it.
    assert_eq!(nobody_answers(&fake(), Program, 8490), Some(CreateStarts));
}

/// A state that does not read is no word that the container is down, and neither
/// is a command in it that gets no answer: only one that is refused, since the
/// container is not running or not there, is.
#[test]
fn a_container_that_nobody_can_tell_of_is_not_said_to_be_down() {
    use provision::{Fault, Op, Said, Times, odd, times_out};
    let running = || {
        let f = fake();
        f.running(Service::Workshop);
        f
    };
    let says = |f: &Fake| {
        let w = full_world();
        caddy_leads_to_the_port(&w);
        let down = workshop::container_is_down(f);
        let unheard = workshop::annexes_unheard(f, &w.l);
        (nobody_answers(f, ServedBy::Program, 8490), down, unheard)
    };
    let nothing = (None, false, false);
    for state in [odd(Op::State, "Error"), times_out(Op::State)] {
        let f = running();
        f.port().fail(Op::State, Times::Always, state);
        assert_eq!(says(&f), nothing, "the state alone");
        let lost = Fault::Unreachable(Said::new("the machine host: not found"));
        for exec in [times_out(Op::Exec), lost] {
            let what = format!("{exec:?}");
            f.port().fail(Op::Exec, Times::Always, exec);
            assert_eq!(says(&f), nothing, "{what}");
        }
        // The same state, and a refusal.
        let f = fake();
        f.there(Service::Workshop, Presence::Stopped);
        f.port()
            .fail(Op::State, Times::Always, odd(Op::State, "Error"));
        let down = (Some(NobodyAnswers::CreateStarts), true, true);
        assert_eq!(says(&f), down);
    }
}

/// Caddy's file of a run that gave the annexes their port.
fn caddy_leads_to_the_port(w: &World) {
    let at = w.l.root.join("etc/caddy/Caddyfile");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let names = "reverse_proxy {\n name workshop.incus\n port 811\n}\n";
    std::fs::write(at, names).unwrap();
}

/// What doctor names for a workshop that does not run starts it: `create`
/// where the program has the address, and wherever a run ended on the way. Where
/// the workshop has the address and all is applied, `create` leaves it as it
/// is, and doctor names systemd's own command.
#[test]
fn what_doctor_names_starts_the_workshop() {
    let down = "systemctl is-active --quiet industry-workshop.service";
    for on in [true, false] {
        let by = if on {
            ServedBy::Program
        } else {
            ServedBy::Workshop
        };
        let w = full_world();
        let go = |f: &Fake| if on { run_on(f, &w) } else { run_off(f, &w) };
        let f = first(&w);
        go(&f).unwrap();
        let applied = f.input_of(APPLIED).expect("the mark");
        written_on_the_host(&f, &w);
        for (marked, runs) in [(true, 3), (true, 0), (false, 3)] {
            let what = format!("on {on}, marked {marked}, {runs}");
            let f = after(&w, if marked { &applied } else { "" });
            f.answer(
                &["test -e /var/lib/industry-workshop.applied"],
                i32::from(!marked),
                "",
            );
            f.answer(
                &["test -e /etc/systemd/system/industry-workshop.service.d"],
                1,
                "",
            );
            f.answer(&[down], runs, "");
            let named = nobody_answers(&f, by, 8490);
            go(&f).unwrap();
            let started = f.ran().iter().any(|l| l.contains(RESTART));
            assert_eq!(
                started,
                named == Some(NobodyAnswers::CreateStarts),
                "{what}"
            );
            assert_eq!(named.is_some(), runs != 0, "{what}");
        }
    }
}

/// A container that is stopped is named the same, and `create` starts it, whoever
/// has the people's address.
#[test]
fn a_stopped_container_is_named_and_create_starts_it() {
    for on in [true, false] {
        let by = if on {
            ServedBy::Program
        } else {
            ServedBy::Workshop
        };
        let w = full_world();
        let f = first(&w);
        f.there(Service::Workshop, Presence::Stopped);
        assert_eq!(
            nobody_answers(&f, by, 8490),
            Some(NobodyAnswers::CreateStarts),
            "on {on}"
        );
        if on { run_on(&f, &w) } else { run_off(&f, &w) }.unwrap();
        position(&f.ran(), "start workshop");
        let now = f.port().presence(&Target::Service(Service::Workshop));
        assert_eq!(now, Presence::Running, "on {on}");
    }
}

/// Where Caddy sends the annexes to their port already and the container is
/// stopped or not there, a run says once, before it brings the container up,
/// what gets no answer until the workshop runs. With names it could say so again
/// before it writes them.
#[test]
fn a_run_over_a_container_that_is_down_says_what_gets_no_answer() {
    for (there, names) in [(true, false), (false, false), (true, true), (false, true)] {
        let (w, f) = if names {
            older_names()
        } else {
            let w = full_world();
            let f = first(&w);
            (w, f)
        };
        caddy_leads_to_the_port(&w);
        // The workshop of before runs again as soon as its container does.
        f.answer(&["is-active --quiet industry-workshop.service"], 0, "");
        if there {
            f.there(Service::Workshop, Presence::Stopped);
        }
        let said = run_on(&f, &w).unwrap();
        let notice = "Caddy changes before the workshop does: until the workshop has started again";
        let times = said.iter().filter(|l| l.starts_with(notice)).count();
        assert_eq!(times, 1, "there {there}, names {names}: {said:#?}");
        let at = |words: &str| said.iter().position(|l| l.contains(words));
        assert!(at(notice) < at("start it"), "there {there}: {said:#?}");
    }
}

/// A container that stops on the way of a run, after the workshop was stopped,
/// cannot say that the workshop does not run: the run says it all the same.
#[test]
fn a_run_whose_container_stops_says_that_the_workshop_is_stopped() {
    let w = full_world();
    let inside = Inside::new(&w, &[PROGRAM]);
    let f = std::rc::Rc::new(inside.host(&w, "exit 0"));
    let of = std::rc::Rc::downgrade(&f);
    f.host_runs(move |line| {
        if line.contains(CADDY) {
            of.upgrade()?.there(Service::Workshop, Presence::Stopped);
        }
        None
    });
    let Err(Stop::Failed(e)) = run_off(&f, &w) else {
        panic!("it went on")
    };
    let stopped = "\nthe workshop is stopped until a run of industry workshop create goes through";
    assert!(e.ends_with(stopped), "{e}");
}

/// A program that does not run is not asked, as a request would start it.
#[test]
fn doctors_question_starts_no_program() {
    let dir = testing::TestDir::new("program-ails");
    for (i, (active, curl, ok)) in [
        ("exit 0", "exit 0", true),
        ("exit 0", "exit 28", false),
        ("exit 3", "exit 0", false),
    ]
    .into_iter()
    .enumerate()
    {
        let called = dir.path().join(format!("called-{i}"));
        let path = stand_ins(
            &dir.path().join(i.to_string()),
            &[
                ("curl", format!(": >'{}'; {curl}", called.display())),
                (
                    "systemctl",
                    format!("case \"$1\" in is-active) {active};; esac; echo ActiveState=x"),
                ),
                ("journalctl", "echo a line".to_owned()),
            ],
        );
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", AILS_SH, "ails", "http://127.0.0.1:8490/health"])
            .env("PATH", path)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.success(), ok, "{i}: {said}");
        assert_eq!(said.ends_with("systemd: ActiveState=x\n"), !ok, "{said}");
        assert_eq!(called.exists(), active == "exit 0", "{i}");
    }
}

/// Where the program has the address too, a run that fails with the workshop
/// stopped says so, and one that fails before or after does not.
#[test]
fn a_run_on_that_fails_says_when_the_workshop_is_stopped() {
    let stopped = "\nthe workshop is stopped until a run of industry workshop create goes through";
    let active = "systemctl is-active --quiet industry-workshop.service";
    for (fails, down, says) in [
        ("systemctl start industry-interface.socket", 3, true),
        (RESTART, 3, true),
        ("answers http://127.0.0.1:8490/health", 0, false),
        ("apart interface", 3, false),
    ] {
        let w = full_world();
        let f = first(&w);
        f.fail(fails);
        f.answer(&[active], down, "");
        let Err(Stop::Failed(e)) = run_on(&f, &w) else {
            panic!("{fails}: it went on")
        };
        assert_eq!(e.ends_with(stopped), says, "{fails}: {e}");
    }
}

/// The units a unit file names, but for what is no unit of industry's.
fn names_units(text: &str) -> Vec<String> {
    let keys = ["Requires", "Wants", "PartOf", "After", "Service", "Sockets"];
    unit_lines(text)
        .into_iter()
        .filter_map(|l| l.split_once('='))
        .filter(|(key, _)| keys.contains(key))
        .flat_map(|(_, units)| units.split_whitespace().map(str::to_owned))
        .filter(|unit| unit.starts_with("industry-"))
        .collect()
}

/// The rule for a machine that starts with `there` of the program's files: no
/// file names a unit that is not there, and somebody answers people. Either
/// the workshop is handed all its sockets and the program is there, or it is
/// handed the queue's at most, and nothing holds its address: it answers by
/// itself.
fn somebody_would_answer(there: &std::collections::BTreeSet<String>, what: &str) {
    let texts = units_here();
    let of = |name: &str| texts.iter().find(|(n, _)| n == name).unwrap().1.as_str();
    let units = || there.iter().filter(|n| *n != PROGRAM);
    for name in units() {
        for unit in names_units(of(name)) {
            assert!(
                unit == "industry-workshop.service" || there.contains(&unit),
                "{what}: {name} names {unit}, which is not there: {there:?}"
            );
        }
        assert!(
            !of(name).contains("[Install]"),
            "{what}: {name} starts at a boot"
        );
    }
    let hands_over = "industry-workshop.service.d/interface.conf";
    if there.contains(hands_over) {
        assert!(there.contains(PROGRAM), "{what}: no program: {there:?}");
        assert!(there.contains(MILLS), "{what}: no queue's: {there:?}");
        return;
    }
    for name in units() {
        let pulls = |l: &&str| {
            ["Requires=", "Wants=", "Sockets="]
                .iter()
                .any(|k| l.starts_with(k))
        };
        let mut pulled = unit_lines(of(name)).into_iter().filter(pulls);
        let but = format!("Sockets={QUEUE}");
        let another = pulled.find(|l| name != MILLS || *l != but);
        assert_eq!(another, None, "{what}: {name} starts another");
    }
}

/// After a cut at every step of a run forward, on a new container and on one
/// that has it all.
#[test]
fn a_run_forward_cut_anywhere_leaves_somebody_to_answer() {
    let w = full_world();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let ran = f.ran();
    let all: std::collections::BTreeSet<String> = units_here()
        .into_iter()
        .map(|(name, _)| name)
        .chain([PROGRAM.to_owned()])
        .collect();
    for before in [std::collections::BTreeSet::new(), all.clone()] {
        let mut there = before;
        for (step, line) in ran.iter().enumerate() {
            if let Some(put) = line.strip_prefix("put workshop:/etc/systemd/system/") {
                let name = put.split(' ').next().unwrap();
                if all.contains(name) {
                    there.insert(name.to_owned());
                }
            }
            if line.ends_with(&format!("as workshop:/usr/local/bin/{PROGRAM}")) {
                there.insert(PROGRAM.to_owned());
            }
            somebody_would_answer(&there, &format!("after step {step}, {line}"));
        }
        assert_eq!(there, all);
    }
}

/// After a cut before every command of both scripts of the way back: the one
/// by which people wait, with the one that ends it behind, and the one that
/// takes all away at once, which runs before an older release's `create` too.
/// The next run of the script takes the rest.
#[test]
fn a_way_back_cut_anywhere_leaves_somebody_to_answer() {
    let all: Vec<String> = units_here().into_iter().map(|(name, _)| name).collect();
    let all: Vec<String> = all.into_iter().chain([PROGRAM.to_owned()]).collect();
    let mills = [MILLS, QUEUE];
    for (scripts, stays) in [
        (vec![program_waits_sh(), switch_down_sh()], &mills[..]),
        (vec![switch_down_sh()], &mills[..]),
        (vec![program_down_sh()], &[][..]),
    ] {
        let mut cuts = 0;
        for cut in 1.. {
            let dir = testing::TestDir::new("way-back-cut");
            let at = |name: &str| match name {
                PROGRAM => dir.path().join(PROGRAM),
                _ => dir.path().join("units").join(name),
            };
            for name in &all {
                std::fs::create_dir_all(at(name).parent().unwrap()).unwrap();
                std::fs::write(at(name), "").unwrap();
            }
            let count = dir.path().join("count");
            std::fs::write(&count, "0").unwrap();
            // Each command the shell starts counts, and the one at `cut` ends
            // the shell in place of doing its work.
            let counted = |does: &str| {
                format!(
                    "n=$(($(cat '{0}') + 1)); echo $n >'{0}'; \
                     if [ $n = {cut} ]; then kill -KILL $PPID; exit 1; fi; {does}",
                    count.display()
                )
            };
            let path = stand_ins(
                &dir.path().join("bin"),
                &[
                    ("systemctl", counted("exit 0")),
                    ("rm", counted("exec /bin/rm \"$@\"")),
                    ("rmdir", counted("exec /bin/rmdir \"$@\"")),
                    ("mkdir", counted("exec /bin/mkdir \"$@\"")),
                ],
            );
            let [units, program, mark, run_units, homes] =
                ["units", PROGRAM, "mark", "run", "homes"].map(|name| dir.path().join(name));
            let does = |script: &str| {
                std::process::Command::new("/bin/sh")
                    .args(["-c", script, "script"])
                    .args([&units, &program, &mark, &run_units, &homes])
                    .env("PATH", &path)
                    .status()
                    .unwrap()
                    .success()
            };
            let there = || {
                let left = all.iter().filter(|name| at(name).exists());
                left.cloned()
                    .collect::<std::collections::BTreeSet<String>>()
            };
            let whole = scripts.iter().all(|script| {
                let done = does(script);
                somebody_would_answer(&there(), &format!("cut {cut}"));
                done
            });
            let stays: std::collections::BTreeSet<String> =
                stays.iter().map(|&name| name.to_owned()).collect();
            if whole {
                assert_eq!(there(), stays);
                break;
            }
            cuts += 1;
            // The next run ends it, whichever way it goes.
            assert!(does(scripts.last().unwrap()), "cut {cut}");
            assert_eq!(there(), stays, "cut {cut}");
            assert!(!run_units.join(WAITS_FILE).exists(), "cut {cut}");
            assert!(does(&program_down_sh()), "cut {cut}");
            assert!(there().is_empty(), "cut {cut}: {:?}", there());
        }
        assert!(cuts >= 16, "only {cuts} cuts");
    }
}

/// `create` writes the names for who answers in its own run: with the program
/// there the annexes' port is in them, else it is not.
#[test]
fn the_names_go_by_who_answers_in_the_run() {
    for on in [true, false] {
        let w = full_world();
        with_a_sender(&w, None);
        let inside = Inside::new(&w, &[]);
        let f = inside.host(&w, "exit 0");
        let done = if on { run_on(&f, &w) } else { run_off(&f, &w) };
        done.unwrap();
        let names = std::fs::read_to_string(&inside.caddyfile).unwrap();
        assert_eq!(names.contains("port 811\n"), on, "{names}");
        assert_eq!(names.contains("handle @senders"), on, "{names}");
        // `[workshop] url` is not under this host's `example`.
        let asked = "header_up Host (?i)[.]example(:[0-9]+)?$ .";
        assert_eq!(names.contains(asked), on, "{names}");
    }
}

/// Whether the program of the tag `tag` takes the address from the unit that
/// holds it: from v2.3.0-alpha.10 on.
fn takes_the_address(tag: &str) -> bool {
    let (release, pre) = tag
        .trim_start_matches('v')
        .split_once('-')
        .unwrap_or((tag.trim_start_matches('v'), ""));
    let numbers = |of: &str| -> Vec<u32> { of.split('.').map(|n| n.parse().unwrap()).collect() };
    let release = numbers(release);
    let alpha = pre.strip_prefix("alpha.").map(|n| numbers(n)[0]);
    release > vec![2, 3, 0] || (release == [2, 3, 0] && alpha.is_none_or(|n| n >= 10))
}

/// The switch goes together with a program that takes the address from its
/// socket.
#[test]
fn the_switch_and_the_pinned_program_go_together() {
    for (tag, takes) in [
        ("v2.3.0-alpha.9", false),
        ("v2.3.0-alpha.10", true),
        ("v2.3.0-beta.1", true),
        ("v2.3.0", true),
        ("v2.2.9", false),
        ("v2.4.0-alpha.1", true),
    ] {
        assert_eq!(takes_the_address(tag), takes, "{tag}");
    }
    let manifest = include_str!("../../../../Cargo.toml");
    let pin = manifest
        .lines()
        .find(|l| l.starts_with("interface-program = "))
        .unwrap();
    let (_, tag) = pin.split_once("tag = \"").unwrap();
    let (tag, _) = tag.split_once('"').unwrap();
    assert!(
        SERVED_BY == ServedBy::Workshop || takes_the_address(tag),
        "the pinned program {tag} does not take the people's address from systemd"
    );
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
        .args(["units", PROGRAM, "mark", "run", "homes"].map(|name| dir.path().join(name)))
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
    let w = full_world();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);
    let command = workshop::program_down_command();
    let mark_goes = command.ends_with(&format!(" {APPLIED} /run/systemd/system /var/lib/tehas"))
        && command.contains("rm -f -- \"$3\"");
    let again = after(&w, if mark_goes { "" } else { &applied });
    let said = run_on(&again, &w).unwrap();
    assert!(again.ran().iter().any(|l| l.contains(RESTART)), "{said:#?}");
}

/// A run that is cut right after it made a user again has forgotten the mark
/// by then, so the next one starts the workshop, which knows the old uid.
#[test]
fn a_run_cut_after_a_user_was_made_again_leaves_no_mark() {
    let w = full_world();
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
    let w = full_world();
    let f = first(&w);
    run_on(&f, &w).unwrap();
    let applied = f.input_of(APPLIED).expect("the mark");
    written_on_the_host(&f, &w);
    std::fs::write(w.l.bin().join(PROGRAM), "another build").unwrap();
    let again = after(&w, &applied);
    run_on(&again, &w).unwrap();
    position(&again.ran(), RESTART);
}

/// The way back opens the folder of each agent's socket to all again, once no
/// session runs: an earlier release leaves one that stands as it is, and its
/// agent has another user. A link is not followed, and a `create` that leaves
/// the address with the workshop leaves the folders as they are.
#[test]
fn the_way_back_opens_the_folders_of_the_agents_sockets() {
    use std::os::unix::fs::PermissionsExt as _;
    for (script, opens) in [(program_down_sh(), true), (switch_down_sh(), false)] {
        let dir = testing::TestDir::new("agent-folders");
        let at = |name: &str| dir.path().join(name);
        for folder in ["units", "homes/a/agent", "homes/b", "homes/c", "theirs"] {
            std::fs::create_dir_all(at(folder)).unwrap();
        }
        let closed = std::fs::Permissions::from_mode(0o710);
        for folder in ["homes/a/agent", "theirs"] {
            std::fs::set_permissions(at(folder), closed.clone()).unwrap();
        }
        std::os::unix::fs::symlink(at("theirs"), at("homes/b/agent")).unwrap();
        std::fs::write(at("units").join("industry-interface.socket"), "").unwrap();
        let log = at("log");
        let says = format!(
            "echo \"$* $(stat -c %a '{}')\" >> '{}'",
            at("homes/a/agent").display(),
            log.display()
        );
        let path = stand_ins(&at("bin"), &[("systemctl", says)]);
        let out = std::process::Command::new("/bin/sh")
            .args(["-c", &script, "take-down"])
            .args(["units", PROGRAM, "mark", "run", "homes"].map(at))
            .env("PATH", &path)
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        let mode = |name: &str| std::fs::metadata(at(name)).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode("homes/a/agent"), if opens { 0o711 } else { 0o710 });
        assert_eq!(mode("theirs"), 0o710, "a link was followed");
        let told = std::fs::read_to_string(&log).unwrap();
        let ended =
            |l: &str| l.starts_with("stop industry-agent-*@*.service") && l.ends_with(" 710");
        assert_eq!(told.lines().any(ended), opens, "{told}");
    }
}

/// The way back as a person pastes it does what the upgrade's own step does,
/// beside a template's file: systemd stops nothing by a template's name.
#[test]
fn the_way_back_that_a_person_pastes_goes_through() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = testing::TestDir::new("pasted-down");
    let at = |name: &str| dir.path().join(name);
    let ours = [
        "industry-agent-96de3724.socket",
        "industry-agent-96de3724@.service",
        "industry-interface.socket",
        "industry-workshop.service.d/mills.conf",
    ];
    for name in ours {
        let unit = at("units").join(name);
        std::fs::create_dir_all(unit.parent().unwrap()).unwrap();
        std::fs::write(unit, "").unwrap();
    }
    std::fs::create_dir_all(at("homes/a/agent")).unwrap();
    let closed = std::fs::Permissions::from_mode(0o710);
    std::fs::set_permissions(at("homes/a/agent"), closed).unwrap();
    let says = format!(
        "echo \"$*\" >> '{}'; case \"$*\" in *@.service*) exit 1;; esac",
        at("log").display()
    );
    let path = stand_ins(&at("bin"), &[("systemctl", says)]);
    let mut line = workshop::program_down_command();
    for (real, here) in [
        ("/etc/systemd/system", "units"),
        ("/run/systemd/system", "run"),
        ("/usr/local/bin/industry-interface", "program"),
        (APPLIED, "mark"),
        ("/var/lib/tehas", "homes"),
    ] {
        assert!(line.contains(real), "{real}: {line}");
        line = line.replace(real, &at(here).display().to_string());
    }
    let out = pasted(&line, &path);
    let told = std::fs::read_to_string(at("log")).unwrap();
    assert!(out.status.success(), "{out:?}: {told}");
    let left: Vec<_> = ours
        .iter()
        .filter(|n| at("units").join(n).exists())
        .collect();
    assert!(left.is_empty(), "{left:?}");
    let mode = std::fs::metadata(at("homes/a/agent"))
        .unwrap()
        .permissions();
    assert_eq!(mode.mode() & 0o7777, 0o711);
    assert!(told.contains("stop industry-agent-*@*.service"), "{told}");
}

/// The guide has that command, for a way back that was cut.
#[test]
fn the_guide_has_the_way_back_that_a_person_pastes() {
    let guide = include_str!("../../../../deploy/README.md");
    let line = format!(" exec workshop -- {}", workshop::program_down_command());
    let there = guide.lines().filter(|l| l.ends_with(&line)).count();
    assert_eq!(there, 1, "{line}");
}

/// Each command of the guide that hands a script to the container's shell
/// hands it over whole, and that shell can read it.
#[test]
fn the_guides_scripts_reach_the_container_whole() {
    let guide = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/README.md"
    ))
    .unwrap()
    .replace("<id>", "96de3724");
    let dir = testing::TestDir::new("guide-scripts");
    let got = dir.path().join("got");
    let says = format!(
        "while [ \"$1\" != -c ]; do shift; done; [ $# = 2 ] && printf %s \"$2\" > '{}'",
        got.display()
    );
    let path = stand_ins(
        &dir.path().join("bin"),
        &[
            ("sh", says.clone()),
            ("bash", says.clone()),
            ("runuser", says),
        ],
    );
    let exec = " exec workshop -- ";
    let heads: Vec<_> = guide.match_indices(exec).collect();
    let mut seen = 0;
    for (from, _) in heads {
        // To the end of the line in a block, and of the quote in a sentence.
        let start = guide[..from].rfind('\n').unwrap() + 1;
        let before = guide[start..from].rsplit('`').next().unwrap();
        let end = if before.len() == from - start {
            '\n'
        } else {
            '`'
        };
        let line = guide[from + exec.len()..].split(end).next().unwrap();
        // It has a law of its own, and words after its script.
        if line == workshop::program_down_command() {
            continue;
        }
        let Some((_, script)) = line.split_once("sh -c '") else {
            continue;
        };
        let (script, rest) = script.rsplit_once('\'').unwrap_or_else(|| panic!("{line}"));
        assert_eq!(rest, "", "{line}");
        let out = pasted(line, &path);
        assert!(out.status.success(), "{line}: {out:?}");
        assert_eq!(std::fs::read_to_string(&got).unwrap(), script);
        let reads = std::process::Command::new("/bin/sh")
            .args(["-n", "-c", script])
            .status();
        assert!(reads.unwrap().success(), "{script}");
        seen += 1;
    }
    assert!(seen >= 5, "{seen}");
}

/// The guide's command that gives 2.1 the memory of 2.2, as it is pasted: each
/// file is copied by its own user, a copy that did not come whole leaves
/// nothing, and where it says so nothing is changed.
#[test]
fn the_guides_copy_of_the_memory_is_whole_or_not_there() {
    let guide = include_str!("../../../../deploy/README.md");
    let from = "/var/lib/industry-workshop-agent/memory";
    let to = "/home/millwright/.local/share/millwright";
    let command = |l: &&str| l.contains(from) && l.contains("memory.db.new");
    let line = guide.lines().find(command).expect("the command");
    let (_, line) = line.split_once(" exec workshop -- ").unwrap();
    let whole = "of 2.2, whole";
    let as_user = "echo \"$2\" >> \"$LOG\"; shift 3; exec \"$@\"";
    // Reads the half and fails, where it is asked for a file.
    let half = "[ $# = 0 ] && exec /bin/cat; head -c 4 \"$1\"; exit 1";
    for (case, says) in [
        ("good", None),
        ("no memory on 2.1", None),
        ("nobody", Some("")),
        ("half", Some("was not copied: nothing changed")),
        ("journal", Some("a write was cut")),
        ("link", Some("no plain memory.db")),
        ("again", Some("stands already")),
    ] {
        let dir = testing::TestDir::new("memory-back");
        let at = |name: &str| dir.path().join(name);
        std::fs::create_dir_all(at("from")).unwrap();
        std::fs::create_dir_all(at("to")).unwrap();
        let put = |name: &str, text: &str| std::fs::write(at(name), text).unwrap();
        put("from/memory.db", whole);
        put("to/memory.db", "of 2.1");
        put("to/memory.db-journal", "its journal");
        let runs = if case == "nobody" { "exit 0" } else { as_user };
        let mut scripts = vec![("runuser", runs.to_owned())];
        match case {
            "no memory on 2.1" | "nobody" => std::fs::remove_dir_all(at("to")).unwrap(),
            "half" => scripts.push(("cat", half.to_owned())),
            "journal" => put("from/memory.db-journal", "x"),
            "link" => {
                std::fs::rename(at("from/memory.db"), at("other")).unwrap();
                std::os::unix::fs::symlink(at("other"), at("from/memory.db")).unwrap();
            }
            "again" => put("to/memory.db.before", "kept"),
            _ => {}
        }
        let held = || {
            let there = std::fs::read_dir(at("to")).into_iter().flatten();
            let there = there.map(|e| e.unwrap().path());
            let mut all: Vec<_> = there
                .map(|p| {
                    let name = p.file_name().unwrap().to_str().unwrap().to_owned();
                    (name, std::fs::read_to_string(p).unwrap())
                })
                .collect();
            all.sort();
            all
        };
        let before = held();
        let path = stand_ins(&at("bin"), &scripts);
        let line = line
            .replace(from, &at("from").display().to_string())
            .replace(to, &at("to").display().to_string());
        let line = format!("export LOG='{}'; {line}", at("log").display());
        let out = pasted(&line, &path);
        let why = String::from_utf8_lossy(&out.stderr);
        if let Some(says) = says {
            assert!(why.contains(says), "{case}: {why}");
            assert_eq!(held(), before, "{case}: {why}");
            // With no user to run as, nothing was done: root does none of it.
            assert_eq!(at("to").exists(), case != "nobody", "{case}: {why}");
            assert_eq!(out.status.success(), case == "nobody", "{case}: {why}");
            continue;
        }
        assert!(out.status.success(), "{case}: {why}");
        let mut want = vec![("memory.db", whole)];
        if case == "good" {
            want.push(("memory.db.before", "of 2.1"));
            want.push(("memory.db.before-journal", "its journal"));
        }
        let now = held();
        let now: Vec<_> = now.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
        assert_eq!(now, want, "{case}");
        let users = std::fs::read_to_string(at("log")).unwrap();
        for user in ["workshop-agent", "millwright"] {
            assert!(users.lines().any(|l| l == user), "{user}: {users}");
        }
    }
}

/// Cut between its last two renames that command leaves the copy beside its
/// place, and the guide's next one, as it is pasted, puts it there. It never
/// writes over a memory that stands. Cut before them, the command runs again.
#[test]
fn the_guides_copy_that_was_cut_is_put_in_its_place() {
    let guide = include_str!("../../../../deploy/README.md");
    let from = "/var/lib/industry-workshop-agent/memory";
    let to = "/home/millwright/.local/share/millwright";
    let dir = testing::TestDir::new("memory-back-cut");
    let at = |name: &str| dir.path().join(name);
    std::fs::create_dir_all(at("from")).unwrap();
    std::fs::create_dir_all(at("to")).unwrap();
    std::fs::write(at("from/memory.db"), "of 2.2, whole").unwrap();
    std::fs::write(at("to/memory.db"), "of 2.1").unwrap();
    let mut lines = guide.lines().filter(|l| l.contains("memory.db.new"));
    let mut next = || {
        let line = lines.find(|l| l.starts_with("sudo ")).expect("a command");
        let (_, line) = line.split_once(" exec workshop -- ").unwrap();
        line.replace(from, &at("from").display().to_string())
            .replace(to, &at("to").display().to_string())
    };
    let (copies, puts) = (next(), next());
    let runs = ("runuser", RUNS_THE_REST.to_owned());
    let cut = "case \"$*\" in *memory.db.new*) exit 1;; esac; exec /bin/mv \"$@\"";
    let path = stand_ins(&at("cut"), &[runs.clone(), ("mv", cut.to_owned())]);
    assert!(!pasted(&copies, &path).status.success());
    let read = |name: &str| std::fs::read_to_string(at("to").join(name)).ok();
    let kept = Some("of 2.1".to_owned());
    assert_eq!((read("memory.db"), read("memory.db.before")), (None, kept));

    let path = stand_ins(&at("bin"), &[runs]);
    let whole = Some("of 2.2, whole".to_owned());
    assert!(pasted(&puts, &path).status.success());
    assert_eq!(
        (read("memory.db"), read("memory.db.new")),
        (whole.clone(), None)
    );
    std::fs::write(at("to/memory.db.new"), "another").unwrap();
    pasted(&puts, &path);
    assert_eq!(read("memory.db"), whole);

    // Killed in the copy, with no memory of 2.1: half of it is beside its place,
    // nothing says that it was whole, and the command once more is the cure. The
    // kill is for the whole group, so the command has one of its own.
    for name in ["memory.db", "memory.db.before", "memory.db.new"] {
        let _ = std::fs::remove_file(at("to").join(name));
    }
    let runs = ("runuser", RUNS_THE_REST.to_owned());
    let half = "[ $# = 0 ] || { printf 'of 2.2'; exit; }; /bin/cat; kill -9 0";
    let killed = stand_ins(&at("killed"), &[runs, ("cat", half.to_owned())]);
    let killed = pasted(&format!("setsid -w {copies}"), &killed);
    assert!(!killed.status.success());
    let half = Some("of 2.2".to_owned());
    assert_eq!((read("memory.db"), read("memory.db.new")), (None, half));
    assert_eq!(read("memory.db.before"), None);
    assert!(pasted(&copies, &path).status.success());
    assert_eq!((read("memory.db"), read("memory.db.new")), (whole, None));
}

/// The way back takes out what an earlier release does not know: the units of
/// each factory's sessions and of its queue's socket go in the same run,
/// whichever factories there are, and a unit of another's stays.
#[test]
fn the_way_back_takes_out_the_units_of_every_factorys_sessions() {
    let dir = testing::TestDir::new("mills-down");
    let units = dir.path().join("units");
    let log = dir.path().join("log");
    let says = format!("echo \"$*\" >> '{}'", log.display());
    let path = stand_ins(&dir.path().join("bin"), &[("systemctl", says)]);
    let theirs = "industry-agent-of-somebody.service";
    let ours = [
        "industry-agent-96de3724.socket",
        "industry-agent-96de3724@.service",
        "industry-agent-96de3724@.service.d/zzzz-agent.conf",
        "industry-agent-e3ac557f.socket",
        "industry-workshop-mill-96de3724.socket",
        "industry-workshop-mill-e3ac557f.socket",
        "industry-workshop.service.d/mills.conf",
    ];
    for name in ours.iter().chain(&["industry-workshop.service", theirs]) {
        let at = units.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, "").unwrap();
    }
    let did = std::process::Command::new("/bin/sh")
        .args(["-c", &program_down_sh(), "take-down"])
        .args(["units", PROGRAM, "mark", "run", "homes"].map(|name| dir.path().join(name)))
        .env("PATH", &path)
        .status()
        .unwrap();
    assert!(did.success());
    let left: Vec<_> = ours.iter().filter(|n| units.join(n).exists()).collect();
    assert!(left.is_empty(), "left for the earlier release: {left:#?}");
    assert!(units.join(theirs).exists());
    let told = std::fs::read_to_string(&log).unwrap();
    for socket in ours.iter().filter(|n| n.ends_with(".socket")) {
        assert!(told.contains(&format!("stop {socket}")), "{socket}: {told}");
    }
    // The earlier release's fence knows no user of a factory's sessions.
    let sessions = |l: &str| l.contains("stop") && l.contains("industry-agent-*@*.service");
    assert!(told.lines().any(sessions), "a session runs on: {told}");
}
