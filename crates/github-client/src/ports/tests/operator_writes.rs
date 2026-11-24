//! The operator's arm of the code host's writes (slice 22b): the fleet's
//! laptop tool opens its pull request as `Actor::Operator`, with the
//! operator's own credential, and their standing on GitHub decides it as a
//! person's does: GitHub's refusal is the answer. Every other write stays
//! refused before any request, a merge, a tag and a release above all.

use std::sync::Arc;

use serde_json::json;
use tehas_ports::{
    Actor, Body, ChangeFilter, ChangeStates, CodeHostWrites, Mark, MarkName, MarkerEdit, MergeHow,
    NewChange, NewRelease, Outcome, Passing, Refusal, Secret, Sent, Status, StatusState, TagName,
};

use super::super::replay::{Exchange, Heard, Player, Recording, Step};
use super::super::site::{GitHub, Options};
use super::code_host_reads::{changes_q, page, pr, who};
use super::host_writes::{branch, commit, no, opened, sha, soon};
use super::issues::{all_played, status};
use super::reads::ok;
use super::{C, REPO, REPO_PATH, keyring};

/// A site of the operator's tool that plays `steps`: no App key, so
/// nothing of the factory's is minted.
fn operator_site(steps: Vec<Step>) -> (Arc<GitHub>, Arc<Player>) {
    let player = Arc::new(Player::new(Recording {
        fixture: "acme/web: the operator's writes".to_owned(),
        steps,
    }));
    let (keyring, _) = keyring();
    let mut options = Options::new("industry-test", REPO, keyring);
    options.operator = Some(Secret::new("gho_theoperators"));
    options.play = Some(Arc::clone(&player));
    (GitHub::new(options).expect("a playing site"), player)
}

fn writes(site: &GitHub) -> Box<dyn CodeHostWrites + Send> {
    site.code_host_writes_until(&Actor::Operator, C, soon())
        .expect("the operator's writes handle")
}

fn new_change() -> NewChange {
    NewChange {
        head: branch("industry-fleet/move"),
        base: branch("main"),
        title: "Move the factories".to_owned(),
        body: Body::Text("Moved.".to_owned()),
        draft: false,
        closes: Vec::new(),
    }
}

/// The pull request asked of GitHub, with a credential, answered `answer`.
fn open_step(answer: Heard) -> Step {
    Step::Asked(Exchange {
        method: "POST".to_owned(),
        path: format!("{REPO_PATH}/pulls"),
        body: Some(
            json!({ "title": "Move the factories", "head": "industry-fleet/move", "base": "main", "body": "Moved.", "draft": false })
                .to_string(),
        ),
        tag: None,
        bearer: Some(true),
        answer,
    })
}

#[test]
fn the_operator_opens_a_change_with_their_own_credential() {
    let (site, player) = operator_site(vec![open_step(opened(12, &sha(0xc1)))]);
    let posted = writes(&site).open_change(&new_change()).expect("opened");
    assert_eq!(posted.id, no(12));
    all_played(&player);
}

/// Their standing decides, as a person's: GitHub's refusal is the answer,
/// a credential it no longer takes is `SignedOut`, and the request is
/// sent once.
#[test]
fn githubs_answer_to_the_operator_decides() {
    for (answer, outcome) in [
        (
            status(403, r#"{"message":"Resource not accessible"}"#),
            Outcome::Forbidden,
        ),
        (
            status(401, r#"{"message":"Bad credentials"}"#),
            Outcome::SignedOut,
        ),
        (
            status(
                422,
                r#"{"message":"Validation Failed","errors":[{"message":"A pull request already exists for acme:industry-fleet/move."}]}"#,
            ),
            Outcome::Refused(Refusal::Exists),
        ),
    ] {
        let (site, player) = operator_site(vec![open_step(answer)]);
        assert_eq!(writes(&site).open_change(&new_change()), Err(outcome));
        all_played(&player);
    }
}

/// The open pull requests on the change's head, read with the operator's
/// own credential, answered with `nodes`.
fn opened_read_step(nodes: &[String]) -> Step {
    let filter = ChangeFilter {
        states: ChangeStates::Open,
        head: Some(branch("industry-fleet/move")),
        ..Default::default()
    };
    let Step::Asked(mut asked) =
        changes_q(&filter, None).step(ok(&page(nodes.len() as u64, None, nodes, None)))
    else {
        unreachable!("a question is one step")
    };
    asked.bearer = Some(true);
    Step::Asked(asked)
}

/// The pull request the operator's POST opened, as the read finds it.
fn the_opened_change() -> String {
    pr(12, "OPEN", &[], &who("User", "the-operator", 101))
        .replace(r#""title":"Change 12""#, r#""title":"Move the factories""#)
        .replace(
            r#""headRefName":"feature-12""#,
            r#""headRefName":"industry-fleet/move""#,
        )
}

/// A pull request the operator's POST may have opened is settled by a read
/// with their own credential: found, it is opened; not found, the outcome
/// stays. Either way the POST is sent once.
#[test]
fn an_operators_change_that_may_have_opened_is_settled_by_a_read() {
    let lost = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    let (site, player) = operator_site(vec![
        open_step(status(502, "")),
        opened_read_step(&[the_opened_change()]),
    ]);
    let posted = writes(&site).open_change(&new_change()).expect("opened");
    assert_eq!(posted.id, no(12));
    all_played(&player);

    let (site, player) = operator_site(vec![open_step(status(502, "")), opened_read_step(&[])]);
    assert_eq!(writes(&site).open_change(&new_change()), Err(lost));
    all_played(&player);
}

/// A merge, a tag and a release are never the operator's here, nor any
/// other write a tool does not need: `Forbidden` with nothing sent.
#[test]
fn every_other_write_of_the_operator_is_refused_with_nothing_sent() {
    let (site, player) = operator_site(Vec::new());
    let mut h = writes(&site);
    let head = commit(&sha(0xc1));
    let mark = Mark::Project(MarkName::new("area-docs").unwrap());
    let tag = TagName::new("v1.0.0").unwrap();
    let forbidden = Err(Outcome::Forbidden);
    assert_eq!(h.merge(no(3), &head, MergeHow::Merge), forbidden);
    assert_eq!(h.tag(&tag, &head), forbidden);
    let release = NewRelease {
        tag: tag.clone(),
        title: "v1.0.0".to_owned(),
        notes: Body::Text(String::new()),
        draft: false,
        prerelease: false,
    };
    assert_eq!(h.new_release(&release).map(|_| ()), forbidden);
    assert_eq!(h.close_change(no(3)), forbidden);
    assert_eq!(h.mark_change(no(3), &mark), forbidden);
    assert_eq!(h.unmark_change(no(3), &mark), forbidden);
    assert_eq!(h.comment_change(no(3), "x", &[]).map(|_| ()), forbidden);
    assert_eq!(
        h.edit_change(no(3), Some("t"), None, &MarkerEdit::default())
            .map(|_| ()),
        forbidden
    );
    let st = Status {
        name: "industry".to_owned(),
        state: StatusState::Passed,
        about: "ok".to_owned(),
        link: None,
    };
    assert_eq!(h.set_status(&head, &st), forbidden);
    all_played(&player);
}
