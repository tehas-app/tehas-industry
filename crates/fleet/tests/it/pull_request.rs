//! The one pull request a rollout opens: exactly one when a factory moved,
//! none when nothing did, the body naming every moved factory, and nothing
//! anywhere that lands it. GitHub is tehas's fake site over a `World` (I4
//! slice 22c), where the pull request is `open_change` as the operator;
//! `gh` is asked only for its token.

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};

use common::Host;
use fleet::github::{MovedFactory, PullError, PullOutcome, body, open_pull_request};
use tehas_ports::fake::{CodeHostOp, Fault, Op, World};
use tehas_ports::{Actor, Body, NewChange, Write};
use testing::TestDir;

const REPO: &str = "tehas/settings";
const BASE: &str = "main";
const BRANCH: &str = "fleet/tehas-20261107T101500";
const INDUSTRY: &str = "tehas";
const AUTH: &str = "gh auth token";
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

/// A laptop whose `gh` is signed in, and whose settings repository has the
/// branch `branch` the push made.
fn laptop(branch: &str) -> Host {
    let h = Host::default();
    h.answer(AUTH, 0, &format!("{TOKEN}\n"));
    pushed(&h, branch);
    h
}

/// The settings repository's world on `h`, with `branch` pushed.
fn pushed(h: &Host, branch: &str) -> World {
    let world = h.code.world(REPO);
    world.push(branch, "move the factories", "operator");
    world
}

/// Every write the settings repository took, in order.
fn wrote(h: &Host) -> Vec<Write> {
    h.code
        .world(REPO)
        .wrote()
        .into_iter()
        .map(|w| w.what)
        .collect()
}

/// The one change opened, as asked.
fn opened(h: &Host) -> NewChange {
    match wrote(h).as_slice() {
        [Write::OpenChange(new)] => new.clone(),
        other => panic!("not one change opened: {other:#?}"),
    }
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

/// Nothing the code host took lands a pull request: the one write is the
/// pull request itself.
fn assert_github_lands_nothing(h: &Host) {
    for w in wrote(h) {
        assert!(
            matches!(w, Write::OpenChange(_)),
            "GitHub was asked more: {w:?}"
        );
    }
}

#[test]
fn a_rollout_that_moved_a_factory_opens_exactly_one_pull_request() {
    let h = laptop(BRANCH);
    let r = open(&h, BRANCH, &rollout()).unwrap();
    let PullOutcome::Opened { number, url } = &r else {
        panic!("{r:?}");
    };
    assert!(url.ends_with(&format!("/{number}")), "{url}");
    assert_eq!(wrote(&h).len(), 1);
    assert_github_lands_nothing(&h);
    assert_eq!(*h.calls.borrow(), vec![AUTH.to_owned()]);
    assert_eq!(r.exit_code(), 0);
    assert_eq!(
        r.to_string(),
        format!("opened pull request #{number}: {url}")
    );
}

#[test]
fn the_change_is_opened_as_the_operator() {
    let h = laptop(BRANCH);
    open(&h, BRANCH, &rollout()).unwrap();
    let world = h.code.world(REPO);
    assert_eq!(world.sent(), world.sent_by(&Actor::Operator));
    assert!(h.code.reaches().iter().all(|(_, k)| *k == "operator"));
}

#[test]
fn the_change_carries_the_branch_base_title_and_body() {
    let h = laptop(BRANCH);
    open(&h, BRANCH, &rollout()).unwrap();
    let new = opened(&h);
    assert_eq!(new.head.as_str(), BRANCH);
    assert_eq!(new.base.as_str(), BASE);
    assert_eq!(
        new.title,
        "industry-fleet: move 2 factories of tehas to new tehas releases"
    );
    assert_eq!(new.body, Body::Text(BODY.to_owned()));
    assert!(!new.draft);
    assert!(new.closes.is_empty());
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
        let h = laptop(BRANCH);
        let r = open(&h, BRANCH, &moved).unwrap();
        assert_eq!(r, PullOutcome::NothingMoved);
        assert_eq!(r.exit_code(), 0);
        assert_eq!(
            r.to_string(),
            "no factory moved, so no pull request was opened"
        );
        assert!(h.code.reaches().is_empty(), "GitHub was asked");
        assert!(h.calls.borrow().is_empty(), "{:?}", h.calls.borrow());
    }
}

#[test]
fn the_branch_is_taken_as_given() {
    // Not a name any rollout would make from a time or an issue.
    let branch = "operator/Hand-Named.branch-7";
    let h = laptop(branch);
    open(&h, branch, &rollout()).unwrap();
    let new = opened(&h);
    assert_eq!(new.head.as_str(), branch);
    assert_eq!(new.base.as_str(), BASE);
}

#[test]
fn a_name_that_is_no_branch_is_refused_before_github_is_asked() {
    let h = laptop(BRANCH);
    let e = open(&h, "a branch", &rollout()).unwrap_err();
    assert!(matches!(e, PullError::Open { .. }), "{e:?}");
    assert!(e.to_string().contains("is not a branch"), "{e}");
    assert!(h.code.reaches().is_empty());
    assert!(h.calls.borrow().is_empty(), "gh was asked");
}

#[test]
fn a_refused_open_is_reported_and_not_tried_again() {
    let h = laptop(BRANCH);
    h.code
        .fail(REPO, Op::CodeHost(CodeHostOp::OpenChange), Fault::Forbidden);
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert_eq!(h.code.reaches().len(), 1);
    assert!(matches!(e, PullError::Open { .. }), "{e:?}");
    assert_eq!(e.exit_code(), 1);
    let text = e.to_string();
    assert!(text.contains(BRANCH), "{text}");
    assert!(text.contains(REPO), "{text}");
    assert!(text.contains("may not do this"), "{text}");
    assert!(!text.contains("before trying again"), "{text}");
}

#[test]
fn an_open_whose_answer_was_lost_warns_against_a_second() {
    for fault in [
        Fault::TimeoutMaybe { applied: true },
        Fault::Server { applied: true },
        // The site failed after the request went out: from here it may have
        // been opened, whatever the site did.
        Fault::Server { applied: false },
        Fault::Malformed,
    ] {
        let h = laptop(BRANCH);
        h.code
            .fail(REPO, Op::CodeHost(CodeHostOp::OpenChange), fault);
        let e = open(&h, BRANCH, &rollout()).unwrap_err();
        assert_eq!(h.code.reaches().len(), 1, "{fault:?}");
        assert_eq!(e.exit_code(), 1);
        assert!(
            e.to_string().contains("before trying again"),
            "{fault:?}: {e}"
        );
    }
}

#[test]
fn an_unreachable_github_is_a_failure() {
    let h = laptop(BRANCH);
    h.code.fail(
        REPO,
        Op::CodeHost(CodeHostOp::OpenChange),
        Fault::Unreachable,
    );
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert_eq!(e.exit_code(), 1);
    let text = e.to_string();
    assert!(text.contains("could not be reached"), "{text}");
    // Nothing went out, so there is no pull request to look for.
    assert!(!text.contains("before trying again"), "{text}");
}

#[test]
fn a_timeout_before_the_request_went_out_says_nothing_of_looking() {
    let h = laptop(BRANCH);
    h.code
        .fail(REPO, Op::CodeHost(CodeHostOp::OpenChange), Fault::Timeout);
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert_eq!(e.exit_code(), 1);
    let text = e.to_string();
    assert!(!text.contains("before trying again"), "{text}");
}

#[test]
fn gh_without_a_credential_exits_78_and_asks_github_nothing() {
    let h = Host::default();
    pushed(&h, BRANCH);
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
    assert!(h.code.reaches().is_empty());
    let text = e.to_string();
    assert!(text.contains(BRANCH) && text.contains(REPO), "{text}");
}

#[test]
fn a_token_github_refuses_exits_78() {
    let h = laptop(BRANCH);
    h.code
        .fail(REPO, Op::CodeHost(CodeHostOp::OpenChange), Fault::SignedOut);
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert!(matches!(e, PullError::NoCredential { .. }), "{e:?}");
    assert_eq!(e.exit_code(), 78);
    assert_eq!(h.code.reaches().len(), 1);
}

#[test]
fn the_token_goes_to_the_site_alone() {
    let scratch = TestDir::new("fleet-pull-request-token");
    let h = laptop(BRANCH);
    open(&h, BRANCH, &rollout()).unwrap();
    let new = opened(&h);
    assert!(!new.title.contains(TOKEN) && new.body != Body::Text(TOKEN.to_owned()));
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
