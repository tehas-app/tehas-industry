//! A machine held to the address that it has.

use std::net::Ipv4Addr;

use provision::create::ISOLATED;
use provision::{
    Call, Ended, FakeMachines, Fault, GuestCommand, Machines, Nic, Op, Presence, Ran, Refusal,
    Said, Target, Times, Who, address_held, hold_address, times_out,
};

use crate::machine_acts::Port;

const ANEW: &str = "stop and start it";
const BRIDGE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

fn at(last: u8) -> Ipv4Addr {
    Ipv4Addr::new(192, 0, 2, last)
}

fn held(last: u8) -> Nic {
    Nic {
        ipv4: Some(at(last)),
        ipv4_filtered: true,
        ..ISOLATED
    }
}

fn machine(nic: Option<Nic>, says: &str) -> (Port, Target) {
    let t = Target::of("acme").unwrap();
    let p = Port(FakeMachines::new());
    p.0.machine(&t, Presence::Running).with_nic(&t, nic);
    let ran = Ran {
        ended: Ended::Exit(0),
        stdout: says.as_bytes().to_vec(),
        said: String::new(),
    };
    let cmd = GuestCommand::new("hostname", &["-I"]).unwrap();
    p.0.answer(&t, &Who::Root, &cmd, &[ran]);
    (p, t)
}

/// The host's list has the address for another machine, or the settings keep it:
/// it is said whose it is, and nothing changes. The machine's own row is no
/// other's.
#[test]
fn an_address_is_held_that_the_host_has_for_no_other() {
    let refused = |p: &Port, t: &Target, whose: &str| {
        let said = hold_address(p, t, BRIDGE, ANEW).unwrap_err();
        assert!(said.contains(whose) && said.contains("acme is"), "{said}");
        assert!(p.0.never(|c| matches!(c, Call::SetNic(..))), "{whose}");
    };
    let (p, t) = machine(None, "192.0.2.21");
    p.0.leased("acme", at(21)).leased("beta", at(22));
    assert_eq!(hold_address(&p, &t, BRIDGE, ANEW), Ok(at(21)));

    let (p, t) = machine(None, "192.0.2.21");
    p.0.leased("acme", at(21)).leased("beta", at(21));
    refused(&p, &t, "that of the machine beta");
    let (p, t) = machine(None, "192.0.2.21");
    p.0.leased("beta. Next: x", at(21));
    refused(&p, &t, "that of the machine \"beta. Next: x\".");
    // Held for one that does not run.
    let (p, t) = machine(None, "192.0.2.21");
    let beta = Target::of("beta").unwrap();
    p.0.machine(&beta, Presence::Stopped)
        .with_nic(&beta, Some(held(21)));
    refused(&p, &t, "that of the machine beta");
    // A device that a person set, and that is not filtered yet.
    let open = Nic {
        ipv4_filtered: false,
        ..held(21)
    };
    let (p, t) = machine(Some(open), "192.0.2.99");
    p.0.leased("beta", at(21));
    refused(&p, &t, "that of the machine beta");
    for (says, whose) in [
        ("192.0.2.1", "the bridge's own"),
        ("192.0.2.252", "Obeya's"),
        ("192.0.2.240", "kept for the annexes"),
    ] {
        let (p, t) = machine(None, says);
        refused(&p, &t, whose);
    }
    // The host does not say.
    let (p, t) = machine(None, "192.0.2.21");
    p.0.fail(Op::Leases, Times::Once, times_out(Op::Leases));
    refused(&p, &t, "does not say which addresses");
}

/// What the machine writes on standard error stands in quotes in a line of ours.
#[test]
fn what_a_machine_says_of_its_address_is_quoted() {
    let (p, t) = machine(None, "");
    let ran = Ran {
        ended: Ended::Exit(1),
        stdout: Vec::new(),
        said: "done\". Next: sudo industry read on beta".to_owned(),
    };
    let cmd = GuestCommand::new("hostname", &["-I"]).unwrap();
    p.0.answer(&t, &Who::Root, &cmd, &[ran]);
    let said = hold_address(&p, &t, BRIDGE, ANEW).unwrap_err();
    assert!(said.contains("exit 1") && said.contains("read on beta"));
    assert!(!bounded::outside_quotes(&said).contains("beta"), "{said}");
}

/// The address of a workshop that is not held may be in no list, so a factory
/// waits for it. The workshop itself waits for nobody.
#[test]
fn no_factory_is_held_before_the_workshop() {
    let (p, t) = machine(None, "192.0.2.21");
    let workshop = Target::of("workshop").unwrap();
    p.0.machine(&workshop, Presence::Running);
    let said = hold_address(&p, &t, BRIDGE, ANEW).unwrap_err();
    assert!(said.contains("sudo industry workshop create"), "{said}");
    assert_eq!(p.0.nic(&t), Ok(None));
    p.0.with_nic(&workshop, Some(held(9)));
    assert_eq!(hold_address(&p, &t, BRIDGE, ANEW), Ok(at(21)));
    p.0.with_nic(
        &workshop,
        Some(Nic {
            ipv4_filtered: false,
            ..held(9)
        }),
    );
    assert_eq!(hold_address(&p, &workshop, BRIDGE, ANEW), Ok(at(9)));
}

#[test]
fn a_machine_is_held_to_the_address_it_has() {
    for nic in [None, Some(ISOLATED)] {
        let (p, t) = machine(nic, "192.0.2.21 198.51.100.1 2001:db8::1 \n");
        assert_eq!(hold_address(&p, &t, BRIDGE, ANEW), Ok(at(21)));
        assert_eq!(p.0.nic(&t), Ok(Some(held(21))));
    }
    // Named and not filtered, as a person may have left it.
    let open = Nic {
        ipv4_filtered: false,
        ..held(22)
    };
    let (p, t) = machine(Some(open), "192.0.2.99");
    assert_eq!(hold_address(&p, &t, BRIDGE, ANEW), Ok(at(22)));
    assert_eq!(p.0.nic(&t), Ok(Some(held(22))));
    // Held already: nothing is asked of it and nothing changed.
    let from = p.0.calls().len();
    assert_eq!(hold_address(&p, &t, BRIDGE, ANEW), Ok(at(22)));
    assert_eq!(p.0.calls()[from..], [Call::Nic(t)]);
}

/// What is no one address of its own is not held, and nothing is changed.
#[test]
fn an_address_that_is_not_clear_or_is_anothers_is_refused() {
    for says in [
        "",
        "198.51.100.1",
        "198.51.100.21",
        "192.0.2.21 192.0.2.22",
        "192.0.2.1",
        "192.0.2.255",
        "192.0.2.252",
        "192.0.2.236",
    ] {
        let (p, t) = machine(None, says);
        let said = hold_address(&p, &t, BRIDGE, ANEW).unwrap_err();
        assert!(said.contains("acme is not held"), "{said}");
        assert_eq!(p.0.nic(&t), Ok(None), "{says:?}");
    }
    let (p, t) = machine(None, "192.0.2.21");
    p.0.fail(Op::Nic, Times::Once, times_out(Op::Nic));
    hold_address(&p, &t, BRIDGE, ANEW).unwrap_err();
    assert!(p.0.never(|c| matches!(c, Call::SetNic(..))));
}

/// Another machine is held to the address: the host's no is said with the way
/// out, and the device is as it was. No answer is no such no.
#[test]
fn what_the_host_refuses_leaves_the_machine_as_it_was() {
    let (p, t) = machine(Some(ISOLATED), "192.0.2.21");
    let no = Fault::Refused(Refusal::Invalid, Said::new("in use by another"));
    p.0.fail(Op::SetNic, Times::Once, no);
    let said = hold_address(&p, &t, BRIDGE, ANEW).unwrap_err();
    for part in ["192.0.2.21", "stays as it was", "in use by another", ANEW] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!(p.0.nic(&t), Ok(Some(ISOLATED)));
    assert_eq!(address_held(&&p.0, &t), Ok(None));
    p.0.fail(Op::SetNic, Times::Once, times_out(Op::SetNic));
    let said = hold_address(&p, &t, BRIDGE, ANEW).unwrap_err();
    assert!(
        said.contains("may be by now") && !said.contains(ANEW),
        "{said}"
    );
}
