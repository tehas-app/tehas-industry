//! The mask and the gate read a long line in time near its length: a line of
//! repeats, each of which could start a secret, is not read again from each
//! of them. A bound in steps would need a counter in the code; instead a line
//! sixteen times as long (1 MiB against 64 KiB for an App's token, 256 KiB
//! against 16 KiB for the other shapes, to keep the file's time) may take
//! some times what the shorter one took, which is far from what a reading
//! again from each repeat takes, and wall clocks of any speed agree on it.

use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use redact::{holds_secret, mask, mask_joined};

const LARGE: usize = 1024 * 1024;
const MEDIUM: usize = 256 * 1024;

/// For a line that is one long run, not repeats: 64 KiB against 4 KiB keeps
/// the file's time where a reading again from each place would take minutes.
const SHORT: usize = 64 * 1024;

/// How many times what a line took one sixteen times as long may take. A reading near linear
/// takes about 16 times as long; one that reads the rest of the line again
/// from each repeat takes about 256 times as long.
const SLOWER: u32 = 48;

/// Room for a busy machine, beyond that.
const ROOM: Duration = Duration::from_secs(5);

fn repeated(unit: &str, len: usize) -> String {
    unit.repeat(len / unit.len())
}

/// `read` takes a line of `unit` repeated to [`MEDIUM`] within [`SLOWER`]
/// times what it takes on a sixteenth of that, and [`ROOM`].
fn near_linear(unit: String, read: fn(&str)) {
    near_linear_to(MEDIUM, unit, read);
}

/// The same, to `len`.
fn near_linear_to(len: usize, unit: String, read: fn(&str)) {
    near_linear_made(&format!("{unit:?}"), len, |n| repeated(&unit, n), read);
}

/// `read` takes the line `line` makes `len` long within [`SLOWER`] times what
/// it takes on the one it makes a sixteenth as long, and [`ROOM`].
fn near_linear_made(label: &str, len: usize, line: impl Fn(usize) -> String, read: fn(&str)) {
    let small = line(len / 16);
    let t = Instant::now();
    read(&small);
    let bound = t.elapsed() * SLOWER + ROOM;
    let large = line(len);
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        read(&large);
        let _ = tx.send(());
    });
    assert!(
        rx.recv_timeout(bound).is_ok(),
        "{label}: {len} bytes of it took over {bound:?}"
    );
}

fn both(line: &str) {
    mask(line);
    holds_secret(line);
}

/// The same with a join at each character.
fn joined(line: &str) {
    let joins: Vec<usize> = (0..=line.len()).collect();
    mask_joined(line, &joins);
}

/// An App's token runs on over dots, so a line of its prefix, twenty
/// letters and a dot is one token, read once.
#[test]
fn a_line_of_app_token_prefixes_with_dots_is_read_once() {
    near_linear_to(LARGE, format!("ghs_{}.", "abcdefghijklmnopqrst"), both);
}

#[test]
fn a_line_of_one_prefix_is_read_once() {
    near_linear("ghs_".to_owned(), both);
}

#[test]
fn a_line_of_model_key_prefixes_is_read_once() {
    near_linear("sk-".to_owned(), both);
}

#[test]
fn a_line_of_short_tokens_in_one_word_is_read_once() {
    near_linear("ghp_a".to_owned(), both);
    near_linear("tehasr_0a1b2c3d_a".to_owned(), both);
}

#[test]
fn a_line_of_names_is_read_once() {
    near_linear("key=".to_owned(), both);
}

#[test]
fn a_line_of_named_values_is_read_once() {
    near_linear("TOKEN=a ".to_owned(), both);
}

#[test]
fn a_line_of_headers_is_read_once() {
    near_linear("Authorization:".to_owned(), both);
}

#[test]
fn a_line_of_headers_with_values_is_read_once() {
    near_linear("Authorization: a ".to_owned(), both);
}

#[test]
fn a_line_of_flags_in_one_word_is_read_once() {
    near_linear("--a".to_owned(), both);
}

#[test]
fn a_line_of_escapes_is_read_once() {
    near_linear("%25".to_owned(), both);
    near_linear(r"\x1b(".to_owned(), both);
    near_linear("_".to_owned(), both);
}

#[test]
fn a_line_of_jwt_heads_is_read_once() {
    near_linear(format!("eyJ{}.", "abcdefghij"), both);
}

#[test]
fn a_line_of_jwt_heads_with_a_join_at_each_character_is_read_once() {
    near_linear(format!("eyJ{}.", "abcdefghij"), joined);
}

#[test]
fn a_line_of_app_token_prefixes_with_a_join_at_each_character_is_read_once() {
    near_linear(format!("ghs_{}.", "abcdefghijklmnopqrst"), joined);
}

#[test]
fn a_line_of_flags_with_a_join_at_each_character_is_read_once() {
    near_linear("--a".to_owned(), joined);
}

#[test]
fn a_line_of_names_with_a_join_at_each_character_is_read_once() {
    near_linear("key=".to_owned(), joined);
}

#[test]
fn a_word_with_a_join_at_each_character_is_read_once() {
    near_linear("a".to_owned(), joined);
}

#[test]
fn a_number_with_a_join_at_each_character_is_read_once() {
    near_linear("1".to_owned(), joined);
}

#[test]
fn underscores_with_a_join_at_each_character_are_read_once() {
    near_linear("_".to_owned(), joined);
}

/// A long name with a join at each character may start at each, and each
/// place is asked of the name read once, as `=` or `: ` ends it.
#[test]
fn a_long_name_with_a_join_at_each_character_is_read_once() {
    near_linear_made("name=", SHORT, |n| format!("{}=x", "a".repeat(n)), joined);
    near_linear_made("name: ", SHORT, |n| format!("{}: x", "a".repeat(n)), joined);
    near_linear_made(
        "Name=",
        SHORT,
        |n| format!("{}Key=x", "aB".repeat(n / 2)),
        joined,
    );
    near_linear_made("-name=", SHORT, |n| format!("{}=x", "-".repeat(n)), joined);
    near_linear_made(
        "-authorization:",
        SHORT,
        |n| format!("{}authorization: x", "-".repeat(n)),
        joined,
    );
    near_linear_made("name=", SHORT, |n| format!("{}=x", "a".repeat(n)), both);
}

/// Flags with a join at each character that share one long last part read
/// that part once.
#[test]
fn flags_that_share_a_long_name_with_a_join_at_each_character_are_read_once() {
    near_linear_made(
        "--a b",
        SHORT,
        |n| format!("{}{} v", "--a".repeat(n / 6), "b".repeat(n / 2)),
        joined,
    );
    near_linear_made(
        "--a b",
        SHORT,
        |n| format!("{}{} v", "--a".repeat(n / 6), "b".repeat(n / 2)),
        both,
    );
}

/// `read` takes a line of `unit` repeated to [`SHORT`] in time near its
/// length, plain and with a join at each character.
fn near_linear_both_ways(unit: &str) {
    near_linear_made(unit, SHORT, |n| repeated(unit, n), both);
    near_linear_made(unit, SHORT, |n| repeated(unit, n), joined);
}

/// ESC, `[` and a sequence's marks written in any form, before a word: each
/// place reads a few cuts of what stands before it.
#[test]
fn written_sequences_of_every_form_are_read_once() {
    for unit in [
        r"\033\13332m",
        "&#x1B;&#x5B;32m",
        "&#x1b;&#91;1;32m",
        r"\N{ESC}[32m",
    ] {
        near_linear_both_ways(unit);
    }
}

/// Raw marks before a word that may end a written `[`, as digits and `;`
/// do, and written marks in a run: each cut is read once from each place.
#[test]
fn marks_that_may_end_a_written_character_are_read_once() {
    for unit in [
        "1111111111111111111111111111111a",
        "1;1;1;1;1;1;1;1;1;1;1;1;1;1;1;1;x",
        "&#91;&#59;&#59;&#59;&#59;&#59;3m",
    ] {
        near_linear_both_ways(unit);
    }
}

/// Long runs of zeros or of encodings inside one written character.
#[test]
fn long_runs_inside_a_written_character_are_read_once() {
    near_linear_both_ways("%25252525251B%25252525255B32m");
    near_linear_made(
        "zeros",
        SHORT,
        |n| format!("&#x{}1b;[32m", "0".repeat(n)),
        both,
    );
    near_linear_made(
        "percents",
        SHORT,
        |n| format!("%{}1B[32m", "25".repeat(n / 2)),
        joined,
    );
}

/// A sequence's marks as they stand, hundreds before each word or one run
/// the whole line long, before the word and at its start: each run is read
/// once for the line, however many places ask about it.
#[test]
fn long_runs_of_plain_marks_are_read_once() {
    let token = format!("ghp_{}", "a1".repeat(18));
    for unit in [
        format!("\u{1b}[{}m{token} ", ";".repeat(200)),
        format!(r"\x1b[{}m{token} ", "0;".repeat(100)),
        format!("\u{1b}[{}m{token} ", "0".repeat(200)),
        format!(
            "x;{}&#27;&#91;{}m{token} ",
            ";".repeat(200),
            ";".repeat(200)
        ),
        format!("[{}m{token} ", ";".repeat(200)),
    ] {
        near_linear_both_ways(&unit);
    }
    for (label, run) in [("semicolons", ";"), ("digits", "0"), ("pairs", "0;")] {
        let line = |n: usize| format!("\u{1b}[{}m{token}", run.repeat(n / run.len()));
        near_linear_made(label, SHORT, line, both);
        near_linear_made(label, SHORT, line, joined);
    }
}
