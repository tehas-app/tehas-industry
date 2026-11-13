//! The millwright skill is a short core that every pass reads and a file a
//! step under `references/`, read when that step has work (#302). A pass
//! that reads the whole skill each shift starts its context half full.

use std::path::{Path, PathBuf};

fn skill_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../skills/millwright")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The rows of the core's table of sections: (section, file).
fn sections(core: &str) -> Vec<(String, String)> {
    let table = core
        .split("| Section | File | Read it |")
        .nth(1)
        .expect("the core has the table of sections");
    table
        .lines()
        .skip(2)
        .map(str::trim)
        .take_while(|l| l.starts_with('|'))
        .map(|l| {
            let cells: Vec<&str> = l.trim_matches('|').split('|').map(str::trim).collect();
            (cells[0].to_owned(), cells[1].trim_matches('`').to_owned())
        })
        .collect()
}

/// About 5000 tokens: a third of the skill as it was whole.
const CORE_MAX: usize = 20_000;

#[test]
fn the_core_stays_short() {
    let core = read(&skill_dir().join("SKILL.md"));
    assert!(
        core.len() <= CORE_MAX,
        "SKILL.md is {} bytes; move a step's detail to references/",
        core.len()
    );
}

#[test]
fn every_section_in_the_table_is_in_its_file() {
    let dir = skill_dir();
    let rows = sections(&read(&dir.join("SKILL.md")));
    assert!(rows.len() >= 14, "{rows:?}");
    for (names, file) in &rows {
        let text = read(&dir.join(file));
        // The two files that came before the split name their sections
        // their own way; every file of the split carries a section heading
        // for each name in its row.
        if file.ends_with("learning.md") || file.ends_with("monitoring.md") {
            continue;
        }
        for name in names.split(", ") {
            assert!(
                text.contains(&format!("\n## {name}\n")),
                "{file} has no section {name:?}"
            );
        }
    }
}

#[test]
fn every_reference_file_is_in_the_table() {
    let dir = skill_dir();
    let rows = sections(&read(&dir.join("SKILL.md")));
    for entry in std::fs::read_dir(dir.join("references")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let file = format!("references/{name}");
        assert!(
            rows.iter().any(|(_, f)| *f == file),
            "{file} is not in the table"
        );
    }
}

/// The steps that read a reference name it, and the core keeps the rules of
/// reading: no bundles, bounded reads, sections of the adapter's long files.
#[test]
fn the_core_names_its_files_and_the_rules_of_reading() {
    let core = read(&skill_dir().join("SKILL.md"));
    for want in [
        "**Unstick stopped runs** (`references/unstick.md`)",
        "**Stuck pull requests** (`references/stuck-pull-requests.md`)",
        "**Epics made ready** (`references/epics.md`)",
        "**Feed the line** (`references/feed.md`)",
        "One command per tool call.",
        "`=== asks ===`",
        "Bound every read",
        "`factory status --json`",
        "carries a `LIMIT`",
        "read a section, not the",
        "## Hard rules",
        "### Before any ready",
        "## The feed's value",
    ] {
        assert!(core.contains(want), "{want:?} not in SKILL.md");
    }
}

/// A person's question about a stuck factory loads the skill, not the source
/// (#787): the description matches it, AGENTS.md sends it there, and
/// `stuck-factory.md` answers it without a pass.
#[test]
fn a_persons_question_about_a_stuck_factory_finds_the_skill() {
    let dir = skill_dir();
    let core = read(&dir.join("SKILL.md"));
    let description = core
        .lines()
        .find_map(|l| l.strip_prefix("description: "))
        .expect("SKILL.md has a description");
    assert!(
        description.contains("a person asks why a factory starts nothing"),
        "{description}"
    );
    assert!(description.len() <= 600, "the description stays short");

    let agents = read(&dir.join("../../AGENTS.md"))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for want in [
        "## Questions about a factory",
        "loads the millwright skill",
        "It is not answered from the source.",
    ] {
        assert!(agents.contains(want), "{want:?} not in AGENTS.md");
    }

    let stuck = read(&dir.join("references/stuck-factory.md"));
    assert!(stuck.contains("\n## A person's question\n"));
    assert!(stuck.contains("read on its own, with no pass"));
    assert!(stuck.contains("`scripts/factory decisions"));
}
