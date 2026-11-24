//! Slice 4's reads that ports P3 brought: the newest tags and releases, a
//! cite's link, a change author's relation, and P3's identity laws; and
//! slice 15's latest release, on the same list of releases.

use std::num::NonZeroU32;

use tehas_ports::{
    ALL_MAX, AccountId, Actor, At, BlueprintNo, ChangeNo, Cite, ItemName, Login, Mark, Outcome,
    Pool, ProjectName, Ref, Refusal, Relation, Standing, TicketKey, Unread, laws,
};

use super::super::code_host::{relation, releases_path, tags_ask};
use super::REPO_PATH;
use super::reads::{Q, Read, answer, every_failure, ok, ours, played, sample};

const C1: &str = "1111111111111111111111111111111111111111";
const C2: &str = "2222222222222222222222222222222222222222";

fn first(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

fn tags_q(want: u32, after: Option<(&str, u32)>) -> Q {
    let (query, mut ask) = tags_ask("acme", "web", want);
    if let Some((c, left)) = after {
        ask.next(c, left);
    }
    Q::ask(query, &ask)
}

/// A tag as GraphQL names it: lightweight on a commit, or annotated, its
/// tagger dating it `date`. A lightweight tag carries no date.
fn tag(name: &str, commit: &str, date: &str, annotated: bool) -> String {
    let c = format!(r#"{{"__typename":"Commit","oid":"{commit}"}}"#);
    let target = if annotated {
        format!(
            r#"{{"__typename":"Tag","oid":"9999999999999999999999999999999999999999","tagger":{{"date":"{date}"}},"target":{c}}}"#
        )
    } else {
        c
    };
    format!(r#"{{"name":"{name}","target":{target}}}"#)
}

fn tags_page(total: u64, next: Option<&str>, nodes: &[String]) -> String {
    let info = match next {
        Some(c) => format!(r#"{{"hasNextPage":true,"endCursor":"{c}"}}"#),
        None => r#"{"hasNextPage":false,"endCursor":null}"#.to_owned(),
    };
    format!(
        r#"{{"data":{{"repository":{{"refs":{{"totalCount":{total},"pageInfo":{info},"nodes":[{}]}}}}}}}}"#,
        nodes.join(",")
    )
}

fn two_tags() -> Vec<String> {
    vec![
        tag("v2.0", C2, "2026-11-22T10:00:00Z", true),
        tag("v1.0", C1, "2026-11-01T10:00:00Z", false),
    ]
}

/// The whole list's first question, as `recent_tags` and `tags` ask it.
fn all_q(after: Option<(&str, u32)>) -> Q {
    tags_q(ALL_MAX.get(), after)
}

/// Three tags in GitHub's order, by their commits' dates: v2.0 annotated
/// on 2026-11-22, v1.0 lightweight, and v1.5 annotated on 2026-11-23 on
/// the oldest commit, so GitHub gives it last.
fn three_tags() -> Vec<String> {
    let mut all = two_tags();
    all.push(tag("v1.5", C1, "2026-11-23T10:00:00Z", true));
    all
}

#[test]
fn the_newest_tags_are_the_newest_made_with_more_exact() {
    let p = played(vec![all_q(None).step(ok(&tags_page(
        3,
        None,
        &three_tags(),
    )))]);
    let took = p
        .code_host(&ours())
        .recent_tags(first(2))
        .expect("the tags");
    assert!(took.more);
    let names: Vec<&str> = took.items.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        ["v1.5", "v2.0"],
        "a tag made lately on an old commit comes first, though GitHub gives it last"
    );
    assert!(took.items[1].annotated);
    assert_eq!(
        took.items[1].commit.as_str(),
        C2,
        "an annotated tag is peeled"
    );
    assert_eq!(
        took.items[1].at,
        Some(At::new(1_795_341_600)),
        "an annotated tag is made when its tagger dated it"
    );
    p.all_asked();
    assert_eq!(p.calls(Pool::Priced), 1);
    let all = played(vec![all_q(None).step(ok(&tags_page(
        3,
        None,
        &three_tags(),
    )))]);
    let took = all
        .code_host(&ours())
        .recent_tags(first(5))
        .expect("the tags");
    assert!(!took.more);
    let names: Vec<&str> = took.items.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["v1.5", "v2.0", "v1.0"], "the lightweight tag last");
    assert_eq!(
        took.items[2].at, None,
        "a lightweight tag has no time of its own, never its commit's"
    );
    let whole = played(vec![all_q(None).step(ok(&tags_page(
        3,
        None,
        &three_tags(),
    )))]);
    let tags = whole.code_host(&ours()).tags(ALL_MAX).expect("the tags");
    let names: Vec<&str> = tags.items().iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["v2.0", "v1.0", "v1.5"], "`tags` in GitHub's order");
}

/// An annotated tag made just now on an old commit is made now: the
/// answer asks no commit date, and a tag object with no tagger date does
/// not read.
#[test]
fn a_tags_time_is_its_taggers_never_its_commits() {
    let made_now = tag("v3.0", C1, "2026-11-24T10:00:00Z", true);
    let p = played(vec![all_q(None).step(ok(&tags_page(1, None, &[made_now])))]);
    let took = p.code_host(&ours()).recent_tags(first(1)).expect("the tag");
    assert_eq!(took.items[0].at, Some(At::new(1_795_514_400)));
    assert!(
        !tags_ask("acme", "web", 1).0.contains("committedDate"),
        "no commit's date is asked"
    );
    let undated = r#"{"name":"v3.0","target":{"__typename":"Tag","oid":"9999999999999999999999999999999999999999","tagger":{"date":null},"target":{"__typename":"Commit","oid":"1111111111111111111111111111111111111111"}}}"#;
    let p = played(vec![all_q(None).step(ok(&tags_page(
        1,
        None,
        &[undated.to_owned()],
    )))]);
    assert_eq!(
        p.code_host(&ours()).recent_tags(first(1)).map(|_| ()),
        Err(Outcome::Unread(Unread::Malformed))
    );
}

#[test]
fn tags_past_all_max_are_cut_after_one_question() {
    let p = played(vec![all_q(None).step(ok(&tags_page(
        u64::from(ALL_MAX.get()) + 1,
        Some("t100"),
        &two_tags(),
    )))]);
    assert_eq!(
        p.code_host(&ours()).recent_tags(first(1)).map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
    p.all_asked();
}

/// tehas's law over a replay whose newest made tag stands last in GitHub's
/// order: `recent_tags` and `recent_releases` are the newest first.
#[test]
fn the_newest_first_law_holds_with_a_tag_made_lately_on_an_old_commit() {
    let release = |id: u64, tag: &str| {
        format!(
            r#"{{"id":{id},"tag_name":"{tag}","name":"{tag}","draft":false,"prerelease":false,"published_at":"2026-11-20T10:00:00Z","html_url":"https://github.com/acme/web/releases/tag/{tag}","assets":[]}}"#
        )
    };
    let releases = format!(
        "[{},{},{}]",
        release(3, "v1.5"),
        release(2, "v2.0"),
        release(1, "v1.0")
    );
    let page = tags_page(3, None, &three_tags());
    let p = played(vec![
        all_q(None).step(ok(&page)),
        all_q(None).step(ok(&page)),
        Q::Get(releases_path("acme", "web", 100, 1)).step(ok(&releases)),
        Q::Get(releases_path("acme", "web", 3, 1)).step(ok(&releases)),
    ]);
    law(laws::code_host::recent_tags_and_releases_are_newest_first(
        &mut *p.code_host(&ours()),
        first(2),
        ALL_MAX,
        &tehas_ports::TagName::new("v1.5").unwrap(),
    ));
    p.all_asked();
}

#[test]
fn tags_over_two_pages_hold_together_or_are_inconsistent() {
    let many: Vec<String> = (0..100)
        .map(|n| tag(&format!("v0.{n}"), C1, "2026-10-01T10:00:00Z", false))
        .collect();
    let last = [tag("v9.9", C2, "2026-09-01T10:00:00Z", false)];
    let next = Some(("t100", ALL_MAX.get() - 100));
    let p = played(vec![
        all_q(None).step(ok(&tags_page(101, Some("t100"), &many))),
        all_q(next).step(ok(&tags_page(101, None, &last))),
    ]);
    let took = p
        .code_host(&ours())
        .recent_tags(first(101))
        .expect("the tags");
    assert_eq!((took.items.len(), took.more), (101, false));
    p.all_asked();
    for second in [
        tags_page(102, None, &last),
        tags_page(101, None, &many[..1]),
        tags_page(101, None, &[]),
    ] {
        let p = played(vec![
            all_q(None).step(ok(&tags_page(101, Some("t100"), &many))),
            all_q(next).step(ok(&second)),
        ]);
        assert_eq!(
            p.code_host(&ours()).recent_tags(first(101)).map(|_| ()),
            Err(Outcome::Unread(Unread::Inconsistent))
        );
    }
}

#[test]
fn the_newest_releases_read_one_past_what_is_asked() {
    let one = |id: u64, tag: &str, draft: bool| {
        let published = if draft {
            "null"
        } else {
            r#""2026-11-20T10:00:00Z""#
        };
        format!(
            r#"{{"id":{id},"tag_name":"{tag}","name":"Release {tag}","draft":{draft},"prerelease":false,"created_at":"2026-11-20T09:00:00Z","published_at":{published},"body":"What changed.","html_url":"https://github.com/acme/web/releases/tag/{tag}","assets":[{{"name":"web-{tag}.tar.gz","size":1234}}]}}"#
        )
    };
    let body = format!(
        "[{},{},{}]",
        one(3, "v3.0", true),
        one(2, "v2.0", false),
        one(1, "v1.0", false)
    );
    let p = played(vec![
        Q::Get(releases_path("acme", "web", 3, 1)).step(ok(&body)),
    ]);
    let took = p
        .code_host(&Actor::Anonymous)
        .recent_releases(first(2))
        .expect("the releases");
    assert!(took.more);
    let tags: Vec<&str> = took.items.iter().map(|r| r.tag.as_str()).collect();
    assert_eq!(
        tags,
        ["v3.0", "v2.0"],
        "a draft among them, newest made first"
    );
    let draft = &took.items[0];
    assert!(draft.draft && draft.published.is_none());
    assert_eq!(draft.notes, "What changed.");
    assert_eq!(draft.files[0].size, 1234);
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 1);
    let short = played(vec![
        Q::Get(releases_path("acme", "web", 3, 1)).step(ok("[]")),
    ]);
    let took = short
        .code_host(&ours())
        .recent_releases(first(2))
        .expect("none");
    assert!(took.items.is_empty() && !took.more);
    let twice = format!("[{},{}]", one(2, "v2.0", false), one(2, "v2.0", false));
    let p = played(vec![
        Q::Get(releases_path("acme", "web", 3, 1)).step(ok(&twice)),
    ]);
    assert_eq!(
        p.code_host(&ours()).recent_releases(first(2)).map(|_| ()),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

/// A release as GitHub's REST list gives it: published unless a draft.
fn release_json(id: u64, tag: &str, draft: bool, prerelease: bool) -> String {
    let published = if draft {
        "null"
    } else {
        r#""2026-11-20T10:00:00Z""#
    };
    format!(
        r#"{{"id":{id},"tag_name":"{tag}","name":"{tag}","draft":{draft},"prerelease":{prerelease},"published_at":{published},"html_url":"https://github.com/acme/web/releases/tag/{tag}","assets":[]}}"#
    )
}

/// The adapter answers GitHub's own latest release: the newest made that
/// is published and no prerelease. tehas's World takes the newest by its
/// time of publication; the two differ only for a release published after
/// a newer one was made (the lead's ruling on #1713).
#[test]
fn the_latest_release_is_the_newest_made_that_is_published_and_no_prerelease() {
    let body = format!(
        "[{},{},{},{}]",
        release_json(4, "v4.0", true, false),
        release_json(3, "v3.0-rc.1", false, true),
        release_json(2, "v2.0", false, false),
        release_json(1, "v1.0", false, false)
    );
    let p = played(vec![
        Q::Get(releases_path("acme", "web", 100, 1)).step(ok(&body)),
    ]);
    let latest = p
        .code_host(&Actor::Anonymous)
        .latest_release()
        .expect("the releases");
    let latest = latest.expect("one is published");
    assert_eq!(latest.tag.as_str(), "v2.0", "a draft and a prerelease pass");
    assert!(latest.published.is_some());
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 1, "one page answers it");

    let none = format!("[{}]", release_json(1, "v1.0", true, false));
    let p = played(vec![
        Q::Get(releases_path("acme", "web", 100, 1)).step(ok(&none)),
    ]);
    assert_eq!(p.code_host(&ours()).latest_release(), Ok(None));
    p.all_asked();

    // A page of a hundred drafts reads on; the next page holds the latest.
    let drafts: Vec<String> = (0..100)
        .map(|n| release_json(1000 - n, &format!("v9.{n}"), true, false))
        .collect();
    let p = played(vec![
        Q::Get(releases_path("acme", "web", 100, 1)).step(ok(&format!("[{}]", drafts.join(",")))),
        Q::Get(releases_path("acme", "web", 100, 2))
            .step(ok(&format!("[{}]", release_json(5, "v5.0", false, false)))),
    ]);
    let latest = p.code_host(&ours()).latest_release().expect("two pages");
    assert_eq!(
        latest.map(|r| r.tag.as_str().to_owned()).as_deref(),
        Some("v5.0")
    );
    p.all_asked();

    // A published release with no time of publication does not read.
    let odd = r#"[{"id":1,"tag_name":"v1.0","name":"v1.0","draft":false,"prerelease":false,"published_at":null,"html_url":"https://github.com/acme/web/releases/tag/v1.0","assets":[]}]"#;
    let p = played(vec![
        Q::Get(releases_path("acme", "web", 100, 1)).step(ok(odd)),
    ]);
    assert_eq!(
        p.code_host(&ours()).latest_release().map(|_| ()),
        Err(Outcome::Unread(Unread::Malformed))
    );
}

#[test]
fn a_latest_release_past_the_pages_is_cut() {
    let page = |p: u64| {
        let all: Vec<String> = (0..100)
            .map(|n| release_json(p * 1000 + n, &format!("v{p}.{n}"), true, false))
            .collect();
        format!("[{}]", all.join(","))
    };
    let steps = (1..=10)
        .map(|n| Q::Get(releases_path("acme", "web", 100, n as u32)).step(ok(&page(n))))
        .collect();
    let p = played(steps);
    assert_eq!(
        p.code_host(&ours()).latest_release().map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
    p.all_asked();
}

#[test]
fn the_newest_tags_and_releases_fail_as_their_named_outcomes() {
    let reads = [
        Read {
            name: "recent_tags",
            steps: vec![(all_q(None), ok(&tags_page(2, None, &two_tags())))],
            run: |p| p.code_host(&ours()).recent_tags(first(2)).map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "tags",
            steps: vec![(all_q(None), ok(&tags_page(2, None, &two_tags())))],
            run: |p| p.code_host(&ours()).tags(ALL_MAX).map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "releases",
            steps: vec![(Q::Get(releases_path("acme", "web", 100, 1)), ok("[]"))],
            run: |p| p.code_host(&ours()).releases(ALL_MAX).map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "recent_releases",
            steps: vec![(Q::Get(releases_path("acme", "web", 3, 1)), ok("[]"))],
            run: |p| p.code_host(&ours()).recent_releases(first(2)).map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "latest_release",
            steps: vec![(Q::Get(releases_path("acme", "web", 100, 1)), ok("[]"))],
            run: |p| p.code_host(&ours()).latest_release().map(|_| ()),
            unlike: Vec::new(),
        },
    ];
    for read in &reads {
        every_failure(read);
    }
    let p = played(Vec::new());
    assert_eq!(
        p.code_host(&Actor::Anonymous)
            .recent_tags(first(1))
            .map(|_| ()),
        Err(Outcome::Refused(Refusal::Unsupported))
    );
    p.all_asked();
}

#[test]
fn a_link_is_where_github_shows_an_item_of_this_project() {
    let p = played(Vec::new());
    let h = p.code_host(&ours());
    let here = |c: Cite| h.link(&c).map(|l| l.as_str().to_owned());
    assert_eq!(
        here(Cite::Change(Ref::Here(ChangeNo::new(3).unwrap()))).as_deref(),
        Some("https://github.com/acme/web/pull/3")
    );
    assert_eq!(
        here(Cite::Blueprint(Ref::Here(BlueprintNo::new(7).unwrap()))).as_deref(),
        Some("https://github.com/acme/web/issues/7")
    );
    assert_eq!(
        here(Cite::Ticket(Ref::Here(TicketKey::Number(
            std::num::NonZeroU64::new(7).unwrap()
        ))))
        .as_deref(),
        Some("https://github.com/acme/web/issues/7")
    );
    assert_eq!(
        here(Cite::Account(Login::new("octo-person"))).as_deref(),
        Some("https://github.com/octo-person")
    );
    for none in [
        Cite::Mark(Mark::Epic),
        Cite::Marker(tehas_ports::Marker::HoldCleared),
        Cite::Change(Ref::Elsewhere {
            project: ProjectName::new("acme/tools"),
            item: ItemName::new("4"),
        }),
    ] {
        assert_eq!(h.link(&none), None, "{none:?}");
    }
}

#[test]
fn a_change_authors_relation_is_githubs_association() {
    for (word, want) in [
        ("OWNER", Relation::Owner),
        ("MEMBER", Relation::Member),
        ("COLLABORATOR", Relation::Collaborator),
        ("CONTRIBUTOR", Relation::Outside),
        ("FIRST_TIME_CONTRIBUTOR", Relation::Outside),
        ("FIRST_TIMER", Relation::Outside),
        ("MANNEQUIN", Relation::Outside),
        ("NONE", Relation::Outside),
        ("SPONSOR", Relation::Unknown),
        ("owner", Relation::Unknown),
    ] {
        assert_eq!(relation(word), want, "{word}");
    }
}

fn law(l: laws::Law) {
    if let Err(b) = l {
        panic!("{}: {}", b.law, b.what);
    }
}

#[test]
fn an_accounts_spellings_fold_to_one_login() {
    let p = played(vec![
        Q::Get("/users/helper%5Bbot%5D".to_owned()).step(ok(sample!("user_bot.json"))),
        Q::Get("/users/helper".to_owned()).step(answer(404, r#"{"message":"Not Found"}"#)),
        Q::Get("/users/helper%5Bbot%5D".to_owned()).step(ok(sample!("user_bot.json"))),
        Q::Get("/users/helper%5Bbot%5D".to_owned()).step(ok(sample!("user_bot.json"))),
    ]);
    let mut h = p.identity(&ours());
    law(laws::identity::an_accounts_spellings_fold_to_one_login(
        &mut *h,
        &[
            Login::new("helper[bot]"),
            Login::new("helper"),
            Login::new("Helper[BOT]"),
        ],
    ));
    p.all_asked();
}

#[test]
fn a_failure_is_never_standing_none() {
    let failures = [
        answer(502, ""),
        answer(401, r#"{"message":"Bad credentials"}"#),
        answer(404, r#"{"message":"Not Found"}"#),
    ];
    for failure in failures {
        // On the account read, and on the permission read.
        let on_account = played(vec![Q::Get("/user/101".to_owned()).step(failure.clone())]);
        law(laws::identity::a_failure_is_never_standing_none(
            &mut *on_account.identity(&ours()),
            &AccountId::new("101"),
        ));
        let on_permission = played(vec![
            Q::Get("/user/101".to_owned()).step(ok(sample!("user_person.json"))),
            Q::Get(format!("{REPO_PATH}/collaborators/Octo-Person/permission"))
                .step(failure.clone()),
            Q::Get("/user/101".to_owned()).step(ok(sample!("user_person.json"))),
        ]);
        law(laws::identity::a_failure_is_never_standing_none(
            &mut *on_permission.identity(&ours()),
            &AccountId::new("101"),
        ));
    }
}

#[test]
fn standings_are_ranked() {
    // GitHub's answers, each role beside its legacy word.
    let roles = [
        ("admin", "admin", Standing::Admin),
        ("maintain", "write", Standing::Maintain),
        ("write", "write", Standing::Write),
        ("triage", "read", Standing::Triage),
        ("read", "read", Standing::Read),
        ("none", "none", Standing::None),
    ];
    let mut steps = Vec::new();
    for (role, word, _) in roles {
        steps.push(Q::Get("/user/101".to_owned()).step(ok(sample!("user_person.json"))));
        steps.push(
            Q::Get(format!("{REPO_PATH}/collaborators/Octo-Person/permission")).step(ok(&format!(
                r#"{{"permission":"{word}","role_name":"{role}","user":{{"login":"Octo-Person","id":101}}}}"#
            ))),
        );
    }
    let p = played(steps);
    let ranked: Vec<(AccountId, Standing)> = roles
        .iter()
        .map(|(_, _, s)| (AccountId::new("101"), *s))
        .collect();
    law(laws::identity::standings_are_ranked(
        &mut *p.identity(&ours()),
        &ranked,
    ));
    p.all_asked();
}
