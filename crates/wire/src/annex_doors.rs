//! Which annexes' doors the running workshop keeps shut, and why (#3225):
//! the file its start writes in its own state and `industry status` reads,
//! named and typed once for both.

use std::collections::BTreeMap;

/// The file in the workshop's state directory: a JSON object, each shut
/// door's reason by the annex's name.
pub const SHUT_DOORS_FILE: &str = "annex-doors.json";

/// Each annex whose door is shut, with why.
pub type ShutDoors = BTreeMap<String, String>;

/// What `body` says, or None when it is not that object or holds text a
/// terminal would hide.
pub fn shut_doors(body: &[u8]) -> Option<ShutDoors> {
    serde_json::from_slice::<ShutDoors>(body).ok().filter(|s| {
        !s.iter()
            .flat_map(|(k, v)| [k, v])
            .any(|t| crate::view_list::hides(t))
    })
}
