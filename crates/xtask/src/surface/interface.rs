//! The public names that the Interface's program answers itself, read from its
//! own list, `api/public-names.txt`, in cargo's checkout of the commit that
//! `Cargo.lock` pins. Cargo says where that is, so there is no copy here that
//! could be of another commit. Once cargo has fetched the crates it asks
//! nothing of the network.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use bounded::{Kill, Out};
use serde::Deserialize;

/// The Interface's list, from the root of its repository.
pub(super) const FILE: &str = "api/public-names.txt";

/// The package whose program answers the names.
const PROGRAM: &str = "tehas-interface-program";

/// How long one cargo command may take: it may have to fetch.
const LIMIT: Duration = Duration::from_secs(300);

/// The most that is read of one answer of cargo's, which is about 1 MiB.
const ANSWER_MAX: usize = 64 << 20;

/// The methods a route may name.
const METHODS: [&str; 8] = [
    "ANY", "DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT",
];

/// The folder of the Interface that the tree at `root` is built with.
pub(super) fn checkout(root: &Path) -> Result<PathBuf, String> {
    let version = cargo(root, &["-vV"])?;
    let version = String::from_utf8_lossy(&version);
    let host = version
        .lines()
        .find_map(|l| l.strip_prefix("host: "))
        .ok_or("cargo -vV names no host")?;
    // This host's crates alone: a build fetches no others.
    let metadata = cargo(
        root,
        &[
            "metadata",
            "--locked",
            "--format-version=1",
            "--filter-platform",
            host,
        ],
    )?;
    folder(&metadata)
}

/// What cargo prints for `args` at `root`, or what it said when it failed.
fn cargo(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let name = format!("cargo {}", args.join(" "));
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.args(args).current_dir(root);
    let out = Out::Capture(ANSWER_MAX);
    let ran =
        bounded::run(&name, &mut command, None, LIMIT, Kill::Group, out).map_err(|f| f.why)?;
    if ran.status.success() {
        Ok(ran.stdout)
    } else {
        let said = String::from_utf8_lossy(&ran.stderr);
        Err(format!("{name}: {}", said.trim()))
    }
}

/// The Interface's folder in the answer of `cargo metadata`. Crates of a local
/// checkout have no source there, and their names are not the pinned ones.
fn folder(metadata: &[u8]) -> Result<PathBuf, String> {
    #[derive(Deserialize)]
    struct Metadata {
        packages: Vec<Package>,
    }
    #[derive(Deserialize)]
    struct Package {
        name: String,
        source: Option<String>,
        manifest_path: PathBuf,
    }
    let metadata: Metadata =
        serde_json::from_slice(metadata).map_err(|e| format!("cargo metadata: {e}"))?;
    let program = metadata
        .packages
        .into_iter()
        .find(|p| p.name == PROGRAM)
        .ok_or_else(|| format!("cargo metadata names no {PROGRAM}"))?;
    let manifest = program.manifest_path;
    if !program.source.is_some_and(|s| s.starts_with("git+")) {
        return Err(format!(
            "{PROGRAM} is taken from {}, not from the commit Cargo.lock pins (docs/pages.md)",
            manifest.display()
        ));
    }
    // <the checkout>/crates/program/Cargo.toml
    let folder = manifest.ancestors().nth(3).map(Path::to_owned);
    folder.ok_or_else(|| format!("{} is in no checkout", manifest.display()))
}

/// The names of the list in `interface`, the Interface's folder. A list that
/// is not there, one with no name and a line that is no name are refused.
pub(super) fn names(interface: &Path) -> Result<BTreeSet<String>, String> {
    let path = interface.join(FILE);
    let failed = |why: String| format!("the Interface's {}: {why}", path.display());
    let text = std::fs::read_to_string(&path).map_err(|e| failed(e.to_string()))?;
    let mut out = BTreeSet::new();
    for (n, line) in text.lines().enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !is_name(line) {
            return Err(failed(format!(
                "line {}: {line:?} is no `header <name>` and no `route <METHOD> <path>`",
                n + 1
            )));
        }
        out.insert(line.to_owned());
    }
    if out.is_empty() {
        return Err(failed("it names nothing".to_owned()));
    }
    Ok(out)
}

/// Whether `line` is `header x-industry-<word>` or `route <METHOD> /<path>`,
/// a placeholder of the path written `<like-this>`.
fn is_name(line: &str) -> bool {
    let word = |w: &str, more: &str| {
        !w.is_empty()
            && w.chars()
                .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    let segment = |s: &str| match s.strip_prefix('<') {
        Some(rest) => rest.strip_suffix('>').is_some_and(|name| word(name, "-_")),
        None => word(s, "-_."),
    };
    match line.split(' ').collect::<Vec<_>>().as_slice() {
        ["header", name] => name
            .strip_prefix("x-industry-")
            .is_some_and(|rest| word(rest, "-") && *name == name.to_ascii_lowercase()),
        ["route", method, path] => {
            METHODS.contains(method)
                && path
                    .strip_prefix('/')
                    .is_some_and(|rest| rest.is_empty() || rest.split('/').all(segment))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use settings::view::annex::RELAY_HEADER;

    use super::*;

    /// The names of a list with this text.
    fn read(text: &str) -> Result<BTreeSet<String>, String> {
        let dir = testing::TestDir::new("xtask-public-names");
        std::fs::create_dir_all(dir.join("api")).unwrap();
        std::fs::write(dir.join(FILE), text).unwrap();
        names(&dir)
    }

    #[test]
    fn each_line_of_the_list_is_a_name() {
        let header = format!("header {RELAY_HEADER}");
        let lines = [&header, "route GET /", "route POST /v/<a>/b"];
        let got = read(&format!("# words\n\n{}\n", lines.join("\n"))).unwrap();
        assert_eq!(got, lines.map(str::to_owned).into());
    }

    /// A line that cannot be read stops the reading and is named, rather than
    /// going missing among the good ones.
    #[test]
    fn a_line_that_is_no_name_is_refused() {
        let upper = format!("header {}", RELAY_HEADER.to_uppercase());
        let kind = format!("headers {RELAY_HEADER}");
        for bad in [
            &upper,
            &kind,
            "route /health",
            "route get /health",
            "route GET health",
            "route GET /health now",
            "route  GET /health",
            "route GET /v/<part",
            "route GET /v//x",
            "route GET /health ",
            "header authorization",
            "header x-industry-",
            " # words",
        ] {
            let err = read(&format!("route GET /\n{bad}\n")).unwrap_err();
            assert!(err.contains(FILE), "{err}");
            assert!(err.contains(&format!("line 2: {bad:?}")), "{err}");
        }
    }

    #[test]
    fn a_list_that_is_not_there_or_names_nothing_is_refused() {
        let dir = testing::TestDir::new("xtask-no-public-names");
        let err = names(&dir).unwrap_err();
        let path = dir.join(FILE).display().to_string();
        assert!(err.contains(&path), "{err}");
        let err = read("# words\n").unwrap_err();
        assert!(err.contains("it names nothing"), "{err}");
    }

    /// The checkout is the one cargo builds the program from, by its pin.
    #[test]
    fn the_folder_is_the_pinned_checkout_alone() {
        let of = |name: &str, source: &str| {
            let at = "/c/0f6e63d/crates/program/Cargo.toml";
            let package =
                format!(r#"{{"name":"{name}","source":{source},"manifest_path":"{at}"}}"#);
            folder(format!(r#"{{"packages":[{package}]}}"#).as_bytes())
        };
        let pinned = r#""git+https://example.org/i?tag=v1#ab""#;
        assert_eq!(of(PROGRAM, pinned), Ok(PathBuf::from("/c/0f6e63d")));
        let err = of(PROGRAM, "null").unwrap_err();
        assert!(err.contains("not from the commit Cargo.lock pins"), "{err}");
        let err = of("another", pinned).unwrap_err();
        assert!(err.contains(PROGRAM), "{err}");
    }
}
