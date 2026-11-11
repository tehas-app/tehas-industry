//! `cargo xtask web`: the scripts and styles of the workshop, the wizard and
//! the concierge get names that hold a hash of their bytes, written to a
//! generated `assets.rs` in each crate that its pages and server read. A changed file gets a new name, so the server can let a
//! browser keep every file for good, and a page never runs a stale script.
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
}

/// One crate's generated `assets.rs`: where it is written, the path its
/// server answers the files under, and the folders the files come from.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub generated: &'static str,
    pub prefix: &'static str,
    pub sources: &'static [Source],
}

/// The workshop's files, from the repository's root.
pub const WORKSHOP_ASSETS: &str = "crates/workshop/assets";

/// The factory's theme as the pinned tehas release ships it. No crate keeps
/// a copy: each serves this file, naming its fonts where it keeps them.
pub const THEME: Source = Source {
    dir: "vendor/tehas/host/fun",
    only: &["theme-beesknees26.css"],
    pick: &[],
};

/// The rules of the factory dashboard's stylesheet that the workshop's pages
/// share, as the pinned tehas release writes them: the base, the top bar, the
/// panels and the foot. `chat.css` loads after them and keeps only what
/// differs.
pub const BUSINESS: Source = Source {
    dir: "vendor/tehas/host/fun",
    only: &[web_kit::theme::BUSINESS_NAME],
    pick: &web_kit::theme::SHARED,
};

/// The workshop serves its files, the theme and the dashboard's stylesheet
/// at the root of each of its sites.
pub const WORKSHOP: Target = Target {
    generated: "crates/workshop/src/assets.rs",
    prefix: "/",
    sources: &[
        Source {
            dir: WORKSHOP_ASSETS,
            only: &[],
            pick: &[],
        },
        THEME,
        BUSINESS,
    ],
};

/// The wizard serves under `/assets/` its own files, the theme, and the
/// workshop's files its page shares.
pub const WIZARD: Target = Target {
    generated: "crates/wizard/src/assets.rs",
    prefix: "/assets/",
    sources: &[
        Source {
            dir: "crates/wizard/assets",
            only: &[],
            pick: &[],
        },
        Source {
            dir: WORKSHOP_ASSETS,
            only: &["kit.js", "stream.js", "theme-industry.css"],
            pick: &[],
        },
        THEME,
    ],
};

/// The concierge serves under `/assets/` its own files, the workshop's
/// helpers and industry's additions to the theme, and the theme.
pub const CONCIERGE: Target = Target {
    generated: "crates/concierge/src/assets.rs",
    prefix: "/assets/",
    sources: &[
        Source {
            dir: "crates/concierge/assets",
            only: &[],
            pick: &[],
        },
        Source {
            dir: WORKSHOP_ASSETS,
            only: &["kit.js", "theme-industry.css"],
            pick: &[],
        },
        THEME,
    ],
};

/// Every generated file `cargo xtask web` writes.
pub const TARGETS: [Target; 3] = [WORKSHOP, WIZARD, CONCIERGE];

/// One file a page loads: its name, the path `include_bytes!` reads it by
/// from the generated file, and its bytes.
#[derive(Clone, Debug)]
pub struct File {
    pub name: String,
    pub include: String,
    pub bytes: Vec<u8>,
}

impl File {
    /// A file beside the crate's own `src/`, as the workshop's are.
    pub fn local(name: &str, bytes: &[u8]) -> File {
        File {
            name: name.to_owned(),
            include: format!("../assets/{name}"),
            bytes: bytes.to_vec(),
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

/// The text of `assets.rs` for `files`, each served under `prefix`. Files
/// that are not scripts or styles are left out. The text is as rustfmt
/// writes it, since the gate checks the format too.
pub fn generate(prefix: &str, files: &[File]) -> Result<String, String> {
    if !prefix.starts_with('/') || !prefix.ends_with('/') {
        return Err(format!("{prefix:?}: a prefix starts and ends with /"));
    }
    let mut named: Vec<(&str, &str, &str, String)> = Vec::new();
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
        named.push((name, kind, &file.include, hashed_name(name, &file.bytes)));
    }
    named.sort();
    let mut seen = std::collections::BTreeSet::new();
    for (name, _, _, _) in &named {
        if !seen.insert(constant(name)) {
            return Err(format!(
                "{name}: two files give the constant {}",
                constant(name)
            ));
        }
    }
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
    for (name, kind, include, _) in &named {
        out.push_str(&format!(
            "    Asset {{\n        path: {},\n        kind: {kind},\n        bytes: include_bytes!(\"{include}\"),\n    }},\n",
            constant(name)
        ));
    }
    out.push_str("];\n");
    Ok(out)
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
                    name,
                    bytes,
                });
            }
        }
    }
    Ok(files)
}

/// The text `target`'s `assets.rs` should hold now, under the repository at
/// `root`.
pub fn text(root: &Path, target: &Target) -> Result<String, String> {
    generate(target.prefix, &target_files(root, target)?)
}
