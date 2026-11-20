//! `cargo xtask web`: the scripts and styles of the workshop, the wizard and
//! the concierge get names that hold a hash of their bytes, written to a
//! generated `assets.rs` in each crate that its pages and server read. A changed file gets a new name, so the server can let a
//! browser keep every file for good, and a page never runs a stale script.
//!
//! The scripts are JavaScript modules that import each other by relative
//! path, as the files lie in the repository, so `tsc`, Node and the test
//! pages read them as they are. A site loads them one of two ways
//! ([`Loading`]). With an import map, the generated file holds the map that
//! points each path a browser asks for at the name with the hash. With
//! none, a page names only its entry script by hash, and the server answers
//! each path an import asks for with that file under its plain name. Either
//! way the file says, for each script, what it imports, which its page
//! preloads.
//!
//! Nothing is transformed: the bytes served are the bytes in `assets/`. The
//! step runs by hand, never from `build.rs`, and the gate checks that the
//! generated file is the one the step would write now.

use std::path::Path;

use crate::sha256_hex;

/// Where a crate's pages find their files: a folder, from the repository's
/// root, and the names taken from it, or every file when `only` is empty.
/// With `pick`, a stylesheet is served as only its rules with those
/// selectors ([`web_kit::theme::pick`]), and its name holds the hash of what
/// is served.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub dir: &'static str,
    pub only: &'static [&'static str],
    pub pick: &'static [&'static str],
    /// With no import map, its scripts are served at their path in the
    /// repository, where the relative imports of a site's own scripts point.
    pub keep_path: bool,
}

/// How a site's pages load the scripts their entry script imports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loading {
    /// An import map in the page, an inline script its policy allows by
    /// hash, points each path at the name with the hash.
    Map,
    /// No import map, so no inline script: each import is answered at the
    /// path it asks for, under the file's plain name, and checked before
    /// each use. Only the entry scripts the pages name are hashed.
    Plain,
}

/// One crate's generated `assets.rs`: where it is written, the path its
/// server answers the files under, and the folders the files come from.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub generated: &'static str,
    pub prefix: &'static str,
    pub sources: &'static [Source],
    pub loading: Loading,
}

/// The workshop's files, from the repository's root.
pub const WORKSHOP_ASSETS: &str = "crates/workshop/assets";

/// The factory's theme as the pinned tehas release ships it. No crate keeps
/// a copy: each serves this file, naming its fonts where it keeps them.
pub const THEME: Source = Source {
    dir: "vendor/tehas/host/fun",
    only: &["theme-beesknees26.css"],
    pick: &[],
    keep_path: false,
};

/// The rules of the factory dashboard's stylesheet that the workshop's pages
/// share, as the pinned tehas release writes them: the base, the top bar, the
/// panels and the foot. `chat.css` loads after them and keeps only what
/// differs.
pub const BUSINESS: Source = Source {
    dir: "vendor/tehas/host/fun",
    only: &[web_kit::theme::BUSINESS_NAME],
    pick: &web_kit::theme::SHARED,
    keep_path: false,
};

/// tehas's front-end kit as the vendored folder holds it: the island base,
/// the feeds, the streams and presses with their request helpers, the page
/// stores, the shared parts and its stylesheet, and
/// beside them Solid as one module. A page that loads no island loads none
/// of it.
pub const KIT: Source = Source {
    dir: "vendor/tehas/host/fun/kit",
    only: &[
        "island.js",
        "feed.js",
        "request.js",
        "stream.js",
        "press.js",
        "state.js",
        "parts.js",
        "kit.css",
    ],
    pick: &[],
    keep_path: true,
};

/// The kit's scripts a page needs that draws in Solid with no island and
/// no stream: its feeds, presses and page stores, and none of its rules.
pub const KIT_SCRIPTS: Source = Source {
    dir: KIT.dir,
    only: &["feed.js", "request.js", "press.js", "state.js"],
    pick: &[],
    keep_path: true,
};

/// Solid, the kit's one library.
pub const SOLID: Source = Source {
    dir: "vendor/tehas/host/fun/kit/vendor",
    only: &["solid.js"],
    pick: &[],
    keep_path: true,
};

/// The workshop serves its files, the theme, the dashboard's stylesheet and
/// the kit at the root of each of its sites, with no import map: its pages'
/// policy allows no script inside a page.
pub const WORKSHOP: Target = Target {
    generated: "crates/workshop/src/assets.rs",
    prefix: "/",
    sources: &[
        Source {
            dir: WORKSHOP_ASSETS,
            only: &[],
            pick: &[],
            keep_path: false,
        },
        THEME,
        BUSINESS,
        KIT,
        SOLID,
    ],
    loading: Loading::Plain,
};

/// The workshop's helpers, its one-off reads through the kit's feed, and
/// industry's additions to the theme, which the wizard's and the
/// concierge's pages share. Their scripts import the
/// helpers from the repository's root
/// (`../../../crates/workshop/assets/kit.js`), so a browser asks for them
/// at their path in the repository, from `/assets/` as from anywhere.
pub const HELPERS: Source = Source {
    dir: WORKSHOP_ASSETS,
    only: &["kit.js", "industry-ask.render.js", "theme-industry.css"],
    pick: &[],
    keep_path: true,
};

/// The wizard serves under `/assets/` its own files, the theme, the
/// workshop's files its page shares and the kit, with no import map: its
/// page's policy allows no script inside the page.
pub const WIZARD: Target = Target {
    generated: "crates/wizard/src/assets.rs",
    prefix: "/assets/",
    sources: &[
        Source {
            dir: "crates/wizard/assets",
            only: &[],
            pick: &[],
            keep_path: false,
        },
        HELPERS,
        THEME,
        KIT,
        SOLID,
    ],
    loading: Loading::Plain,
};

/// The concierge serves under `/assets/` its own files, the workshop's
/// helpers and industry's additions to the theme, the theme and the kit's
/// scripts, with no import map, as the wizard does. Its page holds no
/// island.
pub const CONCIERGE: Target = Target {
    generated: "crates/concierge/src/assets.rs",
    prefix: "/assets/",
    sources: &[
        Source {
            dir: "crates/concierge/assets",
            only: &[],
            pick: &[],
            keep_path: false,
        },
        HELPERS,
        THEME,
        KIT_SCRIPTS,
        SOLID,
    ],
    loading: Loading::Plain,
};

/// Every generated file `cargo xtask web` writes.
pub const TARGETS: [Target; 3] = [WORKSHOP, WIZARD, CONCIERGE];

/// One file a page loads: its name, the folder it lies in, the path
/// `include_bytes!` reads it by from the generated file, and its bytes.
#[derive(Clone, Debug)]
pub struct File {
    pub name: String,
    pub dir: String,
    pub include: String,
    pub bytes: Vec<u8>,
    /// [`Source::keep_path`].
    pub keep_path: bool,
}

impl File {
    /// A file beside the crate's own `src/`, as the workshop's are.
    pub fn local(name: &str, bytes: &[u8]) -> File {
        File {
            name: name.to_owned(),
            dir: "assets".to_owned(),
            include: format!("../assets/{name}"),
            bytes: bytes.to_vec(),
            keep_path: false,
        }
    }
}

/// How many hex characters of the SHA-256 a name carries.
pub const HASH_LEN: usize = 8;

/// The type a file is served with, by its extension. Only scripts and
/// styles are named by hash: the fonts and the favicon keep their names,
/// since the theme names its fonts by path.
pub fn kind(name: &str) -> Option<&'static str> {
    if name.contains(".test.") {
        return None;
    }
    if name.ends_with(".js") {
        Some("JS")
    } else if name.ends_with(".css") {
        Some("CSS")
    } else {
        None
    }
}

/// `chat.js` with the hash of `bytes`: `chat.0a1b2c3d.js`.
pub fn hashed_name(name: &str, bytes: &[u8]) -> String {
    let hash = &sha256_hex(bytes)[..HASH_LEN];
    match name.rsplit_once('.') {
        Some((stem, ext)) => format!("{stem}.{hash}.{ext}"),
        None => format!("{name}.{hash}"),
    }
}

/// The constant that holds a file's path: `chat.js` is `CHAT_JS`.
pub fn constant(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// The text of `assets.rs` for `files`, each served under `prefix`, for a
/// site with an import map.
pub fn generate(prefix: &str, files: &[File]) -> Result<String, String> {
    generate_as(Loading::Map, prefix, files)
}

/// The text of `assets.rs` for `files`, each served under `prefix`, loaded
/// as `loading` says. Files that are not scripts or styles are left out.
/// The text is as rustfmt writes it, since the gate checks the format too.
pub fn generate_as(loading: Loading, prefix: &str, files: &[File]) -> Result<String, String> {
    if !prefix.starts_with('/') || !prefix.ends_with('/') {
        return Err(format!("{prefix:?}: a prefix starts and ends with /"));
    }
    let mut named: Vec<(&str, &str, &File, String)> = Vec::new();
    for file in files {
        let name = file.name.as_str();
        let Some(kind) = kind(name) else { continue };
        let ok = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_');
        if !ok {
            return Err(format!("{name:?}: an asset name is letters, digits, . - _"));
        }
        if file.include.contains(['"', '\\']) {
            return Err(format!("{:?}: not a path to include", file.include));
        }
        named.push((name, kind, file, hashed_name(name, &file.bytes)));
    }
    named.sort_by(|a, b| a.0.cmp(b.0));
    let mut seen = std::collections::BTreeSet::new();
    for (name, _, _, _) in &named {
        if !seen.insert(constant(name)) {
            return Err(format!(
                "{name}: two files give the constant {}",
                constant(name)
            ));
        }
    }
    let modules: Vec<&File> = named
        .iter()
        .filter(|(_, kind, _, _)| *kind == "JS")
        .map(|(_, _, file, _)| *file)
        .collect();
    let graph = match loading {
        Loading::Map => module_graph(prefix, &modules)?,
        Loading::Plain => plain_graph(prefix, &modules)?,
    };
    let mut out = String::from(HEAD);
    for (name, _, _, hashed) in &named {
        out.push_str(&format!(
            "/// `{name}` as the pages name it.\npub const {}: &str = \"{prefix}{hashed}\";\n",
            constant(name)
        ));
    }
    out.push_str(&format!(
        "\n/// Every file above, for the server.\npub const FILES: [Asset; {}] = [\n",
        named.len()
    ));
    for (name, kind, file, _) in &named {
        out.push_str(&format!(
            "    Asset {{\n        path: {},\n        kind: {kind},\n        bytes: include_bytes!(\"{}\"),\n    }},\n",
            constant(name),
            file.include
        ));
    }
    out.push_str("];\n");
    let map: Vec<String> = graph
        .map
        .iter()
        .map(|(path, to)| format!("(\"{path}\", {to})"))
        .collect();
    match loading {
        Loading::Map => {
            out.push_str(
                "\n/// The import map: each path a script imports another by, as a browser\n\
                 /// asks for it, and the name that holds the hash of that file.\n",
            );
            out.push_str(&array("IMPORTS", "(&str, &str)", &map));
        }
        Loading::Plain => {
            out.push_str(
                "\n/// Each path a script imports another by, as a browser asks for it with\n\
                 /// no import map, and the file the server answers it with, under that\n\
                 /// plain name.\n",
            );
            out.push_str(&array("PLAIN", "(&str, &str)", &map));
        }
    }
    let plain_of: std::collections::BTreeMap<&str, &str> = graph
        .map
        .iter()
        .map(|(path, to)| (to.as_str(), path.as_str()))
        .collect();
    for (name, deps) in &graph.closure {
        out.push_str(&format!(
            "\n/// What `{name}` imports, by itself or through another script: its\n\
             /// page preloads them.\n"
        ));
        let deps: Vec<String> = match loading {
            Loading::Map => deps.iter().cloned().collect(),
            Loading::Plain => {
                let mut paths: Vec<String> = deps
                    .iter()
                    .map(|d| format!("\"{}\"", plain_of.get(d.as_str()).unwrap_or(&"")))
                    .collect();
                paths.sort();
                paths
            }
        };
        out.push_str(&array(
            &format!("{}_IMPORTS", constant(name)),
            "&str",
            &deps,
        ));
    }
    Ok(out)
}

/// A constant array as rustfmt writes it: on one line while it is short,
/// else one item to a line.
fn array(name: &str, item: &str, items: &[String]) -> String {
    let head = format!("pub const {name}: [{item}; {}] = [", items.len());
    let inner = items.join(", ");
    if items.is_empty() || (inner.len() <= 60 && head.len() + inner.len() + 2 <= 100) {
        return format!("{head}{inner}];\n");
    }
    let mut out = format!("{head}\n");
    for i in items {
        out.push_str(&format!("    {i},\n"));
    }
    out.push_str("];\n");
    out
}

/// How a target's scripts import each other: the import map, from the path a
/// browser asks for to the constant of the file, and for each script that
/// imports any, the constants of all it imports, by itself or through
/// another.
#[derive(Debug, Default)]
pub struct Graph {
    pub map: std::collections::BTreeMap<String, String>,
    pub closure: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
}

/// The [`Graph`] of `modules`, served under `prefix`. Every script is served
/// from the same folder, `prefix`, whatever folder it lies in, so an import
/// is asked for at its path from `prefix`. A script that imports a file the
/// site does not serve, or two files asked for at one path, stop the step:
/// the page would break in a browser.
pub fn module_graph(prefix: &str, modules: &[&File]) -> Result<Graph, String> {
    let mut graph = Graph::default();
    let mut direct: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    let mut asked: std::collections::BTreeMap<String, String> = Default::default();
    for module in modules {
        let text = std::str::from_utf8(&module.bytes)
            .map_err(|e| format!("{}/{}: {e}", module.dir, module.name))?;
        let mut deps = Vec::new();
        for spec in imports(text).map_err(|e| format!("{}/{}: {e}", module.dir, module.name))? {
            if !spec.starts_with("./") && !spec.starts_with("../") {
                return Err(format!(
                    "{}/{}: imports {spec:?}; a script imports a file by its relative path",
                    module.dir, module.name
                ));
            }
            let file = resolve(&module.dir, &spec);
            let Some(to) = modules.iter().find(|m| resolve(&m.dir, &m.name) == file) else {
                return Err(format!(
                    "{}/{}: imports {spec}, which this site does not serve",
                    module.dir, module.name
                ));
            };
            let path = format!("/{}", resolve(prefix, &spec));
            if let Some(was) = asked.get(&path).filter(|was| **was != file) {
                return Err(format!("{path} is asked for as both {was} and {file}"));
            }
            asked.insert(path.clone(), file);
            let to = constant(&to.name);
            graph.map.insert(path, to.clone());
            deps.push(to);
        }
        direct.insert(module.name.as_str(), deps);
    }
    graph.closure = closure(modules, &direct);
    Ok(graph)
}

/// Where a script is served under its plain name on a site with no import
/// map: at `prefix` beside the site's own scripts, or at its path in the
/// repository ([`File::keep_path`]).
pub fn plain_path(prefix: &str, module: &File) -> String {
    if module.keep_path {
        format!("/{}/{}", module.dir, module.name)
    } else {
        format!("{prefix}{}", module.name)
    }
}

/// The [`Graph`] of `modules` on a site with no import map, served under
/// `prefix`: the map is from each path an import asks for to the file the
/// server answers it with. A browser resolves an import from where the
/// importing script was loaded: a page's entry script by its hashed name at
/// `prefix`, any other at its [`plain_path`]. An import that does not land
/// on the plain path of the file it names stops the step, as does a script
/// that imports a file the site does not serve.
pub fn plain_graph(prefix: &str, modules: &[&File]) -> Result<Graph, String> {
    let mut graph = Graph::default();
    let mut direct: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
    for module in modules {
        let text = std::str::from_utf8(&module.bytes)
            .map_err(|e| format!("{}/{}: {e}", module.dir, module.name))?;
        let from = plain_path(prefix, module);
        let from_dir = from.rsplit_once('/').map_or("", |(dir, _)| dir);
        let mut deps = Vec::new();
        for spec in imports(text).map_err(|e| format!("{}/{}: {e}", module.dir, module.name))? {
            if !spec.starts_with("./") && !spec.starts_with("../") {
                return Err(format!(
                    "{}/{}: imports {spec:?}; a script imports a file by its relative path",
                    module.dir, module.name
                ));
            }
            let file = resolve(&module.dir, &spec);
            let Some(to) = modules.iter().find(|m| resolve(&m.dir, &m.name) == file) else {
                return Err(format!(
                    "{}/{}: imports {spec}, which this site does not serve",
                    module.dir, module.name
                ));
            };
            let asked = format!("/{}", resolve(from_dir, &spec));
            let served = plain_path(prefix, to);
            if asked != served {
                return Err(format!(
                    "{}/{}: imports {spec}, which a browser asks for at {asked}; \
                     the site serves {file} at {served}",
                    module.dir, module.name
                ));
            }
            let to = constant(&to.name);
            graph.map.insert(asked, to.clone());
            deps.push(to);
        }
        direct.insert(module.name.as_str(), deps);
    }
    graph.closure = closure(modules, &direct);
    Ok(graph)
}

/// For each script that imports any, all it imports, by itself or through
/// another, from what each imports itself.
fn closure(
    modules: &[&File],
    direct: &std::collections::BTreeMap<&str, Vec<String>>,
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
    let by_constant: std::collections::BTreeMap<String, &str> = modules
        .iter()
        .map(|m| (constant(&m.name), m.name.as_str()))
        .collect();
    let mut out = std::collections::BTreeMap::new();
    for (name, deps) in direct {
        let mut all = std::collections::BTreeSet::new();
        let mut todo: Vec<String> = deps.clone();
        while let Some(dep) = todo.pop() {
            if dep != constant(name)
                && all.insert(dep.clone())
                && let Some(more) = by_constant.get(&dep).and_then(|n| direct.get(n))
            {
                todo.extend(more.iter().cloned());
            }
        }
        if !all.is_empty() {
            out.insert((*name).to_owned(), all);
        }
    }
    out
}

/// The paths `text`'s import statements name, and those its dynamic
/// imports name: an island's element loads its render module with
/// `import("./<name>.render.js")`, which the import map must hold too. A
/// statement starts a line with `import` and runs to the line that ends
/// with `;`. A dynamic import names its path as one quoted string; a line
/// that is a comment is not read.
pub fn imports(text: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let start = line.trim_start();
        if !start.starts_with("//") && !start.starts_with('*') {
            dynamic(start, &mut out)?;
        }
        let is_import = start.starts_with("import ")
            || start.starts_with("import{")
            || start.starts_with("import\"");
        if !is_import {
            continue;
        }
        let mut statement = start.to_owned();
        while !statement.trim_end().ends_with(';') {
            let Some(next) = lines.next() else {
                return Err(format!("{start}: an import ends with ;"));
            };
            statement.push(' ');
            statement.push_str(next.trim());
        }
        let statement = statement.trim_end().trim_end_matches(';').trim_end();
        let quoted = match statement.rsplit_once(" from ") {
            Some((_, from)) => from.trim(),
            None => statement.trim_start_matches("import").trim(),
        };
        let path = quoted
            .strip_prefix('"')
            .and_then(|q| q.strip_suffix('"'))
            .or_else(|| quoted.strip_prefix('\'').and_then(|q| q.strip_suffix('\'')));
        match path {
            Some(p) if !p.is_empty() && !p.contains(['"', '\'', '\\']) => out.push(p.to_owned()),
            _ => return Err(format!("{statement}: no path to import from")),
        }
    }
    Ok(out)
}

/// The paths of the dynamic imports in `line`, added to `out`.
fn dynamic(line: &str, out: &mut Vec<String>) -> Result<(), String> {
    const OPEN: &str = "import(";
    let mut rest = line;
    while let Some(at) = rest.find(OPEN) {
        let after = &rest[at + OPEN.len()..];
        let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'');
        let path = quote.and_then(|q| {
            let inner = &after[1..];
            let end = inner.find(q)?;
            inner[end + 1..].starts_with(')').then(|| &inner[..end])
        });
        match path {
            Some(p) if !p.is_empty() && !p.contains(['"', '\'', '\\', '`']) => {
                out.push(p.to_owned())
            }
            _ => {
                return Err(format!(
                    "{line}: a dynamic import names its path as one quoted string"
                ));
            }
        }
        rest = after;
    }
    Ok(())
}

/// `path` from the folder `dir`, as a browser resolves a relative URL: `.`
/// stays, `..` goes up and never past the top. The answer has no leading
/// `/`.
pub fn resolve(dir: &str, path: &str) -> String {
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

const HEAD: &str = "\
//! The pages' scripts and styles by names that hold a hash of their bytes.
//! Generated by `cargo xtask web`: do not edit. A changed file gets a new
//! name, so the server lets a browser keep each one for good.

/// A file the pages load: the path they name it by, its type and its bytes.
#[derive(Clone, Copy, Debug)]
pub struct Asset {
    pub path: &'static str,
    pub kind: &'static str,
    pub bytes: &'static [u8],
}

const JS: &str = \"text/javascript; charset=utf-8\";
const CSS: &str = \"text/css; charset=utf-8\";

";

/// The files in `dir`, by name, with their bytes.
pub fn read_assets(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return Err(format!("{}: not a UTF-8 name", path.display()));
        };
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        files.push((name.to_owned(), bytes));
    }
    Ok(files)
}

/// `to` as a path from the folder `from`, both from the repository's root:
/// `crates/workshop/assets` from `crates/wizard/src` is
/// `../../workshop/assets`.
pub fn relative(from: &str, to: &str) -> String {
    let from: Vec<&str> = from.split('/').filter(|p| !p.is_empty()).collect();
    let to: Vec<&str> = to.split('/').filter(|p| !p.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<&str> = vec![".."; from.len() - common];
    parts.extend(&to[common..]);
    parts.join("/")
}

/// The files `target` names, read under the repository at `root`. A file
/// `only` names that is not there stops the step.
pub fn target_files(root: &Path, target: &Target) -> Result<Vec<File>, String> {
    let from = target.generated.rsplit_once('/').map_or("", |(dir, _)| dir);
    let mut files = Vec::new();
    for source in target.sources {
        let found = read_assets(&root.join(source.dir))?;
        let include = relative(from, source.dir);
        for want in source.only {
            if !found.iter().any(|(name, _)| name == want) {
                return Err(format!("{}/{want}: not there", source.dir));
            }
        }
        for (name, bytes) in found {
            if source.only.is_empty() || source.only.contains(&name.as_str()) {
                let bytes = if source.pick.is_empty() {
                    bytes
                } else {
                    let css = String::from_utf8(bytes)
                        .map_err(|e| format!("{}/{name}: {e}", source.dir))?;
                    web_kit::theme::pick(&css, source.pick)
                        .map_err(|e| format!("{}/{name}: {e}", source.dir))?
                        .into_bytes()
                };
                files.push(File {
                    include: format!("{include}/{name}"),
                    dir: source.dir.to_owned(),
                    name,
                    bytes,
                    keep_path: source.keep_path,
                });
            }
        }
    }
    Ok(files)
}

/// The text `target`'s `assets.rs` should hold now, under the repository at
/// `root`: what [`generate`] writes, as rustfmt leaves it, since a long name
/// breaks a line where rustfmt would.
pub fn text(root: &Path, target: &Target) -> Result<String, String> {
    rustfmt(
        root,
        &generate_as(target.loading, target.prefix, &target_files(root, target)?)?,
    )
}

/// `text` as rustfmt formats it, with the toolchain the repository at `root`
/// names.
pub fn rustfmt(root: &Path, text: &str) -> Result<String, String> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("rustfmt: {e}"))?;
    if let Some(mut input) = child.stdin.take() {
        input
            .write_all(text.as_bytes())
            .map_err(|e| format!("rustfmt: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("rustfmt: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "rustfmt: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|e| format!("rustfmt: {e}"))
}
