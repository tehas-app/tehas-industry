//! The factory commands: the one list, [`Op::ALL`], of what
//! `industry factory <op>` accepts. industry's `main.rs` parses it and
//! `host::cli` asks it for the commands a host may run, so neither keeps its
//! own copy of the names: `host::cli` had a hand-written array of eight names beside a
//! nine-variant enum, and nothing in the workspace said they agreed.

/// What a factory command does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Create,
    Adopt,
    Upgrade,
    Drain,
    Undrain,
    Start,
    Stop,
    Destroy,
    Archive,
}

impl Op {
    /// Every factory command with the name it is typed as. This is the list:
    /// a name added here is the host's name too, and one missing here is a
    /// command no one runs.
    pub const ALL: [(Op, &'static str); 9] = [
        (Op::Create, "create"),
        (Op::Adopt, "adopt"),
        (Op::Upgrade, "upgrade"),
        (Op::Drain, "drain"),
        (Op::Undrain, "undrain"),
        (Op::Start, "start"),
        (Op::Stop, "stop"),
        (Op::Destroy, "destroy"),
        (Op::Archive, "archive"),
    ];

    /// The names of every factory command, in the order of [`Op::ALL`],
    /// which `tests/it/ops.rs` says agrees with it entry for entry: `const`
    /// cannot build one array from another, so the round trip is the check.
    pub const NAMES: [&'static str; 9] = [
        "create", "adopt", "upgrade", "drain", "undrain", "start", "stop", "destroy", "archive",
    ];

    /// The command `name` names, or None for a word that is not one.
    pub fn parse(name: &str) -> Option<Op> {
        Self::ALL
            .into_iter()
            .find(|(_, n)| *n == name)
            .map(|(op, _)| op)
    }
}
