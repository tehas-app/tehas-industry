use factory_api::Shaping;
use testing::TestDir;
use wizard::decide::Kind;
use wizard::store::{Offer, Stale, Store, Who};

const DAY: i64 = 86_400;

fn store() -> (TestDir, Store) {
    let dir = TestDir::new("wizard-store");
    let s = Store::open(&dir.join("wizard.db")).unwrap();
    (dir, s)
}

#[test]
fn bump_takes_only_the_version_seen() {
    let (_d, s) = store();
    let id = s.new_draft("acme", "Ann", Kind::Feature, 100).unwrap();
    assert_eq!(s.bump(id, 1), Ok(2));
    assert_eq!(s.bump(id, 1), Err(Stale::Changed));
    assert_eq!(s.bump(id, 2), Ok(3));
}

#[test]
fn a_draft_is_found_only_by_its_owner() {
    let (_d, s) = store();
    let id = s.new_draft("acme", "Ann", Kind::Bug, 100).unwrap();
    assert!(s.owned(id, "acme", "ann").unwrap().is_some());
    assert!(s.owned(id, "acme", "bob").unwrap().is_none());
    assert!(s.owned(id, "other", "ann").unwrap().is_none());
}

#[test]
fn supersede_keeps_the_lines_but_not_for_the_model() {
    let (_d, s) = store();
    let id = s.new_draft("acme", "ann", Kind::Feature, 100).unwrap();
    assert_eq!(s.say(id, "a panel", 101).unwrap(), 1);
    s.append(id, Who::Wizard, "Which panel?", 102).unwrap();
    assert_eq!(s.say(id, "the token panel", 103).unwrap(), 2);
    s.append(id, Who::Wizard, "What should change?", 104)
        .unwrap();
    assert_eq!(s.supersede(id, 2).unwrap().lines, 2);
    let all = s.lines(id, 0).unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(all.iter().filter(|l| l.superseded).count(), 2);
    let live = s.live(id).unwrap();
    assert_eq!(live.len(), 2);
    // The next answer takes the step that was changed.
    assert_eq!(s.say(id, "the activity panel", 105).unwrap(), 2);
}

#[test]
fn discard_all_takes_only_the_persons_unfiled_drafts() {
    let (_d, s) = store();
    let a = s.new_draft("acme", "ann", Kind::Feature, 100).unwrap();
    s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    let filed = s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    s.mark_filed(filed, 7, "https://github.com/acme/app/issues/7")
        .unwrap();
    let bob = s.new_draft("acme", "bob", Kind::Bug, 100).unwrap();
    assert_eq!(s.drafts("acme", "ann").unwrap().len(), 2);
    assert_eq!(s.discard_all("acme", "ann").unwrap(), 2);
    assert!(s.draft(a).unwrap().is_none());
    assert!(s.draft(filed).unwrap().is_some());
    assert!(s.draft(bob).unwrap().is_some());
}

#[test]
fn the_counts_follow_what_was_used() {
    let (_d, s) = store();
    let now = 100 * DAY;
    let id = s.new_draft("acme", "ann", Kind::Feature, now).unwrap();
    s.say(id, "one", now).unwrap();
    s.note_message("acme", "ann", now).unwrap();
    s.add_tokens(id, 500, now).unwrap();
    s.note_filed("acme", "ann", now).unwrap();
    let c = s.count("acme", "ann", Some(id), now).unwrap();
    assert_eq!(c.person_window, 1);
    assert_eq!(c.person_drafts, 1);
    assert_eq!(c.person_filed, 1);
    assert_eq!(c.factory_tokens, 500);
    assert_eq!(c.draft_messages, 1);
    assert_eq!(c.draft_tokens, 500);
    // Ten minutes on the window is empty, and the next day the day counts.
    let later = s.count("acme", "ann", Some(id), now + 601).unwrap();
    assert_eq!(later.person_window, 0);
    let tomorrow = s.count("acme", "ann", Some(id), now + DAY).unwrap();
    assert_eq!((tomorrow.person_filed, tomorrow.factory_tokens), (0, 0));
    // A discarded draft takes nothing of the day's counts with it.
    s.discard(id).unwrap();
    let after = s.count("acme", "ann", None, now).unwrap();
    assert_eq!((after.person_window, after.factory_tokens), (1, 500));
}

#[test]
fn a_note_does_not_keep_a_draft_from_expiring() {
    let (_d, s) = store();
    let id = s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    s.append(id, Who::Note, "That is a lot of messages.", 5000)
        .unwrap();
    assert_eq!(s.draft(id).unwrap().unwrap().touched, 100);
    s.append(id, Who::Wizard, "What went wrong?", 6000).unwrap();
    assert_eq!(s.draft(id).unwrap().unwrap().touched, 6000);
}

#[test]
fn a_ticket_set_moves_the_version_and_a_filed_one_stays() {
    let (_d, s) = store();
    let id = s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    assert_eq!(
        s.set_ticket(id, Kind::Bug, "Panel", "T", "B", &Shaping::default(), 101),
        Ok(true)
    );
    assert_eq!(s.version(id).unwrap(), Some(2));
    s.mark_filed(id, 4, "u").unwrap();
    assert_eq!(
        s.set_ticket(
            id,
            Kind::Bug,
            "Panel",
            "Other",
            "X",
            &Shaping::default(),
            102
        ),
        Ok(false)
    );
    let d = s.draft(id).unwrap().unwrap();
    assert_eq!((d.title.as_deref(), d.version), (Some("T"), 2));
}

#[test]
fn every_card_is_kept_as_a_ticket_version_until_the_draft_goes() {
    let (_d, s) = store();
    let id = s.new_draft("acme", "ann", Kind::Feature, 100).unwrap();
    let other = s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    assert_eq!(s.ticket_versions(id).unwrap(), vec![]);
    s.set_ticket(
        id,
        Kind::Feature,
        "Contacts",
        "Import",
        "B1",
        &Shaping::default(),
        101,
    )
    .unwrap();
    s.set_ticket(
        other,
        Kind::Bug,
        "Panel",
        "Else",
        "X",
        &Shaping::default(),
        101,
    )
    .unwrap();
    s.set_ticket(
        id,
        Kind::Feature,
        "Contacts",
        "Import a CSV",
        "B2",
        &Shaping::default(),
        102,
    )
    .unwrap();
    let got: Vec<(u32, i64, String, String)> = s
        .ticket_versions(id)
        .unwrap()
        .into_iter()
        .map(|v| (v.n, v.at, v.title, v.body))
        .collect();
    assert_eq!(
        got,
        [
            (1, 101, "Import".into(), "B1".into()),
            (2, 102, "Import a CSV".into(), "B2".into())
        ]
    );
    s.mark_filed(id, 7, "u").unwrap();
    assert!(
        !s.set_ticket(
            id,
            Kind::Feature,
            "Contacts",
            "Late",
            "B3",
            &Shaping::default(),
            103
        )
        .unwrap()
    );
    assert_eq!(s.ticket_versions(id).unwrap().len(), 2);
    assert_eq!(s.sweep(100 + 400 * DAY).unwrap(), 1);
    assert_eq!(s.ticket_versions(id).unwrap().len(), 2);
    assert_eq!(s.ticket_versions(other).unwrap(), vec![]);
}

fn shaped() -> Shaping {
    Shaping {
        section: "\n\n## From the plugin Spec interview".into(),
        skills: vec!["specs@0123:grill".into(), "specs@0123:spec".into()],
        labels: vec!["Spec interview".into()],
    }
}

#[test]
fn a_version_made_in_a_shaped_turn_names_its_skills() {
    let (_d, s) = store();
    let id = s.new_draft("acme", "ann", Kind::Feature, 100).unwrap();
    assert_eq!(s.shaped_with(id).unwrap(), Vec::<String>::new());
    s.set_ticket(
        id,
        Kind::Feature,
        "Contacts",
        "Import",
        "B1",
        &shaped(),
        101,
    )
    .unwrap();
    assert_eq!(s.shaped_with(id).unwrap(), ["Spec interview"]);
    s.set_ticket(
        id,
        Kind::Feature,
        "Contacts",
        "Import",
        "B2",
        &Shaping::default(),
        102,
    )
    .unwrap();
    let v = s.ticket_versions(id).unwrap();
    assert_eq!(v[0].shaped, ["specs@0123:grill", "specs@0123:spec"]);
    assert_eq!(v[0].shaped_with, ["Spec interview"]);
    assert_eq!(v[1].shaped, Vec::<String>::new());
    // The card names what shaped the latest version only.
    assert_eq!(s.shaped_with(id).unwrap(), Vec::<String>::new());
}

#[test]
fn a_store_from_before_shaped_versions_gains_the_columns() {
    let (d, _s) = store();
    let path = d.path().join("old-versions.db");
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE ticket_versions (
                draft INTEGER NOT NULL, n INTEGER NOT NULL, at INTEGER NOT NULL,
                kind TEXT NOT NULL, part TEXT NOT NULL, title TEXT NOT NULL,
                body TEXT NOT NULL, PRIMARY KEY (draft, n)) WITHOUT ROWID;
             INSERT INTO ticket_versions VALUES (1, 1, 100, 'bug', 'P', 'Old', 'B');",
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    let id = s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    assert_eq!(id, 1);
    assert_eq!(
        s.ticket_versions(id).unwrap()[0].shaped,
        Vec::<String>::new()
    );
    s.set_ticket(id, Kind::Bug, "P", "New", "B", &shaped(), 101)
        .unwrap();
    let v = s.ticket_versions(id).unwrap();
    assert_eq!(
        (v[1].n, v[1].shaped_with.clone()),
        (2, vec!["Spec interview".to_owned()])
    );
}

#[test]
fn a_store_made_again_gives_the_same_id_another_key() {
    let (d, s) = store();
    let first = s.new_draft("acme", "ann", Kind::Feature, 100).unwrap();
    let k1 = s.filing_key(first).unwrap();
    // The key stays the draft's own across opens.
    drop(s);
    let s = Store::open(&d.path().join("wizard.db")).unwrap();
    assert_eq!(s.filing_key(first).unwrap(), k1);
    drop(s);
    for f in ["wizard.db", "wizard.db-wal", "wizard.db-shm"] {
        let _ = std::fs::remove_file(d.path().join(f));
    }
    let s = Store::open(&d.path().join("wizard.db")).unwrap();
    let again = s.new_draft("acme", "ann", Kind::Feature, 100).unwrap();
    assert_eq!(again, first);
    let k2 = s.filing_key(again).unwrap();
    assert!(k1.starts_with(&format!("w{first}-")), "{k1}");
    assert_ne!(k1, k2);
}

#[test]
fn a_store_from_before_tokens_gains_them() {
    let (d, _s) = store();
    let path = d.path().join("old.db");
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE drafts (
                id INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
                login TEXT NOT NULL, kind TEXT NOT NULL, part TEXT, title TEXT, body TEXT,
                touched INTEGER NOT NULL, kept INTEGER NOT NULL DEFAULT 0,
                filed_number INTEGER, filed_url TEXT, version INTEGER NOT NULL DEFAULT 1,
                tokens INTEGER NOT NULL DEFAULT 0, searched INTEGER NOT NULL DEFAULT 0);
             INSERT INTO drafts (factory, login, kind, touched) VALUES ('acme', 'ann', 'bug', 1);",
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    let k = s.filing_key(1).unwrap();
    drop(s);
    // Opened again, nothing changes.
    let s = Store::open(&path).unwrap();
    assert_eq!(s.filing_key(1).unwrap(), k);
}

#[test]
fn a_store_from_before_shaped_drafts_gains_the_column() {
    let (d, _s) = store();
    let path = d.path().join("old-drafts.db");
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE drafts (
                id INTEGER PRIMARY KEY AUTOINCREMENT, factory TEXT NOT NULL,
                login TEXT NOT NULL, kind TEXT NOT NULL, part TEXT, title TEXT, body TEXT,
                touched INTEGER NOT NULL, kept INTEGER NOT NULL DEFAULT 0,
                filed_number INTEGER, filed_url TEXT, version INTEGER NOT NULL DEFAULT 1,
                tokens INTEGER NOT NULL DEFAULT 0, searched INTEGER NOT NULL DEFAULT 0,
                token TEXT);
             INSERT INTO drafts (factory, login, kind, touched) VALUES ('acme', 'ann', 'bug', 1);",
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    assert_eq!(s.draft_shaped_with(1).unwrap(), Vec::<String>::new());
    s.shape_draft(1, &["Spec interview".to_owned()]).unwrap();
    s.shape_draft(1, &["Spec interview".to_owned(), "Docs".to_owned()])
        .unwrap();
    drop(s);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.draft_shaped_with(1).unwrap(), ["Spec interview", "Docs"]);
}

#[test]
fn a_store_from_before_issues_on_lines_gains_them() {
    let (d, _s) = store();
    let path = d.path().join("old-lines.db");
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE lines (
                draft INTEGER NOT NULL, seq INTEGER NOT NULL, at INTEGER NOT NULL,
                who TEXT NOT NULL, text TEXT NOT NULL, step INTEGER NOT NULL,
                superseded INTEGER NOT NULL DEFAULT 0, choices TEXT,
                PRIMARY KEY (draft, seq)) WITHOUT ROWID;",
        )
        .unwrap();
    }
    let s = Store::open(&path).unwrap();
    let id = s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    s.say(id, "the chat jumps", 101).unwrap();
    let offer = Offer {
        choices: vec!["Yes, that chat".to_owned()],
        issue: Some(12),
    };
    s.append_with(id, Who::Wizard, "Issue 12 is the same.", Some(&offer), 102)
        .unwrap();
    drop(s);
    // Opened again, the line keeps both.
    let s = Store::open(&path).unwrap();
    let line = s.lines(id, 0).unwrap().pop().unwrap();
    assert_eq!(line.choices, Some(offer.choices));
    assert_eq!(line.issue, Some(12));
}

#[test]
fn walking_back_past_the_card_clears_the_ticket() {
    let (_d, s) = store();
    let id = s.new_draft("acme", "ann", Kind::Feature, 100).unwrap();
    s.say(id, "a panel", 101).unwrap();
    s.say(id, "the token panel", 102).unwrap();
    s.set_ticket(
        id,
        Kind::Feature,
        "Token use",
        "T",
        "B",
        &Shaping::default(),
        103,
    )
    .unwrap();
    let v = s.version(id).unwrap().unwrap();
    s.say(id, "and per day", 104).unwrap();
    // After the card: the ticket stands.
    let w = s.supersede(id, 3).unwrap();
    assert!(!w.card_cleared);
    assert_eq!(w.version, v);
    assert_eq!(s.draft(id).unwrap().unwrap().title.as_deref(), Some("T"));
    // At the card's step: it goes, and the version moves on.
    let w = s.supersede(id, 2).unwrap();
    assert!(w.card_cleared);
    assert_eq!(w.version, v + 1);
    let d = s.draft(id).unwrap().unwrap();
    assert_eq!((d.title, d.body, d.part), (None, None, None));
    // A filed draft keeps its text.
    let filed = s.new_draft("acme", "ann", Kind::Bug, 100).unwrap();
    s.say(filed, "x", 101).unwrap();
    s.set_ticket(filed, Kind::Bug, "P", "T", "B", &Shaping::default(), 102)
        .unwrap();
    s.mark_filed(filed, 3, "u").unwrap();
    assert!(!s.supersede(filed, 1).unwrap().card_cleared);
    assert_eq!(s.draft(filed).unwrap().unwrap().title.as_deref(), Some("T"));
}

// --- What industry 1.0.0 left on disk ----------------------------------------

/// A store made from `sql`, a dump of what industry v1.0.0 left on disk,
/// opened as 2.0 opens it.
fn left_by_1_0_0(sql: &str) -> (TestDir, Store) {
    let dir = TestDir::new("wizard-store");
    let path = dir.join("wizard.db");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(sql)
        .unwrap();
    let s = Store::open(&path).unwrap();
    (dir, s)
}

/// What a store takes that only one of 1.0 can: an offer under a line, a
/// ticket version that says what shaped it, and a draft that does.
fn takes_what_1_0_added(s: &Store, id: i64) {
    let offer = Offer {
        choices: vec!["Go there".to_owned()],
        issue: Some(31),
    };
    s.append_with(id, Who::Wizard, "Issue 31 is close.", Some(&offer), 200)
        .unwrap();
    let line = s.lines(id, 0).unwrap().pop().unwrap();
    assert_eq!((line.choices, line.issue), (Some(offer.choices), Some(31)));
    s.set_ticket(id, Kind::Bug, "P", "Newer", "B", &shaped(), 201)
        .unwrap();
    let last = s.ticket_versions(id).unwrap().pop().unwrap();
    assert_eq!(last.shaped, ["specs@0123:grill", "specs@0123:spec"]);
    assert_eq!(last.shaped_with, ["Spec interview"]);
    s.shape_draft(id, &["Docs".to_owned()]).unwrap();
    assert_eq!(s.draft_shaped_with(id).unwrap(), ["Docs"]);
}

/// Industry 2.0 updates from 1.0.x: a store v1.0.0 made
/// opens under 2.0 as it is and keeps what it held.
#[test]
fn a_store_as_1_0_0_made_it_opens_and_keeps_its_drafts() {
    let (_d, s) = left_by_1_0_0(include_str!("../fixtures/store-1.0.0-new.sql"));
    assert!(s.owned(1, "acme", "ann").unwrap().is_some());
    assert_eq!(
        s.filing_key(1).unwrap(),
        "w1-e3e943272f5730045daa739d89fc76c5",
        "the token v1.0.0 gave it"
    );
    let lines = s.lines(1, 0).unwrap();
    assert_eq!(lines[0].text, "the chat jumps");
    assert_eq!(
        (lines[1].choices.clone(), lines[1].issue),
        (Some(vec!["Yes, that chat".to_owned()]), Some(12))
    );
    let v = s.ticket_versions(1).unwrap();
    assert_eq!(v[0].shaped, ["specs@0123:grill", "specs@0123:spec"]);
    assert_eq!(s.shaped_with(1).unwrap(), ["Spec interview"]);
    takes_what_1_0_added(&s, 1);
}

/// And the oldest store, which v1.0.0 added the columns to when it opened
/// it: its draft has the token v1.0.0 gave it, so its filing key is there
/// with no backfill, and its rows read as ones nothing shaped.
#[test]
fn a_store_1_0_0_brought_up_to_date_opens_and_keeps_its_drafts() {
    let (_d, s) = left_by_1_0_0(include_str!("../fixtures/store-1.0.0-grown.sql"));
    assert!(s.owned(1, "acme", "ann").unwrap().is_some());
    let key = s.filing_key(1).unwrap();
    assert_eq!(
        key, "w1-60f0ce410771ba71f6024742788c502d",
        "the token v1.0.0's backfill gave it, left alone"
    );
    let lines = s.lines(1, 0).unwrap();
    assert_eq!(
        (
            lines[0].text.as_str(),
            lines[0].choices.clone(),
            lines[0].issue
        ),
        ("the chat jumps", None, None)
    );
    let v = s.ticket_versions(1).unwrap();
    assert_eq!((v[0].title.as_str(), v[0].shaped.len()), ("Old", 0));
    assert_eq!(s.draft_shaped_with(1).unwrap(), Vec::<String>::new());
    takes_what_1_0_added(&s, 1);
    assert_eq!(
        s.filing_key(1).unwrap(),
        key,
        "the key stays the draft's own"
    );
}
