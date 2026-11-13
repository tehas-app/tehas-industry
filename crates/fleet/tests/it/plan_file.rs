//! The plan file: written on the host before the ask, read back and
//! checked, and only read after it. The key never reaches the host.

use crate::common;

use common::{Host, TARGET, host, key_in};
use fleet::Seconds;
use fleet::approval::{self, Approval};
use fleet::keys::{self, Key};
use fleet::plan::{Factory, Move, Plan, canonical};
use fleet::ticket::TICKET_LIFE;
use testing::TestDir;

const SHOWN: Seconds = 1_800_000_000;
const KEY: [u8; 32] = [0x5a; 32];

fn plan() -> Plan {
    Plan {
        industry: "tehas".to_owned(),
        settings: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
        release: Some(Move {
            from: "v0.9.2".to_owned(),
            to: "v0.9.3".to_owned(),
        }),
        factories: vec![Factory {
            name: "tehas".to_owned(),
            from: "v0.24.0".to_owned(),
            to: "v0.25.0".to_owned(),
        }],
    }
}

fn commit(h: &Host, dir: &TestDir) -> Result<Approval, String> {
    let keys_dir = key_in(dir, "tehas", &KEY);
    approval::commit(h, TARGET, &host(), &plan(), &keys_dir, None, SHOWN)
}

#[test]
fn before_the_ask_the_plan_bytes_go_to_the_plan_file_and_nothing_else_changes() {
    let dir = TestDir::new("fleet-plan-file");
    let h = Host::default();
    let a = commit(&h, &dir).unwrap();
    let file = "/var/lib/industry/state/fleet/plan.json";
    assert_eq!(host().plan_file().display().to_string(), file);
    assert_eq!(
        *h.calls.borrow(),
        vec![
            format!("ssh {TARGET} sudo -u industry tee {file}"),
            format!("ssh {TARGET} sudo -u industry cat {file}"),
        ]
    );
    // The write is the one command given input, and it is the plan's bytes.
    assert_eq!(h.inputs.borrow().len(), 1);
    assert_eq!(h.input_of("ssh").unwrap(), canonical(&plan()));
    assert_eq!(h.file(&host().plan_file()).unwrap(), canonical(&plan()));
    assert_eq!(a.industry, "tehas");
    assert_eq!(a.deadline, SHOWN + TICKET_LIFE);
    assert_eq!(a.ticket.expires, a.deadline);
    h.assert_never_given(&KEY);
}

#[test]
fn a_plan_file_the_host_does_not_hold_as_written_is_refused_naming_the_industry() {
    let dir = TestDir::new("fleet-plan-file-changed");
    let h = Host::default();
    let mut other = plan();
    other.factories[0].to = "v0.26.0".to_owned();
    let changed = String::from_utf8(canonical(&other)).unwrap();
    h.answer("ssh admin@tehas-host sudo -u industry cat", 0, &changed);
    let e = commit(&h, &dir).unwrap_err();
    assert!(e.contains("industry tehas"), "{e}");
    assert!(e.contains("does not match the plan on the host"), "{e}");
    h.assert_never_given(&KEY);
}

#[test]
fn a_write_or_read_that_fails_stops_it_naming_the_industry() {
    let dir = TestDir::new("fleet-plan-file-fails");
    let h = Host::default();
    h.answer("ssh admin@tehas-host sudo -u industry tee", 1, "");
    let e = commit(&h, &dir).unwrap_err();
    assert!(e.contains("industry tehas") && e.contains("write"), "{e}");
    assert_eq!(h.count("ssh"), 1, "{:?}", h.calls.borrow());

    let h = Host::default();
    h.answer("ssh admin@tehas-host sudo -u industry cat", 1, "");
    let e = commit(&h, &dir).unwrap_err();
    assert!(e.contains("industry tehas") && e.contains("read"), "{e}");
}

#[test]
fn after_the_ask_no_plan_bytes_are_sent_and_the_check_reads_the_host() {
    let dir = TestDir::new("fleet-plan-file-after");
    let h = Host::default();
    let a = commit(&h, &dir).unwrap();
    let asked = h.calls.borrow().len();
    let key = keys::load(&key_in(&dir, "tehas", &KEY), "tehas", None).unwrap();
    for now in [SHOWN + 1, SHOWN + 3600, SHOWN + TICKET_LIFE - 1] {
        approval::confirm(&h, TARGET, &host(), &key, &a, now).unwrap();
    }
    let bytes = canonical(&plan());
    let calls = h.calls.borrow();
    let after = &calls[asked..];
    assert_eq!(after.len(), 3);
    for c in after {
        assert!(c.contains(" cat "), "{c}");
    }
    // Only the one write before the ask carried input.
    assert_eq!(h.inputs.borrow().len(), 1);
    let text = String::from_utf8(bytes).unwrap();
    for (_, args) in &h.argvs.borrow()[asked..] {
        for arg in args {
            assert!(!arg.contains(&text) && !arg.contains("v0.25.0"), "{arg}");
        }
    }
    drop(calls);
    h.assert_never_given(&KEY);
}

#[test]
fn after_the_ask_a_changed_plan_file_or_an_expired_ticket_is_refused() {
    let dir = TestDir::new("fleet-plan-file-later");
    let h = Host::default();
    let a = commit(&h, &dir).unwrap();
    let key = keys::load(&key_in(&dir, "tehas", &KEY), "tehas", None).unwrap();
    let e = approval::confirm(&h, TARGET, &host(), &key, &a, SHOWN + TICKET_LIFE).unwrap_err();
    assert!(e.contains("industry tehas") && e.contains("expired"), "{e}");

    let mut other = plan();
    other.release = None;
    h.answer(
        "ssh admin@tehas-host sudo -u industry cat",
        0,
        &String::from_utf8(canonical(&other)).unwrap(),
    );
    let e = approval::confirm(&h, TARGET, &host(), &key, &a, SHOWN + 1).unwrap_err();
    assert!(e.contains("industry tehas"), "{e}");

    let foreign = Key::from_bytes(&[1; 32]).unwrap();
    let h = Host::default();
    let a = commit(&h, &dir).unwrap();
    assert!(approval::confirm(&h, TARGET, &host(), &foreign, &a, SHOWN + 1).is_err());
}

#[test]
fn a_bad_host_or_industry_runs_nothing() {
    let dir = TestDir::new("fleet-plan-file-bad");
    let keys_dir = key_in(&dir, "tehas", &KEY);
    let h = Host::default();
    for target in ["", "-oProxyCommand=x", "a b"] {
        let e = approval::commit(&h, target, &host(), &plan(), &keys_dir, None, SHOWN).unwrap_err();
        assert!(e.contains("not a host"), "{e}");
    }
    let mut bad = plan();
    bad.industry = "../tehas".to_owned();
    let e = approval::commit(&h, TARGET, &host(), &bad, &keys_dir, None, SHOWN).unwrap_err();
    assert!(e.contains("not an industry name"), "{e}");
    assert!(h.calls.borrow().is_empty());
}
