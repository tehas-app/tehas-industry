//! `cargo xtask store-dumps` writes the dumps of what industry's v1.0.0
//! tag leaves on disk: the usage db, the millwright's memory, and the
//! wizard's and the workshop's stores, each one it made and one it brought
//! up to date. 2.0's tests open them (the clean-house annex, item 8).
//! `cargo xtask store-dumps check` makes them again and fails when one
//! differs from the committed fixture.
//!
//! It exports the tag with `git archive`, adds the programs of
//! `crates/xtask/store-dumps/` to it as examples of the crates whose code
//! they run, builds them there with the tag's own lock file and toolchain,
//! runs them, and dumps each file they leave with sqlite3's `.dump`. The
//! programs set what v1.0.0 draws at random or stamps with the time to fixed
//! values, so every run writes the same bytes. It is not part of the gate:
//! it builds the tag's code, which takes minutes. Run it after a change to
//! a program or a fixture.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The release whose stores 2.0 opens.
pub const TAG: &str = "v1.0.0";

/// One program run in the export: an example of `package`, built from
/// `source`.
pub struct Program {
    pub package: &'static str,
    /// The example's name, unique across the packages, since cargo puts
    /// every example in one folder.
    pub example: &'static str,
    pub source: &'static str,
}

/// The programs, in the order they run. Each leaves its files in the folder
/// it is given. The memory's also takes v1.0.0's `industry-millwright`.
pub const PROGRAMS: [Program; 4] = [
    Program {
        package: "industry",
        example: "store_dump_usage",
        source: include_str!("../store-dumps/usage.rs"),
    },
    Program {
        package: "millwright",
        example: "store_dump_mem",
        source: include_str!("../store-dumps/mem.rs"),
    },
    Program {
        package: "wizard",
        example: "store_dump_wizard",
        source: include_str!("../store-dumps/wizard.rs"),
    },
    Program {
        package: "workshop",
        example: "store_dump_workshop",
        source: include_str!("../store-dumps/workshop.rs"),
    },
];

/// One dump: the file a program leaves, the fixture it becomes, and the
/// comment the fixture starts with.
pub struct Dump {
    pub file: &'static str,
    pub fixture: &'static str,
    pub header: &'static str,
}

const WRITTEN: &str =
    "-- Written by `cargo xtask store-dumps`: v1.0.0's code, then sqlite3's .dump.\n";

pub const DUMPS: [Dump; 8] = [
    Dump {
        file: "usage-new.db",
        fixture: "crates/industry-loop/tests/fixtures/usage-1.0.0-new.sql",
        header: "\
-- usage.db as industry v1.0.0 leaves a file it made: its Store::open, then one
-- record read with catch_up, with the user_version added. The emptied tables
-- totals_1 to totals_3 are what its road through the versions left behind.
",
    },
    Dump {
        file: "usage-grown.db",
        fixture: "crates/industry-loop/tests/fixtures/usage-1.0.0-grown.sql",
        header: "\
-- usage.db as industry v1.0.0 leaves a file of version 1 that an older
-- release made: its Store::open moved it up to 4. With the user_version added.
",
    },
    Dump {
        file: "mem-new.db",
        fixture: "crates/millwright/tests/fixtures/mem-1.0.0-new.sql",
        header: "\
-- The millwright's memory as industry v1.0.0 leaves one it made: a lesson
-- and a case added with its `industry-millwright mem`. The rows' times, which
-- v1.0.0 stamps as it writes them, are set to one.
",
    },
    Dump {
        file: "mem-grown.db",
        fixture: "crates/millwright/tests/fixtures/mem-1.0.0-grown.sql",
        header: "\
-- The millwright's memory as industry v1.0.0 leaves the oldest one, with a
-- row in each table, after its `industry-millwright mem init` brought it up
-- to date. The added columns sit last, where ALTER TABLE put them.
",
    },
    Dump {
        file: "wizard-new.db",
        fixture: "crates/wizard/tests/fixtures/store-1.0.0-new.sql",
        header: "\
-- The wizard's store as industry v1.0.0 leaves one it made: a draft with a
-- person's line, a wizard's line with an offer, and a ticket version a
-- plugin skill shaped. The draft's token, which v1.0.0 draws at random, is
-- set to the one the tests pin.
",
    },
    Dump {
        file: "wizard-grown.db",
        fixture: "crates/wizard/tests/fixtures/store-1.0.0-grown.sql",
        header: "\
-- The wizard's store as industry v1.0.0 leaves the oldest one (drafts with
-- no token and no shaped_with, lines with no choices and no issue, ticket
-- versions with no shaped columns) after its Store::open added the columns
-- and gave the draft its token, set then to the one the tests pin.
",
    },
    Dump {
        file: "workshop-new.db",
        fixture: "crates/workshop-sync/tests/fixtures/store-1.0.0-new.sql",
        header: "\
-- The workshop's store as industry v1.0.0 leaves one it made: a chat line, a
-- person's chat about a ticket with a shaped answer, and a ticket's state
-- with its history.
",
    },
    Dump {
        file: "workshop-grown.db",
        fixture: "crates/workshop-sync/tests/fixtures/store-1.0.0-grown.sql",
        header: "\
-- The workshop's store as industry v1.0.0 leaves one whose ticket_chat was
-- made before answers said whether plugin skills shaped them: its
-- Store::open added the column.
",
    },
];

/// A fixture's text: its header, sqlite3's `.dump` of the file, and the
/// file's user_version, which `.dump` leaves out, when it is not 0.
pub fn fixture_text(header: &str, dump: &str, user_version: i64) -> String {
    let mut text = format!("{header}{WRITTEN}{dump}");
    if user_version != 0 {
        text.push_str(&format!("PRAGMA user_version={user_version};\n"));
    }
    text
}

/// Every dump's fixture path and the text it should hold, made in `work`:
/// the export goes in `work/<TAG>`, the build in `work/target`, which is
/// kept for the next run, and the files in `work/out`.
pub fn make_dumps(root: &Path, work: &Path) -> Result<Vec<(&'static str, String)>, String> {
    let export = work.join(TAG);
    let out = work.join("out");
    for dir in [&export, &out] {
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tar = run(Command::new("git")
        .args(["archive", "--format=tar", TAG])
        .current_dir(root))
    .map_err(|e| format!("{e} (fetch the tag: git fetch origin tag {TAG})"))?;
    tar::Archive::new(tar.as_slice())
        .unpack(&export)
        .map_err(|e| format!("{TAG}: {e}"))?;
    for p in &PROGRAMS {
        let dir = export.join("crates").join(p.package).join("examples");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let file = dir.join(format!("{}.rs", p.example));
        std::fs::write(&file, p.source).map_err(|e| format!("{}: {e}", file.display()))?;
    }
    let target = work.join("target");
    let mut build = Command::new("cargo");
    build
        .args([
            "build",
            "--locked",
            "--quiet",
            "--bin",
            "industry-millwright",
        ])
        .current_dir(&export)
        .env("CARGO_TARGET_DIR", &target)
        // The tag's rust-toolchain.toml picks the toolchain, not this run's.
        .env_remove("RUSTUP_TOOLCHAIN");
    for p in &PROGRAMS {
        build.args(["--package", p.package, "--example", p.example]);
    }
    run(&mut build)?;
    let bin = target.join("debug");
    for p in &PROGRAMS {
        let mut program = Command::new(bin.join("examples").join(p.example));
        program.arg(&out);
        if p.package == "millwright" {
            program.arg(bin.join("industry-millwright"));
        }
        run(&mut program)?;
    }
    let mut texts = Vec::new();
    for d in &DUMPS {
        let file = out.join(d.file);
        let dump = sqlite3(&file, ".dump")?;
        let version = sqlite3(&file, "PRAGMA user_version")?;
        let version: i64 = version
            .trim()
            .parse()
            .map_err(|e| format!("{}: user_version {version:?}: {e}", d.file))?;
        texts.push((d.fixture, fixture_text(d.header, &dump, version)));
    }
    let _ = std::fs::remove_dir_all(&export);
    let _ = std::fs::remove_dir_all(&out);
    Ok(texts)
}

/// Where `make_dumps` works: under the build's target folder.
pub fn dumps_dir(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"))
        .join("store-dumps")
}

fn sqlite3(file: &Path, command: &str) -> Result<String, String> {
    let out = run(Command::new("sqlite3").arg(file).arg(command))?;
    String::from_utf8(out).map_err(|e| format!("sqlite3 {}: {e}", file.display()))
}

/// What `command` printed, or why it failed.
fn run(command: &mut Command) -> Result<Vec<u8>, String> {
    let name = format!("{:?}", command.get_program());
    let out = command.output().map_err(|e| format!("{name}: {e}"))?;
    if out.status.success() {
        Ok(out.stdout)
    } else {
        Err(format!(
            "{name} failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}
