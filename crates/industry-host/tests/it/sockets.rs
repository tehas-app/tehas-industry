//! A host whose workshop is not handed its sockets, at the settings check that
//! an upgrade asks before it changes anything, and at `init`.

use std::path::PathBuf;

use industry_host::init::{Outcome, Stop, run};
use industry_host::{LAST_2_3, Never, workshop_refused};
use provision::layout::Layout;
use provision::{Call, Ended, FakeMachines, Fault, Op, Presence, Ran, Refusal, Said, Service};
use provision::{Target, Times};

use crate::common::Host;
use crate::host_init::ready;
use crate::host_settings::answers;

const ON: Target = Target::Service(Service::Workshop);
const UNIT: &str = "/etc/systemd/system/industry-workshop.service";
const HANDS_OVER: &str = "/etc/systemd/system/industry-workshop.service.d/interface.conf";

/// Sets what the workshop's container is and says.
type Set = fn(&FakeMachines);

/// A host with names and a [workshop].
fn with_workshop() -> (testing::TestDir, Layout, Host) {
    let (r, l, h) = ready();
    let at = l.settings().join("industry.toml");
    let had = std::fs::read_to_string(&at).unwrap();
    let workshop = "[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
        model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
    std::fs::write(at, format!("{had}\n{workshop}")).unwrap();
    let env = "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n";
    std::fs::write(l.settings().join("factories/acme-web/millwright.env"), env).unwrap();
    (r, l, h)
}

/// The container runs, and the question for the drop-in ends as `ended` says,
/// with `said` as its words.
fn asked(port: &FakeMachines, ended: Ended, said: &'static str) {
    port.machine(&ON, Presence::Running);
    port.guest(move |_, run, _, _| {
        let args = run.cmd.args();
        (args == ["-e", HANDS_OVER]).then(|| Ran {
            ended,
            stdout: Vec::new(),
            said: said.to_owned(),
        })
    });
}

fn handed(port: &FakeMachines) {
    asked(port, Ended::Exit(0), "");
}

/// The container has a workshop, as every release makes it, and no drop-in.
fn unhandled(port: &FakeMachines) {
    has_the_unit(port, Ended::Exit(0), "");
}

/// The same without the drop-in, where the question for the workshop's unit ends
/// as `ended` says, with `said` as its words.
fn has_the_unit(port: &FakeMachines, ended: Ended, said: &'static str) {
    asked(port, Ended::Exit(1), "");
    port.guest(move |_, run, _, _| {
        (run.cmd.args() == ["-e", UNIT]).then(|| Ran {
            ended,
            stdout: Vec::new(),
            said: said.to_owned(),
        })
    });
}

/// The program that the upgrade of an older release unpacked.
fn unpacked(l: &Layout) -> PathBuf {
    let at = l.upgrade().join("release/new/x/bin");
    std::fs::create_dir_all(&at).unwrap();
    std::fs::write(at.join("industry"), "").unwrap();
    at.join("industry")
}

/// What the check of an upgrade says on `h`, whose program in place is of the
/// release `is`. It asks and changes nothing.
fn check(l: &Layout, h: &Host, is: &str) -> Option<String> {
    h.answer_containing("industry version", 0, &format!("{is}\n"));
    let s = settings::load(&l.settings()).unwrap();
    let said = workshop_refused(h, h, l, &s, &unpacked(l));
    let fetches = |c: &Call| matches!(c, Call::Exec(_, run, _) if run.cmd.program() == "sh");
    let calls = h.port().calls();
    assert!(
        calls
            .iter()
            .all(|c| c.is_read() || matches!(c, Call::Exec(..)))
    );
    if said.is_some() {
        assert!(!calls.iter().any(fetches), "it fetches nothing: {calls:#?}");
    }
    said
}

/// The way of a host before 2.2, which names no command: the guide has it go to
/// v2.2.3 first, and run no upgrade before that page's first step.
const OLDER: &str = "take this host, which runs a release before 2.2, to v2.2.3 by the first \
    step and the next ones of \"From an older release\" on \
    https://github.com/tehas-app/tehas-industry/releases/tag/v2.2.3";

/// A host of 2.2 goes to this release through 2.3, by its exact tag, and one
/// before 2.2 by v2.2.3 first. One that has a 2.3 already runs its `create`.
#[test]
fn an_upgrade_of_a_host_without_the_sockets_names_the_way() {
    let through = format!("run sudo industry upgrade --version {LAST_2_3}");
    let create = "run sudo industry workshop create";
    for (is, way) in [
        ("v2.0.0", OLDER),
        ("v2.1.0", OLDER),
        ("v2.1.9", OLDER),
        ("v2.2.0-alpha.1", OLDER),
        ("v2.2.0-rc.2", OLDER),
        ("v2.2.0", through.as_str()),
        ("v2.2.1-rc.1", &through),
        ("v2.2.2", &through),
        ("v2.2.3", &through),
        ("v2.3.0-alpha.1", &through),
        (LAST_2_3, create),
        ("v2.3.0", create),
        ("v2.3.1", create),
        ("v2.4.0", create),
    ] {
        let (_r, l, h) = with_workshop();
        unhandled(h.port());
        let want = format!(
            "the workshop: it is not handed its sockets, without which this release answers \
             nobody. Nothing was changed: first {way}, then run the upgrade again"
        );
        assert_eq!(check(&l, &h, is), Some(want), "{is}");
    }
}

/// Where the release in place cannot be read there is no way to name, and the
/// upgrade stops all the same.
#[test]
fn a_release_in_place_that_cannot_be_read_stops_the_upgrade() {
    for (code, says) in [(1, "v2.3.0"), (0, "industry"), (0, "")] {
        let (_r, l, h) = with_workshop();
        unhandled(h.port());
        h.answer_containing("industry version", code, says);
        let s = settings::load(&l.settings()).unwrap();
        let why = workshop_refused(&h, &h, &l, &s, &unpacked(&l)).expect("it stops");
        for words in [
            "and the release in place cannot be read: ",
            "Nothing was changed: first see that ",
            "/usr/local/bin/industry version prints a release, then run the upgrade again",
        ] {
            assert!(why.contains(words), "{why}");
        }
        assert!(!why.contains('\n') && !why.contains("--version"), "{why}");
    }
}

/// No answer is no yes: a question that fails, one whose answer is somebody
/// else's, and a host that does not say what it has. A container that is
/// stopped is said to be, with its start in the project of the run.
#[test]
fn an_upgrade_that_gets_no_answer_of_the_sockets_stops() {
    let refused = || Fault::Refused(Refusal::Invalid, Said::new("no\nanswer"));
    let faults: [Set; 5] = [
        |port| asked(port, Ended::Signal, ""),
        |port| asked(port, Ended::Exit(1), "Error: no answer"),
        |port| asked(port, Ended::Exit(127), ""),
        |port| handed(port),
        |port| handed(port),
    ];
    for (i, set) in faults.into_iter().enumerate() {
        let (_r, l, h) = with_workshop();
        set(h.port());
        if let Some(op) = [None, None, None, Some(Op::Exec), Some(Op::State)][i] {
            h.port().fail(op, Times::Always, refused());
        }
        let why = check(&l, &h, "v2.3.0").unwrap_or_else(|| panic!("{i}: it goes on"));
        assert!(
            why.starts_with("the workshop: its container does not say whether it is handed"),
            "{why}"
        );
        let ends = " list workshop that it runs, then run the upgrade again";
        assert!(why.ends_with(ends) && !why.contains('\n'), "{why}");
        assert!(
            why.contains(". Nothing was changed: first see with "),
            "{why}"
        );
    }
    let (_r, l, h) = with_workshop();
    h.port().machine(&ON, Presence::Stopped);
    let why = check(&l, &h, "v2.2.3").expect("it stops");
    let starts = "the workshop: its container is stopped, so it cannot be asked whether it is \
                  handed its sockets. Nothing was changed: first start it with sudo ";
    assert!(why.starts_with(starts), "{why}");
    let ends = " start workshop, then run the upgrade again";
    assert!(why.ends_with(ends) && !why.contains("--project"), "{why}");
}

/// The machines of a host whose settings name the project `shop`, where `h` has
/// those of the project that root's client has selected.
fn shop() -> Host {
    let there = Host::default();
    there.on_project("shop");
    there
}

/// What the check of an upgrade says on a host of the release `is`, whose root
/// client has selected the project of `client`, and whose settings name `there`.
fn check_both(l: &Layout, client: &Host, there: &Host, is: &str) -> Option<String> {
    client.answer_containing("industry version", 0, &format!("{is}\n"));
    let s = settings::load(&l.settings()).unwrap();
    workshop_refused(client, there, l, &s, &unpacked(l))
}

/// `workshop create` makes the workshop where root's client points, and one may
/// have been made in the project of the settings. An upgrade looks in both, and
/// stops for a workshop in either that has no sockets, is stopped or says
/// nothing. With none in either it goes on.
#[test]
fn an_upgrade_looks_for_the_workshop_in_both_projects() {
    let missing: Set = |port| {
        port.machine(&ON, Presence::Missing);
    };
    let stopped: Set = |port| {
        port.machine(&ON, Presence::Stopped);
    };
    let silent: Set = |port| asked(port, Ended::Signal, "");
    let not = "it is not handed its sockets";
    let cases: [(Set, Set, Option<[&str; 2]>); 10] = [
        (missing, missing, None),
        (handed, missing, None),
        (missing, handed, None),
        (handed, handed, None),
        (
            unhandled,
            missing,
            Some([not, "first run sudo industry workshop create,"]),
        ),
        (
            unhandled,
            handed,
            Some([not, "first run sudo industry workshop create,"]),
        ),
        (
            missing,
            unhandled,
            Some([not, " project switch shop, then run sudo industry"]),
        ),
        (
            handed,
            unhandled,
            Some([not, " project switch shop, then run sudo industry"]),
        ),
        (
            missing,
            stopped,
            Some(["is stopped", " --project shop start workshop,"]),
        ),
        (
            missing,
            silent,
            Some(["does not say", " --project shop list workshop "]),
        ),
    ];
    for (i, (client, there, says)) in cases.into_iter().enumerate() {
        let (_r, l, h) = with_workshop();
        let shop = shop();
        client(h.port());
        there(shop.port());
        let why = check_both(&l, &h, &shop, "v2.3.0");
        assert_eq!(why.is_some(), says.is_some(), "{i}: {why:?}");
        for part in says.into_iter().flatten() {
            assert!(why.as_ref().unwrap().contains(part), "{i}: {part}: {why:?}");
        }
        if i == 4 || i == 5 {
            assert!(
                !why.unwrap().contains(" shop"),
                "{i}: it is where the client looks"
            );
        }
    }
}

/// The network fence needs nftables wherever the workshop is, so the container
/// is asked for it in the project that root's client has selected and in that of
/// the settings, and one that cannot have it stops the upgrade.
#[test]
fn an_upgrade_asks_for_nftables_in_both_projects() {
    let missing: Set = |port| {
        port.machine(&ON, Presence::Missing);
    };
    let without: Set = |port| {
        handed(port);
        port.guest(|_, run, _, _| {
            (run.cmd.program() == "sh").then(|| Ran {
                ended: Ended::Exit(69),
                stdout: Vec::new(),
                said: "no package nftables".to_owned(),
            })
        });
    };
    let cases: [(Set, Set, bool); 5] = [
        (without, missing, true),
        (without, handed, true),
        (missing, without, true),
        (handed, without, true),
        (handed, handed, false),
    ];
    for (i, (client, there, stops)) in cases.into_iter().enumerate() {
        let (_r, l, h) = with_workshop();
        let shop = shop();
        client(h.port());
        there(shop.port());
        let why = check_both(&l, &h, &shop, "v2.3.0");
        assert_eq!(why.is_some(), stops, "{i}: {why:?}");
        if let Some(why) = why {
            assert!(
                why.contains("cannot get the package nftables"),
                "{i}: {why}"
            );
        }
    }
}

/// The release that runs waits 25 seconds for the whole check, so the second
/// question on nftables has only what the first left of the time of one.
#[test]
fn the_two_questions_on_nftables_have_the_time_of_one() {
    let (_r, l, h) = with_workshop();
    let shop = shop();
    handed(h.port());
    handed(shop.port());
    h.port().guest(|_, run, _, _| {
        if run.cmd.program() == "sh" {
            std::thread::sleep(std::time::Duration::from_millis(1100));
        }
        None
    });
    assert_eq!(check_both(&l, &h, &shop, "v2.3.0"), None);
    let seconds = |on: &Host| {
        let calls = on.port().calls();
        let mut asked = calls.iter().filter_map(|c| match c {
            Call::Exec(_, run, _) if run.cmd.program() == "sh" => run.cmd.args().last(),
            _ => None,
        });
        let script = asked.next().expect("it is asked");
        assert_eq!(asked.next(), None);
        let (_, after) = script.split_once("$(timeout ").unwrap();
        after.split_once(' ').unwrap().0.parse::<u32>().unwrap()
    };
    assert_eq!(seconds(&h), 12);
    assert!((1..=10).contains(&seconds(&shop)), "{}", seconds(&shop));
}

/// The way that a refused upgrade names leads through, wherever the workshop is:
/// each of its commands does what it does on a host, and the upgrade after them
/// goes on. A command that hands the workshop its sockets reaches the one that
/// root's client has selected and no other.
#[test]
fn the_way_that_a_refused_upgrade_names_leads_through() {
    for is in ["v2.2.3", "v2.3.0"] {
        for in_the_settings_project in [false, true] {
            let (_r, l, h) = with_workshop();
            let shop = shop();
            let (has, lacks) = match in_the_settings_project {
                true => (&shop, &h),
                false => (&h, &shop),
            };
            unhandled(has.port());
            lacks.port().machine(&ON, Presence::Missing);
            let why = check_both(&l, &h, &shop, is).expect("it stops");

            let (_, way) = why.split_once("Nothing was changed: first ").unwrap();
            let way = way.strip_suffix(", then run the upgrade again").unwrap();
            let upgrade = format!("run sudo industry upgrade --version {LAST_2_3}");
            let mut selected = &h;
            for command in way.split(", then ") {
                if command.ends_with(" project switch shop") {
                    selected = &shop;
                } else if command == "run sudo industry workshop create" || command == upgrade {
                    handed(selected.port());
                } else {
                    panic!("{command:?} of {why}");
                }
            }
            let again = check_both(&l, selected, &shop, "v2.3.0");
            assert_eq!(again, None, "{is}, after: {way}");
        }
    }
}

/// A container that a first `workshop create` left without a workshop holds no
/// upgrade up: that `create` may be what the new release mends. It is asked for
/// nftables, as any other. One of 2.2 has the unit, and stops. Where nobody can
/// tell whether the unit is there, the upgrade stops too, and names no way that
/// is for one of the two.
#[test]
fn an_upgrade_goes_on_over_a_container_that_has_no_workshop_yet() {
    for is in ["v2.2.3", "v2.3.0", "v2.4.0"] {
        let (_r, l, h) = with_workshop();
        has_the_unit(h.port(), Ended::Exit(1), "");
        assert_eq!(check(&l, &h, is), None, "{is}");
        let calls = h.port().calls();
        let sh = |c: &Call| matches!(c, Call::Exec(_, run, _) if run.cmd.program() == "sh");
        assert!(calls.iter().any(sh), "{is}: {calls:#?}");

        let (_r, l, h) = with_workshop();
        has_the_unit(h.port(), Ended::Exit(0), "");
        let why = check(&l, &h, is).unwrap_or_else(|| panic!("{is}: it goes on"));
        assert!(why.contains("it is not handed its sockets"), "{is}: {why}");

        for (ended, said) in [
            (Ended::Signal, ""),
            (Ended::Exit(1), "Error: no answer"),
            (Ended::Exit(127), ""),
        ] {
            let (_r, l, h) = with_workshop();
            has_the_unit(h.port(), ended, said);
            let why = check(&l, &h, is).unwrap_or_else(|| panic!("{is}: {ended:?} goes on"));
            assert!(why.contains("its container does not say whether"), "{why}");
            assert!(!why.contains("industry upgrade --"), "{why}");
            assert!(!why.contains("workshop create"), "{why}");
        }
    }
}

/// A host whose workshop has its sockets goes on, whichever release asks, and
/// is asked for nftables next. So does one that has no container yet, one
/// without a [workshop], and a person's own check, which asks nothing.
#[test]
fn an_upgrade_of_a_host_with_the_sockets_or_without_a_workshop_goes_on() {
    for is in ["v2.3.0", "v2.3.1", "v2.4.0", "v2.2.3"] {
        let (_r, l, h) = with_workshop();
        handed(h.port());
        assert_eq!(check(&l, &h, is), None, "{is}");
        let calls = h.port().calls();
        let nftables = |c: &Call| {
            matches!(c, Call::Exec(_, run, _)
                if run.cmd.args().iter().any(|a| a.contains("nftables")))
        };
        assert!(calls.iter().any(nftables), "{calls:#?}");
    }
    let (_r, l, h) = with_workshop();
    h.port().machine(&ON, Presence::Missing);
    assert_eq!(check(&l, &h, "v2.2.3"), None, "no container yet");

    let (_r, l, h) = with_workshop();
    unhandled(h.port());
    let mut s = settings::load(&l.settings()).unwrap();
    let place = l.bin().join("industry");
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(&place, "").unwrap();
    assert_eq!(workshop_refused(&h, &h, &l, &s, &place), None, "a person's");
    s.workshop = None;
    assert_eq!(workshop_refused(&h, &h, &l, &s, &unpacked(&l)), None);
    assert_eq!(h.port().calls(), []);
}

/// An `init` on `h`, whose program in place is of 2.4, what it said, and whether
/// it wrote names for Caddy.
fn init(l: &Layout, h: &Host) -> (Result<Outcome, Stop>, Vec<String>, bool) {
    init_of(l, h, "v2.4.0")
}

/// [`init`], where the program in place is of the release `is`.
fn init_of(l: &Layout, h: &Host, is: &str) -> (Result<Outcome, Stop>, Vec<String>, bool) {
    let secrets = "INDUSTRY_GITHUB_APP_KEY=a\nINDUSTRY_MODEL_TOKEN_MAIN=b\n\
        INDUSTRY_MODEL_TOKEN_BACKUP=c\n\
        INDUSTRY_GATEWAY_KEY_ACME_WEB=0123456789abcdef0123456789abcdef0123\n\
        INDUSTRY_GATEWAY_KEY_MILLWRIGHT=value-of-millwright-0123456789abcd\n\
        INDUSTRY_ADAPTER_CLIENT_ID=id\nINDUSTRY_ADAPTER_CLIENT_SECRET=secret\n";
    h.answer("systemd-creds decrypt", 0, secrets);
    h.answer_containing("industry version", 0, &format!("{is}\n"));
    let mut a = answers();
    a.names = Some("tehas".to_owned());
    let mut said = Vec::new();
    let done = run(h, l, None, Some(a), &mut Never, &mut |line: &str| {
        said.push(line.to_owned());
    });
    let names = l.root.join("etc/caddy/Caddyfile").exists();
    assert_eq!(h.count("systemctl restart caddy") > 0, names);
    (done, said, names)
}

/// `init`, where the program in place is of an older release, says the same ways.
#[test]
fn init_names_the_way_of_the_release_in_place() {
    let through = format!("run sudo industry upgrade --version {LAST_2_3}");
    let create = "run sudo industry workshop create";
    for (is, way) in [
        ("v2.1.9", OLDER),
        ("v2.2.0-rc.2", OLDER),
        ("v2.2.3", through.as_str()),
        ("v2.3.0-alpha.1", &through),
        ("v2.3.0", create),
    ] {
        let (_r, l, h) = with_workshop();
        unhandled(h.port());
        let (done, said, names) = init_of(&l, &h, is);
        let ends = format!(
            "Caddy's names were not written: first {way}, then run sudo industry init again"
        );
        assert!(
            said.iter().any(|line| line.ends_with(&ends)),
            "{is}: {said:#?}"
        );
        assert!(done.is_err() && !names, "{is}");
    }
}

/// `init` writes no names where the workshop is not handed its sockets, or
/// nobody can tell: it says what comes first, starts the host's units all the
/// same, and does not end well. It looks where `workshop create` makes the
/// workshop, also on a host whose settings name another project.
#[test]
fn init_writes_no_names_for_a_workshop_without_its_sockets() {
    let cases: [(Set, &str); 3] = [
        (unhandled, "run sudo industry workshop create"),
        (
            |port| asked(port, Ended::Signal, ""),
            "list workshop that it runs",
        ),
        (
            |port| {
                port.machine(&ON, Presence::Stopped);
            },
            "start workshop",
        ),
    ];
    for with_a_project in [false, true] {
        for (set, way) in cases {
            let (_r, l, h) = with_workshop();
            set(h.port());
            if with_a_project {
                handed(h.elsewhere());
            }
            let (done, said, names) = init(&l, &h);
            assert!(!names, "{way}: {said:#?}");
            let ends = format!("{way}, then run sudo industry init again");
            let told = said.iter().filter(|line| {
                line.ends_with(&ends) && line.contains("Caddy's names were not written: first ")
            });
            assert_eq!(told.count(), 1, "{said:#?}");
            let Err(Stop::Failed(why)) = done else {
                panic!("{way}: {done:?}");
            };
            assert!(why.starts_with("all but Caddy's names is done"), "{why}");
            assert!(h.count("systemctl enable --now") > 0, "{way}");
        }
    }
}

/// It writes them where the workshop has its sockets, and on a new host, which
/// has no container yet.
#[test]
fn init_writes_the_names_of_a_new_host_and_of_a_whole_one() {
    let sets: [Set; 2] = [handed, |port| {
        port.machine(&ON, Presence::Missing);
    }];
    for set in sets {
        let (_r, l, h) = with_workshop();
        set(h.port());
        let (done, said, names) = init(&l, &h);
        assert_eq!(done.unwrap(), Outcome::Done, "{said:#?}");
        assert!(names, "{said:#?}");
        assert!(
            !said.iter().any(|line| line.contains("handed its sockets")),
            "{said:#?}"
        );
    }
}
