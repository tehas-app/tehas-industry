//! An annex the settings register at the proxy (#3224): its site, its guard
//! on every other site, and its way to the workshop, which is there only
//! while its container is found at its address, pinned and filtered there.

use std::net::Ipv4Addr;

use crate::common::Fake;
use crate::workshop::{KEPT, has_all_of_now, line_of};
use provision::layout::{Layout, Loaded};
use provision::{Nic, Presence, Service, Target};
use service_containers::names::{Annex, Split, caddyfile_of, caddyfile_split, caddyfile_with};
use service_containers::workshop::{SERVED_BY, ServedBy, Stop};
use settings::Settings;
use settings::bridge::{CALLER_HEADER, CALLER_WORD, PREFIX, bridge, obeya_address};
use settings::view::{ObeyaNames, Sites};

/// The names written by a run that has the workshop's container to itself: who
/// waits for whom there is no matter of these tests.
pub(crate) fn write(
    f: &Fake,
    l: &Layout,
    domain: &str,
    loaded: &Loaded,
    say: &mut impl FnMut(&str),
) -> Result<bool, Stop> {
    let own = testing::TestDir::new("industry-names-alone");
    let held = service_containers::workshop::alone(&Layout::under(&own), "init").unwrap();
    service_containers::names::write(f, l, &held, domain, loaded, say)
}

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

/// Whether the site lets the annex `name` at `address` through to its paths:
/// at each of its refusals, or at none, and nobody else at any.
fn lets_in(site: &str, name: &str, address: Ipv4Addr) -> bool {
    let flat = |text: &str| text.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    let (flat, way) = (flat(site), flat(&way_in(name, address)));
    let refusals = flat.matches("respond @denied ").count();
    let let_in = flat.matches("not {").count();
    assert!(refusals > 0, "{site}");
    assert_eq!(flat.matches(&way).count(), let_in, "{site}");
    assert!([0, refusals].contains(&let_in), "{site}");
    let_in > 0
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
    assert!(lets_in(&site, "sample", at), "{site}");
    assert!(!said.contains("annex sample"), "{said}");

    let shut = |what: &str, f: &Fake| {
        let (site, said) = written(f, &l, &d);
        assert!(!lets_in(&site, "sample", at), "{what}: {site}");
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
    let site = written(&f, &l, &d).0;
    assert!(lets_in(&site, "sample", sample.address), "{site}");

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
    assert!(!lets_in(&site, "sample", sample.address), "{site}");
    assert!(said.contains("annex sample"), "{said}");
    assert!(
        f.ran()
            .iter()
            .any(|line| line.contains("systemctl restart caddy"))
    );
}

/// `init` writes the names for who has the people's address in this release, as
/// `workshop create` does: with the program there the annexes have their port.
/// Not before `workshop create` has handed the workshop its sockets: until then
/// nobody hears that port, and the workshop answers the annexes at its own.
#[test]
fn the_names_go_by_who_has_the_address_in_this_release() {
    let (d, _) = settings_with(&[("sample", 1)]);
    let l = Layout::under(&d.join("root"));
    let (site, _) = written(&Fake::default(), &l, &d);
    assert!(!site.contains("port 811\n"), "{site}");
    let f = Fake::default();
    f.made(Service::Workshop, provision::create::ISOLATED);
    let hands_over = "/etc/systemd/system/industry-workshop.service.d/interface.conf";
    f.seed(Service::Workshop, hands_over, "[Service]\n");
    let (site, _) = written(&f, &l, &d);
    let own_port = site.contains("port 811\n");
    assert_eq!(own_port, SERVED_BY == ServedBy::Program, "{site}");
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
    std::fs::write(&word, line_of(KEPT)).unwrap();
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

/// The file of `s` where the Interface's program has the people's address, the
/// annexes of `stand` found at theirs. `elsewhere` is registered and is run by
/// somebody else.
fn split_file(s: &Settings, ip: Ipv4Addr, stand: &[&str], elsewhere: &str) -> String {
    split_file_under(s, ip, stand, elsewhere, "tehas")
}

/// [`split_file`], where `[workshop] url` is under `suffix`.
fn split_file_under(
    s: &Settings,
    ip: Ipv4Addr,
    stand: &[&str],
    elsewhere: &str,
    suffix: &str,
) -> String {
    let annexes: Vec<(Annex, bool)> = Annex::of(s, ip)
        .into_iter()
        .map(|a| {
            let stands = stand.contains(&a.spec.name);
            (a, stands)
        })
        .collect();
    let mut registered: Vec<&str> = annexes.iter().map(|(a, _)| a.spec.name).collect();
    registered.push(elsewhere);
    let sites = Sites::of(s, ip);
    let split = Split {
        registered: &registered,
        suffix: Some(suffix),
    };
    caddyfile_split("tehas", ip, PREFIX, &sites, &annexes, Some(&split))
}

/// No site has a refusal beside a `handle`: Caddy runs the `handle` first,
/// and the refusal would never be asked.
fn no_refusal_beside_a_handle(c: &str) {
    // For each block that is open: whether it has a handle and a refusal.
    let mut open = vec![(false, false)];
    for line in c.lines().map(str::trim) {
        let here = open.last_mut().unwrap();
        here.0 |= line.starts_with("handle");
        here.1 |= line.starts_with("respond @") || line.starts_with("import not_the_");
        assert!(*here != (true, true), "a refusal beside a handle: {c}");
        if line.ends_with('{') {
            open.push((false, false));
        } else if line == "}" {
            open.pop();
        }
    }
    assert_eq!(open.len(), 1, "{c}");
}

/// With the program at the people's address, each annex and the senders have
/// their own port, by the paths of the annex's way in; what else is under the
/// annexes' address goes nowhere, and each part has the refusal.
#[test]
fn annexes_and_senders_go_to_their_own_port_where_the_program_has_the_peoples() {
    let (_d, s) = settings_with(&[("memo", 2), ("sample", 1)]);
    let ip = bridge(&s).unwrap().0;
    let whole = split_file(&s, ip, &["memo"], "away");
    let c = site(&whole, WORKSHOP);
    no_refusal_beside_a_handle(&whole);
    no_refusal_beside_a_handle(&file(&s, &["memo"]));
    for name in ["memo", "sample", "away"] {
        let way =
            format!("    @door_{name} path_regexp ^/annex/{name}/\n    handle @door_{name} {{\n");
        assert_eq!(c.matches(&way).count(), 1, "{name}: {c}");
    }
    // The senders' messages and their answers alone: the rest of /api/ is the
    // people's.
    let senders =
        "    @senders path_regexp ^/api/[^/]+/messages(/[^/]+)?$\n    handle @senders {\n";
    assert_eq!(c.matches(senders).count(), 1, "{c}");
    // What is under the annexes' address in any other case of letters, or is no
    // annex's, goes to nobody, and is asked for before the people's.
    let nobody = "    @no_door path_regexp (?i)^/annex(/|$)\n    handle @no_door {\n";
    assert_eq!(c.matches(nobody).count(), 1, "{c}");
    // The port knows neither header of the people's address, so both are taken
    // off on each way there, whoever wrote them. The program is sent both.
    let told = format!("header_up {CALLER_HEADER} {{remote_host}}\n");
    let mut ways = [0, 0];
    for way in whole.split("reverse_proxy ").skip(1) {
        let block = way.split("\n}").next().unwrap();
        let ours = block.contains("name workshop.incus\n");
        let keyed = ours && block.contains("port 811\n");
        let people = ours && !keyed;
        for header in [CALLER_HEADER, CALLER_WORD] {
            let off = block.matches(&format!("header_up -{header}\n")).count();
            assert_eq!(off, usize::from(keyed), "{header}: {way}");
        }
        assert_eq!(block.contains(&told), people, "{way}");
        let word = block.contains("import industry-workshop.word\n");
        assert_eq!(word, people, "{way}");
        ways[usize::from(keyed)] += usize::from(ours);
    }
    assert!(ways.iter().all(|n| *n > 0), "{ways:?}");
    // Caddy's own two minutes for a connection that rests: the workshop's port
    // waits longer (`LIMITS` of its inside/door.rs).
    assert!(!whole.contains("keepalive"), "{c}");
    // Under another suffix than that of `[workshop] url`, and nowhere else.
    let other = split_file_under(&s, ip, &["memo"], "away", "people.example.org");
    let asked = "            header_up Host (?i)[.]tehas(:[0-9]+)?$ .people.example.org\n";
    assert_eq!(other.replace(asked, ""), whole);
    for part in other.split("\n    handle ").skip(1) {
        let keyed = part.contains("port 811\n");
        assert_eq!(part.contains(asked), keyed, "{part}");
    }
    // The way in is the one that stands', by the same words.
    let parts: Vec<&str> = c.split("\n    handle ").skip(1).collect();
    assert_eq!(parts.len(), 6, "{c}");
    for part in &parts {
        assert_eq!(
            part.matches("path_regexp ^/annex/memo/\n            }")
                .count(),
            1
        );
        assert!(!part.contains("path_regexp ^/annex/sample/\n            }"));
        assert_eq!(part.matches("respond @denied \"refused\" 403").count(), 1);
    }
    let port = |part: &str| {
        part.split_once("port ")
            .map(|(_, p)| p[..4].trim().to_owned())
    };
    let ports: Vec<Option<String>> = parts.iter().map(|p| port(p)).collect();
    let keyed = || Some("811".to_owned());
    assert_eq!(
        ports,
        [
            keyed(),
            keyed(),
            keyed(),
            keyed(),
            None,
            Some("8490".to_owned())
        ]
    );
    assert!(parts[4].contains("respond 404"), "{c}");
    // Each way takes the proxy's mark out, and nothing else of the file changed.
    assert_eq!(c.matches("header_down -Proxy-Status").count(), 5, "{c}");
    // Every way to the people is the same text as where the workshop has their
    // address.
    let before = file(&s, &["memo"]);
    assert_eq!(
        whole.replace(site(&whole, WORKSHOP), ""),
        before.replace(site(&before, WORKSHOP), "")
    );
}

/// A server that answers each request with `name`, on a port of its own.
///
/// It says who it is, by which name it was asked, and what it was told of the
/// caller.
fn stand_in(name: &'static str) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut head = [0; 8192];
            let n = stream.read(&mut head).unwrap_or(0);
            let head = String::from_utf8_lossy(&head[..n]).into_owned();
            let asked = head.lines().find_map(|l| l.strip_prefix("Host: "));
            let lines = head.to_ascii_lowercase();
            let told: String = [CALLER_HEADER, CALLER_WORD]
                .iter()
                .flat_map(|h| {
                    let named = format!("{h}: ");
                    lines
                        .lines()
                        .filter_map(move |l| Some(format!(" {}", l.strip_prefix(&named)?)))
                })
                .collect();
            let said = format!("{name}{told} {}", asked.unwrap_or("nobody"));
            let length = said.len();
            let answer = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{said}"
            );
            let _ = stream.write_all(answer.as_bytes());
        }
    });
    port
}

/// The file as a real Caddy reads it, where one is installed: who gets where,
/// by the address it asks from and by the path. The names of the containers
/// are put in as addresses, since no container answers here.
#[test]
fn a_real_caddy_sends_each_where_the_file_says() {
    let Some(real) = looked_for() else {
        return;
    };
    for suffix in ["tehas", "people.example.org"] {
        sent_where_the_file_says(&real, suffix);
    }
}

/// A real Caddy, where there is one.
fn looked_for() -> Option<testing::RealCaddy> {
    testing::real_caddy(&[], "the file is held by its text alone")
}

/// A Caddy that runs on loopback, and its folder with its `log`.
struct Caddy {
    dir: testing::TestDir,
    child: std::process::Child,
    http: u16,
    up: bool,
    _nobody: testing::Port,
}

impl Caddy {
    /// Starts it with the file `text` of a bridge at 127.0.0.1, the
    /// workshop's own port at `people` and the annexes' at `keyed`.
    fn start(real: &testing::RealCaddy, text: &str, people: u16, keyed: u16) -> Caddy {
        let held = testing::Port::hold();
        let http = held.number();
        let mut text = text.replace(
            "    admin off\n",
            &format!("    admin off\n    http_port {http}\n"),
        );
        for (port, at) in [(8490, people), (811, keyed)] {
            for pad in ["        ", "    "] {
                let named = format!(
                    "{pad}    dynamic a {{\n{pad}        name workshop.incus\n{pad}        port {port}\n\
                     {pad}        resolvers 127.0.0.1:53\n{pad}    }}\n"
                );
                text = text.replace(&named, &format!("{pad}    to 127.0.0.1:{at}\n"));
            }
        }
        assert!(!text.contains("name workshop.incus"), "{text}");
        // No other name of a container is found: nobody answers there.
        let nobody = testing::Port::hold();
        let resolver = format!("resolvers 127.0.0.1:{}\n", nobody.number());
        text = text.replace("resolvers 127.0.0.1:53\n", &resolver);
        let dir = testing::TestDir::new("real-caddy");
        let at = dir.join("Caddyfile");
        std::fs::write(&at, &text).unwrap();
        std::fs::write(dir.join("industry-workshop.word"), line_of(KEPT)).unwrap();
        let child = real
            .command()
            .args(["run", "--adapter", "caddyfile", "--config"])
            .arg(&at)
            .env("HOME", dir.path())
            .env("XDG_DATA_HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path())
            .stderr(std::fs::File::create(dir.join("log")).unwrap())
            .spawn()
            .unwrap();
        let up = (0..100).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            std::net::TcpStream::connect(("127.0.0.1", http)).is_ok()
        });
        Caddy {
            dir,
            child,
            http,
            up,
            _nobody: nobody,
        }
    }

    /// Stops it, and gives what it wrote.
    fn stop(mut self) -> String {
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::fs::read_to_string(self.dir.join("log")).unwrap()
    }
}

/// A stand-in for the workshop that sends the start of an answer: of a page
/// that is cut off, of a stream that goes on, or of nothing.
fn cuts_off() -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            std::thread::spawn(move || {
                let mut head = [0; 8192];
                let n = stream.read(&mut head).unwrap_or(0);
                let head = String::from_utf8_lossy(&head[..n]).to_ascii_lowercase();
                assert!(
                    head.contains(&format!("{CALLER_WORD}: {KEPT}\r\n")),
                    "{head}"
                );
                let begins = format!("HTTP/1.1 200 OK\r\nx-answer: {ANSWERS}\r\n");
                if head.starts_with("get /cut/") {
                    let cut = format!("{begins}content-length: 1000\r\n\r\nabc");
                    let _ = stream.write_all(cut.as_bytes());
                }
                if head.starts_with("get /events/") {
                    let stream_of = format!(
                        "{begins}content-type: text/event-stream\r\n\
                         transfer-encoding: chunked\r\n\r\n"
                    );
                    let _ = stream.write_all(stream_of.as_bytes());
                    while stream.write_all(b"3\r\n:\n\n\r\n").is_ok() {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                }
            });
        }
    });
    port
}

/// Made-up values: of headers of a request, of its path and its query, and of a
/// header of the answer ([`cuts_off`]).
const ANSWERS: &str = "madeupanswer1";
const HEADERS: [(&str, &str); 7] = [
    ("x-made-up", "madeupvalue2"),
    ("x-made-up-too", "madeupvalue3"),
    ("x-made-up-as-well", "madeupvalue4"),
    ("authorization", "Bearer madeupbearer5"),
    ("cookie", "s=madeupcookie6"),
    ("referer", "http://made.example/?code=madeupreferer7"),
    ("x-a-name-nobody-knows", "madeupnew8"),
];
const PATH: &str = "madeuppath9";
const QUERY: &str = "code=madeupcode10&state=madeupstate11";

/// No line of a real Caddy has a header of a request or an answer, whatever its
/// name, or the address behind the host: not where the site is down or not found,
/// where an answer is cut off, where a visitor leaves a stream and where Caddy
/// refuses the call, not where the file has `debug` too, and not in the lines of a `log`
/// that somebody puts into each site. What failed, at which host and by which
/// method is there, and a line of no request comes whole. Without the file's
/// `log` each value is there that Caddy does not hide by itself, so the law sees
/// them.
#[test]
fn a_real_caddy_writes_no_header_and_no_address_behind_the_host() {
    let Some(real) = looked_for() else {
        return;
    };
    let (_d, s) = settings_with(&[("memo", 2)]);
    let ip: Ipv4Addr = "127.0.0.1".parse().unwrap();
    let ours = split_file_under(&s, ip, &["memo"], "away", "tehas");
    let debug = ours.replacen("    admin off\n", "    admin off\n    debug\n", 1);
    let each = debug.replace("    import compress\n", "    import compress\n    log\n");
    // The file's own log ends where its block does.
    let without = match each.split_once("    log {\n") {
        Some((before, log)) => format!("{before}{}", log.split_once("\n    }\n").unwrap().1),
        None => each.clone(),
    };
    for (what, text) in [
        ("ours", &ours),
        ("debug", &debug),
        ("a log of each site", &each),
        ("without", &without),
    ] {
        let log = failed_calls(&real, text);
        let seen = |made: &&str| log.contains(*made);
        let hidden = ["madeupbearer5", "madeupcookie6"];
        let made = HEADERS.map(|(_, value)| value.rsplit([' ', '=']).next().unwrap());
        let more = [KEPT, ANSWERS, PATH, "madeupcode10", "madeupstate11"];
        let made: Vec<&str> = made.into_iter().chain(more).collect();
        if what == "without" {
            let not: Vec<_> = made.iter().filter(|made| !seen(made)).collect();
            assert_eq!(not, hidden.iter().collect::<Vec<_>>(), "{log}");
            continue;
        }
        let has: Vec<_> = made.iter().filter(|made| seen(made)).collect();
        assert!(has.is_empty(), "{what}: the log has {has:?}: {log}");

        let lines: Vec<serde_json::Value> = log
            .lines()
            .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{what}: {e}: {l}")))
            .collect();
        for line in &lines {
            for field in ["uri", "headers", "resp_headers"] {
                let there = [&line[field], &line["request"][field]];
                assert!(there.iter().all(|v| v.is_null()), "{what}: {field}: {line}");
            }
        }
        let line = |says: &str| {
            let line = lines
                .iter()
                .find(|l| l["msg"].as_str().is_some_and(|m| m.contains(says)));
            line.unwrap_or_else(|| panic!("{what}: no line says {says:?}: {log}"))
        };
        for (says, host, status) in [
            ("connection refused", "industry.tehas", 502),
            ("no upstreams available", "acme-web.tehas", 503),
        ] {
            let line = line(says);
            let request = &line["request"];
            assert_eq!(request["host"], host, "{what}: {line}");
            assert_eq!(request["method"], "GET", "{what}: {line}");
            assert_eq!(request["remote_ip"], "127.0.1.1", "{what}: {line}");
            assert_eq!(line["status"], status, "{what}: {line}");
        }
        let cut = line("aborting with incomplete response");
        assert!(cut["error"].is_string(), "{what}: {cut}");
        let of_none = line("failed getting dynamic upstreams");
        assert!(of_none["request"].is_null(), "{what}: {of_none}");
        assert_eq!(of_none["level"], "error", "{what}: {of_none}");
        assert_eq!(of_none["logger"], "http.handlers.reverse_proxy", "{what}");
        assert!(of_none["ts"].is_number(), "{what}: {of_none}");
        let error = of_none["error"].as_str().unwrap_or_default();
        assert!(error.contains("acme-web.incus"), "{what}: {of_none}");
        if what == "debug" {
            line("rewrote request");
            assert!(line("upstream roundtrip")["upstream"].is_string());
        }
        if what == "a log of each site" {
            let refused = |l: &&serde_json::Value| l["status"] == 403;
            let refused = lines.iter().find(refused).expect("the refused call");
            assert_eq!(refused["request"]["host"], "industry.tehas", "{refused}");
        }
    }
}

/// One call to the gateway's site through a real Caddy, as the caller and the
/// gateway's stand-in each hold it.
struct ThroughCaddy {
    caddy: Caddy,
    caller: std::net::TcpStream,
    gateway: std::net::TcpStream,
}

/// A caller asks for a stream at the gateway's site of the file that industry
/// writes, and the call has come to the gateway's stand-in.
fn call_through(real: &testing::RealCaddy) -> ThroughCaddy {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let sites = Sites {
        gateway: Some(listener.local_addr().unwrap()),
        ..Sites::default()
    };
    let text = caddyfile_of("tehas", "127.0.0.1".parse().unwrap(), PREFIX, &sites);
    let caddy = Caddy::start(real, &text, 9, 9);
    assert!(caddy.up, "{}", caddy.stop());
    let mut caller = std::net::TcpStream::connect(("127.0.0.1", caddy.http)).unwrap();
    let body = r#"{"model":"chat","stream":true}"#;
    let ask = format!(
        "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gateway.tehas\r\n\
         content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    caller.write_all(ask.as_bytes()).unwrap();
    let (mut gateway, _) = listener.accept().unwrap();
    for end in [&caller, &gateway] {
        end.set_read_timeout(Some(CADDYS_TIME)).unwrap();
    }
    let mut asked = Vec::new();
    while !asked.ends_with(b"}") {
        let mut part = [0; 4096];
        let n = gateway.read(&mut part).unwrap();
        assert!(n > 0, "{}", String::from_utf8_lossy(&asked));
        asked.extend_from_slice(&part[..n]);
    }
    ThroughCaddy {
        caddy,
        caller,
        gateway,
    }
}

/// How long a real Caddy has for what it does at once.
const CADDYS_TIME: std::time::Duration = std::time::Duration::from_secs(10);

#[test]
fn a_real_caddy_ends_the_call_at_the_gateway_when_the_caller_leaves() {
    use std::io::Read;
    let Some(real) = looked_for() else {
        return;
    };
    let mut through = call_through(&real);
    drop(through.caller);
    let end = through.gateway.read(&mut [0; 1]);
    through.caddy.stop();
    let ended = match &end {
        Ok(n) => *n == 0,
        Err(e) => e.kind() == std::io::ErrorKind::ConnectionReset,
    };
    assert!(ended, "the call goes on without its caller: {end:?}");
}

/// Each event is with the caller before the gateway sends the next one.
#[test]
fn a_real_caddy_passes_the_gateways_events_on_one_by_one() {
    use std::io::{Read, Write};
    let Some(real) = looked_for() else {
        return;
    };
    let mut through = call_through(&real);
    // Caddy 2.6.2 may cut a call with a body whose streamed answer begins at
    // once. Whether a model ever begins this soon is not measured.
    std::thread::sleep(std::time::Duration::from_millis(100));
    let mut send = |text: &str| through.gateway.write_all(text.as_bytes()).unwrap();
    send(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
         transfer-encoding: chunked\r\n\r\n",
    );
    let mut got = String::new();
    let mut late = None;
    for event in ["data: one\n\n", "data: two\n\n", "data: three\n\n"] {
        send(&format!("{:x}\r\n{event}\r\n", event.len()));
        while late.is_none() && !got.contains(event) {
            let mut part = [0; 4096];
            match through.caller.read(&mut part) {
                Ok(n) if n > 0 => got.push_str(&String::from_utf8_lossy(&part[..n])),
                other => late = Some(format!("{event:?} did not come by itself: {other:?}")),
            }
        }
    }
    through.caddy.stop();
    assert_eq!(late, None, "{got}");
}

/// What a real Caddy with the file `text` writes of calls that fail, each with
/// [`HEADERS`], [`PATH`] and [`QUERY`].
fn failed_calls(real: &testing::RealCaddy, text: &str) -> String {
    let down = testing::Port::hold();
    let caddy = Caddy::start(real, text, cuts_off(), down.number());
    if caddy.up {
        for (from, host, path) in [
            ("127.0.1.1", "industry", "annex/memo"),
            ("127.0.1.1", "acme-web", "page"),
            ("127.0.1.1", "acme-web", "health"),
            ("127.0.1.1", "industry", "cut"),
            ("127.0.1.1", "industry", "none"),
            ("127.0.1.1", "industry", "events"),
            ("127.0.0.77", "industry", "refused"),
            ("127.0.1.1", "no.site.of", "none"),
        ] {
            let made = match path {
                "health" => format!("{path}?{QUERY}"),
                _ => format!("{path}/{PATH}?{QUERY}"),
            };
            call(&caddy, from, host, &made);
        }
    }
    all_it_wrote(caddy)
}

/// One call with [`HEADERS`].
fn call(caddy: &Caddy, from: &str, host: &str, path: &str) {
    let mut curl = std::process::Command::new("curl");
    curl.args(["-q", "-s", "-o", "/dev/null", "--max-time", "1"])
        .args(["--interface", from, "-H", &format!("Host: {host}.tehas")])
        .arg(format!("http://127.0.0.1:{}/{path}", caddy.http));
    for (name, value) in HEADERS {
        curl.args(["-H", &format!("{name}: {value}")]);
    }
    curl.status().expect("curl runs");
}

/// What `caddy` wrote until a moment after its last call.
fn all_it_wrote(caddy: Caddy) -> String {
    std::thread::sleep(std::time::Duration::from_millis(500));
    let up = caddy.up;
    let log = caddy.stop();
    assert!(up, "{log}");
    log
}

/// A host without a workshop has the same log: a failed call to the gateway's
/// name leaves its host there, and no header and no address behind the host.
#[test]
fn a_real_caddy_without_a_workshop_writes_no_more_of_a_call_to_the_gateway() {
    let ip: Ipv4Addr = "127.0.0.1".parse().unwrap();
    let down = testing::Port::hold();
    let sites = Sites {
        gateway: Some(down.at()),
        ..Sites::default()
    };
    let text = caddyfile_of("tehas", ip, PREFIX, &sites);
    if let Some(real) = looked_for() {
        let caddy = Caddy::start(&real, &text, 0, 0);
        if caddy.up {
            call(&caddy, "127.0.1.1", "gateway", &format!("{PATH}?{QUERY}"));
        }
        let log = all_it_wrote(caddy);
        assert!(log.contains("connection refused"), "{log}");
        assert!(log.contains(r#""host":"gateway.tehas""#), "{log}");
        let made = HEADERS.map(|(_, value)| value);
        for made in made.iter().chain(&[PATH, QUERY]) {
            assert!(!log.contains(made), "the log has {made}: {log}");
        }
    }
    assert!(has_all_of_now(&text), "{text}");
}

fn sent_where_the_file_says(real: &testing::RealCaddy, suffix: &str) {
    let (_d, s) = settings_with(&[("memo", 2), ("sample", 1)]);
    let ip: Ipv4Addr = "127.0.0.1".parse().unwrap();
    let text = split_file_under(&s, ip, &["memo"], "away", suffix);
    let people = stand_in("people");
    let keyed = stand_in("keyed");
    let caddy = Caddy::start(real, &text, people, keyed);
    let (http, up) = (caddy.http, caddy.up);
    let ask = |from: &str, host: &str, method: &str, path: &str| {
        let out = std::process::Command::new("curl")
            .args([
                "-q",
                "-sS",
                "--max-time",
                "10",
                "--path-as-is",
                "-X",
                method,
            ])
            .args(["--interface", from, "-H", &format!("Host: {host}.tehas")])
            // What the caller writes there reaches nobody: the people's end is
            // told by Caddy, and the keyed one nothing.
            .args(["-H", &format!("{CALLER_HEADER}: 192.0.2.9")])
            .args(["-H", &format!("{CALLER_WORD}: 5ec0")])
            .args([
                "-w",
                " %{http_code}",
                &format!("http://127.0.0.1:{http}{path}"),
            ])
            .output()
            .expect("curl runs");
        String::from_utf8(out.stdout).unwrap()
    };
    let memo = Annex::of(&s, ip)[0].address.to_string();
    let sample = Annex::of(&s, ip)[1].address.to_string();
    let (tailnet, machine) = ("127.0.1.1", "127.0.0.77");
    let cases = [
        (tailnet, "industry", "GET", "/", "people 200"),
        (tailnet, "industry", "GET", "/annex/memo/x", "keyed 200"),
        (tailnet, "industry", "GET", "/annex/away/x", "keyed 200"),
        (tailnet, "industry", "GET", "//annex/memo/x", "keyed 200"),
        (
            tailnet,
            "industry",
            "GET",
            "/x/../annex/memo/x",
            "keyed 200",
        ),
        (tailnet, "industry", "GET", "/annex%2Fmemo/x", "keyed 200"),
        (tailnet, "industry", "GET", "/ANNEX/memo/x", " 404"),
        (tailnet, "industry", "GET", "/annex/Memo/x", " 404"),
        (tailnet, "industry", "GET", "/annex/memory/x", " 404"),
        (tailnet, "industry", "GET", "/annex/nobody/x", " 404"),
        (tailnet, "industry", "GET", "/annex", " 404"),
        (tailnet, "industry", "GET", "/annexes", "people 200"),
        (
            tailnet,
            "chat",
            "POST",
            "/api/acme-web/messages",
            "keyed 200",
        ),
        (
            tailnet,
            "chat",
            "GET",
            "/api/acme-web/messages/4",
            "keyed 200",
        ),
        (
            tailnet,
            "chat",
            "GET",
            "/api/acme-web/messages/4/5",
            "people 200",
        ),
        (tailnet, "chat", "GET", "/api/acme-web/other", "people 200"),
        // A container on the bridge: nowhere, and an annex on its own paths alone.
        (machine, "industry", "GET", "/", "refused 403"),
        (machine, "industry", "GET", "/annex/memo/x", "refused 403"),
        (machine, "industry", "GET", "/annex/nobody", "refused 403"),
        (
            machine,
            "chat",
            "POST",
            "/api/acme-web/messages",
            "refused 403",
        ),
        (&memo, "industry", "GET", "/annex/memo/x", "keyed 200"),
        (&memo, "industry", "GET", "/annex/away/x", "refused 403"),
        (
            &memo,
            "industry",
            "GET",
            "/annex/memo/../../",
            "refused 403",
        ),
        (&memo, "industry", "GET", "/", "refused 403"),
        (
            &memo,
            "chat",
            "POST",
            "/api/acme-web/messages",
            "refused 403",
        ),
        // One whose container does not stand has no way in.
        (&sample, "industry", "GET", "/annex/sample/x", "refused 403"),
    ];
    let got: Vec<String> = match up {
        true => cases
            .iter()
            .map(|(from, host, method, path, _)| ask(from, host, method, path))
            .collect(),
        false => Vec::new(),
    };
    let log = caddy.stop();
    assert!(up, "{log}");
    for (case, got) in cases.iter().zip(got) {
        // The workshop's own port is asked by the names of `[workshop] url`.
        let want = match case.4.split_once(' ') {
            Some(("keyed", code)) => format!("keyed {}.{suffix} {code}", case.1),
            Some(("people", code)) => format!("people {} {KEPT} {}.tehas {code}", case.0, case.1),
            _ => case.4.to_owned(),
        };
        assert_eq!(got, want, "{suffix}: {case:?}");
    }
}
