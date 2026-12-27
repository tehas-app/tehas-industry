//! A schema of api/ and the check of a value against it, for this crate's
//! tests: the same check tehas-core's tests hold their files with.

use serde_json::{json, Value};

include!("../../core/src/plugin/schema/api.rs");
include!("../../core/src/plugin/schema/fits.rs");
