//! Live read-only recordings, played back through the site's handles.
//!
//! Each recording under `samples/recorded/` is one live answer per question,
//! read anonymously (no token at all) from tehas's public repository by
//! `record_live_read_only_answers`, scrubbed by the recorder and committed.
//! Hand-made answers hide the errors of a query (tehas's adapter lane); these
//! hold GitHub's own shapes. Each read is bounded: one named check run, one
//! small file, one account.
//!
//! GitHub's GraphQL answers no anonymous question, so the reads asked in it
//! (`changes`, `branch`, `recent_tags`) are not recorded here, nor is a
//! permission, which needs a token: they wait for a recording an operator
//! runs with the factory's credential.

use std::sync::Arc;

use tehas_ports::{
    AccountKind, Actor, CheckStatus, CommitId, Login, Outcome, Overall, ProjectName, RepoPath, Rev,
    Site,
};

use super::super::bridge::blocking;
use super::super::replay::{Player, Recorder, Recording};
use super::super::site::{GitHub, Options};
use super::{C, keyring};

/// A committed recording, by its name.
macro_rules! recorded {
    ($name:literal) => {
        include_str!(concat!("samples/recorded/", $name, ".json"))
    };
}

/// The public project the recordings read, named once: in the fixture of
/// the committed facts recording, before its first comma. A new recording
/// of another project takes it from `INDUSTRY_RECORD_PROJECT`.
fn project() -> String {
    let facts: Recording = serde_json::from_str(recorded!("facts")).expect("a recording");
    let (project, _) = facts
        .fixture
        .split_once(',')
        .expect("the fixture names its project");
    project.to_owned()
}

/// A commit of its main branch, whose checks finished.
const COMMIT: &str = "1641015e605f6dcd998166bb3857712e335db7f1";
/// The one check run the checks read asks for, by name.
const CHECK: &str = "gate";
/// A small file at that commit.
const FILE: &str = "api/limit.empty.json";
/// A person's account, GitHub's own example.
const PERSON: &str = "octocat";
/// An App's account.
const BOT: &str = "github-actions[bot]";
/// The user id GitHub gives that App's account.
const BOT_ID: u64 = 41_898_282;

/// Where the recordings are committed.
fn recorded_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/ports/tests/samples/recorded")
}

fn commit() -> CommitId {
    CommitId::new(COMMIT).expect("a commit")
}

/// One question, asked of a site of the project as an anonymous caller.
type Question = fn(&Arc<dyn Site>) -> Result<(), Outcome>;

/// Every question recorded, by the name of its recording.
fn questions() -> Vec<(&'static str, Question)> {
    vec![
        ("facts", |s| {
            s.code_host(&Actor::Anonymous, C)?.facts().map(|_| ())
        }),
        ("file", |s| {
            let path = RepoPath::new(FILE).expect("a path");
            s.code_host(&Actor::Anonymous, C)?
                .file(&path, &Rev::Commit(commit()), 4096)
                .map(|_| ())
        }),
        ("checks", |s| {
            s.code_host(&Actor::Anonymous, C)?
                .checks(&commit(), Some(CHECK))
                .map(|_| ())
        }),
        ("user_person", |s| {
            s.identity(&Actor::Anonymous, C)?
                .account_by_login(&Login::new(PERSON))
                .map(|_| ())
        }),
        ("user_bot", |s| {
            s.identity(&Actor::Anonymous, C)?
                .account_by_login(&Login::new(BOT))
                .map(|_| ())
        }),
    ]
}

/// Records every question live, anonymously, and writes each recording.
/// Run by hand, never by the gate: `cargo test -p github-client --lib
/// record_live_read_only_answers -- --ignored`.
#[tokio::test]
#[ignore = "reads GitHub live; run by hand to record again"]
async fn record_live_read_only_answers() {
    std::fs::create_dir_all(recorded_dir()).expect("the recordings' folder");
    for (name, ask) in questions() {
        let recorder = Arc::new(Recorder::new());
        let (keyring, _) = keyring();
        let project = std::env::var("INDUSTRY_RECORD_PROJECT").unwrap_or_else(|_| project());
        let mut options = Options::new("industry-recorder", &project, keyring);
        options.record = Some(Arc::clone(&recorder));
        let site = GitHub::new(options).expect("a recording site");
        let dyn_site: Arc<dyn Site> = site.clone();
        blocking(&site, C, move |_| ask(&dyn_site))
            .await
            .unwrap_or_else(|o| panic!("{name}: {o:?}"));
        let fixture = format!("{project}, public, read anonymously: {name}");
        let text = serde_json::to_string_pretty(&recorder.recording(&fixture)).expect("json");
        std::fs::write(recorded_dir().join(format!("{name}.json")), text + "\n")
            .expect("the recording written");
    }
}

/// A site of the project that plays the recording `text`, given `bot` as the
/// user id of the App's bot account.
fn replay(text: &str, bot: Option<u64>) -> (Arc<GitHub>, Arc<Player>) {
    let recording: Recording = serde_json::from_str(text).expect("a recording");
    let player = Arc::new(Player::new(recording));
    let (keyring, _) = keyring();
    let mut options = Options::new("industry-test", &project(), keyring);
    options.play = Some(Arc::clone(&player));
    options.bot = bot;
    (GitHub::new(options).expect("a playing site"), player)
}

fn all_played(player: &Player) {
    assert!(player.misses().is_empty(), "{:?}", player.misses());
    assert_eq!(player.left(), 0, "steps not played");
}

#[test]
fn the_recordings_hold_no_credential_and_ask_what_the_questions_ask() {
    let all = [
        recorded!("facts"),
        recorded!("file"),
        recorded!("checks"),
        recorded!("user_person"),
        recorded!("user_bot"),
    ];
    assert_eq!(all.len(), questions().len());
    for text in all {
        for word in [
            "ghs_",
            "ghp_",
            "gho_",
            "ghu_",
            "github_pat_",
            "Bearer",
            "eyJ",
        ] {
            assert!(!text.contains(word), "{word}");
        }
        // Small: each read is bounded.
        assert!(text.len() < 16 * 1024, "{} bytes", text.len());
    }
}

#[test]
fn the_projects_facts_play_back_through_the_code_host() {
    let (site, player) = replay(recorded!("facts"), None);
    let facts = site
        .code_host(&Actor::Anonymous, C)
        .and_then(|mut h| h.facts())
        .expect("the facts");
    assert_eq!(facts.name, ProjectName::new(project()));
    assert_eq!(facts.default_branch.as_str(), "main");
    assert!(facts.public && !facts.archived);
    all_played(&player);
}

#[test]
fn a_file_plays_back_through_the_code_host() {
    let (site, player) = replay(recorded!("file"), None);
    let path = RepoPath::new(FILE).expect("a path");
    let bytes = site
        .code_host(&Actor::Anonymous, C)
        .and_then(|mut h| h.file(&path, &Rev::Commit(commit()), 4096))
        .expect("the file");
    let json: serde_json::Value = serde_json::from_slice(&bytes).expect("a JSON file");
    assert!(json.is_object(), "{json}");
    all_played(&player);
}

#[test]
fn a_commits_check_run_and_statuses_play_back_through_the_code_host() {
    let (site, player) = replay(recorded!("checks"), None);
    let checks = site
        .code_host(&Actor::Anonymous, C)
        .and_then(|mut h| h.checks(&commit(), Some(CHECK)))
        .expect("the checks");
    let runs: Vec<(&str, CheckStatus)> = checks
        .runs
        .iter()
        .map(|r| (r.name.as_str(), r.status))
        .collect();
    // The check-runs read and the combined status read: the run asked for,
    // and no status context of that name.
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0].0, CHECK);
    assert_eq!(checks.overall, Overall::of(&checks.runs));
    assert_ne!(checks.overall, Overall::None);
    all_played(&player);
}

#[test]
fn a_person_plays_back_through_the_identity() {
    let (site, player) = replay(recorded!("user_person"), None);
    let a = site
        .identity(&Actor::Anonymous, C)
        .and_then(|mut h| h.account_by_login(&Login::new(PERSON)))
        .expect("the account");
    assert_eq!(a.login.as_str(), PERSON);
    assert_eq!(a.kind, AccountKind::Person);
    all_played(&player);
}

#[test]
fn an_apps_account_plays_back_ours_only_by_its_id() {
    let account = |bot| {
        let (site, player) = replay(recorded!("user_bot"), bot);
        let a = site
            .identity(&Actor::Anonymous, C)
            .and_then(|mut h| h.account_by_login(&Login::new(BOT)))
            .expect("the account");
        all_played(&player);
        a
    };
    let a = account(None);
    assert_eq!(a.login.as_str(), "github-actions");
    assert_eq!(a.kind, AccountKind::Bot);
    assert_eq!(a.id.as_ref().map(|id| id.as_str()), Some("41898282"));
    // GitHub types it Bot with its id: ours on a site given that id alone.
    assert_eq!(account(Some(BOT_ID)).kind, AccountKind::Ours);
    assert_eq!(account(Some(BOT_ID + 1)).kind, AccountKind::Bot);
}
