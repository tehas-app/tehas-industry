use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use concierge::limits::{Count, Refusal};
use concierge::store::{self, Kind, Secret, Store};
use testing::TestDir;

use crate::old_draft;

const DAY: i64 = 86_400;
const NOW: i64 = 20_000 * DAY + 100;

fn dir() -> TestDir {
    TestDir::new("concierge-store")
}

fn open() -> (Store, TestDir) {
    let d = dir();
    (Store::open(&d.join("concierge.db")).unwrap(), d)
}

/// A store 1.0.x wrote, not yet opened by this build: its file, and a
/// conversation of acme-web in it that opens with "a" and ended at `NOW`.
fn old() -> (std::path::PathBuf, i64, TestDir) {
    let d = dir();
    let path = d.join("concierge.db");
    old_draft::store(&path);
    let a = old_draft::conversation(&path, "acme-web", &hash("a"), NOW);
    (path, a, d)
}

fn hash(s: &str) -> [u8; 32] {
    Secret::hash(s)
}

fn addr(s: &Store, now: i64) -> String {
    s.address(store::day(now), "203.0.113.7").unwrap()
}

fn conv(s: &Store, secret: &str) -> i64 {
    let a = addr(s, NOW);
    s.open_conversation("acme-web", &hash(secret), &a, NOW)
        .unwrap()
}

/// Every byte the store has on disk, in all of its files.
fn on_disk(d: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for e in fs::read_dir(d).unwrap() {
        all.extend(fs::read(e.unwrap().path()).unwrap());
    }
    all
}

fn holds(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn secret_is_64_hex_and_new_each_time() {
    let (a, b) = (Secret::new().unwrap(), Secret::new().unwrap());
    assert_eq!(a.text().len(), 64);
    assert!(a.text().bytes().all(|c| c.is_ascii_hexdigit()));
    assert_ne!(a.text(), b.text());
}

#[test]
fn secret_hash_is_sha256() {
    let want = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
    let got: String = hash("hello").iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(got, want);
}

#[test]
fn conversation_is_found_by_hash_alone() {
    let (s, _d) = open();
    let id = conv(&s, "one");
    let c = s.conversation("acme-web", &hash("one")).unwrap().unwrap();
    assert_eq!(c.id, id);
    assert_eq!(c.last, NOW);
    assert_eq!((c.messages, c.tokens), (0, 0));
}

#[test]
fn secret_of_one_is_not_another() {
    let (s, _d) = open();
    conv(&s, "one");
    assert!(s.conversation("acme-web", &hash("two")).unwrap().is_none());
}

#[test]
fn same_secret_other_factory_is_none() {
    let (s, _d) = open();
    conv(&s, "one");
    assert!(s.conversation("acme-site", &hash("one")).unwrap().is_none());
}

#[test]
fn a_secret_opens_one_conversation() {
    let (s, _d) = open();
    conv(&s, "one");
    let a = addr(&s, NOW);
    assert!(
        s.open_conversation("acme-site", &hash("one"), &a, NOW)
            .is_err()
    );
}

#[test]
fn only_the_hash_is_kept() {
    let (s, d) = open();
    let secret = Secret::new().unwrap();
    let a = addr(&s, NOW);
    s.open_conversation("acme-web", &Secret::hash(secret.text()), &a, NOW)
        .unwrap();
    assert!(!holds(&on_disk(&d), secret.text()));
}

#[test]
fn the_files_are_the_owner_s() {
    let (s, d) = open();
    conv(&s, "one");
    for e in fs::read_dir(d).unwrap() {
        let mode = e.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }
}

#[test]
fn lines_are_of_one_conversation() {
    let (s, _d) = open();
    let (a, b) = (conv(&s, "a"), conv(&s, "b"));
    s.append(a, Kind::Visitor, "of a", NOW).unwrap();
    s.append(b, Kind::Visitor, "of b", NOW).unwrap();
    s.append(a, Kind::Concierge, "to a", NOW).unwrap();
    let lines = s.lines(a, 0, 100).unwrap();
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["of a", "to a"]);
    let lines = s.lines(b, 0, 100).unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "of b");
}

#[test]
fn a_visitor_s_numbers_say_nothing_of_other_visitors() {
    let (s, _d) = open();
    let (a, b) = (conv(&s, "a"), conv(&s, "b"));
    for _ in 0..3 {
        s.append(a, Kind::Visitor, "x", NOW).unwrap();
    }
    assert_eq!(s.append(b, Kind::Visitor, "y", NOW).unwrap(), 1);
}

#[test]
fn lines_start_after_and_stop_at_the_limit() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    let seqs: Vec<i64> = (0..4)
        .map(|i| s.append(a, Kind::Visitor, &format!("m{i}"), NOW).unwrap())
        .collect();
    let lines = s.lines(a, seqs[0], 2).unwrap();
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["m1", "m2"]);
}

#[test]
fn a_line_serializes_as_the_api_says() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    s.append(a, Kind::Note, "a note", NOW).unwrap();
    let line = serde_json::to_value(&s.lines(a, 0, 1).unwrap()[0]).unwrap();
    assert_eq!(line["kind"], "note");
    assert_eq!(line["text"], "a note");
    assert_eq!(line["seq"], 1);
    assert_eq!(line["at"], NOW);
    assert_eq!(line.as_object().unwrap().len(), 4, "{line}");
}

#[test]
fn a_visitor_s_line_adds_a_message_and_others_do_not() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    s.append(a, Kind::Visitor, "x", NOW + 5).unwrap();
    s.append(a, Kind::Concierge, "y", NOW + 6).unwrap();
    s.append(a, Kind::Note, "z", NOW + 7).unwrap();
    let c = s.conversation("acme-web", &hash("a")).unwrap().unwrap();
    assert_eq!(c.messages, 1);
    assert_eq!(c.last, NOW + 6);
}

#[test]
fn append_to_no_conversation_is_an_error() {
    let (s, _d) = open();
    assert!(s.append(99, Kind::Visitor, "x", NOW).is_err());
}

#[test]
fn address_is_never_stored_plain() {
    let (s, d) = open();
    let a = addr(&s, NOW);
    let id = s
        .open_conversation("acme-web", &hash("a"), &a, NOW)
        .unwrap();
    s.note_window(&a, NOW).unwrap();
    s.append(id, Kind::Visitor, "x", NOW).unwrap();
    assert!(!holds(&on_disk(&d), "203.0.113.7"));
    assert_eq!(a.len(), 64);
}

#[test]
fn a_plain_address_is_refused_by_what_keeps_one() {
    let (s, d) = open();
    assert!(
        s.open_conversation("acme-web", &hash("a"), "203.0.113.7", NOW)
            .is_err()
    );
    assert!(s.note_window("203.0.113.7", NOW).is_err());
    assert!(!holds(&on_disk(&d), "203.0.113.7"));
}

#[test]
fn salt_changes_with_the_day_and_old_salts_go() {
    let (s, _d) = open();
    let today = addr(&s, NOW);
    assert_eq!(addr(&s, NOW), today);
    let tomorrow = addr(&s, NOW + DAY);
    assert_ne!(tomorrow, today);
    // Today's salt is gone, so today's hash cannot be made again.
    assert_ne!(addr(&s, NOW), today);
}

#[test]
fn old_address_counts_go_with_the_salt() {
    let (s, _d) = open();
    let a = addr(&s, NOW);
    s.open_conversation("acme-web", &hash("a"), &a, NOW)
        .unwrap();
    assert_eq!(
        s.count("acme-web", None, &a, NOW)
            .unwrap()
            .address_conversations,
        1
    );
    addr(&s, NOW + DAY);
    assert_eq!(
        s.count("acme-web", None, &a, NOW)
            .unwrap()
            .address_conversations,
        0
    );
}

#[test]
fn day_is_utc() {
    assert_eq!(store::day(86_399), 0);
    assert_eq!(store::day(86_400), 1);
}

#[test]
fn day_rolls_at_utc_midnight() {
    let (s, _d) = open();
    let (before, after) = (DAY * 20_000 - 1, DAY * 20_000);
    let a = s.address(store::day(before), "203.0.113.7").unwrap();
    let id = s
        .open_conversation("acme-web", &hash("a"), &a, before)
        .unwrap();
    s.add_tokens(id, "acme-web", store::day(before), 100)
        .unwrap();
    s.add_tokens(id, "acme-web", store::day(after), 7).unwrap();
    let c = s.count("acme-web", Some(id), &a, before).unwrap();
    assert_eq!((c.factory_tokens, c.factory_conversations), (100, 1));
    let c = s.count("acme-web", Some(id), &a, after).unwrap();
    assert_eq!((c.factory_tokens, c.factory_conversations), (7, 0));
    // The conversation keeps all of it, whichever day it ran.
    assert_eq!(c.tokens, 107);
}

#[test]
fn a_turn_past_midnight_counts_on_the_day_it_is_given() {
    let (s, _d) = open();
    let id = conv(&s, "a");
    let a = addr(&s, NOW);
    s.add_tokens(id, "acme-web", store::day(NOW), 50).unwrap();
    let c = s.count("acme-web", Some(id), &a, NOW).unwrap();
    assert_eq!(c.factory_tokens, 50);
}

#[test]
fn huge_usage_stays_huge() {
    let (s, _d) = open();
    let id = conv(&s, "a");
    let a = addr(&s, NOW);
    for _ in 0..3 {
        s.add_tokens(id, "acme-web", store::day(NOW), u64::MAX)
            .unwrap();
    }
    let c = s.count("acme-web", Some(id), &a, NOW).unwrap();
    assert!(c.tokens > 1 << 32, "{c:?}");
    assert!(c.factory_tokens > 1 << 32, "{c:?}");
}

#[test]
fn window_is_fixed() {
    let (s, _d) = open();
    let a = addr(&s, NOW);
    let start = NOW - NOW % 600;
    for _ in 0..10 {
        s.note_window(&a, start + 599).unwrap();
    }
    let c = s.count("acme-web", None, &a, start).unwrap();
    assert_eq!(c.address_window, 10);
    let c = s.count("acme-web", None, &a, start + 600).unwrap();
    assert_eq!(c.address_window, 0);
}

#[test]
fn count_gathers_what_was_noted() {
    let (s, _d) = open();
    let id = conv(&s, "a");
    conv(&s, "b");
    let a = addr(&s, NOW);
    let day = store::day(NOW);
    s.note_window(&a, NOW).unwrap();
    s.append(id, Kind::Visitor, "x", NOW).unwrap();
    s.add_tokens(id, "acme-web", day, 9).unwrap();
    assert_eq!(
        s.count("acme-web", Some(id), &a, NOW).unwrap(),
        Count {
            address_window: 1,
            address_conversations: 2,
            factory_conversations: 2,
            factory_tokens: 9,
            messages: 1,
            tokens: 9,
        }
    );
}

#[test]
fn factories_count_apart() {
    let (s, _d) = open();
    let id = conv(&s, "a");
    let a = addr(&s, NOW);
    s.add_tokens(id, "acme-web", store::day(NOW), 9).unwrap();
    let c = s.count("acme-site", None, &a, NOW).unwrap();
    assert_eq!((c.factory_tokens, c.factory_conversations), (0, 0));
}

#[test]
fn a_count_of_no_conversation_is_an_error_not_zero() {
    let (s, _d) = open();
    let id = conv(&s, "a");
    let a = addr(&s, NOW);
    assert!(s.count("acme-web", Some(99), &a, NOW).is_err());
    assert!(s.count("acme-site", Some(id), &a, NOW).is_err());
}

#[test]
fn sweep_removes_after_30_days_and_keeps_day_29() {
    // A conversation of 1.0.x, so what that kept of a draft goes with it.
    let (path, a, d) = old();
    old_draft::line(&path, a, "visitor", "x", NOW);
    old_draft::keep(&path, a, "t", "b", NOW);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.sweep(NOW + 29 * DAY).unwrap(), 0);
    assert_eq!(s.sweep(NOW + 30 * DAY - 1).unwrap(), 0);
    assert!(s.conversation("acme-web", &hash("a")).unwrap().is_some());
    assert_eq!(s.sweep(NOW + 30 * DAY).unwrap(), 1);
    assert!(s.conversation("acme-web", &hash("a")).unwrap().is_none());
    assert!(s.lines(a, 0, 10).unwrap().is_empty());
    let db = rusqlite::Connection::open(d.join("concierge.db")).unwrap();
    let drafts: i64 = db
        .query_row("SELECT COUNT(*) FROM drafts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(drafts, 0);
}

#[test]
fn sweep_counts_from_the_last_message() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    s.append(a, Kind::Visitor, "x", NOW + 10 * DAY).unwrap();
    assert_eq!(s.sweep(NOW + 30 * DAY).unwrap(), 0);
    assert_eq!(s.sweep(NOW + 40 * DAY).unwrap(), 1);
}

#[test]
fn what_is_swept_leaves_the_disk() {
    let (path, a, d) = old();
    old_draft::line(&path, a, "visitor", "marker-of-a-visitor", NOW);
    old_draft::keep(&path, a, "marker-of-a-title", "marker-of-a-body", NOW);
    let s = Store::open(&path).unwrap();
    for marker in [
        "marker-of-a-visitor",
        "marker-of-a-title",
        "marker-of-a-body",
    ] {
        assert!(holds(&on_disk(&d), marker), "{marker}");
    }
    s.sweep(NOW + 30 * DAY).unwrap();
    let disk = on_disk(&d);
    for marker in [
        "marker-of-a-visitor",
        "marker-of-a-title",
        "marker-of-a-body",
    ] {
        assert!(!holds(&disk, marker), "{marker}");
    }
}

#[test]
fn size_grows_with_what_is_kept() {
    let (s, _d) = open();
    let before = s.size().unwrap();
    let a = conv(&s, "a");
    s.append(a, Kind::Visitor, &"x".repeat(100_000), NOW)
        .unwrap();
    assert!(s.size().unwrap() >= before + 100_000);
}

/// Fills the store with chats that all end at `NOW`, and says how many.
fn fill(s: &Store, chats: usize) -> usize {
    let a = addr(s, NOW);
    for i in 0..chats {
        let id = s
            .open_conversation("acme-web", &hash(&format!("fill-{i}")), &a, NOW)
            .unwrap();
        for _ in 0..12 {
            s.append(id, Kind::Visitor, &"x".repeat(1000), NOW).unwrap();
        }
    }
    chats
}

#[test]
fn size_falls_when_a_sweep_frees_the_room() {
    let (s, d) = open();
    let empty = s.size().unwrap();
    let chats = fill(&s, 300);
    let full = s.size().unwrap();
    assert!(full > 3_000_000, "{full}");
    assert_eq!(s.sweep(NOW + 30 * DAY).unwrap(), chats as u64);
    let swept = s.size().unwrap();
    assert!(swept < empty + 64 * 1024, "{swept} of {full}, from {empty}");

    // The room is used again, and the file is not made bigger for it.
    let file = fs::metadata(d.join("concierge.db")).unwrap().len();
    fill(&s, 300);
    assert!(fs::metadata(d.join("concierge.db")).unwrap().len() <= file + file / 10);
}

#[test]
fn size_counts_what_the_log_still_holds() {
    let (s, d) = open();
    let a = conv(&s, "a");
    s.append(a, Kind::Visitor, &"x".repeat(100_000), NOW)
        .unwrap();
    assert!(fs::metadata(d.join("concierge.db-wal")).unwrap().len() > 0);
    assert!(s.size().unwrap() >= 100_000);
}

#[test]
fn the_hourly_sweep_removes_old_salts_and_address_hashes_alone() {
    let (s, d) = open();
    let id = conv(&s, "a");
    let hash = addr(&s, NOW);
    s.note_window(&hash, NOW).unwrap();
    assert!(holds(&on_disk(&d), &hash));

    // A quiet day: nobody writes, and only the sweep runs.
    assert_eq!(s.sweep(NOW + DAY).unwrap(), 0);

    let db = rusqlite::Connection::open(d.join("concierge.db")).unwrap();
    let rows = |table: &str| -> i64 {
        db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(rows("salts"), 0);
    assert_eq!(rows("addresses"), 0);
    assert_eq!(rows("windows"), 0);
    drop(db);
    assert!(!holds(&on_disk(&d), &hash), "the hash stays on disk");

    // The conversation is another matter: it has its 30 days.
    assert!(
        s.conversation("acme-web", &crate::store::hash("a"))
            .unwrap()
            .is_some()
    );
    assert_eq!(s.lines(id, 0, 10).unwrap().len(), 0);
}

#[test]
fn the_sweep_leaves_today_alone() {
    let (s, _d) = open();
    conv(&s, "a");
    let hash = addr(&s, NOW);
    s.note_window(&hash, NOW).unwrap();
    assert_eq!(s.sweep(NOW).unwrap(), 0);
    assert_eq!(addr(&s, NOW), hash);
    let c = s.count("acme-web", None, &hash, NOW).unwrap();
    assert_eq!(c.address_conversations, 1);
    assert_eq!(c.address_window, 1);
}

#[test]
fn an_old_salt_leaves_the_disk_with_the_sweep() {
    let (s, d) = open();
    let hash = addr(&s, NOW);
    let salt = |d: &Path| -> Vec<u8> {
        let db = rusqlite::Connection::open(d.join("concierge.db")).unwrap();
        db.query_row("SELECT salt FROM salts", [], |r| r.get(0))
            .unwrap()
    };
    let bytes = salt(&d);
    assert_eq!(bytes.len(), 32);
    assert!(on_disk(&d).windows(32).any(|w| w == bytes));
    s.sweep(NOW + DAY).unwrap();
    assert!(!on_disk(&d).windows(32).any(|w| w == bytes));
    assert!(!holds(&on_disk(&d), &hash));
}

#[test]
fn stats_are_counts_only() {
    // The day's drafts are 1.0.x's count: 2.0 adds none to it.
    let (path, old, _d) = old();
    old_draft::keep(&path, old, "marker-of-a-title", "marker-of-a-body", NOW);
    let s = Store::open(&path).unwrap();
    let a = conv(&s, "b");
    let address = addr(&s, NOW);
    let day = store::day(NOW);
    s.append(a, Kind::Visitor, "marker-of-a-visitor", NOW)
        .unwrap();
    s.add_tokens(a, "acme-web", day, 12).unwrap();
    s.note_refusal("acme-web", day, "busy").unwrap();
    s.note_refusal("acme-web", day, "busy").unwrap();
    s.note_refusal("acme-site", day, "closed").unwrap();
    let stats = s.stats(day).unwrap();
    let f = &stats["factories"]["acme-web"];
    assert_eq!(f["conversations"], 1);
    assert_eq!(f["messages"], 1);
    assert_eq!(f["tokens"], 12);
    assert_eq!(f["drafts"], 1);
    // The concierge files no issues, so its day's count stays at 0.
    assert_eq!(f["filed"], 0);
    assert_eq!(f["refusals"]["busy"], 2);
    assert_eq!(stats["factories"]["acme-site"]["refusals"]["closed"], 1);
    assert_eq!(stats["factories"]["acme-site"]["tokens"], 0);
    let text = stats.to_string();
    assert!(!text.contains("marker"), "{text}");
    assert!(!text.contains(&address), "{text}");
}

#[test]
fn stats_of_another_day_are_its_own() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    s.add_tokens(a, "acme-web", store::day(NOW), 12).unwrap();
    let stats = s.stats(store::day(NOW) + 1).unwrap();
    assert!(stats["factories"].as_object().unwrap().is_empty());
}

#[test]
fn a_reopened_store_has_what_it_had() {
    let d = dir();
    let path = d.join("concierge.db");
    let s = Store::open(&path).unwrap();
    let a = addr(&s, NOW);
    let id = s
        .open_conversation("acme-web", &hash("a"), &a, NOW)
        .unwrap();
    s.append(id, Kind::Visitor, "x", NOW).unwrap();
    drop(s);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.lines(id, 0, 10).unwrap().len(), 1);
    assert_eq!(addr(&s, NOW), a);
}

#[test]
fn uncount_takes_back_one_message() {
    let (s, _d) = open();
    let id = conv(&s, "one");
    s.append(id, Kind::Visitor, "kept", NOW).unwrap();
    s.append(id, Kind::Visitor, "not counted", NOW).unwrap();
    s.uncount(id, store::day(NOW)).unwrap();
    let c = s.conversation("acme-web", &hash("one")).unwrap().unwrap();
    assert_eq!(c.messages, 1);
    let stats = s.stats(store::day(NOW)).unwrap();
    assert_eq!(stats["factories"]["acme-web"]["messages"], 1);
}

#[test]
fn uncount_leaves_the_line_the_tokens_and_the_window() {
    let (s, _d) = open();
    let id = conv(&s, "one");
    let a = addr(&s, NOW);
    s.note_window(&a, NOW).unwrap();
    s.append(id, Kind::Visitor, "hello", NOW).unwrap();
    s.add_tokens(id, "acme-web", store::day(NOW), 700).unwrap();
    s.uncount(id, store::day(NOW)).unwrap();
    assert_eq!(s.lines(id, 0, 10).unwrap().len(), 1);
    let c = s.count("acme-web", Some(id), &a, NOW).unwrap();
    assert_eq!((c.messages, c.tokens, c.factory_tokens), (0, 700, 700));
    // The rate holds down model calls, and this one was made.
    assert_eq!(c.address_window, 1);
}

#[test]
fn uncount_stops_at_zero() {
    let (s, _d) = open();
    let id = conv(&s, "one");
    s.uncount(id, store::day(NOW)).unwrap();
    let c = s.conversation("acme-web", &hash("one")).unwrap().unwrap();
    assert_eq!(c.messages, 0);
    let stats = s.stats(store::day(NOW)).unwrap();
    assert_eq!(stats["factories"]["acme-web"]["messages"], 0);
}

#[test]
fn uncount_touches_only_the_day_it_names() {
    let (s, _d) = open();
    let id = conv(&s, "one");
    s.append(id, Kind::Visitor, "hello", NOW).unwrap();
    s.uncount(id, store::day(NOW) + 1).unwrap();
    let stats = s.stats(store::day(NOW)).unwrap();
    assert_eq!(stats["factories"]["acme-web"]["messages"], 1);
    let next = s.stats(store::day(NOW) + 1).unwrap();
    assert!(next["factories"]["acme-web"].is_null());
}

#[test]
fn uncount_of_no_conversation_is_an_error() {
    let (s, _d) = open();
    assert!(s.uncount(99, store::day(NOW)).is_err());
}

#[test]
fn a_turn_cut_by_a_stop_gets_its_note_and_its_message_back() {
    let (s, _d) = open();
    let id = conv(&s, "x");
    s.append(id, Kind::Visitor, "a question", NOW).unwrap();
    let later = NOW + 3 * DAY;

    assert_eq!(s.end_cut_turns(later).unwrap(), 1);

    let lines = s.lines(id, 0, 10).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].kind, Kind::Note);
    assert_eq!(lines[1].text, Refusal::Rest.text());
    assert_eq!(lines[1].at, later);
    let c = s.conversation("acme-web", &hash("x")).unwrap().unwrap();
    assert_eq!(c.messages, 0);
    assert_eq!(c.last, NOW, "a note says nothing of the visitor");
    let day = store::day(NOW);
    let stats = s.stats(day).unwrap();
    assert_eq!(stats["factories"]["acme-web"]["messages"], 0);
    assert_eq!(stats["factories"]["acme-web"]["refusals"]["rest"], 1);
}

#[test]
fn a_turn_of_1_0_that_ended_on_its_draft_is_not_ended_again() {
    // The draft is now a line the concierge said, and a turn whose last line
    // is one has ended.
    let (path, id, _d) = old();
    old_draft::line(&path, id, "visitor", "a question", NOW);
    old_draft::keep(&path, id, "a title", "a body", NOW);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.end_cut_turns(NOW + 1).unwrap(), 0);
    let lines = s.lines(id, 0, 10).unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1].kind, Kind::Concierge);
}

#[test]
fn a_turn_that_ended_is_left_alone() {
    let (s, _d) = open();
    let replied = conv(&s, "x");
    s.append(replied, Kind::Visitor, "a", NOW).unwrap();
    s.append(replied, Kind::Concierge, "b", NOW).unwrap();
    let noted = conv(&s, "y");
    s.append(noted, Kind::Visitor, "a", NOW).unwrap();
    s.append(noted, Kind::Note, "b", NOW).unwrap();
    let empty = conv(&s, "z");

    assert_eq!(s.end_cut_turns(NOW + 1).unwrap(), 0);

    assert_eq!(s.lines(replied, 0, 10).unwrap().len(), 2);
    assert_eq!(s.lines(noted, 0, 10).unwrap().len(), 2);
    assert!(s.lines(empty, 0, 10).unwrap().is_empty());
}

#[test]
fn a_cut_turn_is_ended_once() {
    let (s, _d) = open();
    let id = conv(&s, "x");
    s.append(id, Kind::Visitor, "a", NOW).unwrap();
    assert_eq!(s.end_cut_turns(NOW + 1).unwrap(), 1);
    assert_eq!(s.end_cut_turns(NOW + 2).unwrap(), 0);
    assert_eq!(s.lines(id, 0, 10).unwrap().len(), 2);
}

// --- a store of 1.0.x ------------------------------------------------------------

const ISSUE: &str = "https://github.com/acme/web/issues/44";

fn drafts_kept(path: &Path) -> i64 {
    rusqlite::Connection::open(path)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM drafts", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn a_store_of_1_0_opens_with_each_draft_as_a_line_the_concierge_said() {
    let (path, a, _d) = old();
    old_draft::line(&path, a, "visitor", "please file this", NOW + 1);
    old_draft::line(&path, a, "concierge", "Here is a draft.", NOW + 2);
    old_draft::keep(
        &path,
        a,
        "Night mode",
        "The page is too bright.\n\n- 'quoted' \"twice\"\n- `@alice` é",
        NOW + 3,
    );
    old_draft::line(&path, a, "note", "a note", NOW + 4);
    old_draft::line(&path, a, "visitor", "shorter", NOW + 5);
    old_draft::keep_filed(&path, a, "Dark mode", "Too bright.", NOW + 6, Some(ISSUE));
    old_draft::line(&path, a, "concierge", "Filed as #44.", NOW + 7);
    let b = old_draft::conversation(&path, "acme-site", &hash("b"), NOW);
    old_draft::keep(&path, b, "Only a draft", "", NOW + 8);
    let before = old_draft::lines(&path, a);
    assert_eq!(old_draft::version(&path), 0);

    let s = Store::open(&path).unwrap();

    assert_eq!(old_draft::version(&path), 1);
    let after = s.lines(a, 0, 100).unwrap();
    assert_eq!(after.len(), before.len());
    for (line, (seq, at, kind, text)) in after.iter().zip(&before) {
        assert_eq!((line.seq, line.at), (*seq, *at), "its place and its time");
        if kind != "draft" {
            assert_eq!(serde_json::to_value(line.kind).unwrap(), kind.as_str());
            assert_eq!(&line.text, text);
        }
    }
    assert_eq!(after[2].kind, Kind::Concierge);
    assert_eq!(
        after[2].text,
        "I drafted this issue:\n\nNight mode\n\nThe page is too bright.\n\n- 'quoted' \"twice\"\n- `@alice` é"
    );
    assert_eq!(after[5].kind, Kind::Concierge);
    assert_eq!(
        after[5].text,
        format!("I drafted this issue:\n\nDark mode\n\nToo bright.\n\nIt was filed as {ISSUE}")
    );
    let other = s.lines(b, 0, 100).unwrap();
    assert_eq!(other.len(), 1);
    assert_eq!(
        (other[0].seq, other[0].at, other[0].kind),
        (1, NOW + 8, Kind::Concierge)
    );
    assert_eq!(other[0].text, "I drafted this issue:\n\nOnly a draft");
    // No line of the old kind is left for a reader to meet.
    for id in [a, b] {
        assert!(
            old_draft::lines(&path, id)
                .iter()
                .all(|(_, _, kind, _)| kind != "draft")
        );
    }
    // What 1.0.x counted and kept beside the lines is as it was.
    assert_eq!(drafts_kept(&path), 3);
    let c = s.conversation("acme-web", &hash("a")).unwrap().unwrap();
    assert_eq!((c.id, c.last, c.messages), (a, NOW, 0));
    let stats = s.stats(store::day(NOW)).unwrap();
    assert_eq!(stats["factories"]["acme-web"]["drafts"], 2);
    assert_eq!(stats["factories"]["acme-site"]["drafts"], 1);
}

#[test]
fn a_draft_line_whose_draft_is_gone_keeps_its_title() {
    let (path, a, _d) = old();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO lines (conversation, seq, at, kind, text, draft)
             VALUES (?1, 1, ?2, 'draft', 'A title', 9)",
            rusqlite::params![a, NOW],
        )
        .unwrap();
    let s = Store::open(&path).unwrap();
    let lines = s.lines(a, 0, 10).unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(
        (
            lines[0].seq,
            lines[0].at,
            lines[0].kind,
            lines[0].text.as_str()
        ),
        (1, NOW, Kind::Concierge, "A title")
    );
}

#[test]
fn a_store_of_1_0_with_no_draft_keeps_every_line() {
    let (path, a, _d) = old();
    old_draft::line(&path, a, "visitor", "a question", NOW + 1);
    old_draft::line(&path, a, "concierge", "an answer", NOW + 2);
    old_draft::line(&path, a, "note", "a note", NOW + 3);
    old_draft::line(&path, a, "wizard", "Open the ticket wizard", NOW + 4);
    let before = old_draft::lines(&path, a);
    let s = Store::open(&path).unwrap();
    assert_eq!(old_draft::version(&path), 1);
    assert_eq!(old_draft::lines(&path, a), before);
    let kinds: Vec<Kind> = s.lines(a, 0, 10).unwrap().iter().map(|l| l.kind).collect();
    assert_eq!(
        kinds,
        [Kind::Visitor, Kind::Concierge, Kind::Note, Kind::Wizard]
    );
}

#[test]
fn the_move_is_made_once() {
    let (path, a, _d) = old();
    old_draft::keep_filed(&path, a, "A title", "A body.", NOW, Some(ISSUE));
    drop(Store::open(&path).unwrap());
    let moved = old_draft::lines(&path, a);
    assert_eq!(
        moved[0].3,
        format!("I drafted this issue:\n\nA title\n\nA body.\n\nIt was filed as {ISSUE}")
    );
    // A line of the old kind put into a store of this version shows whether
    // the move runs again: it does not, and no reader takes the line.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO lines (conversation, seq, at, kind, text, draft)
             VALUES (?1, 2, ?2, 'draft', 'A title', 1)",
            rusqlite::params![a, NOW],
        )
        .unwrap();
    let s = Store::open(&path).unwrap();
    assert_eq!(old_draft::version(&path), 1);
    let now = old_draft::lines(&path, a);
    assert_eq!(now[0], moved[0]);
    assert_eq!((now[1].2.as_str(), now[1].3.as_str()), ("draft", "A title"));
    let err = s.lines(a, 0, 10).unwrap_err();
    assert!(err.contains("a line of kind \"draft\""), "{err}");
}

#[test]
fn a_new_store_is_of_this_version_from_the_start() {
    let d = dir();
    let path = d.join("concierge.db");
    let s = Store::open(&path).unwrap();
    assert_eq!(old_draft::version(&path), 1);
    let a = conv(&s, "a");
    s.append(a, Kind::Visitor, "x", NOW).unwrap();
    drop(s);
    let s = Store::open(&path).unwrap();
    assert_eq!(old_draft::version(&path), 1);
    assert_eq!(s.lines(a, 0, 10).unwrap().len(), 1);
    assert_eq!(
        s.stats(store::day(NOW)).unwrap()["factories"]["acme-web"]["drafts"],
        0
    );
}

#[test]
fn a_store_of_a_version_this_build_does_not_know_is_refused_and_left_as_it_is() {
    for version in [2, 7, -1] {
        let (path, a, d) = old();
        old_draft::keep(&path, a, "A title", "A body.", NOW);
        let before = old_draft::lines(&path, a);
        rusqlite::Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", version)
            .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let bytes = fs::read(&path).unwrap();
        let Err(err) = Store::open(&path) else {
            panic!("a store of version {version} opened");
        };
        assert!(
            err.contains(&format!(
                "the store's schema is {version}, and this build reads 1"
            )),
            "{err}"
        );
        assert!(err.contains("concierge.db"), "{err}");
        assert!(err.contains("run the release that wrote it"), "{err}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "version {version}");
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640, "not even its mode");
        assert_eq!(old_draft::version(&path), version);
        assert_eq!(old_draft::lines(&path, a), before);
        drop(d);
    }
}

/// The version is in the log alone, as after a stop that moved nothing into
/// the file: the refusal reads it there and moves nothing either. The file
/// and its log keep their bytes; SQLite may leave its index of the log, the
/// `-shm` file, beside them, which holds nothing of its own.
#[test]
fn a_refused_store_keeps_its_log_as_it_is() {
    let (path, a, d) = old();
    old_draft::keep(&path, a, "A title", "A body.", NOW);
    let held = rusqlite::Connection::open(&path).unwrap();
    held.pragma_update(None, "user_version", 2).unwrap();
    // A copy of the file and its log while a connection holds them, so no
    // close has moved the log into the file.
    let copy = d.join("copy");
    fs::create_dir(&copy).unwrap();
    let (file, log) = (copy.join("concierge.db"), copy.join("concierge.db-wal"));
    fs::copy(&path, &file).unwrap();
    fs::copy(d.join("concierge.db-wal"), &log).unwrap();
    let (file_bytes, log_bytes) = (fs::read(&file).unwrap(), fs::read(&log).unwrap());
    assert!(!log_bytes.is_empty());

    let Err(err) = Store::open(&file) else {
        panic!("a store of version 2 opened");
    };
    assert!(err.contains("the store's schema is 2"), "{err}");
    assert_eq!(fs::read(&file).unwrap(), file_bytes);
    assert_eq!(fs::read(&log).unwrap(), log_bytes);
    drop(held);
}

#[test]
fn two_that_open_a_store_of_1_0_at_once_move_it_once() {
    // The server and `stats` are two processes on one file.
    for _ in 0..5 {
        let (path, a, _d) = old();
        for i in 0..50 {
            old_draft::keep(&path, a, &format!("Title {i}"), "A body.", NOW + i);
        }
        let start = std::sync::Barrier::new(4);
        let opened: Vec<Result<usize, String>> = std::thread::scope(|scope| {
            let hands: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        let s = Store::open(&path)?;
                        Ok(s.lines(a, 0, 100)?.len())
                    })
                })
                .collect();
            hands.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(opened, vec![Ok(50); 4]);
        assert_eq!(old_draft::version(&path), 1);
        for (i, (_, _, kind, text)) in old_draft::lines(&path, a).iter().enumerate() {
            assert_eq!(kind, "concierge");
            assert_eq!(
                text,
                &format!("I drafted this issue:\n\nTitle {i}\n\nA body.")
            );
        }
    }
}
