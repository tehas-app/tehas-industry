//! GitHub through `github-client`'s transport, against a fake GitHub of the
//! test's own, and the ambient token asked of a `gh` of the test's own: one
//! that hangs, or that fails with a long stderr.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use millwright::file_issue::Tracker as _;
use millwright::github::{Gh, GitHub, TrackerGh, api_root};
use millwright::release::Tracker as _;
use testing::fake_http::Answer;
use testing::{TestDir, write_exe};

const BOUND: Duration = Duration::from_secs(1);
/// Well past [`BOUND`], and well short of the fake's sleep, so a call that
/// waited for the fake to finish fails the test.
const WITHIN: Duration = Duration::from_secs(10);
/// The bound for a fake that answers at once: a loaded host can take more
/// than [`BOUND`] to start a shell, and only a hang needs the tight one.
const ANSWERS: Duration = Duration::from_secs(30);
const TOKEN: &str = "gho_not_a_real_token_0123";

/// A `gh` that writes its pid and then hangs, as `sleep` itself, so the pid
/// is the process the call has to end.
fn hanging(dir: &Path) -> Gh {
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\necho $$ >'{}'\nexec sleep 60\n",
            dir.join("pid").display()
        ),
    );
    Gh::ambient().with_program(gh, BOUND)
}

/// A `gh` that answers `auth token` with [`TOKEN`] and logs each call.
fn logged_in(dir: &Path) -> Gh {
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\necho \"$*\" >>'{}'\necho {TOKEN}\n",
            dir.join("gh.log").display()
        ),
    );
    Gh::ambient().with_program(gh, ANSWERS)
}

/// The pid the fake wrote, waited for, as the fake writes it after it starts.
fn pid_of(dir: &Path) -> u32 {
    let file = dir.join("pid");
    let start = Instant::now();
    loop {
        if let Some(pid) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return pid;
        }
        assert!(start.elapsed() < WITHIN, "the fake gh never started");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Running, and not a zombie waiting for its parent.
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| {
            s.rsplit_once(')')
                .map(|(_, rest)| rest.trim_start().chars().next())
        })
        .flatten()
        .is_some_and(|state| state != 'Z')
}

#[test]
fn a_gh_that_never_gives_the_token_ends_at_the_bound_and_is_killed() {
    let dir = TestDir::new("millwright-github-hang");
    let gh = hanging(&dir);
    let start = Instant::now();
    let err = gh.login().unwrap_err();
    assert!(start.elapsed() < WITHIN, "{:?}", start.elapsed());
    assert_eq!(err, "gh auth: no answer in 1s");
    assert!(!alive(pid_of(&dir)), "the fake gh still runs");
}

#[test]
fn a_failed_gh_keeps_its_exit_status_and_the_cause_line() {
    let dir = TestDir::new("millwright-github-stderr");
    let gh = dir.join("gh");
    write_exe(
        &gh,
        "#!/bin/bash\nprintf '%s\\n' 'context one' 'context two' '' \
         'context three' 'You are not logged into any GitHub hosts.' >&2\n\
         exit 4\n",
    );
    let err = Gh::ambient().with_program(gh, ANSWERS).login().unwrap_err();
    assert_eq!(
        err,
        "gh auth: exit 4: context two; context three; \
         You are not logged into any GitHub hosts."
    );
}

#[test]
fn the_ambient_token_is_asked_once_and_sent_as_a_bearer() {
    let dir = TestDir::new("millwright-github-bearer");
    let fake =
        testing::fake_http::start_with(|_| Answer::new(200, r#"{"login":"tehas-bot[bot]"}"#));
    let gh = logged_in(&dir).with_api(&fake.url);
    assert_eq!(gh.login().unwrap(), "tehas-bot");
    assert_eq!(gh.login().unwrap(), "tehas-bot");
    assert_eq!(
        std::fs::read_to_string(dir.join("gh.log")).unwrap(),
        "auth token\n",
        "gh is asked for the token once, and only for it"
    );
    let asked = fake.seen();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].line(), "GET /user");
    assert_eq!(
        asked[0].header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(asked[0].header("user-agent"), Some("industry-millwright"));
}

#[test]
fn a_refused_request_names_the_status_the_path_and_githubs_message() {
    let fake = testing::fake_http::start_with(|_| {
        Answer::new(
            403,
            r#"{"message":"API rate limit exceeded for installation ID 1."}"#,
        )
    });
    let gh = Gh::new(TOKEN.to_owned()).with_api(&fake.url);
    let e = gh.parked("acme/acme-web").unwrap_err();
    assert!(
        e.starts_with("GitHub answered 403 to GET /repos/acme/acme-web/issues?"),
        "{e}"
    );
    assert!(
        e.ends_with(": API rate limit exceeded for installation ID 1."),
        "{e}"
    );
    assert!(!e.contains(TOKEN), "{e}");
}

#[test]
fn nothing_listening_is_an_error_naming_the_request() {
    let gh = Gh::new(TOKEN.to_owned()).with_api("http://127.0.0.1:9");
    assert_eq!(
        gh.login().unwrap_err(),
        "GET /user: GitHub could not be reached"
    );
}

#[test]
fn a_list_is_read_through_every_next_link_on_the_same_root() {
    // The fake knows its own address only once it listens.
    let root = Arc::new(Mutex::new(String::new()));
    let seen = Arc::clone(&root);
    let fake = testing::fake_http::start_with(move |a| {
        if a.query.contains("page=2") {
            Answer::new(200, r#"[{"number":3}]"#)
        } else {
            let root = seen.lock().unwrap().clone();
            Answer::new(200, r#"[{"number":1},{"number":2,"pull_request":{}}]"#).with_header(
                "link",
                &format!("<{root}/repositories/1/issues?page=2>; rel=\"next\""),
            )
        }
    });
    root.lock().unwrap().clone_from(&fake.url);
    let gh = Gh::new(TOKEN.to_owned()).with_api(&fake.url);
    assert_eq!(gh.parked("acme/acme-web").unwrap(), [1, 3]);
    assert_eq!(fake.seen().len(), 2);
}

#[test]
fn a_next_link_to_another_host_is_not_followed() {
    let fake = testing::fake_http::start_with(|_| {
        Answer::new(200, "[]").with_header(
            "link",
            "<https://elsewhere.invalid/repos/acme/acme-web/issues?page=2>; rel=\"next\"",
        )
    });
    let gh = Gh::new(TOKEN.to_owned()).with_api(&fake.url);
    let e = gh.parked("acme/acme-web").unwrap_err();
    assert!(e.contains("another host"), "{e}");
    assert_eq!(fake.seen().len(), 1);
}

#[test]
fn graphql_sends_the_variables_and_an_error_answer_is_an_error() {
    let fake = testing::fake_http::start_with(|_| {
        Answer::new(
            200,
            r#"{"errors":[{"message":"Could not resolve to an Issue"}]}"#,
        )
    });
    let gh = Gh::new(TOKEN.to_owned()).with_api(&fake.url);
    let e = gh.issue("acme/acme-web", 7).unwrap_err();
    assert_eq!(e, "GraphQL: Could not resolve to an Issue");
    let asked = &fake.seen()[0];
    assert_eq!(asked.line(), "POST /graphql");
    let body: serde_json::Value = serde_json::from_str(&asked.body).unwrap();
    assert_eq!(
        body["variables"],
        serde_json::json!({"owner": "acme", "name": "acme-web", "n": 7})
    );
}

#[test]
fn writes_go_to_the_rest_endpoints() {
    let fake = testing::fake_http::start_with(|a| match a.line().as_str() {
        "POST /repos/acme/acme-web/labels" => Answer::new(422, r#"{"message":"already_exists"}"#),
        "POST /repos/acme/acme-web/issues" => Answer::new(
            201,
            r#"{"html_url":"https://github.com/acme/acme-web/issues/9"}"#,
        ),
        _ => Answer::new(200, "{}"),
    });
    let gh = Gh::new(TOKEN.to_owned()).with_api(&fake.url);
    GitHub::comment(&gh, "acme/acme-web", 7, "a body").unwrap();
    gh.add_label("acme/acme-web", 7, "tehas:ready").unwrap();
    gh.label("acme/acme-web", "area: x", "1d76db").unwrap();
    assert_eq!(
        gh.create("acme/acme-web", "t", "b", &["area: x".to_owned()])
            .unwrap(),
        "https://github.com/acme/acme-web/issues/9\n"
    );
    assert_eq!(
        fake.lines(),
        "POST /repos/acme/acme-web/issues/7/comments\n\
         POST /repos/acme/acme-web/issues/7/labels\n\
         POST /repos/acme/acme-web/labels\n\
         PATCH /repos/acme/acme-web/labels/area%3A%20x\n\
         POST /repos/acme/acme-web/issues\n"
    );
    let asked = fake.seen();
    assert_eq!(asked[0].body, r#"{"body":"a body"}"#);
    assert_eq!(asked[1].body, r#"{"labels":["tehas:ready"]}"#);
}

#[test]
fn a_permission_read_says_no_only_when_github_does() {
    let fake = testing::fake_http::start_with(|a| {
        let login = a
            .line()
            .trim_start_matches("GET /repos/acme/acme-web/collaborators/")
            .trim_end_matches("/permission")
            .to_owned();
        match login.as_str() {
            "w" => Answer::new(200, r#"{"permission":"write"}"#),
            "a" => Answer::new(200, r#"{"permission":"admin"}"#),
            "r" => Answer::new(200, r#"{"permission":"read"}"#),
            "n" => Answer::new(200, r#"{"permission":"none"}"#),
            "gone" => Answer::new(404, r#"{"message":"Not Found"}"#),
            "odd" => Answer::new(200, r#"{"permission":"owner"}"#),
            "blank" => Answer::new(200, "{}"),
            "text" => Answer::new(200, "<html>"),
            "slow" => Answer::new(502, r#"{"message":"Bad Gateway"}"#),
            _ => Answer::new(
                403,
                r#"{"message":"API rate limit exceeded for installation ID 1."}"#,
            ),
        }
    });
    let gh = Gh::new(TOKEN.to_owned()).with_api(&fake.url);
    let repo = "acme/acme-web";
    assert_eq!(gh.can_write(repo, "w"), Ok(true));
    assert_eq!(gh.can_write(repo, "a"), Ok(true));
    assert_eq!(gh.can_write(repo, "r"), Ok(false));
    assert_eq!(gh.can_write(repo, "n"), Ok(false));
    assert_eq!(gh.can_write(repo, "gone"), Ok(false));
    for login in ["odd", "blank", "text", "slow", "limited"] {
        let e = gh.can_write(repo, login).unwrap_err();
        assert!(
            e.starts_with(&format!("whether {login} may write to acme/acme-web: ")),
            "{e}"
        );
    }
    let e = gh.can_write(repo, "limited").unwrap_err();
    assert!(
        e.ends_with("API rate limit exceeded for installation ID 1."),
        "{e}"
    );
}

#[test]
fn a_label_is_made_or_shown_to_be_there() {
    let made = testing::fake_http::start_with(|_| Answer::new(201, r#"{"name":"x"}"#));
    let gh = Gh::new(TOKEN.to_owned()).with_api(&made.url);
    gh.make_label("acme/acme-web", "tehas:x", "c5def5", "d")
        .unwrap();

    let there = testing::fake_http::start_with(|a| match a.line().as_str() {
        "POST /repos/acme/acme-web/labels" => Answer::new(
            422,
            r#"{"message":"Validation Failed","errors":[{"resource":"Label","code":"already_exists","field":"name"}]}"#,
        ),
        "GET /repos/acme/acme-web/labels/tehas%3Ax" => Answer::new(200, r#"{"name":"tehas:x"}"#),
        _ => Answer::new(404, r#"{"message":"Not Found"}"#),
    });
    let gh = Gh::new(TOKEN.to_owned()).with_api(&there.url);
    gh.make_label("acme/acme-web", "tehas:x", "c5def5", "d")
        .unwrap();
    // A 422 for a label that is not there is a name GitHub refused.
    let e = gh
        .make_label("acme/acme-web", "tehas:y", "c5def5", "d")
        .unwrap_err();
    assert!(
        e.starts_with("the label tehas:y of acme/acme-web: GitHub answered 422"),
        "{e}"
    );

    let refused = testing::fake_http::start_with(|_| {
        Answer::new(
            403,
            r#"{"message":"Resource not accessible by integration"}"#,
        )
    });
    let gh = Gh::new(TOKEN.to_owned()).with_api(&refused.url);
    let e = gh
        .make_label("acme/acme-web", "tehas:x", "c5def5", "d")
        .unwrap_err();
    assert_eq!(
        e,
        "the label tehas:x of acme/acme-web: GitHub answered 403 to POST /repos/acme/acme-web/labels: Resource not accessible by integration"
    );
    assert_eq!(refused.lines(), "POST /repos/acme/acme-web/labels\n");
}

#[test]
fn a_label_that_is_not_on_the_issue_is_gone_already() {
    let fake = testing::fake_http::start_with(|a| match a.line().as_str() {
        "DELETE /repos/acme/acme-web/issues/7/labels/tehas%3Amillwright-escalated" => {
            Answer::new(404, r#"{"message":"Label does not exist"}"#)
        }
        _ => Answer::new(500, r#"{"message":"Server Error"}"#),
    });
    let gh = Gh::new(TOKEN.to_owned()).with_api(&fake.url);
    GitHub::remove_label(&gh, "acme/acme-web", 7, "tehas:millwright-escalated").unwrap();
    // Issue 404's own label read fails as GitHub's 500, not as a 404.
    let e =
        GitHub::remove_label(&gh, "acme/acme-web", 404, "tehas:millwright-escalated").unwrap_err();
    assert!(e.starts_with("GitHub answered 500 "), "{e}");
}

#[test]
fn the_tracker_reads_releases_through_rest_and_merges_through_search() {
    let fake = testing::fake_http::start_with(|a| match a.line().as_str() {
        "GET /repos/acme/acme-web/releases?per_page=20" => Answer::new(
            200,
            r#"[{"tag_name":"v2.0.0-rc.1","prerelease":true},{"tag_name":"v1.9.0","draft":true},{"tag_name":"v1.8.0"}]"#,
        ),
        "GET /repos/acme/acme-web/releases/tags/v1.8.0" => {
            Answer::new(200, r#"{"published_at":"2026-11-01T00:00:00Z"}"#)
        }
        "GET /repos/acme/acme-web/issues/5" => Answer::new(200, r#"{"title":"t","body":null}"#),
        _ => Answer::new(
            200,
            r#"{"data":{"search":{"pageInfo":{"hasNextPage":false},"nodes":[{"number":4,"title":"p","closingIssuesReferences":{"nodes":[{"number":2}]}}]}}}"#,
        ),
    });
    let t = TrackerGh::new(
        Gh::new(TOKEN.to_owned()).with_api(&fake.url),
        "acme/acme-web",
    );
    assert_eq!(t.latest_release().unwrap().as_deref(), Some("v1.8.0"));
    assert_eq!(t.published_at("v1.8.0").unwrap(), "2026-11-01T00:00:00Z");
    assert_eq!(t.body(5).unwrap(), "", "no body is an empty one");
    let merged = t.merged_since("2026-11-01T00:00:00Z").unwrap();
    assert_eq!(merged.len(), 1);
    assert_eq!((merged[0].number, merged[0].closes.clone()), (4, vec![2]));
    let search = &fake.seen()[3];
    let body: serde_json::Value = serde_json::from_str(&search.body).unwrap();
    assert_eq!(
        body["variables"]["q"],
        "repo:acme/acme-web is:pr is:merged merged:>=2026-11-01T00:00:00Z"
    );
}

#[test]
fn an_api_root_is_https_or_this_machine() {
    assert_eq!(
        api_root("https://api.github.com/").unwrap(),
        "https://api.github.com"
    );
    assert!(api_root("http://127.0.0.1:8080").is_ok());
    assert!(api_root("http://api.github.com").is_err());
    assert!(api_root("http://127.0.0.1.example.com").is_err());
    assert!(api_root("https://").is_err());
    let gh = Gh::new(TOKEN.to_owned()).with_api("http://api.github.com");
    assert!(gh.login().unwrap_err().contains("not https://"));
}
