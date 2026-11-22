//! The host's commands as the binary keeps them (`host::cli`): who is root,
//! and the factory commands a host runs, which must be the one list of
//! `ops`. The commands themselves have tests of their own.

use industry::host::cli::{factory_ops, is_root};
use industry_host::ops::Op;

#[test]
fn not_root_is_seen_in_proc_status() {
    assert!(is_root("Name:\tindustry\nUid:\t0\t0\t0\t0\n"));
    assert!(!is_root("Name:\tx\nUid:\t1000\t1000\t1000\t1000\n"));
    assert!(!is_root("garbage"));
}

#[test]
fn the_host_runs_exactly_the_commands_the_command_parses() {
    // The host's set is the list, not a copy of it: a name added to Op is a
    // command the host runs, and one dropped from it is a command the host
    // refuses.
    assert_eq!(factory_ops().to_vec(), Op::NAMES.to_vec());
    for name in factory_ops() {
        assert!(
            Op::parse(name).is_some(),
            "the host runs {name}, which is not a command"
        );
    }
}

#[test]
fn archive_is_a_command_of_the_host() {
    assert_eq!(Op::parse("archive"), Some(Op::Archive));
    assert!(factory_ops().contains(&"archive"));
}
