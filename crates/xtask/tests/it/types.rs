//! The pages' scripts pass the pinned `tsc`, and a type error in a script
//! fails the gate. The checks that need `tsc` run when it is there (CI
//! installs it and names it in `INDUSTRY_TSC`) and say so when it is not.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use testing::{TestDir, write_exe};
use xtask::root;
use xtask::types::{
    OPTIONS, TSC_VAR, TSC_VERSION, args, check, check_targets, choose, find_tsc, held_errors,
    parse_version, scripts,
};
use xtask::web::{CONCIERGE, TARGETS, WIZARD, WORKSHOP};

/// The pinned `tsc`, or `None` after saying the check did not run: on
/// stderr past cargo's capture, and in the GitHub Actions job summary.
fn tsc_or_skip(test: &str) -> Option<PathBuf> {
    let found = find_tsc().unwrap();
    if found.is_none() {
        let line = format!(
            "SKIPPED {test}: no tsc {TSC_VERSION}. Name it in {TSC_VAR} or put it on PATH.\n"
        );
        let _ = std::io::stderr().write_all(line.as_bytes());
        if let Some(summary) = std::env::var_os("GITHUB_STEP_SUMMARY").filter(|v| !v.is_empty()) {
            let _ = std::fs::OpenOptions::new()
                .append(true)
                .open(summary)
                .and_then(|mut f| f.write_all(line.as_bytes()));
        }
    }
    found
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn the_scripts_pass_the_type_check() {
    let Some(tsc) = tsc_or_skip("the_scripts_pass_the_type_check") else {
        return;
    };
    if let Err(e) = check_targets(&tsc, &root(), &TARGETS) {
        panic!("{e}");
    }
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

#[test]
fn a_type_error_in_a_script_fails_the_check() {
    let Some(tsc) = tsc_or_skip("a_type_error_in_a_script_fails_the_check") else {
        return;
    };
    let dir = TestDir::new("xtask-types");
    let kit = root().join("crates/workshop/assets/kit.js");
    let import = format!("import {{ Kit }} from {:?};\n", kit.to_str().unwrap());
    let script = |name: &str, text: String| {
        let path = dir.join(name);
        std::fs::write(&path, text).unwrap();
        path
    };

    let good = script(
        "good.js",
        format!("{import}const n = Kit.ago(0, 60);\nn.length;\n"),
    );
    check(&tsc, &root(), &[good]).unwrap();

    let bad = script(
        "bad.js",
        format!("{import}const n = Kit.ago(0, 60);\nn.count();\n"),
    );
    let err = check(&tsc, &root(), &[bad]).unwrap_err();
    assert!(err.contains("bad.js(3,3): error TS2339"), "{err}");

    // Each script is a module: a name it does not import is unknown, even
    // when another script checked with it has that name.
    let other = script("other.js", "const Kit = 1;\nKit;\n".to_owned());
    let unknown = script("unknown.js", "Kit.ago(0, 60);\n".to_owned());
    let err = check(&tsc, &root(), &[other, unknown]).unwrap_err();
    assert!(err.contains("unknown.js(1,1): error TS2304"), "{err}");
}

#[test]
fn each_crate_checks_the_scripts_it_serves() {
    let workshop = names(&scripts(&root(), &WORKSHOP).unwrap());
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
    // The wizard and the concierge check their own scripts, the workshop's
    // helpers they import and the kit's they serve.
    let wizard = names(&scripts(&root(), &WIZARD).unwrap());
    for want in [
        "wizard.js",
        "industry-wizard.js",
        "industry-wizard.model.js",
        "industry-wizard.render.js",
        "industry-wizard.state.js",
        "industry-wizard.wire.js",
        "kit.js",
        "industry-ask.render.js",
        "feed.js",
        "stream.js",
        "press.js",
    ] {
        assert!(wizard.iter().any(|n| n == want), "{want}: {wizard:?}");
    }
    let concierge = names(&scripts(&root(), &CONCIERGE).unwrap());
    for want in [
        "concierge.js",
        "industry-concierge.model.js",
        "industry-concierge.render.js",
        "industry-concierge.state.js",
        "industry-concierge.wire.js",
        "kit.js",
        "industry-ask.render.js",
        "feed.js",
        "press.js",
    ] {
        assert!(concierge.iter().any(|n| n == want), "{want}: {concierge:?}");
    }
    for site in [&wizard, &concierge] {
        assert!(!site.iter().any(|n| n.contains(".test.")), "{site:?}");
    }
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
