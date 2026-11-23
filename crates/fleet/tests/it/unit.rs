//! One rollout as one transient unit: its name, its arguments, and that
//! the crate never ends one.

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{Host, TARGET, host};
use fleet::rollout::{UnitError, start, unit_argv, unit_name};
use provision::layout::Layout;

const SETTINGS: &str = "/var/lib/industry/settings";

fn argv(industry: &str, project: Option<&str>) -> Vec<String> {
    unit_argv(&host(), industry, Path::new(SETTINGS), project).unwrap()
}

#[test]
fn the_whole_argv_is_pinned() {
    assert_eq!(
        argv("tehas", None),
        [
            "--collect",
            "--quiet",
            "--unit=industry-fleet-tehas.service",
            "--uid=industry",
            "-p",
            "SupplementaryGroups=incus-admin",
            "-p",
            "LoadCredentialEncrypted=industry.env",
            "--",
            "/usr/local/bin/industry-fleet",
            "run",
            "--industry",
            "tehas",
            "--plan",
            "/var/lib/industry/state/fleet/plan.json",
            "--repo",
            "/var/lib/industry/settings",
        ]
    );
}

#[test]
fn a_project_adds_its_own_layer_as_its_own_pair() {
    let a = argv("tehas", Some("acme-web"));
    let layers: Vec<&[String]> = a
        .windows(2)
        .filter(|w| w[0] == "-p" && w[1].starts_with("LoadCredentialEncrypted="))
        .collect();
    assert_eq!(layers.len(), 2, "{a:?}");
    assert_eq!(layers[0][1], "LoadCredentialEncrypted=industry.env");
    assert_eq!(layers[1][1], "LoadCredentialEncrypted=acme-web.env");
    assert!(a.iter().position(|x| x == "--") > a.iter().rposition(|x| x == "-p"));
}

#[test]
fn the_caller_is_not_tied_to_the_unit() {
    // --pipe waits for the unit as --wait does and gives it the caller's
    // descriptors, which close with the ssh connection.
    for project in [None, Some("acme-web")] {
        let a = argv("tehas", project);
        for flag in ["--wait", "--pipe", "-P", "--pty", "-t", "--scope"] {
            assert!(!a.iter().any(|x| x == flag), "{flag} in {a:?}");
        }
    }
}

#[test]
fn the_unit_name_is_the_industry_s_alone() {
    assert_eq!(unit_name("tehas"), "industry-fleet-tehas.service");
    let other = Layout::under(Path::new("/srv/elsewhere"));
    let a = unit_argv(&host(), "tehas", Path::new(SETTINGS), None).unwrap();
    let b = unit_argv(
        &other,
        "tehas",
        Path::new("/tmp/settings"),
        Some("acme-web"),
    )
    .unwrap();
    let name = |v: &[String]| {
        v.iter()
            .find_map(|x| x.strip_prefix("--unit=").map(str::to_owned))
            .unwrap()
    };
    assert_eq!(name(&a), name(&b));
    assert_eq!(name(&a), unit_name("tehas"));
    assert_ne!(unit_name("tehas"), unit_name("tehas-two"));
}

#[test]
fn a_bad_industry_name_is_refused_naming_it_and_runs_nothing() {
    for bad in [
        "", "Tehas", "-tehas", "tehas-", "te has", "tehas;id", "../x",
    ] {
        let e = unit_argv(&host(), bad, Path::new(SETTINGS), None).unwrap_err();
        assert_eq!(e, UnitError::BadName(bad.to_owned()));
        assert!(e.to_string().contains(&format!("{bad:?}")), "{e}");
        let h = Host::default();
        let e = start(&h, TARGET, &host(), bad, Path::new(SETTINGS), None).unwrap_err();
        assert!(e.contains(&format!("{bad:?}")), "{e}");
        assert!(h.calls.borrow().is_empty(), "{bad:?}: {:?}", h.calls);
    }
}

#[test]
fn a_bad_project_name_is_refused_naming_it() {
    let e = unit_argv(&host(), "tehas", Path::new(SETTINGS), Some("Acme Web")).unwrap_err();
    assert_eq!(e, UnitError::BadName("Acme Web".to_owned()));
}

#[test]
fn every_property_is_its_own_two_arguments() {
    let a = argv("tehas", Some("acme-web"));
    for (i, x) in a.iter().enumerate() {
        assert!(!x.is_empty(), "an empty argument at {i}: {a:?}");
        assert!(!x.contains(' '), "a space in {x:?}");
        if x == "-p" {
            let v = &a[i + 1];
            assert!(v.contains('=') && !v.starts_with('-'), "-p then {v:?}");
        }
        assert!(!x.starts_with("-p "), "a joined property: {x:?}");
    }
}

#[test]
fn start_runs_systemd_run_as_root_on_the_host_once() {
    let h = Host::default();
    start(&h, TARGET, &host(), "tehas", Path::new(SETTINGS), None).unwrap();
    let argvs = h.argvs.borrow();
    assert_eq!(argvs.len(), 1, "{:?}", h.calls);
    let (program, args) = &argvs[0];
    assert_eq!(program, "ssh");
    let mut want = vec![
        TARGET.to_owned(),
        "sudo".to_owned(),
        "systemd-run".to_owned(),
    ];
    want.extend(argv("tehas", None));
    // On the raw arguments, not the joined line, which hides an empty
    // argument or one with a space in it.
    assert_eq!(args, &want);
    for c in h.calls.borrow().iter() {
        assert!(!c.contains("daemon-reload"), "{c}");
        assert!(!c.contains("systemctl"), "{c}");
    }
}

#[test]
fn a_refused_start_names_the_unit() {
    let h = Host::default();
    h.answer("ssh", 1, "");
    let e = start(&h, TARGET, &host(), "tehas", Path::new(SETTINGS), None).unwrap_err();
    assert!(e.contains("industry-fleet-tehas.service"), "{e}");
    assert!(e.contains(TARGET), "{e}");
    assert_eq!(h.count("ssh"), 1);
}

#[test]
fn an_argument_the_host_shell_would_split_runs_nothing() {
    let h = Host::default();
    let e = start(
        &h,
        TARGET,
        &host(),
        "tehas",
        Path::new("/srv/my settings"),
        None,
    )
    .unwrap_err();
    assert!(e.contains("/srv/my settings"), "{e}");
    assert!(h.calls.borrow().is_empty());
    let e = start(
        &h,
        "-oProxyCommand=x",
        &host(),
        "tehas",
        Path::new(SETTINGS),
        None,
    );
    assert!(e.is_err());
    assert!(h.calls.borrow().is_empty());
}

#[test]
fn the_layout_composes_the_program_and_plan_paths() {
    let l = Layout::under(Path::new("/srv/h"));
    assert_eq!(l.bin(), PathBuf::from("/srv/h/usr/local/bin"));
    assert_eq!(
        l.plan_file(),
        PathBuf::from("/srv/h/var/lib/industry/state/fleet/plan.json")
    );
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The words of a source file, split at anything that is not part of a
/// name, so "skill" or "kill-after" in prose is not the word itself.
fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

#[test]
fn the_crate_never_kills_a_unit() {
    let mut files = Vec::new();
    sources(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    assert!(!files.is_empty());
    for path in files {
        let w = words(&fs::read_to_string(&path).unwrap());
        for word in ["kill", "sigterm", "sigkill", "daemon-reload"] {
            assert!(
                !w.iter().any(|x| x == word),
                "{} holds {word}",
                path.display()
            );
        }
        for pair in w.windows(2) {
            assert!(
                !(pair[0] == "systemctl" && matches!(pair[1].as_str(), "kill" | "stop")),
                "{} holds systemctl {}",
                path.display(),
                pair[1]
            );
        }
    }
    // The rule reads words, not text: prose is not refused.
    assert!(!words("a skill, kill-after").contains(&"kill".to_owned()));
    assert!(words("libc::kill(pid)").contains(&"kill".to_owned()));
}
