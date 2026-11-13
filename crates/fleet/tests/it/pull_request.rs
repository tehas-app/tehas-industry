//! The one pull request a rollout opens: exactly one when a factory moved,
//! none when nothing did, the body in the request's JSON naming every moved
//! factory, and nothing anywhere that lands it. GitHub is a fake; `gh` is
//! asked only for its token.

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};

use common::Host;
use fleet::pull_request::{PullError, PullOutcome, body, open_pull_request};
use fleet::push::MovedFactory;
use serde_json::{Value, json};
use testing::TestDir;
use testing::fake_http::{self, Answer, Fake};

const REPO: &str = "tehas/settings";
const BASE: &str = "main";
const BRANCH: &str = "fleet/tehas-20261107T101500";
const INDUSTRY: &str = "tehas";
const AUTH: &str = "gh auth token";
const URL: &str = "https://github.com/tehas/settings/pull/42";
const TOKEN: &str = "ghp_not_a_real_token_0123456789";

const BODY: &str = "industry-fleet moved these factories of tehas:\n\
\n\
- tehas-web: v0.20.0 -> v0.21.0 (tehas)\n\
- tehas-api: v0.19.2 -> v0.21.0 (tehas)\n";

fn moved(factory: &str, from: &str, to: &str) -> MovedFactory {
    MovedFactory {
        factory: factory.to_owned(),
        from_tag: from.to_owned(),
        to_tag: to.to_owned(),
        moved: true,
    }
}

/// Two factories moved, one left where it was, and one listed at the tag
/// it already had.
fn rollout() -> Vec<MovedFactory> {
    vec![
        moved("tehas-web", "v0.20.0", "v0.21.0"),
        MovedFactory {
            moved: false,
            ..moved("tehas-docs", "v0.20.0", "v0.21.0")
        },
        moved("tehas-api", "v0.19.2", "v0.21.0"),
        moved("tehas-lab", "v0.21.0", "v0.21.0"),
    ]
}

const PULLS: &str = "/repos/tehas/settings/pulls";

/// A fake GitHub that opens pull request 42 for every write to the pulls.
fn api() -> Fake {
    fake_http::start_with(|s| {
        if s.method == "POST" && s.path == PULLS {
            Answer::new(201, json!({"number": 42, "html_url": URL}).to_string())
        } else {
            Answer::new(404, "")
        }
    })
}

/// A fake GitHub that answers every request `status` with `body`.
fn answering(status: u16, body: &str) -> Fake {
    let body = body.to_owned();
    fake_http::start_with(move |_| Answer::new(status, body.clone()))
}

/// A laptop whose `gh` is signed in, against `github`.
fn laptop(github: &Fake) -> Host {
    let h = Host::with_github(&github.url);
    h.answer(AUTH, 0, &format!("{TOKEN}\n"));
    h
}

fn open(h: &Host, branch: &str, moved: &[MovedFactory]) -> Result<PullOutcome, PullError> {
    let r = open_pull_request(h, REPO, BASE, branch, INDUSTRY, moved);
    assert_nothing_lands(h);
    r
}

/// The words that would land a pull request or a branch, by where a
/// command can hold them: the leading words of a recorded call, and any
/// one of its arguments. This is on the raw arguments, not on joined text.
fn assert_nothing_lands(h: &Host) {
    const LEADS: [&[&str]; 3] = [
        &["gh", "pr", "merge"],
        &["glab", "mr", "merge"],
        &["git", "merge"],
    ];
    for (program, args) in h.argvs.borrow().iter() {
        let words: Vec<&str> = std::iter::once(program.as_str())
            .chain(args.iter().map(String::as_str))
            .collect();
        for lead in LEADS {
            assert!(!words.starts_with(lead), "a call lands: {words:?}");
        }
        for a in &words {
            assert!(
                !matches!(*a, "merge" | "--merge" | "--squash" | "--rebase" | "--auto"),
                "a call carries a merge verb: {words:?}"
            );
        }
    }
}

/// Nothing GitHub was asked lands a pull request: the one write is the
/// pull request itself.
fn assert_github_lands_nothing(github: &Fake) {
    for s in github.seen() {
        assert_eq!(s.line(), format!("POST {PULLS}"), "GitHub was asked more");
    }
}

#[test]
fn a_rollout_that_moved_a_factory_opens_exactly_one_pull_request() {
    let g = api();
    let h = laptop(&g);
    let r = open(&h, BRANCH, &rollout()).unwrap();
    assert_eq!(
        r,
        PullOutcome::Opened {
            number: 42,
            url: URL.to_owned()
        }
    );
    assert_eq!(g.seen().len(), 1, "{}", g.lines());
    assert_github_lands_nothing(&g);
    assert_eq!(*h.calls.borrow(), vec![AUTH.to_owned()]);
    assert_eq!(r.exit_code(), 0);
    assert_eq!(r.to_string(), format!("opened pull request #42: {URL}"));
}

#[test]
fn the_request_carries_the_branch_base_title_and_body_in_its_json() {
    let g = api();
    open(&laptop(&g), BRANCH, &rollout()).unwrap();
    let seen = g.seen();
    let v: Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(
        v,
        json!({
            "title": "industry-fleet: move 2 factories of tehas to new tehas releases",
            "head": BRANCH,
            "base": BASE,
            "body": BODY,
        })
    );
}

#[test]
fn the_body_names_each_moved_factory_with_its_tags_and_industry() {
    assert_eq!(body(INDUSTRY, &rollout()), BODY);
}

#[test]
fn a_rollout_that_moved_nothing_opens_nothing_and_says_so() {
    for moved in [
        vec![],
        rollout()
            .into_iter()
            .filter(|m| !m.moved || m.from_tag == m.to_tag)
            .collect::<Vec<_>>(),
    ] {
        let g = api();
        let h = laptop(&g);
        let r = open(&h, BRANCH, &moved).unwrap();
        assert_eq!(r, PullOutcome::NothingMoved);
        assert_eq!(r.exit_code(), 0);
        assert_eq!(
            r.to_string(),
            "no factory moved, so no pull request was opened"
        );
        assert!(g.seen().is_empty(), "{}", g.lines());
        assert!(h.calls.borrow().is_empty(), "{:?}", h.calls.borrow());
    }
}

#[test]
fn the_branch_is_taken_as_given() {
    // Not a name any rollout would make from a time or an issue.
    let branch = "operator/Hand Named.branch-7";
    let g = api();
    open(&laptop(&g), branch, &rollout()).unwrap();
    let v: Value = serde_json::from_str(&g.seen()[0].body).unwrap();
    assert_eq!(v["head"], branch);
    assert_eq!(v["base"], BASE);
    assert_eq!(g.seen()[0].path, PULLS);
}

#[test]
fn a_refused_open_is_reported_with_github_s_reason_and_not_tried_again() {
    let g = answering(422, r#"{"message":"Validation Failed"}"#);
    let e = open(&laptop(&g), BRANCH, &rollout()).unwrap_err();
    assert_eq!(g.seen().len(), 1);
    assert!(matches!(e, PullError::Open { .. }), "{e:?}");
    assert_eq!(e.exit_code(), 1);
    let text = e.to_string();
    assert!(text.contains(BRANCH), "{text}");
    assert!(text.contains(REPO), "{text}");
    assert!(
        text.contains("422") && text.contains("Validation Failed"),
        "{text}"
    );
}

#[test]
fn an_open_that_names_no_address_is_a_failure_that_warns_against_a_second() {
    let g = answering(201, r#"{"number":42}"#);
    let e = open(&laptop(&g), BRANCH, &rollout()).unwrap_err();
    assert_eq!(g.seen().len(), 1);
    assert_eq!(e.exit_code(), 1);
    assert!(e.to_string().contains("before trying again"), "{e}");
}

#[test]
fn an_unreachable_github_warns_against_a_second_try() {
    let h = Host::default();
    h.answer(AUTH, 0, &format!("{TOKEN}\n"));
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert_eq!(e.exit_code(), 1);
    let text = e.to_string();
    assert!(text.contains("could not be reached"), "{text}");
    assert!(text.contains("before trying again"), "{text}");
}

#[test]
fn gh_without_a_credential_exits_78_and_asks_github_nothing() {
    let g = api();
    let h = Host::with_github(&g.url);
    h.answer(AUTH, 4, "");
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert_eq!(
        e,
        PullError::NoCredential {
            repo: REPO.to_owned(),
            branch: BRANCH.to_owned()
        }
    );
    assert_eq!(e.exit_code(), 78);
    assert!(g.seen().is_empty(), "{}", g.lines());
    let text = e.to_string();
    assert!(text.contains(BRANCH) && text.contains(REPO), "{text}");
}

#[test]
fn a_token_github_refuses_exits_78() {
    let g = answering(401, r#"{"message":"Bad credentials"}"#);
    let e = open(&laptop(&g), BRANCH, &rollout()).unwrap_err();
    assert!(matches!(e, PullError::NoCredential { .. }), "{e:?}");
    assert_eq!(e.exit_code(), 78);
    assert_eq!(g.seen().len(), 1);
}

#[test]
fn the_token_goes_in_the_header_alone() {
    let scratch = TestDir::new("fleet-pull-request-token");
    let g = api();
    let h = laptop(&g);
    open(&h, BRANCH, &rollout()).unwrap();
    let seen = g.seen();
    assert_eq!(
        seen[0].header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert!(!seen[0].body.contains(TOKEN), "the request's body holds it");
    assert!(!seen[0].path.contains(TOKEN) && !seen[0].query.contains(TOKEN));
    h.assert_never_given(TOKEN.as_bytes());
    // The function takes no path, so the run writes no file at all.
    assert_eq!(fs::read_dir(&scratch).unwrap().count(), 0);
}

fn sources() -> Vec<(PathBuf, String)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).unwrap();
                out.push((path, text));
            }
        }
    }
    let mut out = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
    assert!(out.len() > 3, "the walk found no sources");
    out
}

#[test]
fn no_source_holds_a_command_that_lands_a_pull_request() {
    // Two-word sequences only. The bare word is not a needle on purpose:
    // the crate has to be able to say in prose that it never lands a pull
    // request, and a code path that would is a recorded call, which
    // assert_nothing_lands checks on every test above. Do not add it back
    // thinking this gate got weaker.
    for (path, text) in sources() {
        for needle in ["pr merge", "mr merge"] {
            assert!(
                !text.contains(needle),
                "{} holds {needle:?}",
                path.display()
            );
        }
    }
}

/// The names `pub` declares in `text`: each `pub` line's item name.
fn public_names(text: &str) -> Vec<String> {
    const KINDS: [&str; 9] = [
        "fn", "struct", "enum", "trait", "type", "const", "static", "mod", "use",
    ];
    let mut names = Vec::new();
    for line in text.lines() {
        let line = line.trim_start();
        let Some(rest) = line
            .strip_prefix("pub ")
            .or_else(|| line.strip_prefix("pub(crate) "))
        else {
            continue;
        };
        let mut words = rest.split_whitespace();
        let mut word = words.next().unwrap_or("");
        while matches!(word, "async" | "unsafe" | "const" | "extern")
            && words
                .clone()
                .next()
                .is_some_and(|w| KINDS.contains(&w) || w == "fn")
        {
            word = words.next().unwrap_or("");
        }
        let name = if KINDS.contains(&word) {
            words.next().unwrap_or("")
        } else {
            // A field: `pub name: Type`.
            word
        };
        let name: String = name
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == ':')
            .collect();
        names.push(name.trim_end_matches(':').to_owned());
    }
    names
}

#[test]
fn the_public_name_reader_finds_items_and_fields() {
    let text = "pub fn open_it(\npub struct Moved {\n    pub from_tag: String,\npub const fn x() {}\npub mod push;\n";
    assert_eq!(
        public_names(text),
        ["open_it", "Moved", "from_tag", "x", "push"]
    );
}

#[test]
fn no_public_item_is_named_for_landing() {
    let word = ["me", "rge"].concat();
    for (path, text) in sources() {
        for name in public_names(&text) {
            assert!(
                !name.to_lowercase().contains(&word),
                "{} declares {name}",
                path.display()
            );
        }
    }
}
