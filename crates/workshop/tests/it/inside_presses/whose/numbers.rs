//! Whose a message said under a key is, where one side has no number of the
//! account or the row names the login alone.

use super::*;

/// A number that speaks against the row, or that one side lacks, leaves the
/// row of an account alone. A row of the login alone is found by the login.
#[tokio::test]
async fn a_said_key_is_found_by_the_login_alone_where_its_row_has_that_alone() {
    // Whose row it is, the number of the next sign-in with the login, and
    // whether the message counts as said.
    for (row, number, found) in [
        ("account id-person-1", "", false),
        ("login person-1", "2", false),
        ("login person-1", "", true),
        (PERSON, "2", true),
        (PERSON, "", true),
    ] {
        for web in [false, true] {
            let what = format!("{row} by {number:?} {web}");
            let mut r = rig().await;
            r.does(web, 21).await;
            r.db()
                .execute("UPDATE said_keys SET login = ?1", [row])
                .unwrap();
            r.next_signs_in(PERSON, number);
            let p = press(21);
            let control = Press {
                window: p.window,
                ..press(24)
            };
            assert_eq!(r.by(web, &control).await.0, 200);
            let answer = r.by(web, &p).await;
            assert_eq!(answer, (200, json!({"ok": true})), "{what}");
            assert_eq!(r.made(21), if found { 1 } else { 2 }, "{what}");
            assert_eq!(r.said_by()[0], row, "{what}");
        }
    }
}
