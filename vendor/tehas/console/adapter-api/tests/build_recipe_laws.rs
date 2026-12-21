//! The recipe of `build.rs` makes the host's copy of the world that the
//! typed bindings read. The copy is not in version control, so the
//! recipe is the only thing that stands between a fresh checkout and
//! bindings that cannot be built: on a runner whose build cache
//! remembers the recipe as fresh, a checkout without the copy never got
//! one, and the bindings failed with E0433 (tehas-app/tehas-factory#4940).
//! These laws hold the recipe to its products: every file it writes into
//! the tree must call cargo back when it is missing, and a warm cache
//! with the copy removed must still build.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The four wit files of the world, as the recipe copies them.
const WIT: [&str; 4] = ["adapter.wit", "blobs.wit", "http.wit", "log.wit"];

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn workspace() -> &'static Path {
    crate_dir()
        .parent()
        .expect("the crate stands in the workspace")
}

fn host_wit() -> PathBuf {
    crate_dir().join("host-wit")
}

/// Builds this crate through the same cargo the build ran under, so the
/// build cache of this run is the cache the laws test.
fn build_adapter_api(what: &str) {
    let out = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "tehas-adapter-api",
        ])
        .current_dir(workspace())
        .output()
        .expect("cargo answers");
    assert!(
        out.status.success(),
        "{what}: the build of the host's bindings does not stand: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The tree back, on every way out of the reproduction law. Once the
/// copy has come off, each early exit (a panic on any expect, on the
/// rebuild, or on a remake assertion) runs the restoration through
/// `Drop`: the touched source returns to its recorded bytes and the
/// recipe is called back by a touch of itself, so the tree never
/// stands without its copy for the suites that follow. All four
/// copies must return, not only the one the bindings name first.
struct TreeRestore {
    touched: PathBuf,
    source: Option<Vec<u8>>,
    armed: bool,
}

impl TreeRestore {
    fn new(touched: PathBuf) -> Self {
        TreeRestore {
            touched,
            source: None,
            armed: true,
        }
    }

    /// Records the bytes to return to, taken before the law touches the file.
    fn record(&mut self, bytes: Vec<u8>) {
        self.source = Some(bytes);
    }

    /// The law ended with the tree whole: nothing is left to restore.
    fn finish(&mut self) {
        self.armed = false;
    }

    /// The restoration itself. Loud on a normal call; quiet from `Drop`
    /// so a panic in the law is never doubled into an abort.
    fn restore(&self, loud: bool) {
        if let Some(bytes) = &self.source {
            if std::fs::write(&self.touched, bytes).is_err() && loud {
                panic!("the touched source does not go back");
            }
        }
        let recipe = crate_dir().join("build.rs");
        let Ok(bytes) = std::fs::read(&recipe) else {
            if loud {
                panic!("the recipe does not read");
            }
            return;
        };
        if std::fs::write(&recipe, &bytes).is_err() && loud {
            panic!("the recipe does not touch");
        }
        let out = Command::new("cargo")
            .args([
                "build",
                "--locked",
                "--offline",
                "--quiet",
                "-p",
                "tehas-adapter-api",
            ])
            .current_dir(workspace())
            .output();
        let built = out.map(|o| o.status.success()).unwrap_or(false);
        let missing: Vec<&str> = WIT
            .iter()
            .filter(|name| !host_wit().join(name).is_file())
            .copied()
            .collect();
        if loud {
            assert!(
                built && missing.is_empty(),
                "the tree was left without the host's copy of the world: missing {missing:?}"
            );
        } else if !built || !missing.is_empty() {
            eprintln!(
                "the reproduction law could not bring the host's copy of the world back: missing {missing:?}"
            );
        }
    }
}

impl Drop for TreeRestore {
    fn drop(&mut self) {
        if self.armed {
            self.restore(false);
        }
    }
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
/// tree without the copy. The build must still stand — the recipe is
/// called back by its own missing products. Before the fix, cargo
/// believed the recipe fresh, skipped it, and the bindings failed to
/// compile with E0433 against the missing copy.
#[test]
fn a_warm_cache_and_a_missing_copy_still_build_the_bindings() {
    build_adapter_api("the warm build");
    let dir = host_wit();
    let touched = crate_dir().join("src/bindings.rs");
    // Armed before the copy comes off: every way out of the rest of
    // this body, panic or early exit, puts the tree back (see
    // TreeRestore).
    let mut restore = TreeRestore::new(touched.clone());
    std::fs::remove_dir_all(&dir).expect("the copy comes off the tree");
    // The crate must compile again for the bindings to be read: a file
    // the recipe does not track is touched, so only the recipe's own
    // products decide whether it runs again — as on the runner.
    let before = std::fs::read(&touched).expect("the bindings read");
    restore.record(before.clone());
    std::fs::write(&touched, [before.as_slice(), b"\n"].concat()).expect("the touch writes");
    let rebuilt = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "tehas-adapter-api",
        ])
        .current_dir(workspace())
        .output()
        .expect("cargo answers");
    std::fs::write(&touched, &before).expect("the touch is put back");
    assert!(
        rebuilt.status.success(),
        "a fresh checkout on a warm build cache, with no host-wit/ in the \
         tree, does not build: {}",
        String::from_utf8_lossy(&rebuilt.stderr)
    );
    for name in WIT {
        assert!(
            dir.join(name).is_file(),
            "the recipe did not remake host-wit/{name} when the tree came without it"
        );
    }
    restore.finish();
}
