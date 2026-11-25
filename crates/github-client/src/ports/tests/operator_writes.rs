//! The operator's arm of the code host's writes: a change's title and
//! marks alone (the millwright's `titles`, slice 16). A new change, which
//! slice 22b allowed for the fleet's pull request until slice 23's
//! preparation took it back, a merge, a tag, a release and every other
//! write are refused before any request.

use std::sync::Arc;

use tehas_ports::{
    Actor, Body, CodeHostWrites, MarkerEdit, MergeHow, NewChange, NewRelease, Outcome, Secret,
    Status, StatusState, TagName,
};

use super::super::replay::{Player, Recording, Step};
use super::super::site::{GitHub, Options};
use super::host_writes::{branch, commit, no, sha, soon};
use super::issues::all_played;
use super::{C, REPO, keyring};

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

/// A new change is not the operator's: `Forbidden` before any request,
/// so nothing reaches GitHub, whatever their standing there.
#[test]
fn the_operators_new_change_is_refused_with_nothing_sent() {
    let (site, player) = operator_site(Vec::new());
    assert_eq!(
        writes(&site).open_change(&new_change()).map(|_| ()),
        Err(Outcome::Forbidden)
    );
    all_played(&player);
}

/// A merge, a tag and a release are never the operator's here, nor any
/// other write a tool does not need (a change's title and marks are
/// slice 16's `titles`): `Forbidden` with nothing sent.
#[test]
fn every_other_write_of_the_operator_is_refused_with_nothing_sent() {
    let (site, player) = operator_site(Vec::new());
    let mut h = writes(&site);
    let head = commit(&sha(0xc1));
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
    assert_eq!(h.comment_change(no(3), "x", &[]).map(|_| ()), forbidden);
    assert_eq!(
        h.edit_change(no(3), None, Some("a body"), &MarkerEdit::default())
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
