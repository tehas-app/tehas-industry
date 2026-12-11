//! deploy/README.md, "Obeya from 2.0" (#2335): the guide walks a host
//! that runs Obeya from industry 2.0 to 2.1, and every command and name
//! it writes must be one this program has. The checks hold the section
//! to the CLI's own usage text, the annex names and key of the settings'
//! own annex module, the program's own surface records for 2.0's
//! departed key, the settings' fixture for the state after step 4, and
//! the layout's own credstore. No needle here copies a name the program
//! owns: each is built from its constants, its usage text, its fixture
//! or its surface files. The second test edits a copy of the section in
//! memory and shows a changed name is caught.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The repository root, seen from this crate.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The guide's `### Obeya from 2.0` section: its heading to the next
/// heading or the file's end.
fn guide_section() -> String {
    let readme = std::fs::read_to_string(root().join("deploy/README.md")).unwrap();
    let mut lines = readme
        .lines()
        .skip_while(|l| l.trim() != "### Obeya from 2.0");
    assert!(
        lines.next().is_some(),
        "the guide has no Obeya from 2.0 heading"
    );
    let body = lines
        .take_while(|l| !l.starts_with("## "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!body.trim().is_empty(), "the section is empty");
    body
}

/// The text on one line: the usage comes out of the binary filled to a
/// width, so a command's words can sit on two lines of it.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The CLI's own usage text, as an unknown command prints it: the
/// binary's forms and the host's, in one answer that reads nothing.
fn usage() -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("not-a-command")
        .env("PATH", "")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(64), "{err}");
    assert!(err.starts_with("usage:"), "{err}");
    err
}

/// Each name the guide writes that the program does not have, one
/// sentence each. Empty says guide and program agree.
fn gaps(guide_text: &str) -> Vec<String> {
    let guide = flat(guide_text);
    let usage = flat(&usage());
    let mut gaps: Vec<String> = Vec::new();

    // The command forms the steps run, each against the CLI's own usage
    // text. The annex name in the apply form is the registry's own.
    for form in [
        "industry annex apply",
        "industry workshop create",
        "industry init",
        "industry upgrade",
    ] {
        if !usage.contains(form) {
            gaps.push(format!("the CLI's usage text names no {form}"));
        }
        if !guide.contains(form) {
            gaps.push(format!("the guide uses no {form}"));
        }
    }
    let apply = format!("industry annex apply {}", settings::view::annex::NAME);
    if !guide.contains(&apply) {
        gaps.push(format!("the guide uses no {apply}"));
    }
    // The flag that names a release, read from the host's own usage
    // table, in the guide's upgrade step.
    let version_flag = industry::host::cli::USAGE
        .lines()
        .find(|l| l.trim_start().starts_with("industry upgrade ["))
        .and_then(|l| {
            l.split_whitespace()
                .map(|t| t.trim_matches(|c| c == '[' || c == ']'))
                .find(|t| t.starts_with("--version"))
                .map(str::to_owned)
        })
        .expect("the host's usage table names no --version flag for upgrade");
    if !usage.contains(&version_flag) {
        gaps.push(format!("the CLI's usage text names no {version_flag}"));
    }
    let upgrade_version = format!("industry upgrade {version_flag}");
    if !guide.contains(&upgrade_version) {
        gaps.push(format!("the guide uses no {upgrade_version}"));
    }

    // The two keys: 2.1's is the settings' annex module's own constant,
    // and 2.0's is the name the program's own surface records departed
    // from the 2.0 list.
    if !guide.contains(settings::view::annex::ANNEX_OBEYA_KEY) {
        gaps.push(format!(
            "the guide uses no {}",
            settings::view::annex::ANNEX_OBEYA_KEY
        ));
    }
    let departures =
        std::fs::read_to_string(root().join("api/surface-2.1-departures.txt")).unwrap();
    let departed: Vec<String> = departures
        .lines()
        .filter_map(|l| l.strip_prefix("secret "))
        .map(|l| l.split_whitespace().next().unwrap_or_default().to_owned())
        .filter(|n| !n.is_empty())
        .collect();
    assert!(
        !departed.is_empty(),
        "the departures file names no departed secret"
    );
    for name in departed {
        if !guide.contains(&name) {
            gaps.push(format!("the guide uses no departed secret {name}"));
        }
    }

    // The annex's tables and the list key, against the settings' own
    // names: the entry header from the settings' own builder, and the
    // rest from the fixture the settings' tests and the gate's hop run
    // hold the state after step 4 to.
    let entry = settings::view::annex::section(settings::view::annex::NAME, None);
    if !guide.contains(&entry) {
        gaps.push(format!("the guide uses no {entry}"));
    }
    let fixture = std::fs::read_to_string(
        root().join("crates/settings/tests/fixtures/obeya-from-2.0/on-2.1/industry.toml"),
    )
    .unwrap();
    let mut tables = 0;
    for line in fixture.lines() {
        let line = line.trim();
        if line == entry || line.starts_with(&format!("{}.", entry.trim_end_matches(']'))) {
            tables += 1;
            if !guide.contains(line) {
                gaps.push(format!("the guide uses no settings table {line}"));
            }
        }
    }
    assert!(tables > 0, "the fixture writes no annex table");
    let quoted = format!("[\"{}\"]", settings::view::annex::NAME);
    let list_key = fixture
        .lines()
        .map(str::trim)
        .find_map(|l| {
            let (key, value) = l.split_once('=')?;
            (value.trim() == quoted).then(|| key.trim().to_owned())
        })
        .expect("the on-2.1 fixture writes no list naming the registry's annex");
    if !guide.contains(&format!("{list_key} =")) {
        gaps.push(format!("the guide sets no key {list_key}"));
    }

    // The previous copy of the shared layer, built from the layout's
    // own credstore and the shared layer's own name.
    let previous = provision::layout::Layout::system()
        .credstore()
        .join(format!("{}.previous", provision::create::SHARED));
    if !guide.contains(&previous.display().to_string()) {
        gaps.push(format!("the guide names no {}", previous.display()));
    }
    gaps
}

/// The section as written holds every command and name the program has.
#[test]
fn obeya_from_2_0_names_only_names_the_program_has() {
    assert!(
        settings::view::annex::spec(settings::view::annex::NAME).is_some(),
        "the registry does not know its own annex name"
    );
    let gaps = gaps(&guide_section());
    assert!(gaps.is_empty(), "guide and program drift apart: {gaps:#?}");
}

/// The red proof, in memory: each scratch edit changes one name of the
/// section, and each such change must be caught.
#[test]
fn a_changed_name_in_the_guide_is_caught() {
    let guide = guide_section();
    let list_key = format!("{} =", {
        // The same key the checks take from the fixture, with its
        // assignment, so the edit writes over every use of it.
        let fixture = std::fs::read_to_string(
            root().join("crates/settings/tests/fixtures/obeya-from-2.0/on-2.1/industry.toml"),
        )
        .unwrap();
        let quoted = format!("[\"{}\"]", settings::view::annex::NAME);
        fixture
            .lines()
            .map(str::trim)
            .find_map(|l| {
                let (key, value) = l.split_once('=')?;
                (value.trim() == quoted).then(|| key.trim().to_owned())
            })
            .expect("the on-2.1 fixture writes no list naming the registry's annex")
    });
    let previous = provision::layout::Layout::system()
        .credstore()
        .join(format!("{}.previous", provision::create::SHARED));
    let previous = previous.display().to_string();
    let plant = {
        let fixture = std::fs::read_to_string(
            root().join("crates/settings/tests/fixtures/obeya-from-2.0/on-2.1/industry.toml"),
        )
        .unwrap();
        let entry = settings::view::annex::section(settings::view::annex::NAME, None);
        fixture
            .lines()
            .map(str::trim)
            .find(|l| l.starts_with(&format!("{}.", entry.trim_end_matches(']'))))
            .expect("the fixture writes no annex subtable")
            .to_owned()
    };
    let version_flag = industry::host::cli::USAGE
        .lines()
        .find(|l| l.trim_start().starts_with("industry upgrade ["))
        .and_then(|l| {
            l.split_whitespace()
                .map(|t| t.trim_matches(|c| c == '[' || c == ']'))
                .find(|t| t.starts_with("--version"))
                .map(str::to_owned)
        })
        .expect("the host's usage table names no --version flag for upgrade");

    let edits: [(&str, String, String); 8] = [
        (
            "industry annex apply",
            "industry annex apply".to_owned(),
            "industry annex deploy".to_owned(),
        ),
        (
            "industry workshop create",
            "industry workshop create".to_owned(),
            "industry workshop make".to_owned(),
        ),
        (
            "industry init",
            "industry init".to_owned(),
            "industry setup".to_owned(),
        ),
        (
            "the upgrade's version flag",
            format!("industry upgrade {version_flag}"),
            "industry upgrade --release".to_owned(),
        ),
        (
            "the annex key",
            settings::view::annex::ANNEX_OBEYA_KEY.to_owned(),
            "INDUSTRY_ANNEX_OTHER_KEY".to_owned(),
        ),
        // A renamed table keeps the old header as a prefix, so the
        // header's closing bracket has to go for the edit to bite.
        (
            "an annex table",
            plant.clone(),
            format!("{}s]", plant.trim_end_matches(']')),
        ),
        ("the annex list key", list_key, "annex_list =".to_owned()),
        (
            "the previous layer",
            previous.clone(),
            previous.replace(".previous", ".old"),
        ),
    ];
    for (what, from, to) in edits {
        assert!(
            guide.contains(&from),
            "the edit of {what} finds nothing: {from}"
        );
        let edited = guide.replace(&from, &to);
        let found = gaps(&edited);
        assert!(!found.is_empty(), "the edit of {what} was not caught");
    }
}
