//! The one pull request a rollout opens: exactly one when a factory moved,
//! none when nothing did, the body on standard input naming every moved
//! factory, and nothing anywhere that lands it.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::Host;
use fleet::pull_request::{PullError, PullOutcome, body, open_pull_request};
use fleet::push::MovedFactory;

const REPO: &str = "tehas/settings";
const BASE: &str = "main";
const BRANCH: &str = "fleet/tehas-20261107T101500";
const INDUSTRY: &str = "tehas";
const CREATE: &str = "gh pr create";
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

fn github() -> Host {
    let h = Host::default();
    h.answer(CREATE, 0, &format!("{URL}\n"));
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

#[test]
fn a_rollout_that_moved_a_factory_opens_exactly_one_pull_request() {
    let h = github();
    let r = open(&h, BRANCH, &rollout()).unwrap();
    assert_eq!(
        r,
        PullOutcome::Opened {
            number: 42,
            url: URL.to_owned()
        }
    );
    assert_eq!(h.count(CREATE), 1);
    assert_eq!(h.calls.borrow().len(), 1, "{:?}", h.calls.borrow());
    assert_eq!(r.exit_code(), 0);
    assert_eq!(r.to_string(), format!("opened pull request #42: {URL}"));
}

#[test]
fn the_call_carries_the_repository_branch_base_and_a_body_on_stdin() {
    let h = github();
    open(&h, BRANCH, &rollout()).unwrap();
    let argvs = h.argvs.borrow();
    let (program, args) = &argvs[0];
    assert_eq!(program, "gh");
    assert_eq!(
        args,
        &[
            "pr",
            "create",
            "--repo",
            REPO,
            "--head",
            BRANCH,
            "--base",
            BASE,
            "--title",
            "industry-fleet: move 2 factories of tehas to new tehas releases",
            "--body-file",
            "-",
        ]
    );
    // The body travels on standard input and in no argument.
    assert_eq!(h.input_of(CREATE).unwrap(), BODY.as_bytes());
    for a in args {
        assert!(!a.contains('\n'), "an argument holds a newline: {a:?}");
        assert!(
            !a.contains("tehas-web"),
            "an argument holds the body: {a:?}"
        );
    }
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
        let h = github();
        let r = open(&h, BRANCH, &moved).unwrap();
        assert_eq!(r, PullOutcome::NothingMoved);
        assert_eq!(r.exit_code(), 0);
        assert_eq!(
            r.to_string(),
            "no factory moved, so no pull request was opened"
        );
        assert_eq!(h.count(CREATE), 0);
        assert!(h.calls.borrow().is_empty(), "{:?}", h.calls.borrow());
    }
}

#[test]
fn the_branch_is_taken_as_given() {
    // Not a name any rollout would make from a time or an issue.
    let branch = "operator/Hand Named.branch-7";
    let h = github();
    open(&h, branch, &rollout()).unwrap();
    let argvs = h.argvs.borrow();
    let args = &argvs[0].1;
    let head = args.iter().position(|a| a == "--head").unwrap();
    assert_eq!(args[head + 1], branch);
    let base = args.iter().position(|a| a == "--base").unwrap();
    assert_eq!(args[base + 1], BASE);
    let repo = args.iter().position(|a| a == "--repo").unwrap();
    assert_eq!(args[repo + 1], REPO);
}

#[test]
fn a_failed_open_is_reported_and_not_tried_again() {
    let h = Host::default();
    h.answer(CREATE, 1, "");
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert_eq!(h.count(CREATE), 1);
    assert_eq!(h.calls.borrow().len(), 1);
    assert!(matches!(e, PullError::Open { .. }), "{e:?}");
    assert_eq!(e.exit_code(), 1);
    let text = e.to_string();
    assert!(text.contains(BRANCH), "{text}");
    assert!(text.contains(REPO), "{text}");
    assert!(text.contains("exit 1"), "{text}");
}

#[test]
fn an_open_that_prints_no_address_is_a_failure_that_warns_against_a_second() {
    let h = Host::default();
    h.answer(CREATE, 0, "something else\n");
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert_eq!(h.count(CREATE), 1);
    assert_eq!(e.exit_code(), 1);
    assert!(e.to_string().contains("before trying again"), "{e}");
}

#[test]
fn gh_without_a_credential_exits_78() {
    let h = Host::default();
    h.answer(CREATE, 4, "");
    let e = open(&h, BRANCH, &rollout()).unwrap_err();
    assert_eq!(
        e,
        PullError::NoCredential {
            repo: REPO.to_owned(),
            branch: BRANCH.to_owned()
        }
    );
    assert_eq!(e.exit_code(), 78);
    assert_eq!(h.count(CREATE), 1);
    let text = e.to_string();
    assert!(text.contains(BRANCH) && text.contains(REPO), "{text}");
}

/// A scratch directory of this process, empty before and after.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("fleet-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_token_is_in_no_call_env_stdin_or_file() {
    // gh holds its own credential and the run is handed none, so nothing
    // the run records may hold one.
    let scratch = Scratch::new("pull-request-token");
    let h = github();
    open(&h, BRANCH, &rollout()).unwrap();
    for c in h.calls.borrow().iter() {
        assert!(!c.contains(TOKEN), "a call holds the token: {c}");
    }
    for (p, args) in h.argvs.borrow().iter() {
        for a in std::iter::once(p).chain(args) {
            assert!(!a.contains(TOKEN), "an argument holds the token: {a}");
        }
    }
    for (l, stdin) in h.inputs.borrow().iter() {
        assert!(
            !String::from_utf8_lossy(stdin).contains(TOKEN),
            "the standard input of {l} holds the token"
        );
    }
    for (l, env) in h.envs.borrow().iter() {
        for (k, v) in env {
            if k != "GIT_ASKPASS" {
                assert!(!v.contains(TOKEN), "{k} for {l} holds the token");
            }
        }
    }
    // The function takes no path, so the run writes no file at all.
    assert_eq!(fs::read_dir(&scratch.0).unwrap().count(), 0);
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
