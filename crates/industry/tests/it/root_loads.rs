//! No command loads the settings checkout but through
//! `provision::layout::load_settings`, which loads them from a copy of root's own
//! when the command runs as root. The settings checkout is in the `industry`
//! user's home, and that user can put a link in it: a direct
//! `settings::load` run as root reads what the link names. This reads the
//! source of every crate whose code a command of industry runs, and finds
//! each direct load.

use std::path::{Path, PathBuf};

/// The one place that loads the settings itself.
const OWNER: &str = "crates/provision/src/layout/root_settings.rs";

/// The crates left out, each with why no code of theirs runs as root.
const NOT_ROOTS: [(&str, &str); 5] = [
    ("settings", "the loader itself and its own edits"),
    ("gateway", "industry-gateway runs as the industry user"),
    ("workshop", "the workshop runs in its own container"),
    (
        "xtask",
        "a developer's tool, run on a checkout of their own",
    ),
    ("testing", "the tests' helpers"),
];

/// The files of a crate that runs as root that are themselves no root's
/// code, each with why. `industry-mcp` was the mcp crate's, left out whole
/// for that reason; it is millwright's second binary now (#1952), so its
/// file is left out by name and the rest of millwright is still read.
const NOT_ROOT_FILES: [(&str, &str); 1] = [(
    "crates/millwright/src/bin/industry_mcp.rs",
    "industry-mcp runs inside the workshop's machine, as pi's command",
)];

/// The direct reads that read a copy root already made, by file and line,
/// each with why.
const COPIES: [(&str, &str, &str); 2] = [
    (
        "crates/industry/src/host/cli.rs",
        "match settings::rewrite(dir) {",
        "the settings check's look at the app ID, in the check's own copy (check_scratch)",
    ),
    (
        "crates/industry/src/host/cli.rs",
        "let written = match settings::load(&folder) {",
        "the carry's look at the copy root made in its own upgrade folder, before it writes \
         the carried form back (carry_checkout, #2335)",
    ),
];

/// The direct loads: the loader's entries, and the rewrite's read of a
/// tree, named through the settings crate.
fn direct_load(line: &str) -> bool {
    let code = line.trim_start();
    if code.starts_with("//") {
        return false;
    }
    ["load", "load_each", "front", "rewrite"].iter().any(|f| {
        code.match_indices("settings::")
            .filter(|(at, _)| !code[..*at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
            .any(|(at, m)| named(&code[at + m.len()..], f))
            || code.contains("use settings::{") && braced(code, f)
    })
}

/// Whether `rest`, what follows `settings::`, names the function `f`.
fn named(rest: &str, f: &str) -> bool {
    rest.strip_prefix(f)
        .is_some_and(|after| !after.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
}

/// Whether a `use settings::{...}` line names `f` among its braces.
fn braced(code: &str, f: &str) -> bool {
    code.split(['{', '}', ',', ' ', ';'])
        .any(|w| w == f || w.starts_with(&format!("{f} as")))
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries {
        let p = e.unwrap().path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// Each direct load in `root`'s crates, by path and line.
fn direct_loads(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for c in std::fs::read_dir(root.join("crates")).unwrap() {
        let c = c.unwrap();
        let name = c.file_name().to_string_lossy().into_owned();
        if NOT_ROOTS.iter().any(|(n, _)| *n == name) {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&c.path().join("src"), &mut files);
        for f in files {
            let shown = f.strip_prefix(root).unwrap().display().to_string();
            if shown == OWNER || NOT_ROOT_FILES.iter().any(|(file, _)| shown == *file) {
                continue;
            }
            let text = std::fs::read_to_string(&f).unwrap();
            for (n, line) in text.lines().enumerate() {
                let copy = COPIES
                    .iter()
                    .any(|(file, code, _)| shown == *file && line.trim() == *code);
                if direct_load(line) && !copy {
                    found.push(format!("{shown}:{}: {}", n + 1, line.trim()));
                }
            }
        }
    }
    found
}

#[test]
fn no_command_loads_the_settings_checkout_but_through_load_settings() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = direct_loads(&root);
    assert!(
        found.is_empty(),
        "load the settings with provision::layout::load_settings, not directly:\n{}",
        found.join("\n")
    );
    // The owner is where the loads are.
    let owner = std::fs::read_to_string(root.join(OWNER)).unwrap();
    assert!(owner.lines().any(direct_load));
}

#[test]
fn a_direct_load_is_found_in_each_of_its_spellings() {
    for line in [
        "    let s = settings::load(&dir)?;",
        "    let s = settings::load_each(repo);",
        "        Some(_) => settings::load(repo)",
        "    let f = settings::front(&repo)?;",
        "    let r = settings::rewrite(dir)?;",
        "    .map(settings::load)",
        "use settings::{Settings, load};",
        "use settings::{load_each as each, Settings};",
    ] {
        assert!(direct_load(line), "{line}");
    }
    for line in [
        "    // settings::load(&dir) is not called here",
        "    /// [`settings::load`] reads them",
        "    provision::layout::load_settings(&l, repo)",
        "    let s = settings_phase::load(l, &dir)?;",
        "    settings::load_lists(&dir)",
        "    settings::loader()",
        "    settings::copy(dir, &copy, true)",
    ] {
        assert!(!direct_load(line), "{line}");
    }
}
