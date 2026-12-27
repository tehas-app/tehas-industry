//! No other run takes a test marked `#[ignore]`, so each stands once in
//! `scripts/ignored-tests.tsv`: run by `scripts/ignored-tests.sh`, or by hand
//! with who runs it, when, and what it needs. The tests are read from the
//! sources' tokens, so one that this build leaves out, or that stands inside
//! a macro, is seen too.

use std::collections::BTreeSet;

use proc_macro2::{Delimiter, TokenStream, TokenTree};

use super::texts::texts;

const LIST: &str = "scripts/ignored-tests.tsv";

/// The functions of the sources, each as its package and its path.
#[derive(Default)]
struct Found {
    ignored: Vec<String>,
    others: BTreeSet<String>,
    /// Where an `ignore` stands on nothing that can be named.
    unnamed: Vec<String>,
}

/// The package and the modules of a source file.
fn home(path: &str) -> (&str, Vec<String>) {
    let parts: Vec<&str> = path.trim_end_matches(".rs").split('/').collect();
    let (package, rest) = match parts.as_slice() {
        ["crates", package, "src", "bin", _, rest @ ..]
        | ["crates", package, "src", rest @ ..]
        | ["crates", package, _, _, rest @ ..] => (*package, rest),
        _ => (path, &[][..]),
    };
    let rest = match rest {
        [mods @ .., "lib" | "main" | "mod"] => mods,
        all => all,
    };
    (package, rest.iter().map(|m| (*m).to_owned()).collect())
}

fn says_ignore(attribute: TokenStream) -> bool {
    attribute.into_iter().any(|t| match t {
        TokenTree::Ident(i) => i.to_string().trim_start_matches("r#") == "ignore",
        TokenTree::Group(g) => says_ignore(g.stream()),
        _ => false,
    })
}

impl Found {
    fn read(&mut self, path: &str, text: &str) {
        let tokens = text
            .parse()
            .unwrap_or_else(|e| panic!("{path} is not read: {e}"));
        let (package, mut mods) = home(path);
        self.walk(tokens, path, package, &mut mods);
    }

    fn walk(&mut self, tokens: TokenStream, path: &str, package: &str, mods: &mut Vec<String>) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let word = |i: Option<usize>| match i.and_then(|i| tokens.get(i)) {
            Some(TokenTree::Ident(i)) => i.to_string(),
            _ => String::new(),
        };
        // The line of an `ignore` whose function has not come yet.
        let mut waits = None;
        for (i, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Group(g) => {
                    let after_hash = i > 0
                        && matches!(&tokens[i - 1], TokenTree::Punct(p) if p.as_char() == '#');
                    if after_hash && g.delimiter() == Delimiter::Bracket {
                        if says_ignore(g.stream()) {
                            waits = Some(g.span_open().start().line);
                        }
                        continue;
                    }
                    if g.delimiter() == Delimiter::Brace {
                        self.names_none(path, waits.take());
                    }
                    let module = word(i.checked_sub(2)) == "mod";
                    if module {
                        mods.push(word(i.checked_sub(1)));
                    }
                    self.walk(g.stream(), path, package, mods);
                    if module {
                        mods.pop();
                    }
                }
                TokenTree::Ident(f) if f == "fn" => {
                    let name = word(Some(i + 1));
                    if name.is_empty() {
                        self.names_none(path, waits.take());
                        continue;
                    }
                    let mut at = mods.clone();
                    at.push(name);
                    let test = format!("{package} {}", at.join("::"));
                    if waits.take().is_some() {
                        self.ignored.push(test);
                    } else {
                        self.others.insert(test);
                    }
                }
                _ => {}
            }
        }
        self.names_none(path, waits);
    }

    fn names_none(&mut self, path: &str, line: Option<usize>) {
        if let Some(line) = line {
            self.unnamed.push(format!(
                "{path}:{line}: `ignore` on no function whose name is written there; write the test out"
            ));
        }
    }

    /// What is amiss between these tests and the list.
    fn against(&self, list: &str) -> Vec<String> {
        let mut amiss = self.unnamed.clone();
        let mut listed = BTreeSet::new();
        for line in list.lines() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = line.split('\t').collect();
            let test = match fields.as_slice() {
                ["run", test] => *test,
                ["hand", test, said @ ..] => {
                    if said.len() != 3 || said.iter().any(|s| s.trim().is_empty()) {
                        amiss.push(format!(
                            "{test}: by hand, without who runs it, when, or what it needs"
                        ));
                    }
                    *test
                }
                _ => {
                    amiss.push(format!("neither `run` nor `hand` with its fields: {line}"));
                    continue;
                }
            };
            if !listed.insert(test) {
                amiss.push(format!("{test}: in the list twice"));
            } else if !self.ignored.iter().any(|t| t == test) {
                let why = match self.others.contains(test) {
                    true => "ignored",
                    false => "there",
                };
                amiss.push(format!("{test}: in the list, and no longer {why}"));
            }
        }
        let mut seen = BTreeSet::new();
        for test in &self.ignored {
            if !seen.insert(test) {
                amiss.push(format!("{test}: two ignored tests of one name"));
            } else if !listed.contains(test.as_str()) {
                amiss.push(format!("{test}: ignored, and not in the list"));
            }
        }
        amiss
    }
}

#[test]
fn every_ignored_test_is_in_the_list_once() {
    let list = std::fs::read_to_string(xtask::root().join(LIST)).unwrap();
    // To read every source takes seconds: these alone can hold an ignored
    // test, or one of the list that is no longer ignored.
    let listed: Vec<String> = (list.lines().filter_map(|l| l.split('\t').nth(1)))
        .filter_map(|test| test.rsplit([':', ' ']).next())
        .map(|name| format!("fn {name}("))
        .collect();
    let mut found = Found::default();
    // Those git does not track yet as well: a new file is held at once.
    let args = ["ls-files", "-z", "-c", "-o", "--exclude-standard"];
    let ours = |p: &str| p.ends_with(".rs") && !p.starts_with("vendor/");
    for (path, text) in texts(&args, ours) {
        if text.contains("ignore") || listed.iter().any(|f| text.contains(f)) {
            found.read(&path, &text);
        }
    }
    let amiss = found.against(&list);
    assert!(amiss.is_empty(), "{LIST}:\n{}", amiss.join("\n"));
}

fn found(path: &str, text: &str) -> Found {
    let mut found = Found::default();
    found.read(path, text);
    found
}

#[test]
fn every_form_of_the_attribute_is_seen() {
    for form in [
        "#[ignore] #[test] fn t() {}",
        "#[test] #[ignore = \"why\"] pub(crate) async fn t() {}",
        "#[test] #[cfg_attr(all(), ignore)] fn t() {}",
        "#[cfg_attr(not(feature = \"far\"), test, ignore = \"why\")] fn t() {}",
        "#[test]\n#[\n    ignore\n]\nfn t() {}",
        "#[test] #[r#ignore] fn t() {}",
        "#[cfg(feature = \"far\")] #[test] #[ignore] fn t() {}",
        "made! { #[test] #[ignore] fn t() {} }",
    ] {
        let f = found("crates/a/src/lib.rs", form);
        assert_eq!(f.ignored, ["a t"], "{form}");
        assert_eq!(f.against("run\ta t\n"), [""; 0], "{form}");
    }
    for unnamed in [
        "macro_rules! made { ($n:ident) => { #[test] #[ignore] fn $n() {} } }",
        "made! { #[ignore] t }",
        "#[ignore] mod m { fn t() {} }",
    ] {
        let f = found("crates/a/src/lib.rs", unnamed);
        let amiss = f.against("");
        assert_eq!(amiss.len(), 1, "{unnamed}: {amiss:?}");
        assert!(amiss[0].starts_with("crates/a/src/lib.rs:1: `ignore` on no function"));
    }
    let none = "// #[ignore]\nconst A: &str = \"#[ignore] fn t() {}\";\n#[test] fn t() {}";
    assert!(found("crates/a/src/lib.rs", none).ignored.is_empty());
}

#[test]
fn a_test_is_named_as_the_runner_names_it() {
    let text = "mod m { #[test] #[ignore] fn t() {} }";
    for (path, name) in [
        ("crates/a/src/lib.rs", "a m::t"),
        ("crates/a/src/bin/tool.rs", "a m::t"),
        ("crates/a/src/b/tests.rs", "a b::tests::m::t"),
        ("crates/a/tests/it/main.rs", "a m::t"),
        ("crates/a/tests/it/b/mod.rs", "a b::m::t"),
        ("crates/a/tests/it/b/c.rs", "a b::c::m::t"),
        ("crates/a/tests/alone.rs", "a m::t"),
    ] {
        assert_eq!(found(path, text).ignored, [name], "{path}");
    }
}

#[test]
fn the_list_and_the_tests_agree_line_by_line() {
    let f = found(
        "crates/a/src/lib.rs",
        "#[ignore] fn one() {} #[ignore] fn two() {} fn plain() {}",
    );
    let two = "hand\ta two\tan operator\tbefore a release\troot\n";
    assert_eq!(f.against(&format!("# words\n\nrun\ta one\n{two}")), [""; 0]);
    for (list, says) in [
        ("run\ta one\n", "a two: ignored, and not in the list"),
        (
            &format!("run\ta one\nrun\ta gone\n{two}"),
            "a gone: in the list, and no longer there",
        ),
        (
            &format!("run\ta one\nrun\ta plain\n{two}"),
            "a plain: in the list, and no longer ignored",
        ),
        (
            &format!("run\ta one\nrun\ta two\n{two}"),
            "a two: in the list twice",
        ),
        (
            "run\ta one\nhand\ta two\tan operator\t\troot\n",
            "a two: by hand, without who runs it, when, or what it needs",
        ),
        (
            "run\ta one\nhand\ta two\tan operator\n",
            "a two: by hand, without who runs it, when, or what it needs",
        ),
        (
            &format!("run\ta one\nruns\ta three\n{two}"),
            "neither `run` nor `hand` with its fields: runs\ta three",
        ),
    ] {
        assert_eq!(f.against(list), [says], "{list}");
    }
    let twice = found(
        "crates/a/tests/it/main.rs",
        "#[ignore] fn t() {} #[ignore] fn t() {}",
    );
    assert_eq!(
        twice.against("run\ta t\n"),
        ["a t: two ignored tests of one name"]
    );
}
