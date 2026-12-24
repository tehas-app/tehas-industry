//! Whose machine an annex's apply finds under its name, and who has the
//! address its slot stands for (#3224): both are asked before anything is
//! changed.

use crate::annex_names::{has, settings_with};
use crate::common::Fake;
use provision::create::{Act, MachineAct, Runner};
use provision::{Kind, MachineName, Machines, Note, Presence, Target};
use service_containers::names::Annex;
use service_containers::{annex_address_held, annex_container_steps, annex_machine_refused};
use settings::Settings;
use settings::bridge::bridge;

fn annexes(s: &Settings) -> Vec<Annex> {
    Annex::of(s, bridge(s).unwrap().0)
}

/// The machine of `name`, running, with no mark.
fn machine(f: &Fake, name: &str) -> MachineName {
    f.port()
        .machine(&Target::of(name).unwrap(), Presence::Running);
    MachineName::new(name).unwrap()
}

/// The container the apply launches carries the annex's name, and is its own
/// at the next run.
#[test]
fn a_container_the_apply_launched_is_its_own() {
    let (_d, s) = settings_with(&[("sample", 1)]);
    let a = annexes(&s).remove(0);
    let f = Fake::default();
    assert_eq!(annex_machine_refused(&f, &a.spec), Ok(None));
    let steps = annex_container_steps(&a.spec, "images:ubuntu/26.04", a.address).unwrap();
    let launched = steps
        .iter()
        .find_map(|step| match &step.act {
            Act::Machine {
                on,
                act: MachineAct::Launch(spec),
            } => Some((on.clone(), spec.clone())),
            _ => None,
        })
        .expect("a launch");
    assert_eq!(
        (launched.0.as_str(), launched.1.kind),
        ("sample", Kind::Annex)
    );
    f.machines()
        .launch(&Target::of("sample").unwrap(), &launched.1)
        .unwrap();
    assert_eq!(annex_machine_refused(&f, &a.spec), Ok(None));
}

/// A machine of the annex's name that carries no mark, or another's, is no
/// container of this annex: what a factory of that name left, for one.
#[test]
fn a_machine_that_was_there_is_refused_by_name() {
    let (_d, s) = settings_with(&[("sample", 1)]);
    let a = annexes(&s).remove(0);
    let f = Fake::default();
    let name = machine(&f, "sample");
    for mark in [None, Some("memo"), Some("")] {
        if let Some(mark) = mark {
            f.machines().set_note(&name, Note::Annex, mark).unwrap();
        }
        let why = annex_machine_refused(&f, &a.spec)
            .unwrap()
            .expect("refused");
        for word in [
            "the machine sample is there already",
            "Nothing on it was changed",
            "when nobody needs it, delete it with ",
            " --force sample and run this again",
        ] {
            assert!(why.contains(word), "{mark:?} {word}: {why}");
        }
    }
}

/// Whether the mark is there is not known when the host does not say, and
/// then nothing is done.
#[test]
fn a_host_that_does_not_answer_is_an_error() {
    let (_d, s) = settings_with(&[("sample", 1)]);
    let a = annexes(&s).remove(0);
    for op in [provision::Op::State, provision::Op::Note] {
        let f = Fake::default();
        machine(&f, "sample");
        f.port()
            .fail(op, provision::Times::Always, provision::times_out(op));
        annex_machine_refused(&f, &a.spec).expect_err("not known");
    }
}

/// Obeya's container was made without a mark by every release, and no factory
/// can have its name: it is asked nothing and refused nothing.
#[test]
fn obeyas_container_with_no_mark_is_not_refused() {
    let (_d, s) = settings_with(&[]);
    let f = Fake::default();
    machine(&f, "obeya");
    let obeya = settings::view::annex::OBEYA;
    let address = settings::bridge::obeya_address(bridge(&s).unwrap().0);
    assert_eq!(annex_machine_refused(&f, &obeya), Ok(None));
    assert_eq!(annex_address_held(&f, &s, &obeya, address), None);
    assert!(f.port().calls().is_empty());
}

/// The address is refused by the name of the machine that has it, with how it
/// lets go of it: a factory's by a drain and a stop, so that no cycle is cut,
/// the workshop's by a stop, Obeya's and another annex's by their own apply,
/// as their address is fixed. The annex's own container may have it.
#[test]
fn an_address_another_machine_has_is_refused_by_its_name() {
    let (_d, s) = settings_with(&[("memo", 2), ("sample", 1)]);
    let all = annexes(&s);
    let (memo, sample) = (&all[0], &all[1]);
    let factory = s.factories.keys().next().unwrap().as_str();
    for holder in [factory, "workshop", "obeya", "memo"] {
        let f = Fake::default();
        machine(&f, holder);
        let as_holder = Annex {
            spec: settings::view::annex::Spec {
                name: Box::leak(holder.to_owned().into_boxed_str()),
                ..memo.spec
            },
            ..memo.clone()
        };
        has(&f, &as_holder, &format!("198.51.100.9 {} ", memo.address));
        assert_eq!(
            annex_address_held(&f, &s, &sample.spec, sample.address),
            None,
            "{holder}"
        );
        has(&f, &as_holder, &format!("198.51.100.9 {} ", sample.address));
        let why = annex_address_held(&f, &s, &sample.spec, sample.address).expect(holder);
        let has = format!("the machine {holder} has {}", sample.address);
        assert!(why.contains(&has), "{has}: {why}");
        let cure = match holder {
            "workshop" => vec![
                "Stop it with ",
                "ends the chats",
                "run this again",
                "start it with ",
                "run this once more",
            ],
            "obeya" => vec!["industry annex apply obeya first"],
            "memo" => vec!["industry annex apply memo first"],
            _ => vec!["factory drain", "factory stop", "factory start", "undrain"],
        };
        let mut at = 0;
        for word in cure {
            at += why[at..]
                .find(word)
                .unwrap_or_else(|| panic!("{word}: {why}"));
        }
        // Only the workshop is stopped outright.
        assert_eq!(why.contains("Stop it with"), holder == "workshop", "{why}");
    }
    let f = Fake::default();
    machine(&f, "sample");
    has(&f, sample, &sample.address.to_string());
    assert_eq!(
        annex_address_held(&f, &s, &sample.spec, sample.address),
        None
    );
}
