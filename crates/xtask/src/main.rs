//! `cargo xtask tehas pull <tag> [--key <file>]` takes the factory's files at
//! that tehas release into `vendor/tehas/`. `cargo xtask tehas check` pulls
//! the tag the folder names again and fails when any file differs.
//! `cargo xtask web` writes the `assets.rs` of the workshop, the wizard and
//! the concierge, naming each script and style by a hash of its bytes;
//! `cargo xtask web check` fails when one is not the one it would write.
//! Both then check the scripts' types with the pinned `tsc`, when it is
//! there.

use std::process::ExitCode;

use xtask::{KEY, MANIFEST, VENDOR, check_folder, differences, pull, root, write};

const USAGE: &str = "usage: cargo xtask tehas pull <tag> [--key <file>]
       cargo xtask tehas check
       cargo xtask web [check]";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["tehas", "pull", tag] => pull_to_vendor(tag, None),
        ["tehas", "pull", tag, "--key", key] => pull_to_vendor(tag, Some(key)),
        ["tehas", "check"] => check(),
        ["web"] => web(false),
        ["web", "check"] => web(true),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// The key to trust: the file `--key` names, or the vendored one.
fn trusted_key(key: Option<&str>) -> Result<String, String> {
    let path = match key {
        Some(k) => k.into(),
        None => root().join(VENDOR).join(KEY),
    };
    std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "no trusted release key at {}: {e}; pass one with --key",
            path.display()
        )
    })
}

fn pull_to_vendor(tag: &str, key: Option<&str>) -> Result<(), String> {
    let key = trusted_key(key)?;
    let (manifest, files) = pull(tag, &key)?;
    write(&root().join(VENDOR), &manifest, &files)?;
    println!(
        "{VENDOR}: {} files from tehas {tag} (commit {})",
        files.len(),
        manifest.commit
    );
    Ok(())
}

fn check() -> Result<(), String> {
    let dir = root().join(VENDOR);
    let have =
        check_folder(&dir).map_err(|e| format!("{VENDOR} does not match {MANIFEST}:\n{e}"))?;
    let (want, files) = pull(&have.tag, &trusted_key(None)?)?;
    let mut diff = differences(&have, &files);
    if want.commit != have.commit {
        diff.push(format!("{} is now commit {}", have.tag, want.commit));
    }
    if want.release != have.release {
        diff.push(format!("the {} tarball has changed", have.tag));
    }
    if diff.is_empty() {
        println!("{VENDOR} matches tehas {}", have.tag);
        Ok(())
    } else {
        Err(format!(
            "{VENDOR} does not match tehas {}:\n{}",
            have.tag,
            diff.join("\n")
        ))
    }
}

/// Writes each crate's `assets.rs`, or with `check` only compares them.
fn web(check: bool) -> Result<(), String> {
    let root = root();
    let mut stale = Vec::new();
    for target in &xtask::web::TARGETS {
        let want = xtask::web::text(&root, target)?;
        let path = root.join(target.generated);
        let have = std::fs::read_to_string(&path).unwrap_or_default();
        if have == want {
            println!("{} is current", target.generated);
        } else if check {
            stale.push(target.generated);
        } else {
            std::fs::write(&path, want).map_err(|e| format!("{}: {e}", path.display()))?;
            println!("wrote {}", target.generated);
        }
    }
    if !stale.is_empty() {
        return Err(format!("{} stale: run cargo xtask web", stale.join(", ")));
    }
    use xtask::types::{TSC_VAR, TSC_VERSION, check_targets, find_tsc};
    match find_tsc()? {
        Some(tsc) => {
            check_targets(&tsc, &root, &xtask::web::TARGETS)?;
            println!("the scripts pass the type check (tsc {TSC_VERSION})");
        }
        None => println!(
            "type check skipped: no tsc {TSC_VERSION}; name one in {TSC_VAR} or put it on PATH"
        ),
    }
    Ok(())
}
