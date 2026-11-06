use wizard::decide::Kind;
use wizard::store::{Stale, Store, Who};

const DAY: i64 = 86_400;

struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn store() -> (Dir, Store) {
    let dir = std::env::temp_dir().join(format!(
        "wizard-store-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let s = Store::open(&dir.join("wizard.db")).unwrap();
    (Dir(dir), s)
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
    assert_eq!(s.supersede(id, 2).unwrap(), 2);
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
        s.set_ticket(id, Kind::Bug, "Panel", "T", "B", 101),
        Ok(true)
    );
    assert_eq!(s.version(id).unwrap(), Some(2));
    s.mark_filed(id, 4, "u").unwrap();
    assert_eq!(
        s.set_ticket(id, Kind::Bug, "Panel", "Other", "X", 102),
        Ok(false)
    );
    let d = s.draft(id).unwrap().unwrap();
    assert_eq!((d.title.as_deref(), d.version), (Some("T"), 2));
}
