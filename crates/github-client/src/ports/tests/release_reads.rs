//! Slice 22a's code host reads over hand-made replays: the whole lists of
//! tags and releases, the latest release, a release file and the tarball
//! at a commit. Each request is pinned as the adapter sends it, with
//! whether a credential went with it, so the redirect rule is checked on
//! the wire: the token goes only to the origin a download started at,
//! never to the storage host it is led to, `https` is never led to
//! `http`, and the hops are bounded.

use tehas_ports::{
    ALL_MAX, Actor, Bound, CommitId, FileName, Outcome, Pool, Secret, TagName, Unread,
};

use super::super::code_host::download::{asset_path, tarball_path};
use super::super::code_host::recent::releases_path;
use super::super::code_host::whole::{latest_path, tags_path};
use super::super::replay::{Exchange, Heard, Recorder, Step};
use super::super::wire::{Ask, Fault, Hop, Live, REDIRECTS_MAX, Wire, hop, origin, whole_url};
use super::REPO_PATH;
use super::host_writes::{release_json, soon};
use super::issues::{WEB, status, with_headers};
use super::p3_reads::{tag, tags_page, tags_q};
use super::reads::{Played, Q, Read, every_failure, ok, ours, played, sample};
use crate::{Answer, Bytes, HeaderMap, HeaderValue, Method};

pub(super) const AT: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";
/// GitHub's API root, which a played site's requests start at.
pub(super) const API: &str = crate::API;
/// A storage host, as GitHub's redirect names one.
pub(super) const STORAGE: &str = "https://storage.example";
pub(super) const BYTES: &[u8] = b"tarball";

pub(super) fn tag_name() -> TagName {
    TagName::new("v1.3.0").unwrap()
}

pub(super) fn file() -> FileName {
    FileName::new("web.tar.gz").unwrap()
}

pub(super) fn at() -> CommitId {
    CommitId::new(AT).unwrap()
}

/// A release file as GitHub's REST answers it.
pub(super) fn asset(id: u64, name: &str, size: usize) -> String {
    format!(r#"{{"id":{id},"name":"{name}","size":{size}}}"#)
}

/// The fixture's release: v1.3.0, published, holding `web.tar.gz`.
pub(super) fn release() -> String {
    release_json(77, "v1.3.0", false, &asset(9, "web.tar.gz", BYTES.len()))
}

/// The first page of releases as `release` and `download` read it.
pub(super) fn releases_page(releases: &[String]) -> Step {
    Q::Get(releases_path("acme", "web", 100, 1)).step(ok(&format!("[{}]", releases.join(","))))
}

/// A GET of `path` that a credential went with, or not.
pub(super) fn get(path: String, bearer: bool, answer: Heard) -> Step {
    Step::Asked(Exchange {
        method: "GET".to_owned(),
        path,
        body: None,
        tag: None,
        bearer: Some(bearer),
        answer,
    })
}

/// A redirect to `location`.
pub(super) fn moved(location: &str) -> Heard {
    with_headers(302, "", &[("location", location.to_owned())])
}

/// The bytes `BYTES`, as storage answers them.
pub(super) fn bytes() -> Heard {
    ok(std::str::from_utf8(BYTES).unwrap())
}

pub(super) fn asset_q() -> String {
    asset_path("acme", "web", 9)
}

pub(super) fn tarball_q() -> String {
    tarball_path("acme", "web", &at())
}

/// The download of the fixture's file by `by`, into a new writer.
fn download(p: &Played, by: &Actor, limit: u64) -> (Result<(), Outcome>, Vec<u8>) {
    let mut sink = Vec::new();
    let got = p
        .code_host(by)
        .download(&tag_name(), &file(), limit, &mut sink);
    (got, sink)
}

fn archive(p: &Played, limit: u64) -> (Result<(), Outcome>, Vec<u8>) {
    let mut sink = Vec::new();
    let got = p.code_host(&ours()).archive(&at(), limit, &mut sink);
    (got, sink)
}

fn malformed() -> Result<(), Outcome> {
    Err(Outcome::Unread(Unread::Malformed))
}

// ----- the redirect rule, on the wire -----

#[test]
fn a_release_file_is_led_to_storage_with_no_credential() {
    let p = played(vec![
        releases_page(&[release()]),
        get(asset_q(), true, moved(&format!("{STORAGE}/f/9?sig=abc"))),
        // The signed query is kept cut, as a recording keeps it.
        get(format!("{STORAGE}/f/9?<scrubbed>"), false, bytes()),
    ]);
    let (got, sink) = download(&p, &ours(), 100);
    assert_eq!(got, Ok(()));
    assert_eq!(sink, BYTES);
    p.all_asked();
    // Storage spends no budget of GitHub's: two calls, not three.
    assert_eq!(p.calls(Pool::Calls), 2);
}

#[test]
fn a_hop_on_the_same_origin_keeps_the_credential() {
    let there = format!("{REPO_PATH}/releases/assets/9/bytes");
    for location in [there.clone(), format!("{API}{there}")] {
        let p = played(vec![
            releases_page(&[release()]),
            get(asset_q(), true, moved(&location)),
            get(there.clone(), true, bytes()),
        ]);
        let (got, sink) = download(&p, &ours(), 100);
        assert_eq!(got, Ok(()), "{location}");
        assert_eq!(sink, BYTES);
        p.all_asked();
    }
}

#[test]
fn a_hop_from_storage_back_to_the_site_takes_the_credential_again() {
    let back = format!("{REPO_PATH}/tarball/again");
    let p = played(vec![
        get(tarball_q(), true, moved(&format!("{STORAGE}/t"))),
        get(
            format!("{STORAGE}/t"),
            false,
            moved(&format!("{API}{back}")),
        ),
        get(back, true, bytes()),
    ]);
    assert_eq!(archive(&p, 100), (Ok(()), BYTES.to_vec()));
    p.all_asked();
}

#[test]
fn https_is_never_led_to_http_nor_off_the_web() {
    for location in [
        "http://storage.example/f",
        "ftp://storage.example/f",
        "//storage.example/f",
        "not an address",
    ] {
        let p = played(vec![
            releases_page(&[release()]),
            get(asset_q(), true, moved(location)),
        ]);
        let (got, sink) = download(&p, &ours(), 100);
        assert_eq!(got, malformed(), "{location}");
        assert!(sink.is_empty());
        p.all_asked();
    }
    // A redirect that names no target is no answer either.
    let p = played(vec![get(tarball_q(), true, status(302, ""))]);
    assert_eq!(archive(&p, 100), (malformed(), Vec::new()));
    p.all_asked();
}

#[test]
fn past_the_most_redirects_a_download_stops() {
    let hops = |n: usize| -> Vec<Step> {
        let mut steps = vec![get(tarball_q(), true, moved(&format!("{STORAGE}/1")))];
        for i in 1..n {
            steps.push(get(
                format!("{STORAGE}/{i}"),
                false,
                moved(&format!("{STORAGE}/{}", i + 1)),
            ));
        }
        steps
    };
    // Exactly the most: the last hop answers.
    let mut steps = hops(REDIRECTS_MAX);
    steps.push(get(format!("{STORAGE}/{REDIRECTS_MAX}"), false, bytes()));
    let p = played(steps);
    assert_eq!(archive(&p, 100), (Ok(()), BYTES.to_vec()));
    p.all_asked();
    // One more: stopped, with no request past it.
    let p = played(hops(REDIRECTS_MAX + 1));
    assert_eq!(archive(&p, 100), (malformed(), Vec::new()));
    p.all_asked();
}

#[test]
fn the_hop_rule_as_a_function() {
    let start = format!("{API}{REPO_PATH}/tarball/x");
    let cases = [
        (
            start.as_str(),
            "/a?b=c",
            Some(("https://api.github.com/a?b=c", true)),
        ),
        (
            start.as_str(),
            "https://API.github.com/a",
            Some(("https://API.github.com/a", true)),
        ),
        (
            start.as_str(),
            "https://storage.example/x",
            Some(("https://storage.example/x", false)),
        ),
        // Another port is another origin.
        (
            start.as_str(),
            "https://api.github.com:8443/a",
            Some(("https://api.github.com:8443/a", false)),
        ),
        (start.as_str(), "http://storage.example/x", None),
        (start.as_str(), "//storage.example/x", None),
        (start.as_str(), "ftp://storage.example/x", None),
        // A path from storage stays on storage.
        (
            "https://storage.example/x",
            "/y",
            Some(("https://storage.example/y", false)),
        ),
    ];
    for (from, location, want) in cases {
        let want = want.map(|(url, credential)| Hop {
            url: url.to_owned(),
            credential,
        });
        assert_eq!(hop(&start, from, location), want, "{from} {location}");
    }
    // A stand-in on http may hop on http, never to another host with the
    // credential.
    let local = "http://127.0.0.1:1/a";
    assert_eq!(
        hop(local, local, "http://127.0.0.1:2/b").map(|h| h.credential),
        Some(false)
    );
    assert_eq!(origin("mailto:x@example.com"), None);
}

#[test]
fn a_whole_url_on_the_sites_origin_is_built_and_one_elsewhere_only_bare() {
    assert_eq!(whole_url(API, &format!("{API}/x")), Ok(format!("{API}/x")));
    assert_eq!(
        whole_url(API, "https://api.github.com.example/x"),
        Err(Fault::Unbuilt)
    );
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let wire = Wire::Live(Live {
        http: crate::Http::new("industry-test"),
        api: "http://127.0.0.1:1".to_owned(),
        rt: rt.handle().clone(),
    });
    // With a credential, a host that is not the site's is never asked.
    let mut ask = Ask::new(Method::GET, "http://127.0.0.1:10/x");
    ask.token = Some(Secret::new("ghs_nottobesent"));
    assert_eq!(wire.send(&ask, soon()).map(|_| ()), Err(Fault::Unbuilt));
    // With none, it is: and no one listens there.
    let ask = Ask::new(Method::GET, "http://127.0.0.1:10/x");
    assert_ne!(wire.send(&ask, soon()).map(|_| ()), Err(Fault::Unbuilt));
}

#[test]
fn a_recording_keeps_a_hop_to_storage_cut_and_says_no_credential_went() {
    let recorder = Recorder::new();
    let ask = Ask::new(Method::GET, format!("{STORAGE}/f/9?X-Amz-Signature=abc"));
    let mut headers = HeaderMap::new();
    headers.insert(
        "location",
        HeaderValue::from_static("https://storage.example/g?sig=1"),
    );
    let answer = Answer {
        status: 302,
        headers,
        body: Bytes::new(),
    };
    recorder.record(&ask, &Ok(answer));
    let recording = recorder.recording("hops");
    let Some(Step::Asked(ex)) = recording.steps.first() else {
        panic!("a step");
    };
    assert_eq!(ex.path, format!("{STORAGE}/f/9?<scrubbed>"));
    assert_eq!(ex.bearer, Some(false));
    let Heard::Answer { headers, .. } = &ex.answer else {
        panic!("an answer");
    };
    assert_eq!(
        headers,
        &[("location".to_owned(), format!("{STORAGE}/g?<scrubbed>"))]
    );
}

// ----- the limit -----

#[test]
fn a_file_past_the_limit_is_too_large_and_nothing_is_written() {
    let too_large = Err(Outcome::Unread(Unread::TooLarge));
    // GitHub says it is past the limit: no download at all.
    let p = played(vec![releases_page(&[release()])]);
    assert_eq!(download(&p, &ours(), 6), (too_large.clone(), Vec::new()));
    p.all_asked();
    // GitHub said less than storage gives: stopped at the limit.
    let small = release_json(77, "v1.3.0", false, &asset(9, "web.tar.gz", 3));
    let p = played(vec![
        releases_page(&[small]),
        get(asset_q(), true, moved(&format!("{STORAGE}/f"))),
        get(format!("{STORAGE}/f"), false, bytes()),
    ]);
    assert_eq!(download(&p, &ours(), 5), (too_large.clone(), Vec::new()));
    p.all_asked();
    // The limit itself is within it.
    let p = played(vec![get(tarball_q(), true, bytes())]);
    assert_eq!(archive(&p, BYTES.len() as u64), (Ok(()), BYTES.to_vec()));
    let p = played(vec![
        get(tarball_q(), true, moved(&format!("{STORAGE}/t"))),
        get(format!("{STORAGE}/t"), false, bytes()),
    ]);
    assert_eq!(archive(&p, BYTES.len() as u64 - 1), (too_large, Vec::new()));
    p.all_asked();
}

#[test]
fn a_file_of_another_size_than_github_says_is_not_written() {
    let said = release_json(77, "v1.3.0", false, &asset(9, "web.tar.gz", 6));
    let p = played(vec![
        releases_page(&[said]),
        get(asset_q(), true, moved(&format!("{STORAGE}/f"))),
        get(format!("{STORAGE}/f"), false, bytes()),
    ]);
    assert_eq!(download(&p, &ours(), 100), (malformed(), Vec::new()));
    p.all_asked();
}

// ----- not found -----

#[test]
fn no_such_tag_file_or_commit_is_not_found() {
    let not_found = Err(Outcome::NotFound);
    let other = release_json(78, "v1.2.0", false, &asset(8, "web.tar.gz", 7));
    let empty = release_json(77, "v1.3.0", false, "");
    for page in [vec![other], vec![empty]] {
        let p = played(vec![releases_page(&page)]);
        assert_eq!(download(&p, &ours(), 100), (not_found.clone(), Vec::new()));
        p.all_asked();
    }
    let p = played(vec![
        releases_page(&[release()]),
        get(asset_q(), true, status(404, r#"{"message":"Not Found"}"#)),
    ]);
    assert_eq!(download(&p, &ours(), 100), (not_found.clone(), Vec::new()));
    p.all_asked();
    let p = played(vec![get(
        tarball_q(),
        true,
        status(404, r#"{"message":"Not Found"}"#),
    )]);
    assert_eq!(archive(&p, 100), (not_found, Vec::new()));
    p.all_asked();
}

/// The adapter answers GitHub's own latest marker (`releases/latest`): the
/// release marked latest, else the newest made that is published and no
/// prerelease. tehas's World holds a mark too (`World::mark_latest`) and,
/// without one, takes the newest by its time of publication; the two
/// differ only for a release published after a newer one was made (the
/// lead's ruling on #1713).
#[test]
fn the_latest_release_is_none_when_the_project_has_none() {
    let not_found = status(404, r#"{"message":"Not Found"}"#);
    let p = played(vec![
        Q::Get(latest_path("acme", "web")).step(not_found.clone()),
        Q::Get(REPO_PATH.to_owned()).step(ok(sample!("repo.json"))),
    ]);
    assert_eq!(p.code_host(&ours()).latest_release(), Ok(None));
    p.all_asked();
    // The project itself not seen: not found, not none.
    let p = played(vec![
        Q::Get(latest_path("acme", "web")).step(not_found.clone()),
        Q::Get(REPO_PATH.to_owned()).step(not_found),
    ]);
    assert_eq!(
        p.code_host(&ours()).latest_release(),
        Err(Outcome::NotFound)
    );
    p.all_asked();
    let p = played(vec![
        Q::Get(latest_path("acme", "web")).step(ok(&release())),
    ]);
    let latest = p
        .code_host(&ours())
        .latest_release()
        .expect("read")
        .expect("a release");
    assert_eq!(latest.tag, tag_name());
    assert_eq!(latest.link.as_str(), format!("{WEB}/releases/tag/v1.3.0"));
    p.all_asked();
    // A draft or a prerelease answered as the latest does not agree.
    let draft = release_json(77, "v1.3.0", true, "");
    let p = played(vec![Q::Get(latest_path("acme", "web")).step(ok(&draft))]);
    assert_eq!(
        p.code_host(&ours()).latest_release(),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

// ----- the whole lists -----

/// A tag as GitHub's REST list answers it.
pub(super) fn rest_tag(name: &str, commit: &str) -> String {
    format!(r#"{{"name":"{name}","commit":{{"sha":"{commit}","url":"x"}}}}"#)
}

#[test]
fn tags_are_whole_from_graphql_and_from_rest_for_an_anonymous_read() {
    let nodes = vec![
        tag("v1.3.0", AT, "2026-11-22T10:00:00Z", true),
        tag("v1.2.0", AT, "2026-11-01T10:00:00Z", false),
    ];
    let p = played(vec![
        tags_q(1000, None).step(ok(&tags_page(2, None, &nodes))),
    ]);
    let tags = p.code_host(&ours()).tags(ALL_MAX).expect("the tags");
    assert_eq!(tags.items().len(), 2);
    assert!(tags.items()[0].annotated && tags.items()[0].at.is_some());
    p.all_asked();
    let p = played(vec![get(
        tags_path("acme", "web", 100, 1),
        false,
        ok(&format!(
            "[{},{}]",
            rest_tag("v1.3.0", AT),
            rest_tag("v1.2.0", AT)
        )),
    )]);
    let tags = p
        .code_host(&Actor::Anonymous)
        .tags(ALL_MAX)
        .expect("the tags");
    let names: Vec<&str> = tags.items().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["v1.3.0", "v1.2.0"]);
    assert_eq!(tags.items()[0].commit, at());
    assert!(tags.items()[0].at.is_none() && !tags.items()[0].annotated);
    p.all_asked();
}

#[test]
fn a_full_page_of_rest_tags_reads_the_next() {
    let page: Vec<String> = (0..3).map(|i| rest_tag(&format!("v1.{i}"), AT)).collect();
    let p = played(vec![get(
        tags_path("acme", "web", 3, 1),
        false,
        ok(&format!("[{}]", page[..2].join(","))),
    )]);
    // Bound 2 asks 3 a page: a short page of 2 is whole.
    let bound = Bound::new(2).unwrap();
    assert_eq!(
        p.code_host(&Actor::Anonymous)
            .tags(bound)
            .map(|t| t.items().len()),
        Ok(2)
    );
    p.all_asked();
    // At 100 and more a page is GitHub's most, and a full one reads on.
    let hundred: Vec<String> = (0..100).map(|i| rest_tag(&format!("v{i}"), AT)).collect();
    let p = played(vec![
        get(
            tags_path("acme", "web", 100, 1),
            false,
            ok(&format!("[{}]", hundred.join(","))),
        ),
        get(
            tags_path("acme", "web", 100, 2),
            false,
            ok(&format!("[{}]", page[0])),
        ),
    ]);
    let bound = Bound::new(200).unwrap();
    assert_eq!(
        p.code_host(&Actor::Anonymous)
            .tags(bound)
            .map(|t| t.items().len()),
        Ok(101)
    );
    p.all_asked();
    // A tag read twice does not agree.
    let p = played(vec![get(
        tags_path("acme", "web", 100, 1),
        false,
        ok(&format!("[{},{}]", page[0], page[0])),
    )]);
    assert_eq!(
        p.code_host(&Actor::Anonymous).tags(ALL_MAX).map(|_| ()),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

#[test]
fn releases_are_whole_drafts_among_them() {
    let draft = release_json(78, "v1.4.0", true, "");
    let p = played(vec![
        Q::Get(releases_path("acme", "web", 100, 1)).step(ok(&format!("[{draft},{}]", release()))),
    ]);
    let releases = p
        .code_host(&ours())
        .releases(ALL_MAX)
        .expect("the releases");
    let tags: Vec<&str> = releases.items().iter().map(|r| r.tag.as_str()).collect();
    assert_eq!(tags, ["v1.4.0", "v1.3.0"]);
    assert!(releases.items()[0].draft);
    assert_eq!(releases.items()[1].files[0].name, file());
    p.all_asked();
}

// ----- every failure -----

#[test]
fn every_release_read_fails_as_its_named_outcome_on_each_request() {
    let storage = format!("{STORAGE}/f/9");
    let reads = [
        Read {
            name: "releases",
            steps: vec![(
                Q::Get(releases_path("acme", "web", 100, 1)),
                ok(&format!("[{}]", release())),
            )],
            run: |p| p.code_host(&ours()).releases(ALL_MAX).map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "latest release",
            steps: vec![(Q::Get(latest_path("acme", "web")), ok(&release()))],
            run: |p| p.code_host(&ours()).latest_release().map(|_| ()),
            // A 404 asks after the project: the test above.
            unlike: vec![(0, "404")],
        },
        Read {
            name: "tags",
            steps: vec![(
                tags_q(1000, None),
                ok(&tags_page(
                    1,
                    None,
                    &[tag("v1.3.0", AT, "2026-11-22T10:00:00Z", false)],
                )),
            )],
            run: |p| p.code_host(&ours()).tags(ALL_MAX).map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "download",
            steps: vec![
                (
                    Q::Get(releases_path("acme", "web", 100, 1)),
                    ok(&format!("[{}]", release())),
                ),
                (Q::Get(asset_q()), moved(&storage)),
                (Q::Get(storage.clone()), bytes()),
            ],
            run: |p| download(p, &ours(), 100).0,
            // Storage's answers are its own (`storage_answers_in_its_own_terms`);
            // a body that is not JSON is the file.
            unlike: vec![
                (2, "401"),
                (2, "403 limit"),
                (2, "429"),
                (2, "malformed"),
                (1, "malformed"),
            ],
        },
    ];
    for read in &reads {
        every_failure(read);
    }
}

#[test]
fn storage_answers_in_its_own_terms() {
    let server = Outcome::Unavailable {
        why: tehas_ports::Passing::Server,
        sent: tehas_ports::Sent::Maybe,
    };
    for (code, want) in [
        (401, Outcome::Forbidden),
        (403, Outcome::Forbidden),
        (404, Outcome::NotFound),
        (410, Outcome::NotFound),
        (429, server.clone()),
        (503, server),
        (418, Outcome::Unread(Unread::Malformed)),
    ] {
        let p = played(vec![
            get(tarball_q(), true, moved(&format!("{STORAGE}/t"))),
            get(format!("{STORAGE}/t"), false, status(code, "")),
        ]);
        assert_eq!(archive(&p, 100), (Err(want), Vec::new()), "{code}");
        p.all_asked();
        assert!(p.token_kept(), "{code}");
    }
}
