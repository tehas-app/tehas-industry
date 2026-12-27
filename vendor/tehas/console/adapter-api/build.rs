//! Makes the host's own view of the world for the typed bindings: a copy
//! of `api/adapter`, written to `host-wit/` beside this recipe, with the
//! naming of the instance taken back out of it. The host's bindings are
//! generated from this older view on purpose: wasmtime looks every export
//! of a world's interface up when it makes the instance, so a world that
//! named `configure-instance` would refuse a component built before that
//! export existed. The naming itself is called raw and untyped from the
//! shim (`shim::Adapter::name_repository`), where the export's absence is
//! a clean non-naming and never a hold: such a component instantiates and
//! serves exactly as it did. Only `adapter.wit` declares the package, so
//! the whole directory is copied; if a call of the naming ever needs a
//! typed record here, the strip and the shim are the two places to read.
//!
//! The same holds for what the world's minor 3.1.0 added (`src/minor.rs`,
//! its one owner): the host's view leaves those exports out too, so a
//! component built for 3.0.0 still instantiates. A method the host serves
//! of them is called off the instance by its name, as the runs are; the
//! ports answer each of the rest `refused` of `unsupported` until the host
//! serves it.

#[path = "src/minor.rs"]
mod minor;

/// The record of the instance's words, as `api/adapter/adapter.wit`
/// writes it, its doc comment and all, so its removal leaves the file
/// whole: the same words, exactly, or the build says so.
const RECORD: &str = concat!(
    "  /// What the host says of the one project this component serves. The
",
    "  /// component builds its web words from these: the cite of an item, its
",
    "  /// page, the page that files a ticket, the files a text links to on the
",
    "  /// site's own store, and the meter. It holds them as the host gives
",
    "  /// them, and reads no word of its own into one.
",
    "  record instance-words {
",
    "    /// The repository's owner, as the host spells it.
",
    "    owner: string,
",
    "    /// The repository's name, as the host spells it.
",
    "    name: string,
",
    "  }
",
);

/// The site's export that names them, with its doc comment.
const EXPORT: &str = concat!(
    "  /// The words of the one project this copy serves, named by the host
",
    "  /// before the first handle opens. A host that names none keeps every
",
    "  /// web word of the site answering unwired: an empty cite, no link,
",
    "  /// the reserved new ticket link, no file named in a text, and no row
",
    "  /// in the meter. A host names the project once; what it names a
",
    "  /// second time changes nothing, and the words are held as it gives
",
    "  /// them.
",
    "  configure-instance: func(words: instance-words);
",
);

/// The site's use of the record, spelled as its `use outcome.{...}` list
/// spells it.
const USE: &str = "instance-words, ";

/// The wit files of the world, all five: only the first declares the
/// package, so bindgen needs the whole directory.
const WIT: [&str; 5] = [
    "adapter.wit",
    "blobs.wit",
    "credential.wit",
    "http.wit",
    "log.wit",
];

/// One interface of the world as a component names its export: the
/// world's package line, `tehas:adapter@3.0.0`, spells an interface of
/// it as `tehas:adapter/<name>@3.0.0`. The shim asks the raw exports of
/// the instance by these names; they are read from the world rather
/// than written here, so the two can never part. The `site` name seeds
/// the typed lookups of `bindings`; the `credential` name is the one
/// the five credential exports answer off the instance untyped
/// (tehas-app/tehas-factory#5179, tehas-app/tehas-factory#5533): a bare
/// `credential` is never found, as the component exports the full name
/// with its package and version.
fn interface_of(wit: &str, name: &str) -> String {
    let line = wit
        .lines()
        .find(|l| l.trim_start().starts_with("package "))
        .expect("the world declares its package");
    let words = line
        .trim()
        .trim_start_matches("package ")
        .trim_end_matches(';');
    let (ns, rest) = words.split_once(':').expect("a namespace");
    let (pkg, version) = rest.split_once('@').expect("a version");
    assert!(
        !pkg.contains('@') && !version.is_empty() && !version.contains('@'),
        "the package line is exactly one package, not {words}"
    );
    format!("{ns}:{pkg}/{name}@{version}")
}

fn main() {
    // The recipe speaks to cargo on stdout, as a build script must; the
    // workspace's print rule is about a program's stdout, and no
    // `tehas_core` stands beside a build to borrow its outln from here.
    let mut out = std::io::stdout();
    use std::io::Write as _;
    for name in WIT {
        writeln!(out, "cargo:rerun-if-changed=../../api/adapter/{name}").expect("cargo reads");
    }
    writeln!(out, "cargo:rerun-if-changed=build.rs").expect("cargo reads");
    writeln!(out, "cargo:rerun-if-changed=src/minor.rs").expect("cargo reads");
    // The copy of the world this recipe makes is the bindings' only
    // source, and it is not in version control. A warm build cache can
    // therefore hold the recipe fresh while a fresh checkout has no
    // copy at all, and the bindings then fail on the missing directory
    // (tehas-app/tehas-factory#4940). Naming the products back as
    // things to watch is what calls the recipe again to make them.
    for name in WIT {
        writeln!(out, "cargo:rerun-if-changed=host-wit/{name}").expect("cargo reads");
    }
    // Asked when the recipe runs, not when it is compiled: checkouts that
    // share one build cache share the compiled recipe too, and it would
    // write into the tree of the checkout that compiled it.
    let here = std::env::var("CARGO_MANIFEST_DIR").expect("cargo gives the package's folder");
    let here = std::path::Path::new(&here);
    let src = here.join("../../api/adapter");
    let dst = here.join("host-wit");
    std::fs::create_dir_all(&dst).expect("host-wit is makeable");
    // The site's own name, read from the world's package line, handed to
    // the shim as a constant of its own: the raw lookup of the naming
    // (`name_repository`) and the typed lookups of `bindings` then ask
    // the instance one name, the world's, and no word of it is written
    // by hand in this crate's sources.
    let wit = std::fs::read_to_string(src.join("adapter.wit")).expect("adapter.wit reads");
    let site = interface_of(&wit, "site");
    let credential = interface_of(&wit, "credential");
    let made = format!(
        "/// The site's interface, spelled as the world's own package\n\
         /// line spells it: the name the shim asks its raw exports\n\
         /// of. Written by the recipe from `api/adapter/adapter.wit`,\n\
         /// so the world names itself and this crate's source does not.\n\
         pub(crate) const SITE: &str = \"{site}\";\n\
         /// The credential interface, spelled the same way: the five\n\
         /// credential exports answer off the instance under this full\n\
         /// name, as the site's exports do under `SITE`.\n\
         pub(crate) const CREDENTIAL: &str = \"{credential}\";\n"
    );
    let dir = std::env::var("OUT_DIR").expect("cargo gives an OUT_DIR");
    std::fs::write(std::path::Path::new(&dir).join("site_name.rs"), made)
        .expect("the site's name writes");
    for name in WIT {
        let text = std::fs::read_to_string(src.join(name))
            .unwrap_or_else(|why| panic!("{name} does not read: {why}"));
        let text = if name == "adapter.wit" {
            // The naming is either wholly in the world or wholly out of
            // it: the world as it stood before the naming needs no strip
            // at all. Each of its words is then found once, or none of
            // them is found; a part of it alone is drift, and says so.
            let counts: Vec<usize> = [RECORD, EXPORT, USE]
                .iter()
                .map(|p| text.matches(p).count())
                .collect();
            assert!(
                counts == [1, 1, 1] || counts == [0, 0, 0],
                "the naming of the instance is half in the world: {counts:?} \
                 copies of its words. The world is named whole or named \
                 nothing: read the words of the naming in \
                 api/adapter/adapter.wit against this recipe"
            );
            let mut before = text;
            if counts == [1, 1, 1] {
                for piece in [RECORD, EXPORT, USE] {
                    before = before.replace(piece, "");
                }
            }
            minor::older(&before).unwrap_or_else(|why| {
                panic!(
                    "the host's view of the world as {} gave it: {why}",
                    minor::BASE
                )
            })
        } else {
            text
        };
        // A copy that already stands with these very bytes is left
        // untouched: the recipe now watches its own products, and a
        // rewrite that changes nothing would call it back for nothing.
        let stood = std::fs::read(dst.join(name)).ok();
        if stood.as_deref() != Some(text.as_bytes()) {
            std::fs::write(dst.join(name), &text)
                .unwrap_or_else(|why| panic!("host-wit/{name} does not write: {why}"));
        }
    }
}
