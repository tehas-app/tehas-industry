//! A name the repository retired stays retired: `retired.names` at the root
//! lists them, and this fails when one comes back in the code, the assets,
//! the build files, the example settings, the scripts, the workflows, the
//! skills or the deploy files. Tests are left out, both `tests/` and an
//! inline `#[cfg(test)] mod`, and so is the `testing` crate of test helpers,
//! since a test names a retired route to show that it answers 404. Docs are
//! left out because plans are records.

use xtask::root;

use super::texts::texts;

/// One line of `retired.names`: what to refuse, and the issue that retired it.
#[derive(Debug, PartialEq)]
pub(crate) struct Retired {
    pub(crate) pattern: Pattern,
    pub(crate) by: String,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Pattern {
    Fixed(String),
    /// Written `\bname\b`: matches only where no word character touches it.
    Word(String),
}

pub(crate) fn parse(text: &str) -> Result<Vec<Retired>, String> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((pattern, by)) = line.split_once('\t') else {
            return Err(format!("retired.names:{}: no tab before the issue", i + 1));
        };
        if pattern.is_empty() || by.trim().is_empty() {
            return Err(format!("retired.names:{}: a pattern and an issue", i + 1));
        }
        let pattern = match pattern
            .strip_prefix("\\b")
            .and_then(|p| p.strip_suffix("\\b"))
        {
            Some(word) if !word.is_empty() => Pattern::Word(word.to_owned()),
            _ => Pattern::Fixed(pattern.to_owned()),
        };
        out.push(Retired {
            pattern,
            by: by.trim().to_owned(),
        });
    }
    Ok(out)
}

fn word_char(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_')
}

impl Pattern {
    pub(crate) fn text(&self) -> &str {
        match self {
            Pattern::Fixed(s) | Pattern::Word(s) => s,
        }
    }

    pub(crate) fn matches(&self, line: &str) -> bool {
        match self {
            Pattern::Fixed(s) => line.contains(s.as_str()),
            Pattern::Word(w) => line.match_indices(w.as_str()).any(|(at, _)| {
                !word_char(line[..at].chars().next_back())
                    && !word_char(line[at + w.len()..].chars().next())
            }),
        }
    }
}

/// The tracked files the check reads: each crate's `src`, `assets` and build
/// files, the workspace manifest and README, the example settings, the
/// scripts, the workflows, the skills and the deploy files. The architecture
/// script and its tests are tehas-standard's, the same bytes in every
/// repository, so this repository's retired words do not bind them. The
/// RipHub counter and its cases name the words they count, retired ones
/// among them, as the patterns and samples of the count.
fn scanned(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    match parts.as_slice() {
        ["crates", "testing", ..] => false,
        ["scripts", "architecture.py" | "architecture_test.py"] => false,
        ["scripts", "riphub-count.py" | "riphub_count_test.py"] => false,
        ["crates", _, "src" | "assets", _, ..] => true,
        ["crates", _, "Cargo.toml" | "build.rs" | "askama.toml"] => true,
        ["Cargo.toml" | "README.md"] => true,
        [".github", "workflows", _] => true,
        ["example" | "scripts" | "skills" | "deploy", _, ..] => true,
        _ => false,
    }
}

/// Whether line `i` opens an inline test module: `#[cfg(test)]` at the start
/// of a line, then `mod name {`. rustfmt closes such a module with a `}` at
/// the start of a line, which is where the scan picks up again.
fn opens_test_module(lines: &[&str], i: usize) -> bool {
    lines[i] == "#[cfg(test)]"
        && lines
            .get(i + 1)
            .is_some_and(|next| next.starts_with("mod ") && next.ends_with('{'))
}

fn hits(list: &[Retired], path: &str, text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let rust = path.ends_with(".rs");
    let mut in_test = false;
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if rust && !in_test && opens_test_module(&lines, i) {
            in_test = true;
        }
        if in_test {
            if *line == "}" {
                in_test = false;
            }
            continue;
        }
        for r in list {
            if r.pattern.matches(line) {
                out.push(format!(
                    "{path}:{}: {} (retired by {})",
                    i + 1,
                    r.pattern.text(),
                    r.by
                ));
            }
        }
    }
    out
}

#[test]
fn no_retired_name_comes_back() {
    let root = root();
    let list = parse(&std::fs::read_to_string(root.join("retired.names")).unwrap()).unwrap();
    let mut found = Vec::new();
    for (path, text) in texts(&["ls-files", "-z"], scanned) {
        found.extend(hits(&list, &path, &text));
    }
    assert!(
        found.is_empty(),
        "retired names came back:\n{}",
        found.join("\n")
    );
}

#[test]
fn a_word_matches_only_on_its_own() {
    let w = |s: &str| Pattern::Word(s.to_owned());
    assert!(w("host_cookie").matches("auth::host_cookie(x)"));
    assert!(w("host_cookie").matches("host_cookie"));
    assert!(!w("host_cookie").matches("auth::host_site_cookie(x)"));
    assert!(!w("host_cookie").matches("clear_host_cookie()"));
    assert!(!w("HOST_PATH").matches("HOST_COOKIE"));
    assert!(!w("HOST_PATH").matches("HOST_PATHS"));
    assert!(w("HOST_PATH").matches("a HOST_PATHS and HOST_PATH"));
    let f = Pattern::Fixed("/host/cli/approve".to_owned());
    assert!(f.matches("\"/host/cli/approve?code=1\""));
    assert!(!f.matches("\"/host/cli/sign-in\""));
}

#[test]
fn the_list_skips_comments_and_names_its_issue() {
    let list = parse("# a comment\n\n\\bold_name\\b\t#1\n/old/route\t#2\n").unwrap();
    assert_eq!(
        list,
        [
            Retired {
                pattern: Pattern::Word("old_name".into()),
                by: "#1".into(),
            },
            Retired {
                pattern: Pattern::Fixed("/old/route".into()),
                by: "#2".into(),
            },
        ]
    );
    assert!(parse("old_name\n").unwrap_err().contains("no tab"));
    assert!(parse("old_name\t \n").is_err());
}

#[test]
fn code_settings_and_scripts_are_scanned() {
    assert!(scanned("crates/workshop/src/auth.rs"));
    assert!(scanned("crates/workshop/assets/ticket.js"));
    assert!(scanned("crates/workshop/Cargo.toml"));
    assert!(scanned("crates/workshop/build.rs"));
    assert!(scanned("crates/workshop/askama.toml"));
    assert!(scanned("Cargo.toml"));
    assert!(scanned("README.md"));
    assert!(scanned("example/industry.toml"));
    assert!(scanned("example/factories/acme-web/factory.toml"));
    assert!(scanned("example/factories/acme-web/instance.env"));
    assert!(scanned("example/models.json"));
    assert!(scanned("scripts/verify.sh"));
    assert!(scanned(".github/workflows/verify.yml"));
    assert!(scanned("skills/millwright/SKILL.md"));
    assert!(scanned("deploy/README.md"));
}

#[test]
fn the_standards_shared_script_is_not_scanned() {
    assert!(!scanned("scripts/architecture.py"));
    assert!(!scanned("scripts/architecture_test.py"));
    assert!(scanned("scripts/architecture.sh"));
    assert!(scanned("scripts/x/architecture.py"));
}

/// tehas-standard's scripts, vendored byte for byte. The retired-names
/// scan skips them, so each must be pinned: its sha256 is in
/// `.tehas/tehas.toml`'s `[sha256]` table, which tehas-standard's
/// `tools/dot_tehas.py sync` writes when the repository takes a version.
const STANDARD_SCRIPT: [&str; 2] = ["scripts/architecture.py", "scripts/architecture_test.py"];

/// The `"path" = "sha256"` lines of `.tehas/tehas.toml`'s `[sha256]` table.
fn pinned() -> Vec<(String, String)> {
    let text = std::fs::read_to_string(root().join(".tehas/tehas.toml"))
        .expect("the pointer is in the tree");
    let mut out = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[sha256]";
            continue;
        }
        if let (true, Some((key, value))) = (inside, line.split_once('=')) {
            let unquote = |s: &str| s.trim().trim_matches('"').to_string();
            out.push((unquote(key), unquote(value)));
        }
    }
    out
}

#[test]
fn the_standards_shared_script_is_the_standards_bytes() {
    use sha2::{Digest, Sha256};
    let pins = pinned();
    for path in STANDARD_SCRIPT {
        let want = pins
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, h)| h.clone())
            .unwrap_or_else(|| panic!("{path} is not pinned in .tehas/tehas.toml [sha256]"));
        let bytes = std::fs::read(root().join(path)).expect("the standard's script is in the tree");
        let got: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(
            got, want,
            "{path} is not tehas-standard's bytes: take the standard's file with tools/dot_tehas.py sync, never edit it here"
        );
    }
}

#[test]
fn tests_docs_and_the_list_are_not_scanned() {
    assert!(!scanned("crates/workshop/tests/it/auth.rs"));
    assert!(!scanned("crates/testing/src/browser.rs"));
    assert!(!scanned("docs/specs/2026-11-08-host-bridge.md"));
    assert!(!scanned("vendor/tehas/manifest.toml"));
    assert!(!scanned("retired.names"));
    assert!(!scanned("Cargo.lock"));
}

#[test]
fn an_inline_test_module_is_skipped_and_the_code_after_it_is_not() {
    let list = parse("/old/route\t#1\n").unwrap();
    let text = "\
fn a() { get(\"/old/route\") }

#[cfg(test)]
mod tests {
    #[test]
    fn the_old_route_answers_404() {
        assert_eq!(get(\"/old/route\"), 404);
    }
}

fn b() { get(\"/old/route\") }
";
    assert_eq!(
        hits(&list, "crates/a/src/lib.rs", text),
        [
            "crates/a/src/lib.rs:1: /old/route (retired by #1)",
            "crates/a/src/lib.rs:11: /old/route (retired by #1)",
        ]
    );
    // Only Rust has test modules: a script with the same lines is scanned whole.
    assert_eq!(hits(&list, "scripts/x.sh", text).len(), 3);
}

#[test]
fn the_old_comment_edits_fires_and_the_ports_trait_method_does_not() {
    let list = parse(&std::fs::read_to_string(root().join("retired.names")).unwrap()).unwrap();
    let old = "    pub async fn comment_edits(&self, repo: &str) -> Result<(), String> {";
    let called = "    let edits = gh.comment_edits(&repo, &ids).await?;";
    let port =
        "    fn comment_edits(&mut self, _id: &CommentId, _bound: Bound) -> Got<Whole<Edit>> {";
    assert!(list.iter().any(|r| r.pattern.matches(old)), "1.0's method");
    assert!(list.iter().any(|r| r.pattern.matches(called)), "1.0's call");
    assert!(
        !list.iter().any(|r| r.pattern.matches(port)),
        "the port's method"
    );
}

#[test]
fn the_machine_port_s_unbounded_fires_and_std_s_does_not() {
    let list = parse(&std::fs::read_to_string(root().join("retired.names")).unwrap()).unwrap();
    let port = "    if run.within == provision::Bound::Unbounded {";
    let inside = "        (_, crate::machines::Bound::Unbounded) => None,";
    let std = "    let all = map.range((std::ops::Bound::Unbounded, Included(&k)));";
    let bare = "    let all = map.range((Bound::Unbounded, Bound::Unbounded));";
    assert!(
        list.iter().any(|r| r.pattern.matches(port)),
        "the crate's path"
    );
    assert!(
        list.iter().any(|r| r.pattern.matches(inside)),
        "the port's path"
    );
    assert!(!list.iter().any(|r| r.pattern.matches(std)), "std's");
    assert!(!list.iter().any(|r| r.pattern.matches(bare)), "a bare one");
}

#[test]
fn a_hit_names_its_file_line_and_issue() {
    let list = parse("\\bold_name\\b\t#1\n").unwrap();
    assert_eq!(
        hits(
            &list,
            "crates/a/src/lib.rs",
            "fn x() {}\nold_name();\nnew_old_name();\n"
        ),
        ["crates/a/src/lib.rs:2: old_name (retired by #1)"]
    );
}
