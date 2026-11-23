//! The host side of a manual unlock: it voids the ticket, never stops a
//! holder, clears only what a run that died left, touches nothing outside
//! the fleet state directory, and takes only its own forms.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fleet::Seconds;
use fleet::approval::{self, Key, Refused, TICKET_LIFE, Ticket};
use fleet::rollout::{self, HELD, Holder, LOCK, Locked};
use fleet::unlock::{self, Form, Lock, Plan, Record, VOID, parse, status, utc, void_and_clear};
use provision::layout::Layout;
use testing::TestDir;

const PLAN: &[u8] = br#"{"format":1,"industry":"tehas","settings":"","release":{"from":"","to":""},"factories":[]}"#;
const SHOWN: Seconds = 1_794_000_000;

fn host(dir: &Path) -> Layout {
    let l = Layout::under(dir);
    std::fs::create_dir_all(l.fleet()).unwrap();
    l
}

fn key() -> Key {
    Key::from_bytes(&[3; 32]).unwrap()
}

fn holder(pid: u32) -> Holder {
    Holder {
        industry: "tehas".to_owned(),
        pid,
        since: SHOWN,
    }
}

/// The plan on the host and its ticket, as an approval leaves them.
fn approved(l: &Layout) -> Ticket {
    std::fs::write(l.plan_file(), PLAN).unwrap();
    approval::sign(&key(), PLAN, SHOWN)
}

/// Whether `t` holds at `now` for the plan file as the host has it now:
/// the check a rollout makes before each step.
fn holds(l: &Layout, t: &Ticket, now: Seconds) -> Result<(), String> {
    let plan = std::fs::read(l.plan_file()).map_err(|e| e.to_string())?;
    approval::verify(&key(), &plan, t, t.expires, now).map_err(|e| e.to_string())
}

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_host_takes_three_forms() {
    assert_eq!(
        parse(&args(&["unlock", "tehas"])),
        Ok(Form::Unlock {
            industry: "tehas".to_owned(),
            force: false
        })
    );
    assert_eq!(
        parse(&args(&["unlock", "--force", "tehas"])),
        Ok(Form::Unlock {
            industry: "tehas".to_owned(),
            force: true
        })
    );
    assert_eq!(
        parse(&args(&["status", "tehas"])),
        Ok(Form::Status {
            industry: "tehas".to_owned()
        })
    );
}

#[test]
fn every_other_form_is_refused() {
    for a in [
        &[][..],
        &["unlock"],
        &["unlock", "--force"],
        &["unlock", "tehas", "--force"],
        &["unlock", "-f", "tehas"],
        &["unlock", "--force=yes", "tehas"],
        &["unlock", "--force", "--force", "tehas"],
        &["unlock", "tehas", "tehas"],
        &["unlock", "tehas", "--repo", "/tmp"],
        &["status"],
        &["status", "--force", "tehas"],
        &["status", "tehas", "--json"],
        &["Unlock", "tehas"],
        &["unlock", "Tehas"],
        &["unlock", ""],
        &["unlock", " tehas"],
        &["unlock", "tehas\n"],
        &["unlock", "../tehas"],
        &["unlock", "tehas; rm -rf /"],
        &["unlock", "-tehas"],
        &["unlock tehas"],
        &["kill", "tehas"],
        &["stop", "tehas"],
        &["drain", "tehas"],
        &["undrain", "tehas"],
        &["lock", "tehas"],
        &["clear", "tehas"],
    ] {
        let e = parse(&args(a)).unwrap_err();
        assert!(!e.is_empty(), "{a:?}");
    }
}

#[test]
fn unlock_voids_the_ticket_and_leaves_a_live_holder_running() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    let t = approved(&l);
    assert_eq!(holds(&l, &t, SHOWN + 1), Ok(()));
    let held = rollout::take(&l, &holder(4242)).unwrap();

    let u = void_and_clear(&l, "tehas", false).unwrap();
    assert!(u.voided.is_some());
    assert_eq!(u.lock, Lock::Held(Record::Holder(holder(4242))));
    assert_eq!(u.code(), 0);
    // The ticket no longer verifies: the rollout's next check fails.
    assert!(holds(&l, &t, SHOWN + 1).is_err());
    assert_eq!(std::fs::read(l.fleet().join(VOID)).unwrap(), PLAN);
    // Nothing took the lock from its holder.
    assert!(matches!(
        rollout::take(&l, &holder(1)),
        Err(Locked::Held { .. })
    ));
    let text = u.lines().join("\n");
    assert!(text.contains("voided the ticket"), "{text}");
    assert!(
        text.contains(&format!("process 4242 since {}", utc(SHOWN))),
        "{text}"
    );
    assert!(text.contains("it is not stopped"), "{text}");
    assert!(
        text.contains("journalctl -fu industry-fleet-tehas.service"),
        "{text}"
    );
    drop(held);
    assert!(rollout::take(&l, &holder(1)).is_ok());
}

#[test]
fn force_never_takes_a_lock_a_live_process_holds() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    let t = approved(&l);
    let _held = rollout::take(&l, &holder(4242)).unwrap();
    let before = std::fs::read(l.fleet().join(LOCK)).unwrap();

    let u = void_and_clear(&l, "tehas", true).unwrap();
    assert_eq!(u.lock, Lock::Held(Record::Holder(holder(4242))));
    assert_eq!(u.code(), HELD);
    assert!(holds(&l, &t, SHOWN + 1).is_err(), "the ticket is void");
    assert_eq!(std::fs::read(l.fleet().join(LOCK)).unwrap(), before);
    let text = u.lines().join("\n");
    assert!(
        text.contains("--force clears only a lock no process holds"),
        "{text}"
    );
}

#[test]
fn force_clears_what_a_run_that_died_left() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    approved(&l);
    // The kernel lets the lock go when its holder ends; the record stays.
    drop(rollout::take(&l, &holder(4242)).unwrap());

    let plain = void_and_clear(&l, "tehas", false).unwrap();
    assert_eq!(plain.lock, Lock::Free(Record::Holder(holder(4242))));
    assert!(
        plain
            .lines()
            .join("\n")
            .contains("`industry-fleet unlock --force tehas` clears it")
    );

    let u = void_and_clear(&l, "tehas", true).unwrap();
    assert_eq!(u.lock, Lock::Cleared(Record::Holder(holder(4242))));
    assert_eq!(u.code(), 0);
    assert_eq!(u.voided, None, "the first unlock voided it");
    let text = u.lines().join("\n");
    assert!(
        text.contains(&format!(
            "cleared the lock left by process 4242 since {}",
            utc(SHOWN)
        )),
        "{text}"
    );
    assert!(
        std::fs::read(l.fleet().join(LOCK)).unwrap().is_empty(),
        "the record is gone"
    );
    assert!(l.fleet().join(LOCK).is_file(), "the file stays");
    assert_eq!(
        status(&l, "tehas", SHOWN).unwrap().lock,
        Lock::Free(Record::Empty)
    );
}

#[test]
fn an_unreadable_record_is_cleared_as_holder_unknown() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    std::fs::write(l.fleet().join(LOCK), "pid=12\nsin").unwrap();
    let u = void_and_clear(&l, "tehas", true).unwrap();
    assert_eq!(u.lock, Lock::Cleared(Record::Unreadable));
    assert!(u.lines().join("\n").contains("holder unknown"));
}

#[test]
fn a_host_where_no_rollout_ran_has_nothing_to_clear_and_gains_nothing() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    let u = void_and_clear(&l, "tehas", true).unwrap();
    assert_eq!(u.voided, None);
    assert_eq!(u.lock, Lock::Absent);
    assert!(std::fs::read_dir(l.fleet()).unwrap().next().is_none());

    let none = TestDir::new("fleet-unlock");
    let bare = Layout::under(&none);
    let u = void_and_clear(&bare, "tehas", true).unwrap();
    assert_eq!(u.lock, Lock::Absent);
    assert!(!bare.fleet().exists(), "the directory is init's to make");
}

#[test]
fn a_bad_industry_name_changes_nothing() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    approved(&l);
    assert!(void_and_clear(&l, "../tehas", true).is_err());
    assert_eq!(std::fs::read(l.plan_file()).unwrap(), PLAN);
}

/// Every file under `root` but the fleet state directory, with its bytes
/// and when it was written.
fn snapshot(root: &Path, fleet: &Path) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_owned()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.starts_with(fleet) {
                continue;
            }
            if p.is_dir() {
                todo.push(p);
            } else {
                let m = std::fs::metadata(&p).unwrap().modified().unwrap();
                out.insert(p.clone(), (std::fs::read(&p).unwrap(), m));
            }
        }
    }
    out
}

#[test]
fn unlock_changes_nothing_outside_the_fleet_state_directory() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    for (file, body) in [
        ("var/lib/industry/state/loop/loop.lock", ""),
        (
            "var/lib/industry/state/loop/drained.json",
            "{\"tehas\":true}",
        ),
        (
            "var/lib/industry/settings/factories/tehas/factory.toml",
            "x",
        ),
        (
            "var/lib/industry/settings/.git/HEAD",
            "ref: refs/heads/main",
        ),
        ("etc/credstore.encrypted/industry", "sealed"),
    ] {
        let p = dir.join(file);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }
    approved(&l);
    drop(rollout::take(&l, &holder(9)).unwrap());
    let before = snapshot(&dir, &l.fleet());
    void_and_clear(&l, "tehas", true).unwrap();
    status(&l, "tehas", SHOWN).unwrap();
    assert_eq!(snapshot(&dir, &l.fleet()), before);
}

#[test]
fn the_host_side_starts_no_process_and_reads_no_credential() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/unlock.rs");
    let text = std::fs::read_to_string(src).unwrap();
    for word in [
        "Command",
        "Runner",
        "process::",
        "credstore",
        "creds",
        "\"git\"",
        "factories",
        "remove_file",
        "remove_dir",
        "kill",
        "systemctl stop",
    ] {
        assert!(!text.contains(word), "unlock.rs has {word}");
    }
}

#[test]
fn after_an_unlock_a_new_run_is_approved_from_nothing() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    let old = approved(&l);
    drop(rollout::take(&l, &holder(4242)).unwrap());
    void_and_clear(&l, "tehas", true).unwrap();

    // The new run writes its own plan and signs it, as an approval does.
    let plan = br#"{"format":1,"industry":"tehas","settings":"b","release":{"from":"","to":""},"factories":[]}"#;
    std::fs::write(l.plan_file(), plan).unwrap();
    let shown = SHOWN + 60;
    let new = approval::sign(&key(), plan, shown);
    assert_eq!(holds(&l, &new, shown + 1), Ok(()));
    // The cancelled run's ticket holds for nothing of the new one.
    assert_eq!(
        approval::verify(&key(), plan, &old, old.expires, shown + 1),
        Err(Refused::Tag)
    );
    let _held = rollout::take(&l, &holder(5000)).unwrap();
    let s = status(&l, "tehas", shown + 1).unwrap();
    assert_eq!(s.plan, Plan::Written(s_written(&l)));
    assert_eq!(s.lock, Lock::Held(Record::Holder(holder(5000))));
}

fn s_written(l: &Layout) -> Seconds {
    let m = std::fs::metadata(l.plan_file())
        .unwrap()
        .modified()
        .unwrap();
    m.duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
}

#[test]
fn status_names_the_ticket_and_the_lock_with_what_resolves_each() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    let s = status(&l, "tehas", SHOWN).unwrap();
    assert_eq!(s.plan, Plan::None);
    assert_eq!(s.lock, Lock::Absent);
    assert!(s.lines().join("\n").contains("ticket: none"));

    approved(&l);
    let written = s_written(&l);
    let held = rollout::take(&l, &holder(4242)).unwrap();
    let s = status(&l, "tehas", written + 1).unwrap();
    let text = s.lines().join("\n");
    assert!(
        text.contains(&format!("expires by about {}", utc(written + TICKET_LIFE))),
        "{text}"
    );
    assert!(
        text.contains("`industry-fleet unlock tehas` voids it"),
        "{text}"
    );
    assert!(
        text.contains(&format!("lock: held by process 4242 since {}", utc(SHOWN))),
        "{text}"
    );
    assert!(
        text.contains("`industry-fleet unlock tehas` stops it before its next step"),
        "{text}"
    );
    // A status takes nothing from the holder and changes nothing.
    assert!(matches!(
        rollout::take(&l, &holder(1)),
        Err(Locked::Held { .. })
    ));
    assert_eq!(std::fs::read(l.plan_file()).unwrap(), PLAN);

    let late = status(&l, "tehas", written + TICKET_LIFE).unwrap();
    assert!(late.lines()[0].contains("expired"), "{:?}", late.lines());

    drop(held);
    let s = status(&l, "tehas", written + 1).unwrap();
    assert!(
        s.lines()[1].contains("`industry-fleet unlock --force tehas` clears it"),
        "{:?}",
        s.lines()
    );

    void_and_clear(&l, "tehas", true).unwrap();
    let s = status(&l, "tehas", written + 1).unwrap();
    assert!(matches!(s.plan, Plan::Void(_)), "{s:?}");
    assert!(s.lines()[0].starts_with("ticket: void"), "{:?}", s.lines());
    assert_eq!(s.lines()[1], "lock: free, a new rollout can start");
}

#[test]
fn host_runs_a_form_and_gives_its_code() {
    let dir = TestDir::new("fleet-unlock");
    let l = host(&dir);
    let _held = rollout::take(&l, &holder(4242)).unwrap();
    let force = Form::Unlock {
        industry: "tehas".to_owned(),
        force: true,
    };
    let (lines, code) = unlock::host(&l, &force, SHOWN).unwrap();
    assert_eq!(code, HELD);
    assert!(!lines.is_empty());
    let (_, code) = unlock::host(
        &l,
        &Form::Status {
            industry: "tehas".to_owned(),
        },
        SHOWN,
    )
    .unwrap();
    assert_eq!(code, 0);
}

#[test]
fn times_are_shown_in_utc() {
    assert_eq!(utc(0), "1970-01-01T00:00:00Z");
    assert_eq!(utc(951_782_400), "2000-02-29T00:00:00Z");
    assert_eq!(utc(SHOWN), "2026-11-06T21:20:00Z");
    assert_eq!(utc(4_102_444_799), "2099-12-31T23:59:59Z");
}
