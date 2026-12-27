//! The interface's times: UTC text in whole seconds, as
//! `2026-12-27T22:30:00Z`. One place has another form, the id of a running
//! cycle, whose start is in seconds since 1970.

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Deserializer};

/// A time in the interface's one form, or none. The parser alone takes
/// other forms too, with signs, spaces and fewer digits.
pub(crate) fn read(text: &str) -> Option<DateTime<Utc>> {
    const FORM: &[u8] = b"0000-00-00T00:00:00Z";
    let fits = |(sign, form): (u8, &u8)| match form {
        b'0' => sign.is_ascii_digit(),
        form => sign == *form,
    };
    if text.len() != FORM.len() || !text.bytes().zip(FORM).all(fits) {
        return None;
    }
    NaiveDateTime::parse_from_str(text, "%Y-%m-%dT%H:%M:%SZ")
        .ok()
        .map(|t| t.and_utc())
}

/// `at` in that form.
pub(crate) fn text(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// A field that must be a time. The error does not quote the field.
pub(crate) fn needed<'de, D: Deserializer<'de>>(d: D) -> Result<DateTime<Utc>, D::Error> {
    read(&String::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not a UTC time"))
}

/// The same for a field that may be left out.
pub(crate) fn perhaps<'de, D: Deserializer<'de>>(d: D) -> Result<Option<DateTime<Utc>>, D::Error> {
    needed(d).map(Some)
}

/// The id a running cycle's logs are read by: `work-<issue>-<start>`, from
/// the issue and the `startedAt` that the status gives. It is good for the
/// log route only and goes when the cycle ends. None for a number that is
/// no issue's or a start that does not read.
pub fn running_id(issue: u64, started_at: &str) -> Option<String> {
    let start = read(started_at)?.timestamp();
    ((1..=factory_api::ISSUE_MAX).contains(&issue) && start > 0)
        .then(|| format!("work-{issue}-{start}"))
}
