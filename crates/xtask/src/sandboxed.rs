//! `cargo xtask sandboxed` runs every test that needs a sandbox of `bwrap`, for
//! the job of the workflows that has one. On a machine without one such a test
//! says so and counts as passed, so a green run elsewhere does not show that it
//! ran. The tests are found in the sources and asked of the runner by name, and
//! [`TESTS`] says how many there are: the job is red when one of them did not run
//! and pass, and when fewer are found.
//!
//! A test needs a sandbox when it names [`MUST`], itself or through a function of
//! its package that it calls. Outside a function, as in a constant, the name is a
//! fault, for nothing would say which tests read it. This does not see a test whose
//! name a macro makes; one that asks through a function of another package, as
//! `testing::lacks_sandbox` is; one that hands the function that asks on by its
//! name, or calls it with its types named; and one that passes itself over without
//! naming [`MUST`].

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead as _, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};

use proc_macro2::{Delimiter, TokenStream, TokenTree};

/// How many tests need a sandbox. The number stands here alone.
const TESTS: usize = 53;

/// Set to 1 where a test that finds no sandbox has to fail.
const MUST: &str = "MW_REQUIRE_SANDBOX";

/// A function of the sources.
#[derive(Default)]
struct Function {
    /// Its path in its package, as the runner names a test.
    path: String,
    name: String,
    test: bool,
    /// Whether it names [`MUST`], and the functions it calls.
    asks: bool,
    calls: BTreeSet<String>,
}

impl Function {
    fn read(&mut self, body: TokenStream) {
        let mut before = None;
        for token in body {
            let mut word = None;
            match token {
                TokenTree::Group(g) => {
                    if g.delimiter() == Delimiter::Parenthesis {
                        self.calls.extend(before);
                    }
                    self.read(g.stream());
                }
                TokenTree::Literal(l) => self.asks |= l.to_string().trim_matches('"') == MUST,
                TokenTree::Ident(i) => word = Some(i.to_string()),
                TokenTree::Punct(_) => {}
            }
            before = word;
        }
    }
}

/// The modules that a source file stands for in its package.
fn modules(path: &str) -> Vec<String> {
    let parts: Vec<&str> = path.trim_end_matches(".rs").split('/').collect();
    let rest = match parts.as_slice() {
        ["crates", _, "src", "bin", _, rest @ ..]
        | ["crates", _, "src", rest @ ..]
        | ["crates", _, _, _, rest @ ..] => rest,
        _ => &[],
    };
    let rest = match rest {
        [mods @ .., "lib" | "main" | "mod"] => mods,
        all => all,
    };
    rest.iter().map(|m| (*m).to_owned()).collect()
}

/// The functions in `tokens`, also those inside another or inside a macro.
fn functions(tokens: TokenStream, mods: &mut Vec<String>, found: &mut Vec<Function>) {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();
    let word = |i: usize| match tokens.get(i) {
        Some(TokenTree::Ident(i)) => i.to_string(),
        _ => String::new(),
    };
    // Whether `#[test]` stands before what comes, and the function whose body does.
    let (mut test, mut open) = (false, None::<(String, bool)>);
    for (i, token) in tokens.iter().enumerate() {
        match token {
            TokenTree::Group(g) if g.delimiter() == Delimiter::Bracket => {
                // `#[test]` and `#[tokio::test(...)]`, and not `#[cfg(test)]`.
                let named = g.stream().into_iter();
                let named = named.take_while(|t| !matches!(t, TokenTree::Group(_)));
                test |= named.last().is_some_and(|t| t.to_string() == "test");
            }
            TokenTree::Group(g) => {
                let module = i > 1 && word(i - 2) == "mod";
                if module {
                    mods.push(word(i - 1));
                }
                if g.delimiter() == Delimiter::Brace
                    && let Some((name, test)) = open.take()
                {
                    let within: String = mods.iter().map(|m| format!("{m}::")).collect();
                    let mut f = Function {
                        path: within + &name,
                        name,
                        test,
                        ..Function::default()
                    };
                    f.read(g.stream());
                    found.push(f);
                }
                functions(g.stream(), mods, found);
                if module {
                    mods.pop();
                }
            }
            TokenTree::Ident(f) if f == "fn" && !word(i + 1).is_empty() => {
                open = Some((word(i + 1), std::mem::take(&mut test)));
            }
            _ => {}
        }
    }
}

/// Whether `tokens` name [`MUST`] outside the body of a function.
fn loose(tokens: TokenStream) -> bool {
    let (mut before, mut open) = (String::new(), false);
    for token in tokens {
        let word = match &token {
            TokenTree::Ident(i) => i.to_string(),
            _ => String::new(),
        };
        open |= before == "fn" && !word.is_empty();
        match token {
            TokenTree::Literal(l) if l.to_string().trim_matches('"') == MUST => return true,
            TokenTree::Group(g) if open && g.delimiter() == Delimiter::Brace => open = false,
            TokenTree::Group(g) if loose(g.stream()) => return true,
            // A function that is declared has no body.
            TokenTree::Punct(p) if p.as_char() == ';' => open = false,
            _ => {}
        }
        before = word;
    }
    false
}

/// The tests of one package's files that need a sandbox, by their paths.
fn asking(files: &[(String, String)]) -> Result<BTreeSet<String>, String> {
    let mut all = Vec::new();
    for (path, text) in files {
        let tokens: TokenStream = text.parse().map_err(|e| format!("{path}: {e}"))?;
        if loose(tokens.clone()) {
            return Err(format!(
                "{path}: {MUST} is named outside a function, so the tests that read it \
                 there are not found: name it in the function that asks"
            ));
        }
        functions(tokens, &mut modules(path), &mut all);
    }
    let mut ask = BTreeSet::new();
    loop {
        let known = ask.len();
        for f in &all {
            if f.asks || !f.calls.is_disjoint(&ask) {
                ask.insert(f.name.clone());
            }
        }
        if ask.len() == known {
            break;
        }
    }
    let of = |f: &Function| f.test && (f.asks || !f.calls.is_disjoint(&ask));
    Ok((all.into_iter().filter(of).map(|f| f.path)).collect())
}

/// Every test that needs a sandbox, as its package and its path. The hops are of
/// this package: `cargo xtask hop` runs them, and it is left out here.
fn needing(root: &Path) -> Result<BTreeSet<(String, String)>, String> {
    let words = ["ls-files", "-z", "-c", "-o", "--exclude-standard", "crates"];
    let words = argv_owners::git_argv(&words);
    let out = Command::new(words[0])
        .args(&words[1..])
        .current_dir(root)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err("git ls-files failed".to_owned());
    }
    let mut packages: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for path in String::from_utf8_lossy(&out.stdout).split('\0') {
        let package = path.split('/').nth(1).unwrap_or_default();
        if !path.ends_with(".rs") || package == env!("CARGO_PKG_NAME") {
            continue;
        }
        // One that is deleted here and still in the index is passed over.
        if let Ok(text) = std::fs::read_to_string(root.join(path)) {
            let of = packages.entry(package.to_owned()).or_default();
            of.push((path.to_owned(), text));
        }
    }
    let mut found = BTreeSet::new();
    for (package, files) in packages {
        if files.iter().any(|(_, text)| text.contains(MUST)) {
            let tests = asking(&files)?.into_iter();
            found.extend(tests.map(|t| (package.clone(), t)));
        }
    }
    Ok(found)
}

/// The test that a line of the runner says has passed.
fn passed(line: &str) -> Option<(String, String)> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["PASS" | "LEAK", .., binary, test] => {
            let package = binary.split("::").next().unwrap_or(binary);
            Some((package.to_owned(), (*test).to_owned()))
        }
        _ => None,
    }
}

/// What is amiss when `ran` passed of the tests `found`, `want` are written down,
/// and the runner `failed` with these words.
fn amiss(
    found: &BTreeSet<(String, String)>,
    ran: &BTreeSet<(String, String)>,
    want: usize,
    failed: Option<String>,
) -> Vec<String> {
    let left = found.difference(ran);
    let mut amiss: Vec<String> = left
        .map(|(package, test)| format!("did not run and pass: {package} {test}"))
        .collect();
    let ran = found.intersection(ran).count();
    if ran < want {
        amiss.push(format!(
            "{ran} tests that need a sandbox ran and passed, and {want} is the number \
             written down in crates/xtask/src/sandboxed.rs"
        ));
    }
    amiss.extend(failed.map(|f| format!("cargo nextest: {f}")));
    amiss
}

/// Refuses where [`MUST`] is not `said` to be 1.
fn required(said: Option<&str>) -> Result<(), String> {
    match said {
        Some("1") => Ok(()),
        _ => Err(format!(
            "{MUST} is not 1: a test without a sandbox would pass itself over"
        )),
    }
}

/// Runs the tests that need a sandbox, each of them and no other.
pub fn run(root: &Path) -> Result<(), String> {
    required(std::env::var(MUST).ok().as_deref())?;
    let found = needing(root)?;
    let packages: BTreeSet<&String> = found.iter().map(|(package, _)| package).collect();
    let filter: Vec<String> = found
        .iter()
        .map(|(package, test)| format!("(package(={package}) & test(={test}))"))
        .collect();
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut runner = Command::new(cargo)
        .args(["nextest", "run", "--locked", "--all-targets"])
        .args(packages.iter().flat_map(|p| ["-p", p.as_str()]))
        .args(["--cargo-quiet", "--color", "never", "--show-progress"])
        .args(["none", "--status-level", "pass", "--final-status-level"])
        .args(["fail", "--failure-output", "final", "--no-fail-fast"])
        .args(["--no-tests", "fail", "-E", &filter.join(" | ")])
        .current_dir(root)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cargo nextest: {e}"))?;
    let mut ran = BTreeSet::new();
    let said = runner.stderr.take().ok_or("cargo nextest has no output")?;
    for line in BufReader::new(said).split(b'\n') {
        let line = line.map_err(|e| format!("cargo nextest: {e}"))?;
        let line = String::from_utf8_lossy(&line);
        eprintln!("{line}");
        ran.extend(passed(&line));
    }
    let ended = runner.wait().map_err(|e| format!("cargo nextest: {e}"))?;
    let failed = (!ended.success()).then(|| ended.to_string());
    let amiss = amiss(&found, &ran, TESTS, failed);
    if !amiss.is_empty() {
        return Err(amiss.join("\n"));
    }
    println!("{} tests that need a sandbox ran and passed", found.len());
    Ok(())
}

#[cfg(test)]
mod tests;
