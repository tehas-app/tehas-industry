//! The reading and writing of a milestone's number in a target's id, for a
//! consumer that holds a 1.0 store or a request body: the two names so it
//! never parses a target's id or writes one itself.

use tehas_ports::TargetId;

/// The number of the milestone a target names, where a target is
/// a milestone and its id that number: for a 1.0 store, and the milestones'
/// pass, which still keep milestones by number, so the consumer never
/// parses a target's id itself. None for an id that is no such number.
pub fn milestone_of(target: &TargetId) -> Option<u64> {
    let text = target.as_str();
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) || text.starts_with('0') {
        return None;
    }
    text.parse().ok()
}

/// The target a milestone's number names: the inverse of [`milestone_of`],
/// for a consumer that holds only the number (a 1.0 store, a request body),
/// so it never writes a target's id itself. A number GitHub never gives (0)
/// names a target no read answers, so a write to it is `NotFound`.
pub fn target_of(number: u64) -> TargetId {
    TargetId::new(number.to_string())
}

#[cfg(test)]
mod tests {
    use tehas_ports::TargetId;

    use super::{milestone_of, target_of};

    /// A target's id is the milestone's number, and only a plain number.
    #[test]
    fn a_targets_milestone_number_is_the_adapters_to_read() {
        assert_eq!(milestone_of(&TargetId::new("12")), Some(12));
        for not in [
            "",
            "0",
            "012",
            "m-1",
            "1.0",
            "-3",
            "99999999999999999999999",
        ] {
            assert_eq!(milestone_of(&TargetId::new(not)), None, "{not}");
        }
    }

    /// The target a milestone's number names is the inverse of its reading
    /// (I4 slice 19).
    #[test]
    fn a_milestones_target_is_the_adapters_to_write() {
        assert_eq!(target_of(12), TargetId::new("12"));
        for n in [1, 7, 12, 99_999] {
            assert_eq!(milestone_of(&target_of(n)), Some(n), "{n}");
        }
        // GitHub gives no milestone 0: its target names none a read answers.
        assert_eq!(milestone_of(&target_of(0)), None);
    }
}
