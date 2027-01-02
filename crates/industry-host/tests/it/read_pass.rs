//! The hourly pass over the factories' reads among the host's units: every host
//! has it, and it is on only while a factory is read over HTTPS, which a person said
//! yes to.

use chrono::{DateTime, TimeDelta, Utc};
use factory_read::{Cert, CertPin, HttpsRoad, KeyId, Keys, Pinned, Record, Writing};
use industry_host::init::{Outcome, run, units_only};
use industry_host::{Never, check_run, doctor};
use provision::layout::{Layout, READ_FORWARD, READ_PASS};
use provision::{Presence, Target};

use crate::common::Host;
use crate::host_init::ready;
use crate::host_settings::answers;

const NAME: &str = "acme-web";

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

/// Leads the reads of the example's factory to HTTPS, with its forwarder's unit.
fn to_https(l: &Layout) {
    assert_eq!(service_containers::first_records(l, [NAME]).len(), 0);
    let now = DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
    let cert = Cert {
        pin: CertPin::new(&"0a".repeat(32)).unwrap(),
        made: now,
        ends: now + TimeDelta::days(90),
        certificate: "made up".to_owned(),
    };
    let id = |n: u8| KeyId::new(&format!("0000000{n}")).unwrap();
    let road = HttpsRoad {
        at: "192.0.2.1:8483".parse().unwrap(),
        pin: Pinned::take(&cert, now).ok(),
        waiting: None,
        keys: Keys {
            watch: id(1),
            console: id(2),
            session: id(3),
        },
        compared: now,
    };
    let held = Writing::take_now(&l.read_records(), NAME).unwrap();
    Record::https(NAME, road).write(&held, now).unwrap();
    std::fs::create_dir_all(l.units()).unwrap();
    std::fs::write(l.units().join(READ_FORWARD), "[Unit]\n").unwrap();
}

fn to_mcp(l: &Layout) {
    let held = Writing::take_now(&l.read_records(), NAME).unwrap();
    assert_eq!(Record::leave(&held, Utc::now()), Ok(true));
}

fn started(h: &Host) -> Vec<bool> {
    let units = [READ_PASS[0], READ_FORWARD];
    let on = |u| h.ran(&format!("systemctl enable --now {u}"));
    units.into_iter().map(on).collect()
}

/// `init` writes both units on every host. It starts the timer, and the way that
/// the workshop reads by, where a factory is read over HTTPS, and no more once the
/// reads went back.
#[test]
fn init_starts_the_pass_where_a_factory_is_read_over_https() {
    for (https, back, on) in [
        (false, false, false),
        (true, false, true),
        (true, true, false),
    ] {
        let (_r, l, h) = ready();
        std::fs::create_dir_all(l.read_lock().parent().unwrap()).unwrap();
        h.answer("sh -c systemctl is-enabled", 1, "");
        if https {
            to_https(&l);
        }
        if back {
            to_mcp(&l);
        }
        let done = run(&h, &l, None, Some(answers()), &mut Never, &mut quiet());
        assert!(matches!(done, Ok(Outcome::Done)), "{https} {back}");
        for unit in READ_PASS {
            assert!(l.units().join(unit).exists(), "{unit}");
        }
        assert_eq!(started(&h), [on, on], "{https} {back}");
    }
}

/// What an upgrade and each pull run: it writes the units again, and starts the
/// timer that is off while a factory is read over HTTPS, as after a way back that took
/// it out and failed. On any other host it starts nothing.
#[test]
fn a_pull_writes_the_units_and_starts_the_pass_that_is_needed() {
    for https in [true, false] {
        let (_r, l, h) = ready();
        std::fs::create_dir_all(l.read_lock().parent().unwrap()).unwrap();
        provision::layout::save(&l, &answers()).unwrap();
        h.answer("sh -c systemctl is-enabled", 1, "");
        if https {
            to_https(&l);
        }
        assert!(units_only(&h, &l, None, &mut quiet()).unwrap());
        assert_eq!(started(&h), [https, false]);
        let calls = h.calls.borrow().clone();
        let at = |what: &str| calls.iter().position(|c| c.contains(what));
        assert!(at("daemon-reload").is_some());
        assert!(
            !https || at("daemon-reload") < at("enable --now"),
            "{calls:#?}"
        );

        let service = l.units().join(READ_PASS[1]);
        let text = std::fs::read_to_string(&service).unwrap();
        assert!(text.contains("/industry read pass\n"), "{text}");
        std::fs::write(&service, "[Unit]\n").unwrap();
        assert!(units_only(&h, &l, None, &mut quiet()).unwrap());
        assert_eq!(std::fs::read_to_string(&service).unwrap(), text);
    }
}

/// The first of this release's programs that an upgrade from 2.3 runs gives each
/// factory of the settings its first record, by which it is read as before.
#[test]
fn an_upgrade_gives_each_factory_its_first_record() {
    let (_r, l, h) = ready();
    std::fs::create_dir_all(l.read_lock().parent().unwrap()).unwrap();
    provision::layout::save(&l, &answers()).unwrap();
    units_only(&h, &l, None, &mut quiet()).unwrap();
    let record = Record::read(&l.read_records(), NAME, Utc::now()).unwrap();
    assert_eq!(*record.road(), factory_read::Road::Mcp);
}

/// The check that `init` and `upgrade` end with asks for the timer and not for the
/// reads: an upgrade is not put back for a factory that is silent. The doctor fails
/// on them, and says nothing on a host where none is read over HTTPS.
#[test]
fn the_check_asks_for_the_timer_and_the_doctor_for_the_reads() {
    let of_reads = |lines: Vec<String>| {
        let is = |l: &String| l.contains("read-pass") || l.contains(". Next: ");
        lines.into_iter().filter(is).collect::<Vec<_>>()
    };
    let (_r, l, h) = ready();
    std::fs::create_dir_all(l.read_lock().parent().unwrap()).unwrap();
    h.answer(
        &format!("systemctl is-active --quiet {}", READ_PASS[0]),
        3,
        "",
    );
    let s = settings::load(&l.settings()).unwrap();
    let doctors = |h: &Host| doctor(h, &l, &s, &mut quiet()).err().unwrap_or_default();
    let checks = |h: &Host| check_run(h, &l, &s, &mut quiet()).err().unwrap_or_default();
    assert_eq!(of_reads(doctors(&h)), Vec::<String>::new());
    assert_eq!(of_reads(checks(&h)), Vec::<String>::new());
    to_https(&l);
    let failed = of_reads(checks(&h));
    assert_eq!(failed.len(), 1, "{failed:#?}");
    assert!(failed[0].starts_with("industry-read-pass.timer is not running"));
    let failed = of_reads(doctors(&h));
    assert!(failed.len() > 1, "{failed:#?}");
    assert!(
        failed.iter().any(|l| l.starts_with("factory acme-web: ")),
        "{failed:#?}"
    );
}

/// A read key in what a machine says is hidden in the doctor's lines.
#[test]
fn the_doctor_hides_a_key_in_what_a_machine_says() {
    let (_r, l, h) = ready();
    std::fs::create_dir_all(l.read_lock().parent().unwrap()).unwrap();
    let s = settings::load(&l.settings()).unwrap();
    to_https(&l);
    let secret = "Zk3vQ9sLx1TfYb7RrWm2HdUe8KcNq5JpAo4GiVtBzXy";
    let words = provision::Said::new(&format!("made tehasr_0a1b2c3d_{secret} here"));
    let fault = provision::Fault::Unreachable(words);
    h.port()
        .fail(provision::Op::Nic, provision::Times::Always, fault);
    let failed = doctor(&h, &l, &s, &mut quiet()).err().unwrap_or_default();
    let of_reads = failed.iter().filter(|l| l.contains(". Next: "));
    let of_reads: Vec<_> = of_reads.collect();
    assert!(
        of_reads.iter().any(|l| l.contains("[hidden]")),
        "{failed:#?}"
    );
    assert!(
        !of_reads.iter().any(|l| l.contains(&secret[..4])),
        "{of_reads:#?}"
    );
}

/// An upgrade starts the timer again where it is on, and puts it on where a
/// factory is read over HTTPS and it is off. No other host has anything of it.
#[test]
fn an_upgrade_looks_after_the_timer() {
    let again = format!("systemctl try-restart {}", READ_PASS[0]);
    let on = format!("systemctl enable --now {}", READ_PASS[0]);
    for (https, is_on) in [(false, true), (true, true), (true, false)] {
        let (_r, l, h) = crate::host_upgrade::host();
        std::fs::create_dir_all(l.read_lock().parent().unwrap()).unwrap();
        if https {
            to_https(&l);
        }
        if !is_on {
            let asked = format!("systemctl is-enabled --quiet {}", READ_PASS[0]);
            h.answer(&asked, 1, "");
        }
        crate::host_upgrade::upgraded(&h, &l).unwrap();
        assert_eq!(h.ran(&again), https && is_on, "{https} {is_on}");
        assert_eq!(h.ran(&on), https && !is_on, "{https} {is_on}");
    }
}

/// The doctor tells of a session that does not reach its factory's MCP server only while
/// the factory is read by it. Over HTTPS the session goes by the host's forwarder.
#[test]
fn the_doctor_looks_at_the_mcp_address_only_while_mcp_is_read() {
    let (_r, l, h) = ready();
    std::fs::create_dir_all(l.read_lock().parent().unwrap()).unwrap();
    let env = l.settings().join("factories/acme-web/millwright.env");
    std::fs::write(env, "MW_MCP_URL=https://acme-web.example.org/mcp\n").unwrap();
    crate::host_init::add(&l, "industry.toml", crate::host_init::WORKSHOP);
    let s = settings::load(&l.settings()).unwrap();
    let workshop = Target::Service(provision::Service::Workshop);
    h.port().machine(&workshop, Presence::Running);
    let is_named = || {
        let said = doctor(&h, &l, &s, &mut quiet()).err().unwrap_or_default();
        said.iter()
            .any(|x| x.contains("does not read the factory's records"))
    };
    assert!(is_named(), "by MCP, as each factory's first record says");
    to_https(&l);
    assert!(!is_named(), "over HTTPS");
    to_mcp(&l);
    assert!(is_named(), "by MCP again");
}
