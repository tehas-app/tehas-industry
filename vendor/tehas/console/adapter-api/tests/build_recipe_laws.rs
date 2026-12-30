//! The recipe of `build.rs` makes the host's copy of the world that the
//! typed bindings read. The copy is not in version control, so the
//! recipe is the only thing that stands between a fresh checkout and
//! bindings that cannot be built: on a runner whose build cache
//! remembers the recipe as fresh, a checkout without the copy never got
//! one, and the bindings failed with E0433 (tehas-app/tehas-factory#4940).
//! These laws hold the recipe to its products: every file it writes into
//! the tree must call cargo back when it is missing, and a warm cache
//! with the copy removed must still build. That law builds a copy of the
//! recipe in a folder of its own, never this checkout: taking the copy
//! out of the tree of a run makes cargo build this crate and all that
//! stands on it once more, for every test that comes after.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The four wit files of the world, as the recipe copies them.
const WIT: [&str; 4] = ["adapter.wit", "blobs.wit", "http.wit", "log.wit"];

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The world's own folder, which the recipe reads.
fn world() -> PathBuf {
    crate_dir().join("../../api/adapter")
}

/// Builds the copy at <root> into the build folder <target>, as a runner
/// builds a checkout. The copy depends on nothing, so the build reaches
/// no crate of the registry and takes seconds.
fn build(root: &Path, target: &Path) -> std::process::Output {
    Command::new("cargo")
        .args(["build", "--offline", "--quiet"])
        .env("CARGO_TARGET_DIR", target)
        .current_dir(root.join("console/adapter-api"))
        .output()
        .expect("cargo answers")
}

/// Whether the recipe names `<dir>/<name>` back to cargo, spelled out
/// or through one template of a `WIT` loop (the reproduction law below
/// is what proves the template truly reaches every file).
fn names_back(recipe: &str, dir: &str, name: &str) -> bool {
    recipe.contains(&format!("cargo:rerun-if-changed={dir}/{name}"))
        || recipe.contains(&format!("cargo:rerun-if-changed={dir}/{{name}}"))
}

/// Every file the recipe writes into the tree, it must also name for
/// cargo as a reason to run again: a product of the recipe that cargo
/// never misses is a product a warm cache can leave missing.
#[test]
fn the_recipe_reruns_for_every_file_it_writes_into_the_tree() {
    let recipe = include_str!("../build.rs");
    for name in WIT {
        assert!(
            names_back(recipe, "host-wit", name),
            "the recipe writes host-wit/{name} into the tree but never asks cargo \
             to call it back when that file is missing"
        );
    }
    // The world behind the copy still stands, and the recipe itself.
    for name in WIT {
        assert!(
            names_back(recipe, "../../api/adapter", name),
            "the recipe stops answering for the world's own file {name}"
        );
    }
    assert!(
        recipe.contains("cargo:rerun-if-changed=build.rs"),
        "the recipe stops answering for itself"
    );
}

/// The broken state, rebuilt: a warm build cache, a fresh checkout's
/// tree without the copy. The build must still stand: the recipe is
/// called back by its own missing products. Before the fix, cargo
/// believed the recipe fresh, skipped it, and the bindings failed to
/// compile with E0433 against the missing copy.
///
/// It stands on a copy: the recipe and the module it reads, the world it
/// reads, and a crate of their own whose source reads every file of the
/// copy, so a missing one fails its compile as the bindings did.
#[test]
fn a_warm_cache_and_a_missing_copy_still_build_the_bindings() {
    let law = tehas_core::testdir::TestDir::new("recipe");
    let root = law.join("tree");
    let krate = root.join("console/adapter-api");
    let api = root.join("api/adapter");
    std::fs::create_dir_all(krate.join("src")).expect("the crate's folder makes");
    std::fs::create_dir_all(&api).expect("the world's folder makes");
    let mut names: Vec<String> = std::fs::read_dir(world())
        .expect("the world reads")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".wit"))
        .collect();
    names.sort();
    assert!(
        WIT.iter().all(|w| names.iter().any(|n| n == w)),
        "the world lost a file the bindings read: {names:?}"
    );
    for name in &names {
        std::fs::copy(world().join(name), api.join(name)).expect("the world copies");
    }
    std::fs::copy(crate_dir().join("build.rs"), krate.join("build.rs")).expect("the recipe copies");
    std::fs::copy(crate_dir().join("src/minor.rs"), krate.join("src/minor.rs"))
        .expect("the recipe's module copies");
    std::fs::write(
        krate.join("Cargo.toml"),
        "[package]\nname = \"recipe-copy\"\nversion = \"0.0.0\"\nedition = \"2021\"\n\n[workspace]\n",
    )
    .expect("the manifest writes");
    let reads: String = names
        .iter()
        .map(|n| {
            format!(
                "pub const _{}: &str = include_str!(\"../host-wit/{n}\");\n",
                n.replace('.', "_").to_uppercase()
            )
        })
        .collect();
    let source = krate.join("src/lib.rs");
    std::fs::write(&source, &reads).expect("the source writes");
    let target = law.join("target");

    let warm = build(&root, &target);
    assert!(
        warm.status.success(),
        "the warm build: the recipe's copy does not build: {}",
        String::from_utf8_lossy(&warm.stderr)
    );
    // The copy comes off, as a fresh checkout has none, and the crate must
    // compile again: a file the recipe does not track is touched, so only
    // the recipe's own products decide whether it runs again, as on the
    // runner.
    std::fs::remove_dir_all(krate.join("host-wit")).expect("the copy comes off the tree");
    std::fs::write(&source, format!("{reads}\n")).expect("the touch writes");
    let rebuilt = build(&root, &target);
    assert!(
        rebuilt.status.success(),
        "a fresh checkout on a warm build cache, with no host-wit/ in the \
         tree, does not build: {}",
        String::from_utf8_lossy(&rebuilt.stderr)
    );
    for name in &names {
        assert!(
            krate.join("host-wit").join(name).is_file(),
            "the recipe did not remake host-wit/{name} when the tree came without it"
        );
    }
}
