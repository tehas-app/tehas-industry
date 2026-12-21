//! The fence of a process that can gain nothing, read from the process
//! itself: its `/proc/<pid>/status`. A unit's text says what it asks of
//! systemd; only the running process says what took hold. Obeya's check
//! reads it of the service from outside, and the agent's verb of its own
//! process before it starts pi.

/// The status line that says no privilege can be gained by an exec.
const NO_NEW_PRIVS: &str = "NoNewPrivs";

/// The first fence the text of a `/proc/<pid>/status` shows missing on its
/// process: `NoNewPrivs` when it is not 1, else the first of `sets`, the
/// capability sets that must be empty (`CapEff`, `CapPrm`, `CapBnd`), that
/// is not. A missing line is a missing fence. None when every fence holds.
pub fn missing_fence<'a>(status: &str, sets: &[&'a str]) -> Option<&'a str> {
    let field = |name: &str| {
        status
            .lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
            .map(str::trim)
    };
    if field(NO_NEW_PRIVS) != Some("1") {
        return Some(NO_NEW_PRIVS);
    }
    sets.iter()
        .copied()
        .find(|set| !field(set).is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b == b'0')))
}

#[cfg(test)]
mod tests {
    use super::missing_fence;

    const HELD: &str = "Name:\tpi\nCapPrm:\t0000000000000000\nCapEff:\t0000000000000000\n\
                        CapBnd:\t000001ffffffffff\nNoNewPrivs:\t1\n";

    #[test]
    fn a_fence_holds_only_where_its_line_says_so() {
        assert_eq!(missing_fence(HELD, &["CapEff", "CapPrm"]), None);
        assert_eq!(missing_fence(HELD, &["CapEff", "CapBnd"]), Some("CapBnd"));
        let gains = HELD.replace("NoNewPrivs:\t1", "NoNewPrivs:\t0");
        assert_eq!(missing_fence(&gains, &[]), Some("NoNewPrivs"));
        let held = HELD.replace("CapEff:\t0000000000000000", "CapEff:\t0000000000000400");
        assert_eq!(missing_fence(&held, &["CapEff"]), Some("CapEff"));
        let unsaid = HELD.replace("NoNewPrivs:\t1\n", "");
        assert_eq!(missing_fence(&unsaid, &[]), Some("NoNewPrivs"));
        assert_eq!(missing_fence(HELD, &["CapAmb"]), Some("CapAmb"), "no line");
        let empty = HELD.replace("CapPrm:\t0000000000000000", "CapPrm:\t");
        assert_eq!(missing_fence(&empty, &["CapPrm"]), Some("CapPrm"));
    }
}
