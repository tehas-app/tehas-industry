//! tehas-ports' laws of the release reads (slice 22a), run against the
//! adapter's handles over hand-made replays: anonymous reads of a public
//! project, a release's notes, the newest tags and releases, and the
//! bounds of the whole lists.

use std::num::NonZeroU32;

use serde_json::json;
use tehas_ports::{Actor, Bound, Scope, TagName, laws};

use super::super::code_host::recent::releases_path;
use super::super::code_host::whole::{latest_path, tags_path};
use super::super::replay::Step;
use super::C;
use super::REPO_PATH;
use super::host_writes::{host_site, tag_step, writes};
use super::issues::{WEB, all_played, status};
use super::p3_reads::{tag, tags_page, tags_q};
use super::reads::{Q, ok, ours, played};
use super::release_reads::{
    AT, STORAGE, asset_q, at, bytes, file, get, moved, release, releases_page, rest_tag, tag_name,
    tarball_q,
};
use super::writes::rest;

fn ok_law(law: laws::Law) {
    if let Err(broken) = law {
        panic!("{}: {}", broken.law, broken.what);
    }
}

#[test]
fn an_anonymous_handle_reads_public_releases_and_writes_nothing() {
    // No credential goes with any request.
    let p = played(vec![
        get(
            releases_path("acme", "web", 100, 1),
            false,
            ok(&format!("[{}]", release())),
        ),
        get(latest_path("acme", "web"), false, ok(&release())),
        get(
            tags_path("acme", "web", 100, 1),
            false,
            ok(&format!("[{}]", rest_tag("v1.3.0", AT))),
        ),
        tag_step("v1.3.0", Some(AT)),
        releases_page(&[release()]),
        get(asset_q(), false, moved(&format!("{STORAGE}/f/9"))),
        get(format!("{STORAGE}/f/9"), false, bytes()),
        get(tarball_q(), false, moved(&format!("{STORAGE}/t"))),
        get(format!("{STORAGE}/t"), false, bytes()),
    ]);
    ok_law(laws::anonymous::reads_public_releases_and_writes_nothing(
        p.site.as_ref(),
        C,
        &tag_name(),
        &file(),
        &at(),
        100,
    ));
    p.all_asked();
}

/// The latest release is the one GitHub marks latest (`releases/latest`),
/// though a newer one is published (tehas#3251's law). The adapter reads
/// GitHub's own mark, so the replay is that one answer.
#[test]
fn law_the_marked_release_is_the_latest() {
    let p = played(vec![
        Q::Get(latest_path("acme", "web")).step(ok(&release())),
    ]);
    let mut h = p.code_host(&ours());
    ok_law(laws::code_host::the_marked_release_is_the_latest(
        h.as_mut(),
        &tag_name(),
    ));
    p.all_asked();
}

/// A release made as the fixture's law makes it, and GitHub's answers.
fn made(id: u64, tag: &str, notes: &str) -> Vec<Step> {
    let body = format!(
        r#"{{"id":{id},"tag_name":"{tag}","name":"{tag}","draft":false,"prerelease":false,"published_at":"2026-11-21T12:00:00Z","body":{},"html_url":"{WEB}/releases/tag/{tag}","assets":[]}}"#,
        json!(notes)
    );
    vec![
        tag_step(tag, Some(AT)),
        releases_page(&[]),
        rest(
            "POST",
            format!("{REPO_PATH}/releases"),
            Some(
                json!({ "tag_name": tag, "name": tag, "body": notes, "draft": false, "prerelease": false })
                    .to_string(),
            ),
            status(201, &body),
        ),
        releases_page(&[body]),
    ]
}

#[test]
fn a_release_gives_its_notes() {
    let mut steps = made(81, "v2.0.0", "What changed.");
    steps.extend(made(82, "v2.0.1", ""));
    let (site, player) = host_site(steps, &[]);
    let mut h = writes(&site, Scope::Full);
    ok_law(laws::code_host::a_release_gives_its_notes(
        h.as_mut(),
        &TagName::new("v2.0.0").unwrap(),
        &TagName::new("v2.0.1").unwrap(),
    ));
    all_played(&player);
    // GitHub's null body reads as no notes too.
    let none = release().replace(r#""body":"""#, r#""body":null"#);
    let p = played(vec![releases_page(&[none])]);
    let read = p
        .code_host(&ours())
        .release(&tag_name())
        .expect("the release");
    assert_eq!(read.notes, "");
}

/// The fixture's three releases, newest made first, as GitHub lists them.
fn three_releases() -> String {
    let r = |id: u64, tag: &str| super::host_writes::release_json(id, tag, false, "");
    format!("[{},{},{}]", r(3, "v1.2.0"), r(2, "v1.1.0"), r(1, "v1.0.0"))
}

fn three_tags() -> Vec<String> {
    vec![
        tag("v1.2.0", AT, "2026-11-22T10:00:00Z", true),
        tag("v1.1.0", AT, "2026-11-12T10:00:00Z", false),
        tag("v1.0.0", AT, "2026-11-02T10:00:00Z", false),
    ]
}

#[test]
fn recent_tags_and_releases_are_newest_first() {
    let t = three_tags();
    let p = played(vec![
        tags_q(3, None).step(ok(&tags_page(3, None, &t))),
        // `recent_tags` reads the whole list and sorts it by when each tag
        // was made (slice 15).
        tags_q(tehas_ports::ALL_MAX.get(), None).step(ok(&tags_page(3, None, &t))),
        Q::Get(releases_path("acme", "web", 4, 1)).step(ok(&three_releases())),
        Q::Get(releases_path("acme", "web", 3, 1)).step(ok(&three_releases())),
    ]);
    let mut h = p.code_host(&ours());
    ok_law(laws::code_host::recent_tags_and_releases_are_newest_first(
        h.as_mut(),
        NonZeroU32::new(2).unwrap(),
        Bound::new(3).unwrap(),
        &TagName::new("v1.2.0").unwrap(),
    ));
    p.all_asked();
}

#[test]
fn releases_past_the_bound_are_unread() {
    let p = played(vec![
        Q::Get(releases_path("acme", "web", 4, 1)).step(ok(&three_releases())),
        Q::Get(releases_path("acme", "web", 3, 1)).step(ok(&three_releases())),
    ]);
    let mut h = p.code_host(&ours());
    ok_law(laws::lists::past_the_bound_is_unread(|b| h.releases(b), 3));
    p.all_asked();
}

#[test]
fn tags_past_the_bound_are_unread() {
    let t = three_tags();
    let p = played(vec![
        tags_q(3, None).step(ok(&tags_page(3, None, &t))),
        tags_q(2, None).step(ok(&tags_page(3, Some("t2"), &t[..2]))),
    ]);
    let mut h = p.code_host(&ours());
    ok_law(laws::lists::past_the_bound_is_unread(|b| h.tags(b), 3));
    p.all_asked();
    // An anonymous read of REST's list holds the same law.
    let rest: Vec<String> = ["v1.2.0", "v1.1.0", "v1.0.0"]
        .iter()
        .map(|n| rest_tag(n, AT))
        .collect();
    let page = format!("[{}]", rest.join(","));
    let p = played(vec![
        get(tags_path("acme", "web", 4, 1), false, ok(&page)),
        get(tags_path("acme", "web", 3, 1), false, ok(&page)),
    ]);
    let mut h = p.code_host(&Actor::Anonymous);
    ok_law(laws::lists::past_the_bound_is_unread(|b| h.tags(b), 3));
    p.all_asked();
}
