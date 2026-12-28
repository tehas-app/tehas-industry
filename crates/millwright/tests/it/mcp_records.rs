//! The two millwright verbs run as the command: `millwright-decisions` and
//! `millwright-inbox` answer from millwright's tickets index, so they ask no
//! factory's server. They are checked against a settings directory and a
//! database of rows in the index's own schema.

use std::path::Path;
use std::process::{Command, Output};

use rusqlite::Connection;
use serde_json::{Value, json};
use testing::TestDir;

const SIG: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// The settings directory of these tests: an `industry.toml` with one
/// factory millwright decides for, and its `instance.env` naming a bot of
/// its own, as a factory did before it acted as the industry's app. The
/// verbs no longer read it.
/// `tickets.db` is written beside it by [`index`].
fn settings_dir(name: &str) -> TestDir {
    settings_dir_as(name, "acme-bot")
}

/// The same settings, with the factory's bot spelled `bot`: a person types it
/// into the settings and GitHub wrote the index, so the two may differ in case
/// or in `[bot]`.
fn settings_dir_as(name: &str, bot: &str) -> TestDir {
    let dir = TestDir::new(&format!("industry-mcp-records-{name}"));
    let factory = dir.join("factories/acme-web");
    std::fs::create_dir_all(&factory).unwrap();
    let db = dir.join("tickets.db").display().to_string();
    // The path is written into the settings, which require an absolute one.
    let toml = format!(
        r#"
[adapter]
app_id = 123456

[backend]
kind = "incus"
user = "tehas"

[pool.main]
ceiling = 1
servers = [{{ url = "http://192.0.2.1:8480", token_env = "INDUSTRY_MODEL_TOKEN_MAIN" }}]

[size.small]
cpus = 4
memory_gib = 16
concurrency = 1

[gateway]
listen = "192.0.2.1:8480"
url = "http://192.0.2.1:8480"

[millwright]
model = "small-model"
pool = "main"
tickets = "{db}"
factories = ["acme-web"]
"#
    );
    std::fs::write(dir.join("industry.toml"), toml).unwrap();
    std::fs::write(
        factory.join("instance.env"),
        format!(
            "TEHAS_REPO=acme/acme-web\nTEHAS_CONTROL_ISSUE=1\n\
             TEHAS_ALLOWED_LABELERS=alice\nTEHAS_LOGIN={bot}\n\
             PI_ENSEMBLE_SUBAGENT_PROVIDER=fleet\n\
             PI_ENSEMBLE_SUBAGENT_MODEL=small-model\n"
        ),
    )
    .unwrap();
    std::fs::write(
        factory.join("factory.toml"),
        "tag = \"v0.5.0\"\npool = \"main\"\nsize = \"small\"\n",
    )
    .unwrap();
    std::fs::write(
        factory.join("millwright.md"),
        "What the millwright knows of this factory.\n",
    )
    .unwrap();
    std::fs::write(dir.join("models.json"), models()).unwrap();
    dir
}

fn models() -> String {
    json!({"providers": {"fleet": {
        "baseUrl": "http://192.0.2.1:8480/v1",
        "apiKey": "$TEHAS_MODEL_KEY_FLEET",
        "models": [{"id": "small-model"}],
    }}})
    .to_string()
}

/// The tickets index of the settings, in the schema millwright's own
/// `SCHEMA` makes.
fn index(dir: &Path) -> Connection {
    let db = Connection::open(dir.join("tickets.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS tickets (
           project TEXT NOT NULL, number INTEGER NOT NULL, pull INTEGER NOT NULL,
           title TEXT NOT NULL, body TEXT NOT NULL, state TEXT NOT NULL,
           state_reason TEXT, merged INTEGER NOT NULL, labels TEXT NOT NULL,
           created_at TEXT NOT NULL, updated_at TEXT NOT NULL, closed_at TEXT,
           PRIMARY KEY (project, number));
         CREATE TABLE IF NOT EXISTS comments (
           project TEXT NOT NULL, number INTEGER NOT NULL, id TEXT NOT NULL,
           author TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
           body TEXT NOT NULL, park_sig TEXT, decision TEXT,
           author_kind TEXT NOT NULL DEFAULT 'unknown', author_id TEXT,
           PRIMARY KEY (project, id));
         CREATE TABLE IF NOT EXISTS cursors (
           project TEXT NOT NULL, what TEXT NOT NULL, since TEXT NOT NULL,
           PRIMARY KEY (project, what));
         PRAGMA user_version = 3;",
    )
    .unwrap();
    db
}

fn ticket(
    db: &Connection,
    project: &str,
    number: u64,
    title: &str,
    state: &str,
    labels: &str,
    at: &str,
) {
    db.execute(
        "INSERT INTO tickets (project, number, pull, title, body, state, state_reason,
           merged, labels, created_at, updated_at, closed_at)
         VALUES (?1, ?2, 0, ?3, 'The body.', ?4, NULL, 0, ?5, ?6, ?6, NULL)",
        rusqlite::params![project, number as i64, title, state, labels, at],
    )
    .unwrap();
}

/// One comment of the index. `said` is who wrote it, `at` when, and `body`
/// what; `park_sig` and `decision` are the columns millwright's index keeps
/// beside the words.
fn comment(db: &Connection, at: Comment) {
    db.execute(
        "INSERT INTO comments (project, number, id, author, created_at, updated_at,
           body, park_sig, decision, author_kind) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            at.project,
            at.number as i64,
            at.id.to_string(),
            at.author,
            at.at,
            at.body,
            at.park_sig,
            at.decision,
            kind_of(at.author)
        ],
    )
    .unwrap();
}

/// The kind the site gives an author of these tests, as millwright's
/// sync keeps it: millwright's App is ours whatever its spelling, another
/// App a bot, anyone else a person.
fn kind_of(author: &str) -> &'static str {
    if queue::login::same_login(author, MILLWRIGHT) {
        "ours"
    } else if author.ends_with("[bot]") || author.ends_with("-bot") {
        "bot"
    } else {
        "person"
    }
}

/// One comment as a test puts it into the index.
struct Comment<'a> {
    project: &'a str,
    number: u64,
    id: u64,
    author: &'a str,
    at: &'a str,
    body: &'a str,
    park_sig: Option<&'a str>,
    decision: Option<&'a str>,
}

/// millwright's login, as the settings name it and as its index stores it.
const MILLWRIGHT: &str = "acme-millwright";

/// The words of the bot's park, as the index keeps them: its marker's sig
/// went to the `park_sig` column when the adapter read it out of the text,
/// as a decision's marker went to the `decision` column.
const PARK: &str = "Parked at the gate.";

/// The comment millwright wrote on `number` of `project` at `at`, deciding
/// `action` with `rest` as its words. The index's `decision` column holds
/// the word of millwright's marker, which the record prints: what
/// millwright did.
fn decided_by<'a>(
    project: &'a str,
    number: u64,
    id: u64,
    at: &'a str,
    action: &'a str,
    rest: &'a str,
) -> Comment<'a> {
    decided_as(project, number, id, at, MILLWRIGHT, action, rest)
}

/// The same decision written by `author`, which the test may spell otherwise
/// than the settings spell millwright: GitHub wrote the index, and logins do
/// not care for case or for the App's `[bot]`.
fn decided_as<'a>(
    project: &'a str,
    number: u64,
    id: u64,
    at: &'a str,
    author: &'a str,
    action: &'a str,
    rest: &'a str,
) -> Comment<'a> {
    Comment {
        project,
        number,
        id,
        author,
        at,
        body: rest,
        park_sig: None,
        decision: Some(action),
    }
}

/// A person's comment, which is never millwright's decision.
fn by<'a>(
    project: &'a str,
    number: u64,
    id: u64,
    author: &'a str,
    at: &'a str,
    body: &'a str,
) -> Comment<'a> {
    Comment {
        project,
        number,
        id,
        author,
        at,
        body,
        park_sig: None,
        decision: None,
    }
}

/// The park of `at` written by `author`, whose `park_sig` column the test
/// chooses: what the record reads as a park is what millwright's sync wrote
/// into the index, which is not always what the words still say.
fn park_by(
    project: &str,
    number: u64,
    id: u64,
    author: &str,
    at: &str,
    sig: Option<&'static str>,
) -> Comment<'static> {
    Comment {
        project: Box::leak(project.to_owned().into_boxed_str()),
        number,
        id,
        author: Box::leak(author.to_owned().into_boxed_str()),
        at: Box::leak(at.to_owned().into_boxed_str()),
        body: PARK,
        park_sig: sig,
        decision: None,
    }
}

/// A ticket inserted with the `pull` flag of a pull request: the index holds
/// both kinds, and only issues are millwright's to park.
fn pull_request(db: &Connection, project: &str, number: u64, title: &str, at: &str) {
    db.execute(
        "INSERT INTO tickets (project, number, pull, title, body, state, state_reason,
           merged, labels, created_at, updated_at, closed_at)
         VALUES (?1, ?2, 1, ?3, 'The body.', 'open', NULL, 0,
           '[\"needs-human-attention\"]', ?4, ?4, NULL)",
        rusqlite::params![project, number as i64, title, at],
    )
    .unwrap();
}

/// The records the two verbs answer with: a decision of `acme-web` that
/// rested on another ticket of it, a decision that rested only on a ticket of
/// a project the caller may not read, one that rested on both, and two
/// parked tickets, one of them in the unreadable project.
fn rows(db: &Connection) {
    for (project, number, title, state, labels, at) in [
        (
            "acme-web",
            3,
            "Export the report",
            "closed",
            r#"["tehas:shipped"]"#,
            "2026-10-03T00:00:00Z",
        ),
        (
            "acme-web",
            4,
            "Export the table",
            "closed",
            "[]",
            "2026-10-04T00:00:00Z",
        ),
        (
            "acme-web",
            7,
            "Add the button",
            "open",
            r#"["needs-human-attention"]"#,
            "2026-10-07T00:00:00Z",
        ),
        (
            "acme-web",
            9,
            "A second stop",
            "open",
            r#"["needs-human-attention"]"#,
            "2026-10-09T00:00:00Z",
        ),
        (
            "secret",
            11,
            "A private ticket",
            "open",
            r#"["needs-human-attention"]"#,
            "2026-10-08T00:00:00Z",
        ),
        (
            "secret",
            12,
            "Its precedent",
            "closed",
            "[]",
            "2026-10-02T00:00:00Z",
        ),
    ] {
        ticket(db, project, number, title, state, labels, at);
    }
    comment(
        db,
        decided_by(
            "acme-web",
            7,
            70,
            "2026-10-07T00:00:00Z",
            "retry",
            "The gate was flaky, as #3 shows.",
        ),
    );
    // The bot's park after the retry: how that decision ended.
    comment(
        db,
        Comment {
            project: "acme-web",
            number: 7,
            id: 71,
            author: MILLWRIGHT,
            at: "2026-10-07T02:00:00Z",
            body: PARK,
            park_sig: Some(SIG),
            decision: None,
        },
    );
    // A decision that rests only on the unreadable project's ticket.
    comment(
        db,
        decided_by(
            "acme-web",
            9,
            90,
            "2026-10-09T00:00:00Z",
            "person",
            "Same cause as secret#12.",
        ),
    );
    // One that rests on the unreadable project and a readable one both.
    comment(
        db,
        decided_by(
            "acme-web",
            4,
            40,
            "2026-10-04T00:00:00Z",
            "change",
            "As secret#12 and #3.",
        ),
    );
    // Millwright's own decision on the private project's ticket, which the
    // caller may not read at all.
    comment(
        db,
        decided_by(
            "secret",
            11,
            110,
            "2026-10-08T00:00:00Z",
            "ask",
            "Which column?",
        ),
    );
    // A person's comment is never millwright's decision, whatever it says.
    comment(
        db,
        by(
            "acme-web",
            3,
            31,
            "mallory",
            "2026-10-03T01:00:00Z",
            "Not mine.",
        ),
    );
}

/// Run one of the two millwright verbs. No `MW_MCP_URL` and no
/// `MW_MCP_KEY_FILE`: these verbs answer from industry's own records.
fn records(name: &str, args: &[&str], build: impl FnOnce(&Connection)) -> Output {
    records_as(name, MILLWRIGHT, "acme-bot", args, build)
}

/// The same, with the settings spelling millwright's login `spelling` and its
/// factory's bot `bot`.
fn records_as(
    name: &str,
    spelling: &str,
    bot: &str,
    args: &[&str],
    build: impl FnOnce(&Connection),
) -> Output {
    let dir = settings_dir_as(name, bot);
    build(&index(&dir));
    Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
        .args(args)
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE")
        .env("MW_SETTINGS_DIR", &dir)
        .env("MW_MILLWRIGHT_LOGIN", spelling)
        .env_remove("MW_TICKETS_DB")
        .output()
        .unwrap()
}

fn ok(out: &Output) -> Vec<Value> {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn empty(_db: &Connection) {}

#[test]
fn millwright_decisions_print_the_records_newest_first() {
    let out = ok(&records("decisions", &["millwright-decisions"], rows));
    let got: Vec<(&str, u64, &str)> = out
        .iter()
        .map(|v| {
            (
                v["project"].as_str().unwrap(),
                v["issue"].as_u64().unwrap(),
                v["action"].as_str().unwrap(),
            )
        })
        .collect();
    // The action is the word of the index's `decision` column: the bodies
    // hold no marker. #7's retry came after #4's change; #9's person is left
    // out below, and the private project's and mallory's never appear.
    assert_eq!(
        got,
        [("acme-web", 7, "retry"), ("acme-web", 4, "change")],
        "{out:?}"
    );
    // How it ended: the bot parked again after the retry.
    assert_eq!(out[0]["then"], "parked again");
    // The precedent it rested on, and the sig of the park it read.
    assert_eq!(
        out[0]["precedents"],
        json!([{"project": "acme-web", "issue": 3, "found_by": "text"}])
    );
    assert_eq!(out[0]["sig"], SIG);
    // The site's id of the comment, as the index keeps it: opaque text.
    assert_eq!(out[0]["comment"], "70");
    // The words of the ticket as the index keeps them, without markers:
    // the decision's own words, then the park's.
    assert_eq!(
        out[0]["comments"][0]["text"],
        "The gate was flaky, as #3 shows."
    );
    assert_eq!(out[0]["comments"][1]["text"], "Parked at the gate.");
    // A change that rested on a readable precedent beside an unreadable one:
    // shown, with only the readable citation.
    assert_eq!(
        out[1]["precedents"],
        json!([{"project": "acme-web", "issue": 3, "found_by": "text"}])
    );
}

#[test]
fn a_decision_resting_only_on_an_unreadable_project_is_not_answered() {
    let out = ok(&records("precedent", &["millwright-decisions"], rows));
    let issues: Vec<u64> = out.iter().map(|v| v["issue"].as_u64().unwrap()).collect();
    assert!(!issues.contains(&9), "{out:?}");
    assert!(!issues.contains(&11), "another project's record: {out:?}");
}

#[test]
fn a_kind_filter_keeps_only_that_kind() {
    let out = ok(&records(
        "kind",
        &["millwright-decisions", "--kind", "change"],
        rows,
    ));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["action"], "change");
    assert_eq!(out[0]["issue"], 4);
}

#[test]
fn a_ticket_filter_keeps_only_that_issue() {
    let out = ok(&records(
        "issue",
        &["millwright-decisions", "--issue", "7"],
        rows,
    ));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["issue"], 7);
    assert_eq!(out[0]["then"], "parked again");
}

#[test]
fn a_factory_filter_answers_only_that_factory() {
    let out = ok(&records(
        "factory",
        &["millwright-decisions", "--repo", "acme-web"],
        rows,
    ));
    assert!(out.iter().all(|v| v["project"] == "acme-web"));
}

#[test]
fn a_factory_the_settings_do_not_allow_is_refused_not_answered_empty() {
    let out = records(
        "refused",
        &["millwright-decisions", "--repo", "other-corp"],
        rows,
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let why = String::from_utf8(out.stderr.clone()).unwrap();
    assert!(why.contains("other-corp"), "{why}");
    assert!(
        why.contains("acme-web"),
        "the settings name what is allowed: {why}"
    );
}

#[test]
fn a_bad_kind_or_issue_or_name_is_a_bad_argument() {
    for args in [
        vec!["millwright-decisions", "--kind", "close"],
        vec!["millwright-decisions", "--kind", "answer"],
        vec!["millwright-decisions", "--issue", "0"],
        vec!["millwright-decisions", "--issue", "x"],
        vec!["millwright-decisions", "--repo", "Not A Name"],
        vec!["millwright-decisions", "--kind"],
        vec!["millwright-inbox", "--issue", "3"],
        vec!["millwright-inbox", "--kind", "retry"],
    ] {
        let out = records("bad", &args, empty);
        assert_eq!(out.status.code(), Some(64), "{args:?}: {out:?}");
    }
}

#[test]
fn the_inbox_is_what_is_left_to_a_person_across_the_allowed_factories() {
    let out = ok(&records("inbox", &["millwright-inbox"], rows));
    let got: Vec<(&str, u64)> = out
        .iter()
        .map(|v| (v["project"].as_str().unwrap(), v["issue"].as_u64().unwrap()))
        .collect();
    // Newest first, and the private project's ticket is not the caller's to see.
    assert_eq!(got, [("acme-web", 9), ("acme-web", 7)]);
    assert_eq!(out[1]["title"], "Add the button");
    assert_eq!(out[1]["resolution"], "open, parked");
    // The last thing written on it is what a person reads first.
    assert_eq!(out[1]["said"]["by"], MILLWRIGHT);
    assert_eq!(out[1]["said"]["text"], "Parked at the gate.");
}

#[test]
fn a_number_below_zero_in_the_index_refuses_its_row_not_wraps() {
    let out = records("belowzero", &["millwright-inbox"], |db| {
        rows(db);
        db.execute(
            "UPDATE tickets SET number = -9 WHERE project = 'acme-web' AND number = 9",
            [],
        )
        .unwrap();
    });
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let why = String::from_utf8(out.stderr.clone()).unwrap();
    assert!(
        why.contains("number -9 of ticket acme-web#-9 is below zero"),
        "{why}"
    );
}

/// The reads of the index name how they ended, and a caller goes by that.
#[test]
fn a_read_of_the_index_that_gives_nothing_names_its_outcome() {
    use millwright::{NotRead, Records, Store};
    let dir = settings_dir("outcomes");
    rows(&index(&dir));
    let path = dir.join("tickets.db");
    let store = Store::open(&path).unwrap();
    let left = |projects: &[&str]| {
        let projects: Vec<String> = projects.iter().map(|p| (*p).to_owned()).collect();
        store
            .left(&projects, millwright::STOP_LABEL, 9)
            .map(|l| l.len())
    };
    assert!(left(&["acme-web"]).is_ok());
    let none = "no factory is allowed to millwright".to_owned();
    assert_eq!(left(&[]), Err(NotRead::NotAsked(none)));
    let db = Connection::open(&path).unwrap();
    db.execute("UPDATE tickets SET number = -9 WHERE number = 9", [])
        .unwrap();
    assert!(matches!(left(&["acme-web"]), Err(NotRead::Malformed(_))));
    db.execute_batch("DROP TABLE comments").unwrap();
    assert!(matches!(left(&["acme-web"]), Err(NotRead::NoAnswer(_))));
}

#[test]
fn an_index_of_the_older_schema_is_refused_until_millwright_reads_it_again() {
    let out = records("oldschema", &["millwright-decisions"], |db| {
        rows(db);
        db.execute_batch("PRAGMA user_version = 1").unwrap();
    });
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let why = String::from_utf8(out.stderr.clone()).unwrap();
    assert!(why.contains("older schema"), "{why}");
}

#[test]
fn the_inbox_of_one_factory_answers_only_that_factory() {
    let out = ok(&records(
        "inboxone",
        &["millwright-inbox", "--repo", "acme-web"],
        rows,
    ));
    assert_eq!(out.len(), 2);
}

#[test]
fn the_verbs_ask_no_factory_server() {
    // The factory settings name the client for `call` and the factory verbs.
    // These two do not read them: with neither set they still answer.
    let out = records("nomcp", &["millwright-inbox"], rows);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    // And a factory verb without them still fails closed, as it always did.
    let dir = settings_dir("nomcp-factory");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_industry-mcp"));
    cmd.args(["status-sweep"])
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE")
        .env("MW_SETTINGS_DIR", dir.path());
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(78), "{out:?}");
}

#[test]
fn a_missing_or_malformed_setting_stops_the_verb() {
    // No settings directory at all: 78, the code of a missing setting, and
    // nothing is printed.
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_industry-mcp"));
    cmd.args(["millwright-decisions"])
        .env_remove("MW_SETTINGS_DIR")
        .env_remove("MW_TICKETS_DB");
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    assert_eq!(out.stdout, Vec::<u8>::new());

    // An index that is not millwright's: the verb says so rather than answer
    // an empty record set (rule 2).
    let dir = settings_dir("notanindex");
    std::fs::write(dir.join("tickets.db"), "not a database").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
        .args(["millwright-inbox"])
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE")
        .env("MW_SETTINGS_DIR", &dir)
        .env("MW_MILLWRIGHT_LOGIN", MILLWRIGHT)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(out.stdout, Vec::<u8>::new());
}

#[test]
fn an_index_that_is_not_there_is_refused_and_not_made() {
    // The verbs read the index; they never make one. A wrong path says so
    // and leaves the directory as it was: a read that creates an empty
    // database would answer "not millwright's index" to every later run too.
    let dir = settings_dir("noindex");
    let db = dir.join("tickets.db");
    let out = Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
        .args(["millwright-inbox"])
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE")
        .env("MW_SETTINGS_DIR", &dir)
        .env("MW_MILLWRIGHT_LOGIN", MILLWRIGHT)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(out.stdout, Vec::<u8>::new());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains(&db.display().to_string()),
        "the refusal names the path it could not open: {err}"
    );
    assert!(
        err.to_lowercase().contains("unable to open"),
        "the refusal says why: {err}"
    );
    assert!(
        !db.exists(),
        "the read of the index made one: an open that cannot write cannot make a file"
    );
}

#[test]
fn a_decision_of_an_issue_that_started_no_cycle_is_still_answered() {
    // `Index::past` keeps only retry and change. `person` and `ask` are
    // millwright's own actions and the records answer for them too.
    let out = ok(&records("ask", &["millwright-decisions"], |db| {
        ticket(
            db,
            "acme-web",
            5,
            "A question",
            "open",
            "[]",
            "2026-10-05T00:00:00Z",
        );
        comment(
            db,
            decided_by(
                "acme-web",
                5,
                50,
                "2026-10-05T00:00:00Z",
                "ask",
                "Which of the two?",
            ),
        );
    }));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["action"], "ask");
    assert_eq!(out[0]["then"], "open");
}

#[test]
fn a_ticket_that_carries_the_stop_label_nowhere_is_not_in_the_inbox() {
    let out = ok(&records("nolabel", &["millwright-inbox"], |db| {
        ticket(
            db,
            "acme-web",
            5,
            "Moving along",
            "open",
            "[]",
            "2026-10-05T00:00:00Z",
        );
        ticket(
            db,
            "acme-web",
            6,
            "Left to someone",
            "open",
            r#"["needs-human-attention"]"#,
            "2026-10-06T00:00:00Z",
        );
    }));
    let issues: Vec<u64> = out.iter().map(|v| v["issue"].as_u64().unwrap()).collect();
    assert_eq!(issues, [6]);
}

#[test]
fn a_login_of_other_case_or_the_app_form_is_still_the_same_account() {
    // The index holds what GitHub returned and the settings hold what a person
    // typed, and GitHub's logins care for neither case nor the App's `[bot]`.
    // A record must not vanish over either. (The workshop gives pi the
    // login GitHub says, so the millwright's side of this can only diverge in
    // the index.)
    for (author, park_author) in [
        // The control: both spelled as the settings do.
        // The factory's bot is the same app, so its parks are spelled as
        // freely as millwright's decisions.
        (MILLWRIGHT, MILLWRIGHT),
        ("Acme-Millwright", "ACME-millwright"),
        ("ACME-MILLWRIGHT", "acme-millwright[bot]"),
        ("acme-millwright[bot]", "Acme-Millwright"),
    ] {
        let out = ok(&records("login", &["millwright-decisions"], |db| {
            ticket(
                db,
                "acme-web",
                7,
                "Add the button",
                "open",
                r#"["needs-human-attention"]"#,
                "2026-10-07T00:00:00Z",
            );
            ticket(
                db,
                "acme-web",
                3,
                "Its precedent",
                "closed",
                "[]",
                "2026-10-03T00:00:00Z",
            );
            comment(
                db,
                decided_as(
                    "acme-web",
                    7,
                    70,
                    "2026-10-07T00:00:00Z",
                    author,
                    "retry",
                    "The gate was flaky, as #3 shows.",
                ),
            );
            comment(
                db,
                park_by(
                    "acme-web",
                    7,
                    71,
                    park_author,
                    "2026-10-07T02:00:00Z",
                    Some(SIG),
                ),
            );
        }));
        assert_eq!(out.len(), 1, "{author} {park_author}");
        // The park of that bot is what ended it, and its sig is printed: a
        // record that says parked without the sig is the wrong answer.
        assert_eq!(out[0]["then"], "parked again", "{author}");
        assert_eq!(out[0]["sig"], SIG, "{author} {park_author}");
        assert_eq!(out[0]["precedents"][0]["issue"], 3);
    }
}

#[test]
fn the_factorys_bot_is_the_app_whatever_its_instance_env_names() {
    // tehas acts as the industry's app, so its parks are the app's, which
    // the workshop names in MW_MILLWRIGHT_LOGIN. A bot an old instance.env
    // still names is no one's: its park neither ends the decision nor
    // gives the sig.
    let other = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
    let out = ok(&records_as(
        "appbot",
        MILLWRIGHT,
        "acme-bot[bot]",
        &["millwright-decisions"],
        |db| {
            ticket(
                db,
                "acme-web",
                7,
                "Add the button",
                "open",
                r#"["needs-human-attention"]"#,
                "2026-10-07T00:00:00Z",
            );
            ticket(
                db,
                "acme-web",
                3,
                "Its precedent",
                "closed",
                "[]",
                "2026-10-03T00:00:00Z",
            );
            comment(
                db,
                decided_by(
                    "acme-web",
                    7,
                    70,
                    "2026-10-07T00:00:00Z",
                    "retry",
                    "The gate was flaky, as #3 shows.",
                ),
            );
            comment(
                db,
                park_by(
                    "acme-web",
                    7,
                    71,
                    "acme-bot",
                    "2026-10-07T02:00:00Z",
                    Some(other),
                ),
            );
            comment(
                db,
                park_by(
                    "acme-web",
                    7,
                    72,
                    "acme-millwright[bot]",
                    "2026-10-07T03:00:00Z",
                    Some(SIG),
                ),
            );
        },
    ));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["then"], "parked again");
    assert_eq!(out[0]["sig"], SIG);
}

#[test]
fn the_sig_printed_is_the_park_that_ended_the_decision() {
    // Two of the bot's comments follow the decision and only the first is a
    // park: the record answers parked from the park, and prints that park's
    // sig, never the one a later comment's column happens to hold.
    let other = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
    assert_ne!(other, SIG);
    let out = ok(&records("twoparks", &["millwright-decisions"], |db| {
        ticket(
            db,
            "acme-web",
            7,
            "Add the button",
            "open",
            r#"["needs-human-attention"]"#,
            "2026-10-07T00:00:00Z",
        );
        ticket(
            db,
            "acme-web",
            3,
            "Its precedent",
            "closed",
            "[]",
            "2026-10-03T00:00:00Z",
        );
        comment(
            db,
            decided_by(
                "acme-web",
                7,
                70,
                "2026-10-07T01:00:00Z",
                "retry",
                "The gate was flaky, as #3 shows.",
            ),
        );
        // The park that ended it, and a later comment of the bot whose
        // `park_sig` column was filled by a re-sync though its words are no
        // park at all.
        comment(
            db,
            park_by(
                "acme-web",
                7,
                71,
                MILLWRIGHT,
                "2026-10-07T02:00:00Z",
                Some(SIG),
            ),
        );
        comment(
            db,
            Comment {
                park_sig: Some(other),
                ..by(
                    "acme-web",
                    7,
                    72,
                    MILLWRIGHT,
                    "2026-10-07T03:00:00Z",
                    "Still waiting on the person.",
                )
            },
        );
    }));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["then"], "parked again");
    assert_eq!(out[0]["sig"], SIG, "the sig of the park, not the later one");
}

#[test]
fn a_park_of_another_author_neither_ends_a_decision_nor_gives_its_sig() {
    // The park is the factory's, never a person's: a stranger's comment whose
    // column holds a sig cannot make a decision read as parked.
    let out = ok(&records("otherpark", &["millwright-decisions"], |db| {
        ticket(
            db,
            "acme-web",
            7,
            "Add the button",
            "open",
            r#"["needs-human-attention"]"#,
            "2026-10-07T00:00:00Z",
        );
        comment(
            db,
            decided_by(
                "acme-web",
                7,
                70,
                "2026-10-07T01:00:00Z",
                "retry",
                "Once more.",
            ),
        );
        comment(
            db,
            park_by(
                "acme-web",
                7,
                71,
                "mallory",
                "2026-10-07T02:00:00Z",
                Some(SIG),
            ),
        );
    }));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["then"], "open, parked");
    assert!(out[0].get("sig").is_none(), "{}", out[0]);
}

#[test]
fn a_pull_request_is_not_left_to_a_person() {
    // The index holds issues and pull requests alike, and millwright parks
    // issues: a PR that carries the stop label is not the caller's inbox.
    let out = ok(&records("inboxpull", &["millwright-inbox"], |db| {
        ticket(
            db,
            "acme-web",
            6,
            "Left to someone",
            "open",
            r#"["needs-human-attention"]"#,
            "2026-10-06T00:00:00Z",
        );
        pull_request(
            db,
            "acme-web",
            8,
            "A branch of its own",
            "2026-10-08T00:00:00Z",
        );
    }));
    let issues: Vec<u64> = out.iter().map(|v| v["issue"].as_u64().unwrap()).collect();
    assert_eq!(issues, [6]);
}

#[test]
fn millwright_verbs_need_the_apps_login_from_the_environment() {
    // The login is the app's, which the workshop resolved and gave pi; the
    // instance.env of a factory no longer names one.
    let dir = settings_dir("nologin");
    index(&dir);
    let out = Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
        .args(["millwright-inbox"])
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE")
        .env_remove("MW_TICKETS_DB")
        .env_remove("MW_MILLWRIGHT_LOGIN")
        .env("MW_SETTINGS_DIR", &dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    assert_eq!(out.stdout, Vec::<u8>::new());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("MW_MILLWRIGHT_LOGIN"),
        "{out:?}"
    );
}

/// A factory whose history millwright is still reading answers in part,
/// and says so on stderr; never a silent partial answer.
#[test]
fn a_factory_still_being_read_says_its_records_may_be_partial() {
    let out = records("catching-up", &["millwright-inbox"], |db| {
        rows(db);
        db.execute(
            "INSERT INTO cursors (project, what, since) VALUES ('acme-web', 'more', '1')",
            [],
        )
        .unwrap();
    });
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let said = String::from_utf8(out.stderr.clone()).unwrap();
    assert!(
        said.contains("acme-web: millwright's tickets index is still reading"),
        "{said}"
    );
    let quiet = records("caught-up", &["millwright-inbox"], rows);
    assert!(String::from_utf8(quiet.stderr).unwrap().is_empty());
}

/// A factory with an App of its own: its parks are a Bot account's of the
/// id millwright's run read for it, never of its login. A Bot of the right
/// login and another id is not its bot, and with no id known no park is.
#[test]
fn the_factorys_own_app_is_known_by_its_bot_id_never_its_login() {
    let run = |name: &str, park_id: &str, known: Option<&str>| {
        let dir = settings_dir_as(name, "acme-own[bot]");
        std::fs::write(
            dir.join("factories/acme-web/factory.toml"),
            "tag = \"v0.5.0\"\npool = \"main\"\nsize = \"small\"\n\n[adapter]\napp_id = 9\nslug = \"acme-own\"\n",
        )
        .unwrap();
        let db = index(&dir);
        ticket(
            &db,
            "acme-web",
            3,
            "Export the report",
            "closed",
            "[]",
            "2026-10-03T00:00:00Z",
        );
        ticket(
            &db,
            "acme-web",
            7,
            "Add the button",
            "open",
            "[]",
            "2026-10-07T00:00:00Z",
        );
        comment(
            &db,
            decided_by(
                "acme-web",
                7,
                70,
                "2026-10-07T00:00:00Z",
                "retry",
                "Flaky, as #3 shows.",
            ),
        );
        let mut park = park_by(
            "acme-web",
            7,
            71,
            "acme-own",
            "2026-10-07T02:00:00Z",
            Some(SIG),
        );
        park.author = "acme-own[bot]";
        comment(&db, park);
        db.execute(
            "UPDATE comments SET author_kind = 'bot', author_id = ?1 WHERE id = '71'",
            [park_id],
        )
        .unwrap();
        if let Some(id) = known {
            db.execute(
                "INSERT INTO cursors (project, what, since) VALUES ('acme-web', 'bot-id', ?1)",
                [id],
            )
            .unwrap();
        }
        let out = Command::new(env!("CARGO_BIN_EXE_industry-mcp"))
            .args(["millwright-decisions"])
            .env_remove("MW_MCP_URL")
            .env_remove("MW_MCP_KEY_FILE")
            .env("MW_SETTINGS_DIR", &dir)
            .env("MW_MILLWRIGHT_LOGIN", MILLWRIGHT)
            .env_remove("MW_TICKETS_DB")
            .output()
            .unwrap();
        ok(&out)
    };
    let found = run("ownapp", "id-own", Some("id-own"));
    assert_eq!(found[0]["then"], "parked again");
    assert_eq!(found[0]["sig"], SIG);
    // The right login, another id: not the factory's bot.
    let spoof = run("ownapp-spoof", "id-other", Some("id-own"));
    assert_ne!(spoof[0]["then"], "parked again");
    assert!(spoof[0].get("sig").is_none());
    // No id known: no park is the bot's.
    let unknown = run("ownapp-unknown", "id-own", None);
    assert!(unknown[0].get("sig").is_none());
}
