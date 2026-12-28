//! The network fence of the workshop's container: which user reaches what,
//! when `create` loads it, and what stops where it cannot be loaded.

use service_containers::{NFTABLES_BOUND, nftables_unavailable};

use super::rows::{
    API, BACKLOG, SETTINGS, WEB, after, first, id, millwright_says, next, pin, pin_is, rows_world,
};
use super::*;

const FENCE: &str = "/etc/industry-fence.nft";
const LOAD: &str = "systemctl restart industry-fence.service";
const PROBE: &str = "industry-workshop fence --refused 192.0.2.1";
const NAME: &str = "acme-web.lan";

/// `acme-web` with a name of its own, where its records are read.
fn named(w: &World) {
    let env = w.repo.join("factories/acme-web/instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str(&format!("TEHAS_DOMAIN={NAME}\n"));
    std::fs::write(&env, text).unwrap();
}

/// A first run on a host with no container.
fn made_anew(w: &World) -> Fake {
    let f = fake();
    fresh(&f);
    fix_repo_answers(&f, w);
    f
}

/// The container `before` left, at the next run.
fn standing_after(before: &Fake, w: &World) -> Fake {
    written_on_the_host(before, w);
    let f = fake();
    host_answers(&f);
    fix_repo_answers(&f, w);
    made(&f);
    for (_, path, bytes) in before.port().bodies() {
        f.seed(ON, path.as_str(), &String::from_utf8(bytes).unwrap());
    }
    f
}

/// The lines of the chain that user number `uid` goes through.
fn chain(text: &str, uid: u32) -> Vec<String> {
    let jump = format!("meta skuid {uid} jump ");
    let name = text
        .lines()
        .find_map(|l| l.trim().strip_prefix(&jump))
        .unwrap_or_else(|| panic!("no chain for {uid}: {text}"));
    let head = format!("chain {name} {{");
    text.lines()
        .map(str::trim)
        .skip_while(|l| *l != head)
        .skip(1)
        .take_while(|l| *l != "}")
        .map(str::to_owned)
        .collect()
}

/// The chat's sessions reach the model, the queue and the factories' records
/// alone, and an adapter host the gateway's listener alone. Each user goes
/// through a chain of its own, whose last line refuses the rest at once.
#[test]
fn each_fenced_user_reaches_its_own_addresses_and_ports_alone() {
    let w = rows_world();
    let f = first(&w);
    run(&f, &w).unwrap();
    let text = f.input_of(FENCE).expect("the fence is written");
    assert_eq!(
        chain(&text, 3001),
        [
            "ip daddr 127.0.0.1 tcp dport 47810 accept",
            "ip daddr 192.0.2.1 tcp dport 80 accept",
            "ip daddr 192.0.2.1 tcp dport 8483 accept",
            "counter reject",
        ]
    );
    for uid in [2001, 2002, 2003] {
        assert_eq!(
            chain(&text, uid),
            ["ip daddr 192.0.2.1 tcp dport 8481 accept", "counter reject"],
            "{uid}"
        );
    }
    assert!(text.contains("type filter hook output priority 0; policy accept;"));
    assert_eq!(text.matches(" jump ").count(), 6, "{text}");
    position(&f.ran(), &format!("put workshop:{FENCE} root:root 0644"));
}

/// A packet that goes by no user, as its socket has no file, opens no
/// connection. The two lines stand after every user's own, so that what a
/// user without a chain sends goes on, and the kernel's own packets too.
#[test]
fn a_connection_without_a_user_is_refused_after_the_users_chains() {
    let w = rows_world();
    let f = first(&w);
    run(&f, &w).unwrap();
    let text = f.input_of(FENCE).unwrap();
    let out: Vec<_> = text
        .lines()
        .map(str::trim)
        .skip_while(|l| *l != "chain out {")
        .collect();
    assert!(
        out[2..8].iter().all(|l| l.contains(" jump uid-")),
        "{out:#?}"
    );
    let last = [
        "meta skuid 0-4294967295 accept",
        "tcp flags & (fin|syn|rst|ack) == syn counter reject",
        "}",
        "}",
    ];
    assert_eq!(out[8..], last);
}

/// nft reads one closing brace on a line, and a second load of the same file
/// takes the place of the first.
#[test]
fn the_file_loads_over_itself_with_one_brace_on_a_line() {
    let w = full_world();
    let f = made_anew(&w);
    run(&f, &w).unwrap();
    let text = f.input_of(FENCE).unwrap();
    for line in text.lines() {
        assert!(line.matches('}').count() <= 1, "{line}");
        assert!(!(line.contains('{') && line.contains('}')), "{line}");
    }
    let at = |l: &str| text.find(l).unwrap_or_else(|| panic!("{l}: {text}"));
    assert!(at("table inet industry_fence {") < at("delete table inet industry_fence\n"));
    assert_eq!(text.matches("table inet industry_fence {").count(), 2);
    // `reject` is a module of the kernel's own, which a test does not load
    // into the machine it runs on: `drop` stands for it here.
    let text = text.replace("counter reject", "counter drop");
    let Some(ran) = loaded_in_a_namespace(&text) else {
        eprintln!("skipped: this machine makes no network namespace for a plain user");
        return;
    };
    assert!(ran.status.success(), "{ran:?}");
    let listed = String::from_utf8_lossy(&ran.stdout).into_owned();
    assert_eq!(
        listed.matches("meta skuid 3001 jump").count(),
        1,
        "{listed}"
    );
}

/// `text` loaded twice and listed by the real nft, in a network namespace
/// that goes with the command. None: this machine has no nft or makes none.
fn loaded_in_a_namespace(text: &str) -> Option<std::process::Output> {
    use std::process::Command;
    let dir = testing::TestDir::new("workshop-fence");
    let file = dir.join("fence.nft");
    std::fs::write(&file, text).unwrap();
    let unshare = |script: &str| {
        let mut c = Command::new("unshare");
        c.args(["-U", "-r", "-n", "sh", "-c", script, "sh"])
            .arg(&file);
        c.output().ok()
    };
    unshare("PATH=$PATH:/usr/sbin nft list tables").filter(|o| o.status.success())?;
    unshare("PATH=$PATH:/usr/sbin; nft -f \"$1\" && nft -f \"$1\" && nft list ruleset")
}

/// Tells the test below what it is when it runs again: the one that listens at
/// this address, or the one that asks it.
const LISTENS_AT: &str = "INDUSTRY_TEST_FENCE_LISTENS_AT";
const ASKS_AT: &str = "INDUSTRY_TEST_FENCE_ASKS_AT";
/// The address of the one that listens in a namespace of its own.
const BESIDE: &str = "192.0.2.9";

/// Loads the fence `$1` in a namespace with a second one beside it, where the
/// program `$3` listens at `$2`, and runs `$3` to ask it. The two have a cable of
/// their own. What the listener answers there goes through no fence, as in the
/// container, where the workshop's user has no chain.
const TWO_NAMESPACES: &str = r#"
PATH=$PATH:/usr/sbin; set -eu; fence=$1 at=$2; shift 2
ip link set lo up
INDUSTRY_TEST_FENCE_LISTENS_AT=$at unshare -n sh -c '
    until ip link set beside up 2>/dev/null; do sleep 0.02; done
    ip addr add "$0/24" dev beside; exec "$@"' "$at" "$@" >&2 &
other=$!; trap 'kill $other' EXIT
until [ "$(readlink /proc/$other/ns/net)" != "$(readlink /proc/$$/ns/net)" ]; do sleep 0.02; done
ip link add here type veth peer name beside netns $other
ip addr add 192.0.2.8/24 dev here; ip link set here up
nft -f "$fence"
INDUSTRY_TEST_FENCE_ASKS_AT=$at "$@"
"#;

/// The annexes' port of the workshop with the fence up, on the real nft. A user
/// with no chain gets through and is answered, also where the answers go through
/// the fence: that is Caddy's case and the program's. The sessions' user reaches
/// the models' relay, and neither the people's address nor the port. Each namespace has one user, root, so
/// for this the sessions' chain is made root's, and the listener, whose user has
/// no chain, is in a namespace beside.
#[test]
fn the_annexes_port_is_open_to_all_but_the_fenced() {
    use std::process::Command;
    if let Ok(at) = std::env::var(LISTENS_AT) {
        return listens(&at, true);
    }
    if let Ok(at) = std::env::var(ASKS_AT) {
        return asks(&at);
    }
    let w = full_world();
    let f = made_anew(&w);
    let on = service_containers::workshop::ServedBy::Program;
    crate::program::run_served_by(on, &f, &w).unwrap();
    let text = f.input_of(FENCE).unwrap();
    assert!(!text.contains("811"), "the fence names the port: {text}");
    // The kernel's `reject` is a module, as above.
    let text = text.replace("counter reject", "counter drop");
    let relay = "ip daddr 127.0.0.1 tcp dport 47810 accept";
    assert_eq!(text.matches("meta skuid 3001 jump").count(), 1, "{text}");
    assert_eq!(text.matches(relay).count(), 1, "{text}");
    let both = Path::new("/sys/module/veth").exists() && loaded_in_a_namespace(&text).is_some();
    if !both {
        eprintln!("skipped: this machine makes no network namespace for a plain user");
        return;
    }
    let dir = testing::TestDir::new("workshop-fence-port");
    let file = dir.join("fence.nft");
    let fenced = text
        .replace("meta skuid 3001 jump", "meta skuid 0 jump")
        .replace(relay, &relay.replace("127.0.0.1", BESIDE));
    let one = "PATH=$PATH:/usr/sbin; ip link set lo up && nft -f \"$1\" && shift 2 && \
               INDUSTRY_TEST_FENCE_ASKS_AT=127.0.0.1 exec \"$@\"";
    for (what, script, at, text, others) in [
        ("no chain, one namespace", one, "127.0.0.1", &text, "open"),
        ("no chain, two", TWO_NAMESPACES, BESIDE, &text, "open"),
        ("the sessions'", TWO_NAMESPACES, BESIDE, &fenced, "shut"),
    ] {
        std::fs::write(&file, text).unwrap();
        let ran = Command::new("unshare")
            .args(["-U", "-r", "-n", "sh", "-c", script, "sh"])
            .arg(&file)
            .arg(at)
            .arg(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("workshop::fence::the_annexes_port_is_open_to_all_but_the_fenced")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&ran.stdout);
        assert!(ran.status.success(), "{what}: {ran:?}");
        let asked = format!("relay open, 8490 {others}, 811 {others}\n");
        assert!(said.contains(&asked), "{what}: {said}");
    }
}

/// The ports of the relay, of the people's address and of the annexes.
const PORTS: [u16; 3] = [47810, 8490, settings::bridge::ANNEXES_PORT];

/// Answers at each of [`PORTS`] of `at`, until its process ends where it
/// `stays`.
fn listens(at: &str, stays: bool) {
    use std::io::Write;
    let all = PORTS.map(|port| {
        let listener = std::net::TcpListener::bind((at, port)).unwrap();
        std::thread::spawn(move || {
            for asked in listener.incoming() {
                asked.unwrap().write_all(b"yes").unwrap();
            }
        })
    });
    if stays {
        for thread in all {
            thread.join().unwrap();
        }
    }
}

/// Asks each and prints which is open. Shut is no answer in two seconds, which
/// a port that nobody listens at is not: that one refuses.
fn asks(at: &str) {
    use std::io::{ErrorKind, Read};
    use std::net::{SocketAddr, TcpStream};
    use std::time::{Duration, Instant};
    if at == "127.0.0.1" {
        listens(at, false);
    }
    let begun = Instant::now();
    let open = |port| {
        let at = SocketAddr::new(at.parse().unwrap(), port);
        loop {
            match TcpStream::connect_timeout(&at, Duration::from_secs(2)) {
                Ok(mut asked) => {
                    let mut said = String::new();
                    asked.read_to_string(&mut said).unwrap();
                    assert_eq!(said, "yes", "{port}");
                    return "open";
                }
                // The one that listens may not be there yet.
                Err(e) if e.kind() == ErrorKind::TimedOut => return "shut",
                Err(e) if begun.elapsed() > Duration::from_secs(20) => panic!("{port}: {e}"),
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    };
    let [relay, people, annexes] = PORTS.map(open);
    println!("relay {relay}, 8490 {people}, 811 {annexes}");
}

/// The fence is loaded and seen to hold before a session or an adapter host
/// can start behind it, and after the names a session needs are in place.
#[test]
fn the_fence_is_up_before_what_starts_behind_it() {
    let w = rows_world();
    named(&w);
    let f = first(&w);
    run(&f, &w).unwrap();
    let ran = f.ran();
    let at = |l: &str| position(&ran, l);
    let load = at(LOAD);
    for before in [
        "put workshop:/etc/hosts root:root 0644".to_owned(),
        format!("put workshop:{FENCE}"),
        "/etc/systemd/system/industry-fence.service".to_owned(),
        "systemctl daemon-reload".to_owned(),
        "systemctl enable industry-fence.service".to_owned(),
    ] {
        assert!(at(&before) < load, "{before}: {ran:#?}");
    }
    let agent =
        at("as mill-96de3724 in /: /usr/local/bin/industry-workshop fence --refused 192.0.2.1");
    assert!(load < agent, "{ran:#?}");
    assert!(agent < at("systemctl restart industry-agent-96de3724.socket"));
    for r in [WEB, API, SETTINGS] {
        let user = format!("as tehas-ad-{} ", id(r));
        let probed = ran
            .iter()
            .position(|l| l.contains(&user) && l.contains(PROBE))
            .unwrap_or_else(|| panic!("{user}: {ran:#?}"));
        let start = at(&format!(
            "systemctl enable --now industry-adapter@{}",
            id(r)
        ));
        assert!(load < probed && probed < start, "{ran:#?}");
    }
}

/// A fence that is loaded and does not hold starts nothing behind it.
#[test]
fn a_fence_that_does_not_hold_starts_no_session() {
    let w = full_world();
    let f = made_anew(&w);
    f.fail(PROBE);
    let Err(Stop::Failed(why)) = run(&f, &w) else {
        panic!("the run went on");
    };
    assert!(why.contains("fence"), "{why}");
    let ran = f.ran();
    position(&ran, LOAD);
    assert!(
        !ran.iter()
            .any(|l| l.contains("industry-agent-96de3724.socket") && l.contains("systemctl"))
    );
    assert!(
        !ran.iter()
            .any(|l| l.contains(&format!("put workshop:{APPLIED}")))
    );
}

/// Nothing changed on the host, and the container's table is gone: the next
/// run loads it again, before the socket, and the one after changes nothing.
/// With the program in the people's address the run also asks, each time, whether
/// the users are apart, which writes nothing: that one line and no other.
#[test]
fn a_run_with_nothing_new_still_looks_at_the_live_fence() {
    let w = rows_world();
    let one = first(&w);
    run(&one, &w).unwrap();
    let two = next(&one, &w);
    run(&two, &w).unwrap();
    changed_nothing(&two.ran());
    for user in ["mill-96de3724".to_owned(), format!("tehas-ad-{}", id(API))] {
        let gone = next(&one, &w);
        gone.answer(&[&format!("exec workshop as {user} "), PROBE], 78, "");
        run(&gone, &w).unwrap();
        let ran = gone.ran();
        assert!(
            position(&ran, LOAD)
                < position(&ran, "systemctl restart industry-agent-96de3724.socket"),
            "{user}: {ran:#?}"
        );
    }
}

/// Without nftables there is no fence. A workshop that stands is left as it
/// is, and the run says why.
#[test]
fn without_nftables_a_run_stops_before_it_changes_anything() {
    let w = full_world();
    let one = made_anew(&w);
    run(&one, &w).unwrap();
    for (lacks, fails, allowed) in [
        ("command -v nft", "apt-get install", "apt-get"),
        ("nft -c -f -", "nft -c -f -", "nft -c -f -"),
    ] {
        let f = standing_after(&one, &w);
        f.answer(&[lacks], 1, "");
        f.fail(fails);
        let Err(Stop::Failed(why)) = run(&f, &w) else {
            panic!("{lacks}: the run went on");
        };
        assert!(why.contains("nftables"), "{why}");
        assert!(why.contains("was not changed"), "{why}");
        let ran = f.ran();
        assert!(ran.iter().all(|l| l.contains(allowed)), "{ran:#?}");
    }
}

/// The names of the factories' records stand in the container's own hosts
/// file, in a block of their own. What else stands there is kept.
/// With the program in the people's address the run also asks, each time, whether
/// the users are apart, which writes nothing: that one line and no other.
#[test]
fn the_factories_names_stand_in_the_containers_hosts_file() {
    let w = full_world();
    named(&w);
    let f = made_anew(&w);
    f.seed(
        ON,
        "/etc/hosts",
        "127.0.0.1 localhost\n127.0.1.1 workshop\n",
    );
    run(&f, &w).unwrap();
    let text = f.input_of("put workshop:/etc/hosts").unwrap();
    assert!(
        text.starts_with("127.0.0.1 localhost\n127.0.1.1 workshop\n"),
        "{text}"
    );
    assert!(
        text.lines().any(|l| l == format!("192.0.2.1 {NAME}")),
        "{text}"
    );

    let again = standing_after(&f, &w);
    run(&again, &w).unwrap();
    changed_nothing(&again.ran());

    let edited = standing_after(&f, &w);
    edited.seed(ON, "/etc/hosts", "127.0.0.1 localhost\n10 kept\n");
    run(&edited, &w).unwrap();
    let text = edited.input_of("put workshop:/etc/hosts").unwrap();
    assert!(text.starts_with("127.0.0.1 localhost\n10 kept\n"), "{text}");
    assert_eq!(text.matches(NAME).count(), 1, "{text}");
}

/// A factory whose records are not read through the host's own front is out
/// of its session's reach. The run names it and the setting and goes on, and
/// the fence stays as it is.
#[test]
fn records_that_are_elsewhere_are_named_and_the_fence_stays_shut() {
    let w = full_world();
    named(&w);
    let one = made_anew(&w);
    run(&one, &w).unwrap();
    let env = w.repo.join("factories/acme-web/millwright.env");
    let kept = std::fs::read_to_string(&env).unwrap();
    for (at, url, why) in [
        ("192.0.2.77 STREAM x\n", "", "acme-web.lan is at 192.0.2.77"),
        ("", "", "no address is found for acme-web.lan"),
        (
            "192.0.2.1 STREAM x\n",
            "MW_MCP_URL=https://acme-web.example.org/mcp\n",
            "its MCP URL is not http on port 80",
        ),
    ] {
        std::fs::write(&env, format!("{kept}{url}")).unwrap();
        let f = made_anew(&w);
        f.answer(&["exec workshop: getent ahostsv4 acme-web.lan"], 0, at);
        let said = run(&f, &w).unwrap();
        let line = said
            .iter()
            .find(|l| l.starts_with("factory acme-web: ") && l.contains(why))
            .unwrap_or_else(|| panic!("{why}: {said:#?}"));
        assert!(line.contains("MW_MCP_URL in factories/acme-web/millwright.env"));
        assert_eq!(f.input_of(FENCE), one.input_of(FENCE), "{why}");
        assert_eq!(f.input_of("put workshop:/etc/hosts"), None, "{why}");
        position(&f.ran(), "systemctl restart industry-agent-96de3724.socket");
    }
}

/// The bridge has a new address, and the container's own hosts file still
/// answers with the old one: the names move with it in the one run, with the
/// rules and the agent's unit.
#[test]
fn the_names_and_the_rules_follow_the_bridge_in_one_run() {
    let w = full_world();
    named(&w);
    let one = made_anew(&w);
    run(&one, &w).unwrap();
    let toml = w.repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, text.replace("192.0.2.1:", "192.0.2.254:")).unwrap();
    let f = standing_after(&one, &w);
    let said = run(&f, &w).unwrap();
    assert!(
        !said.iter().any(|l| l.contains("does not read")),
        "{said:#?}"
    );
    let hosts = f.input_of("put workshop:/etc/hosts").unwrap();
    assert!(hosts.contains(&format!("192.0.2.254 {NAME}\n")), "{hosts}");
    assert!(!hosts.contains(&format!("192.0.2.1 {NAME}")), "{hosts}");
    let rules = chain(&f.input_of(FENCE).unwrap(), 3001);
    let front = "ip daddr 192.0.2.254 tcp dport 80 accept";
    assert!(rules.iter().any(|l| l == front), "{rules:#?}");
    let probe = "fence --refused 192.0.2.254";
    assert!(position(&f.ran(), LOAD) < position(&f.ran(), probe));
}

/// The gateway's listener has a new port: each adapter host's chain has it,
/// and the rules are loaded before the hosts start again.
#[test]
fn the_rules_follow_the_listeners_port() {
    let w = rows_world();
    let one = first(&w);
    run(&one, &w).unwrap();
    let s = settings::load(&w.repo).unwrap();
    provision::change_rows(&w.l, &s, |rows| {
        let mut rows = rows.expect("the machine's rows");
        rows.listener.port = 8482;
        Ok(rows)
    })
    .unwrap();
    let f = next(&one, &w);
    run(&f, &w).unwrap();
    let text = f.input_of(FENCE).unwrap();
    for uid in [2001, 2002, 2003] {
        let want = ["ip daddr 192.0.2.1 tcp dport 8482 accept", "counter reject"];
        assert_eq!(chain(&text, uid), want);
    }
    let start = format!("systemctl restart industry-adapter@{}", id(API));
    assert!(position(&f.ran(), LOAD) < position(&f.ran(), &start));
}

/// An adapter host that is added later gets a chain before it starts, and
/// one that goes takes its chain along.
#[test]
fn an_adapter_host_added_or_removed_later_takes_its_chain_along() {
    let w = rows_world();
    let one = first(&w);
    run(&one, &w).unwrap();
    millwright_says(&w, "MW_BACKLOG=acme/backlog\n", "");
    let two = next(&one, &w);
    pin_is(&two, BACKLOG, &pin('1'));
    run(&two, &w).unwrap();
    let text = two.input_of(FENCE).unwrap();
    assert_eq!(chain(&text, 2004), chain(&text, 2001));
    let start = format!("systemctl enable --now industry-adapter@{}", id(BACKLOG));
    assert!(position(&two.ran(), LOAD) < position(&two.ran(), &start));
    millwright_says(&w, "", "");
    let three = after(&two, &w);
    run(&three, &w).unwrap();
    let text = three.input_of(FENCE).unwrap();
    assert!(!text.contains("skuid 2004"), "{text}");
    position(&three.ran(), LOAD);
}

/// A factory shown later has its name in the hosts file and its records in
/// reach after the one run.
#[test]
fn a_factory_shown_later_gets_its_name() {
    let w = rows_world();
    let env = w.repo.join("factories/acme-api/instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_DOMAIN=acme-api.lan\n");
    std::fs::write(&env, text).unwrap();
    named(&w);
    let toml = w.repo.join("industry.toml");
    let both = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(
        &toml,
        both.replace("[\"acme-web\", \"acme-api\"]", "[\"acme-web\"]"),
    )
    .unwrap();
    let one = first(&w);
    run(&one, &w).unwrap();
    let hosts = |f: &Fake| f.input_of("put workshop:/etc/hosts").unwrap();
    assert!(!hosts(&one).contains("acme-api.lan"));
    std::fs::write(&toml, both).unwrap();
    let two = next(&one, &w);
    run(&two, &w).unwrap();
    for name in [NAME, "acme-api.lan"] {
        assert!(
            hosts(&two).contains(&format!("192.0.2.1 {name}\n")),
            "{name}"
        );
    }
}

/// nftables goes in alone, so that no other package is raised with it. dpkg
/// asks no question of a file that a person changed, and keeps it.
#[test]
fn nftables_is_installed_alone_and_asks_nothing() {
    let w = full_world();
    let f = standing_after(&made_anew_run(&w), &w);
    f.answer(&["command -v nft"], 1, "");
    run(&f, &w).unwrap();
    let ran = f.ran();
    let installs: Vec<_> = ran
        .iter()
        .filter(|l| l.contains("apt-get install"))
        .collect();
    assert_eq!(installs.len(), 1, "{installs:#?}");
    let line = installs[0];
    assert!(line.ends_with(" nftables"), "{line}");
    for package in ["git", "curl", "openssh-client"] {
        assert!(!line.contains(&format!(" {package} ")), "{line}");
    }
    for option in [
        "Dpkg::Options::=--force-confdef",
        "Dpkg::Options::=--force-confold",
        "DPkg::Lock::Timeout=",
    ] {
        assert!(line.contains(option), "{line}");
    }
}

/// A container that a first run brought up.
fn made_anew_run(w: &World) -> Fake {
    let f = made_anew(w);
    run(&f, w).unwrap();
    f
}

/// Why the container cannot get nftables is told in its own words, quoted.
#[test]
fn the_words_of_the_container_stand_in_quotes() {
    let f = fake();
    f.port()
        .machine(&Target::Service(ON), provision::Presence::Running);
    let words = "E: x. Next: sudo sh /mnt/other";
    f.port().guest(move |_, _, _, _| {
        Some(provision::Ran {
            ended: provision::Ended::Exit(69),
            stdout: Vec::new(),
            said: words.to_owned(),
        })
    });
    let line = nftables_unavailable(&f, NFTABLES_BOUND).unwrap();
    let quoted = format!("(the container said \"{words}\"). Nothing was changed");
    assert!(line.contains(&quoted), "{line}");
}

/// Before an upgrade changes a program it asks whether the workshop can have
/// nftables. Only a clear no stops it: whatever else the question ends with,
/// the upgrade goes on, and `create` says it then.
#[test]
fn only_a_clear_no_says_that_the_workshop_cannot_have_nftables() {
    let running = || {
        let f = fake();
        f.port()
            .machine(&Target::Service(ON), provision::Presence::Running);
        f
    };
    for (code, clear) in [
        (0, false),
        (69, true),
        (1, false),
        (124, false),
        (137, false),
    ] {
        let f = running();
        f.answer(&["--download-only"], code, "");
        let said = nftables_unavailable(&f, NFTABLES_BOUND);
        assert_eq!(said.is_some(), clear, "{code}: {said:?}");
        if let Some(line) = said {
            assert!(line.contains("nftables"), "{line}");
            assert!(line.contains("Nothing was changed"), "{line}");
            assert!(line.contains("Run the same command again later"), "{line}");
        }
    }
    // No workshop: it is asked nothing.
    let none = fake();
    fresh(&none);
    assert_eq!(nftables_unavailable(&none, NFTABLES_BOUND), None);
    assert!(!none.every_line().iter().any(|l| l.contains("nft")));
}

/// The question itself, run by a real shell with a stand-in for apt: it
/// installs nothing, ends well inside the 25 seconds the release before
/// waits, and says no only where apt does.
#[test]
fn the_question_for_nftables_ends_in_time_and_installs_nothing() {
    use std::os::unix::fs::PermissionsExt as _;
    let f = fake();
    f.port()
        .machine(&Target::Service(ON), provision::Presence::Running);
    nftables_unavailable(&f, NFTABLES_BOUND);
    let asked = f.port().calls().into_iter().find_map(|c| match c {
        provision::Call::Exec(_, run, _) => run.cmd.args().last().cloned(),
        _ => None,
    });
    let script = asked.expect("the container is asked");
    let gone = "echo 'E: Unable to locate package nftables'; exit 100";
    for (apt, want) in [
        ("exit 0", 0),
        (gone, 69),
        (
            "echo 'E: Could not get lock /var/lib/dpkg/lock'; exit 100",
            0,
        ),
        ("sleep 60", 0),
    ] {
        let dir = testing::TestDir::new("workshop-nftables");
        let log = dir.join("log");
        let program = dir.join("apt-get");
        let text = format!("#!/bin/sh\necho \"$*\" >> {}\n{apt}\n", log.display());
        std::fs::write(&program, text).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // The tools of this machine but nft, which it may have.
        for tool in ["sh", "timeout", "grep", "head", "sleep"] {
            let at = ["/usr/bin", "/bin"].map(|d| Path::new(d).join(tool));
            let at = at.iter().find(|p| p.exists()).expect(tool);
            std::os::unix::fs::symlink(at, dir.join(tool)).unwrap();
        }
        let start = std::time::Instant::now();
        let mut sh = std::process::Command::new("/bin/sh");
        let ran = sh.args(["-c", &script]).env("PATH", dir.path()).output();
        let ran = ran.unwrap();
        assert_eq!(ran.status.code(), Some(want), "{apt}: {ran:?}");
        assert!(start.elapsed().as_secs() < 16, "{apt}");
        let said = String::from_utf8(ran.stderr).unwrap();
        assert_eq!(said.contains("Unable to locate"), want == 69, "{said}");
        for line in std::fs::read_to_string(&log).unwrap().lines() {
            let fetches = line.starts_with("update") || line.contains("--download-only");
            assert!(fetches, "{line}");
        }
    }
}

/// The lines of a unit or drop-in that mean something.
fn lines(name: &str) -> Vec<String> {
    let at = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../deploy/workshop")
        .join(name);
    let text = std::fs::read_to_string(&at).unwrap_or_else(|e| panic!("{name}: {e}"));
    let text = text.lines().map(str::to_owned);
    text.filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// The unit that loads the fence at each start of the container leans on
/// nothing but nft and the file: no program of a release, so a workshop that
/// goes back to v2.2.2 keeps it and works, and no setting that the image of a
/// container undoes. It comes before the socket, whose own start is early.
#[test]
fn the_fences_unit_is_early_and_needs_nft_alone() {
    let unit = lines("industry-fence.service");
    let has = |l: &str| assert!(unit.iter().any(|x| x == l), "{l}: {unit:#?}");
    has("DefaultDependencies=no");
    has("Type=oneshot");
    has("RemainAfterExit=yes");
    has("ExecStart=/usr/sbin/nft -f /etc/industry-fence.nft");
    has("WantedBy=sysinit.target");
    // The package's own unit empties the tables when it starts, so it is
    // first, and the network comes after the rules.
    let orders = |key: &str, other: &str| {
        let line = unit.iter().find(|l| l.starts_with(key)).unwrap();
        assert!(line.split(['=', ' ']).any(|u| u == other), "{key} {other}");
    };
    orders("After=", "nftables.service");
    orders("Before=", "network-pre.target");
    orders("Before=", "sysinit.target");
    assert_eq!(unit.iter().filter(|l| l.starts_with("Exec")).count(), 1);
    let socket = lines("industry-agent.socket");
    assert!(socket.iter().any(|l| l == "After=industry-fence.service"));
    for name in ["industry-agent@.service", "industry-adapter@.service"] {
        let unit = lines(name);
        for key in ["After=", "Wants="] {
            assert!(
                unit.iter()
                    .any(|l| l.starts_with(key) && l.contains("industry-fence.service")),
                "{name}: {key}"
            );
        }
        assert!(!unit.iter().any(|l| l.starts_with("Requires=")), "{name}");
    }
}

/// An adapter host starts only behind its fence, which the program asks as
/// the host's own user, and a session only with the address to ask. A host
/// that was refused tries again, with a pause, so it comes back by itself.
#[test]
fn what_starts_behind_the_fence_asks_it_first() {
    let adapter = lines("industry-adapter@.service");
    let pre = "ExecStartPre=/usr/local/bin/industry-workshop fence --refused @LISTENER_ADDRESSES@";
    for line in [pre, "Restart=on-failure", "RestartSec=10"] {
        assert!(adapter.iter().any(|l| l == line), "{line}: {adapter:#?}");
    }
    let agent = lines("industry-agent@.service");
    let start = agent.iter().find(|l| l.starts_with("ExecStart=")).unwrap();
    assert!(start.contains(" --refused @BRIDGE@"), "{start}");
    for name in ["industry-adapter@.service", "industry-agent@.service"] {
        let unit = lines(name);
        for hidden in ["-/run/systemd/resolve", "-/run/dbus"] {
            assert!(
                unit.iter()
                    .any(|l| l.starts_with("InaccessiblePaths=") && l.contains(hidden)),
                "{name}: {hidden}"
            );
        }
    }
    for line in [
        "RestrictAddressFamilies=AF_UNIX AF_INET AF_INET6 AF_NETLINK",
        "RestrictNamespaces=yes",
    ] {
        assert!(agent.iter().any(|l| l == line), "{line}");
    }
}

/// The relay opens no socket of the system bus, and none of the resolver
/// where the gateway's URL has an address. One by name is asked of it.
#[test]
fn the_relay_opens_the_resolver_for_a_name_alone() {
    let hidden = |gateway: &str| {
        let origin = "https://github.com";
        let units = service_containers::workshop::workshop_units(
            "/settings",
            gateway,
            origin,
            "192.0.2.1".parse().unwrap(),
            &[],
        );
        let relay = units
            .into_iter()
            .find(|(n, _)| n == "industry-workshop-relay.service");
        let text = relay.unwrap().1;
        let said = text.lines().filter(|l| l.starts_with("InaccessiblePaths="));
        said.map(str::to_owned).collect::<Vec<_>>()
    };
    for gateway in [
        "http://192.0.2.1:8480",
        "http://192.0.2.1",
        "https://192.0.2.1:8480/gateway",
        "http://[2001:db8::1]:8480",
        "http://[2001:db8::1]",
    ] {
        let both = ["InaccessiblePaths=-/run/dbus -/run/systemd/resolve"];
        assert_eq!(hidden(gateway), both, "{gateway}");
    }
    for gateway in [
        "http://gateway.example.org:8480",
        "https://gateway.example.org",
        "http://192.0.2.1.example.org:8480/x",
    ] {
        assert_eq!(
            hidden(gateway),
            ["InaccessiblePaths=-/run/dbus"],
            "{gateway}"
        );
    }
}

/// The image of a container writes a drop-in for every service that sets
/// these back. Each unit that says one says it again in a drop-in whose name
/// sorts after the image's.
#[test]
fn a_setting_the_image_undoes_is_said_again_in_the_drop_in() {
    const UNDONE: [&str; 8] = [
        "PrivateNetwork=",
        "NoNewPrivileges=",
        "ProtectProc=",
        "ProtectControlGroups=",
        "ProtectKernelTunables=",
        "ProcSubset=",
        "LoadCredential=",
        "ImportCredential=",
    ];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/workshop");
    let mut units = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let Some(unit) = name.strip_suffix(".service") else {
            continue;
        };
        let said = lines(&name);
        let counted: Vec<&String> = said
            .iter()
            .filter(|l| UNDONE.iter().any(|u| l.starts_with(u)))
            .collect();
        if counted.is_empty() {
            continue;
        }
        units += 1;
        let short = unit.trim_end_matches('@').rsplit('-').next().unwrap();
        let again = lines(&format!("zzzz-{short}.conf"));
        for line in counted {
            assert!(again.contains(line), "{name}: {line}");
        }
    }
    assert_eq!(
        units, 4,
        "the agent's, the adapter hosts', the relay's and the program's"
    );
}

/// The namespaces a session may not make are said in the unit's drop-in too,
/// so that no drop-in of another's takes the line back.
#[test]
fn the_sessions_drop_in_says_the_namespaces_again() {
    let line = "RestrictNamespaces=yes".to_owned();
    for name in ["industry-agent@.service", "zzzz-agent.conf"] {
        assert!(lines(name).contains(&line), "{name}: {line}");
    }
}
