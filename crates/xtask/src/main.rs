//! `cargo xtask tehas pull <tag> [--key <file>]` takes the factory's files at
//! that tehas release into `vendor/tehas/`. `cargo xtask tehas check` pulls
//! the tag the folder names again and fails when any file differs.
//! `cargo xtask tehas pull --commit <sha> [--key <file>]` takes them,
//! unsigned, from a commit on tehas's v22_riphub, for industry's branch of
//! that name until the trio is tagged. A plain check refuses that folder;
//! `cargo xtask tehas check --branch` holds the files to its manifest, and
//! with `--again` pulls the commit again and compares.
//! `cargo xtask tehas check --base <branch>` is the vendored job's: it runs
//! `check --branch --again` for a commit pull on a pull request into
//! industry's v22_riphub, refuses one anywhere else, and runs the plain
//! check for a tag.
//! `cargo xtask tehas trial main` takes them, unsigned, from the head of
//! tehas's main, its PIN naming the newest release tag that head reaches,
//! and `cargo xtask tehas trial prerelease` from tehas's newest
//! prerelease tag ahead of the pin, if there is one, signed and checked as
//! a pull is, with the adapter and front pins of that tag. Both are for the
//! scheduled job `factory-ahead`, which runs industry's tests against the
//! factory ahead of the pin and never commits the folder: a trial of main
//! names a branch every check refuses (tehas-app/tehas-industry#3459).
//! `cargo xtask tehas kit <checkout> [<commit>]` takes the front-end kit
//! from the committed files of a local tehas checkout, at its HEAD or at
//! the commit named, until a tag ships it; the check fails while it does.
//! `cargo xtask tehas front <tag>` pins the front of that tehas release,
//! read out of its signed release tarball, checked with the vendored
//! release key, in `vendor/tehas-front.pin`.
//! `cargo xtask tehas adapter <tag>` pins the adapter host of that tehas
//! release the same way, in `vendor/tehas-adapter.pin`; every check refuses
//! a pin whose shapes line is not the hash of the vendored world files, so
//! the folder and the pin move together.
//! A pull also writes `crates/redact/src/shapes.rs`, what the code host's
//! tokens look like, from the vetted list it took, and refuses a list whose
//! shapes would blind the mask before it writes anything. Every check
//! refuses that file when the list gives another. Commit the two together.
//! `cargo xtask surface` writes the surface list of the line this tree is
//! on, `api/surface-2.4.txt` here, the public names of industry 2.4, from
//! the code; `cargo xtask surface check` fails when the file is not what
//! it would write.
//! `cargo xtask api-versions` writes the record of each served API's
//! current version, `api/versions/<api>/<major>.<minor>.txt`, from the
//! code, the samples and the schemas, with its line in
//! `api/versions.lock`, when it has none (`api_versions::api_write`). A record
//! is never written again: when the code makes other lines, the API's
//! version in `api/versions.toml` moves first, and a missing record that
//! the lock still names or that a release candidate or release tag
//! carries is refused, not written anew. `--rewrite` writes the current
//! record and its lock line again, for the alphas and betas, before the
//! first release candidate (docs/specs/2026-12-01-ui-layer.md, section
//! 11.2, P6); it refuses a record a release candidate or release carries.
//! Only these writes read the tags; `cargo xtask api-versions check`
//! reads no git and fails with each problem of the records, as the
//! xtask's tests do.
//! `cargo xtask config-check --settings <path>` copies each instance of a
//! settings checkout, rewrites the copy as `industry upgrade` does and loads
//! it as 2.0 ([`xtask::config_check`]), with a `pass` line for each factory
//! loaded and one for its instance. It exits 1 when any instance fails,
//! and 78 when `--settings` is missing or names no directory.
//! `cargo xtask config-check --settings <path> --render <out>` also writes
//! each loaded factory's pushed form into `<out>/<factory>/`
//! ([`xtask::config_check`]); it exits 78 when `--render` has no
//! value, or names a path inside the checkout or one that is not empty.
//! `cargo xtask hop` runs industry's signed releases, kept in
//! `~/.cache/tehas-industry-hop` by tag: the 2.0 one on the settings of each
//! state of deploy/README.md, "Obeya from 2.0", which it must read as the
//! guide says (#2335), the 2.1 one on a host's settings, whose state
//! this tree's programs then go on from (tehas-app/tehas-interface#24), and
//! the 2.2 one the same with two factories, and then back to 2.2 and forward
//! again. The 2.3 one does as the 2.2 one, with its own Interface program in
//! front. `cargo xtask hop 2.1 2.2` runs those it names, side by side. Each
//! needs the network the first time.
//! `cargo xtask sandboxed` runs every test that needs a sandbox, where one must
//! be, and fails when fewer ran than are written down ([`sandboxed`]).
//! `cargo xtask scenes <folder>` plays the table of scenes of a factory's read commands
//! with the factory's own programs, and holds the tests' stand-in to them so ([`scenes`]).
//! `cargo xtask pins` is a check before a release is tagged: whatever this
//! tree pins holds the newest published patch of the line before it, asked
//! of the pinned repositories' own history ([`pins`]). It needs the network.
//! `cargo xtask pins <checkout>` asks it of another checkout.
//! `cargo xtask pairs check` is a check before a release is tagged too: what
//! moved from industry to the Interface is offered by exactly one of them, by
//! this tree's feature record and that of the pinned Interface ([`pairs`]).
//! `cargo xtask quick [base]` is the light check for while a change is made:
//! the format, clippy, and the tests of the crates changed since `base`
//! (origin/main when not named). `scripts/verify.sh` stays the gate.
//! `cargo xtask changed <base>` prints the selection of `scripts/verify.sh
//! --changed`: none, all, or a nextest filterset of the changed packages
//! and of every package that depends on one.

use std::process::ExitCode;

/// The released programs a host upgrades from, on settings and state this
/// tree reads too: a gate step of `scripts/verify.sh`. A binary-only module:
/// it is a developer step, not part of xtask's library surface.
mod hop;

/// The served APIs' records: `api-versions` and its check, binary-only
/// like the one above, so the records add nothing to xtask's library.
mod api_versions;

/// The check of the pins before a tag, binary-only like the ones above.
mod pins;

/// The run of the tests that need a sandbox, binary-only like the ones above.
mod sandboxed;

/// The scenes of a factory's read interface by its own programs, binary-only like the
/// ones above.
mod scenes;

/// The check of what moved to the Interface, binary-only like the ones above.
mod pairs;

use xtask::{
    ADAPTER_PIN, Commit, FRONT_PIN, KEY, MANIFEST, Mode, Pin, VENDOR, adapter_pin_refused,
    check_folder, check_mode, differences, kit_pin_refused, pin_refused, pull, pull_adapter,
    pull_commit, pull_front, pull_kit, read_folder, redact_shapes_refused, root, with_kit,
    without_kit, write, write_pull,
};

const USAGE: &str = "usage: cargo xtask tehas pull <tag> [--key <file>]
       cargo xtask tehas pull --commit <40-hex sha> [--key <file>]
       cargo xtask tehas check
       cargo xtask tehas check --branch [--again]
       cargo xtask tehas check --base <branch the pull request goes into>
       cargo xtask tehas trial main|prerelease
       cargo xtask tehas kit <tehas checkout> [<commit>]
       cargo xtask tehas front <tag>
       cargo xtask tehas adapter <tag>
       cargo xtask surface [check]
       cargo xtask api-versions [check | --rewrite]
       cargo xtask config-check --settings <path> [--render <out>]
       cargo xtask hop [2.0] [2.1] [2.2] [2.3]
       cargo xtask sandboxed
       cargo xtask scenes <folder of the factory's programs> [--print]
       cargo xtask pins [<checkout>]
       cargo xtask pairs check
       cargo xtask quick [base]
       cargo xtask changed <base>";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if args.first() == Some(&"config-check") {
        return config_check(&args[1..]);
    }
    let done = match args.as_slice() {
        ["tehas", "pull", "--commit", commit] => commit_to_vendor(commit, None),
        ["tehas", "pull", "--commit", commit, "--key", key] => commit_to_vendor(commit, Some(key)),
        ["tehas", "pull", tag] => pull_to_vendor(tag, None),
        ["tehas", "pull", tag, "--key", key] => pull_to_vendor(tag, Some(key)),
        ["tehas", "check"] => check(),
        ["tehas", "check", "--branch"] => check_branch(false),
        ["tehas", "check", "--branch", "--again"] => check_branch(true),
        ["tehas", "check", "--base", base] => check_for(base),
        ["tehas", "trial", "main"] => trial_main(),
        ["tehas", "trial", "prerelease"] => trial_prerelease(),
        ["tehas", "front", tag] => front_to_vendor(tag),
        ["tehas", "adapter", tag] => adapter_to_pin(tag),
        ["tehas", "kit", checkout] => kit_to_vendor(checkout, None),
        ["tehas", "kit", checkout, commit] => kit_to_vendor(checkout, Some(commit)),
        ["surface"] => surface(false),
        ["surface", "check"] => surface(true),
        ["api-versions"] => api_versions(false),
        ["api-versions", "--rewrite"] => api_versions(true),
        ["api-versions", "check"] => api_versions_check(),
        ["hop", from @ ..] if from.iter().all(|f| hop::HOPS.contains(f)) => hop::run(from),
        ["sandboxed"] => sandboxed::run(&root()),
        ["scenes", rest @ ..] => scenes::run(rest),
        ["pins"] => pins::run(&root()),
        ["pins", checkout] => pins::run(std::path::Path::new(checkout)),
        ["pairs", "check"] => pairs::run(&root()),
        ["quick"] => quick("origin/main"),
        ["quick", base] => quick(base),
        ["changed", base] => changed(base),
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

/// `config-check --settings <path> [--render <out>]`: 78 before anything
/// is read when the path is not given or is no directory, or when `--render`
/// has no value or names a path the render refuses; 1 when an instance
/// fails.
fn config_check(args: &[&str]) -> ExitCode {
    use std::path::Path;
    let (path, render) = match args {
        ["--settings", path] => (Path::new(path), None),
        ["--settings", path, "--render", out] | ["--render", out, "--settings", path] => {
            (Path::new(path), Some(Path::new(out)))
        }
        _ => {
            eprintln!("usage: cargo xtask config-check --settings <path> [--render <out>]");
            return ExitCode::from(78);
        }
    };
    if !path.is_dir() {
        eprintln!(
            "config-check: --settings {} is not a directory",
            path.display()
        );
        return ExitCode::from(78);
    }
    let scratch =
        std::env::temp_dir().join(format!("industry-config-check-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let checked = xtask::config_check(path, &scratch, render);
    if let Some(why) = &checked.refused {
        eprintln!("config-check: --render {why}");
        return ExitCode::from(78);
    }
    let _ = std::fs::remove_dir_all(&scratch);
    for line in &checked.lines {
        println!("{line}");
    }
    if checked.failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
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
    write_pull(&root(), &manifest, &files)?;
    println!(
        "{VENDOR}: {} files from tehas {tag} (commit {})",
        files.len(),
        manifest.commit
    );
    Ok(())
}

fn commit_to_vendor(commit: &str, key: Option<&str>) -> Result<(), String> {
    let commit = Commit::parse(commit)?;
    let key = trusted_key(key)?;
    let (manifest, files) = pull_commit(&commit, &key)?;
    write_pull(&root(), &manifest, &files)?;
    println!(
        "{VENDOR}: {} files from tehas's {} at {commit}, unsigned, NOT A RELEASE",
        files.len(),
        xtask::TEHAS_BRANCH
    );
    Ok(())
}

fn trial_main() -> Result<(), String> {
    let trial = xtask::pull_trial_head(&trusted_key(None)?)?;
    xtask::write_trial(&root(), &trial)?;
    println!(
        "{VENDOR}: {} files from tehas's {} at {}, past {}, unsigned, A TRIAL: never commit it",
        trial.files.len(),
        xtask::TRIAL_BRANCH,
        trial.manifest.commit,
        trial.reached
    );
    Ok(())
}

/// A trial of the newest prerelease ahead of the pin moves what a pin to it
/// moves: the folder, then the adapter pin and the front pin, each from
/// that signed release. With none ahead, it says so and moves nothing.
fn trial_prerelease() -> Result<(), String> {
    let at = root().join(VENDOR).join(xtask::PIN);
    let pinned = std::fs::read_to_string(&at).map_err(|e| format!("{}: {e}", at.display()))?;
    let pinned = pinned.trim();
    let Some(tag) = xtask::tehas_newest_prerelease(pinned)? else {
        println!("{VENDOR}: no prerelease ahead of {pinned}");
        return Ok(());
    };
    pull_to_vendor(&tag, None)?;
    adapter_to_pin(&tag)?;
    front_to_vendor(&tag)
}

fn front_to_vendor(tag: &str) -> Result<(), String> {
    let pin = pull_front(tag, &trusted_key(None)?)?;
    let to = root().join(FRONT_PIN);
    std::fs::write(&to, pin).map_err(|e| format!("{}: {e}", to.display()))?;
    println!("{FRONT_PIN}: the front of tehas {tag}");
    Ok(())
}

/// Pin the adapter host of `tag`: its release's signature is checked with
/// the vendored key as the front's is, and the pin's hashes all come from
/// those signed bytes, save the shapes line, which comes from the vendored
/// folder. The folder must agree with its manifest first: a hand-edited
/// folder must not be pinned to a release as if it were the factory's.
fn adapter_to_pin(tag: &str) -> Result<(), String> {
    let dir = root().join(VENDOR);
    check_folder(&dir).map_err(|e| format!("{VENDOR} does not match {MANIFEST}:\n{e}"))?;
    let key = trusted_key(None)?;
    let pin = pull_adapter(tag, &key, &read_folder(&dir)?)?;
    let to = root().join(ADAPTER_PIN);
    std::fs::write(&to, pin.render()).map_err(|e| format!("{}: {e}", to.display()))?;
    println!("{ADAPTER_PIN}: the adapter of tehas {tag}");
    Ok(())
}

/// The law that holds the adapter pin and the vendored folder to one
/// world, run by every check: [`xtask::adapter_pin_refused`] says why they
/// do not agree, if they do not.
fn adapter_pin_ok() -> Result<(), String> {
    match adapter_pin_refused(&root().join(ADAPTER_PIN), &root().join(VENDOR)) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

/// The law that holds redact's table of the code host's tokens to the
/// vendored list, run by every check beside [`adapter_pin_ok`].
fn redact_shapes_ok() -> Result<(), String> {
    match redact_shapes_refused(&root()) {
        Some(why) => Err(why),
        None => Ok(()),
    }
}

fn kit_to_vendor(checkout: &str, at: Option<&str>) -> Result<(), String> {
    let dir = root().join(VENDOR);
    let have =
        check_folder(&dir).map_err(|e| format!("{VENDOR} does not match {MANIFEST}:\n{e}"))?;
    let (commit, kit) = pull_kit(std::path::Path::new(checkout), at)?;
    let (manifest, files) = with_kit(&have, &read_folder(&dir)?, &kit, &commit)?;
    write(&dir, &manifest, &files)?;
    println!(
        "{VENDOR}: the kit, {} files, from tehas commit {commit}; pull a tag that ships it to repin",
        kit.len()
    );
    Ok(())
}

fn check() -> Result<(), String> {
    let dir = root().join(VENDOR);
    let mut have =
        check_folder(&dir).map_err(|e| format!("{VENDOR} does not match {MANIFEST}:\n{e}"))?;
    adapter_pin_ok()?;
    redact_shapes_ok()?;
    let Pin::Tag { tag, release, .. } = have.pin.clone() else {
        return Err(pin_refused(&have, false).unwrap_or_default());
    };
    let (want, mut files) = pull(&tag, &trusted_key(None)?)?;
    let refused = kit_pin_refused(&have);
    if refused.is_some() {
        have.files = without_kit(&have.files);
        files = without_kit(&files);
    }
    let mut diff = differences(&have, &files);
    diff.extend(refused);
    if want.commit != have.commit {
        diff.push(format!("{tag} is now commit {}", want.commit));
    }
    if !matches!(&want.pin, Pin::Tag { release: r, .. } if *r == release) {
        diff.push(format!("the {tag} tarball has changed"));
    }
    if diff.is_empty() {
        println!("{VENDOR} matches tehas {tag}");
        Ok(())
    } else {
        Err(format!(
            "{VENDOR} does not match tehas {tag}:\n{}",
            diff.join("\n")
        ))
    }
}

/// The check of a commit pull: the files hold to the manifest, and with
/// `again` the commit is still on tehas's branch and its files the same.
fn check_branch(again: bool) -> Result<(), String> {
    let dir = root().join(VENDOR);
    let have =
        check_folder(&dir).map_err(|e| format!("{VENDOR} does not match {MANIFEST}:\n{e}"))?;
    if let Some(why) = pin_refused(&have, true) {
        return Err(why);
    }
    adapter_pin_ok()?;
    redact_shapes_ok()?;
    let name = have.name();
    if again {
        let key = trusted_key(None)?;
        let (_, files) = pull_commit(&have.commit, &key)?;
        let diff = differences(&have, &files);
        if !diff.is_empty() {
            return Err(format!(
                "{VENDOR} does not match tehas {name}:\n{}",
                diff.join("\n")
            ));
        }
    }
    println!("{VENDOR} matches tehas {name}, unsigned, NOT A RELEASE");
    Ok(())
}

/// The vendored job's check, for a pull request into industry's `base`
/// (empty on a push): [`check_mode`] picks it.
fn check_for(base: &str) -> Result<(), String> {
    let dir = root().join(VENDOR);
    let have =
        check_folder(&dir).map_err(|e| format!("{VENDOR} does not match {MANIFEST}:\n{e}"))?;
    match check_mode(&have, base)? {
        Mode::Plain => check(),
        Mode::Branch => check_branch(true),
    }
}

/// Writes the surface list of the line this tree is on, or with `check`
/// only compares it.
fn surface(check: bool) -> Result<(), String> {
    use xtask::surface::{file, generate, released_minor, text};
    let root = root();
    let minor = released_minor(&root)?;
    let name = file(&minor).ok_or_else(|| {
        format!("the surface tool has no list for industry {minor}: add its file to xtask's surface module")
    })?;
    let found = generate(&root)?;
    if !found.unused.is_empty() {
        return Err(format!(
            "NOT_PUBLIC entries that match no name: {}",
            found.unused.join(", ")
        ));
    }
    let want = text(&minor, &found.names);
    let path = root.join(name);
    let have = std::fs::read_to_string(&path).unwrap_or_default();
    if have == want {
        println!("{name} is current ({} names)", found.names.len());
    } else if check {
        return Err(format!("{name} is stale: run cargo xtask surface"));
    } else {
        std::fs::create_dir_all(path.parent().unwrap_or(&root))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        std::fs::write(&path, want).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("wrote {name} ({} names)", found.names.len());
    }
    Ok(())
}

/// Writes each served API's current record and its lock line where there
/// is none, or with `rewrite` writes them again (the way of the alphas and
/// betas, before the first release candidate, section 11.2, P6). Both
/// refuse a record a release candidate or release carries, and the plain
/// run also a missing record the lock still names.
fn api_versions(rewrite: bool) -> Result<(), String> {
    for line in api_versions::api_write(&root(), wire::SERVED_APIS, rewrite)? {
        println!("{line}");
    }
    Ok(())
}

/// Each problem of the served APIs' records, as the xtask's tests find them.
fn api_versions_check() -> Result<(), String> {
    let problems = api_versions::api_check(&api_versions::api_tree(&root(), wire::SERVED_APIS)?);
    if problems.is_empty() {
        println!("the served APIs' records hold");
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// The paths changed since the merge base with `base`, untracked files
/// included, relative to the root of the checkout.
fn changed_paths(root: &std::path::Path, base: &str) -> Result<Vec<String>, String> {
    use std::process::Command;
    let git = |args: &[&str]| -> Result<Vec<String>, String> {
        let words = argv_owners::git_argv(args);
        let out = Command::new(words[0])
            .args(&words[1..])
            .current_dir(root)
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(String::from)
            .collect())
    };
    let fork = git(&["merge-base", base, "HEAD"])?
        .into_iter()
        .next()
        .ok_or_else(|| format!("no merge base with {base}"))?;
    // Without rename detection a moved file names the folder it left as
    // well as the one it went to.
    let mut changed = git(&["diff", "--name-only", "--no-renames", &fork])?;
    changed.extend(git(&["ls-files", "--others", "--exclude-standard"])?);
    Ok(changed)
}

/// `cargo xtask changed <base>`: the selection of `scripts/verify.sh
/// --changed`, one line ([`xtask::quick::selection_line`]).
fn changed(base: &str) -> Result<(), String> {
    use xtask::quick::{gate_tests, package_of, selection_line};
    let root = root();
    let paths = changed_paths(&root, base)?;
    println!(
        "{}",
        selection_line(&gate_tests(&paths, |dir| package_of(&root, dir)))
    );
    Ok(())
}

/// The light check: format, clippy, and the tests of what changed since the
/// point where this branch left `base`, committed or not.
fn quick(base: &str) -> Result<(), String> {
    use std::process::Command;
    use xtask::quick::{BUILD, Tests, executables, package_name, package_of, tests_for};
    let root = root();
    let changed = changed_paths(&root, base)?;
    let tests = tests_for(&changed, |dir| package_of(&root, dir));

    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut failed = Vec::new();
    let mut step = |name: &str, command: &mut Command| -> Result<bool, String> {
        let ok = command
            .status()
            .map_err(|e| format!("{name}: {e}"))?
            .success();
        println!("{}  {name}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            failed.push(name.to_string());
        }
        Ok(ok)
    };
    let in_root = |args: &[&str]| {
        let mut c = Command::new(&cargo);
        c.args(args).current_dir(&root);
        c
    };
    step(
        "format (cargo fmt --check)",
        &mut in_root(&["fmt", "--all", "--check"]),
    )?;
    step(
        "lints (cargo clippy -D warnings)",
        &mut in_root(&[
            "clippy",
            "--workspace",
            "--all-targets",
            "--locked",
            "--",
            "-D",
            "warnings",
        ]),
    )?;
    match &tests {
        Tests::None => println!("skip  tests: only docs changed since {base}"),
        Tests::All => {
            step(
                "tests (every test: a change outside one crate)",
                &mut in_root(&["test", "--workspace", "--all-targets", "--locked"]),
            )?;
        }
        Tests::Packages(names) => {
            let out = in_root(&BUILD)
                .stderr(std::process::Stdio::inherit())
                .output()
                .map_err(|e| format!("{cargo}: {e}"))?;
            println!(
                "{}  build of every test",
                if out.status.success() { "ok  " } else { "FAIL" }
            );
            if !out.status.success() {
                return Err("the tests do not build".into());
            }
            for exe in executables(&String::from_utf8_lossy(&out.stdout)) {
                let Some(name) = std::fs::read_to_string(exe.package_dir.join("Cargo.toml"))
                    .ok()
                    .and_then(|t| package_name(&t))
                else {
                    continue;
                };
                if !names.contains(&name) {
                    continue;
                }
                let file = exe.path.file_name().unwrap_or_default().to_string_lossy();
                // As cargo test runs it: from the package's folder, which
                // some tests read at run time.
                step(
                    &format!("tests of {name} ({file})"),
                    Command::new(&exe.path)
                        .current_dir(&exe.package_dir)
                        .env("CARGO", &cargo)
                        .env("CARGO_MANIFEST_DIR", &exe.package_dir),
                )?;
            }
        }
    }
    if failed.is_empty() {
        println!("quick check passed; scripts/verify.sh is the gate before a pull request");
        Ok(())
    } else {
        Err(format!("failed: {}", failed.join(", ")))
    }
}
