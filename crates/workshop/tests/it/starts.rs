//! The law of how serve starts a program: by `bounded::program` and no other
//! way, in every crate of this repository that serve links, so that no
//! program it starts holds a group that serve may hold for itself. A crate
//! that serve takes later is read too: the list comes from the manifests.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Where a program is started by a command of its own, each with how often
/// and why that is no start of serve's.
const OTHERS: [(&str, usize, &str); 3] = [
    ("crates/bounded/src/lib.rs", 1, "the function itself"),
    (
        "crates/workshop-sessions/src/shell.rs",
        2,
        "the shell of an agent: a process of its own, which the agent starts",
    ),
    (
        "vendor/tehas/console/adapter-api/src/child.rs",
        1,
        "an adapter host as a child, which industry's host commands start",
    ),
];

/// The folders of the path dependencies in the section `[head]` of the
/// manifest in `dir`, by name; one that the workspace names is looked up in
/// `workspace`.
fn paths(
    dir: &Path,
    head: &str,
    workspace: &BTreeMap<String, PathBuf>,
) -> BTreeMap<String, PathBuf> {
    let text = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let mut out = BTreeMap::new();
    let lines = text
        .lines()
        .skip_while(|l| *l != head)
        .skip(1)
        .take_while(|l| !l.starts_with('['));
    for line in lines {
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let path = value
            .split_once("path = \"")
            .and_then(|(_, rest)| rest.split_once('"'));
        if let Some((path, _)) = path {
            out.insert(name.to_owned(), dir.join(path).canonicalize().unwrap());
        } else if let Some(name) = name.strip_suffix(".workspace")
            && let Some(at) = workspace.get(name)
        {
            out.insert(name.to_owned(), at.clone());
        }
    }
    out
}

/// The folders of the crates of this repository that the workshop links,
/// itself among them.
fn linked(root: &Path) -> BTreeSet<PathBuf> {
    let workspace = paths(root, "[workspace.dependencies]", &BTreeMap::new());
    let mut out = BTreeSet::new();
    let mut next = vec![root.join("crates/workshop")];
    while let Some(dir) = next.pop() {
        if out.insert(dir.clone()) {
            next.extend(paths(&dir, "[dependencies]", &workspace).into_values());
        }
    }
    out
}

/// The Rust files under `dir`, the files of tests left out.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_owned();
        if path.is_dir() {
            if name != "tests" {
                sources(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            out.push(path);
        }
    }
}

/// How many lines of `text` start a program, or give the type that does
/// another name, outside its inline test modules and its comments.
fn starts(text: &str) -> usize {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let named = |line: &str, what: &str| {
        line.match_indices(what)
            .any(|(at, _)| !line[..at].ends_with(word))
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut in_test = false;
    let mut found = 0;
    for (i, line) in lines.iter().enumerate() {
        if *line == "#[cfg(test)]" && lines.get(i + 1).is_some_and(|l| l.ends_with('{')) {
            in_test = true;
        }
        if in_test {
            in_test = *line != "}";
            continue;
        }
        let code = line.trim_start();
        if !code.starts_with("//")
            && [
                "Command::new",
                "Command as ",
                "Command>::",
                "execv",
                "posix_spawn",
            ]
            .iter()
            .any(|what| named(code, what))
        {
            found += 1;
        }
    }
    found
}

#[test]
fn every_program_serve_starts_goes_by_one_function() {
    let root = xtask::root().canonicalize().unwrap();
    let crates = linked(&root);
    for name in [
        "crates/bounded",
        "crates/gate-client",
        "crates/workshop-sessions",
        "crates/workshop-sync",
        "vendor/tehas/console/adapter-api",
    ] {
        assert!(crates.contains(&root.join(name)), "{name} is linked");
    }
    let mut files = Vec::new();
    for dir in &crates {
        sources(&dir.join("src"), &mut files);
    }
    let found: BTreeMap<String, usize> = files
        .iter()
        .filter_map(|f| {
            let n = starts(&std::fs::read_to_string(f).unwrap());
            let at = f.strip_prefix(&root).unwrap().to_str().unwrap();
            (n > 0).then(|| (at.to_owned(), n))
        })
        .collect();
    let others = OTHERS.map(|(at, n, _)| (at.to_owned(), n)).into();
    assert_eq!(found, others, "start a program with bounded::program");
}

/// The exception of the adapter's child holds while no crate of serve's own
/// starts one.
#[test]
fn serve_starts_no_adapter_host() {
    let root = xtask::root().canonicalize().unwrap();
    let mut files = Vec::new();
    for dir in linked(&root) {
        if dir.starts_with(root.join("crates")) {
            sources(&dir.join("src"), &mut files);
        }
    }
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(!text.contains("Child::start"), "{}", f.display());
    }
}

#[test]
fn a_start_is_found_and_a_test_or_another_type_is_none() {
    assert_eq!(starts("let c = std::process::Command::new(p);"), 1);
    assert_eq!(starts("use std::process::{Command as Cmd};"), 1);
    assert_eq!(starts("words.map(Command::new)"), 1);
    assert_eq!(starts("// Command::new(p)\nGuestCommand::new(p)"), 0);
    let text = "#[cfg(test)]\nmod tests {\n    Command::new(p);\n}\nCommand::new(p);";
    assert_eq!(starts(text), 1);
}
