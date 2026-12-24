//! An annex the settings no longer run (#3224): its container goes first,
//! its guard at the proxy last.

use crate::annex_names::{loaded, settings_with};
use crate::common::Fake;
use provision::create::Runner;
use provision::layout::{Answers, Layout};
use provision::{Call, MachineName, MachineState, Machines, Nic, Note, Presence, Service, Target};
use service_containers::names::{Annex, write};
use settings::bridge::bridge;

/// A host that runs `sample` and `other`, each with its mark and at its
/// slot's address, and whose settings then lose `sample` as `edit` says.
struct Host {
    f: Fake,
    l: Layout,
    d: testing::TestDir,
    sample: Service,
}

fn host(edit: fn(&str) -> String) -> Host {
    let (d, s) = settings_with(&[("other", 2), ("sample", 1)]);
    let l = Layout::under(&d.join("root"));
    let f = Fake::default();
    let mut sample = None;
    for a in Annex::of(&s, bridge(&s).unwrap().0) {
        let own = Service::annex(&a.spec).unwrap();
        let nic = Nic {
            port_isolated: true,
            ipv4: Some(a.address),
            ipv4_filtered: true,
        };
        f.made(own, nic);
        crate::annex_names::has(&f, &a, &a.address.to_string());
        let name = MachineName::new(a.spec.name).unwrap();
        f.machines()
            .set_note(&name, Note::Annex, a.spec.name)
            .unwrap();
        service_containers::annex_launched(&l, &loaded(&l, &d), a.spec.name, &mut |_| ()).unwrap();
        if a.spec.name == "sample" {
            sample = Some(own);
        }
    }
    write(&f, &l, "tehas", &loaded(&l, &d), &mut |_| ()).unwrap();
    assert!(caddyfile(&l).contains("http://sample.tehas"));
    let toml = d.join("repo/industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, edit(&text)).unwrap();
    Host {
        f,
        l,
        d,
        sample: sample.unwrap(),
    }
}

fn caddyfile(l: &Layout) -> String {
    std::fs::read_to_string(l.root.join("etc/caddy/Caddyfile")).unwrap()
}

/// The annexes whose containers are recorded.
fn records(l: &Layout) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(l.annex_containers())
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

/// How often the host was asked which containers it has of annexes.
fn asks(f: &Fake) -> usize {
    let calls = f.port().calls();
    calls.iter().filter(|c| matches!(c, Call::Annexes)).count()
}

/// The entry of `sample`, the last of the file, taken out.
fn taken_out(text: &str) -> String {
    text.split("\n[annex.sample]").next().unwrap().to_owned()
}

/// Its release and its slot taken out, and its listen: it runs elsewhere now.
fn runs_elsewhere(text: &str) -> String {
    let (before, entry) = text.split_once("\n[annex.sample]").unwrap();
    let entry = entry.split("\n[annex.sample.release]").next().unwrap();
    let kept: Vec<&str> = entry
        .lines()
        .filter(|l| !l.starts_with("slot") && !l.starts_with("listen"))
        .collect();
    format!("{before}\n[annex.sample]{}\n", kept.join("\n"))
}

#[test]
fn a_container_whose_annex_is_gone_stops_before_its_guard_goes() {
    for edit in [taken_out, runs_elsewhere] {
        let h = host(edit);
        let t = Target::Service(h.sample);
        let before = caddyfile(&h.l);
        let from = h.f.ran().len();
        let mut said = Vec::new();
        write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |line| {
            if line.starts_with("annex sample") {
                assert_eq!(caddyfile(&h.l), before, "its guard went first");
            }
            said.push(line.to_owned());
        })
        .unwrap();
        let ran = &h.f.ran()[from..];
        assert_eq!(
            ran[..2],
            ["stop sample in any case", "unplug sample"],
            "{ran:?}"
        );
        assert!(!ran.iter().any(|c| c.contains("other")), "{ran:?}");
        assert!(!caddyfile(&h.l).contains("http://sample.tehas"));
        assert!(caddyfile(&h.l).contains("http://other.tehas"));
        assert_eq!(h.f.machines().state(&t), Ok(Presence::Stopped));
        assert_eq!(h.f.machines().unplug(&t), Ok(false), "it has no card");
        assert!(h.f.machines().exists(&t).unwrap(), "what it holds stays");
        assert!(said[0].contains("What it holds stays in it"), "{said:?}");

        // Once done it is neither done nor said again, and not asked.
        assert_eq!(records(&h.l), ["other"]);
        let from = h.f.ran().len();
        let asked = asks(&h.f);
        write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |line| {
            assert!(!line.contains("sample"), "{line}");
        })
        .unwrap();
        let ran = &h.f.ran()[from..];
        assert!(!ran.iter().any(|c| c.contains("sample")), "{ran:?}");
        assert_eq!(asks(&h.f), asked);
    }
}

/// A container that does not stop, or keeps its network, keeps its guard; the
/// run says so, and the next one does what is left.
#[test]
fn a_container_that_stays_up_or_plugged_in_keeps_its_guard() {
    use provision::{Op, Times, times_out};
    for op in [Op::Stop, Op::SetNic] {
        let h = host(taken_out);
        let before = caddyfile(&h.l);
        h.f.port().fail(op, Times::Once, times_out(op));
        let now = || write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ());
        let why = now().unwrap_err();
        assert!(format!("{why:?}").contains("annex sample"), "{why:?}");
        assert_eq!(caddyfile(&h.l), before);
        assert_eq!(records(&h.l), ["other", "sample"], "to be found again");
        now().unwrap();
        assert!(!caddyfile(&h.l).contains("http://sample.tehas"));
        let t = Target::Service(h.sample);
        assert_eq!(h.f.machines().unplug(&t), Ok(false), "it has no card");
    }
}

/// An apply comes to no annex the settings do not have, so it asks the host:
/// with names it writes them, with none it stops the container alone, and
/// with nothing left over it does nothing.
#[test]
fn an_apply_stops_what_the_settings_no_longer_run() {
    for names in [Some("tehas".to_owned()), None] {
        let h = host(taken_out);
        let answers = Answers {
            settings_url: "https://git.example.org/acme/settings".to_owned(),
            settings_dir: None,
            names: names.clone(),
        };
        provision::layout::save(&h.l, &answers).unwrap();
        let apply = || {
            service_containers::annex_gone(&h.f, &h.l, &loaded(&h.l, &h.d), &mut |_| ()).unwrap();
        };
        apply();
        let t = Target::Service(h.sample);
        assert_eq!(h.f.machines().state(&t), Ok(Presence::Stopped));
        let gone = !caddyfile(&h.l).contains("http://sample.tehas");
        assert_eq!(gone, names.is_some());
        let from = h.f.ran().len();
        apply();
        assert_eq!(h.f.ran()[from..], Vec::<String>::new());
    }
}

/// A host is asked nothing while its records name no annex but those that
/// run, and none at all is a host that never had one.
#[test]
fn a_host_is_asked_only_for_an_annex_that_is_not_to_run() {
    let h = host(str::to_owned);
    let never = host(taken_out);
    std::fs::remove_dir_all(never.l.annex_containers()).unwrap();
    for h in [h, never] {
        let calls = h.f.port().calls().len();
        service_containers::annex_gone(&h.f, &h.l, &loaded(&h.l, &h.d), &mut |line| {
            panic!("{line}");
        })
        .unwrap();
        assert_eq!(h.f.port().calls().len(), calls);
        write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap();
        assert_eq!(asks(&h.f), 0);
    }
}

/// Records that can't be read say nothing of what runs, so the host does.
#[test]
fn records_that_cannot_be_read_ask_the_host() {
    let h = host(taken_out);
    let at = h.l.annex_containers();
    std::fs::remove_dir_all(&at).unwrap();
    std::fs::write(&at, "not a folder").unwrap();
    write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap();
    let t = Target::Service(h.sample);
    assert_eq!(h.f.machines().state(&t), Ok(Presence::Stopped));
    assert!(!caddyfile(&h.l).contains("http://sample.tehas"));
    // Asked again each time, but what is done already is not said again.
    write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |line| {
        assert!(!line.contains("annex sample"), "{line}");
    })
    .unwrap();
    assert_eq!(asks(&h.f), 2);
}

/// A run whose names were not written to the end keeps the record.
#[test]
fn a_guard_that_did_not_go_keeps_the_record() {
    let h = host(taken_out);
    let file = h.l.root.join("etc/caddy/Caddyfile");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap_err();
    assert_eq!(records(&h.l), ["other", "sample"]);
}

/// A run whose settings are older than those of the checkout records nothing:
/// a run that has taken the annex out may be forgetting it.
#[test]
fn a_launch_by_older_settings_is_not_recorded() {
    let h = host(str::to_owned);
    let old = loaded(&h.l, &h.d);
    let toml = h.d.join("repo/industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, taken_out(&text)).unwrap();
    write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap();
    let refused = service_containers::annex_launched(&h.l, &old, "sample", &mut |_| ());
    assert!(refused.is_err());
    assert_eq!(records(&h.l), ["other"]);
}

/// Only a file is a record.
#[test]
fn a_folder_among_the_records_is_none() {
    let h = host(str::to_owned);
    std::fs::create_dir(h.l.annex_containers().join("lost+found")).unwrap();
    write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap();
    assert_eq!(asks(&h.f), 0);
}
