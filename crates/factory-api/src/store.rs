//! `tehas state check --json`, the state store's integrity and the rows of
//! each table (host/docs/api.md, "tehas state check", feature
//! [`STORE_CHECK`](crate::STORE_CHECK)). A program that moves a factory
//! compares the two sides with it, so it never runs the store's own binary.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{Error, V1};

/// The arguments after `tehas` for `tehas state check --json`. It reads
/// only, so it can be asked of a running factory.
pub fn store_check_args() -> Vec<String> {
    ["state", "check", "--json"].map(str::to_owned).to_vec()
}

/// A store that checked: tehas prints no object for one that did not, and
/// says why on standard error with exit 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreCheck {
    /// The store's schema version.
    pub schema: u64,
    /// Each table and its rows. The names are the store's own and change
    /// between schemas, so a caller compares them and never names one.
    pub rows: BTreeMap<String, u64>,
}

#[derive(Deserialize)]
struct Raw {
    #[allow(dead_code)]
    api: V1,
    verb: String,
    ok: bool,
    schema: u64,
    integrity: String,
    rows: BTreeMap<String, u64>,
}

impl StoreCheck {
    pub fn parse(json: &str) -> Result<Self, Error> {
        let raw: Raw = serde_json::from_str(json)?;
        let refuse = |why: String| Err(Error::Json(serde::de::Error::custom(why)));
        if raw.verb != "check" {
            return refuse(format!("the verb {:?}, not check", raw.verb));
        }
        if !raw.ok || raw.integrity != "ok" {
            return refuse(format!("the store did not check: {}", raw.integrity));
        }
        // tehas's schema holds both: a store has a version and a table.
        if raw.schema == 0 || raw.rows.is_empty() {
            return refuse("no schema version or no table".to_owned());
        }
        Ok(StoreCheck {
            schema: raw.schema,
            rows: raw.rows,
        })
    }
}
