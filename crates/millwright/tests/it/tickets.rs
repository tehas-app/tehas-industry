//! The tickets index: what it keeps, and the precedent it finds.

use millwright::tickets::{Index, Machine, Ticket, TicketComment};

const SIG: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn ticket(number: u64, title: &str, state: &str, labels: &[&str], updated: &str) -> Ticket {
    Ticket {
        number,
        pull: false,
        title: title.into(),
        body: format!("The body of {title}."),
        state: state.into(),
        state_reason: None,
        merged: false,
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        created_at: "2026-10-01T00:00:00Z".into(),
        updated_at: updated.into(),
        closed_at: (state == "closed").then(|| updated.to_owned()),
    }
}

/// A comment as the sync writes it: its markers read out of `body` by the
/// adapter's reader, its park and decision kept beside the text.
fn comment(number: u64, id: u64, author: &str, at: &str, body: &str) -> TicketComment {
    let (markers, text) = github_client::ports::text::markers_of(body, number);
    TicketComment {
        number,
        id: id.to_string(),
        author: queue::login::login_fold(author),
        created_at: at.into(),
        updated_at: at.into(),
        body: text,
        park_sig: millwright::marker::park_sig(&markers, number),
        decision: millwright::marker::decision(&markers, number).map(|a| a.word().to_owned()),
        author_kind: kind_of(author).to_owned(),
        author_id: Some(format!("id-{}", queue::login::login_fold(author))),
    }
}

/// The kind the site gives each author of these tests: millwright's App
/// is ours, the factory's own App a bot, anyone else a person.
fn kind_of(author: &str) -> &'static str {
    match queue::login::login_fold(author).as_str() {
        "acme-millwright" => "ours",
        "acme-bot" => "bot",
        _ => "person",
    }
}

/// Who the index takes as millwright and the factory's own App.
fn machine() -> Machine {
    Machine {
        me: "acme-millwright".into(),
        bot: "acme-bot".into(),
        bot_is_me: false,
        bot_id: Some("id-acme-bot".into()),
    }
}

fn park(n: u64) -> String {
    format!("Parked.\n<!-- tehas:park issue={n} step=gate kind=test provider=0 sig={SIG} -->")
}

fn index() -> Index {
    let mut i = Index::memory();
    i.put_tickets(
        "acme-web",
        &[
            ticket(
                3,
                "Export the report as PDF",
                "closed",
                &["tehas:shipped"],
                "2026-10-03T00:00:00Z",
            ),
            ticket(
                4,
                "Export the table as CSV",
                "closed",
                &[],
                "2026-10-04T00:00:00Z",
            ),
            ticket(
                5,
                "Unrelated login page",
                "closed",
                &[],
                "2026-10-05T00:00:00Z",
            ),
            ticket(
                6,
                "Export settings, still open",
                "open",
                &[],
                "2026-10-06T00:00:00Z",
            ),
            ticket(
                7,
                "Add the export button",
                "open",
                &["needs-human-attention"],
                "2026-10-07T00:00:00Z",
            ),
        ],
    )
    .unwrap();
    i.put_tickets(
        "other",
        &[ticket(
            3,
            "Export from another project",
            "closed",
            &[],
            "2026-10-09T00:00:00Z",
        )],
    )
    .unwrap();
    i.put_comments(
        "acme-web",
        &[
            comment(3, 30, "acme-bot", "2026-10-02T00:00:00Z", &park(3)),
            comment(
                3,
                31,
                "alice",
                "2026-10-02T01:00:00Z",
                "Retry it; the gate was flaky.",
            ),
            comment(5, 50, "mallory", "2026-10-05T00:00:00Z", &park(5)),
            comment(7, 70, "acme-bot", "2026-10-07T00:00:00Z", &park(7)),
        ],
    )
    .unwrap();
    i
}

#[test]
fn a_park_the_same_way_comes_first_and_only_the_bot_s_counts() {
    let i = index();
    let found = i
        .precedent(
            "acme-web",
            7,
            Some(SIG),
            "Add the export button",
            &machine(),
            8,
        )
        .unwrap();
    let numbers: Vec<(u64, &str)> = found.iter().map(|f| (f.issue, f.found_by)).collect();
    // 5 parked the same way by mallory's hand: not the bot's, so no sig hit.
    assert_eq!(numbers[0], (3, "sig"));
    assert!(!numbers.contains(&(5, "sig")));
    assert_eq!(
        found[0].resolution,
        "shipped: a merged pull request closed it"
    );
    assert_eq!(found[0].comments.len(), 2);
    assert_eq!(found[0].comments[1].text, "Retry it; the gate was flaky.");
}

#[test]
fn words_find_closed_tickets_of_the_project_only_newest_first() {
    let i = index();
    let found = i
        .precedent("acme-web", 7, None, "Add the export button", &machine(), 8)
        .unwrap();
    let numbers: Vec<u64> = found.iter().map(|f| f.issue).collect();
    assert_eq!(
        numbers,
        [4, 3],
        "open 6, itself and another project's are left out"
    );
    assert!(found.iter().all(|f| f.project == "acme-web"));
}

#[test]
fn the_index_says_what_it_holds() {
    let i = index();
    assert!(i.holds("acme-web", 3, None).unwrap());
    assert!(i.holds("acme-web", 3, Some("31")).unwrap());
    assert!(!i.holds("acme-web", 3, Some("50")).unwrap());
    assert!(!i.holds("acme-web", 99, None).unwrap());
    assert!(!i.holds("nobody", 3, None).unwrap());
}

#[test]
fn writing_again_replaces_and_search_follows() {
    let mut i = index();
    i.put_tickets(
        "acme-web",
        &[ticket(
            4,
            "Totally different words",
            "closed",
            &[],
            "2026-10-10T00:00:00Z",
        )],
    )
    .unwrap();
    let found = i
        .precedent("acme-web", 7, None, "Add the export button", &machine(), 8)
        .unwrap();
    assert_eq!(found.iter().map(|f| f.issue).collect::<Vec<_>>(), [3]);
}

#[test]
fn cursors_are_kept_per_project_and_kind() {
    let i = index();
    assert_eq!(i.cursor("acme-web", "tickets").unwrap(), None);
    i.set_cursor("acme-web", "tickets", "2026-10-07T00:00:00Z")
        .unwrap();
    i.set_cursor("acme-web", "tickets", "2026-10-08T00:00:00Z")
        .unwrap();
    assert_eq!(
        i.cursor("acme-web", "tickets").unwrap().as_deref(),
        Some("2026-10-08T00:00:00Z")
    );
    assert_eq!(i.cursor("acme-web", "comments").unwrap(), None);
}

#[test]
fn past_decisions_say_what_came_of_them() {
    let mut i = index();
    i.put_comments(
        "acme-web",
        &[
            comment(
                3,
                32,
                "acme-millwright",
                "2026-10-02T02:00:00Z",
                "<!-- tehas:millwright issue=3 action=retry -->\nx",
            ),
            comment(
                7,
                71,
                "acme-millwright",
                "2026-10-06T00:00:00Z",
                "<!-- tehas:millwright issue=7 action=change -->\nx",
            ),
            comment(
                4,
                41,
                "acme-millwright",
                "2026-10-04T00:00:00Z",
                "<!-- tehas:millwright issue=4 action=person -->\nx",
            ),
            comment(
                4,
                42,
                "mallory",
                "2026-10-04T01:00:00Z",
                "<!-- tehas:millwright issue=4 action=retry -->\nx",
            ),
        ],
    )
    .unwrap();
    let past = i.past("acme-web", &machine(), 10).unwrap();
    let got: Vec<(u64, &str, &str)> = past
        .iter()
        .map(|p| (p.issue, p.action.as_str(), p.then.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            (7, "retry", "parked again"),
            (3, "retry", "shipped: a merged pull request closed it"),
        ]
    );
}

/// The index finds the bot and millwright by their kind and id, never by
/// login: a person whose login spells the bot's is not the bot.
#[test]
fn the_bot_and_millwright_are_found_by_kind_and_id() {
    let i = index();
    let found = i
        .precedent(
            "acme-web",
            7,
            Some(SIG),
            "Add the export button",
            &machine(),
            8,
        )
        .unwrap();
    assert_eq!((found[0].issue, found[0].found_by), (3, "sig"));
    let mut j = index();
    j.put_comments(
        "acme-web",
        &[comment(
            7,
            71,
            "Acme-Millwright",
            "2026-10-06T00:00:00Z",
            "<!-- tehas:millwright issue=7 action=change -->\nx",
        )],
    )
    .unwrap();
    let past = j.past("acme-web", &machine(), 10).unwrap();
    let got: Vec<(u64, &str)> = past.iter().map(|p| (p.issue, p.then.as_str())).collect();
    assert_eq!(got, [(7, "parked again")]);
    // The same park by a person whose login is the bot's is not the bot's.
    let mut k = Index::memory();
    let mut fake = comment(3, 30, "acme-bot", "2026-10-02T00:00:00Z", &park(3));
    fake.author_kind = "person".into();
    fake.author_id = Some("id-someone".into());
    k.put_tickets(
        "acme-web",
        &[ticket(
            3,
            "Export the report",
            "closed",
            &[],
            "2026-10-03T00:00:00Z",
        )],
    )
    .unwrap();
    k.put_comments("acme-web", &[fake]).unwrap();
    let found = k
        .precedent("acme-web", 7, Some(SIG), "", &machine(), 8)
        .unwrap();
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn an_index_on_disk_keeps_its_rows() {
    let dir = testing::TestDir::new("millwright-tickets");
    let path = dir.join("tickets.db");
    {
        let mut i = Index::open(&path).unwrap();
        i.put_tickets(
            "acme-web",
            &[ticket(3, "Kept", "closed", &[], "2026-10-03T00:00:00Z")],
        )
        .unwrap();
    }
    let i = Index::open(&path).unwrap();
    assert!(i.holds("acme-web", 3, None).unwrap());
}

#[test]
fn a_number_sqlite_cannot_keep_is_refused_by_field_and_row() {
    let mut i = Index::memory();
    let err = i
        .put_tickets(
            "acme-web",
            &[ticket(
                u64::MAX,
                "Too far",
                "open",
                &[],
                "2026-10-01T00:00:00Z",
            )],
        )
        .unwrap_err();
    assert!(
        err.contains("number 18446744073709551615 of ticket acme-web#18446744073709551615"),
        "{err}"
    );
    assert!(i.holds("acme-web", u64::MAX, Some("31")).is_err());
}

#[test]
fn a_number_below_zero_in_the_index_refuses_its_row() {
    let dir = testing::TestDir::new("millwright-tickets-below-zero");
    let path = dir.join("tickets.db");
    let mut i = Index::open(&path).unwrap();
    i.put_tickets(
        "acme-web",
        &[ticket(
            3,
            "Export the report",
            "closed",
            &[],
            "2026-10-03T00:00:00Z",
        )],
    )
    .unwrap();
    i.put_comments(
        "acme-web",
        &[comment(
            3,
            31,
            "alice",
            "2026-10-02T00:00:00Z",
            "Looked at it.",
        )],
    )
    .unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "UPDATE tickets SET number = -3 WHERE number = 3;
             UPDATE search SET number = -3 WHERE number = 3;",
        )
        .unwrap();
    let err = i
        .precedent("acme-web", 7, None, "Export the report", &machine(), 8)
        .unwrap_err();
    assert!(
        err.contains("number -3 of a precedent of ticket acme-web#7 is below zero"),
        "{err}"
    );
}

/// An index of schema 1 kept comments by GitHub's number with their
/// markers in the text: it is brought over in place when opened, each
/// comment read again through the adapter's reader and kept as a legacy
/// author's, and the deltas start from 1.x's times (I4 slice 14).
#[test]
fn an_index_of_schema_one_is_brought_over_in_place() {
    let dir = testing::TestDir::new("millwright-tickets-schema-one");
    let path = dir.join("tickets.db");
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE tickets (project TEXT NOT NULL, number INTEGER NOT NULL,
               pull INTEGER NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL,
               state TEXT NOT NULL, state_reason TEXT, merged INTEGER NOT NULL,
               labels TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
               closed_at TEXT, PRIMARY KEY (project, number));
             CREATE TABLE comments (project TEXT NOT NULL, number INTEGER NOT NULL,
               id INTEGER NOT NULL PRIMARY KEY, author TEXT NOT NULL,
               created_at TEXT NOT NULL, updated_at TEXT NOT NULL, body TEXT NOT NULL,
               park_sig TEXT, decision TEXT);
             CREATE TABLE cursors (project TEXT NOT NULL, what TEXT NOT NULL,
               since TEXT NOT NULL, PRIMARY KEY (project, what));
             INSERT INTO tickets VALUES ('acme-web', 3, 0, 'Export the report', 'b', 'closed',
               NULL, 0, '[]', '2026-10-01T00:00:00Z', '2026-10-03T00:00:00Z', NULL);
             INSERT INTO tickets VALUES ('acme-web', 7, 0, 'Add the export button', 'b', 'open',
               NULL, 0, '[]', '2026-10-01T00:00:00Z', '2026-10-07T00:00:00Z', NULL);
             INSERT INTO comments VALUES ('acme-web', 3, 30, 'acme-bot',
               '2026-10-02T00:00:00Z', '2026-10-02T00:00:00Z', '{park}', NULL, NULL);
             INSERT INTO comments VALUES ('acme-web', 7, 71, 'acme-millwright',
               '2026-10-06T00:00:00Z', '2026-10-06T00:00:00Z',
               '<!-- tehas:millwright issue=7 action=retry -->
Again.', NULL, 'retry');
             INSERT INTO comments VALUES ('acme-web', 7, 72, 'acme-bot',
               '2026-10-07T00:00:00Z', '2026-10-07T00:00:00Z', '{park7}', NULL, NULL);
             INSERT INTO cursors VALUES ('acme-web', 'tickets', '2026-10-07T00:00:00Z');
             INSERT INTO cursors VALUES ('acme-web', 'comments', '2026-10-07T00:00:00Z');",
            park = park(3),
            park7 = park(7)
        ))
        .unwrap();
    }
    let i = Index::open(&path).unwrap();
    // The rows are kept, the comments keyed by their id as text.
    assert!(i.holds("acme-web", 3, Some("30")).unwrap());
    // The park sig and the decision are read again from the text.
    let found = i
        .precedent("acme-web", 7, Some(SIG), "", &machine(), 8)
        .unwrap();
    assert_eq!((found[0].issue, found[0].found_by), (3, "sig"));
    assert_eq!(
        found[0].comments[0].text, "Parked.",
        "the text without its marker"
    );
    let past = i.past("acme-web", &machine(), 10).unwrap();
    let got: Vec<(u64, &str)> = past.iter().map(|p| (p.issue, p.then.as_str())).collect();
    assert_eq!(got, [(7, "parked again")]);
    // The deltas start from 1.x's times, that second read again, and the
    // index says it is still reading its history.
    let at = chrono::DateTime::parse_from_rfc3339("2026-10-07T00:00:00Z")
        .unwrap()
        .timestamp();
    assert_eq!(
        i.cursor("acme-web", "tickets").unwrap().as_deref(),
        Some(format!("v1 tickets i={at}: c=- p=-").as_str())
    );
    assert_eq!(
        i.cursor("acme-web", "changes").unwrap().as_deref(),
        Some(format!("v1 changes i={at}: c={at}: p=-").as_str())
    );
    assert_eq!(i.cursor("acme-web", "comments").unwrap(), None);
    assert!(i.catching_up("acme-web").unwrap());
    drop(i);
    // Opened again, nothing is brought over twice.
    let i = Index::open(&path).unwrap();
    assert!(i.holds("acme-web", 7, Some("71")).unwrap());
}
