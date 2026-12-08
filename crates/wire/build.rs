//! `SERVED_APIS` from `api/versions.toml`, the one table of the versions
//! industry serves (docs/specs/2026-12-01-ui-layer.md, section 11.3). The
//! file is read here, at build time, so the table is never written twice.
//! A line is a comment, empty, or `<api> = "<major>.<minor>"`, each number
//! plain digits with no leading zero; anything else stops the build.

use std::fmt::Write as _;

const FILE: &str = "../../api/versions.toml";

fn main() {
    println!("cargo:rerun-if-changed={FILE}");
    let text = std::fs::read_to_string(FILE).unwrap_or_else(|e| panic!("{FILE}: {e}"));
    let mut table = String::from("&[");
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parsed = line.split_once('=').and_then(|(api, v)| {
            let api = api.trim();
            let v = v.trim().strip_prefix('"')?.strip_suffix('"')?;
            let name = !api.is_empty()
                && api
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            let (major, minor) = v.split_once('.')?;
            // Digits only, and no leading zero (`02.0`, `2.00`), as Obeya
            // reads a version: the value written back is the one read.
            let digits = |s: &str| {
                !s.is_empty()
                    && s.bytes().all(|b| b.is_ascii_digit())
                    && (s == "0" || !s.starts_with('0'))
            };
            (name && digits(major) && digits(minor)).then_some((api, v))
        });
        let Some((api, v)) = parsed else {
            panic!(
                "{FILE}:{}: not `<api> = \"<major>.<minor>\"`: {line}",
                n + 1
            );
        };
        let _ = write!(table, "({api:?}, {v:?}), ");
    }
    table.push(']');
    let out =
        std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("served_apis.rs");
    std::fs::write(&out, table).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}
