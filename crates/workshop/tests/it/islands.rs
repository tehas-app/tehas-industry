//! The pages' islands keep the kit's contract (tehas's `host/docs/frontend.md`,
//! "The island contract" and "Solid 2 in tehas"), checked over the scripts of
//! the workshop and the wizard as tehas's ratchet checks its own:
//!
//! - Only a `.render.js` file imports Solid, by a relative path to the
//!   vendored kit, by the names the kit's Solid exports, and never as
//!   `import *` or `export * from`; `html` keeps its name.
//! - An element file (`<name>.js` beside a `<name>.render.js`) and a
//!   `.model.js` file never reach Solid or the kit's drawing files
//!   (`feed.js`, `parts.js`, `state.js`, `stream.js`) but through a
//!   `.render.js` file. `press.js` and `request.js` hold no library.
//! - In a file that imports Solid, every template is an `html` template,
//!   none is joined with `+` or called as `html(…)`, and none sets `style=`.
//! - No script names Solid 1.x's API.
//! - An island's render module reads nothing from the server itself: no
//!   `fetch`, no `EventSource`, and none of a wire module's reads
//!   (`read…`, `open…`). The chat's stream is the kit's, followed for the
//!   page's controller into the page store, and the controller's two reads
//!   write the store too; the island asks it with an event. Its posts are
//!   actions that press with the kit's `press.js`.
//! - No script of the chat's or the ticket's page reads with `EventSource`
//!   or a stream reader of its own, and a wire module sends through the
//!   kit's press.
//! - No script of the wizard calls `fetch` or reads a stream itself: it
//!   reads through the kit's feed (`industry-ask.render.js`), follows its
//!   draft with the kit's stream, and presses with the kit's press from its
//!   wire module.
//!
//! The islands' models are pure, and their tests run in Node here, the
//! wizard's beside them in its own crate.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const KIT: &str = "vendor/tehas/host/fun/kit/";
const SOLID: &str = "vendor/tehas/host/fun/kit/vendor/solid.js";
/// The one file that imports Solid and draws nothing: the reads through the
/// kit's feed, a render module with no element.
const NO_DRAWING: [&str; 1] = ["crates/workshop/assets/industry-ask.render.js"];
const DRAWING: [&str; 4] = ["feed.js", "parts.js", "state.js", "stream.js"];

/// What the kit's Solid exports (tehas's `host/docs/frontend.md`).
const EXPORTS: [&str; 27] = [
    "createSignal",
    "createMemo",
    "createStore",
    "createRoot",
    "createEffect",
    "createRenderEffect",
    "onCleanup",
    "onSettled",
    "untrack",
    "flush",
    "isPending",
    "latest",
    "refresh",
    "action",
    "createOptimistic",
    "createOptimisticStore",
    "snapshot",
    "getOwner",
    "runWithOwner",
    "For",
    "Show",
    "Switch",
    "Match",
    "Loading",
    "Errored",
    "render",
    "html",
];

const OLD_NAMES: [&str; 14] = [
    "createResource",
    "startTransition",
    "useTransition",
    "batch(",
    "onMount",
    "Suspense",
    "ErrorBoundary",
    "createMutable",
    "produce(",
    "mergeProps",
    "splitProps",
    "solid-js/web",
    "solid-js/store",
    "solid-js/html",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Every page script of the two sites, by its path from the root.
fn scripts() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for site in ["workshop", "wizard"] {
        let dir = format!("crates/{site}/assets");
        for entry in std::fs::read_dir(root().join(&dir)).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".js") && !name.contains(".test.") {
                out.insert(
                    format!("{dir}/{name}"),
                    std::fs::read_to_string(&path).unwrap(),
                );
            }
        }
    }
    out
}

/// `path` from the folder `dir`, both from the root, as a browser resolves it.
fn resolve(dir: &str, path: &str) -> String {
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

/// One import or re-export: what it takes, from where, and whether it is
/// a dynamic `import()`.
#[derive(Debug)]
struct Import {
    names: String,
    from: String,
    dynamic: bool,
    export: bool,
}

/// The imports of `text`, static and dynamic, outside comments.
fn imports(text: &str) -> Vec<Import> {
    let code = code_only(text);
    let mut out = Vec::new();
    for keyword in ["import", "export"] {
        let mut at = 0;
        while let Some(i) = code[at..].find(keyword) {
            let start = at + i;
            at = start + keyword.len();
            let before = code[..start].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.' || c == '$') {
                continue;
            }
            let rest = &code[at..];
            if keyword == "import" && rest.trim_start().starts_with('(') {
                let inner = rest.trim_start()[1..].trim_start();
                if let Some(q) = inner.chars().next().filter(|c| *c == '"' || *c == '\'')
                    && let Some(end) = inner[1..].find(q)
                {
                    out.push(Import {
                        names: String::new(),
                        from: inner[1..1 + end].to_owned(),
                        dynamic: true,
                        export: false,
                    });
                }
                continue;
            }
            let Some(semi) = rest.find(';') else { continue };
            let statement = &rest[..semi];
            let (names, from) = match statement.rsplit_once("from") {
                Some((names, from)) => (names.trim(), from.trim()),
                None if keyword == "import" => ("", statement.trim()),
                None => continue,
            };
            let quoted = from
                .strip_prefix('"')
                .and_then(|f| f.strip_suffix('"'))
                .or_else(|| from.strip_prefix('\'').and_then(|f| f.strip_suffix('\'')));
            if let Some(from) = quoted {
                out.push(Import {
                    names: names.to_owned(),
                    from: from.to_owned(),
                    dynamic: false,
                    export: keyword == "export",
                });
            }
        }
    }
    out
}

/// `text` with its comments blanked out, strings kept. Read for imports
/// only: a `//` inside a template counts as a comment here.
fn code_only(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            out.push(' ');
            continue;
        }
        if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            let start = i;
            i += 1;
            while i < b.len() && b[i] != q && b[i] != b'\n' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
            out.push_str(&text[start..i]);
            continue;
        }
        let c = text[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// What a file's templates are: each one's tag (the word before its
/// backtick, empty for none), its text outside `${}`, and whether a `+`
/// stands next to it. And whether `html` is called as a function.
#[derive(Debug, Default)]
struct Templates {
    tags: Vec<String>,
    text: Vec<String>,
    joined: bool,
    called: bool,
}

fn templates(text: &str) -> Templates {
    #[derive(PartialEq)]
    enum Ctx {
        Template,
        Expr(usize),
    }
    // Comments are skipped here, in code only: a template's text may hold
    // `//`, as a component's closing tag `<//>` does.
    let code = text;
    let b = code.as_bytes();
    let mut out = Templates::default();
    let mut stack: Vec<Ctx> = Vec::new();
    // The last word and the last mark of code, past spaces.
    let mut word = String::new();
    let mut last = b' ';
    let mut before_word = b' ';
    let mut in_word = false;
    let mut i = 0;
    while i < b.len() {
        let in_template = stack.last() == Some(&Ctx::Template);
        if in_template {
            match b[i] {
                b'\\' => i += 2,
                b'`' => {
                    stack.pop();
                    i += 1;
                    let next = code[i..].trim_start().bytes().next();
                    if next == Some(b'+') {
                        out.joined = true;
                    }
                    last = b'`';
                    word.clear();
                }
                b'$' if b.get(i + 1) == Some(&b'{') => {
                    stack.push(Ctx::Expr(0));
                    i += 2;
                    last = b'{';
                    word.clear();
                }
                _ => {
                    if let Some(t) = out.text.last_mut() {
                        t.push(b[i] as char);
                    }
                    i += 1;
                }
            }
            continue;
        }
        let c = b[i];
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        match c {
            b'"' | b'\'' => {
                i += 1;
                while i < b.len() && b[i] != c {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
                last = c;
                word.clear();
                continue;
            }
            b'`' => {
                out.tags.push(if last == b'w' {
                    word.clone()
                } else {
                    String::new()
                });
                out.text.push(String::new());
                if last == b'+' || (last == b'w' && before_word == b'+') {
                    out.joined = true;
                }
                stack.push(Ctx::Template);
                i += 1;
                continue;
            }
            b'{' => {
                if let Some(Ctx::Expr(d)) = stack.last_mut() {
                    *d += 1;
                }
            }
            b'}' => match stack.last_mut() {
                Some(Ctx::Expr(0)) => {
                    stack.pop();
                    i += 1;
                    continue;
                }
                Some(Ctx::Expr(d)) => *d -= 1,
                _ => {}
            },
            _ => {}
        }
        let word_char = c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
        if word_char {
            if !in_word {
                word.clear();
                before_word = last;
            }
            word.push(c as char);
            last = b'w';
        }
        in_word = word_char;
        if !word_char && !c.is_ascii_whitespace() {
            if c == b'(' && last == b'w' && word == "html" {
                out.called = true;
            }
            last = c;
        }
        i += 1;
    }
    out
}

/// The names an import takes: `{ a, b as c }` gives a and b, `* as x` gives
/// `*`, a default import gives `default`.
fn names(clause: &str) -> Vec<(String, Option<String>)> {
    let clause = clause.trim();
    if clause.is_empty() {
        return Vec::new();
    }
    if clause.starts_with('*') {
        return vec![("*".to_owned(), None)];
    }
    let Some(open) = clause.find('{') else {
        return vec![("default".to_owned(), None)];
    };
    let inner = clause[open + 1..].trim_end().trim_end_matches('}');
    inner
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| match n.split_once(" as ") {
            Some((a, b)) => (a.trim().to_owned(), Some(b.trim().to_owned())),
            None => (n.to_owned(), None),
        })
        .collect()
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// Whether `path` reaches Solid or a drawing kit file by its relative
/// imports, never passing through a `.render.js` file; `own` is the one
/// dynamic import it may make, its own render module.
fn reaches_drawing(
    path: &str,
    all: &BTreeMap<String, String>,
    own: Option<&str>,
) -> Option<String> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![path.to_owned()];
    while let Some(file) = todo.pop() {
        if !seen.insert(file.clone()) {
            continue;
        }
        let text = match all.get(&file) {
            Some(t) => t.clone(),
            None => std::fs::read_to_string(root().join(&file)).unwrap_or_default(),
        };
        for import in imports(&text) {
            let to = resolve(dir_of(&file), &import.from);
            if import.dynamic && file == path && Some(to.as_str()) == own {
                continue;
            }
            let drawing = to == SOLID || DRAWING.iter().any(|d| to == format!("{KIT}{d}"));
            if drawing {
                return Some(format!("{file} imports {to}"));
            }
            if to.ends_with(".render.js") {
                continue;
            }
            todo.push(to);
        }
    }
    None
}

#[test]
fn only_a_render_module_imports_solid_and_by_its_names() {
    let all = scripts();
    let mut solid_users = 0;
    for (path, text) in &all {
        for import in imports(text) {
            let to = resolve(dir_of(path), &import.from);
            let bare = !import.from.starts_with("./") && !import.from.starts_with("../");
            assert!(!bare, "{path}: imports {:?} by a bare name", import.from);
            if to != SOLID {
                assert!(
                    !to.contains("/vendor/") || to.starts_with(KIT),
                    "{path}: imports {to}, a library outside the kit"
                );
                continue;
            }
            solid_users += 1;
            assert!(
                path.ends_with(".render.js"),
                "{path}: imports Solid; only a .render.js file may"
            );
            assert!(!import.dynamic, "{path}: loads Solid with import()");
            let names = names(&import.names);
            assert!(!names.is_empty(), "{path}: imports Solid for its effects");
            for (name, rename) in names {
                assert!(
                    name != "*",
                    "{path}: {} * from Solid",
                    if import.export { "export" } else { "import" }
                );
                assert!(
                    EXPORTS.contains(&name.as_str()),
                    "{path}: imports {name}, which the kit's Solid does not export"
                );
                assert!(
                    name != "html" || rename.is_none(),
                    "{path}: renames html, which the template checks read by its name"
                );
            }
        }
    }
    assert!(solid_users >= 3, "{solid_users} imports of Solid");
}

#[test]
fn an_element_or_a_model_never_reaches_solid() {
    let all = scripts();
    let mut elements = 0;
    for path in all.keys() {
        let render = path.strip_suffix(".js").map(|s| format!("{s}.render.js"));
        let is_element = !path.ends_with(".render.js")
            && !path.ends_with(".model.js")
            && render.as_ref().is_some_and(|r| all.contains_key(r));
        if is_element {
            elements += 1;
        }
        if is_element || path.ends_with(".model.js") {
            let own = if is_element { render.as_deref() } else { None };
            if let Some(why) = reaches_drawing(path, &all, own) {
                panic!("{path} reaches Solid or the kit's drawing: {why}");
            }
        }
    }
    assert!(elements >= 3, "{elements} island elements");
}

#[test]
fn an_islands_render_module_reads_nothing_from_the_server() {
    let all = scripts();
    let mut islands = 0;
    for path in all.keys() {
        let Some(render) = path.strip_suffix(".js").map(|s| format!("{s}.render.js")) else {
            continue;
        };
        if path.ends_with(".render.js") || path.ends_with(".model.js") {
            continue;
        }
        let Some(text) = all.get(&render) else {
            continue;
        };
        islands += 1;
        let code = code_only(text);
        for read in ["fetch(", "EventSource"] {
            assert!(!code.contains(read), "{render} reads with {read}");
        }
        for i in imports(text)
            .iter()
            .filter(|i| i.from.ends_with(".wire.js"))
        {
            for (name, _) in names(&i.names) {
                assert!(
                    !name.starts_with("read") && !name.starts_with("open"),
                    "{render} imports the read {name} from {}",
                    i.from
                );
            }
        }
    }
    assert!(islands >= 3, "{islands} islands");
}

#[test]
fn a_render_modules_templates_are_html_templates_with_no_style() {
    let mut undrawn = Vec::new();
    for (path, text) in scripts() {
        let uses_solid = imports(&text)
            .iter()
            .any(|i| resolve(dir_of(&path), &i.from) == SOLID);
        if !uses_solid {
            continue;
        }
        let t = templates(&text);
        if NO_DRAWING.contains(&path.as_str()) {
            assert!(t.tags.is_empty(), "{path} draws; take it off NO_DRAWING");
            undrawn.push(path.clone());
        } else {
            assert!(!t.tags.is_empty(), "{path}: no html template");
        }
        for (n, tag) in t.tags.iter().enumerate() {
            assert_eq!(
                tag,
                "html",
                "{path}: template {n} is tagged {tag:?}, not html; text goes in as an expression: {:?}",
                t.text.get(n)
            );
        }
        assert!(!t.joined, "{path}: a template joined with +");
        assert!(!t.called, "{path}: html called as a function");
        for chunk in &t.text {
            let squeezed: String = chunk.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(
                !squeezed.contains("style="),
                "{path}: a style attribute in a template"
            );
        }
        assert!(
            !text.contains("setAttribute(\"style\"") && !text.contains("setAttribute('style'"),
            "{path}"
        );
    }
    assert_eq!(
        undrawn, NO_DRAWING,
        "the files that import Solid and draw nothing"
    );
}

/// industry-ask.render.js keys its reads by the options the kit keys a feed by.
#[test]
fn the_reads_are_keyed_as_the_kits_feeds() {
    let line = |path: &str| {
        let text = std::fs::read_to_string(root().join(path)).unwrap();
        text.lines()
            .find(|l| l.starts_with("const KEYED = "))
            .unwrap_or_else(|| panic!("{path}: no KEYED"))
            .to_owned()
    };
    assert_eq!(line(NO_DRAWING[0]), line(&format!("{KIT}feed.js")));
}

#[test]
fn the_template_checks_see_what_they_refuse() {
    let t = templates(
        "const a = html`<p>${() => x}</p>`;\nconst b = html /* c */ `<i style = \"x\">`;\n",
    );
    assert_eq!(t.tags, ["html", "html"]);
    assert!(t.text[1].contains("style = "));
    assert!(!t.joined && !t.called);
    let t = templates("const a = html`<p>${`<b>${y}</b>`}</p>`;");
    assert_eq!(t.tags, ["html", ""]);
    // A component's closing tag is no comment.
    let t = templates("x = html`<${Show}><p>a</p><//>`; // `not a template`\ny = 1;");
    assert_eq!(t.tags, ["html"]);
    assert!(templates("x = html`<a>` + html`<b>`;").joined);
    assert!(templates("x = \"<a>\" + html`<b>`;").joined);
    assert!(templates("x = html (strings);").called);
    assert!(!templates("import { html } from \"./s.js\";").called);
    let i = imports(
        "import {\n  For,\n  html as h,\n} from \"./a.js\";\nexport * from \"./b.js\";\n// import \"./c.js\";\nload(() => import(\"./d.js\"));\n",
    );
    let got: Vec<(&str, bool, bool)> = i
        .iter()
        .map(|i| (i.from.as_str(), i.dynamic, i.export))
        .collect();
    assert_eq!(
        got,
        [
            ("./a.js", false, false),
            ("./d.js", true, false),
            ("./b.js", false, true)
        ]
    );
    assert_eq!(
        names(&i[0].names),
        [
            ("For".to_owned(), None),
            ("html".to_owned(), Some("h".to_owned()))
        ]
    );
    assert_eq!(names("* as S"), [("*".to_owned(), None)]);
}

#[test]
fn no_script_names_solid_1x() {
    for (path, text) in scripts() {
        for old in OLD_NAMES {
            assert!(
                !text.contains(old),
                "{path} names {old}, which is Solid 1.x"
            );
        }
    }
}

/// The islands' models in Node, with no document ([`testing::node`]: under
/// CI a missing Node fails, elsewhere it is a skip that says so): the
/// workshop's and the wizard's.
#[test]
fn the_island_models_pass_their_node_tests() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut files: Vec<PathBuf> = Vec::new();
    for site in ["workshop", "wizard"] {
        let tests = root().join(format!("crates/{site}/tests"));
        let found: Vec<PathBuf> = std::fs::read_dir(&tests)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().ends_with(".test.mjs"))
            .collect();
        assert!(!found.is_empty(), "no model tests in {}", tests.display());
        files.extend(found);
    }
    files.sort();
    let mut args = vec![std::ffi::OsStr::new("--test")];
    args.extend(files.iter().map(|f| f.as_os_str()));
    let Some(out) = testing::node::run(&dir, &args, "the island models' tests") else {
        return;
    };
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The name the property files of the models end with. The test below
/// holds the one list of those files.
const PROPS_SUFFIX: &str = "_props.test.mjs";

/// The one list of the property files, held here: the pull request's run
/// and the release gate's run of them (the test below, and the step of
/// `scripts/verify.sh` that names this one) both read it.
const PROPERTY_FILES: [&str; 5] = [
    "crates/wizard/tests/wizard_props.test.mjs",
    "crates/workshop/tests/chat_bar_props.test.mjs",
    "crates/workshop/tests/chat_queue_props.test.mjs",
    "crates/workshop/tests/chat_talk_props.test.mjs",
    "crates/workshop/tests/ticket_props.test.mjs",
];

/// The release gate's run of the property files (std4's R13, the written
/// departure of #2438 that the gate step ends): with
/// `INDUSTRY_PROPERTY_RUNS=release` the runner of each file runs every
/// property at the larger number it names beside its call. Outside that
/// setting the test is a skip that says nothing: the pull request's run of
/// a hundred cases of each property is
/// [`the_island_models_pass_their_node_tests`], and the runner refuses any
/// other value of the setting, so the release numbers run exactly once, in
/// the gate's own step.
#[test]
fn the_property_files_run_at_their_larger_numbers() {
    if std::env::var_os("INDUSTRY_PROPERTY_RUNS").as_deref()
        != Some(std::ffi::OsStr::new("release"))
    {
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let files: Vec<PathBuf> = PROPERTY_FILES.iter().map(|f| root().join(f)).collect();
    let mut args = vec![std::ffi::OsStr::new("--test")];
    args.extend(files.iter().map(|f| f.as_os_str()));
    let Some(out) = testing::node::run(&dir, &args, "the property tests at the release numbers")
    else {
        return;
    };
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The property files beside the models are named in full, and every one
/// of them is a Node test file, so
/// [`the_island_models_pass_their_node_tests`] runs them on every pull request.
#[test]
fn the_property_files_are_named_and_are_node_tests() {
    let expected = PROPERTY_FILES;
    let mut found: Vec<String> = Vec::new();
    for site in ["workshop", "wizard"] {
        let tests = root().join(format!("crates/{site}/tests"));
        for entry in std::fs::read_dir(&tests).unwrap() {
            let path = entry.unwrap().path();
            let name = path.to_string_lossy().into_owned();
            if name.ends_with(PROPS_SUFFIX) {
                found.push(
                    path.strip_prefix(root())
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    found.sort();
    assert_eq!(found, expected, "the property files beside the models");
    for name in &found {
        let text = std::fs::read_to_string(root().join(name)).unwrap();
        assert!(
            text.contains("import { test } from \"node:test\""),
            "{name} is no Node test file: it does not name the runner"
        );
    }
}

#[test]
fn the_workshops_streams_and_presses_are_the_kits() {
    let all = scripts();
    // The chat's and the ticket's pages; the landing page is not moved yet.
    let pages = ["chat.js", "ticket.js", "industry-chat", "industry-ticket"];
    let workshop: Vec<(&String, &String)> = all
        .iter()
        .filter(|(p, _)| {
            p.strip_prefix("crates/workshop/assets/")
                .is_some_and(|name| pages.iter().any(|n| name.starts_with(n)))
        })
        .collect();
    for (path, text) in &workshop {
        let code = code_only(text);
        assert!(
            !code.contains("EventSource"),
            "{path} reads with EventSource"
        );
        assert!(!code.contains("getReader("), "{path} reads a stream itself");
    }
    let wires: Vec<_> = workshop
        .iter()
        .filter(|(p, _)| p.ends_with(".wire.js"))
        .collect();
    assert!(wires.len() >= 2, "{} wire modules", wires.len());
    for (path, text) in wires {
        let press = imports(text)
            .iter()
            .any(|i| resolve(dir_of(path), &i.from) == format!("{KIT}press.js"));
        assert!(press, "{path} does not press with the kit");
        assert!(
            !code_only(text).contains("method: \"POST\""),
            "{path} posts with a fetch of its own"
        );
    }
}

#[test]
fn the_wizard_reads_streams_and_presses_with_the_kit() {
    let all = scripts();
    const ASK: &str = "crates/workshop/assets/industry-ask.render.js";
    let ask = &all[ASK];
    assert!(
        imports(ask)
            .iter()
            .any(|i| resolve(dir_of(ASK), &i.from) == format!("{KIT}feed.js")),
        "{ASK} does not read with the kit's feed"
    );
    let site = "wizard";
    let dir = format!("crates/{site}/assets/");
    let own: Vec<(&String, &String)> = all.iter().filter(|(p, _)| p.starts_with(&dir)).collect();
    assert!(own.len() >= 5, "{site}: {} scripts", own.len());
    for (path, text) in &own {
        let code = code_only(text);
        for read in ["fetch(", "EventSource", "getReader(", "XMLHttpRequest"] {
            assert!(!code.contains(read), "{path} reads with {read}");
        }
    }
    let uses = |file: &str, to: &str| {
        let path = format!("{dir}{file}");
        imports(&all[&path])
            .iter()
            .any(|i| resolve(dir_of(&path), &i.from) == to)
    };
    let render = format!("industry-{site}.render.js");
    let wire = format!("industry-{site}.wire.js");
    assert!(uses(&render, ASK), "{render} does not read through {ASK}");
    assert!(
        uses(&wire, &format!("{KIT}press.js")),
        "{wire} does not press with the kit"
    );
    assert!(
        uses(&render, &format!("crates/{site}/assets/{wire}")),
        "{render} does not send through {wire}"
    );
    assert!(
        imports(&all["crates/wizard/assets/industry-wizard.render.js"])
            .iter()
            .any(|i| i.from.ends_with("/kit/stream.js")),
        "the wizard does not follow its draft with the kit's stream"
    );
}
