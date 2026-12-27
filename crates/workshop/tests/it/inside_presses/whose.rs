//! Whose a press under a key is, by both doors: the account's of the person,
//! by its number, whatever its login is.

use super::*;
use workshop_sync::SAID_KEYS_MAX;

mod numbers;

/// The presses that name a key: a note for the logbook, and a message.
const KEYED: [u8; 2] = [20, 21];

impl Rig {
    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.w.socket.with_file_name("chat.db")).unwrap()
    }

    /// Whose the rows of the messages said under a key are.
    fn said_by(&self) -> Vec<String> {
        let db = self.db();
        let mut q = db.prepare("SELECT login FROM said_keys ORDER BY seq");
        let rows = q.as_mut().unwrap().query_map([], |row| row.get(0));
        rows.unwrap().map(Result::unwrap).collect()
    }

    /// How often press `n` is made: at the code host, or in the chat, and
    /// then as often heard by the millwright.
    fn made(&self, n: u8) -> usize {
        if n == 20 {
            let wrote = self.world.wrote().into_iter();
            return wrote.filter(|w| format!("{w:?}").contains(NOTE)).count();
        }
        let lines = self.lines();
        let said = lines.iter().filter(|l| l.1 == WORD).count();
        let heard = self.w.agent.got().into_iter();
        let heard = heard.filter(|i| matches!(i, Input::Admin(t) if t == WORD));
        assert_eq!(heard.count(), said);
        said
    }

    /// Press `n` by the door `web`, which is done.
    async fn does(&self, web: bool, n: u8) {
        let mut p = press(n);
        // Control is a sign-in's: a message takes it first.
        if n == 21 {
            let control = Press {
                window: p.window,
                ..press(24)
            };
            assert_eq!(self.by(web, &control).await.0, 200);
        }
        p.window = p.window.filter(|_| n == 21);
        let (status, v) = self.by(web, &p).await;
        assert_eq!(status, 200, "{n} {web}: {v}");
    }
}

/// Another account that has the login presses the same under the same key: its
/// press is made. The first account presses it again under another login, by
/// the other door: it is known.
#[tokio::test]
async fn a_key_is_the_accounts_by_both_doors() {
    for n in KEYED {
        for web in [false, true] {
            let mut r = rig().await;
            r.does(web, n).await;
            r.does(!web, n).await;
            assert_eq!(r.made(n), 1, "{n} {web}");
            r.next_signs_in(PERSON, "2");
            r.does(web, n).await;
            r.does(!web, n).await;
            assert_eq!(r.made(n), 2, "{n} {web}: the other account's own");
            r.next_signs_in(SECOND, FIRST.account);
            r.does(!web, n).await;
            r.does(web, n).await;
            assert_eq!(r.made(n), 2, "{n} {web}: a repeat");
            if n == 21 {
                assert_eq!(r.said_by(), ["account id-person-1", "account 2"]);
                let lines = r.lines().into_iter().filter(|l| l.1 == WORD);
                let from: Vec<_> = lines.map(|l| l.2.unwrap()).collect();
                assert_eq!(from, [PERSON, PERSON], "people see logins");
            }
        }
    }
}

/// A message whose row names the login alone is not said again, and its row
/// stays as it is.
#[tokio::test]
async fn a_message_said_under_the_login_is_not_said_again() {
    for web in [false, true] {
        let r = rig().await;
        r.does(web, 21).await;
        let db = r.db();
        db.execute("UPDATE said_keys SET login = ?1", [PERSON])
            .unwrap();
        r.does(web, 21).await;
        assert_eq!(r.made(21), 1, "{web}");
        assert_eq!(r.said_by(), [PERSON], "{web}");
    }
}

/// As many messages of one account as are kept push out none of another
/// account's that has the same login.
#[tokio::test]
async fn the_messages_of_an_account_push_out_its_own_alone() {
    let mut r = rig().await;
    r.does(false, 21).await;
    r.next_signs_in(PERSON, "2");
    r.does(false, 21).await;
    let db = r.db();
    // As many again of the second's, newer than all.
    db.execute_batch("BEGIN").unwrap();
    for n in 0..SAID_KEYS_MAX {
        let line = "INSERT INTO lines (factory, line)
             SELECT factory, line FROM lines ORDER BY seq LIMIT 1";
        db.execute(line, []).unwrap();
        let key = "INSERT INTO said_keys (seq, factory, login, key, at)
             SELECT last_insert_rowid(), factory, login, 'n' || ?1, at
             FROM said_keys WHERE key NOT LIKE 'n%' ORDER BY seq DESC LIMIT 1";
        db.execute(key, [n]).unwrap();
    }
    db.execute_batch("COMMIT").unwrap();
    let mut other = press(21);
    other.body["key"] = json!("k-2");
    assert_eq!(r.pressed(PERSON, &other).await.0, 200);
    let keys = |login: &str| r.said_by().iter().filter(|l| *l == login).count();
    let most = usize::try_from(SAID_KEYS_MAX).unwrap();
    assert_eq!((keys("account id-person-1"), keys("account 2")), (1, most));
    let before = r.w.agent.got().len();
    r.next_signs_in(PERSON, FIRST.account);
    r.does(false, 21).await;
    assert_eq!(r.w.agent.got().len(), before, "it is said already");
}
