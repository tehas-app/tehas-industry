//! The schema compatibility gate: each rule refuses on its own and names its
//! numbers, the rules are asked in order and the first that holds is the one
//! reason, the boundary pairs either side of each rule, and the gate reads
//! nothing but the numbers it is given.

use settings::deploy_gate::{Gate, Reason, decide};

/// The one reason a refusal carries, with the whole verdict as the message
/// when it is not a refusal of exactly one.
fn only_reason(gate: &Gate) -> Reason {
    match gate {
        Gate::Refuse { reasons } => {
            assert_eq!(reasons.len(), 1, "{gate:#?}");
            reasons[0]
        }
        Gate::Allow => panic!("allowed: {gate:#?}"),
    }
}

#[test]
fn more_than_one_step_forward_is_refused_and_names_both_schemas() {
    let gate = decide(11, 9, 11, Some(9), 1);
    let reason = only_reason(&gate);
    assert_eq!(
        reason,
        Reason::ForwardStepTooLarge {
            target: 11,
            source: 9
        }
    );
    let says = reason.to_string();
    assert!(says.contains("schema 11"), "{says}");
    assert!(says.contains("schema 9"), "{says}");
}

#[test]
fn a_target_below_the_app_floor_is_refused_and_names_both_numbers() {
    let gate = decide(7, 9, 8, Some(9), 8);
    let reason = only_reason(&gate);
    assert_eq!(
        reason,
        Reason::BelowAppFloor {
            target: 7,
            floor: 8
        }
    );
    let says = reason.to_string();
    assert!(says.contains("schema 7"), "{says}");
    assert!(says.contains("floor 8"), "{says}");
}

#[test]
fn a_target_above_min_rollback_is_refused_and_names_both_numbers() {
    let gate = decide(10, 9, 9, Some(9), 1);
    let reason = only_reason(&gate);
    assert_eq!(
        reason,
        Reason::AboveMinRollbackCeiling {
            target: 10,
            min_rollback: 9
        }
    );
    let says = reason.to_string();
    assert!(says.contains("schema 10"), "{says}");
    assert!(says.contains("min-rollback 9"), "{says}");
}

#[test]
fn an_absent_schema_on_disk_is_a_malformed_report() {
    let gate = decide(9, 9, 9, None, 1);
    assert_eq!(only_reason(&gate), Reason::MalformedReport);
    let says = only_reason(&gate).to_string();
    assert!(says.contains("no readable schema"), "{says}");
}

#[test]
fn a_malformed_report_outranks_every_range_rule() {
    // Two steps forward, below the floor and above the ceiling all at once:
    // the report is asked first, so it is the one reason.
    let gate = decide(11, 9, 8, None, 12);
    assert_eq!(only_reason(&gate), Reason::MalformedReport);
}

#[test]
fn a_store_that_disagrees_with_the_running_release_is_refused() {
    // The target is one step past what the release declares, which alone
    // is allowed. The store is not at that release's schema, so the step is
    // not one step from what is on disk, and nothing is compared.
    let gate = decide(10, 9, 10, Some(8), 1);
    let reason = only_reason(&gate);
    assert_eq!(
        reason,
        Reason::DiskDisagrees {
            on_disk: 8,
            source: 9
        }
    );
    let says = reason.to_string();
    assert!(says.contains("schema 8"), "{says}");
    assert!(says.contains("schema 9"), "{says}");
}

#[test]
fn the_worked_example_is_refused_by_the_ceiling_alone() {
    // Target 10 is one step ahead of source 9, which the step rule allows.
    // The step rule is asked before the ceiling, so a gate that stopped at
    // it would allow this. The ceiling of 8 is asked on its own and refuses.
    let gate = decide(10, 9, 8, Some(9), 1);
    let Gate::Refuse { reasons } = &gate else {
        panic!("allowed: {gate:#?}");
    };
    assert_eq!(reasons.len(), 1, "{gate:#?}");
    assert_eq!(
        reasons[0],
        Reason::AboveMinRollbackCeiling {
            target: 10,
            min_rollback: 8
        }
    );
    let says = reasons[0].to_string();
    assert!(says.contains("10"), "{says}");
    assert!(says.contains("8"), "{says}");
}

#[test]
fn the_step_rule_outranks_the_floor_and_the_floor_the_ceiling() {
    // Two steps forward and below a floor above them both: the step is asked
    // first.
    let gate = decide(11, 9, 11, Some(9), 12);
    assert_eq!(
        only_reason(&gate),
        Reason::ForwardStepTooLarge {
            target: 11,
            source: 9
        }
    );
    // Below the floor and above the ceiling: the floor is asked first.
    let gate = decide(7, 9, 6, Some(9), 8);
    assert_eq!(
        only_reason(&gate),
        Reason::BelowAppFloor {
            target: 7,
            floor: 8
        }
    );
}

#[test]
fn the_boundary_pairs_each_state_all_five_numbers_and_one_verdict() {
    let allow = Gate::Allow;
    let refuse = |reason| Gate::Refuse {
        reasons: vec![reason],
    };
    // (target, source, min_rollback, on_disk, floor, verdict)
    let cases = [
        // The equal case, and one step forward.
        (9, 9, 9, Some(9), 1, allow.clone()),
        (10, 9, 10, Some(9), 1, allow.clone()),
        // Two steps forward, one past the boundary.
        (
            11,
            9,
            11,
            Some(9),
            1,
            refuse(Reason::ForwardStepTooLarge {
                target: 11,
                source: 9,
            }),
        ),
        // At the floor, and one below it.
        (8, 9, 8, Some(9), 8, allow.clone()),
        (
            7,
            9,
            8,
            Some(9),
            8,
            refuse(Reason::BelowAppFloor {
                target: 7,
                floor: 8,
            }),
        ),
        // The floor bites at a target that is otherwise a legal deploy.
        (
            9,
            9,
            9,
            Some(9),
            10,
            refuse(Reason::BelowAppFloor {
                target: 9,
                floor: 10,
            }),
        ),
        // At the ceiling, and one above it.
        (10, 9, 10, Some(9), 1, allow.clone()),
        (
            10,
            9,
            9,
            Some(9),
            1,
            refuse(Reason::AboveMinRollbackCeiling {
                target: 10,
                min_rollback: 9,
            }),
        ),
        // Nothing looks alarming, the target is the source, and still it is
        // above the ceiling the source declares: min_rollback is no floor.
        (
            9,
            9,
            8,
            Some(9),
            1,
            refuse(Reason::AboveMinRollbackCeiling {
                target: 9,
                min_rollback: 8,
            }),
        ),
        // The worked example.
        (
            10,
            9,
            8,
            Some(9),
            1,
            refuse(Reason::AboveMinRollbackCeiling {
                target: 10,
                min_rollback: 8,
            }),
        ),
        // The number on disk is the installed schema, not the target's.
        (
            10,
            9,
            10,
            Some(10),
            1,
            refuse(Reason::DiskDisagrees {
                on_disk: 10,
                source: 9,
            }),
        ),
    ];
    for (target, source, min_rollback, on_disk, floor, verdict) in cases {
        assert_eq!(
            decide(target, source, min_rollback, on_disk, floor),
            verdict,
            "target {target}, source {source}, min_rollback {min_rollback}, \
             on_disk {on_disk:?}, floor {floor}"
        );
    }
}

#[test]
fn the_equal_case_is_allowed_with_no_reason() {
    let gate = decide(9, 9, 9, Some(9), 1);
    assert_eq!(gate, Gate::Allow);
    assert!(!matches!(gate, Gate::Refuse { .. }), "{gate:#?}");
}

#[test]
fn a_rollback_step_is_allowed_with_no_reason() {
    let gate = decide(8, 9, 8, Some(9), 1);
    assert_eq!(gate, Gate::Allow);
    assert!(!matches!(gate, Gate::Refuse { .. }), "{gate:#?}");
}

#[test]
fn a_rollback_far_below_the_source_does_not_underflow() {
    let gate = decide(0, 9, 8, Some(9), 0);
    assert_eq!(gate, Gate::Allow);
}

#[test]
fn the_gate_reads_no_file_network_clock_or_command() {
    // The module doc names what it does not use, so comments are left out
    // before the needles are looked for.
    let source = include_str!("../../src/deploy_gate.rs");
    let code: String = source
        .lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n");
    for needle in [
        "std::fs",
        "std::net",
        "std::time",
        "SystemTime",
        "Instant",
        "Command::new",
    ] {
        assert!(!code.contains(needle), "the gate's code holds {needle}");
    }
    // The doc does name them, so the comments were really left out.
    assert!(source.contains("No file, network or"), "{source}");
}
