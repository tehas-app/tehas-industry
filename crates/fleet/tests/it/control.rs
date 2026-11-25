//! The laptop's `unlock` and `status`: one `ssh` each to the industry's
//! host as the industry user, never a kill, no git and no credential.

use crate::common;

use common::Host;
use fleet::rollout::{self, Answer};

fn argv(h: &Host) -> Vec<Vec<String>> {
    h.argvs
        .borrow()
        .iter()
        .map(|(p, a)| std::iter::once(p.clone()).chain(a.clone()).collect())
        .collect()
}

fn line(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// Nothing the laptop ran stops, kills or drains anything, runs git, or
/// names a credential.
fn harmless(h: &Host) {
    for c in h.calls.borrow().iter() {
        for word in [
            "kill",
            "stop",
            "drain",
            "git",
            "creds",
            "credstore",
            "token",
            "root",
        ] {
            assert!(!c.contains(word), "{c} has {word}");
        }
    }
}

#[test]
fn unlock_is_one_command_on_the_host_as_the_industry_user() {
    let h = Host::default();
    h.answer(
        "ssh tehas sudo -u industry industry fleet unlock",
        0,
        "voided\nfree\n",
    );
    let a = rollout::unlock_on_host(&h, "tehas", false).unwrap();
    assert_eq!(
        a,
        Answer {
            lines: line(&["voided", "free"]),
            code: 0
        }
    );
    assert_eq!(
        argv(&h),
        [line(&[
            "ssh", "tehas", "sudo", "-u", "industry", "industry", "fleet", "unlock", "tehas"
        ])]
    );
    harmless(&h);
}

#[test]
fn force_is_the_same_command_with_its_flag_and_keeps_a_held_code() {
    let h = Host::default();
    h.answer(
        "ssh tehas sudo -u industry industry fleet unlock --force tehas",
        75,
        "voided\nheld by process 7\n",
    );
    let a = rollout::unlock_on_host(&h, "tehas", true).unwrap();
    assert_eq!(a.code, 75);
    assert_eq!(a.lines, line(&["voided", "held by process 7"]));
    assert_eq!(
        argv(&h),
        [line(&[
            "ssh", "tehas", "sudo", "-u", "industry", "industry", "fleet", "unlock", "--force",
            "tehas"
        ])]
    );
    harmless(&h);
}

#[test]
fn a_failed_unlock_names_the_industry() {
    let h = Host::default();
    h.answer("ssh tehas", 255, "");
    let e = rollout::unlock_on_host(&h, "tehas", false).unwrap_err();
    assert!(e.starts_with("industry tehas:"), "{e}");
    assert!(e.contains("exit 255"), "{e}");
}

#[test]
fn a_bad_industry_name_runs_nothing() {
    for name in ["", "-oProxyCommand=x", "Tehas", "te has", "../tehas"] {
        let h = Host::default();
        assert!(rollout::unlock_on_host(&h, name, true).is_err(), "{name:?}");
        assert!(rollout::status(&h, name).is_err(), "{name:?}");
        assert!(h.calls.borrow().is_empty(), "{name:?}");
    }
}

#[test]
fn status_names_the_unit_and_how_to_follow_it_then_the_host_report() {
    let h = Host::default();
    h.answer(
        "ssh tehas sudo -u industry industry fleet status tehas",
        0,
        "ticket: x\nlock: y\n",
    );
    h.answer("ssh tehas systemctl is-active", 0, "active\n");
    let a = rollout::status(&h, "tehas").unwrap();
    assert_eq!(a.code, 0);
    assert_eq!(a.lines.len(), 3);
    assert!(
        a.lines[0].contains("industry-fleet-tehas.service is running"),
        "{:?}",
        a.lines
    );
    assert!(
        a.lines[0].contains("`ssh tehas journalctl -fu industry-fleet-tehas.service` follows it"),
        "{:?}",
        a.lines
    );
    assert!(a.lines[0].contains("`industry-fleet unlock tehas`"));
    assert_eq!(a.lines[1..], line(&["ticket: x", "lock: y"]));
    assert_eq!(
        argv(&h),
        [
            line(&[
                "ssh", "tehas", "sudo", "-u", "industry", "industry", "fleet", "status", "tehas"
            ]),
            line(&[
                "ssh",
                "tehas",
                "systemctl",
                "is-active",
                "industry-fleet-tehas.service"
            ]),
        ]
    );
    harmless(&h);
}

#[test]
fn status_of_a_unit_not_running_says_a_rollout_can_start() {
    let h = Host::default();
    h.answer("ssh tehas systemctl is-active", 3, "inactive\n");
    let a = rollout::status(&h, "tehas").unwrap();
    assert_eq!(
        a.lines[0],
        "unit: industry-fleet-tehas.service is not running (inactive); a new rollout can start it"
    );
}

#[test]
fn status_with_no_answer_from_systemctl_fails() {
    let h = Host::default();
    h.answer("ssh tehas systemctl is-active", 255, "");
    let e = rollout::status(&h, "tehas").unwrap_err();
    assert!(e.contains("systemctl is-active"), "{e}");
}
