//! The tickets index: what it keeps, and the precedent it finds. Comments
//! come in as a site's read gives them, typed, and go through the
//! production [`TicketComment::of`].

use std::process::Command;
use std::sync::Arc;

use millwright::tickets::{Index, Machine, Ticket, TicketComment};
use port_site::testing::Hosts;
use tehas_ports::{
    Account, AccountKind, BlueprintNo, Comment as PortComment, CommentId, Login, Marker,
    MillwrightAction, MillwrightMarker, ParkMarker, Realm, Revision, Sha256, Standing, WebLink,
    fake::{FakeSite, World},
};

use super::item;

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

/// A comment as a site's read gives it: the markers typed beside the
/// words, the author typed too; the row the index keeps is then the
/// production [`TicketComment::of`] of that read.
fn comment(
    number: u64,
    id: u64,
    author: &str,
    at: &str,
    body: &str,
    markers: &[Marker],
) -> TicketComment {
    let folded = queue::login::login_fold(author);
    let mut who = Account::new(Realm::CodeHost, Login::new(folded.clone()), kind_of(author));
    who.id = Some(tehas_ports::AccountId::new(format!("id-{folded}")));
    let mut c = PortComment::new(
        CommentId::new(id.to_string()),
        item::at(at),
        Revision::new("c"),
        WebLink::new(format!("https://github.com/acme/web/issues/{number}")).expect("a link"),
    );
    c.author = Some(who);
    c.body = body.to_owned();
    c.markers = markers.to_vec();
    TicketComment::of(number, &c)
}

/// The kind the site gives each author of these tests: millwright's App
/// is ours, the factory's own App a bot, anyone else a person.
fn kind_of(author: &str) -> AccountKind {
    match queue::login::login_fold(author).as_str() {
        "acme-millwright" => AccountKind::Ours,
        "acme-bot" => AccountKind::Bot,
        _ => AccountKind::Person,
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

/// The park's typed marker, the signature of these tests: what a site's
/// read gives the comment that carries it.
fn park_marker(issue: u64) -> Marker {
    let mut p = ParkMarker::new(
        BlueprintNo::new(issue).expect("a blueprint number"),
        Sha256::new(SIG).expect("a park signature"),
    );
    p.step = tehas_ports::MarkerWord::new("gate").expect("a word");
    p.kind = tehas_ports::MarkerWord::new("test").expect("a word");
    Marker::Park(p)
}

/// Millwright's decision on issue `issue`, typed.
fn decide(issue: u64, action: MillwrightAction) -> Marker {
    Marker::Millwright(MillwrightMarker::new(
        BlueprintNo::new(issue).expect("a blueprint number"),
        action,
    ))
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
            comment(
                3,
                30,
                "acme-bot",
                "2026-10-02T00:00:00Z",
                "Parked.",
                &[park_marker(3)],
            ),
            comment(
                3,
                31,
                "alice",
                "2026-10-02T01:00:00Z",
                "Retry it; the gate was flaky.",
                &[],
            ),
            comment(
                5,
                50,
                "mallory",
                "2026-10-05T00:00:00Z",
                "Parked.",
                &[park_marker(5)],
            ),
            comment(
                7,
                70,
                "acme-bot",
                "2026-10-07T00:00:00Z",
                "Parked.",
                &[park_marker(7)],
            ),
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
                "x",
                &[decide(3, MillwrightAction::Retry)],
            ),
            comment(
                7,
                71,
                "acme-millwright",
                "2026-10-06T00:00:00Z",
                "x",
                &[decide(7, MillwrightAction::Change)],
            ),
            comment(
                4,
                41,
                "acme-millwright",
                "2026-10-04T00:00:00Z",
                "x",
                &[decide(4, MillwrightAction::Person)],
            ),
            comment(
                4,
                42,
                "mallory",
                "2026-10-04T01:00:00Z",
                "x",
                &[decide(4, MillwrightAction::Retry)],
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
            "x",
            &[decide(7, MillwrightAction::Change)],
        )],
    )
    .unwrap();
    let past = j.past("acme-web", &machine(), 10).unwrap();
    let got: Vec<(u64, &str)> = past.iter().map(|p| (p.issue, p.then.as_str())).collect();
    assert_eq!(got, [(7, "parked again")]);
    // The same park by a person whose login is the bot's is not the bot's.
    let mut k = Index::memory();
    let mut fake = comment(
        3,
        30,
        "acme-bot",
        "2026-10-02T00:00:00Z",
        "Parked.",
        &[park_marker(3)],
    );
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
            &[],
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

/// An index below the version is emptied when opened: the tickets, comments
/// and cursors go, and the site is read again, one bounded page a pass,
/// `catching_up` true while it runs and the readers saying the index partial.
#[test]
fn an_index_below_the_version_is_emptied_and_read_again() {
    let dir = testing::TestDir::new("millwright-tickets-emptied");
    let path = dir.join("tickets.db");
    {
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch(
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
             INSERT INTO comments VALUES ('acme-web', 3, 30, 'acme-bot',
               '2026-10-02T00:00:00Z', '2026-10-02T00:00:00Z', 'Parked.', NULL, NULL);
             INSERT INTO cursors VALUES ('acme-web', 'tickets', '2026-10-07T00:00:00Z');
             INSERT INTO cursors VALUES ('acme-web', 'comments', '2026-10-07T00:00:00Z');",
        )
        .unwrap();
        db.execute_batch(
            "INSERT INTO cursors VALUES ('acme-web', 'bot-id', '42');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    }
    let mut i = Index::open(&path).unwrap();
    // Nothing of the old rows answers; the bot's id is read again next run.
    assert!(!i.holds("acme-web", 3, None).unwrap());
    assert!(!i.holds("acme-web", 3, Some("30")).unwrap());
    assert_eq!(i.cursor("acme-web", "tickets").unwrap(), None);
    assert_eq!(i.cursor("acme-web", "comments").unwrap(), None);
    assert_eq!(i.cursor("acme-web", "bot-id").unwrap(), None);
    assert!(!i.catching_up("acme-web").unwrap());
    // The schema is the current one: the sync's writes land and stand.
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
            30,
            "acme-bot",
            "2026-10-02T00:00:00Z",
            "Parked.",
            &[park_marker(3)],
        )],
    )
    .unwrap();
    drop(i);
    let i = Index::open(&path).unwrap();
    assert!(i.holds("acme-web", 3, Some("30")).unwrap());
    let version: i64 = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 3, "the index carries the current version");
}

/// A row that an industry wrote with the sig of a comment edited after it was
/// written holds no sig once the index is opened; its words, the other rows
/// and the cursors stand, and the version stays.
#[test]
fn a_kept_row_of_an_edited_comment_holds_no_sig_once_opened() {
    let dir = testing::TestDir::new("millwright-tickets-edited-row");
    let path = dir.join("tickets.db");
    let park = |number, id| {
        let at = "2026-10-02T00:00:00Z";
        comment(
            number,
            id,
            "acme-bot",
            at,
            "Parked.",
            &[park_marker(number)],
        )
    };
    let mut i = Index::open(&path).unwrap();
    let old = "2026-10-03T00:00:00Z";
    let rows = [3, 4].map(|n| ticket(n, "Export", "closed", &[], old));
    i.put_tickets("acme-web", &rows).unwrap();
    i.put_comments("acme-web", &[park(3, 30), park(4, 40)])
        .unwrap();
    i.set_cursor("acme-web", "blueprints", "here").unwrap();
    drop(i);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE comments SET updated_at = '2026-10-02T01:00:00Z' WHERE id = '30'",
            [],
        )
        .unwrap();
    let i = Index::open(&path).unwrap();
    let found = i
        .precedent("acme-web", 7, Some(SIG), "", &machine(), 8)
        .unwrap();
    assert_eq!(found.iter().map(|f| f.issue).collect::<Vec<_>>(), [4]);
    let none = i.precedent("acme-web", 7, Some(""), "", &machine(), 8);
    assert_eq!(none.unwrap(), [], "a stop with no sig is like no other");
    let sig: String = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row("SELECT park_sig FROM comments WHERE id = '30'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(sig, "", "the row still says that it stopped");
    assert!(i.holds("acme-web", 3, Some("30")).unwrap());
    let cursor = i.cursor("acme-web", "blueprints").unwrap();
    assert_eq!(cursor.as_deref(), Some("here"));
    let version: i64 = rusqlite::Connection::open(&path)
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 3);
}

/// The millwright starts on the rows file the seam names: a test host's
/// argument names its file, the child opens its sites there, and `held`
/// reads the hold its served fake holds for the issue.
#[test]
fn a_child_run_starts_on_the_rows_file_the_seam_names() {
    let (text, marker) = queue::ticket::hold("alice", "wait for the design", &[]);
    let w =
        World::new()
            .named("acme/web")
            .with_account("alice", AccountKind::Person, Standing::Read);
    let w = w.ticket(7, |t| {
        t.title("Add the export button")
            .text("Add an export.")
            .comment_marked("alice", &text, vec![marker])
    });
    let hosts = Hosts::of(&[("acme/web", Arc::new(FakeSite::new(&w)))]);
    let out = Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .arg("held")
        .arg("--repo")
        .arg("acme/web")
        .arg("7")
        .args(hosts.args())
        .output()
        .expect("the millwright starts");
    assert!(
        out.status.success(),
        "exit {:?}, stderr: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "held #7 by=alice wait for the design\n"
    );
}
