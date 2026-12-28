//! An annex the settings no longer run (#3224): its container goes first,
//! its guard at the proxy last.

use crate::annex_names::{loaded, settings_with};
use crate::common::Fake;
use provision::create::Runner;
use provision::layout::{Answers, Layout};
use provision::{Call, MachineName, MachineState, Machines, Nic, Note, Presence, Service, Target};
use service_containers::names::Annex;
use service_containers::workshop::Stop;

use crate::annex_names::write;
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
            service_containers::annex_gone(
                &h.f,
                &h.l,
                &held(&h.l),
                &loaded(&h.l, &h.d),
                &mut |_| (),
            )
            .unwrap();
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

/// The names that such an apply writes are those of a workshop with its sockets.
/// Without them, or where nobody can tell, it ends in an error and changes
/// nothing. On a host with no names the annex's container stops alone, and
/// nobody asks for the sockets.
#[test]
fn an_apply_that_writes_the_names_refuses_a_workshop_without_its_sockets() {
    let question = "test -e /etc/systemd/system/industry-workshop.service.d/interface.conf";
    for (names, code, words, says) in [
        (true, 0, "", None),
        (true, 1, "", Some("first run sudo industry workshop create")),
        (true, 1, "no answer", Some("does not say whether")),
        (false, 1, "", None),
    ] {
        let h = host(taken_out);
        h.f.running(Service::Workshop);
        h.f.answer_error(&[question], code, "", words);
        let answers = Answers {
            settings_url: "https://git.example.org/acme/settings".to_owned(),
            settings_dir: None,
            names: names.then(|| "tehas".to_owned()),
        };
        provision::layout::save(&h.l, &answers).unwrap();
        let (from, was) = (h.f.ran().len(), caddyfile(&h.l));
        let loaded = loaded(&h.l, &h.d);
        let done = service_containers::annex_gone(&h.f, &h.l, &held(&h.l), &loaded, &mut |_| ());
        let ran = h.f.ran().split_off(from);
        let what = format!("{names} {code} {words:?}: {ran:#?}");
        match (done, says) {
            (Ok(()), None) => assert!(!ran.is_empty(), "{what}"),
            (Err(Stop::Failed(why)), Some(says)) => {
                assert!(why.contains(says), "{what}: {why}");
                assert!(ran.is_empty() && caddyfile(&h.l) == was, "{what}");
            }
            (done, _) => panic!("{what}: {done:?}"),
        }
        assert!(
            !ran.iter().any(|l| l.contains("industry-workshop.service")),
            "{what}"
        );
    }
}

/// Which containers there are of annexes is asked only when a record names one
/// that is not to run. A host that never had one, with none in its settings,
/// is asked nothing at all.
#[test]
fn a_host_is_asked_only_for_an_annex_that_is_not_to_run() {
    let all_run = host(str::to_owned);
    let never = host(|text| text.split("\n[annex.other]").next().unwrap().to_owned());
    std::fs::remove_dir_all(never.l.annex_containers()).unwrap();
    let calls = never.f.port().calls().len();
    for h in [&all_run, &never] {
        service_containers::annex_gone(&h.f, &h.l, &held(&h.l), &loaded(&h.l, &h.d), &mut |line| {
            panic!("{line}");
        })
        .unwrap();
    }
    assert_eq!(never.f.port().calls().len(), calls);
    for h in [all_run, never] {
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

/// The slots of the two swapped.
fn swapped(text: &str) -> String {
    let out = text.replace("slot = 1\n", "slot = 0\n");
    let out = out.replace("slot = 2\n", "slot = 1\n");
    out.replace("slot = 0\n", "slot = 2\n")
}

/// Two annexes that change slots: each container is stopped at its old address
/// before the guard of that one is another's, so either can be given the
/// other's in one apply.
#[test]
fn a_container_at_another_slot_s_address_stops_first() {
    for names in [Some("tehas".to_owned()), None] {
        let h = host(swapped);
        let answers = Answers {
            settings_url: "https://git.example.org/acme/settings".to_owned(),
            settings_dir: None,
            names,
        };
        provision::layout::save(&h.l, &answers).unwrap();
        let before = caddyfile(&h.l);
        let mut said = Vec::new();
        let from = h.f.ran().len();
        service_containers::annex_gone(&h.f, &h.l, &held(&h.l), &loaded(&h.l, &h.d), &mut |line| {
            if line.contains("not at the address") {
                assert_eq!(caddyfile(&h.l), before);
            }
            said.push(line.to_owned());
        })
        .unwrap();
        let ran = &h.f.ran()[from..];
        for name in ["sample", "other"] {
            assert!(ran.contains(&format!("stop {name} in any case")), "{ran:?}");
            assert!(ran.contains(&format!("unplug {name}")), "{ran:?}");
            let line = format!("industry annex apply {name}");
            assert!(said.iter().any(|l| l.contains(&line)), "{said:?}");
        }
        assert_eq!(records(&h.l), ["other", "sample"], "both run here still");
        let named = answers.names.is_some();
        assert_eq!(caddyfile(&h.l) != before, named, "the guards moved");

        // Each then starts at the address the other had.
        let s = loaded(&h.l, &h.d).settings;
        for a in Annex::of(&s, bridge(&s).unwrap().0) {
            let image = "images:ubuntu/26.04";
            let steps = service_containers::annex_container_steps(&a.spec, image, a.address);
            // What runs in the container is not this test's.
            let _ = provision::create::run_steps(&h.f, &steps.unwrap(), &mut |_| ());
            let t = Target::of(a.spec.name).unwrap();
            let nic = h.f.machines().nic(&t).unwrap().unwrap();
            assert_eq!(nic.ipv4, Some(a.address), "{}", a.spec.name);
            assert_eq!(h.f.machines().state(&t), Ok(Presence::Running));
        }
    }
}

/// A container whose address can't be read may be at the old one: its guard
/// stays.
#[test]
fn an_address_that_cannot_be_read_keeps_the_guards() {
    let h = host(swapped);
    let before = caddyfile(&h.l);
    let op = provision::Op::Nic;
    h.f.port()
        .fail(op, provision::Times::Always, provision::times_out(op));
    write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap_err();
    assert_eq!(caddyfile(&h.l), before);
}

/// An annex that is registered again: its container is given its card back
/// with its address, its filter and its isolation before it is started, and
/// so is one that has moved to another slot.
#[test]
fn a_container_that_was_stopped_for_good_starts_at_its_address_only() {
    for edit in [taken_out as fn(&str) -> String, swapped] {
        let h = host(edit);
        let t = Target::Service(h.sample);
        write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap();
        assert_eq!(h.f.machines().unplug(&t), Ok(false), "it has no card");

        let (_d, s) = settings_with(&[("other", 1), ("sample", 2)]);
        let a = Annex::of(&s, bridge(&s).unwrap().0).pop().unwrap();
        assert_eq!(a.spec.name, "sample");
        let steps =
            service_containers::annex_container_steps(&a.spec, "images:ubuntu/26.04", a.address)
                .unwrap();
        let from = h.f.port().calls().len();
        // What runs in the container is not this test's.
        let _ = provision::create::run_steps(&h.f, &steps, &mut |_| ());
        let calls = &h.f.port().calls()[from..];
        let at = |c: &Call| calls.iter().position(|x| x == c);
        let pinned = Nic {
            port_isolated: true,
            ipv4: Some(a.address),
            ipv4_filtered: true,
        };
        let started = at(&Call::Start(t.clone())).expect("it is started");
        assert!(at(&Call::PlugIn(t.clone())).unwrap() < started, "{calls:?}");
        assert!(at(&Call::SetNic(t.clone(), pinned)).unwrap() < started);
        assert_eq!(h.f.machines().nic(&t), Ok(Some(pinned)));
    }
}

/// One whose own card was taken out by a run that was cut off there has the
/// profile's, which would start it anywhere: the next run finishes it.
#[test]
fn a_container_with_the_profile_s_card_is_taken_off_the_network() {
    let h = host(str::to_owned);
    let (m, t) = (h.f.machines(), Target::Service(h.sample));
    m.stop_hard(&t).unwrap();
    m.unplug(&t).unwrap();
    m.plug_in(&t).unwrap();
    assert_eq!(m.nic(&t), Ok(None), "the profile's");
    write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap();
    assert_eq!(m.unplug(&t), Ok(false), "it has no card");
}

/// Stopping one that has only moved fails: what is said keeps its container.
#[test]
fn one_that_moved_is_never_said_to_be_deleted() {
    use provision::{Op, Times, times_out};
    let h = host(swapped);
    h.f.port()
        .fail(Op::Stop, Times::Always, times_out(Op::Stop));
    let e = write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap_err();
    let e = format!("{e:?}");
    assert!(e.contains("the container with"), "{e}");
    assert!(!e.contains("delete"), "{e}");
}

/// A swap cut off after the first of the two is stopped: no guard has moved,
/// and the next run stops the other and ends as one that was not cut off.
#[test]
fn a_swap_that_is_cut_off_is_finished_by_the_next_run() {
    use provision::{Op, Times, times_out};
    let h = host(swapped);
    let before = caddyfile(&h.l);
    let now = || write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ());
    h.f.port()
        .fail(Op::Stop, Times::Nth(1), times_out(Op::Stop));
    now().unwrap_err();
    assert_eq!(caddyfile(&h.l), before, "both guards are as they were");
    let stopped = |f: &Fake| {
        let t = [Target::of("other").unwrap(), Target::of("sample").unwrap()];
        t.map(|t| f.machines().state(&t) == Ok(Presence::Stopped))
    };
    assert_eq!(stopped(&h.f).iter().filter(|s| **s).count(), 1);
    now().unwrap();
    assert_eq!(stopped(&h.f), [true, true]);

    let whole = host(swapped);
    write(
        &whole.f,
        &whole.l,
        "tehas",
        &loaded(&whole.l, &whole.d),
        &mut |_| (),
    )
    .unwrap();
    assert_eq!(caddyfile(&h.l), caddyfile(&whole.l));
    assert_eq!(records(&h.l), ["other", "sample"]);
}

/// A machine at another address that was not launched for the annex is left
/// as it is: the annex's own apply refuses it.
#[test]
fn a_machine_that_is_not_its_own_is_not_moved() {
    let h = host(swapped);
    let name = MachineName::new("sample").unwrap();
    let m = h.f.machines();
    m.set_note(&name, Note::Annex, "somebody").unwrap();
    let t = Target::Service(h.sample);
    let was = (m.state(&t), m.nic(&t));
    write(&h.f, &h.l, "tehas", &loaded(&h.l, &h.d), &mut |_| ()).unwrap();
    assert_eq!((m.state(&t), m.nic(&t)), was);
}

/// The bridge is asked only for an annex with a slot: settings with none and
/// no gateway have nothing to do here.
#[test]
fn an_annex_that_runs_elsewhere_needs_no_bridge() {
    let h = host(|text| {
        let before = text.split("\n[annex.other]").next().unwrap();
        format!("{before}\n[annex.other]\nrepo = \"acme/other\"\nurl = \"http://other.lan\"\n")
    });
    std::fs::remove_dir_all(h.l.annex_containers()).unwrap();
    let mut loaded = loaded(&h.l, &h.d);
    loaded.settings.gateway = None;
    service_containers::annex_gone(&h.f, &h.l, &held(&h.l), &loaded, &mut |_| ()).unwrap();
}

/// The lock of the workshop's container, as an annex's apply has it.
fn held(l: &provision::layout::Layout) -> service_containers::workshop::Alone {
    service_containers::workshop::alone(l, "annex apply").unwrap()
}
