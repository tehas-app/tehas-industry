//! An annex the settings register at the proxy (#3224): its site, its guard
//! on every other site, and its way to the workshop, which is there only
//! while its container is found at its address, pinned and filtered there.

use std::net::Ipv4Addr;

use crate::common::Fake;
use provision::layout::{Layout, Loaded};
use provision::{Nic, Presence, Service, Target};
use service_containers::names::{Annex, caddyfile_of, caddyfile_with, write};
use service_containers::workshop::Stop;
use settings::Settings;
use settings::bridge::{PREFIX, bridge, obeya_address};
use settings::view::{ObeyaNames, Sites};

/// The settings of the example with a workshop, and each of `annexes`, a name
/// and its slot, run by industry.
pub(crate) fn settings_with(annexes: &[(&str, u8)]) -> (testing::TestDir, Settings) {
    let root = testing::TestDir::new("annex-names");
    let repo = root.join("repo");
    testing::copy_example(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
        settings::adapter_cert_set,
    );
    let toml = repo.join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap().replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    text.push_str(
        "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\nurl = \"http://industry.tehas\"\n",
    );
    for (name, slot) in annexes {
        text.push_str(&format!(
            "\n[annex.{name}]\nrepo = \"acme/{name}\"\nurl = \"http://{name}.tehas\"\n\
             listen = \"0.0.0.0:85{slot:02}\"\nslot = {slot}\n\
             [annex.{name}.release]\ntag = \"v1.0.0\"\nkey = \"annex.pub\"\n"
        ));
    }
    std::fs::write(&toml, text).unwrap();
    std::fs::write(repo.join("annex.pub"), "a placeholder\n").unwrap();
    std::fs::write(
        repo.join("factories/acme-web/millwright.env"),
        "MW_REPO=example-org/acme-web\nMW_ADAPTER=tehas\n",
    )
    .unwrap();
    let s = settings::load(&repo).unwrap_or_else(|p| panic!("{:#?}", p.0));
    (root, s)
}

fn names(s: &Settings) -> Vec<Annex> {
    Annex::of(s, bridge(s).unwrap().0)
}

/// The Caddyfile of `s`, the annexes of `stand` found at their addresses.
fn file(s: &Settings, stand: &[&str]) -> String {
    let ip = bridge(s).unwrap().0;
    let annexes: Vec<(Annex, bool)> = names(s)
        .into_iter()
        .map(|a| {
            let stands = stand.contains(&a.spec.name);
            (a, stands)
        })
        .collect();
    caddyfile_with("tehas", ip, PREFIX, &Sites::of(s, ip), &annexes)
}

/// The site of the Caddyfile that starts with `head`.
fn site<'a>(c: &'a str, head: &str) -> &'a str {
    let start = c.find(head).unwrap_or_else(|| panic!("no {head}: {c}"));
    let end = c[start..].find("\n}\n").unwrap() + start + 2;
    &c[start..end]
}

const WORKSHOP: &str = "http://chat.tehas, http://industry.tehas {";

/// The way in of the annex `name` at `address`, as the workshop's site has it.
fn way_in(name: &str, address: Ipv4Addr) -> String {
    format!(
        "        not {{\n            remote_ip {address}\n            path_regexp ^/annex/{name}/\n        }}\n"
    )
}

/// The slot alone says which address, below Obeya's, whoever else is there.
#[test]
fn an_annexs_address_is_its_slots() {
    let (_d, s) = settings_with(&[("memo", 16), ("sample", 1)]);
    let ip = bridge(&s).unwrap().0;
    let at = |s: &Settings| -> Vec<(&str, Ipv4Addr)> {
        names(s).iter().map(|a| (a.spec.name, a.address)).collect()
    };
    let below = |n: u32| Ipv4Addr::from(u32::from(obeya_address(ip)) - n);
    assert_eq!(at(&s), [("memo", below(16)), ("sample", below(1))]);
    let (_d, alone) = settings_with(&[("sample", 1)]);
    assert_eq!(at(&alone), [("sample", below(1))]);
}

/// Every slot has an address of its own that is neither the bridge's nor
/// Obeya's, wherever the bridge is in its network.
#[test]
fn no_two_slots_share_an_address() {
    let all: Vec<(String, u8)> = (1..=16).map(|n| (format!("a{n}"), n)).collect();
    let all: Vec<(&str, u8)> = all.iter().map(|(a, n)| (a.as_str(), *n)).collect();
    let (_d, s) = settings_with(&all);
    let net = u32::from(bridge(&s).unwrap().0) & !0xff;
    for last in 1..255 {
        let ip = Ipv4Addr::from(net | last);
        let mut taken: Vec<Ipv4Addr> = Annex::of(&s, ip).iter().map(|a| a.address).collect();
        assert_eq!(taken.len(), 16);
        taken.extend([ip, obeya_address(ip)]);
        assert!(taken.iter().all(|a| u32::from(*a) & !0xff == net), "{ip}");
        taken.sort_unstable();
        taken.dedup();
        assert_eq!(taken.len(), 18, "the bridge at {ip}");
    }
}

/// Each annex has its site, reaches the workshop on its own paths alone, and
/// reaches no other site, another annex's among them.
#[test]
fn each_annex_reaches_its_own_paths_and_no_other_site() {
    let (_d, s) = settings_with(&[("memo", 2), ("sample", 1)]);
    let c = file(&s, &["memo", "sample"]);
    let [memo, sample] = &names(&s)[..] else {
        panic!("two annexes")
    };
    for (a, port) in [(memo, 8502), (sample, 8501)] {
        let (name, address) = (a.spec.name, a.address);
        let own = site(&c, &format!("http://{name}.tehas {{"));
        assert!(own.contains(&format!("name {name}.incus")), "{own}");
        assert!(own.contains(&format!("port {port}")), "{own}");
        let guard = format!("import not_the_{name}\n");
        assert!(!own.contains(&guard), "its own site: {own}");
        assert!(
            c.contains(&format!(
                "(not_the_{name}) {{\n    @{name} remote_ip {address}\n    header @{name} Proxy-Status \"industry; error=http_request_denied\"\n    respond @{name} 403\n}}\n"
            )),
            "{c}"
        );
        for head in ["http://*.tehas {", "http://*.*.tehas {"] {
            let other = site(&c, head);
            assert!(other.contains(&guard), "{head}: {other}");
            assert!(other.find(&guard) < other.find("reverse_proxy"), "{other}");
        }
        // The factory's own site: its MCP server, its health page and its
        // dashboard. Its /host/* refuses the whole bridge.
        assert_eq!(
            site(&c, "http://acme-web.tehas {").matches(&guard).count(),
            3
        );
        let workshop = site(&c, WORKSHOP);
        assert!(workshop.contains(&way_in(name, address)), "{workshop}");
        assert!(!workshop.contains(&guard), "{workshop}");
    }
    assert!(site(&c, "http://memo.tehas {").contains("import not_the_sample\n"));
    assert!(site(&c, "http://sample.tehas {").contains("import not_the_memo\n"));
    assert_eq!(
        c.matches("path_regexp ^/annex/").count(),
        2,
        "one way in each: {c}"
    );
}

/// An annex whose container is not found at its address is refused by every
/// site, the workshop's among them.
#[test]
fn an_annex_that_does_not_stand_has_no_way_in_and_keeps_its_guard() {
    let (_d, s) = settings_with(&[("memo", 2), ("sample", 1)]);
    let c = file(&s, &["memo"]);
    let sample = &names(&s)[1];
    let workshop = site(&c, WORKSHOP);
    assert_eq!(workshop.matches("not {").count(), 1, "{workshop}");
    assert!(
        !workshop.contains(&sample.address.to_string()),
        "{workshop}"
    );
    assert!(site(&c, "http://*.tehas {").contains("import not_the_sample\n"));
    assert!(
        c.contains(&format!(
            "(not_the_sample) {{\n    @sample remote_ip {}\n    header @sample Proxy-Status \"industry; error=http_request_denied\"\n    respond @sample 403\n}}\n",
            sample.address
        )),
        "{c}"
    );
}

/// Obeya beside a registered annex: each is shut out of the other's site,
/// and both of the gateway's. Without the lines that name the annex, and
/// the marks, the file is what it is without the annex.
#[test]
fn beside_obeya_each_keeps_to_its_own() {
    let (_d, s) = settings_with(&[("sample", 1)]);
    let ip = bridge(&s).unwrap().0;
    let mut sites = Sites::of(&s, ip);
    sites.gateway = Some(std::net::SocketAddr::new(ip.into(), 8480));
    sites.obeya = Some(ObeyaNames {
        address: obeya_address(ip),
        port: 8493,
    });
    let sample = names(&s).remove(0);
    let with = caddyfile_with("tehas", ip, PREFIX, &sites, &[(sample.clone(), true)]);
    let shut_to =
        |head: &str, name: &str| site(&with, head).contains(&format!("import not_the_{name}\n"));
    assert!(shut_to("http://obeya.tehas {", "sample"));
    assert!(!shut_to("http://obeya.tehas {", "obeya"));
    assert!(shut_to("http://sample.tehas {", "obeya"));
    assert!(!shut_to("http://sample.tehas {", "sample"));
    for name in ["obeya", "sample"] {
        assert!(shut_to("http://gateway.tehas {", name), "{name}");
    }

    // The marks of the proxy's refusals are there for the annex alone.
    let with: String = with
        .split_inclusive('\n')
        .filter(|l| !l.contains("Proxy-Status"))
        .collect();
    // Its site first, while its lines are whole; the guard in a factory's
    // site stands deeper than the others'.
    let own = [
        format!("\n{}\n", site(&with, "http://sample.tehas {")),
        "        import not_the_sample\n".to_owned(),
        "    import not_the_sample\n".to_owned(),
        format!(
            "(not_the_sample) {{\n    @sample remote_ip {0}\n    respond @sample 403\n}}\n\n",
            sample.address
        ),
        way_in("sample", sample.address),
    ];
    let mut rest = with.clone();
    for lines in &own {
        assert!(rest.contains(lines), "{lines}");
        rest = rest.replace(lines, "");
    }
    assert_eq!(rest, caddyfile_with("tehas", ip, PREFIX, &sites, &[]));
}

/// Each 403 of the proxy's says that it is, but the one of Obeya's guard; and
/// no site lets what is behind it say so (#3346).
#[test]
fn a_refusal_of_the_proxys_is_marked_and_no_other() {
    let (_d, s) = settings_with(&[("sample", 1)]);
    let ip = bridge(&s).unwrap().0;
    let mut sites = Sites::of(&s, ip);
    sites.gateway = Some(std::net::SocketAddr::new(ip.into(), 8480));
    sites.annex_views = vec!["sample".to_owned()];
    sites.obeya = Some(ObeyaNames {
        address: obeya_address(ip),
        port: 8493,
    });
    let sample = names(&s).remove(0);
    let c = caddyfile_with("tehas", ip, PREFIX, &sites, &[(sample, false)]);
    let lines: Vec<&str> = c.lines().map(str::trim).collect();
    let mut refusals = 0;
    for (n, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix("respond @") else {
            continue;
        };
        refusals += 1;
        let who = rest.split(' ').next().unwrap();
        let mark = format!("header @{who} Proxy-Status \"industry; error=http_request_denied\"");
        assert_eq!(lines[n - 1] == mark, who != "obeya", "{who}: {c}");
    }
    assert_eq!(refusals, 9, "{c}");
    let blocks: Vec<&str> = c.split("reverse_proxy ").skip(1).collect();
    assert_eq!(blocks.len(), 12, "{c}");
    let named = lines.iter().filter(|l| l.contains("Proxy-Status")).count();
    assert_eq!(named, refusals - 1 + blocks.len(), "nowhere else: {c}");
    for block in blocks {
        let inside = &block[..block.find("\n    }\n").unwrap()];
        assert!(inside.contains("header_down -Proxy-Status"), "{block}");
    }
}

/// With no annex registered the file is what it was.
#[test]
fn with_no_annex_registered_nothing_changes() {
    let (_d, s) = settings_with(&[]);
    let ip = bridge(&s).unwrap().0;
    assert_eq!(
        file(&s, &[]),
        caddyfile_of("tehas", ip, PREFIX, &Sites::of(&s, ip))
    );
    assert!(!file(&s, &[]).contains("Proxy-Status"));
}

/// The container of `a` as an apply leaves it.
fn stands(f: &Fake, a: &Annex) {
    let own = Service::annex(&a.spec).unwrap();
    f.made(own, pinned(a.address));
    has(f, a, &format!("{} 2001:db8::1", a.address));
}

fn pinned(address: Ipv4Addr) -> Nic {
    Nic {
        port_isolated: true,
        ipv4: Some(address),
        ipv4_filtered: true,
    }
}

pub(crate) fn has(f: &Fake, a: &Annex, addresses: &str) {
    let ask = format!("exec {}: hostname -I", a.spec.name);
    f.answer(&[ask.as_str()], 0, addresses);
}

/// The settings of [`settings_with`]'s `d`, loaded as a run loads them.
pub(crate) fn loaded(l: &Layout, d: &std::path::Path) -> Loaded {
    provision::layout::load_settings(l, &d.join("repo")).unwrap_or_else(|p| panic!("{p}"))
}

/// Runs [`write`] on `f`, and gives the workshop's site and what was said.
fn written(f: &Fake, l: &Layout, d: &std::path::Path) -> (String, String) {
    let mut said = Vec::new();
    write(f, l, "tehas", &loaded(l, d), &mut |line| {
        said.push(line.to_owned())
    })
    .unwrap_or_else(|e| panic!("{e:?}"));
    let c = std::fs::read_to_string(l.root.join("etc/caddy/Caddyfile")).unwrap();
    (site(&c, WORKSHOP).to_owned(), said.join("\n"))
}

/// The lock is held at every line a run says, from what the host answered
/// to Caddy's start, and let go at the end.
#[test]
fn a_write_holds_the_lock_from_the_question_to_the_start() {
    let (d, _) = settings_with(&[("sample", 1)]);
    let l = Layout::under(&d.join("root"));
    let f = Fake::default();
    let free = || files::Lock::new().take(&l.names_lock()).is_ok();
    let mut said = Vec::new();
    write(&f, &l, "tehas", &loaded(&l, &d), &mut |line| {
        assert!(!free(), "free at {line}");
        said.push(line.to_owned());
    })
    .unwrap();
    let said = said.join("\n");
    assert!(
        said.contains("annex sample: its container is not found"),
        "{said}"
    );
    assert!(said.contains("Caddy: the factories' names"), "{said}");
    assert!(free(), "not let go");
}

/// Where [`a_killed_write_lets_go_of_the_lock`]'s child writes the names.
const CHILD: &str = "INDUSTRY_TEST_NAMES_CHILD";

/// A run killed with SIGKILL while it holds the lock leaves the lock's file
/// and nothing that holds it: the next run waits for nobody. The child is
/// this test again, which stops for good at the first line it says.
#[test]
fn a_killed_write_lets_go_of_the_lock() {
    let child_of = std::env::var_os(CHILD);
    let (d, _) = settings_with(&[("sample", 1)]);
    let f = Fake::default();
    if let Some(root) = child_of {
        let l = Layout::under(std::path::Path::new(&root));
        let _ = write(&f, &l, "tehas", &loaded(&l, &d), &mut |_| {
            std::fs::write(l.root.join("said"), "").unwrap();
            loop {
                std::thread::park();
            }
        });
        return;
    }
    let l = Layout::under(&d.join("root"));
    let lock = l.names_lock();
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "annex_names::a_killed_write_lets_go_of_the_lock"])
        .env(CHILD, &l.root)
        .env("TMPDIR", &*d)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // The lock is not touched until the child has said its first line: a
    // look at it is a hold of it, which the child would wait for.
    let said = l.root.join("said");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !said.exists() && child.try_wait().unwrap().is_none() && std::time::Instant::now() < until
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let was_held = matches!(files::Lock::new().take(&lock), Err(files::Locked::Held(_)));
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(was_held, "the child never held the lock");
    assert!(lock.is_file(), "its file stays");
    let (_, said) = written(&f, &l, &d);
    assert!(!said.contains("another run"), "{said}");
}

/// A run that finds the lock held waits for it, says so, and only then asks
/// the host.
#[test]
fn a_write_waits_for_the_one_before_it() {
    let (d, s) = settings_with(&[("sample", 1)]);
    let sample = &names(&s)[0];
    let l = Layout::under(&d.join("root"));
    let f = Fake::default();
    stands(&f, sample);
    std::fs::create_dir_all(l.names_lock().parent().unwrap()).unwrap();
    let held = files::Lock::new().take(&l.names_lock()).unwrap();
    let mut said = Vec::new();
    let mut held = Some(held);
    write(&f, &l, "tehas", &loaded(&l, &d), &mut |line| {
        if let Some(held) = held.take() {
            assert!(f.ran().is_empty(), "asked while another run writes");
            // The other run goes on for a moment after this one began to wait.
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(500));
                drop(held);
            });
        }
        said.push(line.to_owned());
    })
    .unwrap();
    assert!(
        said[0].contains("another run writes the proxy's names"),
        "{said:?}"
    );
    let (_, again) = written(&f, &l, &d);
    assert!(!again.contains("another run"), "{again}");
}

/// Two runs, and the one that loaded the older settings gets the lock last:
/// it writes nothing, so the guard of the annex the newer ones added stays.
#[test]
fn a_run_with_older_settings_that_comes_last_writes_nothing() {
    let (d, _) = settings_with(&[("sample", 1)]);
    let l = Layout::under(&d.join("root"));
    let toml = d.join("repo/industry.toml");
    let both = std::fs::read_to_string(&toml).unwrap();
    let alone = both.split("\n[annex.sample]").next().unwrap();
    std::fs::write(&toml, alone).unwrap();
    let older = loaded(&l, &d);
    std::fs::write(&toml, &both).unwrap();

    let caddyfile = l.root.join("etc/caddy/Caddyfile");
    std::fs::create_dir_all(l.names_lock().parent().unwrap()).unwrap();
    let mut held = Some(files::Lock::new().take(&l.names_lock()).unwrap());
    let mut newer = String::new();
    let f = Fake::default();
    let why = write(&f, &l, "tehas", &older, &mut |_| {
        // The older run waits here while the newer one writes.
        if let Some(held) = held.take() {
            drop(held);
            written(&Fake::default(), &l, &d);
            newer = std::fs::read_to_string(&caddyfile).unwrap();
        }
    })
    .unwrap_err();
    let Stop::Failed(why) = why else {
        panic!("{why:?}");
    };
    assert!(why.contains("changed since this run read them"), "{why}");
    assert!(why.contains("run this again"), "{why}");
    assert!(newer.contains("sample"), "{newer}");
    assert_eq!(std::fs::read_to_string(&caddyfile).unwrap(), newer);
    assert_eq!(f.ran(), Vec::<String>::new());
}

/// An annex moved to another slot is a change of its address alone.
#[test]
fn a_slot_that_moved_refuses_a_run_with_the_old_one() {
    let (d, _) = settings_with(&[("sample", 1)]);
    let l = Layout::under(&d.join("root"));
    let older = loaded(&l, &d);
    let toml = d.join("repo/industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, text.replace("slot = 1", "slot = 2")).unwrap();
    let f = Fake::default();
    let Err(Stop::Failed(why)) = write(&f, &l, "tehas", &older, &mut |_| ()) else {
        panic!("written");
    };
    assert!(why.starts_with("the settings changed"), "{why}");
    assert_eq!(f.ran(), Vec::<String>::new());
}

/// The suffix of the names is init's answer: a run that read another one
/// before is refused, and one that read this one is not.
#[test]
fn a_suffix_that_changed_refuses_a_run_with_the_old_one() {
    let (d, _) = settings_with(&[("sample", 1)]);
    let l = Layout::under(&d.join("root"));
    let answers = provision::layout::Answers {
        settings_url: "https://git.example.org/acme/settings".to_owned(),
        settings_dir: None,
        names: Some("newer".to_owned()),
    };
    provision::layout::save(&l, &answers).unwrap();
    let f = Fake::default();
    let Err(Stop::Failed(why)) = write(&f, &l, "tehas", &loaded(&l, &d), &mut |_| ()) else {
        panic!("written");
    };
    assert!(why.starts_with("init's answers changed"), "{why}");
    assert_eq!(f.ran(), Vec::<String>::new());
    write(&f, &l, "newer", &loaded(&l, &d), &mut |_| ()).unwrap();
    let none = provision::layout::Answers {
        names: None,
        ..answers
    };
    provision::layout::save(&l, &none).unwrap();
    let gone = write(&f, &l, "newer", &loaded(&l, &d), &mut |_| ());
    assert!(matches!(gone, Err(Stop::Failed(_))), "{gone:?}");
}

/// A change of the settings that gives the same names refuses nobody.
/// Settings that no longer load are refused in their own words.
#[test]
fn only_a_change_of_the_names_refuses_a_run() {
    let (d, _) = settings_with(&[("sample", 1)]);
    let l = Layout::under(&d.join("root"));
    let older = loaded(&l, &d);
    let toml = d.join("repo/industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let other = text.replace("tag = \"v1.0.0\"", "tag = \"v1.0.1\"");
    assert_ne!(other, text);
    std::fs::write(&toml, other).unwrap();
    write(&Fake::default(), &l, "tehas", &older, &mut |_| ()).unwrap();

    std::fs::write(&toml, text.replace("slot = 1", "slot = 17")).unwrap();
    let f = Fake::default();
    let Err(Stop::Settings(why)) = write(&f, &l, "tehas", &older, &mut |_| ()) else {
        panic!("written");
    };
    assert!(why.contains("slot"), "{why}");
    assert!(why.contains("no longer load"), "{why}");
    assert_eq!(f.ran(), Vec::<String>::new());
}

/// Pinned, filtered, isolated and found at its address: each of them is
/// needed, and the one that fails is not made up for by the others.
#[test]
fn the_way_in_opens_only_to_a_container_found_at_its_address() {
    let (d, s) = settings_with(&[("sample", 1)]);
    let sample = &names(&s)[0];
    let own = Service::annex(&sample.spec).unwrap();
    let l = Layout::under(&d.join("root"));
    let at = sample.address;
    let next = Ipv4Addr::from(u32::from(at) - 1);

    let f = Fake::default();
    stands(&f, sample);
    let (site, said) = written(&f, &l, &d);
    assert!(site.contains(&way_in("sample", at)), "{site}");
    assert!(!said.contains("annex sample"), "{said}");

    let shut = |what: &str, f: &Fake| {
        let (site, said) = written(f, &l, &d);
        assert!(!site.contains("path_regexp"), "{what}: {site}");
        assert!(
            said.contains(&format!(
                "annex sample: its container is not found at {at}, isolated, pinned and filtered there"
            )),
            "{what}: {said}"
        );
    };
    shut("not there yet", &Fake::default());

    // A factory's machine was given the address by lease, so the annex's
    // container, pinned there, has none.
    let f = Fake::default();
    f.made(own, pinned(at));
    has(&f, sample, "");
    let factory = Target::of("acme-web").unwrap();
    f.port()
        .machine(&factory, Presence::Running)
        .with_nic(&factory, Some(pinned(at)));
    shut("held by a factory", &f);

    for (what, nic) in [
        (
            "no filter",
            Nic {
                ipv4_filtered: false,
                ..pinned(at)
            },
        ),
        (
            "not isolated",
            Nic {
                port_isolated: false,
                ..pinned(at)
            },
        ),
        (
            "no pin",
            Nic {
                ipv4: None,
                ..pinned(at)
            },
        ),
        ("another pin", pinned(next)),
    ] {
        let f = Fake::default();
        stands(&f, sample);
        f.made(own, nic);
        shut(what, &f);
    }

    // Pinned, but somebody else had the address when it asked.
    let f = Fake::default();
    f.made(own, pinned(at));
    has(&f, sample, &next.to_string());
    shut("found elsewhere", &f);

    let f = Fake::default();
    f.there(own, Presence::Stopped)
        .with_nic(&Target::Service(own), Some(pinned(at)));
    has(&f, sample, &at.to_string());
    shut("stopped", &f);
}

/// An annex that had its way in and lost its filter since loses it at the
/// next run, and Caddy is started again for it.
#[test]
fn a_container_that_lost_its_filter_loses_its_way_in() {
    let (d, s) = settings_with(&[("sample", 1)]);
    let sample = &names(&s)[0];
    let own = Service::annex(&sample.spec).unwrap();
    let l = Layout::under(&d.join("root"));
    let f = Fake::default();
    stands(&f, sample);
    assert!(written(&f, &l, &d).0.contains("path_regexp"));

    let f = Fake::default();
    stands(&f, sample);
    f.made(
        own,
        Nic {
            ipv4_filtered: false,
            ..pinned(sample.address)
        },
    );
    let (site, said) = written(&f, &l, &d);
    assert!(!site.contains("path_regexp"), "{site}");
    assert!(said.contains("annex sample"), "{said}");
    assert!(
        f.ran()
            .iter()
            .any(|line| line.contains("systemctl restart caddy"))
    );
}

/// The first annex the settings register, and the last one they take out:
/// each writes the file and starts Caddy again once, a run between them does
/// neither, and the file of before comes back byte for byte (#3346).
#[test]
fn the_first_annex_in_and_the_last_one_out_change_the_file_once_each() {
    let (d, _) = settings_with(&[("sample", 1)]);
    let l = Layout::under(&d.join("root"));
    let toml = d.join("repo/industry.toml");
    let with = std::fs::read_to_string(&toml).unwrap();
    let without = with.split("\n[annex.sample]").next().unwrap();
    // The fake host writes no file: the word that the first run made.
    let word = l.root.join("etc/caddy/industry-workshop.word");
    std::fs::create_dir_all(word.parent().unwrap()).unwrap();
    std::fs::write(&word, "header_up x-industry-caller-word 5ec0\n").unwrap();
    let run = |settings: &str| {
        std::fs::write(&toml, settings).unwrap();
        let f = Fake::default();
        written(&f, &l, &d);
        let starts = f
            .ran()
            .iter()
            .filter(|line| line.contains("systemctl restart caddy"))
            .count();
        let file = std::fs::read_to_string(l.root.join("etc/caddy/Caddyfile")).unwrap();
        (file, starts)
    };
    let (before, _) = run(without);
    assert!(!before.contains("Proxy-Status"), "{before}");
    let (first, starts) = run(&with);
    assert!(first.contains("Proxy-Status"), "{first}");
    assert_eq!(starts, 1, "the first annex");
    assert_eq!(run(&with), (first, 0), "the same settings again");
    assert_eq!(run(without), (before, 1), "the last annex out");
}
