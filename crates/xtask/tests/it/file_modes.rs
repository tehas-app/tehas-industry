//! `files::write_atomic` gives a file the very mode it is asked, so no
//! caller asks one that lets another than the owner write.

use super::texts::texts;

#[test]
fn no_write_asks_a_file_that_others_may_write() {
    let sources = texts(&["ls-files", "-z", "crates/*/src/*.rs"], |_| true);
    let mut calls = 0;
    let mut wide = Vec::new();
    for (path, text) in &sources {
        for (at, name) in text.match_indices("write_atomic") {
            let call = &text[at + name.len()..];
            let call = &call[..call.find(";\n").unwrap_or(call.len())];
            calls += 1;
            let modes = call.split("0o").skip(1).filter_map(|m| {
                let digits = m.chars().take_while(|c| c.is_digit(8)).collect::<String>();
                u32::from_str_radix(&digits, 8).ok()
            });
            for mode in modes.filter(|m| m & 0o022 != 0) {
                let line = text[..at].lines().count();
                wide.push(format!("{path}:{line}: {mode:o}"));
            }
        }
    }
    assert!(calls > 20, "{calls} calls found");
    assert!(wide.is_empty(), "{wide:#?}");
}
