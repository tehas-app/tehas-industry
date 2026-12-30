//! The work in a workspace that a cycle left on a factory's host is taken out
//! as the factory's manual says, under "Taking work out of a kept workspace".
//! Industry and its skills go by that: one command names such a folder, to read
//! records with `grep`, and no page gives a git command for one.

use super::texts::texts;

const TREE: [&str; 5] = [
    "ls-files",
    "-z",
    "--cached",
    "--others",
    "--exclude-standard",
];

/// How a command names a cycle's folder or a part of it.
const FOLDERS: [&str; 6] = [
    "tehas/work",
    "WORK_DIR",
    ".worktrees",
    "before-retry",
    "work-state",
    "lean-state",
];

/// The one command that does: park-evidence's failing checks.
const READER: (&str, &str) = (
    "crates/millwright/src/factory/mod.rs",
    "const FAILING: &str",
);

/// What can send a command to a factory's host.
fn program(path: &str) -> bool {
    let code = path.starts_with("crates/") && path.ends_with(".rs") && !path.contains("/tests/");
    let script = (path.starts_with("skills/") || path.starts_with("deploy/"))
        && !path.ends_with(".md")
        && !path.ends_with("/test.sh");
    (code && !path.starts_with("crates/xtask/")) || script
}

fn names_a_folder(line: &str) -> bool {
    let line = line.trim_start();
    !line.starts_with("//") && FOLDERS.iter().any(|f| line.contains(f))
}

#[test]
fn one_command_alone_names_a_cycles_folder_and_it_starts_no_git() {
    let mut found = Vec::new();
    for (path, text) in texts(&TREE, program) {
        for line in text.lines().filter(|l| names_a_folder(l)) {
            found.push((path.clone(), line.to_owned()));
        }
    }
    assert_eq!(found.len(), 1, "{found:#?}");
    let (path, line) = &found[0];
    assert_eq!(path, READER.0);
    assert!(line.starts_with(READER.1), "{line}");
    assert!(!line.contains("git"), "{line}");
}

/// The table rows, list items and paragraphs of a page, each as one line.
fn blocks(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let l = line.trim();
        let number = l.trim_start_matches(|c: char| c.is_ascii_digit());
        let item = l.starts_with("- ")
            || l.starts_with('|')
            || (number.len() < l.len() && number.starts_with(". "));
        if l.is_empty() {
            open = false;
        } else if open && !item {
            let last = out.last_mut().unwrap();
            last.push(' ');
            last.push_str(l);
        } else {
            out.push(l.to_owned());
            open = true;
        }
    }
    out
}

/// Whether `block` gives a git command and speaks of a cycle's folder.
/// `git worktree` makes a folder of one's own.
fn git_in_a_folder(block: &str) -> bool {
    let git = block
        .match_indices("git ")
        .filter(|(at, _)| {
            matches!(
                block[..*at].chars().next_back(),
                None | Some('`' | ' ' | ';' | '&' | '(')
            )
        })
        .map(|(at, _)| &block[at + 4..])
        .any(|rest| !rest.starts_with("worktree") && block_is_a_command(rest));
    git && (block.contains("workspace") || FOLDERS.iter().any(|f| block.contains(f)))
}

fn block_is_a_command(rest: &str) -> bool {
    [
        "-C",
        "--git-dir",
        "status",
        "diff",
        "log",
        "show",
        "branch",
        "fetch",
        "checkout",
        "switch",
        "add",
        "commit",
        "stash",
        "reset",
        "clean",
        "rebase",
        "merge",
        "push",
    ]
    .iter()
    .any(|w| {
        rest.strip_prefix(w)
            .is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric()))
    })
}

#[test]
fn no_page_of_a_skill_sends_anybody_into_a_cycles_folder_with_git() {
    let mut found = Vec::new();
    let mut pages = 0;
    for (path, text) in texts(&TREE, |p| p.starts_with("skills/") && p.ends_with(".md")) {
        pages += 1;
        for block in blocks(&text).into_iter().filter(|b| git_in_a_folder(b)) {
            found.push(format!("{path}: {block}"));
        }
    }
    assert!(pages > 20, "{pages}");
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn a_git_command_in_a_cycles_folder_is_seen() {
    for bad in [
        "| cap | cause | `git status` in `~/tehas/work/tehas-<N>` and on the branch. |",
        "5. The workspace's `git status`: a dirty checkout parks the next step.",
        "5. Look in `~/tehas/work/tehas-<N>`: `git status` for\n   dirty files, `git diff` of the branch",
        "Run `cd ~/tehas/work/x-1 && git log`.",
    ] {
        assert!(blocks(bad).iter().any(|b| git_in_a_folder(b)), "{bad}");
    }
    for good in [
        "8. `git log` main for each deliverable.",
        "The finish pushes the kept workspace's commits.",
        "- the workspace stays\n- `git log` main",
        "removing a workspace; `git worktree add` lets it fail",
    ] {
        assert!(!blocks(good).iter().any(|b| git_in_a_folder(b)), "{good}");
    }
    assert!(names_a_folder("cd ~/tehas/work/*-12"));
    assert!(!names_a_folder("/// in ~/tehas/work"));
    assert!(program("crates/provision/src/create.rs"));
    assert!(program("skills/millwright/scripts/factory"));
}
