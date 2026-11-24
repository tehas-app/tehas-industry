//! The engineer's interim site against a fake GitHub: what merged since a
//! time is read whole, and a closed list past the client's pages is cut,
//! not failed, so the reader moves on.

use std::sync::Arc;

use github_client::ports::{ENGINEER, Interim};
use github_client::{App, Client, MERGED_PAGES_MAX};
use serde_json::{Value, json};
use tehas_ports::{
    Actor, At, Bound, ChangeFilter, ChangeStates, Outcome, PortName, Scope, Site, Unread,
};
use testing::fake_github;

const PEM: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");

/// The interim site of acme/acme-web over `fake`, built on `rt`.
fn site(rt: &tokio::runtime::Runtime, fake: &fake_github::Fake) -> Arc<dyn Site> {
    let client = Client::new(
        "industry-test",
        App {
            id: 12345,
            pem: PEM.to_owned(),
        },
    )
    .with_api(&format!("{}/", fake.url))
    .as_agent(&["acme/acme-web".to_owned()]);
    let _in = rt.enter();
    Interim::over(Arc::new(client), "acme/acme-web").unwrap()
}

/// Pull request `n`, merged and updated at 2026-11-10.
fn pull(n: u64) -> Value {
    json!({"number": n, "html_url": format!("https://github.com/acme/acme-web/pull/{n}"),
           "title": "T", "draft": false,
           "head": {"ref": "feature/issue-5-x", "sha": "1111111"},
           "base": {"ref": "main", "sha": "2222222"},
           "user": {"login": "acme-industry[bot]", "id": 7, "type": "Bot"},
           "created_at": "2026-11-09T07:00:00Z", "updated_at": "2026-11-10T00:00:00Z",
           "merged_at": "2026-11-10T00:00:00Z", "closed_at": "2026-11-10T00:00:00Z",
           "merge_commit_sha": "3333333"})
}

#[expect(
    clippy::field_reassign_with_default,
    reason = "P1's freeze rule: a ports struct is built from its default and its fields set by name, never a literal"
)]
fn merged_since_0() -> ChangeFilter {
    let mut f = ChangeFilter::default();
    f.states = ChangeStates::Merged;
    f.merged_since = Some(At::new(0));
    f
}

#[test]
fn what_merged_reads_whole_and_a_list_past_the_pages_is_cut() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let bound = Bound::new(1000).unwrap();
    let agent = Actor::Ours(Scope::Agent);

    let fake = fake_github::start(fake_github::Script {
        pulls: vec![pull(9), pull(8)],
        ..fake_github::Script::default()
    });
    let mut host = site(&rt, &fake).code_host(&agent, ENGINEER).unwrap();
    let got = host.changes(&merged_since_0(), bound).unwrap();
    let numbers: Vec<u64> = got.items().iter().map(|d| d.no.get()).collect();
    assert_eq!(numbers, [9, 8]);

    // Every page full and newer than the time: the client stops at its
    // pages, and the read is cut where it failed on every pass before.
    let pages = usize::try_from(MERGED_PAGES_MAX).unwrap();
    let fake = fake_github::start(fake_github::Script {
        pulls: vec![pull(1); pages * 100],
        ..fake_github::Script::default()
    });
    let mut host = site(&rt, &fake).code_host(&agent, ENGINEER).unwrap();
    assert_eq!(
        host.changes(&merged_since_0(), bound).err(),
        Some(Outcome::Unread(Unread::Cut))
    );
    let reports = host.take_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].port, PortName::CodeHost);
    assert_eq!(reports[0].outcome, Outcome::Unread(Unread::Cut));
}
