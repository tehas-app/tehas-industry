//! Whose the rows of a press are: a cut press, a comment's key, a filed
//! draft and a said line are an account's, by its number, whatever its login
//! is. A row that names the login alone is read beside them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use rusqlite::{Connection, params};
use testing::TestDir;
use workshop_auth::Person;
use workshop_sessions::{Kind, Line};
use workshop_sync::ticket_chat::{Cut, PENDING_STALE};
use workshop_sync::{CommentKey, Filed, SAID_KEPT, SAID_KEYS_MAX, Store, Whose};

const T: i64 = 1_793_876_400;
const F: &str = "alpha";
const URL: &str = "https://code.example/7#1";

const fn of<'a>(login: &'a str, account: &'a str) -> Whose<'a> {
    Whose { login, account }
}

/// The account 11, and another that has the same login.
const ANN: Whose<'_> = of("ann", "11");
const OTHER: Whose<'_> = of("ann", "22");

fn cut_of(words: &str, at: i64) -> Cut {
    let action = queue::ticket::Action::Log { text: words.into() };
    let step = tehas_ports::Step {
        note: Some(words.into()),
        ..Default::default()
    };
    Cut::of(&action, &step, &[], None, at)
}

fn line(at: i64) -> Line {
    Line {
        kind: Kind::Admin,
        text: "hello".into(),
        links: Vec::new(),
        at,
        from: Some("ann".into()),
    }
}

fn issue(number: u64) -> Filed {
    Filed::Issue {
        number,
        url: format!("https://code.example/{number}"),
    }
}

fn begun(at: i64) -> Filed {
    Filed::Pending { at: Some(at) }
}

/// A store and a connection beside it that reads and writes rows as they lie.
struct Kept {
    store: Store,
    raw: Connection,
    path: PathBuf,
    _dir: TestDir,
}

fn kept() -> Kept {
    let dir = TestDir::new("store-whose");
    let path = dir.join("chat.db");
    let store = Store::open(&path).unwrap();
    let raw = raw(&path);
    Kept {
        store,
        raw,
        path,
        _dir: dir,
    }
}

fn raw(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.busy_timeout(std::time::Duration::from_secs(30)).unwrap();
    db
}

fn put_cut(db: &Connection, login: &str, cut: &Cut) {
    let text = serde_json::to_string(cut).unwrap();
    db.execute(
        "INSERT INTO cut_presses (factory, issue, login, cut) VALUES ('alpha', 7, ?1, ?2)",
        [login, &text],
    )
    .unwrap();
}

/// A store an earlier industry left with a refine that waits and one GitHub
/// took part of opens, and neither is there any more. Every other press that
/// waits or was cut short stays, and so does a row that does not read.
#[test]
fn a_refine_left_waiting_is_gone_once_the_store_opens() {
    let k = kept();
    let cut = serde_json::to_value(cut_of("one", T)).unwrap();
    let mut refine = cut.clone();
    refine["action"] = serde_json::json!({"kind": "refine"});
    for (issue, kind) in [(7, "refine"), (8, "plan")] {
        k.raw
            .execute(
                "INSERT INTO pending (factory, issue, kind, choice, by, at)
                 VALUES ('alpha', ?1, ?2, NULL, 'ann', ?3)",
                params![issue, kind, T],
            )
            .unwrap();
    }
    for (login, text) in [
        ("ann", refine.to_string()),
        ("bob", cut.to_string()),
        ("eve", "no json".to_owned()),
    ] {
        k.raw
            .execute(
                "INSERT INTO cut_presses (factory, issue, login, cut) VALUES ('alpha', 7, ?1, ?2)",
                [login, &text],
            )
            .unwrap();
    }
    let store = Store::open(&k.path).unwrap();
    assert_eq!(store.pending(F, 7).unwrap(), None);
    let kinds = k.rows("SELECT issue || ' ' || kind FROM pending");
    assert_eq!(kinds, ["8 plan"]);
    let left = k.rows("SELECT login FROM cut_presses ORDER BY 1");
    assert_eq!(left, ["bob", "eve"]);
    // The next press waits as any does.
    let plan = queue::ticket::Action::Plan;
    let next = workshop_sync::ticket_chat::pending_of(&plan, "ann", T).unwrap();
    store.set_pending(F, 7, &next).unwrap();
    assert_eq!(store.pending(F, 7).unwrap(), Some(next));
}

fn put_key(db: &Connection, login: &str, url: Option<&str>, at: i64) {
    db.execute(
        "INSERT INTO comment_keys (factory, issue, login, key, url, at)
         VALUES ('alpha', 7, ?1, 'k', ?2, ?3)",
        params![login, url, at],
    )
    .unwrap();
}

fn put_draft(db: &Connection, whose: &str, row: &Filed) {
    db.execute(
        "INSERT INTO kv (factory, key, value) VALUES ('alpha', ?1, ?2)",
        [
            format!("wizard-draft:{whose}:d"),
            serde_json::to_string(row).unwrap(),
        ],
    )
    .unwrap();
}

fn put_said(db: &Connection, login: &str, at: i64) {
    db.execute(
        "INSERT INTO lines (factory, line) VALUES ('alpha', '{}')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO said_keys (seq, factory, login, key, at)
         VALUES (last_insert_rowid(), 'alpha', ?1, 'k', ?2)",
        params![login, at],
    )
    .unwrap();
}

impl Kept {
    /// Every row of one kind: whose it is, and what it says.
    fn rows(&self, sql: &str) -> Vec<String> {
        let mut q = self.raw.prepare(sql).unwrap();
        let rows = q.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }

    fn cuts(&self) -> Vec<String> {
        self.rows(
            "SELECT issue || ' ' || login || ' ' || CASE WHEN json_valid(cut)
                 THEN json_extract(cut, '$.note') || ' ' || (json_extract(cut, '$.at') - 1793876400)
                 ELSE cut END
             FROM cut_presses ORDER BY 1",
        )
    }

    fn keys(&self) -> Vec<String> {
        self.rows(
            "SELECT key || ' ' || login || ' ' || COALESCE(url, 'waits ' || (at - 1793876400))
             FROM comment_keys ORDER BY 1",
        )
    }

    fn drafts(&self) -> Vec<String> {
        self.rows(
            "SELECT substr(key, 14) || ' ' || COALESCE(json_extract(value, '$.number'),
                 'waits ' || (json_extract(value, '$.at') - 1793876400))
             FROM kv WHERE key GLOB 'wizard-draft:*' ORDER BY 1",
        )
    }

    fn said(&self) -> Vec<String> {
        self.rows("SELECT key || ' ' || login FROM said_keys ORDER BY 1")
    }

    fn all(&self) -> [Vec<String>; 4] {
        [self.cuts(), self.keys(), self.drafts(), self.said()]
    }

    fn cut(&self, who: Whose<'_>) -> Option<Cut> {
        self.store.cut(F, 7, who).unwrap()
    }

    fn claim(&self, who: Whose<'_>, now: i64) -> CommentKey {
        self.store.claim(F, 7, who, "k", now, false).unwrap()
    }

    fn peek(&self, who: Whose<'_>, now: i64) -> CommentKey {
        self.store.claim(F, 7, who, "k", now, true).unwrap()
    }

    fn say(&self, who: Whose<'_>, key: &str, at: i64) -> bool {
        let seq = self.store.append_once(F, &line(at), who, key, at).unwrap();
        seq.is_some()
    }
}

/// Each row names its person by the text shares are counted by, and by the
/// empty text where nobody signs in. A number and a login of the same digits
/// are two people, and a row of a login without a number is no account's.
#[test]
fn a_row_names_the_text_its_person_is_counted_by() {
    for (login, account, text) in [
        ("ann", "11", "account 11"),
        ("Ann", "", "login ann"),
        ("7", "", "login 7"),
        ("bob", "7", "account 7"),
        ("", "", ""),
    ] {
        if !login.is_empty() {
            let token = "made-up".to_owned();
            let person = Person::signed_in(login.into(), account.into(), token, i64::MAX);
            assert_eq!(person.counted_as(), text);
        }
        let (k, who) = (kept(), of(login, account));
        k.store.set_cut(F, 7, who, &cut_of("one", T), T).unwrap();
        k.claim(who, T);
        k.store.set_filed(F, who, "d", &begun(T)).unwrap();
        k.say(who, "k", T);
        assert_eq!(
            k.all(),
            [
                vec![format!("7 {text} one 0")],
                vec![format!("k {text} waits 0")],
                vec![format!("{text}:d waits 0")],
                vec![format!("k {text}")],
            ]
        );
    }
    for (first, second) in [
        (of("7", ""), of("bob", "7")),
        (of("bob", "7"), of("7", "")),
        (of("ann", ""), ANN),
        (ANN, of("ann", "")),
    ] {
        let k = kept();
        finds_nothing_of(&k, first, second);
    }
}

/// `second` finds none of the rows that `first` writes.
fn finds_nothing_of(k: &Kept, first: Whose<'_>, second: Whose<'_>) {
    k.store.set_cut(F, 7, first, &cut_of("one", T), T).unwrap();
    k.claim(first, T);
    k.store.record(F, 7, first, "k", URL).unwrap();
    k.store.set_filed(F, first, "d", &issue(42)).unwrap();
    assert!(k.say(first, "k", T));
    assert_eq!(k.cut(second), None, "{first:?} {second:?}: a cut");
    assert_eq!(k.peek(second, T), CommentKey::Claimed, "{second:?}: a key");
    assert_eq!(k.claim(second, T), CommentKey::Claimed, "{second:?}: a key");
    let draft = k.store.filed(F, second, "d").unwrap();
    assert_eq!(draft, None, "{first:?} {second:?}: a draft");
    assert!(!k.store.was_said(F, second, "k").unwrap(), "{second:?}");
    assert!(k.say(second, "k", T), "{first:?} {second:?}: a line");
}

/// Two accounts that have one login press each for itself: neither finds,
/// replaces, takes, frees or clears a row of the other.
#[test]
fn two_accounts_of_one_login_have_rows_of_their_own() {
    let k = kept();
    finds_nothing_of(&k, ANN, OTHER);
    let cut = cut_of("one", T);
    k.store
        .set_cut(F, 7, OTHER, &cut_of("two", T + 1), T + 1)
        .unwrap();
    k.store.set_filed(F, OTHER, "d", &begun(T + 1)).unwrap();
    assert_eq!(k.cut(ANN), Some(cut.clone()), "it stays as it was");
    assert!(!k.store.take_cut(F, 7, OTHER, T).unwrap());
    k.store
        .clear_stale_cuts(F, 7, OTHER, T + PENDING_STALE)
        .unwrap();
    k.store.clear_cut(F, 7, OTHER).unwrap();
    k.store.release(F, 7, OTHER, "k").unwrap();
    k.store.forget_filed(F, OTHER, "d").unwrap();
    assert_eq!(k.cut(ANN), Some(cut));
    assert_eq!(k.peek(ANN, T), CommentKey::Posted(URL.into()));
    assert_eq!(k.store.filed(F, ANN, "d").unwrap(), Some(issue(42)));
    assert!(!k.say(ANN, "k", T), "the line is in the chat");
}

/// A person whose login changed finds what they pressed under the login
/// before it.
#[test]
fn an_account_finds_its_rows_under_another_login() {
    let (k, renamed) = (kept(), of("ann-new", "11"));
    let cut = cut_of("one", T);
    k.store.set_cut(F, 7, ANN, &cut, T).unwrap();
    k.claim(ANN, T);
    k.store.set_filed(F, ANN, "d", &begun(T)).unwrap();
    assert!(k.say(ANN, "k", T));
    assert_eq!(k.cut(renamed), Some(cut));
    assert_eq!(k.claim(renamed, T + 1), CommentKey::Pending);
    let draft = k.store.filed(F, renamed, "d").unwrap();
    assert_eq!(draft, Some(begun(T)));
    assert!(k.store.was_said(F, renamed, "k").unwrap());
    assert!(!k.say(renamed, "k", T + 1), "the line is said once");
    assert!(k.store.take_cut(F, 7, renamed, T).unwrap());
}

/// The lines of one account count for its own keys alone.
#[test]
fn the_newest_keys_are_counted_for_each_account() {
    let k = kept();
    put_said(&k.raw, "ann", T);
    assert!(k.say(OTHER, "theirs", T));
    for n in 0..=SAID_KEYS_MAX {
        assert!(k.say(ANN, &format!("n{n}"), T));
    }
    assert!(!k.store.was_said(F, ANN, "n0").unwrap());
    assert!(k.store.was_said(F, ANN, "n1").unwrap());
    assert!(k.store.was_said(F, OTHER, "theirs").unwrap());
    assert!(k.store.was_said(F, ANN, "k").unwrap());
}

/// A row that waits under the login alone is found by the press that names
/// it, is that account's from then on, with the time it had, and answers no
/// other account of the login.
#[test]
fn a_waiting_row_of_a_login_goes_to_the_account_that_presses() {
    let k = kept();
    let cut = cut_of("one", T);
    put_cut(&k.raw, "ann", &cut);
    put_key(&k.raw, "ann", None, T);
    put_draft(&k.raw, "ann", &begun(T));
    let later = T + 60;
    assert_eq!(k.cut(ANN), Some(cut));
    assert_eq!(k.claim(ANN, later), CommentKey::Pending);
    assert_eq!(k.store.filed(F, ANN, "d").unwrap(), Some(begun(T)));
    k.store
        .set_cut(F, 7, ANN, &cut_of("one", T), later)
        .unwrap();
    k.store.set_filed(F, ANN, "d", &begun(later)).unwrap();
    assert_eq!(k.cuts(), ["7 account 11 one 0"]);
    assert_eq!(k.keys(), ["k account 11 waits 0"]);
    assert_eq!(k.drafts(), ["account 11:d waits 60"]);
    assert_eq!(k.cut(OTHER), None);
    assert_eq!(k.claim(OTHER, later), CommentKey::Claimed);
    assert_eq!(k.store.filed(F, OTHER, "d").unwrap(), None);
}

/// A key that waits under the login alone is free once its time is over,
/// and then held from the press that claims it, once.
#[test]
fn an_aged_key_of_a_login_is_claimed_once() {
    let k = kept();
    put_key(&k.raw, "ann", None, T);
    let late = T + PENDING_STALE;
    assert_eq!(k.claim(ANN, late), CommentKey::Claimed);
    assert_eq!(k.claim(ANN, late), CommentKey::Pending);
    assert_eq!(k.keys(), [format!("k account 11 waits {PENDING_STALE}")]);
}

/// A press moves the rows it names and no other one of the login.
#[test]
fn a_press_leaves_the_rows_it_does_not_name() {
    let k = kept();
    put_cut(&k.raw, "ann", &cut_of("one", T));
    put_key(&k.raw, "ann", None, T);
    put_draft(&k.raw, "ann", &begun(T));
    put_said(&k.raw, "ann", T);
    let there = k.all();
    k.store.set_cut(F, 8, ANN, &cut_of("two", T), T).unwrap();
    assert!(k.store.take_cut(F, 8, ANN, T).unwrap());
    k.store.clear_cut(F, 8, ANN).unwrap();
    k.store
        .set_cut("beta", 7, ANN, &cut_of("two", T), T)
        .unwrap();
    k.store.clear_cut("beta", 7, ANN).unwrap();
    for (factory, issue, key) in [(F, 7, "other"), (F, 8, "k"), ("beta", 7, "k")] {
        let claimed = k.store.claim(factory, issue, ANN, key, T, false);
        assert_eq!(claimed.unwrap(), CommentKey::Claimed);
        k.store.release(factory, issue, ANN, key).unwrap();
    }
    for (factory, draft) in [(F, "other"), ("beta", "d")] {
        k.store.set_filed(factory, ANN, draft, &begun(T)).unwrap();
        k.store.forget_filed(factory, ANN, draft).unwrap();
    }
    assert_eq!(k.all(), there);
}

/// Keeping a cut drops every one that is too old to finish, whoever's it is
/// and on whatever ticket, and one that does not read. A younger one stays.
#[test]
fn no_cut_is_kept_past_its_time() {
    let k = kept();
    let now = T + PENDING_STALE;
    put_cut(&k.raw, "bob", &cut_of("bob's", T));
    put_cut(&k.raw, "account 33", &cut_of("33's", T));
    put_cut(&k.raw, "eve", &cut_of("eve's", T + 1));
    k.raw
        .execute(
            "INSERT INTO cut_presses VALUES ('beta', 9, 'tom', 'no json')",
            [],
        )
        .unwrap();
    let own = cut_of("one", now);
    k.store.set_cut(F, 7, ANN, &own, now).unwrap();
    let left = [
        format!("7 account 11 one {PENDING_STALE}"),
        "7 eve eve's 1".to_owned(),
    ];
    assert_eq!(k.cuts(), left);
    // One that is put back after its time is not kept either.
    k.store.set_cut(F, 7, ANN, &cut_of("one", T), now).unwrap();
    assert_eq!(k.cuts(), ["7 eve eve's 1"]);
}

/// A cut that does not read is none, and does not keep a press from taking
/// the one that does.
#[test]
fn a_cut_that_does_not_read_stops_no_press() {
    let k = kept();
    let insert = "INSERT INTO cut_presses VALUES ('alpha', 7, 'ann', 'no json')";
    k.raw.execute(insert, []).unwrap();
    assert_eq!(k.cut(ANN), None);
    put_cut(&k.raw, "account 11", &cut_of("one", T));
    assert_eq!(k.cut(ANN), Some(cut_of("one", T)));
    assert!(k.store.take_cut(F, 7, ANN, T).unwrap());
    k.store.clear_cut(F, 7, ANN).unwrap();
    assert_eq!(k.cuts(), [""; 0]);
}

/// The tables as industry 2.2.3 makes them.
const MADE_BY_2_2_3: &str = "
CREATE TABLE lines (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    factory TEXT NOT NULL,
    line TEXT NOT NULL
);
CREATE TABLE kv (
    factory TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    PRIMARY KEY (factory, key)
);
CREATE TABLE cut_presses (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    login TEXT NOT NULL,
    cut TEXT NOT NULL,
    PRIMARY KEY (factory, issue, login)
);
CREATE TABLE comment_keys (
    factory TEXT NOT NULL,
    issue INTEGER NOT NULL,
    login TEXT NOT NULL,
    key TEXT NOT NULL,
    url TEXT,
    at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (factory, issue, login, key)
);";

/// The statements of 2.2.3 on those tables, for ticket 7 of alpha.
struct By223<'a>(&'a Connection);

impl By223<'_> {
    fn text(&self, sql: &str, args: impl rusqlite::Params) -> Option<String> {
        use rusqlite::OptionalExtension;
        let row = self.0.query_row(sql, args, |r| r.get(0));
        row.optional().unwrap().flatten()
    }

    fn cut(&self, login: &str) -> Option<Cut> {
        let text = self.text(
            "SELECT cut FROM cut_presses WHERE factory = ?1 AND issue = ?2 AND login = ?3",
            params![F, 7, login],
        );
        text.and_then(|t| serde_json::from_str(&t).ok())
    }

    fn set_cut(&self, login: &str, cut: &Cut) {
        self.0
            .execute(
                "INSERT INTO cut_presses (factory, issue, login, cut) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (factory, issue, login) DO UPDATE SET cut = excluded.cut",
                params![F, 7, login, serde_json::to_string(cut).unwrap()],
            )
            .unwrap();
    }

    /// Whether the claim made the row.
    fn claim(&self, login: &str, key: &str, now: i64) -> bool {
        self.0
            .execute(
                "INSERT INTO comment_keys (factory, issue, login, key, url, at)
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5)
                 ON CONFLICT (factory, issue, login, key) DO NOTHING",
                params![F, 7, login, key, now],
            )
            .unwrap()
            == 1
    }

    fn record(&self, login: &str, key: &str, url: &str) {
        self.0
            .execute(
                "UPDATE comment_keys SET url = ?5
                 WHERE factory = ?1 AND issue = ?2 AND login = ?3 AND key = ?4",
                params![F, 7, login, key, url],
            )
            .unwrap();
    }

    fn url(&self, login: &str, key: &str) -> Option<String> {
        self.text(
            "SELECT url FROM comment_keys
             WHERE factory = ?1 AND issue = ?2 AND login = ?3 AND key = ?4",
            params![F, 7, login, key],
        )
    }

    fn filed(&self, login: &str, draft: &str) -> Option<Filed> {
        let text = self.text(
            "SELECT value FROM kv WHERE factory = ?1 AND key = ?2",
            params![F, format!("wizard-draft:{login}:{draft}")],
        );
        text.map(|t| serde_json::from_str(&t).unwrap())
    }

    fn set_filed(&self, login: &str, draft: &str, row: &Filed) {
        self.0
            .execute(
                "INSERT INTO kv (factory, key, value) VALUES (?1, ?2, ?3)
                 ON CONFLICT (factory, key) DO UPDATE SET value = excluded.value",
                params![
                    F,
                    format!("wizard-draft:{login}:{draft}"),
                    serde_json::to_string(row).unwrap()
                ],
            )
            .unwrap();
    }
}

/// A store that 2.2.3 made opens, and its rows are read and pressed on. The
/// statements of 2.2.3 work on it afterwards and find each comment that was
/// posted and each issue that was filed by them, also once a press was
/// repeated here, and what they write then is read here again.
#[test]
fn a_store_of_2_2_3_serves_both() {
    let dir = TestDir::new("store-whose");
    let path = dir.join("chat.db");
    let db = raw(&path);
    db.execute_batch(MADE_BY_2_2_3).unwrap();
    let before = By223(&db);
    before.set_cut("ann", &cut_of("one", T));
    assert!(before.claim("ann", "posted", T) && before.claim("ann", "waits", T));
    before.record("ann", "posted", URL);
    before.set_filed("ann", "filed", &issue(42));
    before.set_filed("ann", "waits", &begun(T));

    let store = Store::open(&path).unwrap();
    let claim = |key, now| store.claim(F, 7, ANN, key, now, false).unwrap();
    assert_eq!(store.cut(F, 7, ANN).unwrap(), Some(cut_of("one", T)));
    assert!(store.take_cut(F, 7, ANN, T).unwrap());
    assert_eq!(claim("posted", T + 1), CommentKey::Posted(URL.into()));
    assert_eq!(claim("waits", T + 1), CommentKey::Pending);
    store
        .record(F, 7, ANN, "waits", "https://code.example/7#2")
        .unwrap();
    assert_eq!(store.filed(F, ANN, "filed").unwrap(), Some(issue(42)));
    store.forget_filed(F, ANN, "filed").unwrap();
    assert_eq!(store.filed(F, ANN, "waits").unwrap(), Some(begun(T)));
    store.set_filed(F, ANN, "waits", &issue(43)).unwrap();
    let line_seq = store.append_once(F, &line(T), ANN, "k", T).unwrap();
    assert!(line_seq.is_some());
    drop(store);

    assert_eq!(before.cut("ann"), None, "a finished press leaves none");
    assert_eq!(before.url("ann", "posted").as_deref(), Some(URL));
    assert!(!before.claim("ann", "posted", T + 2), "the key is there");
    assert_eq!(before.filed("ann", "filed"), Some(issue(42)));
    before.set_cut("ann", &cut_of("two", T + 2));
    assert!(before.claim("ann", "new", T + 2));
    before.record("ann", "new", "https://code.example/7#3");
    before.set_filed("ann", "new", &issue(44));

    let store = Store::open(&path).unwrap();
    let peek = |key| store.claim(F, 7, ANN, key, T + 3, true).unwrap();
    assert_eq!(store.cut(F, 7, ANN).unwrap(), Some(cut_of("two", T + 2)));
    for (key, url) in [("posted", 1), ("waits", 2), ("new", 3)] {
        let url = format!("https://code.example/7#{url}");
        assert_eq!(peek(key), CommentKey::Posted(url), "{key}");
    }
    for (draft, number) in [("filed", 42), ("waits", 43), ("new", 44)] {
        let row = store.filed(F, ANN, draft).unwrap();
        assert_eq!(row, Some(issue(number)), "{draft}");
    }
    assert_eq!(store.filed_numbers(F).unwrap(), [42, 43, 44].into());
}

/// A repeat of what is done answers by the row of the login alone, and
/// leaves it where and as it is.
#[test]
fn a_row_that_ends_a_press_stays_where_it_is() {
    let k = kept();
    put_key(&k.raw, "ann", Some(URL), 0);
    put_draft(&k.raw, "ann", &issue(42));
    put_said(&k.raw, "ann", T);
    let there = k.all();
    let late = T + SAID_KEPT - 1;
    assert_eq!(k.claim(ANN, late), CommentKey::Posted(URL.into()));
    k.store.release(F, 7, ANN, "k").unwrap();
    assert_eq!(k.store.filed(F, ANN, "d").unwrap(), Some(issue(42)));
    k.store.forget_filed(F, ANN, "d").unwrap();
    assert!(!k.say(ANN, "k", late), "the line is in the chat");
    assert_eq!(k.all(), there);
    let lines = k.rows("SELECT CAST(count(*) AS TEXT) FROM lines");
    assert_eq!(lines, ["1"], "no second line");
}

/// A press that ended, in whichever way, leaves no row of it that waits,
/// under the account or under the login.
#[test]
fn an_ended_press_leaves_nothing_that_waits() {
    let both = |put: &dyn Fn(&Connection, &str)| {
        let k = kept();
        put(&k.raw, "ann");
        put(&k.raw, "account 11");
        k
    };
    let k = both(&|db, whose| put_key(db, whose, None, T));
    k.store.record(F, 7, ANN, "k", URL).unwrap();
    assert_eq!(k.keys(), [format!("k account 11 {URL}")]);
    let k = both(&|db, whose| put_key(db, whose, None, T));
    k.store.release(F, 7, ANN, "k").unwrap();
    assert_eq!(k.keys(), [""; 0]);
    let k = both(&|db, whose| put_draft(db, whose, &begun(T)));
    k.store.set_filed(F, ANN, "d", &issue(42)).unwrap();
    assert_eq!(k.drafts(), ["account 11:d 42"]);
    let k = both(&|db, whose| put_draft(db, whose, &begun(T)));
    k.store.forget_filed(F, ANN, "d").unwrap();
    assert_eq!(k.drafts(), [""; 0]);
    let k = both(&|db, whose| put_cut(db, whose, &cut_of("one", T)));
    k.store.clear_cut(F, 7, ANN).unwrap();
    assert_eq!(k.cuts(), [""; 0]);
    // The address is kept also where the row that waited is gone.
    let k = kept();
    k.store.record(F, 7, ANN, "k", URL).unwrap();
    assert_eq!(k.peek(ANN, T), CommentKey::Posted(URL.into()));
}

/// A draft's row that is no JSON, or JSON of another shape, is a press that
/// waits with no time, under the account and under the login: the next press
/// takes its place, and its end leaves none. An issue's row beside it is
/// answered and stays, and the numbers of the factory's issues are read.
#[test]
fn a_draft_row_that_does_not_read_waits_with_no_time() {
    let put = |db: &Connection, whose: &str, text: &str| {
        let key = format!("wizard-draft:{whose}:d");
        let sql = "INSERT INTO kv (factory, key, value) VALUES ('alpha', ?1, ?2)";
        db.execute(sql, [key.as_str(), text]).unwrap();
    };
    for (whose, beside) in [("account 11", "ann"), ("ann", "account 11")] {
        for text in ["no json", "", "{\"number\":", "[]", "{\"number\":\"7\"}"] {
            let what = format!("{text:?} of {whose}");
            let k = kept();
            put(&k.raw, whose, text);
            let row = k.store.filed(F, ANN, "d");
            assert_eq!(row, Ok(Some(Filed::Pending { at: None })), "{what}");
            assert_eq!(k.store.filed_numbers(F), Ok([].into()), "{what}");
            k.store.set_filed(F, ANN, "d", &begun(T)).unwrap();
            assert_eq!(k.drafts(), ["account 11:d waits 0"], "{what}");

            let k = kept();
            put(&k.raw, whose, text);
            k.store.forget_filed(F, ANN, "d").unwrap();
            let left = "SELECT key FROM kv";
            assert_eq!(k.rows(left), [""; 0], "{what}: a press that ended");

            let k = kept();
            put(&k.raw, whose, text);
            put_draft(&k.raw, beside, &issue(42));
            let row = k.store.filed(F, ANN, "d");
            assert_eq!(row, Ok(Some(issue(42))), "{what}: an issue beside it");
            assert_eq!(k.store.filed_numbers(F), Ok([42].into()), "{what}");
            k.store.forget_filed(F, ANN, "d").unwrap();
            assert_eq!(k.drafts(), [format!("{beside}:d 42")], "{what}");
        }
    }
}

/// Looking at a press reads its rows and writes none.
#[test]
fn a_look_writes_nothing() {
    let k = kept();
    for whose in ["ann", "account 11"] {
        put_cut(&k.raw, whose, &cut_of("one", T));
        put_key(&k.raw, whose, None, T);
        put_draft(&k.raw, whose, &begun(T));
    }
    put_said(&k.raw, "ann", T);
    let there = k.all();
    for (now, seen) in [
        (T, CommentKey::Pending),
        (T + PENDING_STALE, CommentKey::Claimed),
    ] {
        assert_eq!(k.peek(ANN, now), seen);
        assert_eq!(k.cut(ANN), Some(cut_of("one", T)));
        assert_eq!(k.store.filed(F, ANN, "d").unwrap(), Some(begun(T)));
        assert!(k.store.was_said(F, ANN, "k").unwrap());
        assert_eq!(k.all(), there);
    }
}

/// Where the account and the login alone both have a row, an address or an
/// issue's number wins, whichever row is older. Of two that wait the later
/// one counts, and one row is left.
#[test]
fn of_two_rows_the_one_that_ends_a_press_wins_then_the_later() {
    let whose = ["account 11", "ann"];
    for (one, two) in [(0, 1), (1, 0)] {
        for (first, second) in [(T, T + 60), (T + 60, T)] {
            let k = kept();
            put_key(&k.raw, whose[one], Some(URL), first);
            put_key(&k.raw, whose[two], None, second);
            put_draft(&k.raw, whose[one], &issue(42));
            put_draft(&k.raw, whose[two], &begun(second));
            let what = format!("{} at {first}, the other at {second}", whose[one]);
            let posted = CommentKey::Posted(URL.into());
            assert_eq!(k.peek(ANN, T + 61), posted, "{what}");
            assert_eq!(k.claim(ANN, T + 61), posted, "{what}");
            let filed = k.store.filed(F, ANN, "d").unwrap();
            assert_eq!(filed, Some(issue(42)), "{what}");
        }
        // The later is on its way still when the earlier one's time is over.
        let k = kept();
        let now = T + PENDING_STALE;
        put_key(&k.raw, whose[one], None, T);
        put_key(&k.raw, whose[two], None, T + 60);
        put_draft(&k.raw, whose[one], &Filed::Pending { at: None });
        put_draft(&k.raw, whose[two], &begun(T + 60));
        put_cut(&k.raw, whose[one], &cut_of("earlier", T));
        put_cut(&k.raw, whose[two], &cut_of("later", T + 60));
        let what = format!("the later is {}", whose[two]);
        assert_eq!(k.peek(ANN, now), CommentKey::Pending, "{what}");
        assert_eq!(k.claim(ANN, now), CommentKey::Pending, "{what}");
        assert_eq!(k.keys(), ["k account 11 waits 60"], "{what}");
        let filed = k.store.filed(F, ANN, "d").unwrap();
        assert_eq!(filed, Some(begun(T + 60)), "{what}");
        assert_eq!(k.cut(ANN), Some(cut_of("later", T + 60)), "{what}");
    }
}

/// Of two rows that both end a press, the account's answers, whichever is
/// older and whichever name comes first.
#[test]
fn of_two_rows_that_end_a_press_the_accounts_answers() {
    for login in ["ann", "abe"] {
        for (own, old) in [(T, T + 60), (T + 60, T)] {
            let k = kept();
            let who = of(login, "11");
            put_key(&k.raw, login, Some("https://code.example/7#2"), old);
            put_key(&k.raw, "account 11", Some(URL), own);
            put_draft(&k.raw, login, &issue(43));
            put_draft(&k.raw, "account 11", &issue(42));
            let posted = CommentKey::Posted(URL.into());
            assert_eq!(k.peek(who, T + 61), posted, "{login} {own}");
            assert_eq!(k.claim(who, T + 61), posted, "{login} {own}");
            let filed = k.store.filed(F, who, "d").unwrap();
            assert_eq!(filed, Some(issue(42)), "{login} {own}");
        }
    }
}

/// A row of the login alone has it in lower case, and is found by an account
/// whose login is written with capitals.
#[test]
fn a_login_with_capitals_finds_the_row_of_the_login() {
    let k = kept();
    put_key(&k.raw, "ann", Some(URL), T);
    put_draft(&k.raw, "ann", &issue(42));
    put_cut(&k.raw, "ann", &cut_of("one", T));
    put_said(&k.raw, "ann", T);
    let who = of("Ann", "11");
    assert_eq!(k.peek(who, T), CommentKey::Posted(URL.into()));
    assert_eq!(k.store.filed(F, who, "d").unwrap(), Some(issue(42)));
    assert_eq!(k.cut(who), Some(cut_of("one", T)));
    assert!(k.store.was_said(F, who, "k").unwrap());
}

/// The press that takes the later of two cuts takes the earlier one with
/// it, so the next press finds none to finish. A take of the earlier one
/// leaves the later.
#[test]
fn a_taken_cut_leaves_no_earlier_one() {
    for (earlier, later) in [("ann", "account 11"), ("account 11", "ann")] {
        let k = kept();
        put_cut(&k.raw, earlier, &cut_of("one", T));
        put_cut(&k.raw, later, &cut_of("one", T + 60));
        assert!(!k.store.take_cut(F, 7, ANN, T + 30).unwrap());
        assert_eq!(k.cuts().len(), 2, "nothing was taken");
        assert!(k.store.take_cut(F, 7, ANN, T + 60).unwrap());
        assert_eq!(k.cut(ANN), None, "{later} was taken");
        let k = kept();
        put_cut(&k.raw, earlier, &cut_of("one", T));
        put_cut(&k.raw, later, &cut_of("one", T + 60));
        assert!(k.store.take_cut(F, 7, ANN, T).unwrap());
        assert_eq!(k.cut(ANN), Some(cut_of("one", T + 60)), "{later} stays");
    }
}

/// Two cuts of one beginning are one press's: its take wins and both go.
#[test]
fn a_take_of_two_cuts_of_one_time_wins_once() {
    let k = kept();
    put_cut(&k.raw, "ann", &cut_of("one", T));
    put_cut(&k.raw, "account 11", &cut_of("one", T));
    assert!(k.store.take_cut(F, 7, ANN, T).unwrap());
    assert_eq!(k.cuts(), [""; 0]);
    assert!(!k.store.take_cut(F, 7, ANN, T).unwrap());
}

/// A cut whose time is over hides no younger one, and goes without it.
#[test]
fn a_stale_cut_goes_and_a_younger_one_stays() {
    for (stale, fresh) in [("account 11", "ann"), ("ann", "account 11")] {
        let k = kept();
        let now = T + PENDING_STALE;
        put_cut(&k.raw, stale, &cut_of("stale", T));
        put_cut(&k.raw, fresh, &cut_of("fresh", T + 1));
        let found = k.cut(ANN).unwrap();
        assert_eq!(found, cut_of("fresh", T + 1), "of {fresh}");
        assert!(!found.stale(now));
        k.store.clear_stale_cuts(F, 7, ANN, now).unwrap();
        assert_eq!(k.cuts(), [format!("7 {fresh} fresh 1")]);
        k.store.clear_stale_cuts(F, 7, ANN, now + 1).unwrap();
        assert_eq!(k.cuts(), [""; 0]);
    }
}

/// Where nobody signs in there is one row of each kind, under the empty
/// text: a press writes it, its repeat finds it, and its end leaves the
/// address, the number and the line.
#[test]
fn a_workshop_without_sign_in_has_one_row_of_each() {
    let (k, me) = (kept(), of("", ""));
    k.store.set_cut(F, 7, me, &cut_of("one", T), T).unwrap();
    assert_eq!(k.claim(me, T), CommentKey::Claimed);
    k.store.set_filed(F, me, "d", &begun(T)).unwrap();
    assert!(k.say(me, "k", T));
    assert_eq!(k.claim(me, T + 1), CommentKey::Pending);
    assert_eq!(k.cut(me), Some(cut_of("one", T)));
    assert_eq!(k.store.filed(F, me, "d").unwrap(), Some(begun(T)));
    assert!(!k.say(me, "k", T + 1));
    let waits = |s: &str| vec![s.to_owned()];
    assert_eq!(
        k.all(),
        [
            waits("7  one 0"),
            waits("k  waits 0"),
            waits(":d waits 0"),
            waits("k ")
        ]
    );
    assert!(k.store.take_cut(F, 7, me, T).unwrap());
    k.store.record(F, 7, me, "k", URL).unwrap();
    k.store.set_filed(F, me, "d", &issue(42)).unwrap();
    let ended = [
        vec![],
        waits(&format!("k  {URL}")),
        waits(":d 42"),
        waits("k "),
    ];
    assert_eq!(k.all(), ended);
    let at = "SELECT CAST(at AS TEXT) FROM comment_keys";
    assert_eq!(k.rows(at), [T.to_string()], "the time of the press");
}

/// While a press moves a row from the login to the account, every look
/// finds it: both are read at one moment.
#[test]
fn a_look_finds_a_row_that_is_moved_at_that_moment() {
    let k = kept();
    let cut = cut_of("one", T);
    let put = |db: &mut Connection| {
        let tx = db.transaction().unwrap();
        tx.execute_batch("DELETE FROM cut_presses; DELETE FROM comment_keys; DELETE FROM kv;")
            .unwrap();
        put_cut(&tx, "ann", &cut);
        put_key(&tx, "ann", None, T);
        put_draft(&tx, "ann", &begun(T));
        tx.commit().unwrap();
    };
    let mut db = raw(&k.path);
    put(&mut db);
    let (store, done) = (&k.store, AtomicBool::new(false));
    let lost = std::thread::scope(|all| {
        let looks = all.spawn(|| {
            let mut lost = Vec::new();
            while !done.load(Ordering::SeqCst) && lost.is_empty() {
                if store.cut(F, 7, ANN).unwrap().is_none() {
                    lost.push("the cut");
                }
                if store.claim(F, 7, ANN, "k", T, true).unwrap() != CommentKey::Pending {
                    lost.push("the key");
                }
                if store.filed(F, ANN, "d").unwrap().is_none() {
                    lost.push("the draft");
                }
            }
            lost
        });
        let mover = Store::open(&k.path).unwrap();
        for _ in 0..400 {
            mover.set_cut(F, 7, ANN, &cut, T).unwrap();
            mover.claim(F, 7, ANN, "k", T, false).unwrap();
            mover.set_filed(F, ANN, "d", &begun(T)).unwrap();
            put(&mut db);
        }
        done.store(true, Ordering::SeqCst);
        looks.join().unwrap()
    });
    assert_eq!(lost, [""; 0], "a look found no row");
}

/// Of several presses at one moment one claims an aged key, one takes a cut
/// and one says a line, though the rows are the login's.
#[test]
fn one_of_several_presses_at_once_wins() {
    let k = kept();
    for round in 0..20 {
        k.raw
            .execute_batch("DELETE FROM cut_presses; DELETE FROM comment_keys;")
            .unwrap();
        put_cut(&k.raw, "ann", &cut_of("one", T));
        put_cut(&k.raw, "account 11", &cut_of("one", T + 1));
        put_key(&k.raw, "ann", None, T);
        let start = std::sync::Barrier::new(4);
        let won: Vec<[bool; 3]> = std::thread::scope(|all| {
            let press = || {
                let store = Store::open(&k.path).unwrap();
                start.wait();
                let late = T + PENDING_STALE;
                let claim = store.claim(F, 7, ANN, "k", late, false).unwrap();
                let took = match store.cut(F, 7, ANN).unwrap() {
                    Some(cut) => store.take_cut(F, 7, ANN, cut.at).unwrap(),
                    None => false,
                };
                let key = format!("round {round}");
                let said = store.append_once(F, &line(T), ANN, &key, T).unwrap();
                [claim == CommentKey::Claimed, took, said.is_some()]
            };
            let presses: Vec<_> = (0..4).map(|_| all.spawn(press)).collect();
            presses.into_iter().map(|p| p.join().unwrap()).collect()
        });
        for (n, what) in ["claims", "takes", "lines"].iter().enumerate() {
            let winners = won.iter().filter(|w| w[n]).count();
            assert_eq!(winners, 1, "round {round}: the {what} that won");
        }
    }
}
