//! The line's record of each factory of `[workshop]`, as the snapshot
//! carries it.

use queue::line::Record;
use serde::{Deserialize, Serialize};

/// One factory's latest record as the loop read it, or why it has none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub factory: String,
    pub record: Option<Record>,
    pub problem: Option<String>,
}
