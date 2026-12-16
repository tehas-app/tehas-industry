//! How `cargo xtask web` runs the pinned `tsc` over a crate's scripts. The
//! pages' scripts are the Interface's, whose gate checks them with it.

use std::path::{Path, PathBuf};

use testing::{TestDir, write_exe};
use xtask::root;
use xtask::types::{
    OPTIONS, TSC_VAR, TSC_VERSION, args, check, choose, held_errors, parse_version, scripts,
};
use xtask::web::{Source, Target};

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn errors_in_the_vendored_kit_are_not_held_against_the_scripts() {
    let report = "vendor/tehas/host/fun/kit/parts.js(55,46): error TS2365: one\n\
                  vendor/tehas/host/fun/kit/parts.js(56,45): error TS2345: two\n  \
                  Type 'string' is not assignable.\n\
                  crates/workshop/assets/chat.js(3,3): error TS2339: three\n  \
                  More about three.";
    assert_eq!(
        held_errors(report),
        "crates/workshop/assets/chat.js(3,3): error TS2339: three\n  More about three."
    );
    assert_eq!(
        held_errors("vendor/tehas/host/fun/kit/vendor/solid.js(7,1): error TS1: x"),
        ""
    );
}

/// The pages' own scripts beside the kit's stream, as the Interface serves
/// them.
const PAGES: Target = Target {
    generated: "crates/pages/src/assets.rs",
    prefix: "/",
    sources: &[
        Source {
            dir: workshop::ASSETS_DIR,
            only: &[],
            pick: &[],
            keep_path: false,
        },
        Source {
            dir: "vendor/tehas/host/fun/kit",
            only: &["stream.js"],
            pick: &[],
            keep_path: true,
        },
    ],
};

#[test]
fn each_crate_checks_the_scripts_it_serves() {
    let workshop = names(&scripts(&root(), &PAGES).unwrap());
    for want in [
        "chat.js",
        "kit.js",
        "landing.js",
        "stream.js",
        "swap.js",
        "ticket.js",
    ] {
        assert!(workshop.iter().any(|n| n == want), "{want}: {workshop:?}");
    }
    assert!(
        !workshop.iter().any(|n| n.contains(".test.")),
        "no test files: {workshop:?}"
    );
    assert!(
        !workshop.iter().any(|n| n.ends_with(".css")),
        "no styles: {workshop:?}"
    );
}

#[test]
fn the_arguments_hold_the_options_and_the_scripts() {
    let scripts = [PathBuf::from("/r/a.js"), PathBuf::from("/r/b.js")];
    let args = args(&scripts);
    let args: Vec<&str> = args.iter().map(|a| a.to_str().unwrap()).collect();
    assert_eq!(&args[..OPTIONS.len()], OPTIONS);
    assert_eq!(&args[OPTIONS.len()..], ["/r/a.js", "/r/b.js"]);
    // Every script is a module, so no name leaks from one into another.
    let force = OPTIONS.iter().position(|o| *o == "--moduleDetection");
    assert_eq!(force.map(|i| OPTIONS[i + 1]), Some("force"));
}

#[test]
fn the_version_is_read_from_its_line() {
    assert_eq!(parse_version("Version 7.0.2\n"), Some("7.0.2"));
    assert_eq!(parse_version("Version \n"), None);
    assert_eq!(parse_version("tsc 7.0.2"), None);
    assert_eq!(parse_version("Version 7.0.2 extra"), None);
}

#[test]
fn a_named_tsc_must_be_the_pinned_version() {
    let pinned = |_: &Path| Ok(TSC_VERSION.to_owned());
    let older = |_: &Path| Ok("5.9.3".to_owned());
    let broken = |_: &Path| Err("no version".to_owned());
    let named = Some(PathBuf::from("/opt/tsc"));
    let on_path = Some(PathBuf::from("/usr/bin/tsc"));

    assert_eq!(
        choose(named.clone(), on_path.clone(), pinned).unwrap(),
        named
    );
    let err = choose(named.clone(), on_path.clone(), older).unwrap_err();
    assert!(err.contains(TSC_VAR) && err.contains("5.9.3"), "{err}");
    assert!(choose(named, None, broken).is_err());

    // One on PATH of another version is not used, and nothing fails.
    assert_eq!(choose(None, on_path.clone(), older).unwrap(), None);
    assert_eq!(choose(None, on_path.clone(), broken).unwrap(), None);
    assert_eq!(choose(None, on_path.clone(), pinned).unwrap(), on_path);
    assert_eq!(choose(None, None, pinned).unwrap(), None);
}

#[test]
fn what_tsc_reports_is_the_error() {
    let dir = TestDir::new("xtask-types-fake");
    let tsc = dir.join("tsc");
    write_exe(
        &tsc,
        "#!/bin/sh\necho 'a.js(1,1): error TS2304: Cannot find name x.'\nexit 2\n",
    );
    let err = check(&tsc, &root(), &[]).unwrap_err();
    assert_eq!(err, "a.js(1,1): error TS2304: Cannot find name x.");

    let quiet = dir.join("quiet");
    write_exe(&quiet, "#!/bin/sh\nexit 1\n");
    let err = check(&quiet, &root(), &[]).unwrap_err();
    assert!(err.contains("said nothing"), "{err}");

    let fine = dir.join("fine");
    write_exe(&fine, "#!/bin/sh\nexit 0\n");
    check(&fine, &root(), &[]).unwrap();
}

#[test]
fn ci_installs_the_pinned_tsc() {
    let workflow = std::fs::read_to_string(root().join(".github/workflows/verify.yml")).unwrap();
    assert!(
        workflow.contains(&format!("TSC_VERSION: {TSC_VERSION}\n")),
        "verify.yml installs another tsc than {TSC_VERSION}"
    );
    assert!(workflow.contains("INDUSTRY_TSC=$bin"), "and names it");
}
