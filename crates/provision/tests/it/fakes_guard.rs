//! The `fakes` feature is a test seam: under it the fetch of a release
//! also trusts the seeded fixture key whose private half stands in the
//! source, so nothing that ships may turn it on. Only
//! `[dev-dependencies]`, at the top or under a `[target.*]`, may ask a
//! `provision` dependency for it.
//!
//! The law asks cargo instead of reading manifests by hand, because cargo
//! is who says which manifests a build holds: a path dependency under the
//! root joins the members even when the root's `[workspace] members`
//! list does not name it, and a hand reader misses such a crate while
//! cargo ships it. Four questions are asked, the first three of cargo and
//! the fourth of provision's own manifest:
//!
//! - `cargo metadata --offline --locked --no-deps --format-version 1`,
//!   run from the workspace root by the cargo this test runs under,
//!   names the members: `workspace_members` holds their package ids and
//!   `packages` each id's name, read with the serde_json this crate's
//!   tests already use.
//! - For each member but provision itself, `cargo tree --offline
//!   --locked -p <member> -e normal,build,features --prefix none -i
//!   provision --target <t>` for every target a release ships and the
//!   host must hold no `provision feature "fakes"` line. The edges are
//!   normal and build, so no dev edge, where the feature belongs, is
//!   taken. Cargo reads each member alone with its default features,
//!   and the workspace call below reads all members built together with
//!   theirs: the release builds its programs together, which that call
//!   covers. A non default `[features]` entry that forwards
//!   provision/fakes is not read either way. `--prefix none`
//!   prints no branch marks, so a line is
//!   matched whole: the whole output line, trimmed of trailing space,
//!   must read `provision feature "fakes"`, and no terminal setting
//!   can hide one. The format is held closed too: a tree that printed
//!   must hold a line starting `provision v`, the root of an inverse
//!   tree, and a tree that printed nothing must say so with cargo's
//!   own `warning: nothing to print.` line, or the law fails with the
//!   output. A member whose tree holds no provision is fine only on
//!   cargo's whole line saying the package specification did not
//!   match, cargo's package cache waiting line being the one other
//!   stderr line the refused arm passes over: a stderr holding any
//!   other non empty line, a help line included, fails the law with
//!   that stderr.
//! - The same tree asked of the whole workspace with `--workspace`
//!   instead of `-p <member>` must hold no such line either: cargo
//!   unifies features across the packages built in one run, and the
//!   release builds its programs in one. The call has no tolerated
//!   refusal, and provision is a member, so a refused or empty answer
//!   fails the law with cargo's stderr.
//! - For provision itself, the same tree asked with
//!   `--no-default-features` must hold no such line either. That tree
//!   drops the default features, so the one hand rule the resolver does
//!   not cover here stays: provision's own `[features]` `default`, read
//!   from its manifest with the toml crate, must not name `fakes`.
//!
//! Cargo resolves a target gated dependency only for a target it is
//! asked about, so every tree call passes each triple below and the
//! host's, read from `rustc -vV`: a dependency gated to a target a
//! release builds could otherwise turn the feature on unseen.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// The triples of the two cross builds a release ships. They must
/// follow the build step of `.github/workflows/release.yml`, which
/// builds each shipped program for both of them.
const RELEASE_TARGETS: [&str; 2] = ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"];

/// Cargo's whole line for an inverse tree whose member holds no
/// provision, the only answer such a member may give, beside cargo's
/// package cache waiting line below. A stderr with this line and any
/// other non empty line than that waiting line is not cargo's plain
/// answer, so the law fails with it.
const NO_PROVISION: &str = "error: package ID specification `provision` did not match any packages";

/// Cargo's whole notice while another cargo holds the package cache. It
/// says only that this call waited, so the refused arm passes over it;
/// every other word still fails the law.
const WAITING: &str = "Blocking waiting for file lock on package cache";

/// Run cargo with `args` from the workspace root `root`, giving its
/// stdout, or its stderr as the error.
fn cargo(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new(env!("CARGO"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("cargo can be run");
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// The host's target triple, from the `host` line of `rustc -vV`.
fn host_target() -> String {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let output = Command::new(rustc)
        .arg("-vV")
        .output()
        .expect("rustc can be run");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::to_string)
        .unwrap_or_else(|| panic!("rustc -vV prints no host line"))
}

/// Ask cargo for the tree of the packages `select` names over the edges
/// a release builds, with `--prefix none` so no branch marks are
/// printed, one `--target` for each shipped triple and the host, plus
/// the extra asks of `extra`. Give its stdout and stderr together, or
/// its stderr alone as the error.
fn tree(
    root: &Path,
    select: &[&str],
    extra: &[&str],
    targets: &[String],
) -> Result<(String, String), String> {
    let mut command = Command::new(env!("CARGO"));
    command
        .current_dir(root)
        .arg("tree")
        .arg("--offline")
        .arg("--locked");
    for arg in select {
        command.arg(arg);
    }
    command
        .arg("-e")
        .arg("normal,build,features")
        .arg("--prefix")
        .arg("none");
    for ask in extra {
        command.arg(ask);
    }
    for target in targets {
        command.arg("--target").arg(target);
    }
    let output = command.output().expect("cargo can be run");
    if output.status.success() {
        Ok((
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ))
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// The names of the workspace's members as cargo resolves them, which
/// includes every path dependency under the root whether or not the
/// root's `[workspace] members` list names it.
fn cargo_members(root: &Path) -> Vec<String> {
    let output = cargo(
        root,
        &[
            "metadata",
            "--offline",
            "--locked",
            "--no-deps",
            "--format-version",
            "1",
        ],
    )
    .expect("cargo metadata runs from the workspace root");
    let doc: serde_json::Value = serde_json::from_str(&output).expect("cargo metadata prints JSON");
    let ids = doc
        .get("workspace_members")
        .and_then(serde_json::Value::as_array)
        .expect("workspace_members of cargo metadata");
    let packages = doc
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .expect("packages of cargo metadata");
    let mut names = BTreeSet::new();
    for id in ids {
        let id = id.as_str().expect("a member id of cargo metadata");
        let name = packages
            .iter()
            .find(|package| package.get("id").and_then(serde_json::Value::as_str) == Some(id))
            .and_then(|package| package.get("name").and_then(serde_json::Value::as_str))
            .unwrap_or_else(|| panic!("cargo metadata names no package for the member {id}"));
        names.insert(name.to_string());
    }
    names.into_iter().collect()
}

/// Whether cargo's `--prefix none` tree output turns provision's
/// `fakes` feature on: one of its lines, trimmed of trailing space,
/// reads `provision feature "fakes"`. No branch marks are printed to
/// trim, so no terminal setting can hide a line.
fn tree_holds_fakes(output: &str) -> bool {
    output
        .lines()
        .any(|line| line.trim_end() == "provision feature \"fakes\"")
}

/// Fail closed on cargo's tree format: a tree that printed must name
/// provision on its root line, one starting `provision v`, and a tree
/// that printed nothing must say so with cargo's own nothing to print
/// warning. Without these the whole line match above could quietly
/// find nothing, so the law fails with the output.
fn assert_tree_shaped(who: &str, stdout: &str, stderr: &str) {
    if stdout.trim().is_empty() {
        assert!(
            stderr
                .lines()
                .any(|line| line.trim() == "warning: nothing to print."),
            "cargo printed no tree of {who} without its warning: {stderr}"
        );
    } else {
        assert!(
            stdout.lines().any(|line| line.starts_with("provision v")),
            "cargo's tree of {who} holds no line starting provision v: {stdout}"
        );
    }
}

/// The entries of provision's own `[features]` `default` that name
/// `fakes`, bare or through a dependency key: `fakes`, `fakes/…`,
/// `prov/fakes`, `provision?/fakes`. The resolver sees no default
/// feature of provision here because its tree is asked without them, so
/// this is the one hand rule that stays.
fn default_names_fakes(root: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(root.join("crates").join("provision").join("Cargo.toml"))
        .expect("provision's manifest can be read");
    let doc: toml::Value = toml::from_str(&text).expect("provision's manifest is a TOML document");
    doc.get("features")
        .and_then(|features| features.get("default"))
        .and_then(toml::Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(toml::Value::as_str)
                .filter(|asked| asked.rsplit('/').next() == Some("fakes"))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// No normal or build dependency of any member of the workspace turns
/// on the `fakes` feature of provision: with it the fetch would trust
/// the fixture key beside the vendored one, and that key's private half
/// is written in the source. The law reads each member alone and the
/// whole workspace together with default features: the release builds
/// its programs together, which the workspace call covers. The law
/// asks cargo, the resolver, for the members and for each member's
/// tree, and reads only provision's own `[features]` `default` by hand.
#[test]
fn no_shipped_dependency_turns_on_the_fakes_feature_of_provision() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|crates| crates.parent())
        .expect("the workspace root above the crates folder")
        .to_path_buf();
    let members: Vec<String> = cargo_members(&root)
        .into_iter()
        .filter(|name| name != "provision")
        .collect();
    assert!(
        members.len() > 20,
        "cargo listed {} members: too few to guard",
        members.len()
    );
    let mut targets: Vec<String> = RELEASE_TARGETS
        .iter()
        .map(|target| target.to_string())
        .collect();
    targets.push(host_target());
    let mut offenders = Vec::new();
    for member in &members {
        match tree(&root, &["-p", member], &["-i", "provision"], &targets) {
            Ok((stdout, stderr)) => {
                assert_tree_shaped(member, &stdout, &stderr);
                if tree_holds_fakes(&stdout) {
                    offenders.push(format!(
                        "{member}: cargo's tree holds a provision feature \"fakes\" line"
                    ));
                }
            }
            Err(stderr) => {
                let believed = stderr.lines().any(|line| line.trim() == NO_PROVISION);
                let other = stderr.lines().any(|line| {
                    let line = line.trim();
                    !line.is_empty() && line != NO_PROVISION && line != WAITING
                });
                assert!(
                    believed && !other,
                    "cargo refused the tree of {member} with other words: {stderr}"
                );
            }
        }
    }
    // `--workspace` holds every set the release may build in one cargo
    // run, so the feature cannot turn on only where two members meet.
    let (whole, whole_stderr) = match tree(&root, &["--workspace"], &["-i", "provision"], &targets)
    {
        Ok(answer) => answer,
        Err(stderr) => panic!("cargo refused the tree of the workspace built together: {stderr}"),
    };
    assert!(
        !whole.trim().is_empty(),
        "cargo printed no tree of the workspace built together: {whole_stderr}"
    );
    assert_tree_shaped("the workspace built together", &whole, &whole_stderr);
    if tree_holds_fakes(&whole) {
        offenders.push(
            "the workspace built together: cargo's tree holds a provision feature \"fakes\" line"
                .to_string(),
        );
    }
    let (own, own_stderr) = tree(
        &root,
        &["-p", "provision"],
        &["--no-default-features"],
        &targets,
    )
    .expect("cargo's tree of provision runs");
    assert_tree_shaped("provision", &own, &own_stderr);
    if tree_holds_fakes(&own) {
        offenders
            .push("provision: its own tree holds a provision feature \"fakes\" line".to_string());
    }
    for asked in default_names_fakes(&root) {
        offenders.push(format!(
            "crates/provision/Cargo.toml: [features] default = [\"{asked}\"] names fakes"
        ));
    }
    assert!(
        offenders.is_empty(),
        "a shipped build would hold the fixture key: {offenders:?}"
    );
}
