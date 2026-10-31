use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier};

use concierge::limits::{self, Count, Refusal};
use concierge::store::{self, Claim, Kind, Press, Secret, Store};
use settings::Limits;

static NEXT: AtomicU64 = AtomicU64::new(0);
const DAY: i64 = 86_400;
const NOW: i64 = 20_000 * DAY + 100;

fn dir() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("concierge-store-{}-{n}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    d
}

fn open() -> (Store, PathBuf) {
    let d = dir();
    (Store::open(&d.join("concierge.db")).unwrap(), d)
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
    assert_eq!((c.messages, c.tokens, c.filed), (0, 0, false));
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
    s.add_draft(a, "t", "b", NOW).unwrap().unwrap();
    assert_eq!(s.add_draft(b, "t", "b", NOW).unwrap(), Some(1));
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
    assert!(line.get("draft").is_none());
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
fn a_draft_line_comes_only_from_add_draft() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    assert!(s.append(a, Kind::Draft, "t", NOW).is_err());
}

#[test]
fn append_to_no_conversation_is_an_error() {
    let (s, _d) = open();
    assert!(s.append(99, Kind::Visitor, "x", NOW).is_err());
}

#[test]
fn a_draft_is_a_line_with_its_text() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    let id = s.add_draft(a, "title", "body", NOW).unwrap().unwrap();
    let lines = s.lines(a, 0, 10).unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].kind, Kind::Draft);
    let d = lines[0].draft.as_ref().unwrap();
    assert_eq!(
        (d.id, d.title.as_str(), d.body.as_str()),
        (id, "title", "body")
    );
    assert_eq!(d.filed, None);
}

#[test]
fn sixth_draft_is_refused() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    for _ in 0..5 {
        assert!(s.add_draft(a, "t", "b", NOW).unwrap().is_some());
    }
    assert_eq!(s.add_draft(a, "t", "b", NOW).unwrap(), None);
    assert_eq!(s.lines(a, 0, 100).unwrap().len(), 5);
}

#[test]
fn someone_else_s_draft_is_none() {
    let (s, _d) = open();
    let (a, b) = (conv(&s, "a"), conv(&s, "b"));
    let id = s.add_draft(a, "t", "x", NOW).unwrap().unwrap();
    assert!(s.draft(a, id).unwrap().is_some());
    assert!(s.draft(b, id).unwrap().is_none());
    assert!(s.mark_filed(b, id, "https://x").is_err());
    assert_eq!(s.draft(a, id).unwrap().unwrap().filed, None);
}

#[test]
fn a_conversation_files_once() {
    let (s, _d) = open();
    let a = conv(&s, "a");
    let one = s.add_draft(a, "t", "x", NOW).unwrap().unwrap();
    let two = s.add_draft(a, "t", "y", NOW).unwrap().unwrap();
    s.mark_filed(a, one, "https://x/1").unwrap();
    assert_eq!(
        s.draft(a, one).unwrap().unwrap().filed.as_deref(),
        Some("https://x/1")
    );
    assert!(
        s.conversation("acme-web", &hash("a"))
            .unwrap()
            .unwrap()
            .filed
    );
    assert!(s.mark_filed(a, two, "https://x/2").is_err());
    assert!(s.mark_filed(a, one, "https://x/3").is_err());
    assert_eq!(s.draft(a, two).unwrap().unwrap().filed, None);
}

fn press(conversation: i64, draft: i64, address: &str) -> Press {
    Press {
        factory: "acme-web".to_owned(),
        conversation,
        draft,
        address: address.to_owned(),
        now: NOW,
    }
}

fn free(_: &Count) -> Result<(), Refusal> {
    Ok(())
}

#[test]
fn a_claim_gives_the_text_counts_and_shuts_the_chat() {
    let (s, _d) = open();
    let (a, address) = (conv(&s, "a"), addr(&s, NOW));
    let id = s.add_draft(a, "t", "x", NOW).unwrap().unwrap();
    let Claim::Taken(draft) = s.claim(&press(a, id, &address), free).unwrap() else {
        panic!("not taken");
    };
    assert_eq!((draft.title.as_str(), draft.body.as_str()), ("t", "x"));

    let c = s.conversation("acme-web", &hash("a")).unwrap().unwrap();
    assert!(c.filed);
    assert_eq!(s.draft(a, id).unwrap().unwrap().filed, None);
    let c = s.count("acme-web", None, &address, NOW).unwrap();
    assert_eq!((c.address_filed, c.factory_filed), (1, 1));
    assert!(matches!(
        s.claim(&press(a, id, &address), free).unwrap(),
        Claim::Filed
    ));
}

#[test]
fn mark_filed_ends_a_claim() {
    let (s, _d) = open();
    let (a, address) = (conv(&s, "a"), addr(&s, NOW));
    let id = s.add_draft(a, "t", "x", NOW).unwrap().unwrap();
    s.claim(&press(a, id, &address), free).unwrap();
    s.mark_filed(a, id, "https://x/1").unwrap();
    assert_eq!(
        s.draft(a, id).unwrap().unwrap().filed.as_deref(),
        Some("https://x/1")
    );
    assert!(s.mark_filed(a, id, "https://x/2").is_err());
    // A filing that came to its end is not taken back.
    s.unclaim(&press(a, id, &address)).unwrap();
    let c = s.conversation("acme-web", &hash("a")).unwrap().unwrap();
    assert!(c.filed);
    let c = s.count("acme-web", None, &address, NOW).unwrap();
    assert_eq!((c.address_filed, c.factory_filed), (1, 1));
}

#[test]
fn unclaim_gives_back_what_the_claim_took_once() {
    let (s, _d) = open();
    let (a, address) = (conv(&s, "a"), addr(&s, NOW));
    let id = s.add_draft(a, "t", "x", NOW).unwrap().unwrap();
    s.note_filed("acme-web", &address, store::day(NOW)).unwrap();
    s.claim(&press(a, id, &address), free).unwrap();
    s.unclaim(&press(a, id, &address)).unwrap();
    s.unclaim(&press(a, id, &address)).unwrap();
    let c = s.count("acme-web", None, &address, NOW).unwrap();
    assert_eq!((c.address_filed, c.factory_filed), (1, 1));
    let c = s.conversation("acme-web", &hash("a")).unwrap().unwrap();
    assert!(!c.filed);
    assert!(matches!(
        s.claim(&press(a, id, &address), free).unwrap(),
        Claim::Taken(_)
    ));
}

#[test]
fn a_claim_of_nothing_or_another_factory_takes_nothing() {
    let (s, _d) = open();
    let (a, address) = (conv(&s, "a"), addr(&s, NOW));
    let id = s.add_draft(a, "t", "x", NOW).unwrap().unwrap();
    assert!(matches!(
        s.claim(&press(a, id + 1, &address), free).unwrap(),
        Claim::NoDraft
    ));
    let mut other = press(a, id, &address);
    other.factory = "acme-site".to_owned();
    assert!(matches!(s.claim(&other, free).unwrap(), Claim::NoDraft));
    let c = s.conversation("acme-web", &hash("a")).unwrap().unwrap();
    assert!(!c.filed);
}

#[test]
fn a_claim_past_the_limit_takes_nothing() {
    let (s, _d) = open();
    let (a, address) = (conv(&s, "a"), addr(&s, NOW));
    let id = s.add_draft(a, "t", "x", NOW).unwrap().unwrap();
    let got = s
        .claim(&press(a, id, &address), |_| Err(Refusal::FactoryDay))
        .unwrap();
    assert!(matches!(got, Claim::Refused(Refusal::FactoryDay)));
    let c = s.conversation("acme-web", &hash("a")).unwrap().unwrap();
    assert!(!c.filed);
    let c = s.count("acme-web", None, &address, NOW).unwrap();
    assert_eq!((c.address_filed, c.factory_filed), (0, 0));
}

#[test]
fn a_claim_refuses_a_plain_address() {
    let (s, d) = open();
    let a = conv(&s, "a");
    let id = s.add_draft(a, "t", "x", NOW).unwrap().unwrap();
    assert!(s.claim(&press(a, id, "203.0.113.7"), free).is_err());
    assert!(!holds(&on_disk(&d), "203.0.113.7"));
}

/// Every thread starts together, each with a chat of its own, so nothing but
/// the claim can keep them inside the limit.
#[test]
fn claims_at_once_stay_within_the_limit() {
    let l = Limits {
        tokens_per_day: 1,
        conversations_per_day: 1,
        filed_per_day: 5,
        messages_per_conversation: 1,
    };
    for _ in 0..20 {
        let (s, _d) = open();
        let s = Arc::new(s);
        let address = addr(&s, NOW);
        let barrier = Arc::new(Barrier::new(8));
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let (s, barrier, l) = (Arc::clone(&s), Arc::clone(&barrier), l);
                let id = conv(&s, &format!("c{i}"));
                s.add_draft(id, "t", "x", NOW).unwrap().unwrap();
                // Each its own address, so the factory's limit is what holds.
                let a = s
                    .address(store::day(NOW), &format!("203.0.113.{i}"))
                    .unwrap();
                std::thread::spawn(move || {
                    barrier.wait();
                    let p = press(id, 1, &a);
                    s.claim(&p, |c| limits::may_file(&l, c)).unwrap()
                })
            })
            .collect();
        let taken = threads
            .into_iter()
            .map(|t| t.join().unwrap())
            .filter(|c| matches!(c, Claim::Taken(_)))
            .count();
        assert_eq!(taken, 5);
        let c = s.count("acme-web", None, &address, NOW).unwrap();
        assert_eq!(c.factory_filed, 5);
    }
}

#[test]
fn address_is_never_stored_plain() {
    let (s, d) = open();
    let a = addr(&s, NOW);
    let id = s
        .open_conversation("acme-web", &hash("a"), &a, NOW)
        .unwrap();
    s.note_window(&a, NOW).unwrap();
    s.note_filed("acme-web", &a, store::day(NOW)).unwrap();
    s.append(id, Kind::Visitor, "x", NOW).unwrap();
    assert!(!holds(&on_disk(&d), "203.0.113.7"));
    assert_eq!(a.len(), 64);
}

#[test]
fn a_plain_address_is_refused_by_what_keeps_one() {
    let (s, d) = open();
    let day = store::day(NOW);
    assert!(
        s.open_conversation("acme-web", &hash("a"), "203.0.113.7", NOW)
            .is_err()
    );
    assert!(s.note_window("203.0.113.7", NOW).is_err());
    assert!(s.note_filed("acme-web", "203.0.113.7", day).is_err());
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
    s.note_filed("acme-web", &a, day).unwrap();
    s.append(id, Kind::Visitor, "x", NOW).unwrap();
    s.add_tokens(id, "acme-web", day, 9).unwrap();
    assert_eq!(
        s.count("acme-web", Some(id), &a, NOW).unwrap(),
        Count {
            address_window: 1,
            address_conversations: 2,
            address_filed: 1,
            factory_conversations: 2,
            factory_tokens: 9,
            factory_filed: 1,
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
    let (s, _d) = open();
    let a = conv(&s, "a");
    s.append(a, Kind::Visitor, "x", NOW).unwrap();
    s.add_draft(a, "t", "b", NOW).unwrap().unwrap();
    assert_eq!(s.sweep(NOW + 29 * DAY).unwrap(), 0);
    assert_eq!(s.sweep(NOW + 30 * DAY - 1).unwrap(), 0);
    assert!(s.conversation("acme-web", &hash("a")).unwrap().is_some());
    assert_eq!(s.sweep(NOW + 30 * DAY).unwrap(), 1);
    assert!(s.conversation("acme-web", &hash("a")).unwrap().is_none());
    assert!(s.lines(a, 0, 10).unwrap().is_empty());
    assert!(s.draft(a, 1).unwrap().is_none());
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
    let (s, d) = open();
    let a = conv(&s, "a");
    s.append(a, Kind::Visitor, "marker-of-a-visitor", NOW)
        .unwrap();
    s.add_draft(a, "marker-of-a-title", "marker-of-a-body", NOW)
        .unwrap()
        .unwrap();
    assert!(holds(&on_disk(&d), "marker-of-a-visitor"));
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
    s.note_filed("acme-web", &hash, store::day(NOW)).unwrap();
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
        s.conversation("acme-web", &crate::hash("a"))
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
    let (s, _d) = open();
    let a = conv(&s, "a");
    let address = addr(&s, NOW);
    let day = store::day(NOW);
    s.append(a, Kind::Visitor, "marker-of-a-visitor", NOW)
        .unwrap();
    s.add_draft(a, "marker-of-a-title", "marker-of-a-body", NOW)
        .unwrap()
        .unwrap();
    s.add_tokens(a, "acme-web", day, 12).unwrap();
    s.note_filed("acme-web", &address, day).unwrap();
    s.note_refusal("acme-web", day, "busy").unwrap();
    s.note_refusal("acme-web", day, "busy").unwrap();
    s.note_refusal("acme-site", day, "closed").unwrap();
    let stats = s.stats(day).unwrap();
    let f = &stats["factories"]["acme-web"];
    assert_eq!(f["conversations"], 1);
    assert_eq!(f["messages"], 1);
    assert_eq!(f["tokens"], 12);
    assert_eq!(f["drafts"], 1);
    assert_eq!(f["filed"], 1);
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
fn a_turn_cut_after_its_card_gets_its_note() {
    let (s, _d) = open();
    let id = conv(&s, "x");
    s.append(id, Kind::Visitor, "a question", NOW).unwrap();
    s.add_draft(id, "a title", "a body", NOW).unwrap();
    assert_eq!(s.end_cut_turns(NOW + 1).unwrap(), 1);
    let lines = s.lines(id, 0, 10).unwrap();
    assert_eq!(lines[1].kind, Kind::Draft);
    assert_eq!(lines[2].kind, Kind::Note);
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
